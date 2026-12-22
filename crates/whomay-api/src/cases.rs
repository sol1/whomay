//! Lifecycle cases (ADR-0020): what a joiner, mover, leaver or suspender
//! needs done, handed out and tracked to zero. Today only the leaver
//! opens; the other kinds list whomay's prompts.

use axum::{
    Json,
    extract::{Path, Query, State},
};
use serde::{Deserialize, Serialize};
use time::Date;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;
use whomay_db::cases::{
    self, Case, CaseItem, CaseKind, ItemAction, KindSummary, NewCase, OpenError, Prompt,
};

use crate::auth::{CurrentUser, Operator};
use crate::{ApiError, AppState, ErrorBody, org, pool};

#[derive(Deserialize, IntoParams)]
pub struct CasesQuery {
    /// One workflow; omit for every kind.
    pub kind: Option<CaseKind>,
    /// `open` or `closed`; omit for both.
    pub status: Option<String>,
}

fn status_filter(status: Option<&str>) -> Result<Option<&str>, ApiError> {
    match status.map(str::trim) {
        None | Some("") => Ok(None),
        Some(s @ ("open" | "closed")) => Ok(Some(s)),
        Some(_) => Err(ApiError::BadRequest("status must be open or closed".into())),
    }
}

#[utoipa::path(
    get,
    path = "/api/v1/cases",
    params(CasesQuery),
    responses((status = 200, description = "Cases, open first", body = Vec<Case>))
)]
pub async fn list_cases(
    State(state): State<AppState>,
    Query(q): Query<CasesQuery>,
) -> Result<Json<Vec<Case>>, ApiError> {
    let pool = pool(&state)?;
    let status = status_filter(q.status.as_deref())?;
    Ok(Json(
        cases::list_cases(pool, org(&state)?, q.kind, status).await?,
    ))
}

/// `/api/v1/leavers`, kept one release: the leaver cases only.
pub async fn list_leavers(
    State(state): State<AppState>,
    Query(q): Query<CasesQuery>,
) -> Result<Json<Vec<Case>>, ApiError> {
    let pool = pool(&state)?;
    let status = status_filter(q.status.as_deref())?;
    Ok(Json(
        cases::list_cases(pool, org(&state)?, Some(CaseKind::Leaver), status).await?,
    ))
}

#[derive(Deserialize, ToSchema)]
pub struct OpenCase {
    /// Only `leaver` opens today.
    pub kind: CaseKind,
    pub identity_id: Uuid,
    /// The last day, as `YYYY-MM-DD`.
    pub effective_at: Option<String>,
    pub note: Option<String>,
    /// Apps with no backing to list as steps a person confirms.
    #[serde(default)]
    pub manual_apps: Vec<Uuid>,
}

#[utoipa::path(
    post,
    path = "/api/v1/cases",
    request_body = OpenCase,
    responses(
        (status = 200, description = "The case, filled with what the person holds now", body = Case),
        (status = 400, description = "A kind that does not open yet, or a bad date", body = ErrorBody),
        (status = 404, description = "Unknown person", body = ErrorBody),
        (status = 409, description = "The person already has an open case of that kind", body = ErrorBody),
    )
)]
pub async fn open_case(
    State(state): State<AppState>,
    op: Operator,
    Json(body): Json<OpenCase>,
) -> Result<Json<Case>, ApiError> {
    let pool = pool(&state)?;
    let effective_at = match body.effective_at.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(s) => Some(
            Date::parse(s, time::macros::format_description!("[year]-[month]-[day]"))
                .map_err(|_| ApiError::BadRequest("the date must be YYYY-MM-DD".into()))?,
        ),
    };
    let note = body
        .note
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty());
    let new = NewCase {
        kind: body.kind,
        identity_id: body.identity_id,
        effective_at,
        note,
        manual_apps: &body.manual_apps,
    };
    match cases::open(pool, org(&state)?, new, op.0.id, &op.0.username).await {
        Ok(case) => Ok(Json(case)),
        Err(OpenError::NotYet) => Err(ApiError::BadRequest(OpenError::NotYet.to_string())),
        Err(OpenError::UnknownPerson) => Err(ApiError::NotFound("person".into())),
        Err(e @ OpenError::AlreadyOpen(_)) => Err(ApiError::Conflict(e.to_string())),
        Err(OpenError::Db(e)) => Err(e.into()),
    }
}

#[utoipa::path(
    get,
    path = "/api/v1/cases/mine",
    responses((status = 200, description = "Open items waiting on the signed-in user; for operators, also the ones nobody owns", body = Vec<CaseItem>))
)]
pub async fn my_case_items(
    State(state): State<AppState>,
    user: CurrentUser,
) -> Result<Json<Vec<CaseItem>>, ApiError> {
    let pool = pool(&state)?;
    let org_id = org(&state)?;
    let mut out = match user.0.identity_id {
        Some(me) => cases::open_items(pool, org_id, Some(me)).await?,
        None => vec![],
    };
    if user.0.role.operates() {
        out.extend(cases::open_items(pool, org_id, None).await?);
    }
    Ok(Json(out))
}

#[utoipa::path(
    get,
    path = "/api/v1/cases/summary",
    responses((status = 200, description = "Per kind: open cases, and people whomay points at who have none", body = Vec<KindSummary>))
)]
pub async fn case_summary(
    State(state): State<AppState>,
) -> Result<Json<Vec<KindSummary>>, ApiError> {
    let pool = pool(&state)?;
    Ok(Json(cases::summary(pool, org(&state)?).await?))
}

#[derive(Deserialize, IntoParams)]
pub struct PromptsQuery {
    pub kind: CaseKind,
}

#[utoipa::path(
    get,
    path = "/api/v1/cases/prompts",
    params(PromptsQuery),
    responses((status = 200, description = "People a kind of case may be about, who have none", body = Vec<Prompt>))
)]
pub async fn case_prompts(
    State(state): State<AppState>,
    Query(q): Query<PromptsQuery>,
) -> Result<Json<Vec<Prompt>>, ApiError> {
    let pool = pool(&state)?;
    Ok(Json(cases::prompts(pool, org(&state)?, q.kind).await?))
}

#[derive(Serialize, ToSchema)]
pub struct CaseDetail {
    pub case: Case,
    pub items: Vec<CaseItem>,
}

#[utoipa::path(
    get,
    path = "/api/v1/cases/{id}",
    params(("id" = Uuid, Path, description = "Case id")),
    responses(
        (status = 200, description = "The case and every item in it", body = CaseDetail),
        (status = 404, description = "Unknown case", body = ErrorBody),
    )
)]
pub async fn case_detail(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<CaseDetail>, ApiError> {
    let pool = pool(&state)?;
    let case = cases::case(pool, id)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("case {id}")))?;
    let items = cases::case_items(pool, id).await?;
    Ok(Json(CaseDetail { case, items }))
}

#[derive(Deserialize, ToSchema)]
pub struct CloseCase {
    /// Why it is closed with things still in it.
    pub note: Option<String>,
}

#[utoipa::path(
    post,
    path = "/api/v1/cases/{id}/close",
    params(("id" = Uuid, Path, description = "Case id")),
    request_body = CloseCase,
    responses(
        (status = 200, description = "Case closed; what is left stays as it is", body = Case),
        (status = 404, description = "Unknown or already closed case", body = ErrorBody),
    )
)]
pub async fn close_case(
    State(state): State<AppState>,
    op: Operator,
    Path(id): Path<Uuid>,
    Json(body): Json<CloseCase>,
) -> Result<Json<Case>, ApiError> {
    let pool = pool(&state)?;
    let note = body
        .note
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty());
    if !cases::close_case(pool, id, op.0.id, note).await? {
        return Err(ApiError::NotFound("open case".into()));
    }
    cases::case(pool, id)
        .await?
        .map(Json)
        .ok_or_else(|| ApiError::NotFound(format!("case {id}")))
}

#[derive(Deserialize, ToSchema)]
pub struct Act {
    /// `manual`: done by hand; on an account or grant the next sync
    /// confirms, on a manual app this is the clearing. `kept`: it stays on
    /// purpose.
    pub action: ItemAction,
    pub note: Option<String>,
}

#[utoipa::path(
    post,
    path = "/api/v1/cases/items/{id}/act",
    params(("id" = Uuid, Path, description = "Item id")),
    request_body = Act,
    responses(
        (status = 200, description = "Recorded", body = CaseItem),
        (status = 400, description = "Revoking is done through the revoke route", body = ErrorBody),
        (status = 403, description = "Not yours to decide", body = ErrorBody),
        (status = 404, description = "Unknown item, or its case is closed", body = ErrorBody),
    )
)]
pub async fn act_on_case_item(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
    Json(body): Json<Act>,
) -> Result<Json<CaseItem>, ApiError> {
    let pool = pool(&state)?;
    if body.action == ItemAction::Revoked {
        return Err(ApiError::BadRequest(
            "to have whomay revoke it, use the revoke route".into(),
        ));
    }
    // Operators act on anything; everyone else only on what is theirs.
    let only = if user.0.role.operates() {
        None
    } else {
        match user.0.identity_id {
            Some(me) => Some(me),
            None => return Err(ApiError::Forbidden),
        }
    };
    let note = body
        .note
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty());
    if !cases::act(pool, id, body.action, note, user.0.id, only).await? {
        if cases::item(pool, id).await?.is_none() {
            return Err(ApiError::NotFound(format!("case item {id}")));
        }
        return Err(ApiError::Forbidden);
    }
    cases::item(pool, id)
        .await?
        .map(Json)
        .ok_or_else(|| ApiError::NotFound(format!("case item {id}")))
}

/// Asks the connector to take one grant item away and records the
/// outcome on the item.
async fn revoke(pool: &whomay_db::PgPool, item: &CaseItem, op: &Operator) -> Result<(), ApiError> {
    let (Some(grant_id), Some(system)) = (item.grant_id, &item.system) else {
        return Err(ApiError::BadRequest(
            "only grants can be revoked through the connector; remove the account, or do the manual step, by hand".into(),
        ));
    };
    if item.cleared {
        return Err(ApiError::BadRequest("it is already gone".into()));
    }
    let system = crate::system(pool, &system.slug).await?;
    if !system.provisioning {
        return Err(ApiError::BadRequest(format!(
            "whomay may not make changes in {}; turn provisioning on for the source, or remove it there by hand",
            system.name
        )));
    }
    match whomay_sync::provision::revoke(pool, &system, grant_id).await {
        Ok(()) => {
            let note = format!("revoke sent by {}", op.0.username);
            cases::act(
                pool,
                item.id,
                ItemAction::Revoked,
                Some(&note),
                op.0.id,
                None,
            )
            .await?;
            Ok(())
        }
        Err(e) => {
            cases::record_error(pool, item.id, &e.to_string()).await?;
            Err(ApiError::Upstream(e.to_string()))
        }
    }
}

#[utoipa::path(
    post,
    path = "/api/v1/cases/items/{id}/revoke",
    params(("id" = Uuid, Path, description = "Item id")),
    responses(
        (status = 200, description = "The connector was asked to take the grant away; the next sync confirms", body = CaseItem),
        (status = 400, description = "Not a grant, already gone, or provisioning off", body = ErrorBody),
        (status = 404, description = "Unknown item", body = ErrorBody),
        (status = 502, description = "The connector refused or failed", body = ErrorBody),
    )
)]
pub async fn revoke_case_item(
    State(state): State<AppState>,
    op: Operator,
    Path(id): Path<Uuid>,
) -> Result<Json<CaseItem>, ApiError> {
    let pool = pool(&state)?;
    let item = cases::item(pool, id)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("case item {id}")))?;
    revoke(pool, &item, &op).await?;
    cases::item(pool, id)
        .await?
        .map(Json)
        .ok_or_else(|| ApiError::NotFound(format!("case item {id}")))
}

#[derive(Serialize, ToSchema)]
pub struct RevokedAll {
    /// Grants the connectors were asked to take away.
    pub sent: usize,
    /// Grants whose revoke failed; each item carries its error.
    pub failed: usize,
    /// Open items whomay cannot touch: accounts, manual steps, and grants
    /// in sources without provisioning.
    pub left: usize,
}

#[utoipa::path(
    post,
    path = "/api/v1/cases/{id}/revoke-all",
    params(("id" = Uuid, Path, description = "Case id")),
    responses(
        (status = 200, description = "Every open grant whomay may revoke was sent to its connector", body = RevokedAll),
        (status = 404, description = "Unknown case", body = ErrorBody),
    )
)]
pub async fn revoke_case(
    State(state): State<AppState>,
    op: Operator,
    Path(id): Path<Uuid>,
) -> Result<Json<RevokedAll>, ApiError> {
    let pool = pool(&state)?;
    if cases::case(pool, id).await?.is_none() {
        return Err(ApiError::NotFound(format!("case {id}")));
    }
    let mut out = RevokedAll {
        sent: 0,
        failed: 0,
        left: 0,
    };
    for item in cases::case_items(pool, id).await? {
        if item.cleared || item.action.is_some() {
            continue;
        }
        if !item.provisionable {
            out.left += 1;
            continue;
        }
        match revoke(pool, &item, &op).await {
            Ok(()) => out.sent += 1,
            Err(ApiError::Upstream(error)) => {
                tracing::warn!(item = %item.id, %error, "case revoke failed");
                out.failed += 1;
            }
            Err(e) => return Err(e),
        }
    }
    Ok(Json(out))
}
