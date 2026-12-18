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

pub mod auth;
pub mod connectors;
pub mod groups;
pub mod leavers;
pub mod notify;
pub mod org;
pub mod owners;
pub mod queries;
pub mod requests;
pub mod reviews;
pub mod secrets;
pub mod settings;

/// (table, column) pairs that point at a person and must follow them when
/// a duplicate is merged. Each later feature that points at a person adds
/// itself here.
pub const MERGE_FOLLOWERS: &[(&str, &str)] = &[
    ("owner", "identity_id"),
    ("review_item", "identity_id"),
    ("review_item", "reviewer_id"),
    ("access_request", "identity_id"),
    ("request_approval", "approver_id"),
    ("leaver_case", "identity_id"),
    ("leaver_item", "assignee_id"),
    ("notification", "to_identity_id"),
];
pub mod users;
