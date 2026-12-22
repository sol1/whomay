//! Leaver cases: what somebody who has left still holds, tracked to zero.
//!
//! When the people source stops listing a person, every account they
//! still hold anywhere, and every direct grant on those accounts, becomes
//! an item in one open case for them. Each item is handed to the owner
//! that answers for the thing (the system's default owner for the account
//! itself), or to admins when nobody owns it. An item is cleared when a
//! later sync shows the account or grant gone, whoever removed it; until
//! then whomay can revoke it where the system allows provisioning,
//! somebody can report having done it by hand, or the owner can decide it
//! stays on purpose. A case closes itself once nothing is left, or when an
//! admin closes it with a note.

use serde::{Deserialize, Serialize};
use sqlx::{PgPool, Row};
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::apps::{self, AppRef};
use crate::org::{PersonRef, person_ref_from};
use crate::queries::{EntitlementSummary, ResourceSummary, SystemRef};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ItemKind {
    /// The account itself still exists.
    Account,
    /// A direct grant the account still holds.
    Grant,
}

impl ItemKind {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "account" => Some(ItemKind::Account),
            "grant" => Some(ItemKind::Grant),
            _ => None,
        }
    }
}

/// What somebody did about an item. Clearing is observed, not declared.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ItemAction {
    /// Whomay asked the connector to take it away.
    Revoked,
    /// Somebody removed it by hand; the next sync confirms.
    Manual,
    /// It stays on purpose (a shared mailbox kept for handover, say).
    Kept,
}

impl ItemAction {
    pub fn as_str(self) -> &'static str {
        match self {
            ItemAction::Revoked => "revoked",
            ItemAction::Manual => "manual",
            ItemAction::Kept => "kept",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "revoked" => Some(ItemAction::Revoked),
            "manual" => Some(ItemAction::Manual),
            "kept" => Some(ItemAction::Kept),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct LeaverCase {
    pub id: Uuid,
    pub person: PersonRef,
    /// `open` or `closed`.
    pub status: String,
    /// When the people source stopped listing them.
    #[serde(with = "time::serde::rfc3339::option")]
    pub left_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339")]
    pub opened_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub closed_at: Option<OffsetDateTime>,
    /// Who closed it; none means whomay did, because nothing was left.
    pub closed_by: Option<String>,
    pub close_note: Option<String>,
    pub items: i64,
    /// Items a sync has shown gone.
    pub cleared: i64,
    /// Items kept on purpose.
    pub kept: i64,
    /// Items revoked or done by hand, not yet confirmed by a sync.
    pub waiting: i64,
    /// Items nobody has acted on yet.
    pub open: i64,
    /// Systems the leaver still has something in.
    pub systems: Vec<String>,
}

/// Whether an item is still current in the target system.
const ITEM_HELD: &str =
    "case when li.kind = 'grant' then upper_inf(g.validity) else upper_inf(a.validity) end";

const CASE_SELECT: &str = "
    select c.id, c.status::text as status, c.left_at, c.opened_at, c.closed_at, c.close_note,
           u.username as closed_by,
           p.id as p_id, p.display_name as p_display_name, p.primary_email as p_primary_email,
           p.title as p_title, p.status::text as p_status,
           (select count(*) from leaver_item li where li.case_id = c.id) as items,
           (select count(*) from leaver_item li join account a on a.id = li.account_id
              left join access_grant g on g.id = li.grant_id
             where li.case_id = c.id and not (case when li.kind = 'grant' then upper_inf(g.validity) else upper_inf(a.validity) end)) as cleared,
           (select count(*) from leaver_item li join account a on a.id = li.account_id
              left join access_grant g on g.id = li.grant_id
             where li.case_id = c.id and li.action = 'kept'
               and (case when li.kind = 'grant' then upper_inf(g.validity) else upper_inf(a.validity) end)) as kept,
           (select count(*) from leaver_item li join account a on a.id = li.account_id
              left join access_grant g on g.id = li.grant_id
             where li.case_id = c.id and li.action in ('revoked', 'manual')
               and (case when li.kind = 'grant' then upper_inf(g.validity) else upper_inf(a.validity) end)) as waiting,
           (select count(*) from leaver_item li join account a on a.id = li.account_id
              left join access_grant g on g.id = li.grant_id
             where li.case_id = c.id and li.action is null
               and (case when li.kind = 'grant' then upper_inf(g.validity) else upper_inf(a.validity) end)) as open_items,
           coalesce((select array_agg(distinct s.name order by s.name) from leaver_item li
                       join account a on a.id = li.account_id join system s on s.id = a.system_id
                       left join access_grant g on g.id = li.grant_id
                      where li.case_id = c.id
                        and (case when li.kind = 'grant' then upper_inf(g.validity) else upper_inf(a.validity) end)),
                    '{}'::text[]) as systems
      from leaver_case c
      join identity p on p.id = c.identity_id
      left join app_user u on u.id = c.closed_by
";

fn case_from(r: &sqlx::postgres::PgRow) -> LeaverCase {
    LeaverCase {
        id: r.get("id"),
        person: person_ref_from(r, "p_"),
        status: r.get("status"),
        left_at: r.get("left_at"),
        opened_at: r.get("opened_at"),
        closed_at: r.get("closed_at"),
        closed_by: r.get("closed_by"),
        close_note: r.get("close_note"),
        items: r.get("items"),
        cleared: r.get("cleared"),
        kept: r.get("kept"),
        waiting: r.get("waiting"),
        open: r.get("open_items"),
        systems: r.get("systems"),
    }
}

/// Cases, open first and newest first. `status` narrows to `open` or
/// `closed`.
pub async fn list_cases(
    pool: &PgPool,
    org_id: Uuid,
    status: Option<&str>,
) -> sqlx::Result<Vec<LeaverCase>> {
    let sql = format!(
        "{CASE_SELECT} where c.org_id = $1 and ($2::text is null or c.status::text = $2)
         order by (c.status = 'open') desc, c.opened_at desc"
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(org_id)
        .bind(status)
        .fetch_all(pool)
        .await?;
    Ok(rows.iter().map(case_from).collect())
}

pub async fn case(pool: &PgPool, id: Uuid) -> sqlx::Result<Option<LeaverCase>> {
    let sql = format!("{CASE_SELECT} where c.id = $1");
    let row = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(id)
        .fetch_optional(pool)
        .await?;
    Ok(row.as_ref().map(case_from))
}

/// The person's open case, else their most recent one.
pub async fn case_for_person(pool: &PgPool, identity_id: Uuid) -> sqlx::Result<Option<LeaverCase>> {
    let sql = format!(
        "{CASE_SELECT} where c.identity_id = $1 order by (c.status = 'open') desc, c.opened_at desc limit 1"
    );
    let row = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(identity_id)
        .fetch_optional(pool)
        .await?;
    Ok(row.as_ref().map(case_from))
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct LeaverItem {
    pub id: Uuid,
    pub case_id: Uuid,
    /// The leaver.
    pub person: PersonRef,
    pub kind: ItemKind,
    pub account_id: Uuid,
    pub account_name: String,
    /// `regular`, `privileged` or `service`.
    pub account_classification: Option<String>,
    /// The account's email or login.
    pub account_identifier: Option<String>,
    pub system: SystemRef,
    /// The apps this leads to, when any is defined over it: the source's
    /// for an account, the entitlement's (through groups) for a grant.
    pub apps: Vec<AppRef>,
    pub grant_id: Option<Uuid>,
    /// For grant items: what is held.
    pub entitlement: Option<EntitlementSummary>,
    /// When the account or grant was first seen.
    #[serde(with = "time::serde::rfc3339")]
    pub since: OffsetDateTime,
    /// Who answers for it; none means admins.
    pub assignee: Option<PersonRef>,
    pub action: Option<ItemAction>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub acted_at: Option<OffsetDateTime>,
    pub acted_by: Option<String>,
    pub note: Option<String>,
    /// The last failed revoke.
    pub error: Option<String>,
    /// A sync has shown it gone.
    pub cleared: bool,
    #[serde(with = "time::serde::rfc3339::option")]
    pub cleared_at: Option<OffsetDateTime>,
    /// Whomay may revoke this itself: a grant in a system with
    /// provisioning on.
    pub provisionable: bool,
}

static ITEM_SELECT: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    ITEM_SELECT_TEMPLATE
        .replace("{SOURCE_APPS}", &apps::apps_from_source("a.system_id"))
        .replace("{ENTITLEMENT_APPS}", &apps::apps_from_entitlement("e.id"))
});

const ITEM_SELECT_TEMPLATE: &str = "
    select li.id, li.case_id, li.kind, li.account_id, li.grant_id, li.action, li.acted_at, li.note, li.error,
           a.display_name as account_name, a.classification as account_classification,
           coalesce(nullif(a.attrs->>'primary_email', ''), nullif(a.attrs->>'login', '')) as account_identifier,
           s.slug as system_slug, s.name as system_name,
           (s.provisioning and li.kind = 'grant') as provisionable,
           u.username as acted_by,
           case when li.kind = 'grant' then lower(g.validity) else lower(a.validity) end as since,
           not (case when li.kind = 'grant' then upper_inf(g.validity) else upper_inf(a.validity) end) as cleared,
           case when li.kind = 'grant' then upper(g.validity) else upper(a.validity) end as cleared_at,
           p.id as p_id, p.display_name as p_display_name, p.primary_email as p_primary_email,
           p.title as p_title, p.status::text as p_status,
           v.id as v_id, v.display_name as v_display_name, v.primary_email as v_primary_email,
           v.title as v_title, v.status::text as v_status,
           e.id as entitlement_id, e.external_id as entitlement_external_id, e.slug as entitlement_slug, e.display_name as entitlement_name,
           e.purpose::text as purpose,
           r.id as resource_id, rt.slug as resource_type, rt.traits as resource_traits,
           r.external_id as resource_external_id, r.display_name as resource_name,
           case when li.kind = 'account' then {SOURCE_APPS} else {ENTITLEMENT_APPS} end as apps
      from leaver_item li
      join leaver_case c on c.id = li.case_id
      join identity p on p.id = c.identity_id
      join account a on a.id = li.account_id
      join system s on s.id = a.system_id
      left join access_grant g on g.id = li.grant_id
      left join entitlement e on e.id = g.entitlement_id
      left join resource r on r.id = e.resource_id
      left join resource_type rt on rt.id = r.resource_type_id
      left join identity v on v.id = li.assignee_id
      left join app_user u on u.id = li.acted_by
";

fn item_from(r: &sqlx::postgres::PgRow) -> LeaverItem {
    let kind = ItemKind::parse(r.get::<String, _>("kind").as_str()).unwrap_or(ItemKind::Account);
    LeaverItem {
        id: r.get("id"),
        case_id: r.get("case_id"),
        person: person_ref_from(r, "p_"),
        kind,
        account_id: r.get("account_id"),
        account_name: r.get("account_name"),
        account_classification: r.get("account_classification"),
        account_identifier: r.get("account_identifier"),
        system: SystemRef {
            slug: r.get("system_slug"),
            name: r.get("system_name"),
        },
        apps: apps::apps_from_json(r.get("apps")),
        grant_id: r.get("grant_id"),
        entitlement: r
            .get::<Option<Uuid>, _>("entitlement_id")
            .map(|id| EntitlementSummary {
                id,
                external_id: r.get("entitlement_external_id"),
                slug: r.get("entitlement_slug"),
                display_name: r.get("entitlement_name"),
                purpose: r.get("purpose"),
                resource: ResourceSummary {
                    id: r.get("resource_id"),
                    resource_type: r.get("resource_type"),
                    traits: r.get("resource_traits"),
                    external_id: r.get("resource_external_id"),
                    display_name: r.get("resource_name"),
                },
            }),
        since: r.get("since"),
        assignee: r
            .get::<Option<Uuid>, _>("v_id")
            .map(|_| person_ref_from(r, "v_")),
        action: r
            .get::<Option<String>, _>("action")
            .as_deref()
            .and_then(ItemAction::parse),
        acted_at: r.get("acted_at"),
        acted_by: r.get("acted_by"),
        note: r.get("note"),
        error: r.get("error"),
        cleared: r.get("cleared"),
        cleared_at: r.get("cleared_at"),
        provisionable: r.get("provisionable"),
    }
}

/// Order: by system, then the account before its grants, then by what.
/// Network items first (ADR-0019): quickest to cut, most consequential.
const ITEM_ORDER: &str = "coalesce(rt.traits @> array['network'], false) desc, s.name, a.display_name, (li.kind = 'grant'), r.display_name, e.display_name";

/// Every item of a case.
pub async fn case_items(pool: &PgPool, case_id: Uuid) -> sqlx::Result<Vec<LeaverItem>> {
    let sql = format!(
        "{} where li.case_id = $1 order by {ITEM_ORDER}",
        *ITEM_SELECT
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(case_id)
        .fetch_all(pool)
        .await?;
    Ok(rows.iter().map(item_from).collect())
}

pub async fn item(pool: &PgPool, id: Uuid) -> sqlx::Result<Option<LeaverItem>> {
    let sql = format!("{} where li.id = $1", *ITEM_SELECT);
    let row = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(id)
        .fetch_optional(pool)
        .await?;
    Ok(row.as_ref().map(item_from))
}

/// Items in open cases that still need somebody: not acted on and still
/// held. `assignee` picks one person's, or with `None` the unassigned
/// ones, which admins handle.
pub async fn open_items(
    pool: &PgPool,
    org_id: Uuid,
    assignee: Option<Uuid>,
) -> sqlx::Result<Vec<LeaverItem>> {
    let sql = format!(
        "{} where c.org_id = $1 and c.status = 'open' and li.action is null
           and li.assignee_id is not distinct from $2 and ({ITEM_HELD})
         order by c.opened_at, {ITEM_ORDER}",
        *ITEM_SELECT
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(org_id)
        .bind(assignee)
        .fetch_all(pool)
        .await?;
    Ok(rows.iter().map(item_from).collect())
}

/// How many open items wait on a person.
pub async fn open_count_for(pool: &PgPool, assignee: Uuid) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "select count(*) from leaver_item li join leaver_case c on c.id = li.case_id
           join account a on a.id = li.account_id left join access_grant g on g.id = li.grant_id
          where li.assignee_id = $1 and c.status = 'open' and li.action is null
            and (case when li.kind = 'grant' then upper_inf(g.validity) else upper_inf(a.validity) end)",
    )
    .bind(assignee)
    .fetch_one(pool)
    .await
}

/// Records what was done about an item of an open case. With
/// `only_assignee`, only an item assigned to that person changes. Returns
/// whether it did.
pub async fn act(
    pool: &PgPool,
    item_id: Uuid,
    action: ItemAction,
    note: Option<&str>,
    by: Uuid,
    only_assignee: Option<Uuid>,
) -> sqlx::Result<bool> {
    let n = sqlx::query(
        "update leaver_item li set action = $2, acted_at = now(), acted_by = $3,
                note = coalesce($4, li.note), error = null
           from leaver_case c
          where li.id = $1 and c.id = li.case_id and c.status = 'open'
            and ($5::uuid is null or li.assignee_id = $5)",
    )
    .bind(item_id)
    .bind(action.as_str())
    .bind(by)
    .bind(note)
    .bind(only_assignee)
    .execute(pool)
    .await?
    .rows_affected();
    Ok(n > 0)
}

/// Records that a revoke failed; the item stays open.
pub async fn record_error(pool: &PgPool, item_id: Uuid, error: &str) -> sqlx::Result<()> {
    sqlx::query("update leaver_item set error = $2 where id = $1")
        .bind(item_id)
        .bind(error)
        .execute(pool)
        .await?;
    Ok(())
}

/// Closes an open case by hand, whatever is left in it.
pub async fn close_case(
    pool: &PgPool,
    id: Uuid,
    by: Uuid,
    note: Option<&str>,
) -> sqlx::Result<bool> {
    let n = sqlx::query(
        "update leaver_case set status = 'closed', closed_at = now(), closed_by = $2, close_note = $3
          where id = $1 and status = 'open'",
    )
    .bind(id)
    .bind(by)
    .bind(note)
    .execute(pool)
    .await?
    .rows_affected();
    Ok(n > 0)
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReconcileReport {
    pub cases_opened: usize,
    pub items_added: usize,
    pub cases_closed: usize,
}

/// The owner that answers for a grant's entitlement: its own, else its
/// resource's, else its system's; never the leaver. Expects aliases `e`,
/// `r`, `s` for the entitlement, resource and system, and `c` for the
/// case.
const GRANT_ASSIGNEE: &str = "(
    select o.identity_id from owner o
     where upper_inf(o.validity) and o.identity_id <> c.identity_id
       and ((o.subject_kind = 'entitlement' and o.subject_id = e.id)
         or (o.subject_kind = 'resource' and o.subject_id = r.id
             and not exists (select 1 from owner o2 where o2.subject_kind = 'entitlement' and o2.subject_id = e.id
                               and o2.identity_id <> c.identity_id and upper_inf(o2.validity)))
         or (o.subject_kind = 'system' and o.subject_id = s.id
             and not exists (select 1 from owner o2 where o2.subject_kind = 'entitlement' and o2.subject_id = e.id
                               and o2.identity_id <> c.identity_id and upper_inf(o2.validity))
             and not exists (select 1 from owner o3 where o3.subject_kind = 'resource' and o3.subject_id = r.id
                               and o3.identity_id <> c.identity_id and upper_inf(o3.validity))))
     order by (select display_name from identity where id = o.identity_id) limit 1)";

/// Brings cases in line with what the syncs show: opens one for each
/// leaver who still holds something not yet tracked, adds items for
/// anything new, and closes cases with nothing left or whose person is
/// back. Run after every correlation.
pub async fn reconcile(pool: &PgPool, org_id: Uuid) -> sqlx::Result<ReconcileReport> {
    let mut report = ReconcileReport::default();
    let mut tx = pool.begin().await?;

    // People the source lists again.
    report.cases_closed += sqlx::query(
        "update leaver_case c set status = 'closed', closed_at = now(), close_note = 'back in the people source'
           from identity i
          where c.org_id = $1 and c.status = 'open' and i.id = c.identity_id and i.status <> 'deprovisioned'",
    )
    .bind(org_id)
    .execute(&mut *tx)
    .await?
    .rows_affected() as usize;

    // A leaver with an account or direct grant no case of theirs has ever
    // listed gets a case. Things kept on purpose in an earlier case do not
    // reopen one.
    report.cases_opened = sqlx::query(
        "insert into leaver_case (org_id, identity_id, left_at)
         select i.org_id, i.id, (select upper(sa.validity) from account sa where sa.id = i.source_account_id)
           from identity i
          where i.org_id = $1 and upper_inf(i.validity) and i.status = 'deprovisioned' and i.merged_into is null
            and not exists (select 1 from leaver_case c where c.identity_id = i.id and c.status = 'open')
            and (exists (select 1 from account a
                          where a.identity_id = i.id and upper_inf(a.validity)
                            and not exists (select 1 from leaver_item li join leaver_case c on c.id = li.case_id
                                             where c.identity_id = i.id and li.kind = 'account' and li.account_id = a.id))
                 or exists (select 1 from access_grant g
                              join account a on a.id = g.principal_id and g.principal_kind = 'account'
                             where a.identity_id = i.id and upper_inf(a.validity) and upper_inf(g.validity)
                               and g.status = 'observed'
                               and not exists (select 1 from leaver_item li join leaver_case c on c.id = li.case_id
                                                where c.identity_id = i.id and li.kind = 'grant' and li.grant_id = g.id)))",
    )
    .bind(org_id)
    .execute(&mut *tx)
    .await?
    .rows_affected() as usize;

    // Account items: every current account, handed to the system's
    // default owner.
    report.items_added += sqlx::query(
        "insert into leaver_item (case_id, kind, account_id, assignee_id)
         select c.id, 'account', a.id,
                (select o.identity_id from owner o
                  where o.subject_kind = 'system' and o.subject_id = a.system_id and upper_inf(o.validity)
                    and o.identity_id <> c.identity_id
                  order by (select display_name from identity where id = o.identity_id) limit 1)
           from leaver_case c
           join account a on a.identity_id = c.identity_id and upper_inf(a.validity)
          where c.org_id = $1 and c.status = 'open'
            and not exists (select 1 from leaver_item li where li.case_id = c.id and li.kind = 'account' and li.account_id = a.id)
            and not exists (select 1 from leaver_item li join leaver_case c2 on c2.id = li.case_id
                             where c2.identity_id = c.identity_id and li.kind = 'account' and li.account_id = a.id
                               and li.action = 'kept')",
    )
    .bind(org_id)
    .execute(&mut *tx)
    .await?
    .rows_affected() as usize;

    // Grant items: every current direct grant on those accounts, handed
    // to whoever answers for the entitlement.
    let sql = format!(
        "insert into leaver_item (case_id, kind, account_id, grant_id, assignee_id)
         select c.id, 'grant', a.id, g.id, {GRANT_ASSIGNEE}
           from leaver_case c
           join account a on a.identity_id = c.identity_id and upper_inf(a.validity)
           join access_grant g on g.principal_kind = 'account' and g.principal_id = a.id
                               and upper_inf(g.validity) and g.status = 'observed'
           join entitlement e on e.id = g.entitlement_id
           join resource r on r.id = e.resource_id
           join system s on s.id = r.system_id
          where c.org_id = $1 and c.status = 'open'
            and not exists (select 1 from leaver_item li where li.case_id = c.id and li.kind = 'grant' and li.grant_id = g.id)
            and not exists (select 1 from leaver_item li join leaver_case c2 on c2.id = li.case_id
                             where c2.identity_id = c.identity_id and li.kind = 'grant' and li.grant_id = g.id
                               and li.action = 'kept')"
    );
    report.items_added += sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(org_id)
        .execute(&mut *tx)
        .await?
        .rows_affected() as usize;

    // Nothing left: everything cleared or kept on purpose.
    report.cases_closed += sqlx::query(
        "update leaver_case c set status = 'closed', closed_at = now(), close_note = 'nothing left'
          where c.org_id = $1 and c.status = 'open'
            and not exists (select 1 from leaver_item li
                              join account a on a.id = li.account_id
                              left join access_grant g on g.id = li.grant_id
                             where li.case_id = c.id and li.action is distinct from 'kept'
                               and (case when li.kind = 'grant' then upper_inf(g.validity) else upper_inf(a.validity) end))",
    )
    .bind(org_id)
    .execute(&mut *tx)
    .await?
    .rows_affected() as usize;

    tx.commit().await?;
    crate::notify::leaver_items(pool, org_id).await?;
    Ok(report)
}

/// Open cases in the organisation.
pub async fn open_cases(pool: &PgPool, org_id: Uuid) -> sqlx::Result<i64> {
    sqlx::query_scalar("select count(*) from leaver_case where org_id = $1 and status = 'open'")
        .bind(org_id)
        .fetch_one(pool)
        .await
}
