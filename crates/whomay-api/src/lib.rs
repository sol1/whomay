//! The HTTP API. Routes live here; the server binary only wires them up.
//!
//! The OpenAPI document at `/api/v1/openapi.json` is generated from the
//! handlers, and the web frontend's client is generated from it.

#![forbid(unsafe_code)]

pub mod apps;
pub mod auth;
pub mod bundles;
pub mod cases;
pub mod connectors;
pub mod groups;
pub mod oidc;
pub mod owners;
pub mod people;
pub mod reports;
pub mod requests;
pub mod reviews;
pub mod settings;
pub mod support;

use std::collections::{HashMap, HashSet};
use std::path::Path as FsPath;

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    middleware,
    response::{IntoResponse, Response},
    routing::{delete, get, post, put},
};
use serde::{Deserialize, Serialize};
use tower_http::services::{ServeDir, ServeFile};
use tower_http::trace::TraceLayer;
use utoipa::{IntoParams, OpenApi, ToSchema};
use uuid::Uuid;
use whomay_core::derive::AccessGraph;
use whomay_core::{AccountId, Principal};
use whomay_db::PgPool;
use whomay_db::queries::{
    self, AccountRow, AccountWithSystem, EntitlementSummary, GrantRow, Overview, PersonRow,
    PrincipalSummary, Removal, ResourceRow, ResourceSummary, SearchHit, SyncRunRow, SystemInput,
    SystemRef, SystemRow, SystemSummary,
};
use whomay_db::users::{Role, UserRow};

use auth::{Admin, Operator};

#[derive(Clone)]
pub struct AppState {
    /// `None` when running without a database (API development, smoke tests).
    pub pool: Option<PgPool>,
    /// The organisation this server serves; single-tenant for now.
    pub org_id: Option<Uuid>,
    /// Mark the session cookie `Secure` (set when served over HTTPS).
    pub cookie_secure: bool,
    /// The identity provider client, built from the settings on demand.
    pub oidc: std::sync::Arc<oidc::Oidc>,
}

impl AppState {
    pub fn without_database() -> Self {
        Self {
            pool: None,
            org_id: None,
            cookie_secure: false,
            oidc: std::sync::Arc::new(oidc::Oidc::new().expect("http client")),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct Health {
    pub status: String,
    pub database: String,
}

#[derive(Serialize, ToSchema)]
pub struct Version {
    pub name: String,
    pub version: String,
}

#[derive(Serialize, ToSchema)]
pub struct ErrorBody {
    pub error: String,
}

#[derive(Debug)]
pub enum ApiError {
    NoDatabase,
    Unauthorized,
    Forbidden,
    BadRequest(String),
    NotFound(String),
    Conflict(String),
    /// A connector or target system failed or refused.
    Upstream(String),
    Db(sqlx::Error),
}

impl From<sqlx::Error> for ApiError {
    fn from(e: sqlx::Error) -> Self {
        ApiError::Db(e)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, message) = match self {
            ApiError::NoDatabase => (
                StatusCode::SERVICE_UNAVAILABLE,
                "no database configured".to_string(),
            ),
            ApiError::Unauthorized => (StatusCode::UNAUTHORIZED, "sign in required".to_string()),
            ApiError::Forbidden => (StatusCode::FORBIDDEN, "admins only".to_string()),
            ApiError::BadRequest(why) => (StatusCode::BAD_REQUEST, why),
            ApiError::NotFound(what) => (StatusCode::NOT_FOUND, format!("{what} not found")),
            ApiError::Conflict(why) => (StatusCode::CONFLICT, why),
            ApiError::Upstream(why) => (StatusCode::BAD_GATEWAY, why),
            ApiError::Db(error) => {
                tracing::error!(%error, "database error");
                (StatusCode::INTERNAL_SERVER_ERROR, "database error".into())
            }
        };
        (status, Json(ErrorBody { error: message })).into_response()
    }
}

pub(crate) fn pool(state: &AppState) -> Result<&PgPool, ApiError> {
    state.pool.as_ref().ok_or(ApiError::NoDatabase)
}

pub(crate) fn org(state: &AppState) -> Result<Uuid, ApiError> {
    state.org_id.ok_or(ApiError::NoDatabase)
}

pub(crate) async fn system(pool: &PgPool, slug: &str) -> Result<SystemRow, ApiError> {
    queries::system_by_slug(pool, slug)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("system {slug}")))
}

#[utoipa::path(
    get,
    path = "/healthz",
    responses(
        (status = 200, description = "Serving", body = Health),
        (status = 503, description = "Database unreachable", body = Health),
    )
)]
async fn healthz(State(state): State<AppState>) -> (StatusCode, Json<Health>) {
    let Some(pool) = &state.pool else {
        return (
            StatusCode::OK,
            Json(Health {
                status: "ok".into(),
                database: "not_configured".into(),
            }),
        );
    };
    match sqlx::query_scalar::<_, i32>("select 1")
        .fetch_one(pool)
        .await
    {
        Ok(_) => (
            StatusCode::OK,
            Json(Health {
                status: "ok".into(),
                database: "ok".into(),
            }),
        ),
        Err(error) => {
            tracing::error!(%error, "database health check failed");
            (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(Health {
                    status: "degraded".into(),
                    database: "unreachable".into(),
                }),
            )
        }
    }
}

#[utoipa::path(
    get,
    path = "/api/v1/version",
    responses((status = 200, description = "Build information", body = Version))
)]
async fn version() -> Json<Version> {
    Json(Version {
        name: "whomay".into(),
        version: env!("CARGO_PKG_VERSION").into(),
    })
}

#[utoipa::path(
    get,
    path = "/api/v1/sources",
    responses((status = 200, description = "Integrated systems with their last sync", body = Vec<SystemSummary>))
)]
async fn systems(State(state): State<AppState>) -> Result<Json<Vec<SystemSummary>>, ApiError> {
    Ok(Json(queries::list_systems(pool(&state)?).await?))
}

#[utoipa::path(
    get,
    path = "/api/v1/sources/{slug}/syncs",
    params(("slug" = String, Path, description = "System slug")),
    responses(
        (status = 200, description = "Sync runs, newest first", body = Vec<SyncRunRow>),
        (status = 404, description = "Unknown system", body = ErrorBody),
    )
)]
async fn system_syncs(
    State(state): State<AppState>,
    Path(slug): Path<String>,
) -> Result<Json<Vec<SyncRunRow>>, ApiError> {
    let pool = pool(&state)?;
    let system = system(pool, &slug).await?;
    Ok(Json(queries::list_sync_runs(pool, system.id, 50).await?))
}

#[derive(Serialize, ToSchema)]
pub struct SyncStarted {
    pub status: String,
    pub system: String,
}

#[utoipa::path(
    post,
    path = "/api/v1/sources/{slug}/sync",
    params(("slug" = String, Path, description = "System slug")),
    responses(
        (status = 202, description = "Sync started in the background", body = SyncStarted),
        (status = 404, description = "Unknown system", body = ErrorBody),
        (status = 409, description = "A sync is already running", body = ErrorBody),
    )
)]
async fn trigger_sync(
    State(state): State<AppState>,
    _admin: Operator,
    Path(slug): Path<String>,
) -> Result<(StatusCode, Json<SyncStarted>), ApiError> {
    let pool = pool(&state)?;
    let system = system(pool, &slug).await?;
    // A run left "running" by a crashed server should not block forever.
    let stale_after = time::Duration::hours(6);
    if let Some(last) = queries::list_sync_runs(pool, system.id, 1).await?.first()
        && last.status == "running"
        && time::OffsetDateTime::now_utc() - last.started_at < stale_after
    {
        return Err(ApiError::Conflict(format!(
            "sync {} of {slug} is still running",
            last.id
        )));
    }
    let pool = pool.clone();
    tokio::spawn(async move {
        if let Err(error) = whomay_sync::sync_system(&pool, &system).await {
            tracing::error!(system = %system.slug, %error, "sync failed");
        }
    });
    Ok((
        StatusCode::ACCEPTED,
        Json(SyncStarted {
            status: "started".into(),
            system: slug,
        }),
    ))
}

#[utoipa::path(
    get,
    path = "/api/v1/sources/{slug}/accounts",
    params(("slug" = String, Path, description = "System slug")),
    responses(
        (status = 200, description = "Current accounts in the system", body = Vec<AccountRow>),
        (status = 404, description = "Unknown system", body = ErrorBody),
    )
)]
async fn system_accounts(
    State(state): State<AppState>,
    Path(slug): Path<String>,
) -> Result<Json<Vec<AccountRow>>, ApiError> {
    let pool = pool(&state)?;
    let system = system(pool, &slug).await?;
    Ok(Json(queries::list_accounts(pool, system.id).await?))
}

#[derive(Deserialize, IntoParams)]
pub struct GrantsQuery {
    /// Most recent grants to return. Default 200, at most 5000.
    pub limit: Option<i64>,
}

#[utoipa::path(
    get,
    path = "/api/v1/sources/{slug}/grants",
    params(("slug" = String, Path, description = "System slug"), GrantsQuery),
    responses(
        (status = 200, description = "Current grants, newest first", body = Vec<GrantRow>),
        (status = 404, description = "Unknown system", body = ErrorBody),
    )
)]
async fn system_grants(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    Query(q): Query<GrantsQuery>,
) -> Result<Json<Vec<GrantRow>>, ApiError> {
    let pool = pool(&state)?;
    let system = system(pool, &slug).await?;
    let limit = q.limit.unwrap_or(200).clamp(1, 5000);
    Ok(Json(queries::list_grants(pool, system.id, limit).await?))
}

#[derive(Serialize, ToSchema)]
pub struct EntitlementBrief {
    pub id: Uuid,
    pub display_name: String,
}

/// An entitlement an account holds, with every chain of memberships that
/// carries it. An empty chain is a direct grant; chains come shortest
/// first.
#[derive(Serialize, ToSchema)]
pub struct EffectiveAccess {
    pub entitlement: EntitlementSummary,
    pub paths: Vec<Vec<EntitlementBrief>>,
}

#[derive(Serialize, ToSchema)]
pub struct AccountAccess {
    pub system: SystemRef,
    pub account: AccountRow,
    pub direct: Vec<GrantRow>,
    pub effective: Vec<EffectiveAccess>,
}

fn system_ref(s: &SystemRow) -> SystemRef {
    SystemRef {
        slug: s.slug.clone(),
        name: s.name.clone(),
    }
}

/// Builds the derivation graph for a system's current grants, plus the
/// names needed to explain paths.
struct Derived {
    rows: Vec<GrantRow>,
    graph: AccessGraph,
    names: HashMap<Uuid, String>,
    entitlements: HashMap<Uuid, EntitlementSummary>,
}

async fn derived(pool: &PgPool, system_id: Uuid) -> Result<Derived, ApiError> {
    let rows = queries::current_grants(pool, system_id).await?;
    let mut entitlements = HashMap::new();
    let mut names = HashMap::new();
    for row in &rows {
        entitlements.insert(row.entitlement.id, row.entitlement.clone());
        names.insert(
            row.entitlement.id,
            format!(
                "{} on {}",
                row.entitlement.display_name, row.entitlement.resource.display_name
            ),
        );
        if row.principal.kind == "entitlement" {
            names.insert(row.principal.id, row.principal.display_name.clone());
        }
    }
    let core: Vec<_> = rows.iter().filter_map(GrantRow::to_core).collect();
    let graph = AccessGraph::at(&core, time::OffsetDateTime::now_utc());
    Ok(Derived {
        rows,
        graph,
        names,
        entitlements,
    })
}

impl Derived {
    /// A membership hop reads "member of Engineering"; anything else reads
    /// "admin on Billing".
    fn brief(&self, id: Uuid) -> EntitlementBrief {
        let display_name = match self.entitlements.get(&id) {
            // Connectors often bake the resource into the name already
            // ("Ops Group Member"); do not say it twice.
            Some(e) if e.display_name.contains(&e.resource.display_name) => e.display_name.clone(),
            Some(e) => {
                let joiner = if e.purpose == "assignment" {
                    "of"
                } else {
                    "on"
                };
                format!("{} {joiner} {}", e.display_name, e.resource.display_name)
            }
            None => self.names.get(&id).cloned().unwrap_or_default(),
        };
        EntitlementBrief { id, display_name }
    }

    fn path(&self, hops: &[whomay_core::EntitlementId]) -> Vec<EntitlementBrief> {
        hops.iter().map(|h| self.brief(h.0)).collect()
    }
}

#[utoipa::path(
    get,
    path = "/api/v1/accounts/{id}/access",
    params(("id" = Uuid, Path, description = "Account id")),
    responses(
        (status = 200, description = "What the account holds, directly and through groups", body = AccountAccess),
        (status = 404, description = "Unknown account", body = ErrorBody),
    )
)]
async fn account_access(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<AccountAccess>, ApiError> {
    let pool = pool(&state)?;
    let account = queries::account(pool, id)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("account {id}")))?;
    let system = queries::system_by_id(pool, account.system_id)
        .await?
        .ok_or_else(|| ApiError::NotFound("system".into()))?;
    let d = derived(pool, account.system_id).await?;
    let effective = d
        .graph
        .effective(Principal::Account(AccountId::from(id)))
        .into_iter()
        .filter_map(|e| {
            let entitlement = d.entitlements.get(&e.entitlement.0)?.clone();
            let paths = e.paths.iter().map(|p| d.path(p)).collect();
            Some(EffectiveAccess { entitlement, paths })
        })
        .collect();
    let direct = d
        .rows
        .into_iter()
        .filter(|g| g.principal.kind == "account" && g.principal.id == id)
        .collect();
    Ok(Json(AccountAccess {
        system: system_ref(&system),
        account,
        direct,
        effective,
    }))
}

#[derive(Deserialize, IntoParams)]
pub struct ResourcesQuery {
    /// Only resources of this type (its slug, e.g. `group`).
    #[serde(rename = "type")]
    pub resource_type: Option<String>,
}

#[utoipa::path(
    get,
    path = "/api/v1/sources/{slug}/resources",
    params(("slug" = String, Path, description = "System slug"), ResourcesQuery),
    responses(
        (status = 200, description = "Current resources in the system", body = Vec<ResourceRow>),
        (status = 404, description = "Unknown system", body = ErrorBody),
    )
)]
async fn system_resources(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    Query(q): Query<ResourcesQuery>,
) -> Result<Json<Vec<ResourceRow>>, ApiError> {
    let pool = pool(&state)?;
    let system = system(pool, &slug).await?;
    Ok(Json(
        queries::list_resources(pool, system.id, q.resource_type.as_deref()).await?,
    ))
}

/// Someone who holds an entitlement, and every membership chain that gives
/// it to them. An empty chain is a direct grant.
#[derive(Serialize, ToSchema)]
pub struct Holder {
    pub account: PrincipalSummary,
    pub paths: Vec<Vec<EntitlementBrief>>,
}

#[derive(Serialize, ToSchema)]
pub struct EntitlementHolders {
    pub entitlement: EntitlementSummary,
    pub holders: Vec<Holder>,
}

#[derive(Serialize, ToSchema)]
pub struct ResourceDetail {
    pub system: SystemRef,
    pub resource: ResourceRow,
    /// Who answers for this resource: its own owners, else the system's.
    pub owners: Vec<whomay_db::owners::OwnerRow>,
    pub entitlements: Vec<EntitlementHolders>,
}

#[utoipa::path(
    get,
    path = "/api/v1/resources/{id}",
    params(("id" = Uuid, Path, description = "Resource id")),
    responses(
        (status = 200, description = "The resource, its entitlements, and who holds each", body = ResourceDetail),
        (status = 404, description = "Unknown resource", body = ErrorBody),
    )
)]
async fn resource_detail(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<ResourceDetail>, ApiError> {
    let pool = pool(&state)?;
    let resource = queries::resource(pool, id)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("resource {id}")))?;
    let system = queries::system_by_id(pool, resource.system_id)
        .await?
        .ok_or_else(|| ApiError::NotFound("system".into()))?;
    let entitlements = queries::resource_entitlements(pool, id).await?;
    let d = derived(pool, resource.system_id).await?;

    // Every account that holds anything appears as a grant principal, so
    // walking those covers every effective holder.
    let mut holders: HashMap<Uuid, Vec<Holder>> = HashMap::new();
    let mut seen = HashSet::new();
    for row in &d.rows {
        if row.principal.kind != "account" || !seen.insert(row.principal.id) {
            continue;
        }
        let account = row.principal.clone();
        for e in d
            .graph
            .effective(Principal::Account(AccountId::from(account.id)))
        {
            holders.entry(e.entitlement.0).or_default().push(Holder {
                account: account.clone(),
                paths: e.paths.iter().map(|p| d.path(p)).collect(),
            });
        }
    }
    let entitlements = entitlements
        .into_iter()
        .map(|entitlement| {
            let mut holders = holders.remove(&entitlement.id).unwrap_or_default();
            // Direct holders first, then by name.
            holders.sort_by(|a, b| {
                let direct = |h: &Holder| h.paths.iter().any(Vec::is_empty);
                direct(b)
                    .cmp(&direct(a))
                    .then_with(|| a.account.display_name.cmp(&b.account.display_name))
            });
            EntitlementHolders {
                entitlement,
                holders,
            }
        })
        .collect();
    Ok(Json(ResourceDetail {
        system: system_ref(&system),
        owners: whomay_db::owners::resource_owners(pool, resource.id).await?,
        resource,
        entitlements,
    }))
}

#[derive(Deserialize, IntoParams)]
pub struct SearchQuery {
    /// Text to look for in names, identifiers, logins and emails.
    pub q: String,
}

#[utoipa::path(
    get,
    path = "/api/v1/search",
    params(SearchQuery),
    responses((status = 200, description = "Matching accounts and resources", body = Vec<SearchHit>))
)]
async fn search(
    State(state): State<AppState>,
    Query(q): Query<SearchQuery>,
) -> Result<Json<Vec<SearchHit>>, ApiError> {
    let pool = pool(&state)?;
    let q = q.q.trim();
    if q.is_empty() {
        return Ok(Json(vec![]));
    }
    Ok(Json(queries::search(pool, q, 25).await?))
}

#[utoipa::path(
    post,
    path = "/api/v1/sources",
    request_body = SystemInput,
    responses(
        (status = 201, description = "System registered", body = SystemRow),
        (status = 400, description = "Invalid slug or interval", body = ErrorBody),
        (status = 409, description = "Slug taken", body = ErrorBody),
    )
)]
async fn create_system(
    State(state): State<AppState>,
    _admin: Admin,
    Json(input): Json<SystemInput>,
) -> Result<(StatusCode, Json<SystemRow>), ApiError> {
    let pool = pool(&state)?;
    let org = org(&state)?;
    let input = normalise_system(input)?;
    if queries::system_by_slug(pool, &input.slug).await?.is_some() {
        return Err(ApiError::Conflict(format!(
            "system {} already exists",
            input.slug
        )));
    }
    let row = queries::upsert_system(pool, org, &input).await?;
    Ok((StatusCode::CREATED, Json(row)))
}

#[utoipa::path(
    put,
    path = "/api/v1/sources/{slug}",
    params(("slug" = String, Path, description = "System slug")),
    request_body = SystemInput,
    responses(
        (status = 200, description = "System updated", body = SystemRow),
        (status = 404, description = "Unknown system", body = ErrorBody),
    )
)]
async fn update_system(
    State(state): State<AppState>,
    _admin: Admin,
    Path(slug): Path<String>,
    Json(input): Json<SystemInput>,
) -> Result<Json<SystemRow>, ApiError> {
    let pool = pool(&state)?;
    let org = org(&state)?;
    let existing = system(pool, &slug).await?;
    let mut input = normalise_system(input)?;
    input.slug = existing.slug;
    Ok(Json(queries::upsert_system(pool, org, &input).await?))
}

#[utoipa::path(
    get,
    path = "/api/v1/sources/{slug}/removal",
    params(("slug" = String, Path, description = "System slug")),
    responses(
        (status = 200, description = "What deleting the system would take with it", body = Removal),
        (status = 404, description = "Unknown system", body = ErrorBody),
    )
)]
async fn removal_preview(
    State(state): State<AppState>,
    _admin: Admin,
    Path(slug): Path<String>,
) -> Result<Json<Removal>, ApiError> {
    let pool = pool(&state)?;
    let system = system(pool, &slug).await?;
    Ok(Json(queries::removal_preview(pool, system.id).await?))
}

/// The admin types the system's slug to say they mean it.
#[derive(Deserialize, ToSchema)]
pub struct DeleteSystem {
    pub confirm: String,
}

#[utoipa::path(
    delete,
    path = "/api/v1/sources/{slug}",
    params(("slug" = String, Path, description = "System slug")),
    request_body = DeleteSystem,
    responses(
        (status = 200, description = "Deleted; what went with it", body = Removal),
        (status = 400, description = "The confirmation does not match the slug", body = ErrorBody),
        (status = 404, description = "Unknown system", body = ErrorBody),
    )
)]
async fn delete_system(
    State(state): State<AppState>,
    admin: Admin,
    Path(slug): Path<String>,
    Json(body): Json<DeleteSystem>,
) -> Result<Json<Removal>, ApiError> {
    let pool = pool(&state)?;
    let system = system(pool, &slug).await?;
    if body.confirm.trim() != system.slug {
        return Err(ApiError::BadRequest(format!(
            "type the system's slug, {}, to confirm",
            system.slug
        )));
    }
    let removed = queries::delete_system(pool, &system, &admin.0.username).await?;
    tracing::warn!(system = %system.slug, by = %admin.0.username, ?removed, "system deleted");
    Ok(Json(removed))
}

fn normalise_system(mut input: SystemInput) -> Result<SystemInput, ApiError> {
    input.slug = input.slug.trim().to_ascii_lowercase();
    if input.slug.is_empty()
        || !input
            .slug
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(ApiError::BadRequest(
            "slug may use lower-case letters, digits, dashes and underscores".into(),
        ));
    }
    input.name = input.name.trim().to_string();
    if input.name.is_empty() {
        input.name = input.slug.clone();
    }
    if input.sync_interval_secs.is_some_and(|s| s < 60) {
        return Err(ApiError::BadRequest(
            "sync interval must be at least 60 seconds".into(),
        ));
    }
    if let Err(error) = whomay_sync::classify::pattern_for(&input.config) {
        return Err(ApiError::BadRequest(format!(
            "privileged account pattern is not a valid regular expression: {error}"
        )));
    }
    Ok(input)
}

#[utoipa::path(
    get,
    path = "/api/v1/accounts/orphans",
    responses((status = 200, description = "Current accounts linked to nobody", body = Vec<AccountWithSystem>))
)]
async fn orphans(State(state): State<AppState>) -> Result<Json<Vec<AccountWithSystem>>, ApiError> {
    let pool = pool(&state)?;
    Ok(Json(queries::orphan_accounts(pool, org(&state)?).await?))
}

#[derive(Deserialize, ToSchema)]
pub struct LinkIdentity {
    /// The person to link to, or null to unlink.
    pub identity_id: Option<Uuid>,
    /// Clear the manual mark so correlation may change the link again.
    #[serde(default)]
    pub automatic: bool,
}

#[utoipa::path(
    put,
    path = "/api/v1/accounts/{id}/identity",
    params(("id" = Uuid, Path, description = "Account id")),
    request_body = LinkIdentity,
    responses(
        (status = 200, description = "Link changed", body = AccountRow),
        (status = 404, description = "Unknown account or person", body = ErrorBody),
    )
)]
async fn link_identity(
    State(state): State<AppState>,
    _admin: Operator,
    Path(id): Path<Uuid>,
    Json(body): Json<LinkIdentity>,
) -> Result<Json<AccountRow>, ApiError> {
    let pool = pool(&state)?;
    if let Some(person) = body.identity_id
        && queries::person(pool, person).await?.is_none()
    {
        return Err(ApiError::NotFound(format!("person {person}")));
    }
    if !queries::set_account_identity(pool, id, body.identity_id, body.automatic).await? {
        return Err(ApiError::NotFound(format!("account {id}")));
    }
    queries::account(pool, id)
        .await?
        .map(Json)
        .ok_or_else(|| ApiError::NotFound(format!("account {id}")))
}

#[derive(Deserialize, ToSchema)]
pub struct Classify {
    /// `regular`, `privileged` or `service`; null hands the account back
    /// to the system's rule.
    pub classification: Option<String>,
}

#[utoipa::path(
    put,
    path = "/api/v1/accounts/{id}/classification",
    params(("id" = Uuid, Path, description = "Account id")),
    request_body = Classify,
    responses(
        (status = 200, description = "Classification changed; people are correlated again", body = AccountRow),
        (status = 400, description = "Unknown classification", body = ErrorBody),
        (status = 404, description = "Unknown account", body = ErrorBody),
    )
)]
async fn classify_account(
    State(state): State<AppState>,
    _admin: Operator,
    Path(id): Path<Uuid>,
    Json(body): Json<Classify>,
) -> Result<Json<AccountRow>, ApiError> {
    let pool = pool(&state)?;
    let class = body.classification.as_deref().map(str::trim);
    if class.is_some_and(|c| !matches!(c, "regular" | "privileged" | "service")) {
        return Err(ApiError::BadRequest(
            "classification must be regular, privileged or service".into(),
        ));
    }
    if !queries::set_account_classification(pool, id, class).await? {
        return Err(ApiError::NotFound(format!("account {id}")));
    }
    // A privileged account joins its twin's person; a regular one may
    // become a person of its own.
    whomay_sync::people::correlate(pool, org(&state)?).await?;
    queries::account(pool, id)
        .await?
        .map(Json)
        .ok_or_else(|| ApiError::NotFound(format!("account {id}")))
}

#[derive(Deserialize, IntoParams)]
pub struct NotificationsQuery {
    /// Most recent rows to return. Default 50, at most 500.
    pub limit: Option<i64>,
}

#[utoipa::path(
    get,
    path = "/api/v1/notifications",
    params(NotificationsQuery),
    responses((status = 200, description = "Recent notifications and whether each went out (admin)", body = Vec<whomay_db::notify::Notification>))
)]
async fn list_notifications(
    State(state): State<AppState>,
    _admin: Admin,
    Query(q): Query<NotificationsQuery>,
) -> Result<Json<Vec<whomay_db::notify::Notification>>, ApiError> {
    let pool = pool(&state)?;
    let limit = q.limit.unwrap_or(50).clamp(1, 500);
    Ok(Json(
        whomay_db::notify::recent(pool, org(&state)?, limit).await?,
    ))
}

#[utoipa::path(
    get,
    path = "/api/v1/overview",
    responses((status = 200, description = "Headline numbers for the organisation", body = Overview))
)]
async fn overview(State(state): State<AppState>) -> Result<Json<Overview>, ApiError> {
    let pool = pool(&state)?;
    Ok(Json(queries::overview(pool, org(&state)?).await?))
}

#[derive(OpenApi)]
#[openapi(
    info(title = "whomay", description = "Who may do what, and why."),
    paths(
        healthz,
        version,
        auth::login,
        auth::auth_config,
        auth::setup,
        settings::get_settings,
        settings::put_settings,
        settings::test_mail,
        settings::test_oidc,
        settings::system_settings,
        settings::put_system_settings,
        support::support_state,
        support::support_act,
        oidc::oidc_start,
        oidc::oidc_callback,
        auth::logout,
        auth::me,
        auth::change_password,
        auth::list_users,
        auth::create_user,
        auth::update_user,
        groups::list_groups,
        groups::create_group,
        groups::update_group,
        groups::delete_group,
        groups::group_members,
        groups::add_group_member,
        groups::remove_group_member,
        overview,
        list_notifications,
        systems,
        create_system,
        update_system,
        removal_preview,
        delete_system,
        system_syncs,
        trigger_sync,
        system_accounts,
        system_grants,
        system_resources,
        account_access,
        resource_detail,
        search,
        people::people,
        people::person_detail,
        people::set_manager,
        people::org_chart,
        people::duplicates,
        people::merge,
        people::set_user_identity,
        apps::list_apps,
        apps::app_suggestions,
        apps::create_app,
        apps::app_detail,
        apps::update_app,
        apps::delete_app,
        apps::add_backing,
        apps::remove_backing,
        owners::get_owners,
        owners::add_owner,
        owners::remove_owner,
        reviews::list_campaigns,
        reviews::create_campaign,
        reviews::campaign_detail,
        reviews::my_reviews,
        reviews::close_campaign,
        reviews::decide_items,
        reviews::revoke_item,
        requests::list_requests,
        requests::awaiting_requests,
        requests::create_request,
        requests::preview_request,
        requests::request_detail,
        requests::approve_request,
        requests::fulfil_request,
        requests::cancel_request,
        cases::list_cases,
        cases::open_case,
        cases::my_case_items,
        cases::case_summary,
        cases::case_prompts,
        cases::case_proposal,
        cases::case_detail,
        cases::close_case,
        cases::act_on_case_item,
        cases::revoke_case_item,
        cases::revoke_case,
        cases::reinstate_case,
        cases::suspension_to_leaver,
        reports::list_reports,
        reports::get_report,
        bundles::list_bundles,
        bundles::create_bundle,
        bundles::bundle_from_person,
        bundles::bundle_detail,
        bundles::update_bundle,
        bundles::delete_bundle,
        bundles::add_bundle_item,
        bundles::remove_bundle_item,
        apps::app_choices,
        connectors::list_connectors,
        connectors::check_connector,
        connectors::create_connector,
        connectors::update_connector,
        connectors::delete_connector,
        orphans,
        link_identity,
        classify_account
    ),
    components(schemas(
        Health,
        Version,
        ErrorBody,
        SystemRow,
        queries::Removal,
        DeleteSystem,
        SystemSummary,
        SyncRunRow,
        SyncStarted,
        AccountRow,
        GrantRow,
        EntitlementSummary,
        ResourceSummary,
        PrincipalSummary,
        EntitlementBrief,
        EffectiveAccess,
        AccountAccess,
        SystemRef,
        ResourceRow,
        Holder,
        EntitlementHolders,
        ResourceDetail,
        SearchHit,
        UserRow,
        Role,
        auth::LoginRequest,
        auth::AuthInfo,
        auth::Setup,
        whomay_db::settings::SettingsView,
        whomay_db::settings::SettingsPatch,
        whomay_db::settings::MailSecurity,
        whomay_db::settings::SystemSetting,
        settings::TestResult,
        whomay_db::support::SupportState,
        whomay_db::support::SupportStatus,
        support::SupportAction,
        whomay_db::notify::Notification,
        auth::ChangePassword,
        auth::CreateUser,
        auth::UpdateUser,
        whomay_db::groups::GroupRow,
        whomay_db::groups::GroupInput,
        whomay_db::groups::GroupMember,
        SystemInput,
        PersonRow,
        people::PersonDetail,
        people::SetManager,
        people::OrgChart,
        people::MergeInto,
        people::UserIdentity,
        whomay_db::org::Profile,
        whomay_db::org::PersonRef,
        whomay_db::org::LineSource,
        whomay_db::org::LineRow,
        whomay_db::org::OrgNode,
        whomay_db::org::Duplicate,
        whomay_db::owners::OwnerRow,
        whomay_db::owners::OwnerSource,
        whomay_db::owners::OwnerSubject,
        whomay_db::owners::Owned,
        owners::OwnerSet,
        owners::OwnerChange,
        whomay_db::apps::AppRow,
        whomay_db::apps::AppInput,
        whomay_db::apps::BackingKind,
        whomay_db::apps::BackingRow,
        whomay_db::apps::BackingInput,
        whomay_db::apps::AppHolder,
        whomay_db::apps::AppRef,
        whomay_db::apps::Suggestion,
        whomay_db::apps::AppHeld,
        whomay_db::apps::Layer,
        whomay_db::apps::NetworkReach,
        apps::AppDetail,
        whomay_db::reviews::Campaign,
        whomay_db::reviews::ReviewKind,
        whomay_db::reviews::Decision,
        whomay_db::reviews::ReviewItem,
        reviews::CreateCampaign,
        reviews::CampaignDetail,
        reviews::Decide,
        reviews::Decided,
        whomay_db::requests::Request,
        whomay_db::requests::RequestStatus,
        whomay_db::requests::Approval,
        whomay_db::requests::ApprovalDecision,
        requests::CreateRequest,
        requests::RequestPreview,
        requests::Candidate,
        requests::Approver,
        requests::Approve,
        requests::Fulfil,
        whomay_db::cases::Case,
        whomay_db::cases::CaseItem,
        whomay_db::cases::CaseKind,
        whomay_db::cases::ItemKind,
        whomay_db::cases::Target,
        whomay_db::cases::ItemAction,
        whomay_db::cases::Prompt,
        whomay_db::cases::KindSummary,
        cases::OpenCase,
        cases::NewPersonInput,
        whomay_db::cases::Proposed,
        whomay_db::cases::Change,
        whomay_db::cases::ProposedInput,
        cases::CaseDetail,
        cases::CloseCase,
        cases::Act,
        cases::RevokedAll,
        whomay_db::reports::ReportDef,
        whomay_db::reports::Report,
        whomay_db::bundles::Bundle,
        whomay_db::bundles::BundleRef,
        whomay_db::bundles::BundleItem,
        whomay_db::bundles::BundleInput,
        whomay_db::bundles::BundleItemInput,
        bundles::BundleFromPerson,
        whomay_db::apps::AppChoices,
        whomay_db::apps::EntitlementChoice,
        whomay_db::apps::SourceChoice,
        whomay_db::connectors::ConnectorType,
        whomay_db::connectors::ConnectorSetting,
        whomay_db::connectors::ConnectorPaste,
        whomay_db::connectors::SettingKind,
        whomay_db::connectors::ConnectorKind,
        whomay_db::connectors::ConnectorInput,
        connectors::ConnectorEntry,
        connectors::ConnectorCheck,
        connectors::SettingStatus,
        Classify,
        AccountWithSystem,
        LinkIdentity,
        Overview
    ))
)]
pub struct ApiDoc;

/// The OpenAPI document, for the route and for `whomay-server openapi`.
pub fn openapi_document() -> utoipa::openapi::OpenApi {
    ApiDoc::openapi()
}

async fn openapi() -> Json<utoipa::openapi::OpenApi> {
    Json(openapi_document())
}

/// The API, and when `web_dir` is given the built frontend: files from it,
/// with its `index.html` for any other path so the app can route.
///
/// Everything under `/api/v1` except version, the OpenAPI document and
/// login requires a session.
pub fn router(state: AppState, web_dir: Option<&FsPath>) -> Router {
    let public = Router::new()
        .route("/healthz", get(healthz))
        .route("/api/v1/version", get(version))
        .route("/api/v1/openapi.json", get(openapi))
        .route("/api/v1/auth/login", post(auth::login))
        .route("/api/v1/auth/config", get(auth::auth_config))
        .route("/api/v1/auth/setup", post(auth::setup))
        .route("/api/v1/auth/oidc/start", get(oidc::oidc_start))
        .route("/api/v1/auth/oidc/callback", get(oidc::oidc_callback));
    let protected = Router::new()
        .route("/api/v1/auth/logout", post(auth::logout))
        .route("/api/v1/auth/me", get(auth::me))
        .route("/api/v1/auth/password", put(auth::change_password))
        .route(
            "/api/v1/users",
            get(auth::list_users).post(auth::create_user),
        )
        .route("/api/v1/users/{id}", put(auth::update_user))
        .route(
            "/api/v1/groups",
            get(groups::list_groups).post(groups::create_group),
        )
        .route(
            "/api/v1/groups/{id}",
            put(groups::update_group).delete(groups::delete_group),
        )
        .route("/api/v1/groups/{id}/members", get(groups::group_members))
        .route(
            "/api/v1/groups/{id}/members/{user_id}",
            put(groups::add_group_member).delete(groups::remove_group_member),
        )
        .route("/api/v1/overview", get(overview))
        .route("/api/v1/apps", get(apps::list_apps).post(apps::create_app))
        .route("/api/v1/apps/suggestions", get(apps::app_suggestions))
        .route(
            "/api/v1/apps/{slug}",
            get(apps::app_detail)
                .put(apps::update_app)
                .delete(apps::delete_app),
        )
        .route("/api/v1/apps/{slug}/backings", post(apps::add_backing))
        .route(
            "/api/v1/apps/{slug}/backings/{id}",
            delete(apps::remove_backing),
        )
        .route("/api/v1/notifications", get(list_notifications))
        .route("/api/v1/sources", get(systems).post(create_system))
        .route(
            "/api/v1/sources/{slug}",
            put(update_system).delete(delete_system),
        )
        .route("/api/v1/sources/{slug}/removal", get(removal_preview))
        .route("/api/v1/sources/{slug}/syncs", get(system_syncs))
        .route("/api/v1/sources/{slug}/sync", post(trigger_sync))
        .route("/api/v1/sources/{slug}/accounts", get(system_accounts))
        .route("/api/v1/sources/{slug}/grants", get(system_grants))
        .route("/api/v1/sources/{slug}/resources", get(system_resources))
        .route("/api/v1/accounts/orphans", get(orphans))
        .route("/api/v1/accounts/{id}/access", get(account_access))
        .route("/api/v1/accounts/{id}/identity", put(link_identity))
        .route("/api/v1/resources/{id}", get(resource_detail))
        .route("/api/v1/people", get(people::people))
        .route("/api/v1/people/duplicates", get(people::duplicates))
        .route("/api/v1/people/{id}", get(people::person_detail))
        .route("/api/v1/people/{id}/manager", put(people::set_manager))
        .route("/api/v1/people/{id}/merge", post(people::merge))
        .route("/api/v1/org-chart", get(people::org_chart))
        .route(
            "/api/v1/connectors",
            get(connectors::list_connectors).post(connectors::create_connector),
        )
        .route("/api/v1/connectors/check", get(connectors::check_connector))
        .route(
            "/api/v1/settings",
            get(settings::get_settings).put(settings::put_settings),
        )
        .route("/api/v1/settings/mail/test", post(settings::test_mail))
        .route(
            "/api/v1/support",
            get(support::support_state).put(support::support_act),
        )
        .route("/api/v1/settings/oidc/test", post(settings::test_oidc))
        .route(
            "/api/v1/sources/{slug}/settings",
            get(settings::system_settings).put(settings::put_system_settings),
        )
        .route(
            "/api/v1/connectors/{id}",
            put(connectors::update_connector).delete(connectors::delete_connector),
        )
        .route(
            "/api/v1/cases",
            get(cases::list_cases).post(cases::open_case),
        )
        .route("/api/v1/cases/mine", get(cases::my_case_items))
        .route("/api/v1/cases/summary", get(cases::case_summary))
        .route("/api/v1/cases/prompts", get(cases::case_prompts))
        .route("/api/v1/cases/proposal", get(cases::case_proposal))
        .route("/api/v1/cases/{id}", get(cases::case_detail))
        .route("/api/v1/cases/{id}/close", post(cases::close_case))
        .route("/api/v1/cases/{id}/revoke-all", post(cases::revoke_case))
        .route("/api/v1/cases/{id}/reinstate", post(cases::reinstate_case))
        .route(
            "/api/v1/cases/{id}/leaver",
            post(cases::suspension_to_leaver),
        )
        .route(
            "/api/v1/cases/items/{id}/act",
            post(cases::act_on_case_item),
        )
        .route(
            "/api/v1/cases/items/{id}/revoke",
            post(cases::revoke_case_item),
        )
        // The leaver routes before ADR-0020, kept one release.
        .route("/api/v1/leavers", get(cases::list_leavers))
        .route("/api/v1/leavers/mine", get(cases::my_case_items))
        .route("/api/v1/leavers/{id}", get(cases::case_detail))
        .route("/api/v1/leavers/{id}/close", post(cases::close_case))
        .route("/api/v1/leavers/{id}/revoke-all", post(cases::revoke_case))
        .route(
            "/api/v1/leavers/items/{id}/act",
            post(cases::act_on_case_item),
        )
        .route(
            "/api/v1/leavers/items/{id}/revoke",
            post(cases::revoke_case_item),
        )
        .route(
            "/api/v1/bundles",
            get(bundles::list_bundles).post(bundles::create_bundle),
        )
        .route(
            "/api/v1/bundles/from-person",
            post(bundles::bundle_from_person),
        )
        .route(
            "/api/v1/bundles/{slug}",
            get(bundles::bundle_detail)
                .put(bundles::update_bundle)
                .delete(bundles::delete_bundle),
        )
        .route(
            "/api/v1/bundles/{slug}/items",
            post(bundles::add_bundle_item),
        )
        .route(
            "/api/v1/bundles/{slug}/items/{id}",
            delete(bundles::remove_bundle_item),
        )
        .route("/api/v1/apps/{slug}/choices", get(apps::app_choices))
        .route("/api/v1/reports", get(reports::list_reports))
        .route("/api/v1/reports/{name}", get(reports::get_report))
        .route(
            "/api/v1/reviews",
            get(reviews::list_campaigns).post(reviews::create_campaign),
        )
        .route("/api/v1/reviews/mine", get(reviews::my_reviews))
        .route("/api/v1/reviews/decide", post(reviews::decide_items))
        .route("/api/v1/reviews/{id}", get(reviews::campaign_detail))
        .route("/api/v1/reviews/{id}/close", post(reviews::close_campaign))
        .route(
            "/api/v1/reviews/items/{id}/revoke",
            post(reviews::revoke_item),
        )
        .route(
            "/api/v1/requests",
            get(requests::list_requests).post(requests::create_request),
        )
        .route(
            "/api/v1/requests/awaiting",
            get(requests::awaiting_requests),
        )
        .route("/api/v1/requests/preview", get(requests::preview_request))
        .route("/api/v1/requests/{id}", get(requests::request_detail))
        .route(
            "/api/v1/requests/{id}/approve",
            post(requests::approve_request),
        )
        .route(
            "/api/v1/requests/{id}/fulfil",
            post(requests::fulfil_request),
        )
        .route(
            "/api/v1/requests/{id}/cancel",
            post(requests::cancel_request),
        )
        .route(
            "/api/v1/accounts/{id}/classification",
            put(classify_account),
        )
        .route(
            "/api/v1/owners",
            get(owners::get_owners)
                .put(owners::add_owner)
                .delete(owners::remove_owner),
        )
        .route(
            "/api/v1/users/{id}/identity",
            put(people::set_user_identity),
        )
        .route("/api/v1/search", get(search))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            auth::require_session,
        ));
    let router = public.merge(protected).with_state(state);
    let router = match web_dir {
        Some(dir) => router
            .fallback_service(ServeDir::new(dir).fallback(ServeFile::new(dir.join("index.html")))),
        None => router,
    };
    router.layer(TraceLayer::new_for_http())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    async fn get_json(path: &str) -> (StatusCode, serde_json::Value) {
        let app = router(AppState::without_database(), None);
        let res = app
            .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
            .await
            .unwrap();
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&bytes).unwrap())
    }

    #[tokio::test]
    async fn healthz_without_a_database_is_ok() {
        let (status, body) = get_json("/healthz").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["database"], "not_configured");
    }

    #[tokio::test]
    async fn data_routes_need_a_database_before_anything_else() {
        let (status, body) = get_json("/api/v1/sources").await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(body["error"], "no database configured");
    }

    #[test]
    fn session_cookie_is_found_among_others() {
        let mut headers = axum::http::HeaderMap::new();
        headers.insert(
            axum::http::header::COOKIE,
            "theme=dark; whomay_session=abc123; other=1"
                .parse()
                .unwrap(),
        );
        assert_eq!(auth::cookie_token(&headers).as_deref(), Some("abc123"));
        headers.clear();
        assert_eq!(auth::cookie_token(&headers), None);
    }

    #[tokio::test]
    async fn openapi_document_lists_the_routes() {
        let (status, body) = get_json("/api/v1/openapi.json").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["info"]["title"], "whomay");
        for path in [
            "/healthz",
            "/api/v1/version",
            "/api/v1/sources",
            "/api/v1/sources/{slug}/sync",
            "/api/v1/accounts/{id}/access",
            "/api/v1/resources/{id}",
            "/api/v1/search",
            "/api/v1/auth/login",
            "/api/v1/people",
            "/api/v1/users",
        ] {
            assert!(body["paths"][path].is_object(), "{path} missing");
        }
    }
}
