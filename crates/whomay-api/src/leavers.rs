//! Leaver cases: what somebody who has left still holds, and getting it
//! removed.

use axum::{
    Json,
    extract::{Path, Query, State},
};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;
use whomay_db::leavers::{self, ItemAction, LeaverCase, LeaverItem};
use whomay_db::users::Role;

use crate::auth::{Admin, CurrentUser};
use crate::{ApiError, AppState, ErrorBody, org, pool};

#[derive(Deserialize, IntoParams)]
pub struct CasesQuery {
    /// `open` or `closed`; omit for both.
    pub status: Option<String>,
}

#[utoipa::path(
    get,
    path = "/api/v1/leavers",
    params(CasesQuery),
    responses((status = 200, description = "Leaver cases, open first", body = Vec<LeaverCase>))
)]
pub async fn list_cases(
    State(state): State<AppState>,
    Query(q): Query<CasesQuery>,
) -> Result<Json<Vec<LeaverCase>>, ApiError> {
    let pool = pool(&state)?;
    let status = match q.status.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(s @ ("open" | "closed")) => Some(s),
        Some(_) => return Err(ApiError::BadRequest("status must be open or closed".into())),
    };
    Ok(Json(leavers::list_cases(pool, org(&state)?, status).await?))
}

#[utoipa::path(
    get,
    path = "/api/v1/leavers/mine",
    responses((status = 200, description = "Open items waiting on the signed-in user; for admins, also the ones nobody owns", body = Vec<LeaverItem>))
)]
pub async fn my_leaver_items(
    State(state): State<AppState>,
    user: CurrentUser,
) -> Result<Json<Vec<LeaverItem>>, ApiError> {
    let pool = pool(&state)?;
    let org_id = org(&state)?;
    let mut out = match user.0.identity_id {
        Some(me) => leavers::open_items(pool, org_id, Some(me)).await?,
        None => vec![],
    };
    if user.0.role == Role::Admin {
        out.extend(leavers::open_items(pool, org_id, None).await?);
    }
    Ok(Json(out))
}

#[derive(Serialize, ToSchema)]
pub struct CaseDetail {
    pub case: LeaverCase,
    pub items: Vec<LeaverItem>,
}

#[utoipa::path(
    get,
    path = "/api/v1/leavers/{id}",
    params(("id" = Uuid, Path, description = "Case id")),
    responses(
        (status = 200, description = "The case and every account and grant in it", body = CaseDetail),
        (status = 404, description = "Unknown case", body = ErrorBody),
    )
)]
pub async fn case_detail(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<CaseDetail>, ApiError> {
    let pool = pool(&state)?;
    let case = leavers::case(pool, id)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("leaver case {id}")))?;
    let items = leavers::case_items(pool, id).await?;
    Ok(Json(CaseDetail { case, items }))
}

#[derive(Deserialize, ToSchema)]
pub struct CloseCase {
    /// Why it is closed with things still in it.
    pub note: Option<String>,
}

#[utoipa::path(
    post,
    path = "/api/v1/leavers/{id}/close",
    params(("id" = Uuid, Path, description = "Case id")),
    request_body = CloseCase,
    responses(
        (status = 200, description = "Case closed; what is left stays as it is", body = LeaverCase),
        (status = 404, description = "Unknown or already closed case", body = ErrorBody),
    )
)]
pub async fn close_case(
    State(state): State<AppState>,
    admin: Admin,
    Path(id): Path<Uuid>,
    Json(body): Json<CloseCase>,
) -> Result<Json<LeaverCase>, ApiError> {
    let pool = pool(&state)?;
    let note = body
        .note
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty());
    if !leavers::close_case(pool, id, admin.0.id, note).await? {
        return Err(ApiError::NotFound("open leaver case".into()));
    }
    leavers::case(pool, id)
        .await?
        .map(Json)
        .ok_or_else(|| ApiError::NotFound(format!("leaver case {id}")))
}

#[derive(Deserialize, ToSchema)]
pub struct Act {
    /// `manual`: removed by hand, the next sync confirms. `kept`: it stays
    /// on purpose.
    pub action: ItemAction,
    pub note: Option<String>,
}

#[utoipa::path(
    post,
    path = "/api/v1/leavers/items/{id}/act",
    params(("id" = Uuid, Path, description = "Item id")),
    request_body = Act,
    responses(
        (status = 200, description = "Recorded", body = LeaverItem),
        (status = 400, description = "Revoking is done through the revoke route", body = ErrorBody),
        (status = 403, description = "Not yours to decide", body = ErrorBody),
        (status = 404, description = "Unknown item, or its case is closed", body = ErrorBody),
    )
)]
pub async fn act_on_item(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
    Json(body): Json<Act>,
) -> Result<Json<LeaverItem>, ApiError> {
    let pool = pool(&state)?;
    if body.action == ItemAction::Revoked {
        return Err(ApiError::BadRequest(
            "to have whomay revoke it, use the revoke route".into(),
        ));
    }
    // Admins act on anything; everyone else only on what is theirs.
    let only = if user.0.role == Role::Admin {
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
    if !leavers::act(pool, id, body.action, note, user.0.id, only).await? {
        if leavers::item(pool, id).await?.is_none() {
            return Err(ApiError::NotFound(format!("leaver item {id}")));
        }
        return Err(ApiError::Forbidden);
    }
    leavers::item(pool, id)
        .await?
        .map(Json)
        .ok_or_else(|| ApiError::NotFound(format!("leaver item {id}")))
}

/// Asks the connector to take one grant item away and records the
/// outcome on the item.
async fn revoke(
    pool: &whomay_db::PgPool,
    item: &LeaverItem,
    admin: &Admin,
) -> Result<(), ApiError> {
    let Some(grant_id) = item.grant_id else {
        return Err(ApiError::BadRequest(
            "only grants can be revoked through the connector; remove the account by hand".into(),
        ));
    };
    if item.cleared {
        return Err(ApiError::BadRequest("it is already gone".into()));
    }
    let system = crate::system(pool, &item.system.slug).await?;
    if !system.provisioning {
        return Err(ApiError::BadRequest(format!(
            "whomay may not make changes in {}; turn provisioning on for the system, or remove it there by hand",
            system.name
        )));
    }
    match whomay_sync::provision::revoke(pool, &system, grant_id).await {
        Ok(()) => {
            let note = format!("revoke sent by {}", admin.0.username);
            leavers::act(
                pool,
                item.id,
                ItemAction::Revoked,
                Some(&note),
                admin.0.id,
                None,
            )
            .await?;
            Ok(())
        }
        Err(e) => {
            leavers::record_error(pool, item.id, &e.to_string()).await?;
            Err(ApiError::Upstream(e.to_string()))
        }
    }
}

#[utoipa::path(
    post,
    path = "/api/v1/leavers/items/{id}/revoke",
    params(("id" = Uuid, Path, description = "Item id")),
    responses(
        (status = 200, description = "The connector was asked to take the grant away; the next sync confirms", body = LeaverItem),
        (status = 400, description = "An account item, already gone, or provisioning off", body = ErrorBody),
        (status = 404, description = "Unknown item", body = ErrorBody),
        (status = 502, description = "The connector refused or failed", body = ErrorBody),
    )
)]
pub async fn revoke_leaver_item(
    State(state): State<AppState>,
    admin: Admin,
    Path(id): Path<Uuid>,
) -> Result<Json<LeaverItem>, ApiError> {
    let pool = pool(&state)?;
    let item = leavers::item(pool, id)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("leaver item {id}")))?;
    revoke(pool, &item, &admin).await?;
    leavers::item(pool, id)
        .await?
        .map(Json)
        .ok_or_else(|| ApiError::NotFound(format!("leaver item {id}")))
}

#[derive(Serialize, ToSchema)]
pub struct RevokedAll {
    /// Grants the connectors were asked to take away.
    pub sent: usize,
    /// Grants whose revoke failed; each item carries its error.
    pub failed: usize,
    /// Open items whomay cannot touch: accounts, and grants in systems
    /// without provisioning.
    pub left: usize,
}

#[utoipa::path(
    post,
    path = "/api/v1/leavers/{id}/revoke-all",
    params(("id" = Uuid, Path, description = "Case id")),
    responses(
        (status = 200, description = "Every open grant whomay may revoke was sent to its connector", body = RevokedAll),
        (status = 404, description = "Unknown case", body = ErrorBody),
    )
)]
pub async fn revoke_case(
    State(state): State<AppState>,
    admin: Admin,
    Path(id): Path<Uuid>,
) -> Result<Json<RevokedAll>, ApiError> {
    let pool = pool(&state)?;
    if leavers::case(pool, id).await?.is_none() {
        return Err(ApiError::NotFound(format!("leaver case {id}")));
    }
    let mut out = RevokedAll {
        sent: 0,
        failed: 0,
        left: 0,
    };
    for item in leavers::case_items(pool, id).await? {
        if item.cleared || item.action.is_some() {
            continue;
        }
        if !item.provisionable {
            out.left += 1;
            continue;
        }
        match revoke(pool, &item, &admin).await {
            Ok(()) => out.sent += 1,
            Err(ApiError::Upstream(error)) => {
                tracing::warn!(item = %item.id, %error, "leaver revoke failed");
                out.failed += 1;
            }
            Err(e) => return Err(e),
        }
    }
    Ok(Json(out))
}
