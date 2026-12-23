//! The org chart: who reports to whom, profile attributes, and merging
//! duplicate people.
//!
//! Reporting lines are holding periods in `reports_to`; `identity.manager_id`
//! mirrors the current one. A line set by hand (`source = 'manual'`) is left
//! alone by correlation until someone hands it back to the source.

use serde::{Deserialize, Serialize};
use sqlx::{PgPool, Postgres, Row, Transaction};
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

/// Profile attributes an identity source may know about a person.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq, ToSchema)]
pub struct Profile {
    pub title: Option<String>,
    pub department: Option<String>,
    pub employee_type: Option<String>,
    pub employee_id: Option<String>,
    pub location: Option<String>,
    /// When the person starts, as `YYYY-MM-DD` (ADR-0020).
    pub starts_at: Option<String>,
}

/// `YYYY-MM-DD`, or the date part of an ISO instant; `None` for anything
/// else.
pub fn parse_date(s: &str) -> Option<time::Date> {
    let s = s.trim();
    if s.len() < 10 {
        return None;
    }
    time::Date::parse(
        &s[..10],
        time::macros::format_description!("[year]-[month]-[day]"),
    )
    .ok()
}

/// Where a reporting line came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum LineSource {
    /// The identity source said so.
    Source,
    /// Someone set it in whomay.
    Manual,
}

impl LineSource {
    pub fn as_str(self) -> &'static str {
        match self {
            LineSource::Source => "source",
            LineSource::Manual => "manual",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "source" => Some(LineSource::Source),
            "manual" => Some(LineSource::Manual),
            _ => None,
        }
    }
}

/// Enough of a person to name and link them.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct PersonRef {
    pub id: Uuid,
    pub display_name: String,
    pub primary_email: Option<String>,
    pub title: Option<String>,
    /// `active`, `suspended` or `deprovisioned`.
    pub status: String,
}

const PERSON_REF: &str = "id, display_name, primary_email, title, status::text as status";

pub(crate) fn person_ref_from(r: &sqlx::postgres::PgRow, prefix: &str) -> PersonRef {
    let col = |c: &str| format!("{prefix}{c}");
    PersonRef {
        id: r.get(col("id").as_str()),
        display_name: r.get(col("display_name").as_str()),
        primary_email: r.get(col("primary_email").as_str()),
        title: r.get(col("title").as_str()),
        status: r.get(col("status").as_str()),
    }
}

pub async fn person_ref(pool: &PgPool, id: Uuid) -> sqlx::Result<Option<PersonRef>> {
    let sql = format!("select {PERSON_REF} from identity where id = $1");
    let row = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(id)
        .fetch_optional(pool)
        .await?;
    Ok(row.as_ref().map(|r| person_ref_from(r, "")))
}

/// Updates the profile columns when they differ. Returns whether anything
/// changed.
pub async fn update_profile(pool: &PgPool, id: Uuid, p: &Profile) -> sqlx::Result<bool> {
    let starts_at = p.starts_at.as_deref().and_then(parse_date);
    let n = sqlx::query(
        "update identity set title = $2, department = $3, employee_type = $4, employee_id = $5,
                location = $6, starts_at = coalesce($7, starts_at), recorded_at = now()
          where id = $1 and (title is distinct from $2 or department is distinct from $3
                or employee_type is distinct from $4 or employee_id is distinct from $5
                or location is distinct from $6 or ($7::date is not null and starts_at is distinct from $7))",
    )
    .bind(id)
    .bind(&p.title)
    .bind(&p.department)
    .bind(&p.employee_type)
    .bind(&p.employee_id)
    .bind(&p.location)
    .bind(starts_at)
    .execute(pool)
    .await?
    .rows_affected();
    Ok(n > 0)
}

/// The current reporting line of a person: manager (if any) and source.
pub async fn current_line(
    pool: &PgPool,
    identity_id: Uuid,
) -> sqlx::Result<Option<(Option<Uuid>, LineSource)>> {
    let row = sqlx::query(
        "select manager_id, source from reports_to where identity_id = $1 and upper_inf(validity)",
    )
    .bind(identity_id)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|r| {
        (
            r.get("manager_id"),
            LineSource::parse(r.get::<String, _>("source").as_str()).unwrap_or(LineSource::Source),
        )
    }))
}

/// Records who a person reports to. Closes the current line when it
/// differs and opens a new one; a no-op when nothing changed. Returns
/// whether the line changed.
///
/// `source = Source` never overrides a manual line; `Manual` always wins.
/// A manager equal to the person, or one that would close a cycle, is
/// rejected as `sqlx::Error::Protocol`.
pub async fn set_manager(
    pool: &PgPool,
    identity_id: Uuid,
    manager_id: Option<Uuid>,
    source: LineSource,
) -> sqlx::Result<bool> {
    if let Some(m) = manager_id {
        if m == identity_id {
            return Err(sqlx::Error::Protocol(
                "a person cannot report to themselves".into(),
            ));
        }
        if is_in_chain_above(pool, m, identity_id).await? {
            return Err(sqlx::Error::Protocol(
                "that would make a reporting loop".into(),
            ));
        }
    }
    let mut tx = pool.begin().await?;
    let current = sqlx::query(
        "select manager_id, source from reports_to where identity_id = $1 and upper_inf(validity) for update",
    )
    .bind(identity_id)
    .fetch_optional(&mut *tx)
    .await?;
    if let Some(row) = &current {
        let cur_manager: Option<Uuid> = row.get("manager_id");
        let cur_source: String = row.get("source");
        if cur_source == "manual" && source == LineSource::Source {
            tx.commit().await?;
            return Ok(false);
        }
        if cur_manager == manager_id && cur_source == source.as_str() {
            tx.commit().await?;
            return Ok(false);
        }
        sqlx::query(
            "update reports_to set validity = tstzrange(lower(validity), now(), '[)')
              where identity_id = $1 and upper_inf(validity)",
        )
        .bind(identity_id)
        .execute(&mut *tx)
        .await?;
    } else if manager_id.is_none() && source == LineSource::Source {
        // Nothing known, nothing said: no row needed.
        tx.commit().await?;
        return Ok(false);
    }
    sqlx::query("insert into reports_to (identity_id, manager_id, source) values ($1, $2, $3)")
        .bind(identity_id)
        .bind(manager_id)
        .bind(source.as_str())
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "update identity set manager_id = $2, manager_source = $3, recorded_at = now() where id = $1",
    )
    .bind(identity_id)
    .bind(manager_id)
    .bind(source.as_str())
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(true)
}

/// Closes a manual line so the identity source decides again. Returns
/// whether there was one.
pub async fn clear_manual_manager(pool: &PgPool, identity_id: Uuid) -> sqlx::Result<bool> {
    let mut tx = pool.begin().await?;
    let n = sqlx::query(
        "update reports_to set validity = tstzrange(lower(validity), now(), '[)')
          where identity_id = $1 and upper_inf(validity) and source = 'manual'",
    )
    .bind(identity_id)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if n > 0 {
        sqlx::query(
            "update identity set manager_id = null, manager_source = null, recorded_at = now() where id = $1",
        )
        .bind(identity_id)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(n > 0)
}

/// Whether `ancestor` is `person` or somewhere above them in the chain.
async fn is_in_chain_above(pool: &PgPool, person: Uuid, ancestor: Uuid) -> sqlx::Result<bool> {
    sqlx::query_scalar(
        "with recursive up as (
            select id, manager_id, 1 as depth from identity where id = $1
            union all
            select i.id, i.manager_id, up.depth + 1 from identity i join up on i.id = up.manager_id
             where up.depth < 64
         ) select exists (select 1 from up where id = $2)",
    )
    .bind(person)
    .bind(ancestor)
    .fetch_one(pool)
    .await
}

/// The chain of managers above a person, nearest first.
pub async fn chain_above(pool: &PgPool, identity_id: Uuid) -> sqlx::Result<Vec<PersonRef>> {
    let sql = format!(
        "with recursive up as (
            select i.manager_id, 1 as depth from identity i where i.id = $1
            union all
            select i.manager_id, up.depth + 1 from identity i join up on i.id = up.manager_id
             where up.depth < 64 and i.manager_id is not null
         )
         select {PERSON_REF}, up.depth from identity join up on up.manager_id = identity.id
          order by up.depth"
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(identity_id)
        .fetch_all(pool)
        .await?;
    Ok(rows.iter().map(|r| person_ref_from(r, "")).collect())
}

/// People who report to this person now.
pub async fn direct_reports(pool: &PgPool, identity_id: Uuid) -> sqlx::Result<Vec<PersonRef>> {
    let sql = format!(
        "select {PERSON_REF} from identity where manager_id = $1 and upper_inf(validity) order by display_name"
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(identity_id)
        .fetch_all(pool)
        .await?;
    Ok(rows.iter().map(|r| person_ref_from(r, "")).collect())
}

/// One node of the org chart: a person and their current line.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct OrgNode {
    #[serde(flatten)]
    pub person: PersonRef,
    pub department: Option<String>,
    pub manager_id: Option<Uuid>,
    pub manager_source: Option<LineSource>,
    /// Current accounts, across systems.
    pub accounts: i64,
}

/// Every current person with their manager, for the chart. The frontend
/// builds the tree; the server reports cycles separately.
pub async fn org_nodes(pool: &PgPool, org_id: Uuid) -> sqlx::Result<Vec<OrgNode>> {
    let rows = sqlx::query(
        "select i.id, i.display_name, i.primary_email, i.title, i.status::text as status,
                i.department, i.manager_id, i.manager_source,
                (select count(*) from account a where a.identity_id = i.id and upper_inf(a.validity)) as accounts
           from identity i
          where i.org_id = $1 and upper_inf(i.validity) and i.kind = 'person'
          order by i.display_name",
    )
    .bind(org_id)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .iter()
        .map(|r| OrgNode {
            person: person_ref_from(r, ""),
            department: r.get("department"),
            manager_id: r.get("manager_id"),
            manager_source: r
                .get::<Option<String>, _>("manager_source")
                .as_deref()
                .and_then(LineSource::parse),
            accounts: r.get("accounts"),
        })
        .collect())
}

/// One past or present reporting line.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct LineRow {
    pub manager: Option<PersonRef>,
    pub source: LineSource,
    #[serde(with = "time::serde::rfc3339")]
    pub from: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub until: Option<OffsetDateTime>,
}

/// A person's reporting lines, newest first.
pub async fn line_history(pool: &PgPool, identity_id: Uuid) -> sqlx::Result<Vec<LineRow>> {
    let rows = sqlx::query(
        "select r.source, lower(r.validity) as from_at,
                case when upper_inf(r.validity) then null else upper(r.validity) end as until_at,
                m.id as m_id, m.display_name as m_display_name, m.primary_email as m_primary_email,
                m.title as m_title, m.status::text as m_status
           from reports_to r left join identity m on m.id = r.manager_id
          where r.identity_id = $1 order by lower(r.validity) desc",
    )
    .bind(identity_id)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .iter()
        .map(|r| LineRow {
            manager: r
                .get::<Option<Uuid>, _>("m_id")
                .map(|_| person_ref_from(r, "m_")),
            source: LineSource::parse(r.get::<String, _>("source").as_str())
                .unwrap_or(LineSource::Source),
            from: r.get("from_at"),
            until: r.get("until_at"),
        })
        .collect())
}

/// Folds `duplicate` into `into`: every account, reporting line below,
/// console-user link and ownership moves across, the duplicate's own line
/// is closed, and its identity row is closed with `merged_into` set.
/// Returns false when either person is unknown or already merged.
pub async fn merge_people(pool: &PgPool, duplicate: Uuid, into: Uuid) -> sqlx::Result<bool> {
    if duplicate == into {
        return Err(sqlx::Error::Protocol(
            "a person cannot be merged into themselves".into(),
        ));
    }
    let mut tx: Transaction<'_, Postgres> = pool.begin().await?;
    let both: i64 = sqlx::query_scalar(
        "select count(*) from identity where id in ($1, $2) and upper_inf(validity) and merged_into is null",
    )
    .bind(duplicate)
    .bind(into)
    .fetch_one(&mut *tx)
    .await?;
    if both != 2 {
        tx.rollback().await?;
        return Ok(false);
    }
    // Accounts follow, and stay put: the merge is a manual decision.
    sqlx::query(
        "update account set identity_id = $2, attrs = attrs || '{\"identity_link\": \"manual\"}'::jsonb,
                recorded_at = now()
          where identity_id = $1 and upper_inf(validity)",
    )
    .bind(duplicate)
    .bind(into)
    .execute(&mut *tx)
    .await?;
    // People who reported to the duplicate now report to the survivor,
    // unless that would be themselves.
    let reports: Vec<Uuid> = sqlx::query_scalar(
        "select identity_id from reports_to where manager_id = $1 and upper_inf(validity)",
    )
    .bind(duplicate)
    .fetch_all(&mut *tx)
    .await?;
    for report in reports {
        sqlx::query(
            "update reports_to set validity = tstzrange(lower(validity), now(), '[)')
              where identity_id = $1 and upper_inf(validity)",
        )
        .bind(report)
        .execute(&mut *tx)
        .await?;
        let new_manager = if report == into { None } else { Some(into) };
        sqlx::query(
            "insert into reports_to (identity_id, manager_id, source)
             select $1, $2, coalesce((select source from reports_to where identity_id = $1
                                       order by upper(validity) desc nulls first limit 1), 'source')",
        )
        .bind(report)
        .bind(new_manager)
        .execute(&mut *tx)
        .await?;
        sqlx::query("update identity set manager_id = $2, recorded_at = now() where id = $1")
            .bind(report)
            .bind(new_manager)
            .execute(&mut *tx)
            .await?;
    }
    // The duplicate's own line ends; the survivor keeps theirs, or takes
    // the duplicate's if they had none.
    let dup_line = sqlx::query(
        "select manager_id, source from reports_to where identity_id = $1 and upper_inf(validity)",
    )
    .bind(duplicate)
    .fetch_optional(&mut *tx)
    .await?;
    sqlx::query(
        "update reports_to set validity = tstzrange(lower(validity), now(), '[)')
          where identity_id = $1 and upper_inf(validity)",
    )
    .bind(duplicate)
    .execute(&mut *tx)
    .await?;
    if let Some(line) = dup_line {
        let manager: Option<Uuid> = line.get("manager_id");
        let source: String = line.get("source");
        if manager.is_some() && manager != Some(into) {
            let has_line: bool = sqlx::query_scalar(
                "select exists (select 1 from reports_to where identity_id = $1 and upper_inf(validity))",
            )
            .bind(into)
            .fetch_one(&mut *tx)
            .await?;
            if !has_line {
                sqlx::query(
                    "insert into reports_to (identity_id, manager_id, source) values ($1, $2, $3)",
                )
                .bind(into)
                .bind(manager)
                .bind(&source)
                .execute(&mut *tx)
                .await?;
                sqlx::query(
                    "update identity set manager_id = $2, manager_source = $3, recorded_at = now() where id = $1",
                )
                .bind(into)
                .bind(manager)
                .bind(&source)
                .execute(&mut *tx)
                .await?;
            }
        }
    }
    // Console users and anything else that points at the duplicate.
    sqlx::query("update app_user set identity_id = $2 where identity_id = $1")
        .bind(duplicate)
        .bind(into)
        .execute(&mut *tx)
        .await?;
    sqlx::query("update identity set owner_id = $2 where owner_id = $1 and upper_inf(validity)")
        .bind(duplicate)
        .bind(into)
        .execute(&mut *tx)
        .await?;
    // Two open cases of a kind cannot point at one person; the
    // duplicate's close, and the next reconciliation lists anything left
    // under the survivor's.
    sqlx::query(
        "update lifecycle_case set status = 'closed', closed_at = now(), close_note = 'merged into another person'
          where identity_id = $1 and status = 'open'",
    )
    .bind(duplicate)
    .execute(&mut *tx)
    .await?;
    // A manual app both hold: the duplicate's holding closes rather than
    // moving onto the survivor's.
    sqlx::query(
        "update app_holding h set validity = tstzrange(lower(h.validity), now(), '[)')
          where h.identity_id = $1 and upper_inf(h.validity)
            and exists (select 1 from app_holding h2 where h2.identity_id = $2 and h2.app_id = h.app_id and upper_inf(h2.validity))",
    )
    .bind(duplicate)
    .bind(into)
    .execute(&mut *tx)
    .await?;
    for (table, column) in crate::MERGE_FOLLOWERS {
        let sql = format!("update {table} set {column} = $2 where {column} = $1");
        sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(duplicate)
            .bind(into)
            .execute(&mut *tx)
            .await?;
    }
    // Profile: fill the survivor's blanks from the duplicate.
    sqlx::query(
        "update identity s set
            primary_email = coalesce(s.primary_email, d.primary_email),
            title = coalesce(s.title, d.title), department = coalesce(s.department, d.department),
            employee_type = coalesce(s.employee_type, d.employee_type),
            employee_id = coalesce(s.employee_id, d.employee_id), location = coalesce(s.location, d.location),
            source_system_id = coalesce(s.source_system_id, d.source_system_id),
            source_account_id = coalesce(s.source_account_id, d.source_account_id),
            recorded_at = now()
           from identity d where s.id = $2 and d.id = $1",
    )
    .bind(duplicate)
    .bind(into)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "update identity set merged_into = $2, manager_id = null, manager_source = null,
                validity = tstzrange(lower(validity), now(), '[)'), recorded_at = now()
          where id = $1",
    )
    .bind(duplicate)
    .bind(into)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(true)
}

/// Pairs of current people who look like the same human: the same name
/// ignoring case and spacing, or the same email local part before a `+`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct Duplicate {
    pub a: PersonRef,
    pub b: PersonRef,
    /// `name` or `email`.
    pub reason: String,
}

pub async fn likely_duplicates(pool: &PgPool, org_id: Uuid) -> sqlx::Result<Vec<Duplicate>> {
    let rows = sqlx::query(
        "with p as (
            select id, display_name, primary_email, title, status::text as status,
                   regexp_replace(lower(display_name), '[^a-z0-9]', '', 'g') as name_key,
                   case when primary_email is null then null
                        else split_part(split_part(lower(primary_email), '@', 1), '+', 1)
                             || '@' || split_part(lower(primary_email), '@', 2) end as email_key
              from identity where org_id = $1 and upper_inf(validity) and kind = 'person'
         )
         select a.id as a_id, a.display_name as a_display_name, a.primary_email as a_primary_email,
                a.title as a_title, a.status as a_status,
                b.id as b_id, b.display_name as b_display_name, b.primary_email as b_primary_email,
                b.title as b_title, b.status as b_status,
                case when a.email_key = b.email_key then 'email' else 'name' end as reason
           from p a join p b on a.id < b.id
          where (a.name_key <> '' and a.name_key = b.name_key)
             or (a.email_key is not null and a.email_key = b.email_key)
          order by a.display_name, b.display_name",
    )
    .bind(org_id)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .iter()
        .map(|r| Duplicate {
            a: person_ref_from(r, "a_"),
            b: person_ref_from(r, "b_"),
            reason: r.get("reason"),
        })
        .collect())
}

/// Sets or clears which person a console user is.
pub async fn set_user_identity(
    pool: &PgPool,
    user_id: Uuid,
    identity_id: Option<Uuid>,
) -> sqlx::Result<bool> {
    let n = sqlx::query("update app_user set identity_id = $2 where id = $1")
        .bind(user_id)
        .bind(identity_id)
        .execute(pool)
        .await?
        .rows_affected();
    Ok(n > 0)
}
