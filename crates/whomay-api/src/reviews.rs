//! Access reviews: campaigns, the items in them, and decisions.

use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;
use whomay_db::reviews::{self, Campaign, Decision, ReviewItem, ReviewKind};
use whomay_db::users::Role;

use crate::auth::{Admin, CurrentUser};
use crate::{ApiError, AppState, ErrorBody, org, pool};

#[utoipa::path(
    get,
    path = "/api/v1/reviews",
    responses((status = 200, description = "Review campaigns, open first", body = Vec<Campaign>))
)]
pub async fn list_campaigns(
    State(state): State<AppState>,
) -> Result<Json<Vec<Campaign>>, ApiError> {
    let pool = pool(&state)?;
    Ok(Json(reviews::list_campaigns(pool, org(&state)?).await?))
}

#[derive(Deserialize, ToSchema)]
pub struct CreateCampaign {
    pub name: String,
    pub kind: ReviewKind,
    /// Slug of the one system to review; omit for every system.
    pub system: Option<String>,
    /// Only grants held by privileged accounts.
    #[serde(default)]
    pub privileged_only: bool,
    /// When decisions are wanted by (RFC 3339).
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub due_at: Option<time::OffsetDateTime>,
}

#[utoipa::path(
    post,
    path = "/api/v1/reviews",
    request_body = CreateCampaign,
    responses(
        (status = 201, description = "Campaign opened with an item per current grant in scope", body = Campaign),
        (status = 400, description = "Empty name", body = ErrorBody),
        (status = 404, description = "Unknown system", body = ErrorBody),
    )
)]
pub async fn create_campaign(
    State(state): State<AppState>,
    admin: Admin,
    Json(body): Json<CreateCampaign>,
) -> Result<(StatusCode, Json<Campaign>), ApiError> {
    let pool = pool(&state)?;
    let org_id = org(&state)?;
    let name = body.name.trim();
    if name.is_empty() {
        return Err(ApiError::BadRequest("a campaign needs a name".into()));
    }
    let system_id = match body
        .system
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(slug) => Some(crate::system(pool, slug).await?.id),
        None => None,
    };
    let campaign = reviews::create_campaign(
        pool,
        org_id,
        name,
        body.kind,
        system_id,
        body.privileged_only,
        body.due_at,
        admin.0.id,
    )
    .await?;
    Ok((StatusCode::CREATED, Json(campaign)))
}

#[derive(Deserialize, IntoParams)]
pub struct ItemsQuery {
    /// Only items for this reviewer; `none` for the unassigned ones.
    pub reviewer: Option<String>,
    /// Only items still pending.
    #[serde(default)]
    pub pending: bool,
}

#[derive(Serialize, ToSchema)]
pub struct CampaignDetail {
    pub campaign: Campaign,
    pub items: Vec<ReviewItem>,
}

#[utoipa::path(
    get,
    path = "/api/v1/reviews/{id}",
    params(("id" = Uuid, Path, description = "Campaign id"), ItemsQuery),
    responses(
        (status = 200, description = "The campaign and its items", body = CampaignDetail),
        (status = 404, description = "Unknown campaign", body = ErrorBody),
    )
)]
pub async fn campaign_detail(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Query(q): Query<ItemsQuery>,
) -> Result<Json<CampaignDetail>, ApiError> {
    let pool = pool(&state)?;
    let campaign = reviews::campaign(pool, id)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("campaign {id}")))?;
    let reviewer = match q.reviewer.as_deref() {
        None | Some("") => None,
        Some("none") => Some(None),
        Some(r) => Some(Some(r.parse::<Uuid>().map_err(|_| {
            ApiError::BadRequest("reviewer must be a person id or none".into())
        })?)),
    };
    let items = reviews::campaign_items(pool, id, reviewer, q.pending).await?;
    Ok(Json(CampaignDetail { campaign, items }))
}

#[utoipa::path(
    get,
    path = "/api/v1/reviews/mine",
    responses((status = 200, description = "Pending items waiting on the signed-in user, across open campaigns", body = Vec<ReviewItem>))
)]
pub async fn my_reviews(
    State(state): State<AppState>,
    user: CurrentUser,
) -> Result<Json<Vec<ReviewItem>>, ApiError> {
    let pool = pool(&state)?;
    match user.0.identity_id {
        Some(me) => Ok(Json(reviews::items_for_reviewer(pool, me).await?)),
        None => Ok(Json(vec![])),
    }
}

#[utoipa::path(
    post,
    path = "/api/v1/reviews/{id}/close",
    params(("id" = Uuid, Path, description = "Campaign id")),
    responses(
        (status = 200, description = "Campaign closed; pending items stay pending", body = Campaign),
        (status = 404, description = "Unknown or already closed campaign", body = ErrorBody),
    )
)]
pub async fn close_campaign(
    State(state): State<AppState>,
    admin: Admin,
    Path(id): Path<Uuid>,
) -> Result<Json<Campaign>, ApiError> {
    let pool = pool(&state)?;
    if !reviews::close_campaign(pool, id, admin.0.id).await? {
        return Err(ApiError::NotFound("open campaign".into()));
    }
    reviews::campaign(pool, id)
        .await?
        .map(Json)
        .ok_or_else(|| ApiError::NotFound(format!("campaign {id}")))
}

#[derive(Deserialize, ToSchema)]
pub struct Decide {
    pub ids: Vec<Uuid>,
    /// `keep` or `remove`.
    pub decision: Decision,
    pub note: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct Decided {
    /// Items that changed. Fewer than asked means some were not yours to
    /// decide, or their campaign is closed.
    pub changed: usize,
}

#[utoipa::path(
    post,
    path = "/api/v1/reviews/decide",
    request_body = Decide,
    responses(
        (status = 200, description = "Decisions recorded", body = Decided),
        (status = 400, description = "Pending is not a decision", body = ErrorBody),
    )
)]
pub async fn decide_items(
    State(state): State<AppState>,
    user: CurrentUser,
    Json(body): Json<Decide>,
) -> Result<Json<Decided>, ApiError> {
    let pool = pool(&state)?;
    if body.decision == Decision::Pending {
        return Err(ApiError::BadRequest("decide keep or remove".into()));
    }
    if body.ids.is_empty() || body.ids.len() > 1000 {
        return Err(ApiError::BadRequest(
            "between 1 and 1000 items at a time".into(),
        ));
    }
    // Admins decide anything; everyone else only what is assigned to them.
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
    let changed = reviews::decide(pool, &body.ids, body.decision, note, user.0.id, only).await?;
    Ok(Json(Decided { changed }))
}

#[utoipa::path(
    post,
    path = "/api/v1/reviews/items/{id}/revoke",
    params(("id" = Uuid, Path, description = "Review item id")),
    responses(
        (status = 200, description = "The connector was asked to take the grant away; the next sync confirms", body = ReviewItem),
        (status = 400, description = "Not decided as remove, already gone, or provisioning off", body = ErrorBody),
        (status = 404, description = "Unknown item", body = ErrorBody),
        (status = 502, description = "The connector refused or failed", body = ErrorBody),
    )
)]
pub async fn revoke_item(
    State(state): State<AppState>,
    admin: Admin,
    Path(id): Path<Uuid>,
) -> Result<Json<ReviewItem>, ApiError> {
    let pool = pool(&state)?;
    let item = reviews::item(pool, id)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("review item {id}")))?;
    if item.decision != Decision::Remove {
        return Err(ApiError::BadRequest(
            "only a grant decided as remove can be revoked".into(),
        ));
    }
    if !item.held {
        return Err(ApiError::BadRequest("the grant is already gone".into()));
    }
    let system = crate::system(pool, &item.system.slug).await?;
    if !system.provisioning {
        return Err(ApiError::BadRequest(format!(
            "whomay may not make changes in {}; turn provisioning on for the system, or remove it there by hand",
            system.name
        )));
    }
    whomay_sync::provision::revoke(pool, &system, item.grant_id)
        .await
        .map_err(|e| ApiError::Upstream(e.to_string()))?;
    let note = format!("revoke sent by {}", admin.0.username);
    reviews::decide(pool, &[id], Decision::Remove, Some(&note), admin.0.id, None).await?;
    reviews::item(pool, id)
        .await?
        .map(Json)
        .ok_or_else(|| ApiError::NotFound(format!("review item {id}")))
}
