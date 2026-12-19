//! The connector catalogue: what each connector needs in order to run, so
//! the console can build the system form from it and say what is missing
//! before a sync fails. The built-in types are code; an organisation adds
//! a type for any other Baton binary. A type never holds a secret: a
//! setting of kind `secret` only names the environment variable.

use serde::{Deserialize, Serialize};
use sqlx::Row;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::PgPool;

/// How a setting reaches the connector.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SettingKind {
    /// A secret read from the environment (`BATON_X`): it lives in the
    /// server's environment under the system's prefix, never in the
    /// database, and the console only says whether it is set.
    Secret,
    /// A non-secret environment setting (`BATON_X`), handled the same way.
    Env,
    /// A command-line option with a value (`--flag=value`), kept in
    /// `config.baton.args`.
    Arg,
    /// A command-line switch (`--flag`), kept in `config.baton.args`.
    Flag,
    /// A boolean key in `system.config` that whomay itself reads.
    Config,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ConnectorSetting {
    /// `BATON_API_KEY` for secret and env, `--org-id` for arg and flag,
    /// a `system.config` key for config.
    pub key: String,
    pub label: String,
    pub kind: SettingKind,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub help: Option<String>,
    #[serde(default)]
    pub placeholder: Option<String>,
}

/// Something to paste at the provider while setting up: an app manifest,
/// a policy document, a scope list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ConnectorPaste {
    pub label: String,
    pub text: String,
}

/// What runs the connector. Only Baton binaries so far; a connector
/// whomay implements itself (a REST client with field mapping) would be
/// another kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConnectorKind {
    Baton,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ConnectorType {
    /// Set for a type the organisation defined; built-in types have none.
    pub id: Option<Uuid>,
    pub slug: String,
    pub name: String,
    pub description: String,
    pub kind: ConnectorKind,
    /// The binary's name on `PATH`, or a full path.
    pub binary: String,
    pub docs_url: Option<String>,
    /// Accounts here can be the source of people.
    pub identity_source: bool,
    /// The connector can grant and revoke.
    pub provisioning: bool,
    pub settings: Vec<ConnectorSetting>,
    /// Anything the admin should know before relying on it.
    pub notes: Option<String>,
    /// What to do at the other end before the system here can sync: one
    /// step per entry, in order.
    pub setup: Vec<String>,
    /// Things to paste at the provider, each with a label.
    pub pastes: Vec<ConnectorPaste>,
    pub builtin: bool,
}

/// A type the organisation defines, as the console sends it.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ConnectorInput {
    pub slug: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub binary: String,
    #[serde(default)]
    pub docs_url: Option<String>,
    #[serde(default = "yes")]
    pub identity_source: bool,
    #[serde(default)]
    pub provisioning: bool,
    #[serde(default)]
    pub settings: Vec<ConnectorSetting>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub setup: Vec<String>,
    #[serde(default)]
    pub pastes: Vec<ConnectorPaste>,
}

fn yes() -> bool {
    true
}

fn setting(
    kind: SettingKind,
    key: &str,
    label: &str,
    required: bool,
    help: Option<&str>,
) -> ConnectorSetting {
    ConnectorSetting {
        key: key.into(),
        label: label.into(),
        kind,
        required,
        help: help.map(Into::into),
        placeholder: None,
    }
}

/// A Slack app with exactly the bot scopes `baton-slack` reads with.
const SLACK_MANIFEST: &str = r##"{
  "display_information": {
    "name": "whomay",
    "description": "Reads users, user groups and workspace roles for access governance",
    "background_color": "#1f7a6e"
  },
  "features": {
    "bot_user": {
      "display_name": "whomay",
      "always_online": false
    }
  },
  "oauth_config": {
    "scopes": {
      "bot": [
        "users:read",
        "users:read.email",
        "users.profile:read",
        "team:read",
        "usergroups:read",
        "channels:read",
        "channels:join",
        "groups:read"
      ]
    }
  },
  "settings": {
    "org_deploy_enabled": false,
    "socket_mode_enabled": false,
    "token_rotation_enabled": false
  }
}"##;

/// The connectors whomay ships and knows the settings of.
pub fn builtin() -> Vec<ConnectorType> {
    use SettingKind::*;
    vec![
        ConnectorType {
            id: None,
            slug: "knocknoc".into(),
            name: "Knocknoc".into(),
            description: "Who may open which knocs: a network control, so its grants mean \"may connect\" rather than \"may log in\" (ADR-0019).".into(),
            kind: ConnectorKind::Baton,
            binary: "baton-knocknoc".into(),
            docs_url: Some("https://github.com/sol1/baton-knocknoc".into()),
            identity_source: false,
            provisioning: false,
            settings: vec![
                setting(Env, "BATON_URL", "Knocknoc URL", true, Some("The Knocknoc server, such as https://knocknoc.example.com.")),
                setting(Secret, "BATON_API_KEY", "API key", true, Some("A Knocknoc API key with the directory.read scope.")),
                setting(Env, "BATON_INCLUDE_HIDDEN", "Include hidden knocs", false, Some("true to also sync knocs hidden from admins. Off by default.")),
            ],
            notes: Some("Knocknoc's own grants are sessions, not access rights; whomay reads the standing assignments of users and groups to knocs. The connector marks knocs as network controls itself, so no network resource types need naming here.".into()),
            setup: vec![
                "In the Knocknoc admin portal, open API Keys and create a key with the directory.read scope. Until Knocknoc ships that scope, the connector cannot read the directory.".into(),
                "Paste the key as the API key here and give the server's URL.".into(),
            ],
            pastes: vec![],
            builtin: true,
        },
        ConnectorType {
            id: None,
            slug: "jumpcloud".into(),
            name: "JumpCloud".into(),
            description: "Users, user groups and the directory's admin roles. The usual source of people.".into(),
            kind: ConnectorKind::Baton,
            binary: "baton-jumpcloud".into(),
            docs_url: Some("https://github.com/ConductorOne/baton-jumpcloud".into()),
            identity_source: true,
            provisioning: true,
            settings: vec![
                setting(Secret, "BATON_API_KEY", "API key", true, Some("Created inside the organisation being synced, with a read-only admin role.")),
                setting(Env, "BATON_ORG_ID", "Organisation id", false, Some("Leave empty with a key created inside the organisation: JumpCloud answers 401 when an organisation is named alongside such a key. Only a multi-tenant portal key takes one, and those fail later with 403 on the admin lookup the connector makes for every user, so an organisation key is the one to use.")),
            ],
            notes: None,
            setup: vec![
                "In the JumpCloud admin console, make sure you are in the organisation to sync; a multi-tenant portal key will not do.".into(),
                "Open the admin profile menu (your initials, top right), choose API Key, and generate one. Use an admin whose role is read-only, such as Read Only, unless whomay should grant and revoke here.".into(),
                "Paste the key as the API key here. Leave the organisation id empty unless the key spans organisations.".into(),
            ],
            pastes: vec![],
            builtin: true,
        },
        ConnectorType {
            id: None,
            slug: "entra".into(),
            name: "Microsoft Entra ID".into(),
            description: "Users, groups and directory roles. Managers, titles and departments are read from Microsoft Graph after each sync, because the connector leaves them out.".into(),
            kind: ConnectorKind::Baton,
            binary: "baton-ms365".into(),
            docs_url: Some("https://github.com/ConductorOne/baton-ms365".into()),
            identity_source: true,
            provisioning: true,
            settings: vec![
                setting(Env, "BATON_MS365_TENANT_ID", "Directory (tenant) id", true, None),
                setting(Env, "BATON_MS365_CLIENT_ID", "Application (client) id", true, None),
                setting(Secret, "BATON_MS365_CLIENT_SECRET", "Client secret", true, Some("The secret's value, not its id.")),
                setting(Config, "graph_profile", "Read managers, titles and departments from Microsoft Graph after each sync", false, Some("Needs User.Read.All, which the connector needs anyway.")),
            ],
            notes: None,
            setup: vec![
                "In the Microsoft Entra admin center, open App registrations and press New registration. Name it whomay, keep it single tenant, and leave the redirect URI empty.".into(),
                "On the app's Overview page copy the Directory (tenant) ID and the Application (client) ID into the fields here.".into(),
                "Under Certificates & secrets, add a client secret and copy its Value, not its ID, into the client secret field here; it is shown once.".into(),
                "Under API permissions press Add a permission, choose Microsoft Graph, then the Application permissions tile (not Delegated), and add User.Read.All, Group.Read.All, RoleManagement.Read.Directory and LicenseAssignment.Read.All (the connector lists licence SKUs; Organization.Read.All also covers it). Use Group.ReadWrite.All and RoleManagement.ReadWrite.Directory instead of the read ones if whomay should grant and revoke.".into(),
                "Press Grant admin consent and confirm. The button is greyed out unless the signed-in account is a Global Administrator or Privileged Role Administrator; Application Administrator is not enough for Graph application permissions. Each row should then show Granted in the Status column.".into(),
            ],
            pastes: vec![],
            builtin: true,
        },
        ConnectorType {
            id: None,
            slug: "slack".into(),
            name: "Slack".into(),
            description: "Users with their guest and admin flags, the workspace, user groups and workspace roles.".into(),
            kind: ConnectorKind::Baton,
            binary: "baton-slack".into(),
            docs_url: Some("https://github.com/ConductorOne/baton-slack".into()),
            identity_source: true,
            provisioning: false,
            settings: vec![
                setting(Secret, "BATON_TOKEN", "Bot User OAuth Token", true, Some("From the Slack app's OAuth & Permissions page, once the app is installed to the workspace.")),
                setting(Secret, "BATON_BUSINESS_PLUS_TOKEN", "Business+ user token", false, Some("Adds Business+ roles and, with SSO, identity-provider groups.")),
                setting(Flag, "--sso-enabled", "SSO is configured for the Business+ organisation", false, None),
            ],
            notes: Some("Channel membership is not synced: the current release has no channel resource type. Guests who are not in the people source appear as accounts with no person.".into()),
            setup: vec![
                "At api.slack.com/apps press Create New App and choose From a manifest. Pick the workspace, replace the manifest with the one below, and press Create.".into(),
                "Press Install to Workspace (under Install App or OAuth & Permissions) and allow it.".into(),
                "Copy the Bot User OAuth Token, which starts with xoxb-, into the token field here. On Business+, a user token with the admin scopes goes in the Business+ user token field.".into(),
            ],
            pastes: vec![ConnectorPaste {
                label: "App manifest".into(),
                text: SLACK_MANIFEST.into(),
            }],
            builtin: true,
        },
        ConnectorType {
            id: None,
            slug: "demo".into(),
            name: "Baton demo".into(),
            description: "A fabricated small tenant with users, groups, roles and projects. Needs no credentials; for trying whomay out.".into(),
            kind: ConnectorKind::Baton,
            binary: "baton-demo".into(),
            docs_url: Some("https://github.com/ConductorOne/baton-demo".into()),
            identity_source: true,
            provisioning: true,
            settings: vec![],
            notes: None,
            setup: vec![],
            pastes: vec![],
            builtin: true,
        },
    ]
}

/// The file name of a binary given as a name or a path.
pub fn basename(binary: &str) -> &str {
    binary.rsplit('/').next().unwrap_or(binary)
}

/// The type that runs through this binary, matched on the file name.
pub fn for_binary<'a>(types: &'a [ConnectorType], binary: &str) -> Option<&'a ConnectorType> {
    let base = basename(binary);
    types.iter().find(|t| basename(&t.binary) == base)
}

const COLUMNS: &str = "id, slug, name, description, binary_name, docs_url, identity_source, provisioning, settings, notes, setup, pastes";

fn from_row(row: &sqlx::postgres::PgRow) -> sqlx::Result<ConnectorType> {
    let settings: serde_json::Value = row.try_get("settings")?;
    let settings =
        serde_json::from_value(settings).map_err(|e| sqlx::Error::Decode(Box::new(e)))?;
    let pastes: serde_json::Value = row.try_get("pastes")?;
    let pastes = serde_json::from_value(pastes).map_err(|e| sqlx::Error::Decode(Box::new(e)))?;
    Ok(ConnectorType {
        id: Some(row.try_get("id")?),
        slug: row.try_get("slug")?,
        name: row.try_get("name")?,
        description: row.try_get("description")?,
        kind: ConnectorKind::Baton,
        binary: row.try_get("binary_name")?,
        docs_url: row.try_get("docs_url")?,
        identity_source: row.try_get("identity_source")?,
        provisioning: row.try_get("provisioning")?,
        settings,
        notes: row.try_get("notes")?,
        setup: row.try_get("setup")?,
        pastes,
        builtin: false,
    })
}

/// The organisation's own types, by name.
pub async fn list_custom(pool: &PgPool, org_id: Uuid) -> sqlx::Result<Vec<ConnectorType>> {
    let sql = format!("select {COLUMNS} from connector_type where org_id = $1 order by name");
    sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(org_id)
        .fetch_all(pool)
        .await?
        .iter()
        .map(from_row)
        .collect()
}

pub async fn custom(pool: &PgPool, id: Uuid) -> sqlx::Result<Option<ConnectorType>> {
    let sql = format!("select {COLUMNS} from connector_type where id = $1");
    sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .as_ref()
        .map(from_row)
        .transpose()
}

pub async fn create_custom(
    pool: &PgPool,
    org_id: Uuid,
    input: &ConnectorInput,
) -> sqlx::Result<ConnectorType> {
    let sql = format!(
        "insert into connector_type (org_id, slug, name, description, binary_name, docs_url, identity_source, provisioning, settings, notes, setup, pastes)
         values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)
         returning {COLUMNS}"
    );
    let row = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(org_id)
        .bind(&input.slug)
        .bind(&input.name)
        .bind(&input.description)
        .bind(&input.binary)
        .bind(&input.docs_url)
        .bind(input.identity_source)
        .bind(input.provisioning)
        .bind(serde_json::to_value(&input.settings).unwrap_or_default())
        .bind(&input.notes)
        .bind(&input.setup)
        .bind(serde_json::to_value(&input.pastes).unwrap_or_default())
        .fetch_one(pool)
        .await?;
    from_row(&row)
}

/// Updates everything but the slug. `None` when the id is unknown.
pub async fn update_custom(
    pool: &PgPool,
    id: Uuid,
    input: &ConnectorInput,
) -> sqlx::Result<Option<ConnectorType>> {
    let sql = format!(
        "update connector_type
            set name = $2, description = $3, binary_name = $4, docs_url = $5, identity_source = $6,
                provisioning = $7, settings = $8, notes = $9, setup = $10, pastes = $11, updated_at = now()
          where id = $1
         returning {COLUMNS}"
    );
    sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(id)
        .bind(&input.name)
        .bind(&input.description)
        .bind(&input.binary)
        .bind(&input.docs_url)
        .bind(input.identity_source)
        .bind(input.provisioning)
        .bind(serde_json::to_value(&input.settings).unwrap_or_default())
        .bind(&input.notes)
        .bind(&input.setup)
        .bind(serde_json::to_value(&input.pastes).unwrap_or_default())
        .fetch_optional(pool)
        .await?
        .as_ref()
        .map(from_row)
        .transpose()
}

pub async fn delete_custom(pool: &PgPool, id: Uuid) -> sqlx::Result<bool> {
    let done = sqlx::query("delete from connector_type where id = $1")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(done.rows_affected() > 0)
}

/// Built-in types first, then the organisation's own.
pub async fn all(pool: &PgPool, org_id: Uuid) -> sqlx::Result<Vec<ConnectorType>> {
    let mut types = builtin();
    types.extend(list_custom(pool, org_id).await?);
    Ok(types)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_types_are_distinct_and_well_formed() {
        let types = builtin();
        let mut slugs: Vec<&str> = types.iter().map(|t| t.slug.as_str()).collect();
        let mut binaries: Vec<&str> = types.iter().map(|t| t.binary.as_str()).collect();
        slugs.sort();
        binaries.sort();
        slugs.dedup();
        binaries.dedup();
        assert_eq!(slugs.len(), types.len());
        assert_eq!(binaries.len(), types.len());
        for t in &types {
            assert!(t.builtin && t.id.is_none());
            for s in &t.settings {
                match s.kind {
                    SettingKind::Secret | SettingKind::Env => {
                        assert!(s.key.starts_with("BATON_"), "{}", s.key)
                    }
                    SettingKind::Arg | SettingKind::Flag => {
                        assert!(s.key.starts_with("--"), "{}", s.key)
                    }
                    SettingKind::Config => assert!(!s.key.contains('-'), "{}", s.key),
                }
            }
        }
    }

    #[test]
    fn a_binary_is_matched_on_its_file_name() {
        let types = builtin();
        assert_eq!(
            for_binary(&types, "/connectors/baton-ms365").map(|t| t.slug.as_str()),
            Some("entra")
        );
        assert_eq!(
            for_binary(&types, "baton-slack").map(|t| t.slug.as_str()),
            Some("slack")
        );
        assert!(for_binary(&types, "baton-github").is_none());
        assert_eq!(basename("/usr/local/bin/baton-demo"), "baton-demo");
        assert_eq!(basename("baton-demo"), "baton-demo");
    }
}
