//! Groups of console users. A group carries a role, so a user's effective
//! role is the highest of their own and their groups'. A group also lists
//! the names the identity provider sends in its groups claim; at sign-in
//! the user's provider-sourced memberships are replaced by whichever
//! groups name one of the claims.

use serde::{Deserialize, Serialize};
use sqlx::Row;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::PgPool;
use crate::users::Role;

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct GroupRow {
    pub id: Uuid,
    pub slug: String,
    pub name: String,
    pub description: String,
    /// What membership gives.
    pub role: Role,
    /// Names the identity provider sends that make someone a member.
    pub idp_groups: Vec<String>,
    pub members: i64,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct GroupInput {
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub role: Role,
    #[serde(default)]
    pub idp_groups: Vec<String>,
}

/// One member, and how they got there.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct GroupMember {
    pub user_id: Uuid,
    pub username: String,
    pub display_name: String,
    /// `manual` (added here) or `idp` (from the last sign-in).
    pub source: String,
}

/// Lower-case letters, digits and dashes, from a name.
pub fn slug_of(name: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for c in name.trim().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
    }
    out.trim_end_matches('-').to_string()
}

fn tidy(input: &GroupInput) -> (String, String, Vec<String>) {
    let name = input.name.trim().to_string();
    let description = input.description.trim().to_string();
    let mut idp: Vec<String> = input
        .idp_groups
        .iter()
        .map(|g| g.trim().to_string())
        .filter(|g| !g.is_empty())
        .collect();
    idp.sort();
    idp.dedup();
    (name, description, idp)
}

const COLUMNS: &str = "g.id, g.slug, g.name, g.description, g.role::text as role, g.idp_groups,
    (select count(*) from app_user_group ug where ug.group_id = g.id) as members";

fn from_row(r: &sqlx::postgres::PgRow) -> GroupRow {
    GroupRow {
        id: r.get("id"),
        slug: r.get("slug"),
        name: r.get("name"),
        description: r.get("description"),
        role: Role::parse(r.get::<String, _>("role").as_str()).unwrap_or(Role::Viewer),
        idp_groups: r.get("idp_groups"),
        members: r.get("members"),
    }
}

pub async fn list(pool: &PgPool, org_id: Uuid) -> sqlx::Result<Vec<GroupRow>> {
    let sql = format!("select {COLUMNS} from app_group g where g.org_id = $1 order by g.name");
    Ok(sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(org_id)
        .fetch_all(pool)
        .await?
        .iter()
        .map(from_row)
        .collect())
}

pub async fn get(pool: &PgPool, id: Uuid) -> sqlx::Result<Option<GroupRow>> {
    let sql = format!("select {COLUMNS} from app_group g where g.id = $1");
    Ok(sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .as_ref()
        .map(from_row))
}

pub async fn create(pool: &PgPool, org_id: Uuid, input: &GroupInput) -> sqlx::Result<GroupRow> {
    let (name, description, idp) = tidy(input);
    let sql = format!(
        "with g as (
            insert into app_group (org_id, slug, name, description, role, idp_groups)
            values ($1, $2, $3, $4, $5::user_role, $6) returning *)
         select {COLUMNS} from g"
    );
    let row = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(org_id)
        .bind(slug_of(&name))
        .bind(&name)
        .bind(&description)
        .bind(input.role.as_str())
        .bind(&idp)
        .fetch_one(pool)
        .await?;
    Ok(from_row(&row))
}

pub async fn update(pool: &PgPool, id: Uuid, input: &GroupInput) -> sqlx::Result<Option<GroupRow>> {
    let (name, description, idp) = tidy(input);
    let sql = format!(
        "with g as (
            update app_group set slug = $2, name = $3, description = $4, role = $5::user_role,
                   idp_groups = $6, updated_at = now()
             where id = $1 returning *)
         select {COLUMNS} from g"
    );
    Ok(sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(id)
        .bind(slug_of(&name))
        .bind(&name)
        .bind(&description)
        .bind(input.role.as_str())
        .bind(&idp)
        .fetch_optional(pool)
        .await?
        .as_ref()
        .map(from_row))
}

pub async fn delete(pool: &PgPool, id: Uuid) -> sqlx::Result<bool> {
    let done = sqlx::query("delete from app_group where id = $1")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(done.rows_affected() > 0)
}

pub async fn members(pool: &PgPool, group_id: Uuid) -> sqlx::Result<Vec<GroupMember>> {
    let rows = sqlx::query(
        "select u.id, u.username, u.display_name, ug.source
           from app_user_group ug join app_user u on u.id = ug.user_id
          where ug.group_id = $1 order by u.username",
    )
    .bind(group_id)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .iter()
        .map(|r| GroupMember {
            user_id: r.get("id"),
            username: r.get("username"),
            display_name: r.get("display_name"),
            source: r.get("source"),
        })
        .collect())
}

/// Adds a member by hand; a provider-sourced membership becomes manual,
/// so it survives the next sign-in.
pub async fn add_member(pool: &PgPool, group_id: Uuid, user_id: Uuid) -> sqlx::Result<()> {
    sqlx::query(
        "insert into app_user_group (user_id, group_id, source) values ($1, $2, 'manual')
         on conflict (user_id, group_id) do update set source = 'manual'",
    )
    .bind(user_id)
    .bind(group_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn remove_member(pool: &PgPool, group_id: Uuid, user_id: Uuid) -> sqlx::Result<bool> {
    let done = sqlx::query("delete from app_user_group where group_id = $1 and user_id = $2")
        .bind(group_id)
        .bind(user_id)
        .execute(pool)
        .await?;
    Ok(done.rows_affected() > 0)
}

/// The groups whose provider names include one of the claims, case
/// ignored.
pub async fn matching_claims(
    pool: &PgPool,
    org_id: Uuid,
    claims: &[String],
) -> sqlx::Result<Vec<GroupRow>> {
    let lowered: Vec<String> = claims.iter().map(|c| c.trim().to_lowercase()).collect();
    let sql = format!(
        "select {COLUMNS} from app_group g
          where g.org_id = $1
            and exists (select 1 from unnest(g.idp_groups) as n where lower(n) = any($2))
          order by g.name"
    );
    Ok(sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(org_id)
        .bind(&lowered)
        .fetch_all(pool)
        .await?
        .iter()
        .map(from_row)
        .collect())
}

/// Replaces a user's provider-sourced memberships with these groups.
/// Manual memberships are left alone.
pub async fn set_idp_memberships(
    pool: &PgPool,
    user_id: Uuid,
    group_ids: &[Uuid],
) -> sqlx::Result<()> {
    let mut tx = pool.begin().await?;
    sqlx::query("delete from app_user_group where user_id = $1 and source = 'idp'")
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    for group_id in group_ids {
        sqlx::query(
            "insert into app_user_group (user_id, group_id, source) values ($1, $2, 'idp')
             on conflict (user_id, group_id) do nothing",
        )
        .bind(user_id)
        .bind(group_id)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await
}

#[cfg(test)]
mod tests {
    use super::slug_of;

    #[test]
    fn slugs_are_plain() {
        assert_eq!(slug_of("Security team"), "security-team");
        assert_eq!(slug_of("  Ops / On-call  "), "ops-on-call");
        assert_eq!(slug_of("--x--"), "x");
    }
}
