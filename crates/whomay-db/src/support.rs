//! The support key and the admin's answer to the ask, kept in `setting`.
//!
//! Three plain settings: `support.key` (the key as entered),
//! `support.decision` (`later` or `never`) and `support.snoozed_until`.
//! The key is verified every time the state is read, against the public
//! keys compiled into `whomay_core::support`, so a key that stops
//! verifying after an upgrade is reported rather than silently trusted.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgPool;
use time::{Duration, OffsetDateTime};
use utoipa::ToSchema;
use uuid::Uuid;
use whomay_core::support::{self, KeyError, KeyInfo, PUBLIC_KEYS};

const KEY: &str = "support.key";
const DECISION: &str = "support.decision";
const SNOOZED_UNTIL: &str = "support.snoozed_until";

/// How long "remind me later" lasts.
pub const LATER_DAYS: i64 = 30;

/// Where the installation stands with the ask.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SupportStatus {
    /// No key, no answer: the console asks.
    Ask,
    /// Asked to be reminded later; `snoozed_until` says when.
    Later,
    /// Asked never to be asked again.
    Never,
    /// A valid key is in place.
    Supported,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SupportState {
    pub status: SupportStatus,
    /// Whether the console should show the ask right now.
    pub show: bool,
    /// The key's id, when one is in place.
    pub key_id: Option<String>,
    /// The day the key was issued, as `YYYY-MM-DD`.
    pub issued_on: Option<String>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub snoozed_until: Option<OffsetDateTime>,
    /// A stored key that no longer verifies, in words.
    pub key_problem: Option<String>,
    pub price: &'static str,
    /// Where to pay and receive a key.
    pub url: &'static str,
    /// Where to ask Sol1 for help, shown whatever the answer to the ask.
    pub help_url: &'static str,
}

#[derive(Debug)]
pub enum SetKeyError {
    Invalid(KeyError),
    Db(sqlx::Error),
}

impl From<sqlx::Error> for SetKeyError {
    fn from(e: sqlx::Error) -> Self {
        SetKeyError::Db(e)
    }
}

impl std::fmt::Display for SetKeyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SetKeyError::Invalid(e) => write!(f, "{e}"),
            SetKeyError::Db(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for SetKeyError {}

async fn get(pool: &PgPool, org_id: Uuid, key: &str) -> sqlx::Result<Option<Value>> {
    sqlx::query_scalar("select value from setting where org_id = $1 and key = $2")
        .bind(org_id)
        .bind(key)
        .fetch_optional(pool)
        .await
        .map(|v: Option<Option<Value>>| v.flatten())
}

async fn put(pool: &PgPool, org_id: Uuid, key: &str, value: Value) -> sqlx::Result<()> {
    sqlx::query(
        "insert into setting (org_id, key, value) values ($1, $2, $3)
         on conflict (org_id, key) do update
             set value = excluded.value, value_enc = null, updated_at = now()",
    )
    .bind(org_id)
    .bind(key)
    .bind(value)
    .execute(pool)
    .await?;
    Ok(())
}

async fn del(pool: &PgPool, org_id: Uuid, key: &str) -> sqlx::Result<()> {
    sqlx::query("delete from setting where org_id = $1 and key = $2")
        .bind(org_id)
        .bind(key)
        .execute(pool)
        .await?;
    Ok(())
}

fn text(v: Option<Value>) -> Option<String> {
    v.and_then(|v| v.as_str().map(str::to_string))
}

/// Where the installation stands, with the stored key checked.
pub async fn state(pool: &PgPool, org_id: Uuid) -> sqlx::Result<SupportState> {
    state_with(pool, org_id, PUBLIC_KEYS).await
}

pub async fn state_with(
    pool: &PgPool,
    org_id: Uuid,
    public_keys: &[[u8; 32]],
) -> sqlx::Result<SupportState> {
    let key = text(get(pool, org_id, KEY).await?);
    let decision = text(get(pool, org_id, DECISION).await?);
    let snoozed_until = text(get(pool, org_id, SNOOZED_UNTIL).await?).and_then(|s| {
        OffsetDateTime::parse(&s, &time::format_description::well_known::Rfc3339).ok()
    });

    let mut st = SupportState {
        status: SupportStatus::Ask,
        show: true,
        key_id: None,
        issued_on: None,
        snoozed_until,
        key_problem: None,
        price: support::PRICE,
        url: support::SUPPORT_URL,
        help_url: support::HELP_URL,
    };
    if let Some(key) = key {
        match support::verify_with(&key, public_keys) {
            Ok(info) => {
                st.status = SupportStatus::Supported;
                st.show = false;
                st.key_id = Some(info.id);
                st.issued_on = Some(info.issued_on.to_string());
                return Ok(st);
            }
            Err(e) => st.key_problem = Some(e.to_string()),
        }
    }
    match decision.as_deref() {
        Some("never") => {
            st.status = SupportStatus::Never;
            st.show = false;
        }
        Some("later") => {
            let now = OffsetDateTime::now_utc();
            match snoozed_until {
                Some(until) if until > now => {
                    st.status = SupportStatus::Later;
                    st.show = false;
                }
                _ => {
                    st.status = SupportStatus::Ask;
                    st.show = true;
                }
            }
        }
        _ => {}
    }
    Ok(st)
}

/// Store a key after checking it. The decision, if any, is cleared: a
/// key answers the ask for good.
pub async fn set_key(pool: &PgPool, org_id: Uuid, key: &str) -> Result<KeyInfo, SetKeyError> {
    set_key_with(pool, org_id, key, PUBLIC_KEYS).await
}

pub async fn set_key_with(
    pool: &PgPool,
    org_id: Uuid,
    key: &str,
    public_keys: &[[u8; 32]],
) -> Result<KeyInfo, SetKeyError> {
    let info = support::verify_with(key, public_keys).map_err(SetKeyError::Invalid)?;
    put(pool, org_id, KEY, json!(key.trim())).await?;
    del(pool, org_id, DECISION).await?;
    del(pool, org_id, SNOOZED_UNTIL).await?;
    Ok(info)
}

pub async fn remove_key(pool: &PgPool, org_id: Uuid) -> sqlx::Result<()> {
    del(pool, org_id, KEY).await
}

/// Ask again in [`LATER_DAYS`].
pub async fn later(pool: &PgPool, org_id: Uuid) -> sqlx::Result<OffsetDateTime> {
    let until = OffsetDateTime::now_utc() + Duration::days(LATER_DAYS);
    let text = until
        .format(&time::format_description::well_known::Rfc3339)
        .map_err(|e| sqlx::Error::Protocol(e.to_string()))?;
    put(pool, org_id, DECISION, json!("later")).await?;
    put(pool, org_id, SNOOZED_UNTIL, json!(text)).await?;
    Ok(until)
}

/// Never ask again.
pub async fn never(pool: &PgPool, org_id: Uuid) -> sqlx::Result<()> {
    put(pool, org_id, DECISION, json!("never")).await?;
    del(pool, org_id, SNOOZED_UNTIL).await
}

/// Forget the decision so the console asks again.
pub async fn ask_again(pool: &PgPool, org_id: Uuid) -> sqlx::Result<()> {
    del(pool, org_id, DECISION).await?;
    del(pool, org_id, SNOOZED_UNTIL).await
}
