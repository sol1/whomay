//! Settings an admin changes from the console, with the environment as a
//! fallback for deployments that set them there. Secrets are stored
//! encrypted (see `secrets`) and never shown back; the console only learns
//! that one is set.
//!
//! Two tables: `setting` for the server (where the console lives, how mail
//! goes out, which identity provider signs people in) and `system_setting`
//! for a system's connector variables (`BATON_*`).

use std::collections::HashMap;

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};
use sqlx::Row;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{PgPool, secrets};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema, Default)]
#[serde(rename_all = "snake_case")]
pub enum MailSecurity {
    /// TLS from the first byte, usually port 465.
    #[default]
    Tls,
    /// Plain connection upgraded with STARTTLS, usually port 587.
    StartTls,
    /// No encryption; only for a relay on the same host.
    None,
}

/// How mail goes out. The password only ever lives in memory on the server.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MailSettings {
    pub host: Option<String>,
    pub port: Option<u16>,
    pub security: MailSecurity,
    pub username: Option<String>,
    pub password: Option<String>,
    pub from: Option<String>,
}

impl MailSettings {
    pub fn configured(&self) -> bool {
        self.host.is_some() && self.from.is_some()
    }
}

/// How the client secret reaches the provider's token endpoint. Providers
/// enforce the method their application record names and refuse the other.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema, Default)]
#[serde(rename_all = "snake_case")]
pub enum OidcAuthMethod {
    /// HTTP Basic on the token request: `client_secret_basic`, the one
    /// every provider must support and most default to.
    #[default]
    Basic,
    /// In the request body: `client_secret_post`, JumpCloud's default.
    Post,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OidcSettings {
    pub issuer: Option<String>,
    pub client_id: Option<String>,
    pub client_secret: Option<String>,
    /// What the button says: "Sign in with {name}".
    pub name: Option<String>,
    /// Create a viewer login for anyone the people source knows.
    pub auto_create: bool,
    /// The claim that carries the provider's groups; `groups` when unset.
    pub groups_claim: Option<String>,
    /// Ask for the `groups` scope (JumpCloud, Okta); off for Entra.
    pub groups_scope: bool,
    /// Turn away anyone no group maps.
    pub require_group: bool,
    /// How the client secret is sent to the token endpoint.
    pub auth_method: OidcAuthMethod,
}

impl OidcSettings {
    pub fn configured(&self) -> bool {
        self.issuer.is_some() && self.client_id.is_some() && self.client_secret.is_some()
    }

    pub fn display_name(&self) -> String {
        self.name.clone().unwrap_or_else(|| "single sign-on".into())
    }

    pub fn claim_name(&self) -> String {
        self.groups_claim.clone().unwrap_or_else(|| "groups".into())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Settings {
    /// Where the console is reached, no trailing slash.
    pub base_url: Option<String>,
    pub mail: MailSettings,
    pub oidc: OidcSettings,
    /// Keys served from the environment because the console has no value.
    pub from_env: Vec<String>,
}

impl Settings {
    pub fn redirect_url(&self) -> Option<String> {
        self.base_url
            .as_ref()
            .map(|b| format!("{}/api/v1/auth/oidc/callback", b.trim_end_matches('/')))
    }

    /// The console is served over HTTPS, so the session cookie is Secure.
    pub fn https(&self) -> bool {
        self.base_url
            .as_deref()
            .is_some_and(|b| b.starts_with("https://"))
    }
}

pub const SECRET_KEYS: &[&str] = &["mail.password", "oidc.client_secret"];

fn is_secret(key: &str) -> bool {
    SECRET_KEYS.contains(&key)
}

/// What the environment would say, by key.
fn env_map() -> HashMap<String, Value> {
    let get = |k: &str| {
        std::env::var(k)
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    };
    let mut m = HashMap::new();
    if let Some(b) = get("WHOMAY_BASE_URL") {
        m.insert("base_url".into(), json!(b.trim_end_matches('/')));
    }
    if let Some(u) = get("WHOMAY_SMTP_URL")
        && let Ok(url) = url::Url::parse(&u)
    {
        if let Some(host) = url.host_str() {
            m.insert("mail.host".into(), json!(host));
        }
        if let Some(port) = url.port() {
            m.insert("mail.port".into(), json!(port));
        }
        let security = match url.scheme() {
            "smtps" => MailSecurity::Tls,
            _ => MailSecurity::StartTls,
        };
        m.insert("mail.security".into(), json!(security));
        if !url.username().is_empty() {
            let user = percent_decode(url.username());
            m.insert("mail.username".into(), json!(user));
        }
        if let Some(password) = url.password() {
            m.insert("mail.password".into(), json!(percent_decode(password)));
        }
    }
    if let Some(f) = get("WHOMAY_MAIL_FROM") {
        m.insert("mail.from".into(), json!(f));
    }
    for (key, var) in [
        ("oidc.issuer", "WHOMAY_OIDC_ISSUER"),
        ("oidc.client_id", "WHOMAY_OIDC_CLIENT_ID"),
        ("oidc.client_secret", "WHOMAY_OIDC_CLIENT_SECRET"),
        ("oidc.name", "WHOMAY_OIDC_NAME"),
    ] {
        if let Some(v) = get(var) {
            m.insert(key.into(), json!(v));
        }
    }
    if let Some(v) = get("WHOMAY_OIDC_AUTO_CREATE") {
        let on = !matches!(
            v.to_ascii_lowercase().as_str(),
            "false" | "no" | "0" | "off"
        );
        m.insert("oidc.auto_create".into(), json!(on));
    }
    if let Some(v) = get("WHOMAY_OIDC_AUTH_METHOD") {
        let method = match v.to_ascii_lowercase().as_str() {
            "post" | "client_secret_post" => OidcAuthMethod::Post,
            _ => OidcAuthMethod::Basic,
        };
        m.insert("oidc.auth_method".into(), json!(method));
    }
    m
}

fn percent_decode(s: &str) -> String {
    let mut out = Vec::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Stored rows, secrets decrypted. A secret that cannot be decrypted is
/// logged and left out, so the rest of the console still works.
async fn stored(pool: &PgPool, org_id: Uuid) -> sqlx::Result<HashMap<String, Value>> {
    let rows = sqlx::query("select key, value, value_enc from setting where org_id = $1")
        .bind(org_id)
        .fetch_all(pool)
        .await?;
    let mut m = HashMap::new();
    for row in rows {
        let key: String = row.try_get("key")?;
        let plain: Option<Value> = row.try_get("value")?;
        let sealed: Option<Vec<u8>> = row.try_get("value_enc")?;
        match (plain, sealed) {
            (Some(v), _) => {
                m.insert(key, v);
            }
            (None, Some(bytes)) => match secrets::decrypt(&bytes) {
                Ok(v) => {
                    m.insert(key, json!(v));
                }
                Err(error) => tracing::error!(key, %error, "setting unreadable"),
            },
            (None, None) => {}
        }
    }
    Ok(m)
}

fn string(m: &HashMap<String, Value>, key: &str) -> Option<String> {
    m.get(key)
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .filter(|s| !s.is_empty())
}

/// The console's values over the environment's.
pub async fn load(pool: &PgPool, org_id: Uuid) -> sqlx::Result<Settings> {
    let mut m = env_map();
    let mut from_env: Vec<String> = m.keys().cloned().collect();
    for (k, v) in stored(pool, org_id).await? {
        from_env.retain(|e| e != &k);
        m.insert(k, v);
    }
    from_env.sort();
    Ok(Settings {
        base_url: string(&m, "base_url").map(|b| b.trim_end_matches('/').to_string()),
        mail: MailSettings {
            host: string(&m, "mail.host"),
            port: m
                .get("mail.port")
                .and_then(|v| v.as_u64())
                .and_then(|p| u16::try_from(p).ok()),
            security: m
                .get("mail.security")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default(),
            username: string(&m, "mail.username"),
            password: string(&m, "mail.password"),
            from: string(&m, "mail.from"),
        },
        oidc: OidcSettings {
            issuer: string(&m, "oidc.issuer"),
            client_id: string(&m, "oidc.client_id"),
            client_secret: string(&m, "oidc.client_secret"),
            name: string(&m, "oidc.name"),
            auto_create: m
                .get("oidc.auto_create")
                .and_then(|v| v.as_bool())
                .unwrap_or(true),
            groups_claim: string(&m, "oidc.groups_claim"),
            groups_scope: m
                .get("oidc.groups_scope")
                .and_then(|v| v.as_bool())
                .unwrap_or(true),
            require_group: m
                .get("oidc.require_group")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            auth_method: m
                .get("oidc.auth_method")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default(),
        },
        from_env,
    })
}

/// What the console sees: every setting, secrets as whether they are set.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SettingsView {
    pub base_url: Option<String>,
    pub mail_host: Option<String>,
    pub mail_port: Option<u16>,
    pub mail_security: MailSecurity,
    pub mail_username: Option<String>,
    pub mail_password_set: bool,
    pub mail_from: Option<String>,
    /// Mail is configured well enough to try sending.
    pub mail_configured: bool,
    pub oidc_issuer: Option<String>,
    pub oidc_client_id: Option<String>,
    pub oidc_client_secret_set: bool,
    pub oidc_name: Option<String>,
    pub oidc_auto_create: bool,
    pub oidc_groups_claim: String,
    pub oidc_groups_scope: bool,
    pub oidc_require_group: bool,
    pub oidc_auth_method: OidcAuthMethod,
    pub oidc_configured: bool,
    /// Where the identity provider must send the browser back to.
    pub oidc_redirect_url: Option<String>,
    /// Keys served from the environment because the console has no value.
    pub from_env: Vec<String>,
}

impl From<&Settings> for SettingsView {
    fn from(s: &Settings) -> Self {
        Self {
            base_url: s.base_url.clone(),
            mail_host: s.mail.host.clone(),
            mail_port: s.mail.port,
            mail_security: s.mail.security,
            mail_username: s.mail.username.clone(),
            mail_password_set: s.mail.password.is_some(),
            mail_from: s.mail.from.clone(),
            mail_configured: s.mail.configured(),
            oidc_issuer: s.oidc.issuer.clone(),
            oidc_client_id: s.oidc.client_id.clone(),
            oidc_client_secret_set: s.oidc.client_secret.is_some(),
            oidc_name: s.oidc.name.clone(),
            oidc_auto_create: s.oidc.auto_create,
            oidc_groups_claim: s.oidc.claim_name(),
            oidc_groups_scope: s.oidc.groups_scope,
            oidc_require_group: s.oidc.require_group,
            oidc_auth_method: s.oidc.auth_method,
            oidc_configured: s.oidc.configured() && s.base_url.is_some(),
            oidc_redirect_url: s.redirect_url(),
            from_env: s.from_env.clone(),
        }
    }
}

/// `Option<Option<T>>` from JSON: absent keeps, `null` clears, a value sets.
fn some<'de, T, D>(d: D) -> Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    Option::<T>::deserialize(d).map(Some)
}

/// Changes from the console. A field left out keeps its value, `null`
/// clears it, and a value sets it; an empty string clears too.
#[derive(Debug, Default, Deserialize, ToSchema)]
pub struct SettingsPatch {
    #[serde(default, deserialize_with = "some")]
    pub base_url: Option<Option<String>>,
    #[serde(default, deserialize_with = "some")]
    pub mail_host: Option<Option<String>>,
    #[serde(default, deserialize_with = "some")]
    pub mail_port: Option<Option<u16>>,
    #[serde(default, deserialize_with = "some")]
    pub mail_security: Option<Option<MailSecurity>>,
    #[serde(default, deserialize_with = "some")]
    pub mail_username: Option<Option<String>>,
    #[serde(default, deserialize_with = "some")]
    pub mail_password: Option<Option<String>>,
    #[serde(default, deserialize_with = "some")]
    pub mail_from: Option<Option<String>>,
    #[serde(default, deserialize_with = "some")]
    pub oidc_issuer: Option<Option<String>>,
    #[serde(default, deserialize_with = "some")]
    pub oidc_client_id: Option<Option<String>>,
    #[serde(default, deserialize_with = "some")]
    pub oidc_client_secret: Option<Option<String>>,
    #[serde(default, deserialize_with = "some")]
    pub oidc_name: Option<Option<String>>,
    #[serde(default, deserialize_with = "some")]
    pub oidc_auto_create: Option<Option<bool>>,
    #[serde(default, deserialize_with = "some")]
    pub oidc_groups_claim: Option<Option<String>>,
    #[serde(default, deserialize_with = "some")]
    pub oidc_groups_scope: Option<Option<bool>>,
    #[serde(default, deserialize_with = "some")]
    pub oidc_require_group: Option<Option<bool>>,
    #[serde(default, deserialize_with = "some")]
    pub oidc_auth_method: Option<Option<OidcAuthMethod>>,
}

impl SettingsPatch {
    /// The rows to write: key and value, `None` to clear.
    pub fn changes(&self) -> Vec<(&'static str, Option<Value>)> {
        fn text(v: &Option<Option<String>>) -> Option<Option<Value>> {
            v.as_ref().map(|inner| {
                inner
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|s| json!(s))
            })
        }
        let mut out = Vec::new();
        if let Some(v) = text(&self.base_url) {
            out.push((
                "base_url",
                v.map(|v| json!(v.as_str().unwrap_or_default().trim_end_matches('/'))),
            ));
        }
        if let Some(v) = text(&self.mail_host) {
            out.push(("mail.host", v));
        }
        if let Some(v) = &self.mail_port {
            out.push(("mail.port", v.map(|p| json!(p))));
        }
        if let Some(v) = &self.mail_security {
            out.push(("mail.security", v.map(|s| json!(s))));
        }
        if let Some(v) = text(&self.mail_username) {
            out.push(("mail.username", v));
        }
        if let Some(v) = text(&self.mail_password) {
            out.push(("mail.password", v));
        }
        if let Some(v) = text(&self.mail_from) {
            out.push(("mail.from", v));
        }
        if let Some(v) = text(&self.oidc_issuer) {
            out.push(("oidc.issuer", v));
        }
        if let Some(v) = text(&self.oidc_client_id) {
            out.push(("oidc.client_id", v));
        }
        if let Some(v) = text(&self.oidc_client_secret) {
            out.push(("oidc.client_secret", v));
        }
        if let Some(v) = text(&self.oidc_name) {
            out.push(("oidc.name", v));
        }
        if let Some(v) = &self.oidc_auto_create {
            out.push(("oidc.auto_create", v.map(|b| json!(b))));
        }
        if let Some(v) = text(&self.oidc_groups_claim) {
            out.push(("oidc.groups_claim", v));
        }
        if let Some(v) = &self.oidc_groups_scope {
            out.push(("oidc.groups_scope", v.map(|b| json!(b))));
        }
        if let Some(v) = &self.oidc_require_group {
            out.push(("oidc.require_group", v.map(|b| json!(b))));
        }
        if let Some(v) = &self.oidc_auth_method {
            out.push(("oidc.auth_method", v.map(|m| json!(m))));
        }
        out
    }
}

/// Writes a patch. Secrets are encrypted on the way in.
pub async fn save(pool: &PgPool, org_id: Uuid, patch: &SettingsPatch) -> sqlx::Result<()> {
    let mut tx = pool.begin().await?;
    for (key, value) in patch.changes() {
        match value {
            None => {
                sqlx::query("delete from setting where org_id = $1 and key = $2")
                    .bind(org_id)
                    .bind(key)
                    .execute(&mut *tx)
                    .await?;
            }
            Some(v) => {
                let (plain, sealed) = if is_secret(key) {
                    let text = v.as_str().unwrap_or_default();
                    let sealed =
                        secrets::encrypt(text).map_err(|e| sqlx::Error::Encode(Box::new(e)))?;
                    (None, Some(sealed))
                } else {
                    (Some(v), None)
                };
                sqlx::query(
                    "insert into setting (org_id, key, value, value_enc) values ($1, $2, $3, $4)
                     on conflict (org_id, key) do update
                         set value = excluded.value, value_enc = excluded.value_enc, updated_at = now()",
                )
                .bind(org_id)
                .bind(key)
                .bind(plain)
                .bind(sealed)
                .execute(&mut *tx)
                .await?;
            }
        }
    }
    tx.commit().await
}

/// A system's connector variable as the console sees it.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SystemSetting {
    pub key: String,
    /// Shown for a plain setting; `None` for a secret.
    pub value: Option<String>,
    pub secret: bool,
}

/// What the console holds for a system: key, value, secret.
pub async fn system_values(
    pool: &PgPool,
    system_id: Uuid,
) -> sqlx::Result<Vec<(String, String, bool)>> {
    let rows = sqlx::query(
        "select key, value_enc, secret from system_setting where system_id = $1 order by key",
    )
    .bind(system_id)
    .fetch_all(pool)
    .await?;
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let key: String = row.try_get("key")?;
        let sealed: Vec<u8> = row.try_get("value_enc")?;
        let secret: bool = row.try_get("secret")?;
        match secrets::decrypt(&sealed) {
            Ok(value) => out.push((key, value, secret)),
            Err(error) => tracing::error!(key, %error, "system setting unreadable"),
        }
    }
    Ok(out)
}

/// Sets or, with `None`, clears one of a system's connector variables.
pub async fn set_system_value(
    pool: &PgPool,
    system_id: Uuid,
    key: &str,
    value: Option<&str>,
    secret: bool,
) -> sqlx::Result<()> {
    match value.map(str::trim).filter(|v| !v.is_empty()) {
        None => {
            sqlx::query("delete from system_setting where system_id = $1 and key = $2")
                .bind(system_id)
                .bind(key)
                .execute(pool)
                .await?;
        }
        Some(v) => {
            let sealed = secrets::encrypt(v).map_err(|e| sqlx::Error::Encode(Box::new(e)))?;
            sqlx::query(
                "insert into system_setting (system_id, key, value_enc, secret) values ($1, $2, $3, $4)
                 on conflict (system_id, key) do update
                     set value_enc = excluded.value_enc, secret = excluded.secret, updated_at = now()",
            )
            .bind(system_id)
            .bind(key)
            .bind(sealed)
            .bind(secret)
            .execute(pool)
            .await?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_patch_lists_only_what_it_touches() {
        let patch: SettingsPatch = serde_json::from_str(
            r#"{"base_url": "https://whomay.example.com/", "mail_port": null, "mail_password": "", "oidc_auto_create": false}"#,
        )
        .unwrap();
        let changes = patch.changes();
        assert_eq!(
            changes,
            vec![
                ("base_url", Some(json!("https://whomay.example.com"))),
                ("mail.port", None),
                ("mail.password", None),
                ("oidc.auto_create", Some(json!(false))),
            ]
        );
        let none: SettingsPatch = serde_json::from_str("{}").unwrap();
        assert!(none.changes().is_empty());
    }

    #[test]
    fn percent_encoding_in_an_smtp_url_is_undone() {
        assert_eq!(percent_decode("p%40ss%3Aword"), "p@ss:word");
        assert_eq!(percent_decode("plain"), "plain");
        assert_eq!(percent_decode("bad%"), "bad%");
    }
}
