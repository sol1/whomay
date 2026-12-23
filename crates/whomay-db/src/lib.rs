//! PostgreSQL access for whomay: the connection pool, migrations, and the
//! helpers the schema relies on.
//!
//! Queries use the runtime `sqlx::query*` functions until the offline query
//! cache (`.sqlx/`) is introduced; see `CLAUDE.md`.

#![forbid(unsafe_code)]

pub use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;

/// All migrations under `migrations/`, embedded at compile time.
pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("../../migrations");

pub async fn connect(database_url: &str) -> Result<PgPool, sqlx::Error> {
    PgPoolOptions::new()
        .max_connections(10)
        .connect(database_url)
        .await
}

pub async fn migrate(pool: &PgPool) -> Result<(), sqlx::migrate::MigrateError> {
    tracing::info!(count = MIGRATOR.migrations.len(), "applying migrations");
    MIGRATOR.run(pool).await
}

pub mod audit {
    //! The audit log is append-only and hash-chained: each row's hash covers
    //! the previous row's hash and the row's own canonical bytes, so a
    //! removed or altered row breaks every hash after it.

    use sha2::{Digest, Sha256};

    /// Hash for one audit row. `prev` is the previous row's hash, or `None`
    /// for the first row of an organisation's log.
    pub fn chain_hash(prev: Option<&[u8]>, row: &[u8]) -> [u8; 32] {
        let mut hasher = Sha256::new();
        hasher.update(prev.unwrap_or(&[]));
        hasher.update(row);
        hasher.finalize().into()
    }

    /// One thing that happened, as the log records it.
    pub struct Entry<'a> {
        /// `user`, `agent`, `connector` or `system`.
        pub actor_kind: &'a str,
        pub actor_id: &'a str,
        /// Such as `system.deleted` or `request.approved`.
        pub action: &'a str,
        pub subject_kind: &'a str,
        pub subject_id: Option<uuid::Uuid>,
        pub payload: serde_json::Value,
    }

    /// Appends one row, chained to the organisation's last. Run it inside
    /// the transaction of the change it records, so neither lands alone.
    pub async fn record(
        conn: &mut sqlx::PgConnection,
        org_id: uuid::Uuid,
        entry: Entry<'_>,
    ) -> sqlx::Result<i64> {
        let prev: Option<Vec<u8>> = sqlx::query_scalar(
            "select hash from audit_log where org_id = $1 order by seq desc limit 1",
        )
        .bind(org_id)
        .fetch_optional(&mut *conn)
        .await?;
        let at = time::OffsetDateTime::now_utc();
        let canonical = format!(
            "{org_id}|{at}|{}|{}|{}|{}|{}|{}",
            entry.actor_kind,
            entry.actor_id,
            entry.action,
            entry.subject_kind,
            entry.subject_id.map(|s| s.to_string()).unwrap_or_default(),
            entry.payload
        );
        let hash = chain_hash(prev.as_deref(), canonical.as_bytes());
        sqlx::query_scalar(
            "insert into audit_log (org_id, at, actor_kind, actor_id, action, subject_kind, subject_id, payload, prev_hash, hash)
             values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10) returning seq",
        )
        .bind(org_id)
        .bind(at)
        .bind(entry.actor_kind)
        .bind(entry.actor_id)
        .bind(entry.action)
        .bind(entry.subject_kind)
        .bind(entry.subject_id)
        .bind(entry.payload)
        .bind(prev)
        .bind(hash.to_vec())
        .fetch_one(&mut *conn)
        .await
    }

    #[cfg(test)]
    mod tests {
        use super::chain_hash;

        #[test]
        fn chain_depends_on_the_previous_hash() {
            let first = chain_hash(None, b"row-1");
            let second = chain_hash(Some(&first), b"row-2");
            let forged = chain_hash(Some(&chain_hash(None, b"row-1-altered")), b"row-2");
            assert_eq!(first, chain_hash(None, b"row-1"));
            assert_ne!(second, forged);
            assert_ne!(first, second);
        }
    }
}

pub mod apps;
pub mod auth;
pub mod bundles;
pub mod cases;
pub mod connectors;
pub mod groups;
pub mod notify;
pub mod org;
pub mod owners;
pub mod queries;
pub mod reports;
pub mod requests;
pub mod reviews;
pub mod secrets;
pub mod settings;
pub mod support;

/// (table, column) pairs that point at a person and must follow them when
/// a duplicate is merged. Each later feature that points at a person adds
/// itself here.
pub const MERGE_FOLLOWERS: &[(&str, &str)] = &[
    ("owner", "identity_id"),
    ("review_item", "identity_id"),
    ("review_item", "reviewer_id"),
    ("access_request", "identity_id"),
    ("request_approval", "approver_id"),
    ("lifecycle_case", "identity_id"),
    ("lifecycle_case", "template_identity_id"),
    ("lifecycle_item", "assignee_id"),
    ("app_holding", "identity_id"),
    ("notification", "to_identity_id"),
];
pub mod users;
