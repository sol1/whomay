//! Reports (ADR-0020): a fixed list of tables an operator can read in the
//! console or take away as CSV. Each is one query over the current state
//! with an as-of stamp; an export is written to the audit log. The list is
//! a stop-gap for an organisation's own questions until saved queries
//! exist (ADR-0012).

use serde::{Deserialize, Serialize};
use sqlx::{Column, Executor, PgPool, Row, SqlSafeStr};
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

/// One report whomay knows how to run.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ReportDef {
    /// The name in the address, such as `holders`.
    pub name: String,
    pub title: String,
    pub description: String,
}

const CATALOGUE: &[(&str, &str, &str)] = &[
    (
        "holders",
        "Who holds what",
        "Every account that holds an app now, the person behind it, the layer and the source, through the app's backings.",
    ),
    (
        "privileged",
        "Privileged accounts",
        "Accounts classified privileged, and the people behind them.",
    ),
    (
        "orphans",
        "Accounts with no person",
        "Current accounts whomay could not link to a person.",
    ),
    (
        "leavers",
        "Leavers and what was removed",
        "Every leaver case and its items: what was held, who acted, and when a sync showed it gone.",
    ),
    (
        "sources",
        "Sources and sync health",
        "Each source, its connector, schedule and last sync, with what it holds.",
    ),
    (
        "reviews",
        "Review outcomes",
        "Every review campaign's items with the decision and who made it.",
    ),
];

pub fn catalogue() -> Vec<ReportDef> {
    CATALOGUE
        .iter()
        .map(|(name, title, description)| ReportDef {
            name: (*name).into(),
            title: (*title).into(),
            description: (*description).into(),
        })
        .collect()
}

/// A report as run: text columns, so the same rows serve the console and
/// the CSV.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct Report {
    pub name: String,
    pub title: String,
    #[serde(with = "time::serde::rfc3339")]
    pub as_of: OffsetDateTime,
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Option<String>>>,
}

/// A timestamp column as `YYYY-MM-DD HH:MM:SS` in UTC.
fn ts(col: &str) -> String {
    format!("to_char({col} at time zone 'UTC', 'YYYY-MM-DD HH24:MI:SS')")
}

fn sql_for(name: &str) -> Option<String> {
    let sql = match name {
        "holders" => format!(
            "with recursive {effective}, reach as ({reach})
             select p.display_name as \"Person\", p.primary_email as \"Email\", ap.name as \"App\",
                    case when x.network then 'connect' else 'login' end as \"Layer\",
                    s.name as \"Source\", a.display_name as \"Account\", a.classification as \"Classification\"
               from (select distinct app_id, account_id, network from reach) x
               join application ap on ap.id = x.app_id
               join account a on a.id = x.account_id
               join system s on s.id = a.system_id
               left join identity p on p.id = a.identity_id
              order by ap.name, 4, coalesce(p.display_name, a.display_name), a.display_name",
            effective = crate::apps::EFFECTIVE,
            reach = crate::apps::REACH
        ),
        "privileged" => format!(
            "select a.display_name as \"Account\", s.name as \"Source\",
                    coalesce(nullif(a.attrs->>'primary_email', ''), a.attrs->>'login') as \"Identifier\",
                    p.display_name as \"Person\", p.primary_email as \"Person email\",
                    {since} as \"Since\"
               from account a
               join system s on s.id = a.system_id and s.org_id = $1
               left join identity p on p.id = a.identity_id
              where upper_inf(a.validity) and a.classification = 'privileged'
              order by s.name, a.display_name",
            since = ts("lower(a.validity)")
        ),
        "orphans" => format!(
            "select a.display_name as \"Account\", s.name as \"Source\",
                    coalesce(nullif(a.attrs->>'primary_email', ''), a.attrs->>'login') as \"Identifier\",
                    a.classification as \"Classification\", a.attrs->>'status' as \"Status\",
                    {since} as \"Since\"
               from account a
               join system s on s.id = a.system_id and s.org_id = $1
              where upper_inf(a.validity) and a.identity_id is null
              order by s.name, a.display_name",
            since = ts("lower(a.validity)")
        ),
        "leavers" => format!(
            "select p.display_name as \"Person\", c.effective_at::text as \"Last day\",
                    {left_at} as \"Left the source\", {opened} as \"Case opened\", c.status::text as \"Case status\",
                    li.kind as \"Item\", coalesce(s.name, ap.name) as \"Where\",
                    case li.target when 'account' then a.display_name
                         when 'grant' then coalesce(e.display_name, '') || ' on ' || coalesce(r.display_name, '')
                         else ap.name end as \"What\",
                    li.action as \"Action\", u.username as \"By\", {acted} as \"Acted at\",
                    case li.target when 'grant' then {gone_grant} when 'account' then {gone_account} end as \"Gone at\"
               from lifecycle_case c
               join identity p on p.id = c.identity_id
               left join lifecycle_item li on li.case_id = c.id
               left join account a on a.id = li.account_id
               left join system s on s.id = a.system_id
               left join access_grant g on g.id = li.grant_id
               left join entitlement e on e.id = g.entitlement_id
               left join resource r on r.id = e.resource_id
               left join application ap on ap.id = li.app_id
               left join app_user u on u.id = li.acted_by
              where c.org_id = $1 and c.kind = 'leaver'
              order by c.opened_at desc, 7, 8",
            left_at = ts("c.left_at"),
            opened = ts("c.opened_at"),
            acted = ts("li.acted_at"),
            gone_grant = ts("upper(g.validity)"),
            gone_account = ts("upper(a.validity)")
        ),
        "sources" => format!(
            "select s.name as \"Source\", s.slug as \"Slug\", s.connector as \"Connector\",
                    case when s.sync_interval_secs is null then 'manual'
                         when s.sync_interval_secs % 86400 = 0 then 'every ' || s.sync_interval_secs / 86400 || ' d'
                         when s.sync_interval_secs % 3600 = 0 then 'every ' || s.sync_interval_secs / 3600 || ' h'
                         else 'every ' || s.sync_interval_secs / 60 || ' min' end as \"Schedule\",
                    {last} as \"Last sync\", last.status as \"Last status\", last.error as \"Error\",
                    (select count(*) from account a where a.system_id = s.id and upper_inf(a.validity))::text as \"Accounts\",
                    (select count(*) from resource r where r.system_id = s.id and upper_inf(r.validity))::text as \"Resources\",
                    (select count(*) from access_grant g join entitlement e on e.id = g.entitlement_id
                       join resource r on r.id = e.resource_id
                      where r.system_id = s.id and upper_inf(g.validity))::text as \"Grants\"
               from system s
               left join lateral (select finished_at, status, error from sync_run sr
                                   where sr.system_id = s.id order by sr.started_at desc limit 1) last on true
              where s.org_id = $1
              order by s.name",
            last = ts("last.finished_at")
        ),
        "reviews" => format!(
            "select rc.name as \"Campaign\", rc.kind::text as \"Kind\", rc.status::text as \"Campaign status\",
                    {opened} as \"Opened\",
                    coalesce(e.display_name, '') || ' on ' || coalesce(r.display_name, '') as \"What\", s.name as \"Source\",
                    coalesce(h.display_name, a.display_name) as \"Holder\", a.display_name as \"Account\",
                    v.display_name as \"Reviewer\", ri.decision::text as \"Decision\", u.username as \"Decided by\",
                    {decided} as \"Decided at\", ri.note as \"Note\"
               from review_item ri
               join review_campaign rc on rc.id = ri.campaign_id and rc.org_id = $1
               join access_grant g on g.id = ri.grant_id
               join entitlement e on e.id = g.entitlement_id
               join resource r on r.id = e.resource_id
               join system s on s.id = r.system_id
               join account a on a.id = ri.account_id
               left join identity h on h.id = ri.identity_id
               left join identity v on v.id = ri.reviewer_id
               left join app_user u on u.id = ri.decided_by
              order by rc.created_at desc, rc.name, 5",
            opened = ts("rc.created_at"),
            decided = ts("ri.decided_at")
        ),
        _ => return None,
    };
    Some(sql)
}

/// Runs a report by name; `None` for a name not in the catalogue.
pub async fn run(pool: &PgPool, org_id: Uuid, name: &str) -> sqlx::Result<Option<Report>> {
    let Some(sql) = sql_for(name) else {
        return Ok(None);
    };
    let title = CATALOGUE
        .iter()
        .find(|(n, _, _)| *n == name)
        .map(|(_, t, _)| (*t).to_string())
        .unwrap_or_default();
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(org_id)
        .fetch_all(pool)
        .await?;
    let columns: Vec<String> = match rows.first() {
        Some(r) => r.columns().iter().map(|c| c.name().to_string()).collect(),
        None => columns_of(pool, name).await?,
    };
    let rows = rows
        .iter()
        .map(|r| {
            (0..r.len())
                .map(|i| r.try_get::<Option<String>, _>(i).unwrap_or(None))
                .collect()
        })
        .collect();
    Ok(Some(Report {
        name: name.into(),
        title,
        as_of: OffsetDateTime::now_utc(),
        columns,
        rows,
    }))
}

/// The column names of an empty report, from a prepared statement.
async fn columns_of(pool: &PgPool, name: &str) -> sqlx::Result<Vec<String>> {
    let Some(sql) = sql_for(name) else {
        return Ok(vec![]);
    };
    let described = pool
        .describe(sqlx::AssertSqlSafe(sql).into_sql_str())
        .await?;
    Ok(described
        .columns()
        .iter()
        .map(|c| c.name().to_string())
        .collect())
}

/// One CSV cell: quoted when it needs to be, and defanged against
/// spreadsheets that would run a leading `=`, `+`, `-` or `@` as a formula.
fn cell(v: &Option<String>) -> String {
    let Some(v) = v else {
        return String::new();
    };
    let defanged = if v.starts_with(['=', '+', '-', '@']) {
        format!("'{v}")
    } else {
        v.clone()
    };
    if defanged.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", defanged.replace('"', "\"\""))
    } else {
        defanged
    }
}

/// The report as CSV, header first, CRLF line ends.
pub fn csv(report: &Report) -> String {
    let mut out = String::new();
    let header: Vec<String> = report
        .columns
        .iter()
        .map(|c| cell(&Some(c.clone())))
        .collect();
    out.push_str(&header.join(","));
    out.push_str("\r\n");
    for row in &report.rows {
        let cells: Vec<String> = row.iter().map(cell).collect();
        out.push_str(&cells.join(","));
        out.push_str("\r\n");
    }
    out
}

/// Writes an export to the audit log: who took which report away, and how
/// many rows it had.
pub async fn record_export(
    pool: &PgPool,
    org_id: Uuid,
    actor: &str,
    report: &Report,
) -> sqlx::Result<()> {
    let mut tx = pool.begin().await?;
    crate::audit::record(
        &mut tx,
        org_id,
        crate::audit::Entry {
            actor_kind: "user",
            actor_id: actor,
            action: "report.exported",
            subject_kind: "report",
            subject_id: None,
            payload: serde_json::json!({
                "name": report.name,
                "rows": report.rows.len(),
                "as_of": report.as_of.format(&time::format_description::well_known::Rfc3339).ok(),
            }),
        },
    )
    .await?;
    tx.commit().await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_quotes_and_defangs() {
        let report = Report {
            name: "x".into(),
            title: "X".into(),
            as_of: OffsetDateTime::UNIX_EPOCH,
            columns: vec!["A".into(), "B, or C".into()],
            rows: vec![
                vec![Some("plain".into()), None],
                vec![Some("=SUM(1)".into()), Some("say \"hi\"".into())],
            ],
        };
        let text = csv(&report);
        assert_eq!(
            text,
            "A,\"B, or C\"\r\nplain,\r\n'=SUM(1),\"say \"\"hi\"\"\"\r\n"
        );
    }

    #[test]
    fn every_catalogue_entry_has_sql() {
        for def in catalogue() {
            assert!(sql_for(&def.name).is_some(), "{}", def.name);
        }
        assert!(sql_for("nothing").is_none());
    }
}
