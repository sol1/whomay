//! Console users and their sessions.

use serde::{Deserialize, Serialize};
use sqlx::{PgPool, Row};
use time::{Duration, OffsetDateTime};
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Admin,
    Viewer,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::Admin => "admin",
            Role::Viewer => "viewer",
        }
    }

    pub fn parse(s: &str) -> Option<Role> {
        match s {
            "admin" => Some(Role::Admin),
            "viewer" => Some(Role::Viewer),
            _ => None,
        }
    }
}

/// A console user, without the password hash.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct UserRow {
    pub id: Uuid,
    pub org_id: Uuid,
    pub username: String,
    pub display_name: String,
    pub role: Role,
    pub disabled: bool,
    #[serde(with = "time::serde::rfc3339::option")]
    pub last_login_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    /// The person this user is, when known: how their reviews and
    /// approvals find them.
    pub identity_id: Option<Uuid>,
    pub identity_name: Option<String>,
}

/// Selected from `app_user u`.
const USER_COLUMNS: &str =
    "u.id, u.org_id, u.username, u.display_name, u.role::text as role, u.disabled_at,
    u.last_login_at, u.created_at, u.identity_id,
    (select i.display_name from identity i where i.id = u.identity_id) as identity_name";

fn user_from(r: &sqlx::postgres::PgRow) -> UserRow {
    UserRow {
        id: r.get("id"),
        org_id: r.get("org_id"),
        username: r.get("username"),
        display_name: r.get("display_name"),
        role: Role::parse(r.get::<String, _>("role").as_str()).unwrap_or(Role::Viewer),
        disabled: r.get::<Option<OffsetDateTime>, _>("disabled_at").is_some(),
        last_login_at: r.get("last_login_at"),
        created_at: r.get("created_at"),
        identity_id: r.get("identity_id"),
        identity_name: r.get("identity_name"),
    }
}

pub async fn count_users(pool: &PgPool) -> sqlx::Result<i64> {
    sqlx::query_scalar("select count(*) from app_user")
        .fetch_one(pool)
        .await
}

pub async fn list_users(pool: &PgPool, org_id: Uuid) -> sqlx::Result<Vec<UserRow>> {
    let sql =
        format!("select {USER_COLUMNS} from app_user u where u.org_id = $1 order by u.username");
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(org_id)
        .fetch_all(pool)
        .await?;
    Ok(rows.iter().map(user_from).collect())
}

pub async fn user_by_id(pool: &PgPool, id: Uuid) -> sqlx::Result<Option<UserRow>> {
    let sql = format!("select {USER_COLUMNS} from app_user u where u.id = $1");
    let row = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(id)
        .fetch_optional(pool)
        .await?;
    Ok(row.as_ref().map(user_from))
}

pub async fn user_by_username(
    pool: &PgPool,
    org_id: Uuid,
    username: &str,
) -> sqlx::Result<Option<UserRow>> {
    let sql =
        format!("select {USER_COLUMNS} from app_user u where u.org_id = $1 and u.username = $2");
    let row = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(org_id)
        .bind(username)
        .fetch_optional(pool)
        .await?;
    Ok(row.as_ref().map(user_from))
}

/// The stored hash for a login attempt, if the user exists and is enabled.
pub async fn password_hash(
    pool: &PgPool,
    org_id: Uuid,
    username: &str,
) -> sqlx::Result<Option<(Uuid, String)>> {
    let row = sqlx::query(
        "select id, password_hash from app_user
          where org_id = $1 and username = $2 and disabled_at is null",
    )
    .bind(org_id)
    .bind(username)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|r| (r.get("id"), r.get("password_hash"))))
}

pub async fn password_hash_by_id(pool: &PgPool, id: Uuid) -> sqlx::Result<Option<String>> {
    sqlx::query_scalar("select password_hash from app_user where id = $1")
        .bind(id)
        .fetch_optional(pool)
        .await
}

pub async fn create_user(
    pool: &PgPool,
    org_id: Uuid,
    username: &str,
    display_name: &str,
    password_hash: &str,
    role: Role,
) -> sqlx::Result<UserRow> {
    let sql = format!(
        "insert into app_user as u (org_id, username, display_name, password_hash, role)
         values ($1, $2, $3, $4, $5::user_role) returning {USER_COLUMNS}"
    );
    let row = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(org_id)
        .bind(username)
        .bind(display_name)
        .bind(password_hash)
        .bind(role.as_str())
        .fetch_one(pool)
        .await?;
    Ok(user_from(&row))
}

/// Changes only the fields given.
pub async fn update_user(
    pool: &PgPool,
    id: Uuid,
    display_name: Option<&str>,
    role: Option<Role>,
    password_hash: Option<&str>,
    disabled: Option<bool>,
) -> sqlx::Result<Option<UserRow>> {
    let sql = format!(
        "update app_user as u set
            display_name = coalesce($2, display_name),
            role = coalesce($3::user_role, role),
            password_hash = coalesce($4, password_hash),
            disabled_at = case when $5::bool is null then disabled_at
                               when $5 then coalesce(disabled_at, now())
                               else null end
          where id = $1 returning {USER_COLUMNS}"
    );
    let row = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(id)
        .bind(display_name)
        .bind(role.map(Role::as_str))
        .bind(password_hash)
        .bind(disabled)
        .fetch_optional(pool)
        .await?;
    if disabled == Some(true) || password_hash.is_some() {
        sqlx::query("delete from user_session where user_id = $1")
            .bind(id)
            .execute(pool)
            .await?;
    }
    Ok(row.as_ref().map(user_from))
}

pub async fn create_session(
    pool: &PgPool,
    user_id: Uuid,
    token_hash: &[u8],
    ttl: Duration,
) -> sqlx::Result<()> {
    sqlx::query(
        "insert into user_session (user_id, token_hash, expires_at) values ($1, $2, now() + $3)",
    )
    .bind(user_id)
    .bind(token_hash)
    .bind(ttl)
    .execute(pool)
    .await?;
    sqlx::query("update app_user set last_login_at = now() where id = $1")
        .bind(user_id)
        .execute(pool)
        .await?;
    Ok(())
}

/// The user behind a live session token, if any.
pub async fn session_user(pool: &PgPool, token_hash: &[u8]) -> sqlx::Result<Option<UserRow>> {
    let sql = format!(
        "select {USER_COLUMNS} from app_user u join user_session s on s.user_id = u.id
          where s.token_hash = $1 and s.expires_at > now() and u.disabled_at is null"
    );
    let row = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(token_hash)
        .fetch_optional(pool)
        .await?;
    Ok(row.as_ref().map(user_from))
}

pub async fn delete_session(pool: &PgPool, token_hash: &[u8]) -> sqlx::Result<()> {
    sqlx::query("delete from user_session where token_hash = $1")
        .bind(token_hash)
        .execute(pool)
        .await?;
    Ok(())
}
