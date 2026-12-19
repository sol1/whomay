//! Single sign-on through the organisation's identity provider (OpenID
//! Connect, authorization code flow with PKCE).
//!
//! Configured under Admin, Settings (or from the environment as a
//! fallback): issuer, client id, client secret, the base URL the provider
//! sends the browser back to (`<base>/api/v1/auth/oidc/callback`), a name
//! for the button, and whether anyone the people source knows may sign in
//! or only existing users. The settings are read on every sign-in, so a
//! change takes effect at once; discovery is cached until they change.
//!
//! Who gets in: a user already tied to the provider's subject; else a
//! user whose email (or whose person's email) matches; else, when
//! auto-create is on, anyone the provider signs in, who becomes a viewer,
//! tied to their person when the people source knows the email. Everyone
//! else is turned away. Roles stay whomay's to give.

use std::sync::Arc;

use axum::{
    extract::{Query, State},
    http::{StatusCode, header},
    response::{IntoResponse, Redirect, Response},
};
use openidconnect::core::{CoreAuthenticationFlow, CoreClient, CoreProviderMetadata};
use openidconnect::{
    AuthType, AuthorizationCode, ClientId, ClientSecret, CsrfToken, EndpointMaybeSet,
    EndpointNotSet, EndpointSet, IssuerUrl, Nonce, OAuth2TokenResponse, PkceCodeChallenge,
    PkceCodeVerifier, RedirectUrl, Scope, TokenResponse,
};
use serde::Deserialize;
use tokio::sync::RwLock;
use whomay_db::PgPool;
use whomay_db::auth::new_session_token;
use whomay_db::groups;
use whomay_db::settings::{self, OidcAuthMethod, Settings};
use whomay_db::users;

use crate::auth::{SESSION_TTL, cookie_secure, set_cookie};
use crate::{ApiError, AppState};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OidcConfig {
    pub issuer: String,
    pub client_id: String,
    pub client_secret: String,
    pub redirect_url: String,
    /// What the button says: "Sign in with {name}".
    pub name: String,
    /// Create a viewer login for anyone the people source knows.
    pub auto_create: bool,
    /// The claim that carries the provider's groups.
    pub groups_claim: String,
    /// Ask for the `groups` scope.
    pub groups_scope: bool,
    /// How the client secret is sent to the token endpoint.
    pub auth_method: OidcAuthMethod,
    /// Turn away anyone no group maps.
    pub require_group: bool,
}

impl OidcConfig {
    /// `None` when nothing is set; an error when something is set but
    /// not enough of it.
    pub fn from_settings(s: &Settings) -> Result<Option<Self>, String> {
        let o = &s.oidc;
        if o.issuer.is_none() && o.client_id.is_none() && o.client_secret.is_none() {
            return Ok(None);
        }
        let base = s.base_url.as_ref().ok_or(
            "the base URL is needed for single sign-on: the provider sends the browser back to it",
        )?;
        Ok(Some(Self {
            issuer: o.issuer.clone().ok_or("the issuer is not set")?,
            client_id: o.client_id.clone().ok_or("the client id is not set")?,
            client_secret: o
                .client_secret
                .clone()
                .ok_or("the client secret is not set")?,
            redirect_url: format!("{}/api/v1/auth/oidc/callback", base.trim_end_matches('/')),
            name: o.display_name(),
            auto_create: o.auto_create,
            groups_claim: o.claim_name(),
            groups_scope: o.groups_scope,
            require_group: o.require_group,
            auth_method: o.auth_method,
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
/// The HTTP client and the discovered provider, kept while the settings
/// it was built from stay the same.
pub struct Oidc {
    pub(crate) http: openidconnect::reqwest::Client,
    client: RwLock<Option<(OidcConfig, Arc<Client>)>>,
}

impl Oidc {
    pub fn new() -> Result<Self, String> {
        // The provider must not be able to bounce the token request
        // somewhere else.
        let http = openidconnect::reqwest::ClientBuilder::new()
            .redirect(openidconnect::reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self {
            http,
            client: RwLock::new(None),
        })
    }

    /// Discovery with the saved issuer. Providers are exact about the
    /// trailing slash in their issuer and people are not, so a mismatch
    /// only in that character is retried with the other spelling.
    async fn metadata(&self, config: &OidcConfig) -> Result<CoreProviderMetadata, String> {
        match self.discover_at(&config.issuer).await {
            Ok(m) => Ok(m),
            Err(e) if e.contains("unexpected issuer URI") => {
                let other = match config.issuer.strip_suffix('/') {
                    Some(bare) => bare.to_string(),
                    None => format!("{}/", config.issuer),
                };
                match self.discover_at(&other).await {
                    Ok(m) => {
                        tracing::info!(saved = %config.issuer, provider = %other, "issuer differs from the saved one by its trailing slash; using the provider's");
                        Ok(m)
                    }
                    Err(_) => Err(format!(
                        "discovery at {} failed: {e}. Save the issuer exactly as the provider states it.",
                        config.issuer
                    )),
                }
            }
            Err(e) => Err(format!("discovery at {} failed: {e}", config.issuer)),
        }
    }

    async fn discover_at(&self, issuer: &str) -> Result<CoreProviderMetadata, String> {
        let issuer = IssuerUrl::new(issuer.to_string()).map_err(|e| e.to_string())?;
        CoreProviderMetadata::discover_async(issuer, &self.http)
            .await
            .map_err(|e| e.to_string())
    }

    /// Runs discovery and says what was found, for the settings page.
    pub async fn discover(&self, config: &OidcConfig) -> Result<String, String> {
        let metadata = self.metadata(config).await?;
        Ok(format!(
            "{} answered. Sign-in happens at {}; the redirect URI to register there is {}.",
            metadata.issuer().as_str(),
            metadata.authorization_endpoint().as_str(),
            config.redirect_url
        ))
    }

    /// The client for these settings, discovered once per change.
    async fn client(&self, config: &OidcConfig) -> Result<Arc<Client>, String> {
        if let Some((known, client)) = self.client.read().await.as_ref()
            && known == config
        {
            return Ok(client.clone());
        }
        let metadata = self.metadata(config).await?;
        let client = CoreClient::from_provider_metadata(
            metadata,
            ClientId::new(config.client_id.clone()),
            Some(ClientSecret::new(config.client_secret.clone())),
        )
        .set_redirect_uri(RedirectUrl::new(config.redirect_url.clone()).map_err(|e| e.to_string())?)
        .set_auth_type(match config.auth_method {
            OidcAuthMethod::Basic => AuthType::BasicAuth,
            OidcAuthMethod::Post => AuthType::RequestBody,
        });
        let client = Arc::new(client);
        *self.client.write().await = Some((config.clone(), client.clone()));
        tracing::info!(issuer = %config.issuer, "identity provider discovered");
        Ok(client)
    }
}

/// The settings as they stand, or why sign-in is not possible.
async fn config(state: &AppState) -> Result<OidcConfig, ApiError> {
    let pool = state.pool.as_ref().ok_or(ApiError::NoDatabase)?;
    let org = state.org_id.ok_or(ApiError::NoDatabase)?;
    let current = settings::load(pool, org).await?;
    match OidcConfig::from_settings(&current) {
        Ok(Some(c)) => Ok(c),
        Ok(None) => Err(ApiError::NotFound(
            "single sign-on is not configured".into(),
        )),
        Err(reason) => Err(ApiError::NotFound(format!(
            "single sign-on is not configured: {reason}"
        ))),
    }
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
    let config = config(&state).await?;
    let client = match state.oidc.client(&config).await {
        Ok(c) => c,
        Err(error) => {
            tracing::error!(%error, "single sign-on unavailable");
            return Ok(back_with("provider"));
        }
    };
    let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
    let mut request = client
        .authorize_url(
            CoreAuthenticationFlow::AuthorizationCode,
            CsrfToken::new_random,
            Nonce::new_random,
        )
        .add_scope(Scope::new("email".into()))
        .add_scope(Scope::new("profile".into()))
        .set_pkce_challenge(challenge);
    if config.groups_scope {
        request = request.add_scope(Scope::new("groups".into()));
    }
    let (url, csrf, nonce) = request.url();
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
    let config = config(&state).await?;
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
    let client = match state.oidc.client(&config).await {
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
            .request_async(&state.oidc.http)
            .await
            .map_err(|e| e.to_string()),
        Err(e) => Err(e),
    };
    let token = match token {
        Ok(t) => t,
        Err(error) => {
            if error.contains("client_secret_post") || error.contains("client_secret_basic") {
                tracing::warn!(%error, "token exchange failed: the provider wants the client secret sent the other way; change 'Client authentication' under Admin, Settings, or the application's setting at the provider");
            } else {
                tracing::warn!(%error, "token exchange failed");
            }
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
    let subject = format!("{}|{}", config.issuer, claims.subject().as_str());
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

    // The provider's groups, from the token that was just verified.
    let sent = groups_in_claim(id_token, &config.groups_claim);
    let mapped = groups::matching_claims(pool, org, &sent).await?;
    if config.require_group && mapped.is_empty() {
        tracing::warn!(
            subject,
            claims = sent.len(),
            "sign-in refused: no group maps"
        );
        return Ok(back_with("no_group"));
    }
    let user = find_or_create(pool, org, &config, &subject, email.as_deref(), name).await?;
    let user = match user {
        Ok(u) => u,
        Err(reason) => return Ok(back_with(reason)),
    };
    if user.disabled {
        return Ok(back_with("disabled"));
    }
    let ids: Vec<uuid::Uuid> = mapped.iter().map(|g| g.id).collect();
    groups::set_idp_memberships(pool, user.id, &ids).await?;
    if !mapped.is_empty() {
        tracing::info!(user = %user.username, groups = ?mapped.iter().map(|g| g.name.as_str()).collect::<Vec<_>>(), "groups from the identity provider");
    } else if sent.is_empty() {
        tracing::info!(user = %user.username, claim = %config.groups_claim, "the token carried no groups claim, so no group membership was set");
    } else {
        tracing::info!(user = %user.username, sent = ?sent, "none of the provider's groups maps to a whomay group");
    }
    let (token, hash) = new_session_token();
    users::create_session(pool, user.id, &hash, SESSION_TTL).await?;
    let mut response = Redirect::to("/").into_response();
    response.headers_mut().insert(
        header::SET_COOKIE,
        set_cookie(&token, cookie_secure(&state).await),
    );
    *response.status_mut() = StatusCode::SEE_OTHER;
    Ok(response)
}

/// The values of one claim in a verified ID token, as a list: a JSON
/// array of strings, or one string. The token's signature was checked by
/// the caller; this only reads a claim the library has no field for.
fn groups_in_claim<T: serde::Serialize>(id_token: &T, claim: &str) -> Vec<String> {
    let Ok(serde_json::Value::String(jwt)) = serde_json::to_value(id_token) else {
        return Vec::new();
    };
    let Some(payload) = jwt.split('.').nth(1) else {
        return Vec::new();
    };
    use base64::Engine;
    let Ok(bytes) = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(payload) else {
        return Vec::new();
    };
    let Ok(claims) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
        return Vec::new();
    };
    match claims.get(claim) {
        Some(serde_json::Value::Array(items)) => items
            .iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect(),
        Some(serde_json::Value::String(one)) => vec![one.clone()],
        _ => Vec::new(),
    }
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
        tracing::warn!(
            subject,
            "sign-in carried no email claim, so no login can be matched"
        );
        return Ok(Err("no_email"));
    };
    if let Some(u) = users::user_by_email(pool, org, email).await? {
        users::link_oidc(pool, u.id, subject, Some(email)).await?;
        tracing::info!(user = %u.username, "existing user tied to the identity provider");
        return Ok(Ok(u));
    }
    if !config.auto_create {
        tracing::warn!(
            email,
            subject,
            "sign-in matched no login by subject or email, and logins are not created automatically"
        );
        return Ok(Err("no_account"));
    }
    // The provider vouched for them, so they get a viewer login. When the
    // people source knows the email the login is tied to that person from
    // the start; otherwise an admin can tie it later under Users.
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
    let (identity_id, person_name) = match person {
        Some((id, n)) => (Some(id), Some(n)),
        None => (None, None),
    };
    let display_name = name
        .or(person_name)
        .unwrap_or_else(|| email.split('@').next().unwrap_or(email).to_string());
    let user = users::create_sso_user(pool, org, email, &display_name, email, subject, identity_id)
        .await?;
    tracing::info!(
        user = %user.username,
        linked_to_person = identity_id.is_some(),
        "viewer created from the identity provider"
    );
    Ok(Ok(user))
}

#[cfg(test)]
mod tests {
    use super::groups_in_claim;
    use base64::Engine;

    fn token(payload: serde_json::Value) -> String {
        let b64 = |s: &[u8]| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(s);
        format!(
            "{}.{}.{}",
            b64(br#"{"alg":"none"}"#),
            b64(payload.to_string().as_bytes()),
            b64(b"sig")
        )
    }

    #[test]
    fn groups_come_from_a_list_or_a_string_and_any_claim_name() {
        let t = token(serde_json::json!({"sub": "x", "groups": ["Ops", "Admins"], "roles": "one"}));
        assert_eq!(groups_in_claim(&t, "groups"), vec!["Ops", "Admins"]);
        assert_eq!(groups_in_claim(&t, "roles"), vec!["one"]);
        assert!(groups_in_claim(&t, "missing").is_empty());
        assert!(groups_in_claim(&"not a token".to_string(), "groups").is_empty());
    }
}
