//! People and the org chart: who reports to whom, merging duplicates, and
//! which person a console user is.

use axum::{
    Json,
    extract::{Path, Query, State},
};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;
use whomay_db::org::{self, Duplicate, LineRow, LineSource, OrgNode, PersonRef};
use whomay_db::queries::{self, AccountWithSystem, PersonRow};
use whomay_db::users::{self, UserRow};

use crate::auth::{Admin, Operator};
use crate::{ApiError, AppState, ErrorBody, org, pool};

#[derive(Deserialize, IntoParams)]
pub struct PeopleQuery {
    /// Only people with this status: `active`, `suspended` or `deprovisioned`.
    pub status: Option<String>,
    /// Only people in this department.
    pub department: Option<String>,
}

#[utoipa::path(
    get,
    path = "/api/v1/people",
    params(PeopleQuery),
    responses((status = 200, description = "People, with how many accounts each has", body = Vec<PersonRow>))
)]
pub async fn people(
    State(state): State<AppState>,
    Query(q): Query<PeopleQuery>,
) -> Result<Json<Vec<PersonRow>>, ApiError> {
    let pool = pool(&state)?;
    Ok(Json(
        queries::list_people(
            pool,
            org(&state)?,
            q.status.as_deref(),
            q.department
                .as_deref()
                .map(str::trim)
                .filter(|d| !d.is_empty()),
        )
        .await?,
    ))
}

#[derive(Serialize, ToSchema)]
pub struct PersonDetail {
    pub person: PersonRow,
    pub accounts: Vec<AccountWithSystem>,
    /// Managers above this person, nearest first.
    pub chain: Vec<PersonRef>,
    /// People reporting to this person now.
    pub reports: Vec<PersonRef>,
    /// Past and present reporting lines, newest first.
    pub lines: Vec<LineRow>,
    /// The person this one was merged into, when it was.
    pub merged_into: Option<PersonRef>,
    /// Sources, resources, entitlements and apps this person owns.
    pub owns: Vec<whomay_db::owners::Owned>,
    /// Apps this person holds now, through their accounts.
    pub apps: Vec<whomay_db::apps::AppHeld>,
    /// Network resources this person may open now (ADR-0019).
    pub reach: Vec<whomay_db::apps::NetworkReach>,
    /// For a leaver: the case tracking what they still hold.
    pub leaver_case: Option<whomay_db::cases::Case>,
}

#[utoipa::path(
    get,
    path = "/api/v1/people/{id}",
    params(("id" = Uuid, Path, description = "Person id")),
    responses(
        (status = 200, description = "The person, their accounts everywhere, and their place in the org chart", body = PersonDetail),
        (status = 404, description = "Unknown person", body = ErrorBody),
    )
)]
pub async fn person_detail(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<PersonDetail>, ApiError> {
    let pool = pool(&state)?;
    let org = org(&state)?;
    let person = queries::person(pool, id)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("person {id}")))?;
    let merged_into = match person.merged_into {
        Some(into) => org::person_ref(pool, into).await?,
        None => None,
    };
    Ok(Json(PersonDetail {
        accounts: queries::person_accounts(pool, id).await?,
        chain: org::chain_above(pool, id).await?,
        reports: org::direct_reports(pool, id).await?,
        lines: org::line_history(pool, id).await?,
        owns: whomay_db::owners::owned_by(pool, id).await?,
        apps: whomay_db::apps::held_by(pool, org, id).await?,
        reach: whomay_db::apps::reach_of(pool, org, id).await?,
        leaver_case: whomay_db::cases::case_for_person(
            pool,
            id,
            whomay_db::cases::CaseKind::Leaver,
        )
        .await?,
        merged_into,
        person,
    }))
}

#[derive(Deserialize, ToSchema)]
pub struct SetManager {
    /// The manager, or null for nobody.
    pub manager_id: Option<Uuid>,
    /// `manual` fixes the line in whomay; `source` hands it back to the
    /// identity source, which is consulted again at once.
    pub mode: LineSource,
}

#[utoipa::path(
    put,
    path = "/api/v1/people/{id}/manager",
    params(("id" = Uuid, Path, description = "Person id")),
    request_body = SetManager,
    responses(
        (status = 200, description = "Line changed", body = PersonRow),
        (status = 400, description = "Would make a loop, or self", body = ErrorBody),
        (status = 404, description = "Unknown person", body = ErrorBody),
    )
)]
pub async fn set_manager(
    State(state): State<AppState>,
    _admin: Operator,
    Path(id): Path<Uuid>,
    Json(body): Json<SetManager>,
) -> Result<Json<PersonRow>, ApiError> {
    let pool = pool(&state)?;
    let org_id = org(&state)?;
    if queries::person(pool, id).await?.is_none() {
        return Err(ApiError::NotFound(format!("person {id}")));
    }
    if let Some(m) = body.manager_id
        && queries::person(pool, m).await?.is_none()
    {
        return Err(ApiError::NotFound(format!("person {m}")));
    }
    match body.mode {
        LineSource::Manual => {
            org::set_manager(pool, id, body.manager_id, LineSource::Manual)
                .await
                .map_err(line_error)?;
        }
        LineSource::Source => {
            org::clear_manual_manager(pool, id).await?;
            whomay_sync::people::correlate(pool, org_id).await?;
        }
    }
    queries::person(pool, id)
        .await?
        .map(Json)
        .ok_or_else(|| ApiError::NotFound(format!("person {id}")))
}

fn line_error(e: sqlx::Error) -> ApiError {
    match e {
        sqlx::Error::Protocol(why) => ApiError::BadRequest(why),
        other => ApiError::Db(other),
    }
}

#[derive(Serialize, ToSchema)]
pub struct OrgChart {
    /// Every current person with their manager; the tree is built from
    /// `manager_id`. Loops cannot be recorded, so there are none.
    pub nodes: Vec<OrgNode>,
}

#[utoipa::path(
    get,
    path = "/api/v1/org-chart",
    responses((status = 200, description = "Everyone and who they report to", body = OrgChart))
)]
pub async fn org_chart(State(state): State<AppState>) -> Result<Json<OrgChart>, ApiError> {
    let pool = pool(&state)?;
    Ok(Json(OrgChart {
        nodes: org::org_nodes(pool, org(&state)?).await?,
    }))
}

#[utoipa::path(
    get,
    path = "/api/v1/people/duplicates",
    responses((status = 200, description = "Pairs of people who look like the same human", body = Vec<Duplicate>))
)]
pub async fn duplicates(State(state): State<AppState>) -> Result<Json<Vec<Duplicate>>, ApiError> {
    let pool = pool(&state)?;
    Ok(Json(org::likely_duplicates(pool, org(&state)?).await?))
}

#[derive(Deserialize, ToSchema)]
pub struct MergeInto {
    /// The person who stays.
    pub into: Uuid,
}

#[utoipa::path(
    post,
    path = "/api/v1/people/{id}/merge",
    params(("id" = Uuid, Path, description = "The duplicate: the person who goes")),
    request_body = MergeInto,
    responses(
        (status = 200, description = "Merged; the survivor", body = PersonRow),
        (status = 400, description = "Same person twice", body = ErrorBody),
        (status = 404, description = "Unknown or already merged person", body = ErrorBody),
    )
)]
pub async fn merge(
    State(state): State<AppState>,
    _admin: Operator,
    Path(id): Path<Uuid>,
    Json(body): Json<MergeInto>,
) -> Result<Json<PersonRow>, ApiError> {
    let pool = pool(&state)?;
    let merged = org::merge_people(pool, id, body.into)
        .await
        .map_err(line_error)?;
    if !merged {
        return Err(ApiError::NotFound(
            "one of the people (or already merged)".into(),
        ));
    }
    queries::person(pool, body.into)
        .await?
        .map(Json)
        .ok_or_else(|| ApiError::NotFound(format!("person {}", body.into)))
}

#[derive(Deserialize, ToSchema)]
pub struct UserIdentity {
    /// The person this user is, or null for nobody.
    pub identity_id: Option<Uuid>,
}

#[utoipa::path(
    put,
    path = "/api/v1/users/{id}/identity",
    params(("id" = Uuid, Path, description = "User id")),
    request_body = UserIdentity,
    responses(
        (status = 200, description = "Link changed", body = UserRow),
        (status = 404, description = "Unknown user or person", body = ErrorBody),
    )
)]
pub async fn set_user_identity(
    State(state): State<AppState>,
    _admin: Admin,
    Path(id): Path<Uuid>,
    Json(body): Json<UserIdentity>,
) -> Result<Json<UserRow>, ApiError> {
    let pool = pool(&state)?;
    if let Some(p) = body.identity_id
        && queries::person(pool, p).await?.is_none()
    {
        return Err(ApiError::NotFound(format!("person {p}")));
    }
    if !org::set_user_identity(pool, id, body.identity_id).await? {
        return Err(ApiError::NotFound(format!("user {id}")));
    }
    users::user_by_id(pool, id)
        .await?
        .map(Json)
        .ok_or_else(|| ApiError::NotFound(format!("user {id}")))
}
