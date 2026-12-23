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
//!
//! The connector's user profile is as thin: no title, department,
//! manager or state. After a sync whomay also lists the directory users
//! (`GET /api/systemusers`) and writes those into each user resource's
//! profile where correlation reads them, with the user's state (`STAGED`
//! before their first day) and, when `config.start_date_attribute` names
//! a custom attribute, their start date (ADR-0020). Set
//! `config.user_profile` to `false` to turn this off.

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
    /// Directory users JumpCloud listed.
    pub users: usize,
    /// User resources whose profile changed.
    pub profiles_updated: usize,
}

/// A directory user as `GET /api/systemusers` lists it; the fields the
/// profile reads.
#[derive(Debug, Default, Deserialize)]
pub struct DirectoryUser {
    #[serde(rename = "_id")]
    pub id: String,
    pub email: Option<String>,
    pub username: Option<String>,
    /// `STAGED`, `ACTIVATED` or `SUSPENDED`.
    pub state: Option<String>,
    pub suspended: Option<bool>,
    pub department: Option<String>,
    #[serde(rename = "jobTitle")]
    pub job_title: Option<String>,
    #[serde(rename = "employeeType")]
    pub employee_type: Option<String>,
    #[serde(rename = "employeeIdentifier")]
    pub employee_identifier: Option<String>,
    pub location: Option<String>,
    /// The manager's user id.
    pub manager: Option<String>,
    #[serde(default)]
    pub attributes: Vec<CustomAttribute>,
}

#[derive(Debug, Default, Deserialize)]
pub struct CustomAttribute {
    pub name: String,
    pub value: Option<String>,
}

#[derive(Debug, Deserialize)]
struct UserPage {
    #[serde(rename = "totalCount")]
    total_count: Option<usize>,
    #[serde(default)]
    results: Vec<DirectoryUser>,
}

/// The profile keys correlation reads, from one directory user. Blank
/// fields are left out so they do not overwrite what a connector gave.
/// `start_attribute` names the custom attribute that carries the start
/// date, if the organisation keeps one.
pub fn profile_patch(u: &DirectoryUser, start_attribute: Option<&str>) -> Value {
    let mut p = serde_json::Map::new();
    let mut put = |k: &str, v: Option<&str>| {
        if let Some(v) = v {
            p.insert(k.into(), json!(v));
        }
    };
    put("job_title", clean(&u.job_title));
    put("department", clean(&u.department));
    put("employee_type", clean(&u.employee_type));
    put("employee_id", clean(&u.employee_identifier));
    put("location", clean(&u.location));
    put("manager_id", clean(&u.manager));
    put("state", clean(&u.state));
    if let Some(name) = start_attribute {
        let value = u
            .attributes
            .iter()
            .find(|a| a.name.eq_ignore_ascii_case(name))
            .and_then(|a| clean(&a.value))
            .map(|v| &v[..v.len().min(10)])
            .filter(|v| v.len() == 10);
        put("starts_at", value);
    }
    Value::Object(p)
}

/// Every directory user, a page at a time.
async fn directory_users(
    http: &reqwest::Client,
    creds: &Credentials,
) -> Result<Vec<DirectoryUser>, JumpCloudError> {
    let mut out = Vec::new();
    let mut skip = 0usize;
    loop {
        let mut req = http
            .get(format!("{API}/systemusers"))
            .query(&[("limit", "100"), ("skip", &skip.to_string())])
            .query(&[(
                "fields",
                "_id email username state suspended department jobTitle employeeType employeeIdentifier location manager attributes",
            )])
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
        if !status.is_success() {
            let body = res.text().await.unwrap_or_default();
            let why = body.chars().take(300).collect::<String>();
            return Err(JumpCloudError::Api(format!("{status}: {why}")));
        }
        let page: UserPage = res
            .json()
            .await
            .map_err(|e| JumpCloudError::Api(e.to_string()))?;
        let got = page.results.len();
        out.extend(page.results);
        skip += got;
        let total = page.total_count.unwrap_or(0);
        if got == 0 || skip >= total {
            break;
        }
    }
    Ok(out)
}

/// Writes each directory user's profile onto their user resource, where
/// correlation reads it. The user's external id is JumpCloud's `_id`.
async fn enrich_users(
    pool: &PgPool,
    system: &SystemRow,
    http: &reqwest::Client,
    creds: &Credentials,
    report: &mut EnrichReport,
) -> Result<(), JumpCloudError> {
    let start_attribute = system
        .config
        .get("start_date_attribute")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let users = directory_users(http, creds).await?;
    report.users = users.len();
    for u in &users {
        if u.id.is_empty() {
            continue;
        }
        let patch = profile_patch(u, start_attribute);
        let n = sqlx::query(
            "update resource r set attrs = jsonb_set(r.attrs, '{profile}', coalesce(r.attrs->'profile', '{}'::jsonb) || $3::jsonb),
                    recorded_at = now()
               from resource_type rt
              where r.system_id = $1 and r.external_id = $2 and upper_inf(r.validity)
                and rt.id = r.resource_type_id and rt.traits @> array['user']
                and not (coalesce(r.attrs->'profile', '{}'::jsonb) @> $3::jsonb)",
        )
        .bind(system.id)
        .bind(&u.id)
        .bind(&patch)
        .execute(pool)
        .await?
        .rows_affected();
        if n > 0 {
            report.profiles_updated += 1;
        }
    }
    Ok(())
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
    let mut report = EnrichReport::default();
    if system
        .config
        .get("user_profile")
        .and_then(Value::as_bool)
        .unwrap_or(true)
    {
        enrich_users(pool, system, &http, &creds, &mut report).await?;
    }
    // Accounts that came out of the sync with nothing but an id.
    let rows: Vec<(Uuid, String, Option<Uuid>)> = sqlx::query_as(
        "select id, external_id, resource_id from account
          where system_id = $1 and upper_inf(validity)
            and attrs->>'primary_email' is null and attrs->>'login' is null",
    )
    .bind(system.id)
    .fetch_all(pool)
    .await?;
    report.candidates = rows.len();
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
    json!({
        "candidates": r.candidates, "admins": r.admins, "updated": r.updated, "unknown": r.unknown,
        "users": r.users, "profiles_updated": r.profiles_updated,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_user_patch_reads_the_profile_and_the_start_attribute() {
        let u: DirectoryUser = serde_json::from_value(json!({
            "_id": "abc",
            "email": "sam@example.com",
            "state": "STAGED",
            "department": "Support",
            "jobTitle": "",
            "manager": "m1",
            "attributes": [{ "name": "StartDate", "value": "2030-02-03T00:00:00Z" }]
        }))
        .unwrap();
        let p = profile_patch(&u, Some("startdate"));
        assert_eq!(p["department"], "Support");
        assert_eq!(p["manager_id"], "m1");
        assert_eq!(p["state"], "STAGED");
        assert_eq!(p["starts_at"], "2030-02-03");
        assert!(p.get("job_title").is_none(), "blank title is left alone");
        let without = profile_patch(&u, None);
        assert!(without.get("starts_at").is_none());
    }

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
