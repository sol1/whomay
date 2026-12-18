//! The honesty box: where the installation stands with Sol1's ask, a key
//! to answer it, or an answer without one. Admins only.

use axum::{Json, extract::State};
use serde::Deserialize;
use utoipa::ToSchema;
use whomay_db::support::{self, SetKeyError, SupportState};

use crate::auth::Admin;
use crate::{ApiError, AppState, ErrorBody, org, pool};

/// What the admin does about the ask.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum SupportAction {
    /// Enter a key. It is checked before it is kept.
    Key { key: String },
    /// Ask again in a month.
    Later,
    /// Never ask again.
    Never,
    /// Forget an earlier answer so the console asks again.
    Ask,
    /// Remove the key.
    RemoveKey,
}

#[utoipa::path(
    get,
    path = "/api/v1/support",
    responses(
        (status = 200, description = "Where this installation stands with the ask", body = SupportState),
        (status = 403, description = "Admins only", body = ErrorBody),
    )
)]
pub async fn support_state(
    State(state): State<AppState>,
    _admin: Admin,
) -> Result<Json<SupportState>, ApiError> {
    Ok(Json(support::state(pool(&state)?, org(&state)?).await?))
}

#[utoipa::path(
    put,
    path = "/api/v1/support",
    request_body = SupportAction,
    responses(
        (status = 200, description = "The state after the action", body = SupportState),
        (status = 400, description = "The key is not valid", body = ErrorBody),
        (status = 403, description = "Admins only", body = ErrorBody),
    )
)]
pub async fn support_act(
    State(state): State<AppState>,
    _admin: Admin,
    Json(action): Json<SupportAction>,
) -> Result<Json<SupportState>, ApiError> {
    let pool = pool(&state)?;
    let org = org(&state)?;
    match action {
        SupportAction::Key { key } => {
            if key.trim().is_empty() {
                return Err(ApiError::BadRequest("enter the key".into()));
            }
            support::set_key(pool, org, &key)
                .await
                .map_err(|e| match e {
                    SetKeyError::Invalid(e) => ApiError::BadRequest(e.to_string()),
                    SetKeyError::Db(e) => ApiError::Db(e),
                })?;
        }
        SupportAction::Later => {
            support::later(pool, org).await?;
        }
        SupportAction::Never => support::never(pool, org).await?,
        SupportAction::Ask => support::ask_again(pool, org).await?,
        SupportAction::RemoveKey => support::remove_key(pool, org).await?,
    }
    Ok(Json(support::state(pool, org).await?))
}
