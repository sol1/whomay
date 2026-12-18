//! Groups of console users: a group carries a role and maps to the
//! identity provider's groups. Admins manage them.

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use uuid::Uuid;
use whomay_db::groups::{self, GroupInput, GroupMember, GroupRow};
use whomay_db::users;

use crate::auth::Admin;
use crate::{ApiError, AppState, ErrorBody, org, pool};

#[utoipa::path(
    get,
    path = "/api/v1/groups",
    responses(
        (status = 200, description = "Groups, with their role, provider names and member counts", body = Vec<GroupRow>),
        (status = 403, description = "Admins only", body = ErrorBody),
    )
)]
pub async fn list_groups(
    State(state): State<AppState>,
    _admin: Admin,
) -> Result<Json<Vec<GroupRow>>, ApiError> {
    Ok(Json(groups::list(pool(&state)?, org(&state)?).await?))
}

fn check(input: &GroupInput) -> Result<(), ApiError> {
    if input.name.trim().is_empty() || groups::slug_of(&input.name).is_empty() {
        return Err(ApiError::BadRequest(
            "a group needs a name with a letter or digit in it".into(),
        ));
    }
    Ok(())
}

async fn taken(
    pool: &whomay_db::PgPool,
    org_id: Uuid,
    input: &GroupInput,
    editing: Option<Uuid>,
) -> Result<(), ApiError> {
    let slug = groups::slug_of(&input.name);
    if groups::list(pool, org_id)
        .await?
        .iter()
        .any(|g| g.slug == slug && Some(g.id) != editing)
    {
        return Err(ApiError::Conflict(format!(
            "a group named {} already exists",
            input.name.trim()
        )));
    }
    Ok(())
}

#[utoipa::path(
    post,
    path = "/api/v1/groups",
    request_body = GroupInput,
    responses(
        (status = 201, description = "Group created", body = GroupRow),
        (status = 400, description = "No usable name", body = ErrorBody),
        (status = 409, description = "Name taken", body = ErrorBody),
    )
)]
pub async fn create_group(
    State(state): State<AppState>,
    _admin: Admin,
    Json(input): Json<GroupInput>,
) -> Result<(StatusCode, Json<GroupRow>), ApiError> {
    let pool = pool(&state)?;
    let org = org(&state)?;
    check(&input)?;
    taken(pool, org, &input, None).await?;
    Ok((
        StatusCode::CREATED,
        Json(groups::create(pool, org, &input).await?),
    ))
}

#[utoipa::path(
    put,
    path = "/api/v1/groups/{id}",
    params(("id" = Uuid, Path, description = "Group id")),
    request_body = GroupInput,
    responses(
        (status = 200, description = "Group updated", body = GroupRow),
        (status = 404, description = "Unknown group", body = ErrorBody),
        (status = 409, description = "Name taken", body = ErrorBody),
    )
)]
pub async fn update_group(
    State(state): State<AppState>,
    _admin: Admin,
    Path(id): Path<Uuid>,
    Json(input): Json<GroupInput>,
) -> Result<Json<GroupRow>, ApiError> {
    let pool = pool(&state)?;
    let org = org(&state)?;
    check(&input)?;
    taken(pool, org, &input, Some(id)).await?;
    groups::update(pool, id, &input)
        .await?
        .map(Json)
        .ok_or_else(|| ApiError::NotFound("no such group".into()))
}

#[utoipa::path(
    delete,
    path = "/api/v1/groups/{id}",
    params(("id" = Uuid, Path, description = "Group id")),
    responses(
        (status = 204, description = "Group removed; its members keep their own roles"),
        (status = 404, description = "Unknown group", body = ErrorBody),
    )
)]
pub async fn delete_group(
    State(state): State<AppState>,
    _admin: Admin,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    if groups::delete(pool(&state)?, id).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::NotFound("no such group".into()))
    }
}

#[utoipa::path(
    get,
    path = "/api/v1/groups/{id}/members",
    params(("id" = Uuid, Path, description = "Group id")),
    responses(
        (status = 200, description = "Members and how each got there", body = Vec<GroupMember>),
        (status = 404, description = "Unknown group", body = ErrorBody),
    )
)]
pub async fn group_members(
    State(state): State<AppState>,
    _admin: Admin,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<GroupMember>>, ApiError> {
    let pool = pool(&state)?;
    groups::get(pool, id)
        .await?
        .ok_or_else(|| ApiError::NotFound("no such group".into()))?;
    Ok(Json(groups::members(pool, id).await?))
}

#[utoipa::path(
    put,
    path = "/api/v1/groups/{id}/members/{user_id}",
    params(
        ("id" = Uuid, Path, description = "Group id"),
        ("user_id" = Uuid, Path, description = "User id"),
    ),
    responses(
        (status = 200, description = "Added; the members now", body = Vec<GroupMember>),
        (status = 404, description = "Unknown group or user", body = ErrorBody),
    )
)]
pub async fn add_group_member(
    State(state): State<AppState>,
    _admin: Admin,
    Path((id, user_id)): Path<(Uuid, Uuid)>,
) -> Result<Json<Vec<GroupMember>>, ApiError> {
    let pool = pool(&state)?;
    groups::get(pool, id)
        .await?
        .ok_or_else(|| ApiError::NotFound("no such group".into()))?;
    users::user_by_id(pool, user_id)
        .await?
        .ok_or_else(|| ApiError::NotFound("no such user".into()))?;
    groups::add_member(pool, id, user_id).await?;
    Ok(Json(groups::members(pool, id).await?))
}

#[utoipa::path(
    delete,
    path = "/api/v1/groups/{id}/members/{user_id}",
    params(
        ("id" = Uuid, Path, description = "Group id"),
        ("user_id" = Uuid, Path, description = "User id"),
    ),
    responses(
        (status = 200, description = "Removed; the members now", body = Vec<GroupMember>),
        (status = 404, description = "Not a member", body = ErrorBody),
    )
)]
pub async fn remove_group_member(
    State(state): State<AppState>,
    admin: Admin,
    Path((id, user_id)): Path<(Uuid, Uuid)>,
) -> Result<Json<Vec<GroupMember>>, ApiError> {
    let pool = pool(&state)?;
    if user_id == admin.0.id
        && let Some(group) = groups::get(pool, id).await?
        && group.role == users::Role::Admin
        && admin.0.own_role != users::Role::Admin
    {
        return Err(ApiError::BadRequest(
            "that group is what makes you an admin; leave it from another admin's login".into(),
        ));
    }
    if !groups::remove_member(pool, id, user_id).await? {
        return Err(ApiError::NotFound("not a member".into()));
    }
    Ok(Json(groups::members(pool, id).await?))
}
