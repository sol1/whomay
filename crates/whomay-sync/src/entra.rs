//! Microsoft Entra ID: what the Baton connector leaves out.
//!
//! `baton-ms365` syncs users, groups and roles, but its user profile
//! carries only names, login and email. The org chart needs the manager,
//! and the person page wants title, department and the rest, so after a
//! sync of an Entra system whomay reads those itself from Microsoft Graph
//! with the same application credentials the connector uses
//! (`BATON_MS365_TENANT_ID`, `BATON_MS365_CLIENT_ID`,
//! `BATON_MS365_CLIENT_SECRET`, through the system's environment prefix),
//! and writes them into each user resource's profile where correlation
//! reads them. `User.Read.All`, which the connector already needs, covers
//! it. Set `config.graph_profile` to `false` to turn this off.

use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgPool;
use whomay_db::queries::SystemRow;

pub const CONNECTOR: &str = "baton-ms365";
const LOGIN: &str = "https://login.microsoftonline.com";
const GRAPH: &str = "https://graph.microsoft.com/v1.0";

#[derive(Debug, thiserror::Error)]
pub enum EntraError {
    #[error("{0}")]
    Config(String),
    #[error("token request failed: {0}")]
    Token(String),
    #[error("Microsoft Graph: {0}")]
    Graph(String),
    #[error(transparent)]
    Db(#[from] sqlx::Error),
}

/// The application the connector signs in as.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphCredentials {
    pub tenant_id: String,
    pub client_id: String,
    pub client_secret: String,
}

impl GraphCredentials {
    /// From the connector's own variables. `None` when any is missing
    /// (a certificate-based connector, say).
    pub fn from_env(vars: &[(String, String)]) -> Option<Self> {
        let get = |k: &str| {
            vars.iter()
                .find(|(key, _)| key == k)
                .map(|(_, v)| v.trim().to_string())
                .filter(|v| !v.is_empty())
        };
        Some(Self {
            tenant_id: get("BATON_MS365_TENANT_ID")?,
            client_id: get("BATON_MS365_CLIENT_ID")?,
            client_secret: get("BATON_MS365_CLIENT_SECRET")?,
        })
    }
}

/// Whether a system is an Entra one that wants its profiles filled in.
pub fn applies(system: &SystemRow) -> bool {
    let is_entra = system
        .connector
        .as_deref()
        .is_some_and(|c| c.rsplit('/').next() == Some(CONNECTOR));
    let wanted = system
        .config
        .get("graph_profile")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    is_entra && wanted
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphManager {
    pub id: String,
    pub mail: Option<String>,
    pub user_principal_name: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphUser {
    pub id: String,
    pub user_principal_name: Option<String>,
    pub mail: Option<String>,
    pub job_title: Option<String>,
    pub department: Option<String>,
    pub employee_id: Option<String>,
    pub employee_type: Option<String>,
    pub office_location: Option<String>,
    pub user_type: Option<String>,
    /// `employeeHireDate`, an ISO instant; the date part is the start.
    pub employee_hire_date: Option<String>,
    pub manager: Option<GraphManager>,
}

#[derive(Debug, Deserialize)]
struct Page {
    value: Vec<GraphUser>,
    #[serde(rename = "@odata.nextLink")]
    next: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Token {
    access_token: String,
}

fn clean(v: &Option<String>) -> Option<&str> {
    v.as_deref().map(str::trim).filter(|s| !s.is_empty())
}

/// The profile keys correlation reads, from one Graph user. Blank fields
/// are left out so they do not erase what the connector set.
pub fn profile_patch(u: &GraphUser) -> Value {
    let mut p = serde_json::Map::new();
    let mut put = |k: &str, v: Option<&str>| {
        if let Some(v) = v {
            p.insert(k.into(), Value::String(v.into()));
        }
    };
    put("job_title", clean(&u.job_title));
    put("department", clean(&u.department));
    put("employee_id", clean(&u.employee_id));
    put("employee_type", clean(&u.employee_type));
    put("location", clean(&u.office_location));
    put("user_type", clean(&u.user_type));
    // Graph gives an instant; a date before 1900 is its "unset".
    put(
        "starts_at",
        clean(&u.employee_hire_date)
            .map(|d| &d[..d.len().min(10)])
            .filter(|d| d.len() == 10 && !d.starts_with("0001") && !d.starts_with("1900")),
    );
    if let Some(m) = &u.manager {
        put("manager_id", Some(m.id.as_str()));
        put(
            "manager_email",
            clean(&m.mail).or_else(|| clean(&m.user_principal_name)),
        );
    }
    Value::Object(p)
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct EnrichReport {
    /// Users Graph listed.
    pub users: usize,
    /// User resources whose profile changed.
    pub updated: usize,
    /// Users Graph listed that no resource of the system matches.
    pub unmatched: usize,
}

async fn token(http: &reqwest::Client, creds: &GraphCredentials) -> Result<String, EntraError> {
    let url = format!("{LOGIN}/{}/oauth2/v2.0/token", creds.tenant_id);
    let res = http
        .post(&url)
        .form(&[
            ("client_id", creds.client_id.as_str()),
            ("client_secret", creds.client_secret.as_str()),
            ("scope", "https://graph.microsoft.com/.default"),
            ("grant_type", "client_credentials"),
        ])
        .send()
        .await
        .map_err(|e| EntraError::Token(e.to_string()))?;
    if !res.status().is_success() {
        let status = res.status();
        let body = res.text().await.unwrap_or_default();
        // Microsoft's error bodies name the problem (bad secret, unknown
        // tenant); keep the first line of it.
        let why = body
            .lines()
            .next()
            .unwrap_or("")
            .chars()
            .take(300)
            .collect::<String>();
        return Err(EntraError::Token(format!("{status}: {why}")));
    }
    let t: Token = res
        .json()
        .await
        .map_err(|e| EntraError::Token(e.to_string()))?;
    Ok(t.access_token)
}

/// Every user in the tenant, with their manager.
async fn users(http: &reqwest::Client, token: &str) -> Result<Vec<GraphUser>, EntraError> {
    let mut url = format!(
        "{GRAPH}/users?$select=id,userPrincipalName,mail,jobTitle,department,employeeId,employeeType,officeLocation,userType,employeeHireDate&$expand=manager($select=id,mail,userPrincipalName)&$top=999"
    );
    let mut out = Vec::new();
    loop {
        let res = http
            .get(&url)
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| EntraError::Graph(e.to_string()))?;
        if !res.status().is_success() {
            let status = res.status();
            let body = res.text().await.unwrap_or_default();
            let why = body.chars().take(300).collect::<String>();
            return Err(EntraError::Graph(format!("{status}: {why}")));
        }
        let page: Page = res
            .json()
            .await
            .map_err(|e| EntraError::Graph(e.to_string()))?;
        out.extend(page.value);
        match page.next {
            Some(next) => url = next,
            None => return Ok(out),
        }
    }
}

/// Reads every user's profile from Graph and writes it onto the system's
/// user resources. Run after the connector's sync, before correlation.
pub async fn enrich(pool: &PgPool, system: &SystemRow) -> Result<EnrichReport, EntraError> {
    let env = crate::connector_env(pool, system)
        .await
        .map_err(|e| EntraError::Config(e.to_string()))?;
    let Some(creds) = GraphCredentials::from_env(&env) else {
        return Err(EntraError::Config(
            "BATON_MS365_TENANT_ID, BATON_MS365_CLIENT_ID and BATON_MS365_CLIENT_SECRET are needed to read profiles from Graph".into(),
        ));
    };
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(60))
        .build()
        .map_err(|e| EntraError::Config(e.to_string()))?;
    let token = token(&http, &creds).await?;
    let users = users(&http, &token).await?;
    let mut report = EnrichReport {
        users: users.len(),
        ..Default::default()
    };
    for u in &users {
        let patch = profile_patch(u);
        let n = sqlx::query(
            "update resource r
                set attrs = jsonb_set(r.attrs, '{profile}', coalesce(r.attrs->'profile', '{}'::jsonb) || $3::jsonb),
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
            report.updated += n as usize;
        } else {
            let exists: bool = sqlx::query_scalar(
                "select exists (select 1 from resource where system_id = $1 and external_id = $2 and upper_inf(validity))",
            )
            .bind(system.id)
            .bind(&u.id)
            .fetch_one(pool)
            .await?;
            if !exists {
                report.unmatched += 1;
            }
        }
    }
    Ok(report)
}

/// The report as it is stored on the sync run.
pub fn report_json(r: &EnrichReport) -> Value {
    json!({ "users": r.users, "updated": r.updated, "unmatched": r.unmatched })
}

#[cfg(test)]
mod tests {
    use super::*;
    use whomay_db::queries::SystemRow;

    fn system(connector: Option<&str>, config: Value) -> SystemRow {
        SystemRow {
            id: uuid::Uuid::nil(),
            org_id: uuid::Uuid::nil(),
            slug: "entra".into(),
            name: "Entra ID".into(),
            connector: connector.map(String::from),
            config,
            identity_source: true,
            provisioning: false,
            sync_interval_secs: None,
            next_sync_at: None,
        }
    }

    #[test]
    fn only_entra_systems_are_enriched_unless_told_not_to() {
        assert!(applies(&system(Some("baton-ms365"), json!({}))));
        assert!(applies(&system(
            Some("/usr/local/bin/baton-ms365"),
            json!({})
        )));
        assert!(!applies(&system(
            Some("baton-ms365"),
            json!({"graph_profile": false})
        )));
        assert!(!applies(&system(Some("baton-jumpcloud"), json!({}))));
        assert!(!applies(&system(None, json!({}))));
    }

    #[test]
    fn credentials_come_from_the_connector_variables() {
        let vars = vec![
            ("BATON_MS365_TENANT_ID".to_string(), "t".to_string()),
            ("BATON_MS365_CLIENT_ID".to_string(), "c".to_string()),
            ("BATON_MS365_CLIENT_SECRET".to_string(), "s".to_string()),
            ("BATON_LOG_LEVEL".to_string(), "warn".to_string()),
        ];
        assert_eq!(
            GraphCredentials::from_env(&vars),
            Some(GraphCredentials {
                tenant_id: "t".into(),
                client_id: "c".into(),
                client_secret: "s".into(),
            })
        );
        assert_eq!(GraphCredentials::from_env(&vars[..2]), None);
    }

    #[test]
    fn the_patch_names_the_manager_and_skips_blanks() {
        let u: GraphUser = serde_json::from_value(json!({
            "id": "u1",
            "userPrincipalName": "jane@example.com",
            "mail": "Jane@Example.com",
            "jobTitle": "Engineer",
            "department": "",
            "employeeId": null,
            "officeLocation": "Sydney",
            "userType": "Member",
            "manager": { "id": "m1", "mail": null, "userPrincipalName": "boss@example.com" }
        }))
        .unwrap();
        let p = profile_patch(&u);
        assert_eq!(p["job_title"], "Engineer");
        assert_eq!(p["location"], "Sydney");
        assert_eq!(p["manager_id"], "m1");
        assert_eq!(p["manager_email"], "boss@example.com");
        assert!(
            p.get("department").is_none(),
            "blank department is left alone"
        );
        assert!(p.get("employee_id").is_none());
        let nobody: GraphUser = serde_json::from_value(json!({ "id": "u2" })).unwrap();
        assert_eq!(profile_patch(&nobody), json!({}));
    }

    #[test]
    fn pages_parse_with_their_next_link() {
        let page: Page = serde_json::from_value(json!({
            "@odata.nextLink": "https://graph.microsoft.com/v1.0/users?$skiptoken=x",
            "value": [{ "id": "u1" }, { "id": "u2" }]
        }))
        .unwrap();
        assert_eq!(page.value.len(), 2);
        assert!(page.next.is_some());
    }
}
