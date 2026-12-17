//! Single sign-on through the organisation's identity provider (OpenID
//! Connect, authorization code flow with PKCE).
//!
//! Configured from the environment: `WHOMAY_OIDC_ISSUER`,
//! `WHOMAY_OIDC_CLIENT_ID`, `WHOMAY_OIDC_CLIENT_SECRET`, `WHOMAY_BASE_URL`
//! (the redirect URI is `<base>/api/v1/auth/oidc/callback`), and
//! optionally `WHOMAY_OIDC_NAME` for the button and
//! `WHOMAY_OIDC_AUTO_CREATE=false` to admit only existing users.
//!
//! Who gets in: a user already tied to the provider's subject; else a
//! user whose email (or whose person's email) matches; else, when
//! auto-create is on, anyone the people source knows by that email, who
//! becomes a viewer linked to their person. Everyone else is turned away.
//! Roles stay whomay's to give.

use std::sync::Arc;

use axum::{
    extract::{Query, State},
    http::{StatusCode, header},
    response::{IntoResponse, Redirect, Response},
};
use openidconnect::core::{CoreAuthenticationFlow, CoreClient, CoreProviderMetadata};
use openidconnect::{
    AuthorizationCode, ClientId, ClientSecret, CsrfToken, EndpointMaybeSet, EndpointNotSet,
    EndpointSet, IssuerUrl, Nonce, OAuth2TokenResponse, PkceCodeChallenge, PkceCodeVerifier,
    RedirectUrl, Scope, TokenResponse,
};
use serde::Deserialize;
use tokio::sync::RwLock;
use whomay_db::PgPool;
use whomay_db::auth::new_session_token;
use whomay_db::users;

use crate::auth::{SESSION_TTL, set_cookie};
use crate::{ApiError, AppState};

#[derive(Debug, Clone)]
pub struct OidcConfig {
    pub issuer: String,
    pub client_id: String,
    pub client_secret: String,
    pub redirect_url: String,
    /// What the button says: "Sign in with {name}".
    pub name: String,
    /// Create a viewer login for anyone the people source knows.
    pub auto_create: bool,
}

impl OidcConfig {
    /// `None` when the variables are not set; an error when they are
    /// set but incomplete.
    pub fn from_env() -> Result<Option<Self>, String> {
        let get = |k: &str| {
            std::env::var(k)
                .ok()
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
        };
        let issuer = get("WHOMAY_OIDC_ISSUER");
        let client_id = get("WHOMAY_OIDC_CLIENT_ID");
        let client_secret = get("WHOMAY_OIDC_CLIENT_SECRET");
        if issuer.is_none() && client_id.is_none() && client_secret.is_none() {
            return Ok(None);
        }
        let base = get("WHOMAY_BASE_URL").ok_or(
            "WHOMAY_BASE_URL is needed for single sign-on: the provider sends the browser back to it",
        )?;
        Ok(Some(Self {
            issuer: issuer.ok_or("WHOMAY_OIDC_ISSUER is not set")?,
            client_id: client_id.ok_or("WHOMAY_OIDC_CLIENT_ID is not set")?,
            client_secret: client_secret.ok_or("WHOMAY_OIDC_CLIENT_SECRET is not set")?,
            redirect_url: format!("{}/api/v1/auth/oidc/callback", base.trim_end_matches('/')),
            name: get("WHOMAY_OIDC_NAME").unwrap_or_else(|| "single sign-on".into()),
            auto_create: get("WHOMAY_OIDC_AUTO_CREATE")
                .map(|v| {
                    !matches!(
                        v.to_ascii_lowercase().as_str(),
                        "false" | "no" | "0" | "off"
                    )
                })
                .unwrap_or(true),
        }))
    }
}

type Client = CoreClient<
    EndpointSet,
    EndpointNotSet,
    EndpointNotSet,
    EndpointNotSet,
    EndpointMaybeSet,
    EndpointMaybeSet,
>;

/// The provider, discovered on first use and kept.
pub struct Oidc {
    pub config: OidcConfig,
    http: openidconnect::reqwest::Client,
    client: RwLock<Option<Arc<Client>>>,
}

impl Oidc {
    pub fn new(config: OidcConfig) -> Result<Self, String> {
        // The provider must not be able to bounce the token request
        // somewhere else.
        let http = openidconnect::reqwest::ClientBuilder::new()
            .redirect(openidconnect::reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self {
            config,
            http,
            client: RwLock::new(None),
        })
    }

    async fn client(&self) -> Result<Arc<Client>, String> {
        if let Some(c) = self.client.read().await.as_ref() {
            return Ok(c.clone());
        }
        let issuer = IssuerUrl::new(self.config.issuer.clone()).map_err(|e| e.to_string())?;
        let metadata = CoreProviderMetadata::discover_async(issuer, &self.http)
            .await
            .map_err(|e| format!("discovery at {} failed: {e}", self.config.issuer))?;
        let client = CoreClient::from_provider_metadata(
            metadata,
            ClientId::new(self.config.client_id.clone()),
            Some(ClientSecret::new(self.config.client_secret.clone())),
        )
        .set_redirect_uri(
            RedirectUrl::new(self.config.redirect_url.clone()).map_err(|e| e.to_string())?,
        );
        let client = Arc::new(client);
        *self.client.write().await = Some(client.clone());
        tracing::info!(issuer = %self.config.issuer, "identity provider discovered");
        Ok(client)
    }
}

fn oidc(state: &AppState) -> Result<Arc<Oidc>, ApiError> {
    state
        .oidc
        .clone()
        .ok_or_else(|| ApiError::NotFound("single sign-on is not configured".into()))
}

/// Where a failed sign-in lands: the login page with a reason.
fn back_with(reason: &str) -> Response {
    Redirect::to(&format!("/?login_error={reason}")).into_response()
}

/// Begins a sign-in: remembers the state, nonce and PKCE verifier, and
/// sends the browser to the provider.
#[utoipa::path(
    get,
    path = "/api/v1/auth/oidc/start",
    responses(
        (status = 302, description = "Redirects to the identity provider"),
        (status = 404, description = "Single sign-on is not configured", body = crate::ErrorBody),
    )
)]
pub async fn oidc_start(State(state): State<AppState>) -> Result<Response, ApiError> {
    let pool = state.pool.as_ref().ok_or(ApiError::NoDatabase)?;
    let oidc = oidc(&state)?;
    let client = match oidc.client().await {
        Ok(c) => c,
        Err(error) => {
            tracing::error!(%error, "single sign-on unavailable");
            return Ok(back_with("provider"));
        }
    };
    let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
    let (url, csrf, nonce) = client
        .authorize_url(
            CoreAuthenticationFlow::AuthorizationCode,
            CsrfToken::new_random,
            Nonce::new_random,
        )
        .add_scope(Scope::new("email".into()))
        .add_scope(Scope::new("profile".into()))
        .set_pkce_challenge(challenge)
        .url();
    // Attempts older than this are abandoned.
    sqlx::query("delete from oidc_login where created_at < now() - interval '15 minutes'")
        .execute(pool)
        .await?;
    sqlx::query("insert into oidc_login (state, nonce, pkce_verifier) values ($1, $2, $3)")
        .bind(csrf.secret())
        .bind(nonce.secret())
        .bind(verifier.secret())
        .execute(pool)
        .await?;
    Ok(Redirect::to(url.as_str()).into_response())
}

#[derive(Deserialize)]
pub struct Callback {
    pub code: Option<String>,
    pub state: Option<String>,
    pub error: Option<String>,
    pub error_description: Option<String>,
}

/// Completes a sign-in: checks the state, exchanges the code, verifies
/// the token, finds or creates the user, and sets the session cookie.
#[utoipa::path(
    get,
    path = "/api/v1/auth/oidc/callback",
    responses(
        (status = 302, description = "Redirects to the console, or to the login page with a reason"),
    )
)]
pub async fn oidc_callback(
    State(state): State<AppState>,
    Query(q): Query<Callback>,
) -> Result<Response, ApiError> {
    let pool = state.pool.as_ref().ok_or(ApiError::NoDatabase)?;
    let org = state.org_id.ok_or(ApiError::NoDatabase)?;
    let oidc = oidc(&state)?;
    if let Some(error) = q.error {
        tracing::warn!(error, description = ?q.error_description, "identity provider refused the sign-in");
        return Ok(back_with("refused"));
    }
    let (Some(code), Some(csrf)) = (q.code, q.state) else {
        return Ok(back_with("provider"));
    };
    let attempt = sqlx::query_as::<_, (String, String)>(
        "delete from oidc_login where state = $1 and created_at > now() - interval '15 minutes'
         returning nonce, pkce_verifier",
    )
    .bind(&csrf)
    .fetch_optional(pool)
    .await?;
    let Some((nonce, verifier)) = attempt else {
        return Ok(back_with("expired"));
    };
    let client = match oidc.client().await {
        Ok(c) => c,
        Err(error) => {
            tracing::error!(%error, "single sign-on unavailable");
            return Ok(back_with("provider"));
        }
    };
    let token = match client
        .exchange_code(AuthorizationCode::new(code))
        .map_err(|e| e.to_string())
    {
        Ok(req) => req
            .set_pkce_verifier(PkceCodeVerifier::new(verifier))
            .request_async(&oidc.http)
            .await
            .map_err(|e| e.to_string()),
        Err(e) => Err(e),
    };
    let token = match token {
        Ok(t) => t,
        Err(error) => {
            tracing::warn!(%error, "token exchange failed");
            return Ok(back_with("provider"));
        }
    };
    let _access = token.access_token();
    let Some(id_token) = token.id_token() else {
        tracing::warn!("provider returned no id token");
        return Ok(back_with("provider"));
    };
    let claims = match id_token.claims(&client.id_token_verifier(), &Nonce::new(nonce)) {
        Ok(c) => c,
        Err(error) => {
            tracing::warn!(%error, "id token rejected");
            return Ok(back_with("provider"));
        }
    };
    let subject = format!("{}|{}", oidc.config.issuer, claims.subject().as_str());
    let email = claims
        .email()
        .map(|e| e.as_str().trim().to_ascii_lowercase())
        .or_else(|| {
            claims
                .preferred_username()
                .map(|u| u.as_str().trim().to_ascii_lowercase())
                .filter(|u| u.contains('@'))
        });
    let name = claims
        .name()
        .and_then(|n| n.get(None))
        .map(|n| n.to_string());

    let user = find_or_create(pool, org, &oidc.config, &subject, email.as_deref(), name).await?;
    let user = match user {
        Ok(u) => u,
        Err(reason) => return Ok(back_with(reason)),
    };
    if user.disabled {
        return Ok(back_with("disabled"));
    }
    let (token, hash) = new_session_token();
    users::create_session(pool, user.id, &hash, SESSION_TTL).await?;
    let mut response = Redirect::to("/").into_response();
    response
        .headers_mut()
        .insert(header::SET_COOKIE, set_cookie(&token, state.cookie_secure));
    *response.status_mut() = StatusCode::SEE_OTHER;
    Ok(response)
}

/// The user for a verified sign-in, or the reason there is none.
async fn find_or_create(
    pool: &PgPool,
    org: uuid::Uuid,
    config: &OidcConfig,
    subject: &str,
    email: Option<&str>,
    name: Option<String>,
) -> Result<Result<users::UserRow, &'static str>, ApiError> {
    if let Some(u) = users::user_by_oidc_subject(pool, org, subject).await? {
        return Ok(Ok(u));
    }
    let Some(email) = email else {
        return Ok(Err("no_email"));
    };
    if let Some(u) = users::user_by_email(pool, org, email).await? {
        users::link_oidc(pool, u.id, subject, Some(email)).await?;
        tracing::info!(user = %u.username, "existing user tied to the identity provider");
        return Ok(Ok(u));
    }
    if !config.auto_create {
        return Ok(Err("no_account"));
    }
    // Only people the source knows get a login made for them.
    let person = sqlx::query_as::<_, (uuid::Uuid, String)>(
        "select id, display_name from identity
          where org_id = $1 and lower(primary_email) = $2 and upper_inf(validity)
            and merged_into is null and status = 'active'
          order by lower(validity) limit 1",
    )
    .bind(org)
    .bind(email)
    .fetch_optional(pool)
    .await?;
    let Some((identity_id, person_name)) = person else {
        return Ok(Err("no_account"));
    };
    let display_name = name.unwrap_or(person_name);
    let user = users::create_sso_user(
        pool,
        org,
        email,
        &display_name,
        email,
        subject,
        Some(identity_id),
    )
    .await?;
    tracing::info!(user = %user.username, "viewer created from the identity provider");
    Ok(Ok(user))
}
