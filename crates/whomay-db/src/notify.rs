//! Notifications: telling people something waits on them.
//!
//! Rows go into an outbox here, where the thing happens; a background
//! sender delivers them by email. Each row says who, what, and where in
//! the console to go. A recipient is a person (their primary email) or a
//! console user (their own email, else their person's).

use serde::{Deserialize, Serialize};
use sqlx::{PgPool, Row};
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct Notification {
    pub id: Uuid,
    pub kind: String,
    pub ref_id: Option<Uuid>,
    pub to_email: String,
    pub to_name: Option<String>,
    pub subject: String,
    pub body: String,
    pub path: Option<String>,
    /// `pending`, `sent`, `failed` or `skipped`.
    pub status: String,
    pub attempts: i32,
    pub error: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub sent_at: Option<OffsetDateTime>,
}

const SELECT: &str = "
    select n.id, n.kind, n.ref_id, n.to_email, n.subject, n.body, n.path, n.status, n.attempts, n.error,
           n.created_at, n.sent_at,
           coalesce((select display_name from identity where id = n.to_identity_id),
                    (select display_name from app_user where id = n.to_user_id)) as to_name
      from notification n
";

fn from_row(r: &sqlx::postgres::PgRow) -> Notification {
    Notification {
        id: r.get("id"),
        kind: r.get("kind"),
        ref_id: r.get("ref_id"),
        to_email: r.get("to_email"),
        to_name: r.get("to_name"),
        subject: r.get("subject"),
        body: r.get("body"),
        path: r.get("path"),
        status: r.get("status"),
        attempts: r.get("attempts"),
        error: r.get("error"),
        created_at: r.get("created_at"),
        sent_at: r.get("sent_at"),
    }
}

/// Who a notification goes to.
#[derive(Debug, Clone, Copy)]
pub enum Recipient {
    Person(Uuid),
    User(Uuid),
    /// Every enabled admin or operator, by their own role or a group's.
    Admins,
}

/// Something to say.
#[derive(Debug, Clone)]
pub struct Message<'a> {
    pub kind: &'a str,
    pub ref_id: Option<Uuid>,
    pub subject: String,
    pub body: String,
    pub path: Option<String>,
}

/// Queues a message. A recipient without an email gets nothing, and the
/// row is not written. Returns how many rows were written.
pub async fn enqueue(
    pool: &PgPool,
    org_id: Uuid,
    to: Recipient,
    msg: &Message<'_>,
) -> sqlx::Result<usize> {
    let targets: Vec<(String, Option<Uuid>, Option<Uuid>)> = match to {
        Recipient::Person(id) => sqlx::query(
            "select primary_email from identity where id = $1 and primary_email is not null",
        )
        .bind(id)
        .fetch_optional(pool)
        .await?
        .into_iter()
        .map(|r| (r.get("primary_email"), None, Some(id)))
        .collect(),
        Recipient::User(id) => sqlx::query(
            "select coalesce(u.email, i.primary_email) as email, u.identity_id
               from app_user u left join identity i on i.id = u.identity_id
              where u.id = $1 and u.disabled_at is null",
        )
        .bind(id)
        .fetch_optional(pool)
        .await?
        .into_iter()
        .filter_map(|r| {
            r.get::<Option<String>, _>("email")
                .map(|e| (e, Some(id), r.get("identity_id")))
        })
        .collect(),
        Recipient::Admins => sqlx::query(
            "select u.id, coalesce(u.email, i.primary_email) as email, u.identity_id
               from app_user u left join identity i on i.id = u.identity_id
              where u.org_id = $1 and u.disabled_at is null
                and (u.role in ('admin', 'operator')
                     or exists (select 1 from app_user_group ug join app_group g on g.id = ug.group_id
                                 where ug.user_id = u.id and g.role in ('admin', 'operator')))",
        )
        .bind(org_id)
        .fetch_all(pool)
        .await?
        .into_iter()
        .filter_map(|r| {
            r.get::<Option<String>, _>("email")
                .map(|e| (e, Some(r.get("id")), r.get("identity_id")))
        })
        .collect(),
    };
    let mut n = 0;
    for (email, user_id, identity_id) in targets {
        sqlx::query(
            "insert into notification (org_id, kind, ref_id, to_email, to_user_id, to_identity_id, subject, body, path)
             values ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
        )
        .bind(org_id)
        .bind(msg.kind)
        .bind(msg.ref_id)
        .bind(&email)
        .bind(user_id)
        .bind(identity_id)
        .bind(&msg.subject)
        .bind(&msg.body)
        .bind(&msg.path)
        .execute(pool)
        .await?;
        n += 1;
    }
    Ok(n)
}

/// The oldest pending notifications, for the sender.
pub async fn pending(pool: &PgPool, limit: i64) -> sqlx::Result<Vec<Notification>> {
    let sql = format!("{SELECT} where n.status = 'pending' order by n.created_at limit $1");
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(limit)
        .fetch_all(pool)
        .await?;
    Ok(rows.iter().map(from_row).collect())
}

pub async fn mark_sent(pool: &PgPool, id: Uuid) -> sqlx::Result<()> {
    sqlx::query(
        "update notification set status = 'sent', sent_at = now(), attempts = attempts + 1, error = null where id = $1",
    )
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

/// Records a failed attempt; after `max_attempts` the row is given up on.
pub async fn mark_failed(
    pool: &PgPool,
    id: Uuid,
    error: &str,
    max_attempts: i32,
) -> sqlx::Result<()> {
    sqlx::query(
        "update notification set attempts = attempts + 1, error = $2,
                status = case when attempts + 1 >= $3 then 'failed' else 'pending' end
          where id = $1",
    )
    .bind(id)
    .bind(error)
    .bind(max_attempts)
    .execute(pool)
    .await?;
    Ok(())
}

/// Marks every pending row skipped: no mail is configured.
pub async fn skip_pending(pool: &PgPool, why: &str) -> sqlx::Result<u64> {
    let n = sqlx::query(
        "update notification set status = 'skipped', error = $1 where status = 'pending'",
    )
    .bind(why)
    .execute(pool)
    .await?
    .rows_affected();
    Ok(n)
}

/// The most recent notifications, for the admin console.
pub async fn recent(pool: &PgPool, org_id: Uuid, limit: i64) -> sqlx::Result<Vec<Notification>> {
    let sql = format!("{SELECT} where n.org_id = $1 order by n.created_at desc limit $2");
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(org_id)
        .bind(limit)
        .fetch_all(pool)
        .await?;
    Ok(rows.iter().map(from_row).collect())
}

fn plural(n: i64, one: &str, many: &str) -> String {
    if n == 1 {
        format!("{n} {one}")
    } else {
        format!("{n} {many}")
    }
}

/// A campaign has opened: each reviewer hears how many items wait on
/// them, admins about the items nobody can review.
pub async fn campaign_opened(pool: &PgPool, campaign_id: Uuid) -> sqlx::Result<usize> {
    let c = sqlx::query("select c.org_id, c.name, c.due_at from review_campaign c where c.id = $1")
        .bind(campaign_id)
        .fetch_optional(pool)
        .await?;
    let Some(c) = c else { return Ok(0) };
    let org_id: Uuid = c.get("org_id");
    let name: String = c.get("name");
    let due: Option<OffsetDateTime> = c.get("due_at");
    let due_line = due
        .and_then(|d| {
            d.format(&time::format_description::well_known::Rfc2822)
                .ok()
        })
        .map(|d| format!(" Decisions are wanted by {d}."))
        .unwrap_or_default();
    let rows = sqlx::query(
        "select reviewer_id, count(*) as n from review_item
          where campaign_id = $1 and decision = 'pending' group by reviewer_id",
    )
    .bind(campaign_id)
    .fetch_all(pool)
    .await?;
    let mut sent = 0;
    for r in rows {
        let reviewer: Option<Uuid> = r.get("reviewer_id");
        let n: i64 = r.get("n");
        let (to, body, path) = match reviewer {
            Some(id) => (
                Recipient::Person(id),
                format!(
                    "The access review \"{name}\" has opened. {} on you: for each, say whether the person should keep the access or lose it.{due_line}",
                    plural(n, "grant waits", "grants wait")
                ),
                "/workflows/reviews".to_string(),
            ),
            None => (
                Recipient::Admins,
                format!(
                    "The access review \"{name}\" has opened with {} nobody is set to review: the holder has no manager, or nothing owns the thing. Admins decide those.{due_line}",
                    plural(n, "grant", "grants")
                ),
                format!("/workflows/reviews/{campaign_id}?reviewer=none"),
            ),
        };
        sent += enqueue(
            pool,
            org_id,
            to,
            &Message {
                kind: "review_assigned",
                ref_id: Some(campaign_id),
                subject: format!("Access review: {name}"),
                body,
                path: Some(path),
            },
        )
        .await?;
    }
    Ok(sent)
}

/// A request was made: each pending approver hears, or admins when it is
/// theirs to decide.
pub async fn request_opened(pool: &PgPool, request_id: Uuid) -> sqlx::Result<usize> {
    let q = sqlx::query(
        "select q.org_id, q.justification, p.display_name as person, e.display_name as entitlement,
                e.purpose::text as purpose, r.display_name as resource, s.name as system, u.display_name as requester
           from access_request q join identity p on p.id = q.identity_id
           join entitlement e on e.id = q.entitlement_id join resource r on r.id = e.resource_id
           join system s on s.id = r.system_id join app_user u on u.id = q.requested_by
          where q.id = $1",
    )
    .bind(request_id)
    .fetch_optional(pool)
    .await?;
    let Some(q) = q else { return Ok(0) };
    let org_id: Uuid = q.get("org_id");
    let what = describe(
        q.get::<String, _>("purpose").as_str(),
        q.get("entitlement"),
        q.get("resource"),
        q.get("system"),
    );
    let person: String = q.get("person");
    let requester: String = q.get("requester");
    let why: String = q.get("justification");
    let rows = sqlx::query(
        "select approver_id, role from request_approval where request_id = $1 and decision = 'pending'",
    )
    .bind(request_id)
    .fetch_all(pool)
    .await?;
    let mut sent = 0;
    for r in rows {
        let approver: Option<Uuid> = r.get("approver_id");
        let role: String = r.get("role");
        let as_what = match role.as_str() {
            "manager" => "as their manager",
            "owner" => "as an owner of what is asked for",
            _ => "as an admin, since nobody else is set to",
        };
        let to = match approver {
            Some(id) => Recipient::Person(id),
            None => Recipient::Admins,
        };
        sent += enqueue(
            pool,
            org_id,
            to,
            &Message {
                kind: "request_awaiting",
                ref_id: Some(request_id),
                subject: format!("Access request for {person}: {what}"),
                body: format!(
                    "{requester} asks that {person} be given {what}. Their reason: \"{why}\". Your approval is needed {as_what}."
                ),
                path: Some(format!("/workflows/requests/{request_id}")),
            },
        )
        .await?;
    }
    Ok(sent)
}

/// A request was settled or fulfilled: the requester hears.
pub async fn request_settled(pool: &PgPool, request_id: Uuid) -> sqlx::Result<usize> {
    let q = sqlx::query(
        "select q.org_id, q.status::text as status, q.requested_by, q.fulfilment, p.display_name as person,
                e.display_name as entitlement, e.purpose::text as purpose, r.display_name as resource, s.name as system,
                (select string_agg(coalesce(v.display_name, 'an admin') || case when ap.note is not null then ' (\"' || ap.note || '\")' else '' end, ', ')
                   from request_approval ap left join identity v on v.id = ap.approver_id
                  where ap.request_id = q.id and ap.decision = 'denied') as denied_by
           from access_request q join identity p on p.id = q.identity_id
           join entitlement e on e.id = q.entitlement_id join resource r on r.id = e.resource_id
           join system s on s.id = r.system_id
          where q.id = $1",
    )
    .bind(request_id)
    .fetch_optional(pool)
    .await?;
    let Some(q) = q else { return Ok(0) };
    let org_id: Uuid = q.get("org_id");
    let status: String = q.get("status");
    let person: String = q.get("person");
    let what = describe(
        q.get::<String, _>("purpose").as_str(),
        q.get("entitlement"),
        q.get("resource"),
        q.get("system"),
    );
    let (subject, body) = match status.as_str() {
        "approved" => (
            format!("Approved: {what} for {person}"),
            format!(
                "Everyone asked has approved {what} for {person}. It is granted next: by whomay where the source allows, otherwise by hand."
            ),
        ),
        "denied" => (
            format!("Denied: {what} for {person}"),
            format!(
                "The request for {what} for {person} was denied by {}.",
                q.get::<Option<String>, _>("denied_by")
                    .unwrap_or_else(|| "an approver".into())
            ),
        ),
        "fulfilled" => (
            format!("Granted: {what} for {person}"),
            format!(
                "{person} now has {what}{}. The next sync of the source confirms it.",
                match q.get::<Option<String>, _>("fulfilment").as_deref() {
                    Some("connector") => ", granted by whomay through the connector",
                    _ => ", recorded as granted by hand",
                }
            ),
        ),
        _ => return Ok(0),
    };
    enqueue(
        pool,
        org_id,
        Recipient::User(q.get("requested_by")),
        &Message {
            kind: "request_decided",
            ref_id: Some(request_id),
            subject,
            body,
            path: Some(format!("/workflows/requests/{request_id}")),
        },
    )
    .await
}

fn describe(purpose: &str, entitlement: String, resource: String, system: String) -> String {
    if purpose == "assignment" {
        format!("membership of {resource} in {system}")
    } else {
        format!("{entitlement} on {resource} in {system}")
    }
}

/// Case items not yet announced: each assignee hears about theirs, the
/// operators about the ones nobody owns. An item carried by an access
/// request is announced by the request instead. Marks them notified.
pub async fn case_items(pool: &PgPool, org_id: Uuid) -> sqlx::Result<usize> {
    let rows = sqlx::query(
        "select li.case_id, li.assignee_id, c.kind, p.display_name as person, count(*) as n,
                array_agg(li.id) as ids, (c.left_at is not null) as gone, c.effective_at::text as day
           from lifecycle_item li join lifecycle_case c on c.id = li.case_id join identity p on p.id = c.identity_id
          where c.org_id = $1 and c.status = 'open' and li.notified_at is null and li.action is null
            and li.request_id is null
          group by li.case_id, li.assignee_id, c.kind, p.display_name, c.left_at, c.effective_at",
    )
    .bind(org_id)
    .fetch_all(pool)
    .await?;
    let mut sent = 0;
    for r in rows {
        let case_id: Uuid = r.get("case_id");
        let assignee: Option<Uuid> = r.get("assignee_id");
        let kind: String = r.get("kind");
        let person: String = r.get("person");
        let n: i64 = r.get("n");
        let ids: Vec<Uuid> = r.get("ids");
        let gone: bool = r.get("gone");
        let day: Option<String> = r.get("day");
        let things = plural(n, "thing", "things");
        let (lead, yours, nobodys) = match kind.as_str() {
            "joiner" => (
                match &day {
                    Some(d) => format!("{person} starts on {d}"),
                    None => format!("{person} is joining"),
                },
                format!(
                    "{things} you answer for are to be set up for them. Do it at the source and record it, or mark it not needed."
                ),
                format!(
                    "{things} that nobody owns are to be set up for them. Operators do those, or mark them not needed."
                ),
            ),
            "suspender" => (
                match &day {
                    Some(d) => format!("{person} is away from {d}"),
                    None => format!("{person} is away"),
                },
                format!(
                    "{things} you answer for are on the checklist. Do each step and record it here."
                ),
                format!("{things} that nobody owns are on the checklist for the operators."),
            ),
            "mover" => (
                format!("{person} is changing role"),
                format!(
                    "{things} you answer for are to change. Record each as done, or keep it on purpose."
                ),
                format!("{things} that nobody owns are to change; operators decide those."),
            ),
            _ => (
                match (gone, &day) {
                    (true, _) => format!("{person} has left"),
                    (false, Some(d)) => format!("{person} is leaving on {d}"),
                    (false, None) => format!("{person} is leaving"),
                },
                format!(
                    "and still holds {things} you answer for. Remove them at the source and record it, or keep them on purpose with a reason. Whomay revokes what it may when an operator asks."
                ),
                format!(
                    "and still holds {things} that nobody owns. Operators decide those: remove them, have whomay revoke what it may, or keep them on purpose."
                ),
            ),
        };
        let subject = match kind.as_str() {
            "joiner" => format!("{lead}: access to set up"),
            "suspender" => format!("{lead}: a checklist for you"),
            "mover" => format!("{lead}: access to change"),
            _ => format!("{lead} and still holds access"),
        };
        let (to, body) = match assignee {
            Some(id) => (Recipient::Person(id), format!("{lead}, {yours}")),
            None => (Recipient::Admins, format!("{lead}, {nobodys}")),
        };
        sent += enqueue(
            pool,
            org_id,
            to,
            &Message {
                kind: "case_assigned",
                ref_id: Some(case_id),
                subject,
                body,
                path: Some(format!("/workflows/cases/{case_id}")),
            },
        )
        .await?;
        sqlx::query("update lifecycle_item set notified_at = now() where id = any($1)")
            .bind(&ids)
            .execute(pool)
            .await?;
    }
    Ok(sent)
}
