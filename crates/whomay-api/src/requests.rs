//! Access requests: asking, approving, fulfilling.

use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;
use whomay_db::requests::{self, Request, Scope};
use whomay_db::users::Role;
use whomay_db::{org as orgq, queries};

use crate::auth::{Admin, CurrentUser};
use crate::{ApiError, AppState, ErrorBody, org, pool};

#[derive(Deserialize, IntoParams)]
pub struct ListQuery {
    /// Admins: every request in the organisation, not only their own.
    #[serde(default)]
    pub all: bool,
}

#[utoipa::path(
    get,
    path = "/api/v1/requests",
    params(ListQuery),
    responses((status = 200, description = "Requests for or by the signed-in user; with all, every request (admins)", body = Vec<Request>))
)]
pub async fn list_requests(
    State(state): State<AppState>,
    user: CurrentUser,
    Query(q): Query<ListQuery>,
) -> Result<Json<Vec<Request>>, ApiError> {
    let pool = pool(&state)?;
    let scope = if q.all && user.0.role == Role::Admin {
        Scope::All
    } else {
        Scope::Mine {
            person: user.0.identity_id,
            user: user.0.id,
        }
    };
    Ok(Json(requests::list(pool, org(&state)?, scope).await?))
}

#[utoipa::path(
    get,
    path = "/api/v1/requests/awaiting",
    responses((status = 200, description = "Requests waiting on the signed-in user's approval; for admins, also those only admins can approve", body = Vec<Request>))
)]
pub async fn awaiting_requests(
    State(state): State<AppState>,
    user: CurrentUser,
) -> Result<Json<Vec<Request>>, ApiError> {
    let pool = pool(&state)?;
    let mut out = match user.0.identity_id {
        Some(me) => requests::awaiting(pool, me).await?,
        None => vec![],
    };
    if user.0.role == Role::Admin {
        for r in requests::awaiting_admins(pool, org(&state)?).await? {
            if !out.iter().any(|x| x.id == r.id) {
                out.push(r);
            }
        }
    }
    Ok(Json(out))
}

#[derive(Deserialize, ToSchema)]
pub struct CreateRequest {
    /// Who the access is for; defaults to the signed-in user's person.
    pub identity_id: Option<Uuid>,
    /// Which of their accounts in that system; defaults to the regular one.
    pub account_id: Option<Uuid>,
    pub entitlement_id: Uuid,
    pub justification: String,
}

#[utoipa::path(
    post,
    path = "/api/v1/requests",
    request_body = CreateRequest,
    responses(
        (status = 201, description = "Request opened, approvers assigned", body = Request),
        (status = 400, description = "No justification, or no person to ask for", body = ErrorBody),
        (status = 403, description = "Only for yourself, your reports, or anyone as an admin", body = ErrorBody),
        (status = 404, description = "Unknown person, account or entitlement", body = ErrorBody),
    )
)]
pub async fn create_request(
    State(state): State<AppState>,
    user: CurrentUser,
    Json(body): Json<CreateRequest>,
) -> Result<(StatusCode, Json<Request>), ApiError> {
    let pool = pool(&state)?;
    let org_id = org(&state)?;
    let justification = body.justification.trim();
    if justification.is_empty() {
        return Err(ApiError::BadRequest("say why the access is needed".into()));
    }
    let me = user.0.identity_id;
    let target = match body.identity_id.or(me) {
        Some(t) => t,
        None => {
            return Err(ApiError::BadRequest(
                "your login is not linked to a person; say who the access is for".into(),
            ));
        }
    };
    let person = queries::person(pool, target)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("person {target}")))?;
    if person.merged_into.is_some() {
        return Err(ApiError::NotFound(format!("person {target}")));
    }
    // Yourself, your reports, or anyone as an admin.
    let allowed = user.0.role == Role::Admin
        || Some(target) == me
        || (me.is_some() && person.manager.as_ref().map(|m| m.id) == me);
    if !allowed {
        return Err(ApiError::Forbidden);
    }
    let exists: bool = sqlx::query_scalar(
        "select exists (select 1 from entitlement where id = $1 and upper_inf(validity))",
    )
    .bind(body.entitlement_id)
    .fetch_one(pool)
    .await?;
    if !exists {
        return Err(ApiError::NotFound(format!(
            "entitlement {}",
            body.entitlement_id
        )));
    }
    let candidates = requests::candidate_accounts(pool, target, body.entitlement_id).await?;
    let account_id = match body.account_id {
        Some(a) => {
            if !candidates.iter().any(|(id, _, _)| *id == a) {
                return Err(ApiError::NotFound(format!(
                    "account {a} of that person in that system"
                )));
            }
            Some(a)
        }
        None => candidates.first().map(|(id, _, _)| *id),
    };
    let request = requests::create(
        pool,
        org_id,
        target,
        account_id,
        body.entitlement_id,
        justification,
        user.0.id,
        me,
    )
    .await?;
    Ok((StatusCode::CREATED, Json(request)))
}

#[derive(Deserialize, IntoParams)]
pub struct CandidatesQuery {
    pub identity_id: Uuid,
    pub entitlement_id: Uuid,
}

#[derive(Serialize, ToSchema)]
pub struct Candidate {
    pub id: Uuid,
    pub display_name: String,
    pub classification: Option<String>,
}

/// Who would approve, and which accounts could receive the access.
#[derive(Serialize, ToSchema)]
pub struct RequestPreview {
    pub accounts: Vec<Candidate>,
    /// (role, person) pairs; empty means admins decide.
    pub approvers: Vec<Approver>,
}

#[derive(Serialize, ToSchema)]
pub struct Approver {
    pub role: String,
    pub person: orgq::PersonRef,
}

#[utoipa::path(
    get,
    path = "/api/v1/requests/preview",
    params(CandidatesQuery),
    responses((status = 200, description = "Accounts that could receive the access, and who would approve", body = RequestPreview))
)]
pub async fn preview_request(
    State(state): State<AppState>,
    Query(q): Query<CandidatesQuery>,
) -> Result<Json<RequestPreview>, ApiError> {
    let pool = pool(&state)?;
    let accounts = requests::candidate_accounts(pool, q.identity_id, q.entitlement_id)
        .await?
        .into_iter()
        .map(|(id, display_name, classification)| Candidate {
            id,
            display_name,
            classification,
        })
        .collect();
    let mut approvers = Vec::new();
    for (role, id) in requests::approvers_for(pool, q.identity_id, q.entitlement_id).await? {
        if let Some(person) = orgq::person_ref(pool, id).await? {
            approvers.push(Approver { role, person });
        }
    }
    Ok(Json(RequestPreview {
        accounts,
        approvers,
    }))
}

#[utoipa::path(
    get,
    path = "/api/v1/requests/{id}",
    params(("id" = Uuid, Path, description = "Request id")),
    responses(
        (status = 200, description = "The request with its approvals", body = Request),
        (status = 404, description = "Unknown request", body = ErrorBody),
    )
)]
pub async fn request_detail(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<Request>, ApiError> {
    let pool = pool(&state)?;
    requests::request(pool, id)
        .await?
        .map(Json)
        .ok_or_else(|| ApiError::NotFound(format!("request {id}")))
}

#[derive(Deserialize, ToSchema)]
pub struct Approve {
    pub approve: bool,
    pub note: Option<String>,
}

#[utoipa::path(
    post,
    path = "/api/v1/requests/{id}/approve",
    params(("id" = Uuid, Path, description = "Request id")),
    request_body = Approve,
    responses(
        (status = 200, description = "Decision recorded", body = Request),
        (status = 403, description = "Not yours to approve", body = ErrorBody),
        (status = 404, description = "Unknown request, or nothing pending for you on it", body = ErrorBody),
    )
)]
pub async fn approve_request(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
    Json(body): Json<Approve>,
) -> Result<Json<Request>, ApiError> {
    let pool = pool(&state)?;
    let admin = user.0.role == Role::Admin;
    if user.0.identity_id.is_none() && !admin {
        return Err(ApiError::Forbidden);
    }
    let note = body
        .note
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty());
    let changed = requests::decide(
        pool,
        id,
        body.approve,
        note,
        user.0.id,
        user.0.identity_id,
        admin,
    )
    .await?;
    if !changed {
        return Err(ApiError::NotFound(
            "a pending approval of yours on it".into(),
        ));
    }
    requests::request(pool, id)
        .await?
        .map(Json)
        .ok_or_else(|| ApiError::NotFound(format!("request {id}")))
}

#[derive(Deserialize, ToSchema)]
pub struct Fulfil {
    /// It was done by hand in the system; record that rather than asking
    /// the connector.
    #[serde(default)]
    pub manual: bool,
}

#[utoipa::path(
    post,
    path = "/api/v1/requests/{id}/fulfil",
    params(("id" = Uuid, Path, description = "Request id")),
    request_body = Fulfil,
    responses(
        (status = 200, description = "Granted through the connector, or recorded as done by hand", body = Request),
        (status = 400, description = "Not approved, no account to grant to, or provisioning off and not manual", body = ErrorBody),
        (status = 404, description = "Unknown request", body = ErrorBody),
        (status = 502, description = "The connector refused or failed; the error is kept on the request", body = ErrorBody),
    )
)]
pub async fn fulfil_request(
    State(state): State<AppState>,
    admin: Admin,
    Path(id): Path<Uuid>,
    Json(body): Json<Fulfil>,
) -> Result<Json<Request>, ApiError> {
    let pool = pool(&state)?;
    let request = requests::request(pool, id)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("request {id}")))?;
    if request.status != requests::RequestStatus::Approved {
        return Err(ApiError::BadRequest(
            "only an approved request can be fulfilled".into(),
        ));
    }
    if body.manual {
        requests::fulfilled(pool, id, admin.0.id, "manual").await?;
    } else {
        let Some(account_id) = request.account_id else {
            return Err(ApiError::BadRequest(
                "the person has no account in that system to grant to; create one first or record it as done by hand".into(),
            ));
        };
        let system = crate::system(pool, &request.system.slug).await?;
        if !system.provisioning {
            return Err(ApiError::BadRequest(format!(
                "whomay may not make changes in {}; turn provisioning on for the system, or record it as done by hand",
                system.name
            )));
        }
        match whomay_sync::provision::grant(pool, &system, request.entitlement.id, account_id).await
        {
            Ok(_) => {
                requests::fulfilled(pool, id, admin.0.id, "connector").await?;
            }
            Err(error) => {
                let message = error.to_string();
                requests::failed(pool, id, &message).await?;
                return Err(ApiError::Upstream(message));
            }
        }
    }
    requests::request(pool, id)
        .await?
        .map(Json)
        .ok_or_else(|| ApiError::NotFound(format!("request {id}")))
}

#[utoipa::path(
    post,
    path = "/api/v1/requests/{id}/cancel",
    params(("id" = Uuid, Path, description = "Request id")),
    responses(
        (status = 200, description = "Withdrawn", body = Request),
        (status = 404, description = "Unknown request, not yours, or already settled", body = ErrorBody),
    )
)]
pub async fn cancel_request(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<Request>, ApiError> {
    let pool = pool(&state)?;
    let only = (user.0.role != Role::Admin).then_some(user.0.id);
    if !requests::cancel(pool, id, only).await? {
        return Err(ApiError::NotFound("an open request of yours".into()));
    }
    requests::request(pool, id)
        .await?
        .map(Json)
        .ok_or_else(|| ApiError::NotFound(format!("request {id}")))
}
