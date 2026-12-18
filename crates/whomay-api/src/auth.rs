//! Console login: local users, a session cookie, and two roles.
//!
//! The cookie carries a random token; the database holds its hash. Every
//! API route except health, version, the OpenAPI document and login itself
//! goes through [`require_session`]. `SameSite=Lax` keeps the cookie off
//! cross-site requests, which is what stands in for CSRF protection while
//! every mutation is JSON over fetch.

use axum::{
    Json,
    extract::{FromRequestParts, Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, header, request::Parts},
    middleware::Next,
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use whomay_db::auth::{
    MIN_PASSWORD_LEN, hash_password, new_session_token, token_hash, verify_password,
};
use whomay_db::settings;
use whomay_db::users::{self, Role, UserRow};

use crate::oidc::OidcConfig;
use crate::{ApiError, AppState};

pub const COOKIE: &str = "whomay_session";
pub(crate) const SESSION_TTL: time::Duration = time::Duration::days(7);

/// The signed-in user, put on the request by [`require_session`].
#[derive(Debug, Clone)]
pub struct CurrentUser(pub UserRow);

/// The signed-in user, who must be an admin.
#[derive(Debug, Clone)]
pub struct Admin(pub UserRow);

/// The signed-in user, who must be an admin or an operator: someone who
/// runs governance rather than only taking part in it.
#[derive(Debug, Clone)]
pub struct Operator(pub UserRow);

impl<S: Send + Sync> FromRequestParts<S> for Operator {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, ApiError> {
        let CurrentUser(user) = CurrentUser::from_request_parts(parts, state).await?;
        if !user.role.operates() {
            return Err(ApiError::Forbidden);
        }
        Ok(Operator(user))
    }
}

impl<S: Send + Sync> FromRequestParts<S> for CurrentUser {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, ApiError> {
        parts
            .extensions
            .get::<CurrentUser>()
            .cloned()
            .ok_or(ApiError::Unauthorized)
    }
}

impl<S: Send + Sync> FromRequestParts<S> for Admin {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, ApiError> {
        let CurrentUser(user) = CurrentUser::from_request_parts(parts, state).await?;
        if user.role != Role::Admin {
            return Err(ApiError::Forbidden);
        }
        Ok(Admin(user))
    }
}

pub fn cookie_token(headers: &HeaderMap) -> Option<String> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|line| line.split(';'))
        .filter_map(|pair| {
            let (k, v) = pair.trim().split_once('=')?;
            (k == COOKIE).then(|| v.trim().to_string())
        })
        .next()
}

pub(crate) fn set_cookie(token: &str, secure: bool) -> HeaderValue {
    let secure = if secure { "; Secure" } else { "" };
    HeaderValue::from_str(&format!(
        "{COOKIE}={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={}{secure}",
        SESSION_TTL.whole_seconds()
    ))
    .expect("cookie header")
}

fn clear_cookie(secure: bool) -> HeaderValue {
    let secure = if secure { "; Secure" } else { "" };
    HeaderValue::from_str(&format!(
        "{COOKIE}=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0{secure}"
    ))
    .expect("cookie header")
}

/// The session cookie is marked Secure when the deployment says so or the
/// console's base URL is HTTPS.
pub(crate) async fn cookie_secure(state: &AppState) -> bool {
    if state.cookie_secure {
        return true;
    }
    match (&state.pool, state.org_id) {
        (Some(pool), Some(org)) => settings::load(pool, org)
            .await
            .map(|s| s.https())
            .unwrap_or(false),
        _ => false,
    }
}

/// Middleware: rejects requests without a live session and attaches the
/// user to the ones that have one.
pub async fn require_session(
    State(state): State<AppState>,
    mut request: Request,
    next: Next,
) -> Response {
    let Some(pool) = &state.pool else {
        return ApiError::NoDatabase.into_response();
    };
    let Some(token) = cookie_token(request.headers()) else {
        return ApiError::Unauthorized.into_response();
    };
    match users::session_user(pool, &token_hash(&token)).await {
        Ok(Some(user)) => {
            request.extensions_mut().insert(CurrentUser(user));
            next.run(request).await
        }
        Ok(None) => ApiError::Unauthorized.into_response(),
        Err(error) => ApiError::Db(error).into_response(),
    }
}

#[derive(Deserialize, ToSchema)]
pub struct LoginRequest {
    pub username: String,
    pub password: String,
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/login",
    request_body = LoginRequest,
    responses(
        (status = 200, description = "Signed in; the session cookie is set", body = UserRow),
        (status = 401, description = "Wrong username or password", body = crate::ErrorBody),
    )
)]
pub async fn login(
    State(state): State<AppState>,
    Json(body): Json<LoginRequest>,
) -> Result<Response, ApiError> {
    let pool = state.pool.as_ref().ok_or(ApiError::NoDatabase)?;
    let org = state.org_id.ok_or(ApiError::NoDatabase)?;
    let username = body.username.trim().to_ascii_lowercase();
    let found = users::password_hash(pool, org, &username).await?;
    let ok = found
        .as_ref()
        .is_some_and(|(_, hash)| verify_password(hash, &body.password));
    if !ok {
        // Flatten timing between unknown users and wrong passwords.
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        return Err(ApiError::Unauthorized);
    }
    let (user_id, _) = found.expect("checked above");
    let (token, hash) = new_session_token();
    users::create_session(pool, user_id, &hash, SESSION_TTL).await?;
    let user = users::user_by_id(pool, user_id)
        .await?
        .ok_or(ApiError::Unauthorized)?;
    let mut response = Json(user).into_response();
    response.headers_mut().insert(
        header::SET_COOKIE,
        set_cookie(&token, cookie_secure(&state).await),
    );
    Ok(response)
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/logout",
    responses((status = 204, description = "Signed out; the cookie is cleared"))
)]
pub async fn logout(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    if let (Some(pool), Some(token)) = (&state.pool, cookie_token(&headers)) {
        users::delete_session(pool, &token_hash(&token)).await?;
    }
    let mut response = StatusCode::NO_CONTENT.into_response();
    response.headers_mut().insert(
        header::SET_COOKIE,
        clear_cookie(cookie_secure(&state).await),
    );
    Ok(response)
}

#[utoipa::path(
    get,
    path = "/api/v1/auth/me",
    responses(
        (status = 200, description = "The signed-in user", body = UserRow),
        (status = 401, description = "Not signed in", body = crate::ErrorBody),
    )
)]
pub async fn me(user: CurrentUser) -> Json<UserRow> {
    Json(user.0)
}

#[derive(Deserialize, ToSchema)]
pub struct ChangePassword {
    pub current_password: String,
    pub new_password: String,
}

#[utoipa::path(
    put,
    path = "/api/v1/auth/password",
    request_body = ChangePassword,
    responses(
        (status = 204, description = "Password changed; other sessions are signed out"),
        (status = 400, description = "New password too short", body = crate::ErrorBody),
        (status = 401, description = "Current password wrong", body = crate::ErrorBody),
    )
)]
pub async fn change_password(
    State(state): State<AppState>,
    user: CurrentUser,
    headers: HeaderMap,
    Json(body): Json<ChangePassword>,
) -> Result<Response, ApiError> {
    let pool = state.pool.as_ref().ok_or(ApiError::NoDatabase)?;
    check_password(&body.new_password)?;
    let hash = users::password_hash_by_id(pool, user.0.id)
        .await?
        .ok_or(ApiError::Unauthorized)?;
    if !verify_password(&hash, &body.current_password) {
        return Err(ApiError::Unauthorized);
    }
    let new_hash =
        hash_password(&body.new_password).map_err(|e| ApiError::BadRequest(e.to_string()))?;
    users::update_user(pool, user.0.id, None, None, Some(&new_hash), None, None).await?;
    // update_user dropped every session; give this one back.
    let (token, token_h) = new_session_token();
    users::create_session(pool, user.0.id, &token_h, SESSION_TTL).await?;
    let _ = headers;
    let mut response = StatusCode::NO_CONTENT.into_response();
    response.headers_mut().insert(
        header::SET_COOKIE,
        set_cookie(&token, cookie_secure(&state).await),
    );
    Ok(response)
}

pub fn check_password(password: &str) -> Result<(), ApiError> {
    if password.chars().count() < MIN_PASSWORD_LEN {
        return Err(ApiError::BadRequest(format!(
            "password must be at least {MIN_PASSWORD_LEN} characters"
        )));
    }
    Ok(())
}

#[derive(Deserialize, ToSchema)]
pub struct CreateUser {
    pub username: String,
    pub display_name: String,
    pub password: String,
    pub role: Role,
}

#[derive(Deserialize, ToSchema)]
pub struct UpdateUser {
    pub display_name: Option<String>,
    pub role: Option<Role>,
    /// Setting a password signs the user out everywhere.
    pub password: Option<String>,
    pub disabled: Option<bool>,
    /// Where their notifications go; empty clears it, so their person's
    /// email is used.
    pub email: Option<String>,
}

#[utoipa::path(
    get,
    path = "/api/v1/users",
    responses((status = 200, description = "Console users", body = Vec<UserRow>), (status = 403, description = "Admins only", body = crate::ErrorBody))
)]
pub async fn list_users(
    State(state): State<AppState>,
    _admin: Admin,
) -> Result<Json<Vec<UserRow>>, ApiError> {
    let pool = state.pool.as_ref().ok_or(ApiError::NoDatabase)?;
    let org = state.org_id.ok_or(ApiError::NoDatabase)?;
    Ok(Json(users::list_users(pool, org).await?))
}

#[utoipa::path(
    post,
    path = "/api/v1/users",
    request_body = CreateUser,
    responses(
        (status = 201, description = "User created", body = UserRow),
        (status = 400, description = "Invalid username or password", body = crate::ErrorBody),
        (status = 409, description = "Username taken", body = crate::ErrorBody),
    )
)]
pub async fn create_user(
    State(state): State<AppState>,
    _admin: Admin,
    Json(body): Json<CreateUser>,
) -> Result<(StatusCode, Json<UserRow>), ApiError> {
    let pool = state.pool.as_ref().ok_or(ApiError::NoDatabase)?;
    let org = state.org_id.ok_or(ApiError::NoDatabase)?;
    let username = body.username.trim().to_ascii_lowercase();
    if username.is_empty()
        || !username
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-@".contains(c))
    {
        return Err(ApiError::BadRequest(
            "username may use letters, digits, dots, dashes, underscores and @".into(),
        ));
    }
    check_password(&body.password)?;
    if users::user_by_username(pool, org, &username)
        .await?
        .is_some()
    {
        return Err(ApiError::Conflict(format!(
            "user {username} already exists"
        )));
    }
    let hash = hash_password(&body.password).map_err(|e| ApiError::BadRequest(e.to_string()))?;
    let display_name = if body.display_name.trim().is_empty() {
        username.clone()
    } else {
        body.display_name.trim().to_string()
    };
    let user = users::create_user(pool, org, &username, &display_name, &hash, body.role).await?;
    Ok((StatusCode::CREATED, Json(user)))
}

#[utoipa::path(
    put,
    path = "/api/v1/users/{id}",
    params(("id" = uuid::Uuid, Path, description = "User id")),
    request_body = UpdateUser,
    responses(
        (status = 200, description = "User updated", body = UserRow),
        (status = 404, description = "Unknown user", body = crate::ErrorBody),
    )
)]
pub async fn update_user(
    State(state): State<AppState>,
    admin: Admin,
    axum::extract::Path(id): axum::extract::Path<uuid::Uuid>,
    Json(body): Json<UpdateUser>,
) -> Result<Json<UserRow>, ApiError> {
    let pool = state.pool.as_ref().ok_or(ApiError::NoDatabase)?;
    if id == admin.0.id
        && (body.disabled == Some(true) || matches!(body.role, Some(Role::Viewer | Role::Operator)))
    {
        return Err(ApiError::BadRequest(
            "you cannot disable or demote yourself".into(),
        ));
    }
    let hash = match &body.password {
        Some(p) => {
            check_password(p)?;
            Some(hash_password(p).map_err(|e| ApiError::BadRequest(e.to_string()))?)
        }
        None => None,
    };
    let email = match body.email.as_deref().map(str::trim) {
        None => None,
        Some("") => Some(None),
        Some(e) if e.contains('@') => Some(Some(e)),
        Some(_) => return Err(ApiError::BadRequest("that is not an email address".into())),
    };
    users::update_user(
        pool,
        id,
        body.display_name.as_deref().map(str::trim),
        body.role,
        hash.as_deref(),
        body.disabled,
        email,
    )
    .await?
    .map(Json)
    .ok_or_else(|| ApiError::NotFound(format!("user {id}")))
}

#[derive(Serialize, ToSchema)]
pub struct AuthInfo {
    /// Whether any user exists yet; the console shows setup help when not.
    pub users_exist: bool,
    /// Single sign-on is configured: the provider's name for the button.
    pub sso: Option<String>,
    /// Notifications go out by email.
    pub mail: bool,
}

#[utoipa::path(
    get,
    path = "/api/v1/auth/config",
    responses((status = 200, description = "How people sign in here", body = AuthInfo))
)]
pub async fn auth_config(State(state): State<AppState>) -> Result<Json<AuthInfo>, ApiError> {
    let users_exist = match &state.pool {
        Some(pool) => users::count_users(pool).await? > 0,
        None => false,
    };
    let (sso, mail) = match (&state.pool, state.org_id) {
        (Some(pool), Some(org)) => {
            let current = settings::load(pool, org).await?;
            (
                OidcConfig::from_settings(&current)
                    .ok()
                    .flatten()
                    .map(|c| c.name),
                current.mail.configured(),
            )
        }
        _ => (None, false),
    };
    Ok(Json(AuthInfo {
        users_exist,
        sso,
        mail,
    }))
}

/// The first admin, created from the console while no user exists.
#[derive(Deserialize, ToSchema)]
pub struct Setup {
    pub username: String,
    pub display_name: String,
    pub password: String,
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/setup",
    request_body = Setup,
    responses(
        (status = 201, description = "The first admin, signed in; the session cookie is set", body = UserRow),
        (status = 400, description = "Bad username or short password", body = crate::ErrorBody),
        (status = 409, description = "A user already exists; sign in instead", body = crate::ErrorBody),
    )
)]
pub async fn setup(
    State(state): State<AppState>,
    Json(body): Json<Setup>,
) -> Result<Response, ApiError> {
    let pool = state.pool.as_ref().ok_or(ApiError::NoDatabase)?;
    let org = state.org_id.ok_or(ApiError::NoDatabase)?;
    if users::count_users(pool).await? > 0 {
        return Err(ApiError::Conflict(
            "a user already exists; sign in instead".into(),
        ));
    }
    let username = body.username.trim().to_ascii_lowercase();
    if !valid_username(&username) {
        return Err(ApiError::BadRequest(
            "username may use letters, digits, dots, dashes, underscores and @".into(),
        ));
    }
    check_password(&body.password)?;
    let hash = hash_password(&body.password).map_err(|e| ApiError::BadRequest(e.to_string()))?;
    let display_name = body.display_name.trim();
    let display_name = if display_name.is_empty() {
        username.as_str()
    } else {
        display_name
    };
    let user = users::create_user(pool, org, &username, display_name, &hash, Role::Admin).await?;
    tracing::info!(user = %user.username, "first admin created from the console");
    let (token, token_hash) = new_session_token();
    users::create_session(pool, user.id, &token_hash, SESSION_TTL).await?;
    let mut response = (StatusCode::CREATED, Json(user)).into_response();
    response.headers_mut().insert(
        header::SET_COOKIE,
        set_cookie(&token, cookie_secure(&state).await),
    );
    Ok(response)
}

fn valid_username(username: &str) -> bool {
    !username.is_empty()
        && username
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '@'))
}
