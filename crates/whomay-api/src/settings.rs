//! Settings from the console: where it lives, how mail goes out, who signs
//! people in; and a system's connector variables. Secrets go in encrypted
//! and never come back out: the console learns only that one is set.

use std::collections::BTreeMap;

use axum::{
    Json,
    extract::{Path, State},
};
use serde::Serialize;
use utoipa::ToSchema;
use whomay_db::connectors::{self, SettingKind};
use whomay_db::settings::{self, SettingsPatch, SettingsView, SystemSetting};
use whomay_sync::mail::Mailer;

use crate::auth::Admin;
use crate::oidc::OidcConfig;
use crate::{ApiError, AppState, ErrorBody, org, pool, system};

#[utoipa::path(
    get,
    path = "/api/v1/settings",
    responses(
        (status = 200, description = "The console's settings; secrets as whether they are set", body = SettingsView),
        (status = 403, description = "Admins only", body = ErrorBody),
    )
)]
pub async fn get_settings(
    State(state): State<AppState>,
    _admin: Admin,
) -> Result<Json<SettingsView>, ApiError> {
    let current = settings::load(pool(&state)?, org(&state)?).await?;
    Ok(Json(SettingsView::from(&current)))
}

fn is_http_url(s: &str) -> bool {
    (s.starts_with("https://") || s.starts_with("http://")) && s.len() > 8 && !s.contains(' ')
}

fn validate(patch: &SettingsPatch) -> Result<(), ApiError> {
    if let Some(Some(url)) = &patch.base_url
        && !url.trim().is_empty()
        && !is_http_url(url.trim())
    {
        return Err(ApiError::BadRequest(
            "the base URL must start with https:// or http://".into(),
        ));
    }
    if let Some(Some(issuer)) = &patch.oidc_issuer
        && !issuer.trim().is_empty()
        && !is_http_url(issuer.trim())
    {
        return Err(ApiError::BadRequest(
            "the issuer must be the provider's URL, starting with https://".into(),
        ));
    }
    if let Some(Some(0)) = patch.mail_port {
        return Err(ApiError::BadRequest(
            "the mail port must be 1 to 65535".into(),
        ));
    }
    if let Some(Some(from)) = &patch.mail_from
        && !from.trim().is_empty()
        && !from.contains('@')
    {
        return Err(ApiError::BadRequest(
            "the from address must be an email address, with or without a name".into(),
        ));
    }
    Ok(())
}

#[utoipa::path(
    put,
    path = "/api/v1/settings",
    request_body = SettingsPatch,
    responses(
        (status = 200, description = "Settings saved; the result", body = SettingsView),
        (status = 400, description = "A value does not fit", body = ErrorBody),
        (status = 403, description = "Admins only", body = ErrorBody),
    )
)]
pub async fn put_settings(
    State(state): State<AppState>,
    _admin: Admin,
    Json(patch): Json<SettingsPatch>,
) -> Result<Json<SettingsView>, ApiError> {
    let pool = pool(&state)?;
    let org = org(&state)?;
    validate(&patch)?;
    settings::save(pool, org, &patch).await?;
    let current = settings::load(pool, org).await?;
    Ok(Json(SettingsView::from(&current)))
}

/// What a test of the settings found.
#[derive(Serialize, ToSchema)]
pub struct TestResult {
    pub detail: String,
}

/// Where a user's mail goes: their own address, else their person's.
async fn email_for(pool: &whomay_db::PgPool, user_id: uuid::Uuid) -> sqlx::Result<Option<String>> {
    sqlx::query_scalar(
        "select coalesce(u.email, i.primary_email) from app_user u
           left join identity i on i.id = u.identity_id where u.id = $1",
    )
    .bind(user_id)
    .fetch_one(pool)
    .await
}

#[utoipa::path(
    post,
    path = "/api/v1/settings/mail/test",
    responses(
        (status = 200, description = "A test message went out to the admin's own address", body = TestResult),
        (status = 400, description = "Mail is not configured, or the admin has no email", body = ErrorBody),
        (status = 502, description = "The mail server refused", body = ErrorBody),
    )
)]
pub async fn test_mail(
    State(state): State<AppState>,
    admin: Admin,
) -> Result<Json<TestResult>, ApiError> {
    let pool = pool(&state)?;
    let current = settings::load(pool, org(&state)?).await?;
    let mailer = Mailer::from_settings(&current)
        .map_err(|e| ApiError::BadRequest(e.to_string()))?
        .ok_or_else(|| {
            ApiError::BadRequest("mail is not configured: set a host and a from address".into())
        })?;
    let email = email_for(pool, admin.0.id).await?.ok_or_else(|| {
        ApiError::BadRequest(
            "your login has no email to send to: set one under Users, or link it to a person"
                .into(),
        )
    })?;
    mailer
        .send_test(&email, Some(&admin.0.display_name))
        .await
        .map_err(|e| ApiError::Upstream(e.to_string()))?;
    Ok(Json(TestResult {
        detail: format!("Sent to {email}."),
    }))
}

#[utoipa::path(
    post,
    path = "/api/v1/settings/oidc/test",
    responses(
        (status = 200, description = "The identity provider answered discovery", body = TestResult),
        (status = 400, description = "Single sign-on is not configured", body = ErrorBody),
        (status = 502, description = "The provider could not be reached or answered badly", body = ErrorBody),
    )
)]
pub async fn test_oidc(
    State(state): State<AppState>,
    _admin: Admin,
) -> Result<Json<TestResult>, ApiError> {
    let current = settings::load(pool(&state)?, org(&state)?).await?;
    let config = OidcConfig::from_settings(&current)
        .map_err(ApiError::BadRequest)?
        .ok_or_else(|| {
            ApiError::BadRequest(
                "single sign-on is not configured: set the issuer, client id and client secret"
                    .into(),
            )
        })?;
    let detail = state
        .oidc
        .discover(&config)
        .await
        .map_err(ApiError::Upstream)?;
    Ok(Json(TestResult { detail }))
}

#[utoipa::path(
    get,
    path = "/api/v1/sources/{slug}/settings",
    params(("slug" = String, Path, description = "System slug")),
    responses(
        (status = 200, description = "The connector variables the console holds for the system; secret values withheld", body = Vec<SystemSetting>),
        (status = 404, description = "Unknown system", body = ErrorBody),
    )
)]
pub async fn system_settings(
    State(state): State<AppState>,
    _admin: Admin,
    Path(slug): Path<String>,
) -> Result<Json<Vec<SystemSetting>>, ApiError> {
    let pool = pool(&state)?;
    let system = system(pool, &slug).await?;
    Ok(Json(list_system(pool, system.id).await?))
}

async fn list_system(
    pool: &whomay_db::PgPool,
    system_id: uuid::Uuid,
) -> sqlx::Result<Vec<SystemSetting>> {
    Ok(settings::system_values(pool, system_id)
        .await?
        .into_iter()
        .map(|(key, value, secret)| SystemSetting {
            key,
            value: (!secret).then_some(value),
            secret,
        })
        .collect())
}

#[utoipa::path(
    put,
    path = "/api/v1/sources/{slug}/settings",
    params(("slug" = String, Path, description = "System slug")),
    request_body(content = BTreeMap<String, Option<String>>, description = "Variables to set, by name (BATON_...); null clears one"),
    responses(
        (status = 200, description = "What the console now holds for the system", body = Vec<SystemSetting>),
        (status = 400, description = "A name is not a BATON_ variable", body = ErrorBody),
        (status = 404, description = "Unknown system", body = ErrorBody),
    )
)]
pub async fn put_system_settings(
    State(state): State<AppState>,
    _admin: Admin,
    Path(slug): Path<String>,
    Json(values): Json<BTreeMap<String, Option<String>>>,
) -> Result<Json<Vec<SystemSetting>>, ApiError> {
    let pool = pool(&state)?;
    let org = org(&state)?;
    let system = system(pool, &slug).await?;
    let types = connectors::all(pool, org).await?;
    let binary = whomay_sync::baton_config(&system)
        .map(|b| b.binary)
        .unwrap_or_default();
    let kind_of = |key: &str| {
        connectors::for_binary(&types, &binary)
            .and_then(|t| t.settings.iter().find(|s| s.key == key))
            .map(|s| s.kind)
    };
    for (key, value) in &values {
        let well_formed = key.starts_with("BATON_")
            && key.len() > 6
            && key
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
        if !well_formed {
            return Err(ApiError::BadRequest(format!(
                "{key:?} is not a connector variable: names are BATON_UPPER_CASE"
            )));
        }
        // Anything the type does not call a plain value is kept secret.
        let secret = !matches!(kind_of(key), Some(SettingKind::Env));
        settings::set_system_value(pool, system.id, key, value.as_deref(), secret).await?;
    }
    Ok(Json(list_system(pool, system.id).await?))
}
