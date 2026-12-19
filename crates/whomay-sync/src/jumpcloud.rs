//! JumpCloud: the administrators the Baton connector names by id alone.
//!
//! `baton-jumpcloud` syncs directory users, groups and applications, and
//! grants console administration to each administrator by their admin
//! id. An administrator who is also a directory user comes out as that
//! user's account. One who is not (the console's own admins, service
//! accounts) comes out as an account with nothing but an id, so nobody
//! can tell who holds that access and correlation has nothing to match.
//!
//! After a sync of a JumpCloud system whomay asks JumpCloud's
//! administrators endpoint (`GET /api/users/{id}`) about every such
//! account, with the connector's own key (`BATON_API_KEY`, and
//! `BATON_ORG_ID` when set), and records the email, name, role and state.
//! The account is marked privileged: console administration is privileged
//! access, and ADR-0008 says a privileged account never makes a person of
//! its own. Set `config.admin_profile` to `false` to turn this off.

use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;
use whomay_db::queries::SystemRow;

pub const CONNECTOR: &str = "baton-jumpcloud";
const API: &str = "https://console.jumpcloud.com/api";

#[derive(Debug, thiserror::Error)]
pub enum JumpCloudError {
    #[error("{0}")]
    Config(String),
    #[error("JumpCloud: {0}")]
    Api(String),
    #[error(transparent)]
    Db(#[from] sqlx::Error),
}

/// The key the connector reads with, and the organisation it names, if any.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Credentials {
    pub api_key: String,
    pub org_id: Option<String>,
}

impl Credentials {
    /// From the connector's own variables. `None` without a key.
    pub fn from_env(vars: &[(String, String)]) -> Option<Self> {
        let get = |k: &str| {
            vars.iter()
                .find(|(key, _)| key == k)
                .map(|(_, v)| v.trim().to_string())
                .filter(|v| !v.is_empty())
        };
        Some(Self {
            api_key: get("BATON_API_KEY")?,
            org_id: get("BATON_ORG_ID"),
        })
    }
}

/// Whether a system is a JumpCloud one that wants its administrators named.
pub fn applies(system: &SystemRow) -> bool {
    let is_jumpcloud = system
        .connector
        .as_deref()
        .is_some_and(|c| c.rsplit('/').next() == Some(CONNECTOR));
    let wanted = system
        .config
        .get("admin_profile")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    is_jumpcloud && wanted
}

/// What JumpCloud says about one administrator.
#[derive(Debug, Deserialize)]
pub struct Admin {
    pub email: Option<String>,
    pub firstname: Option<String>,
    pub lastname: Option<String>,
    #[serde(rename = "roleName")]
    pub role_name: Option<String>,
    pub suspended: Option<bool>,
    #[serde(rename = "enableMultiFactor")]
    pub mfa: Option<bool>,
}

fn clean(v: &Option<String>) -> Option<&str> {
    v.as_deref().map(str::trim).filter(|s| !s.is_empty())
}

/// The account attributes an administrator gives: the keys ingest sets
/// from a listed user, the admin role, and the privileged mark the
/// classifier honours. Blank fields are left out.
pub fn account_patch(a: &Admin) -> Value {
    let mut p = serde_json::Map::new();
    if let Some(email) = clean(&a.email) {
        let email = email.to_ascii_lowercase();
        p.insert("primary_email".into(), json!(email));
        p.insert("emails".into(), json!([email]));
        p.insert("login".into(), json!(email));
    }
    if let Some(given) = clean(&a.firstname) {
        p.insert("given_name".into(), json!(given));
    }
    if let Some(family) = clean(&a.lastname) {
        p.insert("family_name".into(), json!(family));
    }
    if let Some(role) = clean(&a.role_name) {
        p.insert("jumpcloud_admin_role".into(), json!(role));
    }
    if let Some(suspended) = a.suspended {
        p.insert(
            "status".into(),
            json!(if suspended { "disabled" } else { "enabled" }),
        );
    }
    if let Some(mfa) = a.mfa {
        p.insert("mfa_enabled".into(), json!(mfa));
    }
    p.insert("account_type".into(), json!("human"));
    p.insert("privileged".into(), json!(true));
    Value::Object(p)
}

/// What to call the account: the name, else the email, else what it had.
pub fn display_name(a: &Admin, fallback: &str) -> String {
    let name = [clean(&a.firstname), clean(&a.lastname)]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" ");
    if !name.is_empty() {
        return name;
    }
    clean(&a.email)
        .map(str::to_ascii_lowercase)
        .unwrap_or_else(|| fallback.to_string())
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct EnrichReport {
    /// Accounts the sync left with nothing but an id.
    pub candidates: usize,
    /// Of those, the administrators JumpCloud named.
    pub admins: usize,
    /// Accounts whose attributes or name changed.
    pub updated: usize,
    /// Ids JumpCloud does not know as administrators.
    pub unknown: usize,
}

/// One administrator by id; `None` when JumpCloud has no such administrator.
async fn admin(
    http: &reqwest::Client,
    creds: &Credentials,
    id: &str,
) -> Result<Option<Admin>, JumpCloudError> {
    let mut req = http
        .get(format!("{API}/users/{id}"))
        .header("x-api-key", &creds.api_key)
        .header("accept", "application/json");
    if let Some(org) = &creds.org_id {
        req = req.header("x-org-id", org);
    }
    let res = req
        .send()
        .await
        .map_err(|e| JumpCloudError::Api(e.to_string()))?;
    let status = res.status();
    if status == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !status.is_success() {
        let body = res.text().await.unwrap_or_default();
        let why = body.chars().take(300).collect::<String>();
        return Err(JumpCloudError::Api(format!("{status}: {why}")));
    }
    res.json()
        .await
        .map(Some)
        .map_err(|e| JumpCloudError::Api(e.to_string()))
}

/// Names the administrators the sync left as ids. Run after the
/// connector's sync, before correlation.
pub async fn enrich(pool: &PgPool, system: &SystemRow) -> Result<EnrichReport, JumpCloudError> {
    let env = crate::connector_env(pool, system)
        .await
        .map_err(|e| JumpCloudError::Config(e.to_string()))?;
    let Some(creds) = Credentials::from_env(&env) else {
        return Err(JumpCloudError::Config(
            "BATON_API_KEY is needed to read administrators from JumpCloud".into(),
        ));
    };
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(60))
        .build()
        .map_err(|e| JumpCloudError::Config(e.to_string()))?;
    // Accounts that came out of the sync with nothing but an id.
    let rows: Vec<(Uuid, String, Option<Uuid>)> = sqlx::query_as(
        "select id, external_id, resource_id from account
          where system_id = $1 and upper_inf(validity)
            and attrs->>'primary_email' is null and attrs->>'login' is null",
    )
    .bind(system.id)
    .fetch_all(pool)
    .await?;
    let mut report = EnrichReport {
        candidates: rows.len(),
        ..Default::default()
    };
    for (account_id, external_id, resource_id) in rows {
        // JumpCloud ids are hex; anything else is not something to put in a URL.
        if external_id.is_empty()
            || !external_id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            report.unknown += 1;
            continue;
        }
        let Some(a) = admin(&http, &creds, &external_id).await? else {
            report.unknown += 1;
            continue;
        };
        report.admins += 1;
        let patch = account_patch(&a);
        let name = display_name(&a, &external_id);
        let n = sqlx::query(
            "update account set attrs = attrs || $2::jsonb, display_name = $3, recorded_at = now()
              where id = $1 and not (attrs @> $2::jsonb and display_name = $3)",
        )
        .bind(account_id)
        .bind(&patch)
        .bind(&name)
        .execute(pool)
        .await?
        .rows_affected();
        if n > 0 {
            report.updated += 1;
        }
        if let Some(resource_id) = resource_id {
            let role = json!({ "jumpcloud_admin": { "role": clean(&a.role_name) } });
            sqlx::query(
                "update resource set display_name = $2, attrs = attrs || $3::jsonb, recorded_at = now()
                  where id = $1 and not (display_name = $2 and attrs @> $3::jsonb)",
            )
            .bind(resource_id)
            .bind(&name)
            .bind(&role)
            .execute(pool)
            .await?;
        }
    }
    Ok(report)
}

/// The report as it is stored on the sync run.
pub fn report_json(r: &EnrichReport) -> Value {
    json!({ "candidates": r.candidates, "admins": r.admins, "updated": r.updated, "unknown": r.unknown })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn system(connector: Option<&str>, config: Value) -> SystemRow {
        SystemRow {
            id: Uuid::nil(),
            org_id: Uuid::nil(),
            slug: "jumpcloud".into(),
            name: "JumpCloud".into(),
            connector: connector.map(String::from),
            config,
            identity_source: true,
            provisioning: false,
            sync_interval_secs: None,
            next_sync_at: None,
        }
    }

    #[test]
    fn only_jumpcloud_systems_are_enriched_unless_told_not_to() {
        assert!(applies(&system(Some("baton-jumpcloud"), json!({}))));
        assert!(applies(&system(
            Some("/usr/local/bin/baton-jumpcloud"),
            json!({})
        )));
        assert!(!applies(&system(
            Some("baton-jumpcloud"),
            json!({"admin_profile": false})
        )));
        assert!(!applies(&system(Some("baton-ms365"), json!({}))));
        assert!(!applies(&system(None, json!({}))));
    }

    #[test]
    fn the_key_comes_from_the_connector_variables_and_the_org_is_optional() {
        let vars = vec![
            ("BATON_API_KEY".to_string(), " k ".to_string()),
            ("BATON_LOG_LEVEL".to_string(), "warn".to_string()),
        ];
        assert_eq!(
            Credentials::from_env(&vars),
            Some(Credentials {
                api_key: "k".into(),
                org_id: None
            })
        );
        let with_org = [
            vars.clone(),
            vec![("BATON_ORG_ID".to_string(), "o".to_string())],
        ]
        .concat();
        assert_eq!(
            Credentials::from_env(&with_org).and_then(|c| c.org_id),
            Some("o".into())
        );
        assert_eq!(Credentials::from_env(&vars[1..]), None);
    }

    #[test]
    fn an_administrator_becomes_a_named_privileged_account() {
        let a: Admin = serde_json::from_value(json!({
            "email": "Andy@Example.com",
            "firstname": "Andrew",
            "lastname": "Foster",
            "roleName": "Administrator With Billing",
            "suspended": false,
            "enableMultiFactor": true
        }))
        .unwrap();
        let p = account_patch(&a);
        assert_eq!(p["primary_email"], "andy@example.com");
        assert_eq!(p["emails"], json!(["andy@example.com"]));
        assert_eq!(p["login"], "andy@example.com");
        assert_eq!(p["status"], "enabled");
        assert_eq!(p["jumpcloud_admin_role"], "Administrator With Billing");
        assert_eq!(p["privileged"], true);
        assert_eq!(p["account_type"], "human");
        assert_eq!(display_name(&a, "5ec7"), "Andrew Foster");

        let bare: Admin = serde_json::from_value(json!({ "suspended": true })).unwrap();
        let p = account_patch(&bare);
        assert!(p.get("primary_email").is_none());
        assert_eq!(p["status"], "disabled");
        assert_eq!(display_name(&bare, "5ec7"), "5ec7");
    }
}
