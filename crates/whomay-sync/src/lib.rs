//! Running a connector for a system and recording what it saw.
//!
//! A system's `config` column says how to reach it. For a Baton connector:
//!
//! ```json
//! {"baton": {"binary": "baton-jumpcloud", "args": [], "env_prefix": "JUMPCLOUD_"}}
//! ```
//!
//! Secrets never go in that column. The connector's `BATON_*` variables
//! come from what the console holds for the system (`system_setting`,
//! encrypted at rest) over the server's own environment, prefixed with
//! `env_prefix`: `JUMPCLOUD_BATON_API_KEY` reaches `baton-jumpcloud` as
//! `BATON_API_KEY`.

#![forbid(unsafe_code)]

pub mod catalog;
pub mod classify;
pub mod entra;
pub mod ingest;
pub mod jumpcloud;
pub mod mail;
pub mod network;
pub mod people;
pub mod provision;
pub mod scheduler;

use serde::{Deserialize, Serialize};
use whomay_connector::baton::BatonConnector;
use whomay_connector::{Connector, VecSink};
use whomay_db::PgPool;
use whomay_db::queries::SystemRow;

pub use ingest::IngestReport;

#[derive(Debug, thiserror::Error)]
pub enum SyncError {
    #[error("system {0} has no usable connector configuration: {1}")]
    Config(String, String),
    #[error(transparent)]
    Connector(#[from] whomay_connector::Error),
    #[error(transparent)]
    Ingest(#[from] ingest::IngestError),
    #[error(transparent)]
    Db(#[from] sqlx::Error),
}

/// The `baton` object inside `system.config`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BatonConfig {
    /// Path or name of the connector binary; resolved through `PATH`.
    pub binary: String,
    #[serde(default)]
    pub args: Vec<String>,
    /// Prefix of the environment variables handed to the connector.
    /// Defaults to the upper-cased slug plus an underscore.
    #[serde(default)]
    pub env_prefix: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SystemConfig {
    pub baton: Option<BatonConfig>,
}

impl BatonConfig {
    pub fn env_prefix_for(&self, slug: &str) -> String {
        self.env_prefix
            .clone()
            .unwrap_or_else(|| default_env_prefix(slug))
    }
}

pub fn default_env_prefix(slug: &str) -> String {
    let mut p: String = slug
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_uppercase()
            } else {
                '_'
            }
        })
        .collect();
    p.push('_');
    p
}

/// `BATON_*` variables for a connector, from this process's environment:
/// every `<prefix>BATON_X` becomes `BATON_X`.
pub fn baton_env(prefix: &str) -> Vec<(String, String)> {
    baton_env_from(prefix, std::env::vars())
}

pub fn baton_env_from(
    prefix: &str,
    vars: impl IntoIterator<Item = (String, String)>,
) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = vars
        .into_iter()
        .filter_map(|(k, v)| {
            let rest = k.strip_prefix(prefix)?;
            rest.starts_with("BATON_").then(|| (rest.to_string(), v))
        })
        .collect();
    out.sort();
    out
}

/// The `baton` object of a system's config.
pub fn baton_config(system: &SystemRow) -> Result<BatonConfig, SyncError> {
    let config: SystemConfig = serde_json::from_value(system.config.clone())
        .map_err(|e| SyncError::Config(system.slug.clone(), e.to_string()))?;
    config
        .baton
        .ok_or_else(|| SyncError::Config(system.slug.clone(), "config.baton is missing".into()))
}

/// A system's `BATON_*` variables: what the console holds for it, over
/// what the server's environment carries under its prefix.
pub async fn connector_env(
    pool: &PgPool,
    system: &SystemRow,
) -> Result<Vec<(String, String)>, SyncError> {
    let baton = baton_config(system)?;
    let mut env = baton_env(&baton.env_prefix_for(&system.slug));
    for (key, value, _) in whomay_db::settings::system_values(pool, system.id).await? {
        env.retain(|(k, _)| k != &key);
        env.push((key, value));
    }
    env.sort();
    Ok(env)
}

/// Builds the connector a system's config describes, with its variables.
pub fn connector_for(
    system: &SystemRow,
    env: Vec<(String, String)>,
) -> Result<BatonConnector, SyncError> {
    let baton = baton_config(system)?;
    let mut connector = BatonConnector::new(&system.slug, &baton.binary).name(&system.name);
    connector.args = baton.args;
    connector.env = env;
    // Keep the child's own logging quiet and machine-readable unless the
    // deployment says otherwise.
    for (key, value) in [("BATON_LOG_FORMAT", "json"), ("BATON_LOG_LEVEL", "warn")] {
        if !connector.env.iter().any(|(k, _)| k == key) {
            connector.env.push((key.into(), value.into()));
        }
    }
    // The system's own setting decides; nothing in the environment can
    // switch provisioning on behind its back.
    connector.env.retain(|(k, _)| k != "BATON_PROVISIONING");
    if system.provisioning {
        connector
            .env
            .push(("BATON_PROVISIONING".into(), "true".into()));
    }
    Ok(connector)
}

/// Runs a full sync of one system and records it.
pub async fn sync_system(pool: &PgPool, system: &SystemRow) -> Result<IngestReport, SyncError> {
    let run_id = ingest::start_run(pool, system.id).await?;
    let connector = match connector_env(pool, system)
        .await
        .and_then(|env| connector_for(system, env))
    {
        Ok(c) => c,
        Err(error) => {
            ingest::fail_run(pool, run_id, &error.to_string()).await?;
            return Err(error);
        }
    };
    tracing::info!(system = %system.slug, binary = %connector.binary.display(), "sync starting");
    let mut sink = VecSink::default();
    let summary = match connector.sync(&mut sink).await {
        Ok(s) => s,
        Err(error) => {
            tracing::error!(system = %system.slug, %error, "connector failed");
            ingest::fail_run(pool, run_id, &error.to_string()).await?;
            return Err(error.into());
        }
    };
    tracing::info!(system = %system.slug, ?summary, "connector finished; ingesting");
    let report = ingest::ingest_into(pool, system.id, run_id, &sink.0).await?;
    tracing::info!(system = %system.slug, ?report, "sync recorded");
    // Entra's connector leaves the manager and the rest of the profile
    // out; read them from Graph before people are correlated.
    if entra::applies(system) {
        match entra::enrich(pool, system).await {
            Ok(enriched) => {
                tracing::info!(system = %system.slug, ?enriched, "profiles read from Microsoft Graph");
                sqlx::query("update sync_run set stats = stats || jsonb_build_object('graph_profile', $2::jsonb) where id = $1")
                    .bind(run_id)
                    .bind(entra::report_json(&enriched))
                    .execute(pool)
                    .await
                    .map_err(ingest::IngestError::from)?;
            }
            Err(error) => {
                tracing::warn!(system = %system.slug, %error, "profiles not read from Microsoft Graph");
                sqlx::query("update sync_run set stats = stats || jsonb_build_object('graph_profile_error', $2::text) where id = $1")
                    .bind(run_id)
                    .bind(error.to_string())
                    .execute(pool)
                    .await
                    .map_err(ingest::IngestError::from)?;
            }
        }
    }
    // JumpCloud's connector names administrators who are not directory
    // users by id alone; ask JumpCloud who they are before correlation.
    if jumpcloud::applies(system) {
        match jumpcloud::enrich(pool, system).await {
            Ok(enriched) => {
                tracing::info!(system = %system.slug, ?enriched, "administrators named from JumpCloud");
                sqlx::query("update sync_run set stats = stats || jsonb_build_object('jumpcloud_admins', $2::jsonb) where id = $1")
                    .bind(run_id)
                    .bind(jumpcloud::report_json(&enriched))
                    .execute(pool)
                    .await
                    .map_err(ingest::IngestError::from)?;
            }
            Err(error) => {
                tracing::warn!(system = %system.slug, %error, "administrators not read from JumpCloud");
                sqlx::query("update sync_run set stats = stats || jsonb_build_object('jumpcloud_admins_error', $2::text) where id = $1")
                    .bind(run_id)
                    .bind(error.to_string())
                    .execute(pool)
                    .await
                    .map_err(ingest::IngestError::from)?;
            }
        }
    }
    // A sync just happened, scheduled or not: the next one is an interval away.
    sqlx::query(
        "update system set next_sync_at = now() + make_interval(secs => sync_interval_secs)
          where id = $1 and sync_interval_secs is not null",
    )
    .bind(system.id)
    .execute(pool)
    .await
    .map_err(ingest::IngestError::from)?;
    match people::correlate(pool, system.org_id).await {
        Ok(correlation) => {
            tracing::info!(system = %system.slug, ?correlation, "people correlated");
            sqlx::query("update sync_run set stats = stats || jsonb_build_object('correlation', $2::jsonb) where id = $1")
                .bind(run_id)
                .bind(serde_json::to_value(&correlation).unwrap_or_default())
                .execute(pool)
                .await
                .map_err(ingest::IngestError::from)?;
        }
        Err(error) => tracing::error!(system = %system.slug, %error, "correlation failed"),
    }
    match whomay_db::owners::derive_from_grants(pool, system.org_id).await {
        Ok((opened, closed)) => {
            tracing::info!(system = %system.slug, opened, closed, "owners derived from ownership grants");
        }
        Err(error) => tracing::error!(system = %system.slug, %error, "owner derivation failed"),
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_prefix_is_the_upper_cased_slug() {
        assert_eq!(default_env_prefix("jumpcloud"), "JUMPCLOUD_");
        assert_eq!(default_env_prefix("aws-prod"), "AWS_PROD_");
    }

    #[test]
    fn only_prefixed_baton_variables_reach_the_connector() {
        let vars = vec![
            ("JUMPCLOUD_BATON_API_KEY".to_string(), "k".to_string()),
            ("JUMPCLOUD_OTHER".to_string(), "x".to_string()),
            ("AWS_BATON_API_KEY".to_string(), "no".to_string()),
            ("BATON_API_KEY".to_string(), "no".to_string()),
        ];
        assert_eq!(
            baton_env_from("JUMPCLOUD_", vars),
            vec![("BATON_API_KEY".to_string(), "k".to_string())]
        );
    }
}
