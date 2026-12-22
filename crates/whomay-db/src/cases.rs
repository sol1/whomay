//! Lifecycle cases (ADR-0020): joiner, mover, leaver and suspender, one
//! table. Today only the leaver has an opener. Whomay opens one when the
//! people source stops listing a person who still holds something, and an
//! operator opens one ahead of a last day; when the source later drops the
//! person, that observation attaches to the open case instead of opening a
//! second.
//!
//! Every account the person holds anywhere, and every direct grant on those
//! accounts, is an item handed to the owner that answers for it (the
//! source's default owner for the account itself), or to the operators
//! when nobody owns it. A manual app the operator ticks is a `check` item
//! for the app's owner. An item on an account or grant is cleared when a
//! later sync shows it gone, whoever removed it; a check item only by the
//! person who did the work (ADR-0012, rule 5). Until then whomay can
//! revoke a grant where the source allows provisioning, somebody can report
//! having done it by hand, or the owner can decide it stays on purpose. A
//! case closes itself once nothing is left, or when an operator closes it
//! with a note.

use std::sync::LazyLock;

use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, PgPool, Row};
use time::{Date, OffsetDateTime};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::apps::{self, AppRef, Layer};
use crate::org::{PersonRef, person_ref_from};
use crate::queries::{EntitlementSummary, ResourceSummary, SystemRef};

/// Which lifecycle event a case is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CaseKind {
    Joiner,
    Mover,
    Leaver,
    Suspender,
}

impl CaseKind {
    pub const ALL: [CaseKind; 4] = [
        CaseKind::Joiner,
        CaseKind::Mover,
        CaseKind::Leaver,
        CaseKind::Suspender,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            CaseKind::Joiner => "joiner",
            CaseKind::Mover => "mover",
            CaseKind::Leaver => "leaver",
            CaseKind::Suspender => "suspender",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "joiner" => Some(CaseKind::Joiner),
            "mover" => Some(CaseKind::Mover),
            "leaver" => Some(CaseKind::Leaver),
            "suspender" => Some(CaseKind::Suspender),
            _ => None,
        }
    }
}

/// What is to happen about an item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ItemKind {
    /// A held grant or account goes.
    Remove,
    /// The person is to get this.
    Add,
    /// The account stays but must not work.
    Disable,
    /// A step only a person can confirm.
    Check,
}

impl ItemKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ItemKind::Remove => "remove",
            ItemKind::Add => "add",
            ItemKind::Disable => "disable",
            ItemKind::Check => "check",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "remove" => Some(ItemKind::Remove),
            "add" => Some(ItemKind::Add),
            "disable" => Some(ItemKind::Disable),
            "check" => Some(ItemKind::Check),
            _ => None,
        }
    }
}

/// What an item's evidence is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    /// The account itself.
    Account,
    /// A direct grant the account holds.
    Grant,
    /// A manual app: no source shows it, a person confirms.
    App,
    /// An entitlement to be granted.
    Entitlement,
}

impl Target {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "account" => Some(Target::Account),
            "grant" => Some(Target::Grant),
            "app" => Some(Target::App),
            "entitlement" => Some(Target::Entitlement),
            _ => None,
        }
    }
}

/// What somebody did about an item. Clearing is observed, not declared,
/// except on a manual app, where `manual` is the clearing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ItemAction {
    /// Whomay asked the connector to take it away.
    Revoked,
    /// Somebody did it by hand; the next sync confirms.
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
pub struct Case {
    pub id: Uuid,
    pub kind: CaseKind,
    pub person: PersonRef,
    /// `open` or `closed`.
    pub status: String,
    /// Who opened it; none means whomay did, from an observation.
    pub opened_by: Option<String>,
    /// The last day, start date or first day away, as `YYYY-MM-DD`.
    pub effective_at: Option<String>,
    /// A suspension's planned return, as `YYYY-MM-DD`.
    pub until: Option<String>,
    /// What the opener said.
    pub note: Option<String>,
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
    /// Items a sync has shown gone, or a person has done.
    pub cleared: i64,
    /// Items kept on purpose.
    pub kept: i64,
    /// Items revoked or done by hand, not yet confirmed by a sync.
    pub waiting: i64,
    /// Items nobody has acted on yet.
    pub open: i64,
    /// Sources, and manual apps, the person still has something in.
    pub systems: Vec<String>,
}

/// Whether an item is still current: the grant or account still observed,
/// or the manual step not yet done.
const ITEM_HELD: &str = "case li.target when 'grant' then upper_inf(g.validity) when 'account' then upper_inf(a.validity) else li.action is distinct from 'manual' end";

static CASE_SELECT: LazyLock<String> =
    LazyLock::new(|| CASE_SELECT_TEMPLATE.replace("{HELD}", ITEM_HELD));

const CASE_SELECT_TEMPLATE: &str = "
    select c.id, c.kind, c.status::text as status, c.left_at, c.opened_at, c.closed_at, c.close_note, c.note,
           c.effective_at, c.until,
           u.username as closed_by, ou.username as opened_by,
           p.id as p_id, p.display_name as p_display_name, p.primary_email as p_primary_email,
           p.title as p_title, p.status::text as p_status,
           (select count(*) from lifecycle_item li where li.case_id = c.id) as items,
           (select count(*) from lifecycle_item li left join account a on a.id = li.account_id
              left join access_grant g on g.id = li.grant_id
             where li.case_id = c.id and not ({HELD})) as cleared,
           (select count(*) from lifecycle_item li left join account a on a.id = li.account_id
              left join access_grant g on g.id = li.grant_id
             where li.case_id = c.id and li.action = 'kept' and ({HELD})) as kept,
           (select count(*) from lifecycle_item li left join account a on a.id = li.account_id
              left join access_grant g on g.id = li.grant_id
             where li.case_id = c.id and li.action in ('revoked', 'manual') and ({HELD})) as waiting,
           (select count(*) from lifecycle_item li left join account a on a.id = li.account_id
              left join access_grant g on g.id = li.grant_id
             where li.case_id = c.id and li.action is null and ({HELD})) as open_items,
           coalesce((select array_agg(distinct coalesce(s.name, ap.name) order by coalesce(s.name, ap.name))
                       from lifecycle_item li
                       left join account a on a.id = li.account_id
                       left join system s on s.id = a.system_id
                       left join application ap on ap.id = li.app_id
                       left join access_grant g on g.id = li.grant_id
                      where li.case_id = c.id and ({HELD})),
                    '{}'::text[]) as systems
      from lifecycle_case c
      join identity p on p.id = c.identity_id
      left join app_user u on u.id = c.closed_by
      left join app_user ou on ou.id = c.opened_by
";

fn case_from(r: &sqlx::postgres::PgRow) -> Case {
    Case {
        id: r.get("id"),
        kind: CaseKind::parse(r.get::<String, _>("kind").as_str()).unwrap_or(CaseKind::Leaver),
        person: person_ref_from(r, "p_"),
        status: r.get("status"),
        opened_by: r.get("opened_by"),
        effective_at: r
            .get::<Option<Date>, _>("effective_at")
            .map(|d| d.to_string()),
        until: r.get::<Option<Date>, _>("until").map(|d| d.to_string()),
        note: r.get("note"),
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

/// Cases, open first and newest first. `kind` narrows to one workflow,
/// `status` to `open` or `closed`.
pub async fn list_cases(
    pool: &PgPool,
    org_id: Uuid,
    kind: Option<CaseKind>,
    status: Option<&str>,
) -> sqlx::Result<Vec<Case>> {
    let sql = format!(
        "{select} where c.org_id = $1 and ($2::text is null or c.kind = $2)
           and ($3::text is null or c.status::text = $3)
         order by (c.status = 'open') desc, c.opened_at desc",
        select = *CASE_SELECT
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(org_id)
        .bind(kind.map(CaseKind::as_str))
        .bind(status)
        .fetch_all(pool)
        .await?;
    Ok(rows.iter().map(case_from).collect())
}

pub async fn case(pool: &PgPool, id: Uuid) -> sqlx::Result<Option<Case>> {
    let sql = format!("{select} where c.id = $1", select = *CASE_SELECT);
    let row = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(id)
        .fetch_optional(pool)
        .await?;
    Ok(row.as_ref().map(case_from))
}

/// The person's open case of a kind, else their most recent one.
pub async fn case_for_person(
    pool: &PgPool,
    identity_id: Uuid,
    kind: CaseKind,
) -> sqlx::Result<Option<Case>> {
    let sql = format!(
        "{select} where c.identity_id = $1 and c.kind = $2
         order by (c.status = 'open') desc, c.opened_at desc limit 1",
        select = *CASE_SELECT
    );
    let row = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(identity_id)
        .bind(kind.as_str())
        .fetch_optional(pool)
        .await?;
    Ok(row.as_ref().map(case_from))
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CaseItem {
    pub id: Uuid,
    pub case_id: Uuid,
    /// The workflow the case belongs to.
    pub case_kind: CaseKind,
    /// The person the case is about.
    pub person: PersonRef,
    pub kind: ItemKind,
    pub target: Target,
    pub account_id: Option<Uuid>,
    pub account_name: Option<String>,
    /// `regular`, `privileged` or `service`.
    pub account_classification: Option<String>,
    /// The account's email or login.
    pub account_identifier: Option<String>,
    /// The source the account or grant is in; none on a manual app.
    pub system: Option<SystemRef>,
    /// On a manual app: the app itself.
    pub app: Option<AppRef>,
    /// The apps this leads to, when any is defined over it: the source's
    /// for an account, the entitlement's (through groups) for a grant.
    pub apps: Vec<AppRef>,
    pub grant_id: Option<Uuid>,
    /// For grant items: what is held.
    pub entitlement: Option<EntitlementSummary>,
    /// When the account or grant was first seen; for a manual app, when
    /// the case opened.
    #[serde(with = "time::serde::rfc3339")]
    pub since: OffsetDateTime,
    /// Who answers for it; none means the operators.
    pub assignee: Option<PersonRef>,
    pub action: Option<ItemAction>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub acted_at: Option<OffsetDateTime>,
    pub acted_by: Option<String>,
    pub note: Option<String>,
    /// The last failed revoke.
    pub error: Option<String>,
    /// A sync has shown it gone, or a person has done it.
    pub cleared: bool,
    #[serde(with = "time::serde::rfc3339::option")]
    pub cleared_at: Option<OffsetDateTime>,
    /// Whomay may revoke this itself: a grant in a source with
    /// provisioning on.
    pub provisionable: bool,
}

static ITEM_SELECT: LazyLock<String> = LazyLock::new(|| {
    ITEM_SELECT_TEMPLATE
        .replace("{HELD}", ITEM_HELD)
        .replace("{SOURCE_APPS}", &apps::apps_from_source("a.system_id"))
        .replace("{ENTITLEMENT_APPS}", &apps::apps_from_entitlement("e.id"))
});

const ITEM_SELECT_TEMPLATE: &str = "
    select li.id, li.case_id, c.kind as case_kind, li.kind, li.target, li.account_id, li.grant_id, li.action, li.acted_at, li.note, li.error,
           a.display_name as account_name, a.classification as account_classification,
           coalesce(nullif(a.attrs->>'primary_email', ''), nullif(a.attrs->>'login', '')) as account_identifier,
           s.slug as system_slug, s.name as system_name,
           coalesce(s.provisioning and li.target = 'grant', false) as provisionable,
           u.username as acted_by,
           case li.target when 'grant' then lower(g.validity) when 'account' then lower(a.validity) else c.opened_at end as since,
           not ({HELD}) as cleared,
           case li.target when 'grant' then upper(g.validity) when 'account' then upper(a.validity)
                else case when li.action = 'manual' then li.acted_at end end as cleared_at,
           p.id as p_id, p.display_name as p_display_name, p.primary_email as p_primary_email,
           p.title as p_title, p.status::text as p_status,
           v.id as v_id, v.display_name as v_display_name, v.primary_email as v_primary_email,
           v.title as v_title, v.status::text as v_status,
           e.id as entitlement_id, e.external_id as entitlement_external_id, e.slug as entitlement_slug, e.display_name as entitlement_name,
           e.purpose::text as purpose,
           r.id as resource_id, rt.slug as resource_type, rt.traits as resource_traits,
           r.external_id as resource_external_id, r.display_name as resource_name,
           ap.slug as app_slug, ap.name as app_name,
           case li.target when 'account' then {SOURCE_APPS} when 'grant' then {ENTITLEMENT_APPS} else '[]'::json end as apps
      from lifecycle_item li
      join lifecycle_case c on c.id = li.case_id
      join identity p on p.id = c.identity_id
      left join account a on a.id = li.account_id
      left join system s on s.id = a.system_id
      left join access_grant g on g.id = li.grant_id
      left join entitlement e on e.id = g.entitlement_id
      left join resource r on r.id = e.resource_id
      left join resource_type rt on rt.id = r.resource_type_id
      left join application ap on ap.id = li.app_id
      left join identity v on v.id = li.assignee_id
      left join app_user u on u.id = li.acted_by
";

fn item_from(r: &sqlx::postgres::PgRow) -> CaseItem {
    let kind = ItemKind::parse(r.get::<String, _>("kind").as_str()).unwrap_or(ItemKind::Remove);
    let target = Target::parse(r.get::<String, _>("target").as_str()).unwrap_or(Target::Account);
    let system_slug: Option<String> = r.get("system_slug");
    CaseItem {
        id: r.get("id"),
        case_id: r.get("case_id"),
        case_kind: CaseKind::parse(r.get::<String, _>("case_kind").as_str())
            .unwrap_or(CaseKind::Leaver),
        person: person_ref_from(r, "p_"),
        kind,
        target,
        account_id: r.get("account_id"),
        account_name: r.get("account_name"),
        account_classification: r.get("account_classification"),
        account_identifier: r.get("account_identifier"),
        system: system_slug.map(|slug| SystemRef {
            slug,
            name: r.get("system_name"),
        }),
        app: r.get::<Option<String>, _>("app_slug").map(|slug| AppRef {
            slug,
            name: r.get("app_name"),
            layer: Layer::Login,
        }),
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

/// Order: network items first (ADR-0019: quickest to cut, most
/// consequential), then by source, the account before its grants, then by
/// what; manual apps last.
const ITEM_ORDER: &str = "coalesce(rt.traits @> array['network'], false) desc, (li.target = 'app'), s.name, a.display_name, (li.target = 'grant'), r.display_name, e.display_name, ap.name";

/// Every item of a case.
pub async fn case_items(pool: &PgPool, case_id: Uuid) -> sqlx::Result<Vec<CaseItem>> {
    let sql = format!(
        "{select} where li.case_id = $1 order by {ITEM_ORDER}",
        select = *ITEM_SELECT
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(case_id)
        .fetch_all(pool)
        .await?;
    Ok(rows.iter().map(item_from).collect())
}

pub async fn item(pool: &PgPool, id: Uuid) -> sqlx::Result<Option<CaseItem>> {
    let sql = format!("{select} where li.id = $1", select = *ITEM_SELECT);
    let row = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(id)
        .fetch_optional(pool)
        .await?;
    Ok(row.as_ref().map(item_from))
}

/// Items in open cases that still need somebody: not acted on and still
/// held. `assignee` picks one person's, or with `None` the unassigned
/// ones, which the operators handle.
pub async fn open_items(
    pool: &PgPool,
    org_id: Uuid,
    assignee: Option<Uuid>,
) -> sqlx::Result<Vec<CaseItem>> {
    let sql = format!(
        "{select} where c.org_id = $1 and c.status = 'open' and li.action is null
           and li.assignee_id is not distinct from $2 and ({ITEM_HELD})
         order by c.opened_at, {ITEM_ORDER}",
        select = *ITEM_SELECT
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
    let sql = format!(
        "select count(*) from lifecycle_item li join lifecycle_case c on c.id = li.case_id
           left join account a on a.id = li.account_id left join access_grant g on g.id = li.grant_id
          where li.assignee_id = $1 and c.status = 'open' and li.action is null and ({ITEM_HELD})"
    );
    sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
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
        "update lifecycle_item li set action = $2, acted_at = now(), acted_by = $3,
                note = coalesce($4, li.note), error = null
           from lifecycle_case c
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
    sqlx::query("update lifecycle_item set error = $2 where id = $1")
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
        "update lifecycle_case set status = 'closed', closed_at = now(), closed_by = $2, close_note = $3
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

/// What an operator gives to open a case.
#[derive(Debug, Clone)]
pub struct NewCase<'a> {
    pub kind: CaseKind,
    pub identity_id: Uuid,
    /// The last day, start date or first day away.
    pub effective_at: Option<Date>,
    pub note: Option<&'a str>,
    /// Manual apps (no backing) to list as `check` items.
    pub manual_apps: &'a [Uuid],
}

#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    #[error(
        "joiner, mover and suspender cases come in a later release; only leaver cases open today"
    )]
    NotYet,
    #[error("no such person")]
    UnknownPerson,
    #[error("an open {0} case already exists for this person")]
    AlreadyOpen(&'static str),
    #[error(transparent)]
    Db(#[from] sqlx::Error),
}

/// Opens a case by hand and fills it: for a leaver, every account and
/// direct grant the person holds now, plus a `check` item per manual app
/// given. The audit row and the items land in one transaction; the
/// assignees are notified after it.
pub async fn open(
    pool: &PgPool,
    org_id: Uuid,
    new: NewCase<'_>,
    by: Uuid,
    by_name: &str,
) -> Result<Case, OpenError> {
    if new.kind != CaseKind::Leaver {
        return Err(OpenError::NotYet);
    }
    let mut tx = pool.begin().await?;
    let known: bool = sqlx::query_scalar(
        "select exists(select 1 from identity where id = $1 and org_id = $2 and kind = 'person'
                          and upper_inf(validity) and merged_into is null)",
    )
    .bind(new.identity_id)
    .bind(org_id)
    .fetch_one(&mut *tx)
    .await?;
    if !known {
        return Err(OpenError::UnknownPerson);
    }
    let already: bool = sqlx::query_scalar(
        "select exists(select 1 from lifecycle_case where identity_id = $1 and kind = $2 and status = 'open')",
    )
    .bind(new.identity_id)
    .bind(new.kind.as_str())
    .fetch_one(&mut *tx)
    .await?;
    if already {
        return Err(OpenError::AlreadyOpen(new.kind.as_str()));
    }
    let id: Uuid = sqlx::query_scalar(
        "insert into lifecycle_case (org_id, identity_id, kind, opened_by, effective_at, note)
         values ($1, $2, $3, $4, $5, $6) returning id",
    )
    .bind(org_id)
    .bind(new.identity_id)
    .bind(new.kind.as_str())
    .bind(by)
    .bind(new.effective_at)
    .bind(new.note)
    .fetch_one(&mut *tx)
    .await?;
    fill_leaver_items(&mut tx, org_id).await?;
    let mut manual = 0usize;
    for app_id in new.manual_apps {
        manual += sqlx::query(
            "insert into lifecycle_item (case_id, kind, target, app_id, assignee_id)
             select $1, 'check', 'app', ap.id,
                    (select o.identity_id from owner o
                      where o.subject_kind = 'app' and o.subject_id = ap.id and upper_inf(o.validity)
                        and o.identity_id <> $3
                      order by (select display_name from identity where id = o.identity_id) limit 1)
               from application ap
              where ap.id = $2 and ap.org_id = $4
                and not exists (select 1 from application_backing b where b.app_id = ap.id)
             on conflict do nothing",
        )
        .bind(id)
        .bind(app_id)
        .bind(new.identity_id)
        .bind(org_id)
        .execute(&mut *tx)
        .await?
        .rows_affected() as usize;
    }
    crate::audit::record(
        &mut tx,
        org_id,
        crate::audit::Entry {
            actor_kind: "user",
            actor_id: by_name,
            action: "case.opened",
            subject_kind: "case",
            subject_id: Some(id),
            payload: serde_json::json!({
                "kind": new.kind.as_str(),
                "person": new.identity_id,
                "effective_at": new.effective_at.map(|d| d.to_string()),
                "manual_apps": manual,
            }),
        },
    )
    .await?;
    tx.commit().await?;
    crate::notify::case_items(pool, org_id).await?;
    case(pool, id)
        .await?
        .ok_or(OpenError::Db(sqlx::Error::RowNotFound))
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReconcileReport {
    pub cases_opened: usize,
    pub items_added: usize,
    pub cases_closed: usize,
}

/// The owner that answers for a grant's entitlement: its own, else its
/// resource's, else its system's; never the person the case is about.
/// Expects aliases `e`, `r`, `s` for the entitlement, resource and system,
/// and `c` for the case.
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

/// Lists in every open leaver case what its person holds that the case
/// does not list yet: an item per current account, handed to the source's
/// default owner, and one per current direct grant on those accounts,
/// handed to whoever answers for the entitlement. Things kept on purpose
/// in an earlier case of theirs are not listed again.
async fn fill_leaver_items(conn: &mut PgConnection, org_id: Uuid) -> sqlx::Result<usize> {
    let mut added = sqlx::query(
        "insert into lifecycle_item (case_id, kind, target, account_id, assignee_id)
         select c.id, 'remove', 'account', a.id,
                (select o.identity_id from owner o
                  where o.subject_kind = 'system' and o.subject_id = a.system_id and upper_inf(o.validity)
                    and o.identity_id <> c.identity_id
                  order by (select display_name from identity where id = o.identity_id) limit 1)
           from lifecycle_case c
           join account a on a.identity_id = c.identity_id and upper_inf(a.validity)
          where c.org_id = $1 and c.status = 'open' and c.kind = 'leaver'
            and not exists (select 1 from lifecycle_item li where li.case_id = c.id and li.target = 'account' and li.account_id = a.id)
            and not exists (select 1 from lifecycle_item li join lifecycle_case c2 on c2.id = li.case_id
                             where c2.identity_id = c.identity_id and li.target = 'account' and li.account_id = a.id
                               and li.action = 'kept')",
    )
    .bind(org_id)
    .execute(&mut *conn)
    .await?
    .rows_affected() as usize;

    let sql = format!(
        "insert into lifecycle_item (case_id, kind, target, account_id, grant_id, assignee_id)
         select c.id, 'remove', 'grant', a.id, g.id, {GRANT_ASSIGNEE}
           from lifecycle_case c
           join account a on a.identity_id = c.identity_id and upper_inf(a.validity)
           join access_grant g on g.principal_kind = 'account' and g.principal_id = a.id
                               and upper_inf(g.validity) and g.status = 'observed'
           join entitlement e on e.id = g.entitlement_id
           join resource r on r.id = e.resource_id
           join system s on s.id = r.system_id
          where c.org_id = $1 and c.status = 'open' and c.kind = 'leaver'
            and not exists (select 1 from lifecycle_item li where li.case_id = c.id and li.target = 'grant' and li.grant_id = g.id)
            and not exists (select 1 from lifecycle_item li join lifecycle_case c2 on c2.id = li.case_id
                             where c2.identity_id = c.identity_id and li.target = 'grant' and li.grant_id = g.id
                               and li.action = 'kept')"
    );
    added += sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(org_id)
        .execute(&mut *conn)
        .await?
        .rows_affected() as usize;
    Ok(added)
}

/// Brings leaver cases in line with what the syncs show: attaches the
/// source dropping a person to the case an operator opened for them, opens
/// one for each leaver who still holds something not yet tracked, adds
/// items for anything new, and closes cases with nothing left or whose
/// person is back. Run after every correlation.
pub async fn reconcile(pool: &PgPool, org_id: Uuid) -> sqlx::Result<ReconcileReport> {
    let mut report = ReconcileReport::default();
    let mut tx = pool.begin().await?;

    // People the source lists again, after it had dropped them.
    report.cases_closed += sqlx::query(
        "update lifecycle_case c set status = 'closed', closed_at = now(), close_note = 'back in the people source'
           from identity i
          where c.org_id = $1 and c.status = 'open' and c.kind = 'leaver' and c.left_at is not null
            and i.id = c.identity_id and i.status <> 'deprovisioned'",
    )
    .bind(org_id)
    .execute(&mut *tx)
    .await?
    .rows_affected() as usize;

    // The source dropping a person whose case an operator already opened.
    sqlx::query(
        "update lifecycle_case c
            set left_at = coalesce((select upper(sa.validity) from account sa where sa.id = i.source_account_id), now())
           from identity i
          where c.org_id = $1 and c.status = 'open' and c.kind = 'leaver' and c.left_at is null
            and i.id = c.identity_id and i.status = 'deprovisioned'",
    )
    .bind(org_id)
    .execute(&mut *tx)
    .await?;

    // A leaver with an account or direct grant no case of theirs has ever
    // listed gets a case. Things kept on purpose in an earlier case do not
    // reopen one.
    report.cases_opened = sqlx::query(
        "insert into lifecycle_case (org_id, identity_id, kind, left_at)
         select i.org_id, i.id, 'leaver', (select upper(sa.validity) from account sa where sa.id = i.source_account_id)
           from identity i
          where i.org_id = $1 and upper_inf(i.validity) and i.status = 'deprovisioned' and i.merged_into is null
            and not exists (select 1 from lifecycle_case c where c.identity_id = i.id and c.kind = 'leaver' and c.status = 'open')
            and (exists (select 1 from account a
                          where a.identity_id = i.id and upper_inf(a.validity)
                            and not exists (select 1 from lifecycle_item li join lifecycle_case c on c.id = li.case_id
                                             where c.identity_id = i.id and li.target = 'account' and li.account_id = a.id))
                 or exists (select 1 from access_grant g
                              join account a on a.id = g.principal_id and g.principal_kind = 'account'
                             where a.identity_id = i.id and upper_inf(a.validity) and upper_inf(g.validity)
                               and g.status = 'observed'
                               and not exists (select 1 from lifecycle_item li join lifecycle_case c on c.id = li.case_id
                                                where c.identity_id = i.id and li.target = 'grant' and li.grant_id = g.id)))",
    )
    .bind(org_id)
    .execute(&mut *tx)
    .await?
    .rows_affected() as usize;

    report.items_added = fill_leaver_items(&mut tx, org_id).await?;

    // Nothing left: everything cleared or kept on purpose.
    let sql = format!(
        "update lifecycle_case c set status = 'closed', closed_at = now(), close_note = 'nothing left'
          where c.org_id = $1 and c.status = 'open' and c.kind = 'leaver'
            and not exists (select 1 from lifecycle_item li
                              left join account a on a.id = li.account_id
                              left join access_grant g on g.id = li.grant_id
                             where li.case_id = c.id and li.action is distinct from 'kept' and ({ITEM_HELD}))"
    );
    report.cases_closed += sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(org_id)
        .execute(&mut *tx)
        .await?
        .rows_affected() as usize;

    tx.commit().await?;
    crate::notify::case_items(pool, org_id).await?;
    Ok(report)
}

/// Open cases of a kind in the organisation.
pub async fn open_cases(pool: &PgPool, org_id: Uuid, kind: CaseKind) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "select count(*) from lifecycle_case where org_id = $1 and kind = $2 and status = 'open'",
    )
    .bind(org_id)
    .bind(kind.as_str())
    .fetch_one(pool)
    .await
}

/// A person a workflow may be about, with no case yet: whomay's prompt,
/// never a case of its own.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct Prompt {
    pub person: PersonRef,
    /// When the reason arose.
    #[serde(with = "time::serde::rfc3339")]
    pub since: OffsetDateTime,
    /// Why whomay points at them.
    pub why: String,
}

fn prompt_from(r: &sqlx::postgres::PgRow) -> Prompt {
    Prompt {
        person: person_ref_from(r, "p_"),
        since: r.get("since"),
        why: r.get("why"),
    }
}

const PROMPT_COLUMNS: &str =
    "p.id as p_id, p.display_name as p_display_name, p.primary_email as p_primary_email,
           p.title as p_title, p.status::text as p_status";

/// People a kind of case may be about, who have none: for the joiner,
/// people the people source began listing in the last thirty days; for the
/// suspender, people the source marks suspended. Movers and leavers have
/// no prompt yet: title and manager changes are not kept as history, and
/// whomay opens leaver cases itself.
pub async fn prompts(pool: &PgPool, org_id: Uuid, kind: CaseKind) -> sqlx::Result<Vec<Prompt>> {
    let sql = match kind {
        CaseKind::Joiner => format!(
            "select {PROMPT_COLUMNS}, lower(p.validity) as since,
                    'new in ' || coalesce(s.name, 'the people source') as why
               from identity p
               left join system s on s.id = p.source_system_id
              where p.org_id = $1 and p.kind = 'person' and upper_inf(p.validity) and p.merged_into is null
                and p.status = 'active' and lower(p.validity) > now() - interval '30 days'
                and not exists (select 1 from lifecycle_case c where c.identity_id = p.id and c.kind = 'joiner')
              order by lower(p.validity) desc"
        ),
        CaseKind::Suspender => format!(
            "select {PROMPT_COLUMNS}, p.recorded_at as since,
                    'suspended in ' || coalesce(s.name, 'the people source') as why
               from identity p
               left join system s on s.id = p.source_system_id
              where p.org_id = $1 and p.kind = 'person' and upper_inf(p.validity) and p.merged_into is null
                and p.status = 'suspended'
                and not exists (select 1 from lifecycle_case c where c.identity_id = p.id and c.kind = 'suspender' and c.status = 'open')
              order by p.recorded_at desc"
        ),
        CaseKind::Mover | CaseKind::Leaver => return Ok(vec![]),
    };
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(org_id)
        .fetch_all(pool)
        .await?;
    Ok(rows.iter().map(prompt_from).collect())
}

/// The numbers a workflow's tile shows.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct KindSummary {
    pub kind: CaseKind,
    /// Open cases.
    pub open: i64,
    /// People whomay points at who have no case.
    pub prompts: i64,
}

pub async fn summary(pool: &PgPool, org_id: Uuid) -> sqlx::Result<Vec<KindSummary>> {
    let rows = sqlx::query(
        "select kind, count(*) as n from lifecycle_case where org_id = $1 and status = 'open' group by kind",
    )
    .bind(org_id)
    .fetch_all(pool)
    .await?;
    let mut out = Vec::with_capacity(CaseKind::ALL.len());
    for kind in CaseKind::ALL {
        let open = rows
            .iter()
            .find(|r| r.get::<String, _>("kind") == kind.as_str())
            .map(|r| r.get::<i64, _>("n"))
            .unwrap_or(0);
        let prompts = prompts(pool, org_id, kind).await?.len() as i64;
        out.push(KindSummary {
            kind,
            open,
            prompts,
        });
    }
    Ok(out)
}
