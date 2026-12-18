//! The connector catalogue for the console: which connectors there are,
//! whether their binaries are present, what each needs and whether the
//! server's environment carries it, and the types an organisation defines
//! for other Baton binaries.

use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;
use whomay_db::connectors::{self, ConnectorInput, ConnectorType, SettingKind};
use whomay_db::queries::{self, SystemRef, SystemRow};
use whomay_sync::{SystemConfig, catalog, default_env_prefix};

use crate::auth::Admin;
use crate::{ApiError, AppState, ErrorBody, org, pool};

/// A connector type with what the machine says about it.
#[derive(Serialize, ToSchema)]
pub struct ConnectorEntry {
    pub connector: ConnectorType,
    /// The binary was found.
    pub installed: bool,
    pub path: Option<String>,
    pub version: Option<String>,
    /// Systems that run through this connector.
    pub systems: Vec<SystemRef>,
}

/// The binary a system's config names, else its connector column.
fn binary_of(system: &SystemRow) -> Option<String> {
    serde_json::from_value::<SystemConfig>(system.config.clone())
        .ok()
        .and_then(|c| c.baton)
        .map(|b| b.binary)
        .or_else(|| system.connector.clone())
}

#[utoipa::path(
    get,
    path = "/api/v1/connectors",
    responses(
        (status = 200, description = "Built-in and organisation-defined connector types, with whether each binary is present", body = Vec<ConnectorEntry>),
        (status = 403, description = "Admins only", body = ErrorBody),
    )
)]
pub async fn list_connectors(
    State(state): State<AppState>,
    _admin: Admin,
) -> Result<Json<Vec<ConnectorEntry>>, ApiError> {
    let pool = pool(&state)?;
    let org = org(&state)?;
    let types = connectors::all(pool, org).await?;
    let systems = queries::list_systems(pool).await?;
    let mut out = Vec::with_capacity(types.len());
    for connector in types {
        let path = catalog::find_binary(&connector.binary);
        let version = match &path {
            Some(p) => catalog::version(p).await,
            None => None,
        };
        let base = connectors::basename(&connector.binary);
        let used = systems
            .iter()
            .filter(|s| binary_of(&s.system).is_some_and(|b| connectors::basename(&b) == base))
            .map(|s| SystemRef {
                slug: s.system.slug.clone(),
                name: s.system.name.clone(),
            })
            .collect();
        out.push(ConnectorEntry {
            installed: path.is_some(),
            path: path.map(|p| p.display().to_string()),
            version,
            systems: used,
            connector,
        });
    }
    Ok(Json(out))
}

#[derive(Deserialize, IntoParams)]
pub struct CheckQuery {
    /// The binary a system would run, as a name on `PATH` or a path.
    pub binary: String,
    /// The system's slug; decides the default environment prefix.
    #[serde(default)]
    pub slug: String,
    /// An explicit environment prefix, when the system sets one.
    #[serde(default)]
    pub prefix: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct SettingStatus {
    pub key: String,
    pub kind: SettingKind,
    pub required: bool,
    /// The console or the server's environment carries it.
    pub set: bool,
    /// Where it comes from: `console` or `environment`.
    pub source: Option<String>,
}

/// What the machine says about running one system's connector.
#[derive(Serialize, ToSchema)]
pub struct ConnectorCheck {
    pub installed: bool,
    pub path: Option<String>,
    pub version: Option<String>,
    /// The prefix the system's environment variables carry.
    pub prefix: String,
    /// The type's environment settings and whether each is set; empty for
    /// a binary whomay has no type for.
    pub settings: Vec<SettingStatus>,
    /// Every `BATON_*` name the console holds for the system or the
    /// environment carries under the prefix. Names only.
    pub present: Vec<String>,
    /// Required settings that are not set.
    pub missing: Vec<String>,
}

#[utoipa::path(
    get,
    path = "/api/v1/connectors/check",
    params(CheckQuery),
    responses(
        (status = 200, description = "Whether the binary is present and which of its settings the environment carries", body = ConnectorCheck),
        (status = 403, description = "Admins only", body = ErrorBody),
    )
)]
pub async fn check_connector(
    State(state): State<AppState>,
    _admin: Admin,
    Query(q): Query<CheckQuery>,
) -> Result<Json<ConnectorCheck>, ApiError> {
    let pool = pool(&state)?;
    let org = org(&state)?;
    let prefix = q
        .prefix
        .filter(|p| !p.is_empty())
        .unwrap_or_else(|| default_env_prefix(&q.slug));
    let from_env = catalog::env_names(&prefix);
    let from_console: Vec<String> = match queries::system_by_slug(pool, &q.slug).await? {
        Some(system) => whomay_db::settings::system_values(pool, system.id)
            .await?
            .into_iter()
            .map(|(key, _, _)| key)
            .collect(),
        None => Vec::new(),
    };
    let source = |key: &str| {
        if from_console.iter().any(|k| k == key) {
            Some("console".to_string())
        } else if from_env.iter().any(|k| k == key) {
            Some("environment".to_string())
        } else {
            None
        }
    };
    let mut present: Vec<String> = from_env.clone();
    present.extend(from_console.iter().cloned());
    present.sort();
    present.dedup();
    let types = connectors::all(pool, org).await?;
    let settings: Vec<SettingStatus> = connectors::for_binary(&types, &q.binary)
        .map(|t| {
            t.settings
                .iter()
                .filter(|s| matches!(s.kind, SettingKind::Secret | SettingKind::Env))
                .map(|s| SettingStatus {
                    key: s.key.clone(),
                    kind: s.kind,
                    required: s.required,
                    set: present.contains(&s.key),
                    source: source(&s.key),
                })
                .collect()
        })
        .unwrap_or_default();
    let missing = settings
        .iter()
        .filter(|s| s.required && !s.set)
        .map(|s| s.key.clone())
        .collect();
    let path = catalog::find_binary(&q.binary);
    let version = match &path {
        Some(p) => catalog::version(p).await,
        None => None,
    };
    Ok(Json(ConnectorCheck {
        installed: path.is_some(),
        path: path.map(|p| p.display().to_string()),
        version,
        prefix,
        settings,
        present,
        missing,
    }))
}

/// Checks a type the organisation defines, against the ones that exist.
/// `editing` is the id being updated, which may keep its own slug and binary.
fn normalise(
    mut input: ConnectorInput,
    existing: &[ConnectorType],
    editing: Option<Uuid>,
) -> Result<ConnectorInput, ApiError> {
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
    input.binary = input.binary.trim().to_string();
    if input.binary.is_empty() || input.binary.chars().any(char::is_whitespace) {
        return Err(ApiError::BadRequest(
            "binary must be a name on the server's PATH or a path, without spaces".into(),
        ));
    }
    input.description = input.description.trim().to_string();
    input.docs_url = input.docs_url.filter(|u| !u.trim().is_empty());
    input.notes = input.notes.filter(|n| !n.trim().is_empty());
    input.setup = input
        .setup
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    input.pastes = input
        .pastes
        .iter()
        .map(|p| whomay_db::connectors::ConnectorPaste {
            label: p.label.trim().to_string(),
            text: p.text.trim().to_string(),
        })
        .filter(|p| !p.label.is_empty() && !p.text.is_empty())
        .collect();
    let mut keys = Vec::new();
    for s in &mut input.settings {
        s.key = s.key.trim().to_string();
        s.label = s.label.trim().to_string();
        if s.label.is_empty() {
            s.label = s.key.clone();
        }
        s.help = s.help.take().filter(|h| !h.trim().is_empty());
        s.placeholder = s.placeholder.take().filter(|p| !p.trim().is_empty());
        let ok = match s.kind {
            SettingKind::Secret | SettingKind::Env => {
                s.key.starts_with("BATON_")
                    && s.key
                        .chars()
                        .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
            }
            SettingKind::Arg | SettingKind::Flag => {
                s.key.starts_with("--") && s.key.len() > 2 && !s.key.contains(['=', ' '])
            }
            SettingKind::Config => {
                !s.key.is_empty()
                    && s.key
                        .chars()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
                    && !matches!(s.key.as_str(), "baton" | "privileged_pattern")
            }
        };
        if !ok {
            return Err(ApiError::BadRequest(format!(
                "setting {:?} does not fit its kind: environment settings are BATON_UPPER_CASE, options and flags start with --, config keys are lower_case",
                s.key
            )));
        }
        if keys.contains(&s.key) {
            return Err(ApiError::BadRequest(format!(
                "setting {:?} is listed twice",
                s.key
            )));
        }
        keys.push(s.key.clone());
    }
    for other in existing
        .iter()
        .filter(|t| t.id.is_none() || t.id != editing)
    {
        if other.slug == input.slug {
            return Err(ApiError::Conflict(format!(
                "a connector type named {} already exists",
                input.slug
            )));
        }
        if connectors::basename(&other.binary) == connectors::basename(&input.binary) {
            return Err(ApiError::Conflict(format!(
                "{} already runs through {}",
                other.name, other.binary
            )));
        }
    }
    Ok(input)
}

#[utoipa::path(
    post,
    path = "/api/v1/connectors",
    request_body = ConnectorInput,
    responses(
        (status = 201, description = "Connector type defined", body = ConnectorType),
        (status = 400, description = "Invalid slug, binary or setting", body = ErrorBody),
        (status = 409, description = "Slug or binary taken", body = ErrorBody),
    )
)]
pub async fn create_connector(
    State(state): State<AppState>,
    _admin: Admin,
    Json(input): Json<ConnectorInput>,
) -> Result<(StatusCode, Json<ConnectorType>), ApiError> {
    let pool = pool(&state)?;
    let org = org(&state)?;
    let existing = connectors::all(pool, org).await?;
    let input = normalise(input, &existing, None)?;
    let created = connectors::create_custom(pool, org, &input).await?;
    Ok((StatusCode::CREATED, Json(created)))
}

#[utoipa::path(
    put,
    path = "/api/v1/connectors/{id}",
    params(("id" = Uuid, Path, description = "Connector type id")),
    request_body = ConnectorInput,
    responses(
        (status = 200, description = "Connector type updated", body = ConnectorType),
        (status = 400, description = "Invalid binary or setting", body = ErrorBody),
        (status = 404, description = "Unknown or built-in type", body = ErrorBody),
        (status = 409, description = "Binary taken", body = ErrorBody),
    )
)]
pub async fn update_connector(
    State(state): State<AppState>,
    _admin: Admin,
    Path(id): Path<Uuid>,
    Json(input): Json<ConnectorInput>,
) -> Result<Json<ConnectorType>, ApiError> {
    let pool = pool(&state)?;
    let org = org(&state)?;
    let existing = connectors::all(pool, org).await?;
    let current = existing
        .iter()
        .find(|t| t.id == Some(id))
        .ok_or_else(|| ApiError::NotFound("no such connector type".into()))?;
    let mut input = normalise(input, &existing, Some(id))?;
    input.slug = current.slug.clone();
    let updated = connectors::update_custom(pool, id, &input)
        .await?
        .ok_or_else(|| ApiError::NotFound("no such connector type".into()))?;
    Ok(Json(updated))
}

#[utoipa::path(
    delete,
    path = "/api/v1/connectors/{id}",
    params(("id" = Uuid, Path, description = "Connector type id")),
    responses(
        (status = 204, description = "Connector type removed; systems using it keep running as a plain Baton connector"),
        (status = 404, description = "Unknown or built-in type", body = ErrorBody),
    )
)]
pub async fn delete_connector(
    State(state): State<AppState>,
    _admin: Admin,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    let pool = pool(&state)?;
    if connectors::delete_custom(pool, id).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::NotFound("no such connector type".into()))
    }
}
