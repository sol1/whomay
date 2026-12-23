//! Lifecycle cases (ADR-0020): joiner, mover, leaver and suspender, one
//! table. A case is about a person and a date, holds items per app handed
//! to the people who answer for them, records what was done, and closes on
//! evidence.
//!
//! **Leaver.** Whomay opens one when the people source stops listing a
//! person who still holds something, and an operator opens one ahead of a
//! last day; when the source later drops the person, that observation
//! attaches to the open case instead of opening a second. Every account
//! the person holds anywhere, and every direct grant on those accounts,
//! is a `remove` item handed to the owner that answers for it (the
//! source's default owner for the account itself), or to the operators
//! when nobody owns it. A manual app the operator ticks is a `check` item
//! for the app's owner.
//!
//! **Joiner.** An operator opens one ahead of a start date, for a person
//! the source lists or for one made by hand (correlation adopts them by
//! email when a source lists them), from a copy of what a colleague
//! holds: an `add` item per entitlement, carried by an access request the
//! owners approve; an `add` item per source an app is backed by, cleared
//! when an account appears there; a `check` item per manual app.
//!
//! An item on an account or grant is cleared when a later sync shows it
//! gone (or, for an `add`, present), whoever did it; a check item only by
//! the person who did the work (ADR-0012, rule 5), which also records the
//! person as holding, or no longer holding, the manual app. A case closes
//! itself once nothing is left, or when an operator closes it with a note.

use std::sync::LazyLock;

use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, PgPool, Row};
use time::{Date, OffsetDateTime};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::apps::{self, AppRef, Layer};
use crate::org::{LineSource, PersonRef, person_ref_from};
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
    /// An account: one that exists, or for an `add`, one to exist in a
    /// source.
    Account,
    /// A direct grant the account holds.
    Grant,
    /// A manual app: no source shows it, a person confirms.
    App,
    /// An entitlement to be granted.
    Entitlement,
}

impl Target {
    pub fn as_str(self) -> &'static str {
        match self {
            Target::Account => "account",
            Target::Grant => "grant",
            Target::App => "app",
            Target::Entitlement => "entitlement",
        }
    }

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
    /// It stays on purpose (a shared mailbox kept for handover, say), or
    /// for an `add`, it is not needed.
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
    /// For a joiner or mover: the person whose access was copied.
    pub template: Option<PersonRef>,
    /// For a joiner or mover: the bundle it started from.
    pub bundle: Option<crate::bundles::BundleRef>,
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
    /// Items a sync has shown settled, or a person has done.
    pub cleared: i64,
    /// Items kept on purpose, or not needed.
    pub kept: i64,
    /// Items revoked or done by hand, not yet confirmed by a sync.
    pub waiting: i64,
    /// Items nobody has acted on yet.
    pub open: i64,
    /// Sources, and manual apps, the case has something in.
    pub systems: Vec<String>,
}

/// Whether an item still wants doing. For a `remove`, the account or
/// grant is still observed; for an `add`, the grant or account is not yet;
/// for a manual app, the step is not yet recorded done. Expects aliases
/// `li`, `c` (the case), `a` (the account) and `g` (the grant).
const ITEM_HELD: &str = "case
    when li.kind = 'add' and li.target = 'entitlement' then not exists (
        select 1 from access_grant ag join account aa on aa.id = ag.principal_id and ag.principal_kind = 'account'
         where aa.identity_id = c.identity_id and upper_inf(aa.validity)
           and ag.entitlement_id = li.entitlement_id and ag.status = 'observed' and upper_inf(ag.validity))
    when li.kind = 'add' and li.target = 'account' then not exists (
        select 1 from account aa where aa.identity_id = c.identity_id and aa.system_id = li.system_id and upper_inf(aa.validity))
    when li.kind = 'check' and li.target = 'grant' then li.action is distinct from 'manual' and upper_inf(g.validity)
    when li.kind = 'disable' and li.target = 'account' then li.action is distinct from 'manual' and upper_inf(a.validity)
         and coalesce(a.attrs->>'status', 'enabled') not in ('disabled', 'suspended', 'deleted')
    when li.kind = 'check' and li.target = 'account' then li.action is distinct from 'manual' and upper_inf(a.validity)
         and coalesce(a.attrs->>'status', 'enabled') in ('disabled', 'suspended')
    when li.target = 'grant' then upper_inf(g.validity)
    when li.target = 'account' then upper_inf(a.validity)
    else li.action is distinct from 'manual' end";

static CASE_SELECT: LazyLock<String> =
    LazyLock::new(|| CASE_SELECT_TEMPLATE.replace("{HELD}", ITEM_HELD));

const CASE_SELECT_TEMPLATE: &str = "
    select c.id, c.kind, c.status::text as status, c.left_at, c.opened_at, c.closed_at, c.close_note, c.note,
           c.effective_at, c.until,
           u.username as closed_by, ou.username as opened_by,
           p.id as p_id, p.display_name as p_display_name, p.primary_email as p_primary_email,
           p.title as p_title, p.status::text as p_status,
           t.id as t_id, t.display_name as t_display_name, t.primary_email as t_primary_email,
           t.title as t_title, t.status::text as t_status,
           b.id as b_id, b.slug as b_slug, b.name as b_name,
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
                       left join access_grant g on g.id = li.grant_id
                       left join entitlement e on e.id = coalesce(g.entitlement_id, li.entitlement_id)
                       left join resource r on r.id = e.resource_id
                       left join system s on s.id = coalesce(a.system_id, li.system_id, r.system_id)
                       left join application ap on ap.id = li.app_id
                      where li.case_id = c.id and ({HELD}) and coalesce(s.name, ap.name) is not null),
                    '{}'::text[]) as systems
      from lifecycle_case c
      join identity p on p.id = c.identity_id
      left join identity t on t.id = c.template_identity_id
      left join bundle b on b.id = c.bundle_id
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
        template: r
            .get::<Option<Uuid>, _>("t_id")
            .map(|_| person_ref_from(r, "t_")),
        bundle: r
            .get::<Option<Uuid>, _>("b_id")
            .map(|id| crate::bundles::BundleRef {
                id,
                slug: r.get("b_slug"),
                name: r.get("b_name"),
            }),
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

/// The person's open cases, any kind.
pub async fn open_for_person(pool: &PgPool, identity_id: Uuid) -> sqlx::Result<Vec<Case>> {
    let sql = format!(
        "{select} where c.identity_id = $1 and c.status = 'open' order by c.opened_at desc",
        select = *CASE_SELECT
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(identity_id)
        .fetch_all(pool)
        .await?;
    Ok(rows.iter().map(case_from).collect())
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
    /// The source the account, grant or entitlement is in; none on a
    /// manual app.
    pub system: Option<SystemRef>,
    /// On a manual app: the app itself.
    pub app: Option<AppRef>,
    /// The apps this leads to, when any is defined over it: the source's
    /// for an account, the entitlement's (through groups) for a grant.
    pub apps: Vec<AppRef>,
    pub grant_id: Option<Uuid>,
    /// For grant and entitlement items: what is held or to be granted.
    pub entitlement: Option<EntitlementSummary>,
    /// For an `add` on an entitlement: the access request carrying it.
    pub request_id: Option<Uuid>,
    /// That request's status: `pending`, `approved`, `denied`,
    /// `fulfilled` or `cancelled`.
    pub request_status: Option<String>,
    /// When the account or grant was first seen; for anything else, when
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
    /// A sync has shown it settled, or a person has done it.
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
        .replace(
            "{SOURCE_APPS}",
            &apps::apps_from_source("coalesce(a.system_id, li.system_id)"),
        )
        .replace("{ENTITLEMENT_APPS}", &apps::apps_from_entitlement("e.id"))
});

const ITEM_SELECT_TEMPLATE: &str = "
    select li.id, li.case_id, c.kind as case_kind, li.kind, li.target, li.account_id, li.grant_id, li.action, li.acted_at, li.note, li.error,
           li.request_id, q.status::text as request_status,
           a.display_name as account_name, a.classification as account_classification,
           coalesce(nullif(a.attrs->>'primary_email', ''), nullif(a.attrs->>'login', '')) as account_identifier,
           s.slug as system_slug, s.name as system_name,
           coalesce(s.provisioning and li.target = 'grant', false) as provisionable,
           u.username as acted_by,
           case li.target when 'grant' then lower(g.validity) when 'account' then coalesce(lower(a.validity), c.opened_at) else c.opened_at end as since,
           not ({HELD}) as cleared,
           case when li.kind = 'add' and li.target = 'entitlement' then (
                    select min(lower(ag.validity)) from access_grant ag
                      join account aa on aa.id = ag.principal_id and ag.principal_kind = 'account'
                     where aa.identity_id = c.identity_id and upper_inf(aa.validity)
                       and ag.entitlement_id = li.entitlement_id and ag.status = 'observed' and upper_inf(ag.validity))
                when li.kind = 'add' and li.target = 'account' then (
                    select min(lower(aa.validity)) from account aa
                     where aa.identity_id = c.identity_id and aa.system_id = li.system_id and upper_inf(aa.validity))
                when li.kind in ('check', 'disable') and li.target in ('grant', 'account') then
                    coalesce(case when li.action = 'manual' then li.acted_at end, upper(g.validity), upper(a.validity), a.recorded_at)
                when li.target = 'grant' then upper(g.validity)
                when li.target = 'account' then upper(a.validity)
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
           case when li.target = 'account' then {SOURCE_APPS}
                when li.target in ('grant', 'entitlement') then {ENTITLEMENT_APPS}
                else '[]'::json end as apps
      from lifecycle_item li
      join lifecycle_case c on c.id = li.case_id
      join identity p on p.id = c.identity_id
      left join account a on a.id = li.account_id
      left join access_grant g on g.id = li.grant_id
      left join entitlement e on e.id = coalesce(g.entitlement_id, li.entitlement_id)
      left join resource r on r.id = e.resource_id
      left join resource_type rt on rt.id = r.resource_type_id
      left join system s on s.id = coalesce(a.system_id, li.system_id, r.system_id)
      left join application ap on ap.id = li.app_id
      left join access_request q on q.id = li.request_id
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
        request_id: r.get("request_id"),
        request_status: r.get("request_status"),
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
const ITEM_ORDER: &str = "coalesce(rt.traits @> array['network'], false) desc, (li.target = 'app'), s.name, a.display_name, (li.target in ('grant', 'entitlement')), r.display_name, e.display_name, ap.name";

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
/// ones, which the operators handle. An `add` carried by a request is
/// the request's business until it is approved.
pub async fn open_items(
    pool: &PgPool,
    org_id: Uuid,
    assignee: Option<Uuid>,
) -> sqlx::Result<Vec<CaseItem>> {
    let sql = format!(
        "{select} where c.org_id = $1 and c.status = 'open' and li.action is null
           and li.assignee_id is not distinct from $2 and ({ITEM_HELD})
           and (li.request_id is null or q.status not in ('pending', 'denied', 'cancelled'))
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
           left join access_request q on q.id = li.request_id
          where li.assignee_id = $1 and c.status = 'open' and li.action is null and ({ITEM_HELD})
            and (li.request_id is null or q.status not in ('pending', 'denied', 'cancelled'))"
    );
    sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
        .bind(assignee)
        .fetch_one(pool)
        .await
}

/// Records what was done about an item of an open case. With
/// `only_assignee`, only an item assigned to that person changes. Returns
/// whether it did. Doing a manual app's step by hand records the person
/// as holding the app (a joiner, mover or reinstated suspension) or no
/// longer holding it (a leaver, a suspension).
pub async fn act(
    pool: &PgPool,
    item_id: Uuid,
    action: ItemAction,
    note: Option<&str>,
    by: Uuid,
    only_assignee: Option<Uuid>,
) -> sqlx::Result<bool> {
    let mut tx = pool.begin().await?;
    let row = sqlx::query(
        "update lifecycle_item li set action = $2, acted_at = now(), acted_by = $3,
                note = coalesce($4, li.note), error = null
           from lifecycle_case c
          where li.id = $1 and c.id = li.case_id and c.status = 'open'
            and ($5::uuid is null or li.assignee_id = $5)
        returning c.org_id, c.kind, c.identity_id, li.kind as item_kind, li.target, li.app_id",
    )
    .bind(item_id)
    .bind(action.as_str())
    .bind(by)
    .bind(note)
    .bind(only_assignee)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(row) = row else {
        tx.rollback().await?;
        return Ok(false);
    };
    let target: String = row.get("target");
    if action == ItemAction::Manual && target == "app" {
        let org_id: Uuid = row.get("org_id");
        let identity_id: Uuid = row.get("identity_id");
        let app_id: Uuid = row.get("app_id");
        let item_kind: String = row.get("item_kind");
        if item_kind == "remove" || item_kind == "disable" {
            sqlx::query(
                "update app_holding set validity = tstzrange(lower(validity), now(), '[)')
                  where app_id = $1 and identity_id = $2 and upper_inf(validity)",
            )
            .bind(app_id)
            .bind(identity_id)
            .execute(&mut *tx)
            .await?;
        } else {
            sqlx::query(
                "insert into app_holding (org_id, app_id, identity_id, item_id)
                 select $1, $2, $3, $4
                  where not exists (select 1 from app_holding where app_id = $2 and identity_id = $3 and upper_inf(validity))",
            )
            .bind(org_id)
            .bind(app_id)
            .bind(identity_id)
            .bind(item_id)
            .execute(&mut *tx)
            .await?;
        }
    }
    tx.commit().await?;
    Ok(true)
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

/// For a mover: how a proposal stands against what the person holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    /// The target has it, the person does not.
    Add,
    /// The person has it, the target does not: the owner keeps or removes.
    Remove,
    /// Both have it: nothing to do.
    Keep,
}

/// Something a case could list: what a template holds, or what a person
/// holds, in the shape of an item to be.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct Proposed {
    pub target: Target,
    /// For a mover's diff: add, remove or keep.
    pub change: Option<Change>,
    /// When the person holds it: the grant, for a `remove`.
    pub grant_id: Option<Uuid>,
    /// When the person holds it: the account, for a `remove`.
    pub account_id: Option<Uuid>,
    /// For an entitlement: what is to be granted.
    pub entitlement: Option<EntitlementSummary>,
    /// For an entitlement or an account: the source it is in.
    pub system: Option<SystemRef>,
    /// For an account: the source's id, to ask for it.
    pub system_id: Option<Uuid>,
    /// For a manual app: the app.
    pub app: Option<AppRef>,
    /// For a manual app: its id, to ask for it.
    pub app_id: Option<Uuid>,
    /// The apps this leads to.
    pub apps: Vec<AppRef>,
    /// Where it came from, such as "held by Sam".
    pub why: String,
}

impl Proposed {
    /// What makes two proposals the same thing.
    pub fn key(&self) -> (Target, Option<Uuid>, Option<String>, Option<String>) {
        (
            self.target,
            self.entitlement.as_ref().map(|e| e.id),
            self.system.as_ref().map(|s| s.slug.clone()),
            self.app.as_ref().map(|a| a.slug.clone()),
        )
    }
}

/// An item the operator asks for, from a proposal.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct ProposedInput {
    pub target: Target,
    /// `add` (the default) or, for a mover, `remove`.
    pub kind: Option<ItemKind>,
    pub entitlement_id: Option<Uuid>,
    pub system_id: Option<Uuid>,
    pub app_id: Option<Uuid>,
    /// For a `remove`: the grant the person holds.
    pub grant_id: Option<Uuid>,
    /// For a `remove`: the account the person holds.
    pub account_id: Option<Uuid>,
}

/// What a person holds now, as proposals: the direct grants that lead
/// to an app (the thing to copy is the membership, not what it reaches),
/// an account in every source an app is backed by, and the manual apps a
/// case has recorded them holding. `why` says who holds it.
pub async fn holdings(
    pool: &PgPool,
    org_id: Uuid,
    identity_id: Uuid,
    why: &str,
) -> sqlx::Result<Vec<Proposed>> {
    let mut out = Vec::new();
    let sql = format!(
        "with recursive rooted(account_id, entitlement_id, root_id, grant_id, depth) as (
            select g.principal_id, g.entitlement_id, g.entitlement_id, g.id, 0
              from access_grant g
              join account a on a.id = g.principal_id and g.principal_kind = 'account'
             where a.identity_id = $2 and upper_inf(a.validity) and g.status = 'observed' and upper_inf(g.validity)
            union
            select rooted.account_id, g.entitlement_id, rooted.root_id, rooted.grant_id, rooted.depth + 1
              from access_grant g
              join rooted on g.principal_kind = 'entitlement' and g.principal_id = rooted.entitlement_id
             where g.status = 'observed' and upper_inf(g.validity) and rooted.depth < 8)
         select distinct on (re.id) re.id as entitlement_id, re.external_id as entitlement_external_id,
                rooted.grant_id, rooted.account_id,
                re.slug as entitlement_slug, re.display_name as entitlement_name, re.purpose::text as purpose,
                rr.id as resource_id, rrt.slug as resource_type, rrt.traits as resource_traits,
                rr.external_id as resource_external_id, rr.display_name as resource_name,
                rs.slug as system_slug, rs.name as system_name,
                {apps} as apps
           from rooted
           join entitlement e on e.id = rooted.entitlement_id
           join resource r on r.id = e.resource_id
           join application_backing b on b.system_id = r.system_id
                and ((b.kind = 'resource' and b.resource_external_id = r.external_id)
                  or (b.kind = 'entitlement' and b.resource_external_id = r.external_id and b.entitlement_external_id = e.external_id))
           join application ap on ap.id = b.app_id and ap.org_id = $1
           join entitlement re on re.id = rooted.root_id and upper_inf(re.validity)
           join resource rr on rr.id = re.resource_id
           join resource_type rrt on rrt.id = rr.resource_type_id
           join system rs on rs.id = rr.system_id
          order by re.id, rooted.grant_id",
        apps = apps::apps_from_entitlement("re.id")
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(org_id)
        .bind(identity_id)
        .fetch_all(pool)
        .await?;
    for r in &rows {
        out.push(Proposed {
            target: Target::Entitlement,
            change: None,
            grant_id: r.get("grant_id"),
            account_id: r.get("account_id"),
            entitlement: Some(EntitlementSummary {
                id: r.get("entitlement_id"),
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
            system: Some(SystemRef {
                slug: r.get("system_slug"),
                name: r.get("system_name"),
            }),
            system_id: None,
            app: None,
            app_id: None,
            apps: apps::apps_from_json(r.get("apps")),
            why: why.into(),
        });
    }
    let sql = format!(
        "select distinct on (s.id) s.id as system_id, s.slug as system_slug, s.name as system_name, a.id as account_id, {apps} as apps
           from account a
           join system s on s.id = a.system_id
           join application_backing b on b.kind = 'source' and b.system_id = s.id
           join application ap on ap.id = b.app_id and ap.org_id = $1
          where a.identity_id = $2 and upper_inf(a.validity)
          order by s.id, (a.classification = 'privileged'), a.id",
        apps = apps::apps_from_source("s.id")
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(org_id)
        .bind(identity_id)
        .fetch_all(pool)
        .await?;
    for r in &rows {
        out.push(Proposed {
            target: Target::Account,
            change: None,
            grant_id: None,
            account_id: r.get("account_id"),
            entitlement: None,
            system: Some(SystemRef {
                slug: r.get("system_slug"),
                name: r.get("system_name"),
            }),
            system_id: Some(r.get("system_id")),
            app: None,
            app_id: None,
            apps: apps::apps_from_json(r.get("apps")),
            why: why.into(),
        });
    }
    let rows = sqlx::query(
        "select ap.id, ap.slug, ap.name from app_holding h join application ap on ap.id = h.app_id
          where h.identity_id = $2 and upper_inf(h.validity) and ap.org_id = $1 order by ap.name",
    )
    .bind(org_id)
    .bind(identity_id)
    .fetch_all(pool)
    .await?;
    for r in &rows {
        let app = AppRef {
            slug: r.get("slug"),
            name: r.get("name"),
            layer: Layer::Login,
        };
        out.push(Proposed {
            target: Target::App,
            change: None,
            grant_id: None,
            account_id: None,
            entitlement: None,
            system: None,
            system_id: None,
            app: Some(app.clone()),
            app_id: Some(r.get("id")),
            apps: vec![app],
            why: why.into(),
        });
    }
    out.sort_by(|a, b| {
        let name = |p: &Proposed| p.apps.first().map(|a| a.name.clone()).unwrap_or_default();
        (
            a.apps.first().map(|a| a.layer != Layer::Connect),
            name(a),
            a.target.as_str(),
            a.entitlement.as_ref().map(|e| e.display_name.clone()),
        )
            .cmp(&(
                b.apps.first().map(|a| a.layer != Layer::Connect),
                name(b),
                b.target.as_str(),
                b.entitlement.as_ref().map(|e| e.display_name.clone()),
            ))
    });
    Ok(out)
}

/// What a joiner case would list when copying a person: everything the
/// template holds that leads to an app.
pub async fn proposal(
    pool: &PgPool,
    org_id: Uuid,
    template_identity_id: Uuid,
) -> sqlx::Result<Vec<Proposed>> {
    let name = crate::org::person_ref(pool, template_identity_id)
        .await?
        .map(|p| p.display_name)
        .unwrap_or_else(|| "the template".into());
    holdings(
        pool,
        org_id,
        template_identity_id,
        &format!("held by {name}"),
    )
    .await
}

/// A mover's diff: the target's proposals against what the person holds.
/// What only the target has is an `add`; what only the person has is a
/// `remove`, with the grant or account to take away; what both have is a
/// `keep`, listed with no item.
pub async fn diff(
    pool: &PgPool,
    org_id: Uuid,
    identity_id: Uuid,
    target: Vec<Proposed>,
) -> sqlx::Result<Vec<Proposed>> {
    let mine = holdings(pool, org_id, identity_id, "held now").await?;
    let mut out: Vec<Proposed> = Vec::new();
    for mut p in target {
        p.change = Some(match mine.iter().find(|m| m.key() == p.key()) {
            Some(m) => {
                p.grant_id = m.grant_id;
                p.account_id = m.account_id;
                Change::Keep
            }
            None => Change::Add,
        });
        out.push(p);
    }
    for mut m in mine {
        if out.iter().any(|p| p.key() == m.key()) {
            continue;
        }
        m.change = Some(Change::Remove);
        out.push(m);
    }
    out.sort_by_key(|p| match p.change {
        Some(Change::Add) => 0,
        Some(Change::Remove) => 1,
        _ => 2,
    });
    Ok(out)
}

/// Whose peers: a person's (the others reporting to their manager), or
/// everyone reporting to a manager, for a person not yet listed.
#[derive(Debug, Clone, Copy)]
pub enum Peers {
    Of(Uuid),
    Under(Uuid),
}

/// What the peers hold, as proposals with evidence: "3 of 4 peers have
/// this" (ADR-0020, decision 7). Peers are the active people with the
/// same manager; without a manager there are none.
pub async fn peer_proposal(
    pool: &PgPool,
    org_id: Uuid,
    peers: Peers,
) -> sqlx::Result<Vec<Proposed>> {
    let (manager, exclude): (Option<Uuid>, Option<Uuid>) = match peers {
        Peers::Of(id) => (
            sqlx::query_scalar("select manager_id from identity where id = $1")
                .bind(id)
                .fetch_optional(pool)
                .await?
                .flatten(),
            Some(id),
        ),
        Peers::Under(m) => (Some(m), None),
    };
    let Some(manager) = manager else {
        return Ok(vec![]);
    };
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "select id from identity where org_id = $1 and manager_id = $2 and id is distinct from $3
            and kind = 'person' and status = 'active' and upper_inf(validity) and merged_into is null",
    )
    .bind(org_id)
    .bind(manager)
    .bind(exclude)
    .fetch_all(pool)
    .await?;
    let total = ids.len();
    let mut counted: Vec<(Proposed, usize)> = Vec::new();
    for id in ids {
        for p in holdings(pool, org_id, id, "").await? {
            match counted.iter_mut().find(|(q, _)| q.key() == p.key()) {
                Some((_, n)) => *n += 1,
                None => counted.push((p, 1)),
            }
        }
    }
    counted.sort_by_key(|a| std::cmp::Reverse(a.1));
    Ok(counted
        .into_iter()
        .map(|(mut p, n)| {
            p.why = format!(
                "{n} of {total} {} this",
                if total == 1 { "peer has" } else { "peers have" }
            );
            p
        })
        .collect())
}

/// What a joiner case would list when starting from a bundle: each line
/// of the bundle as the source shows it now.
pub async fn proposal_from_bundle(
    pool: &PgPool,
    org_id: Uuid,
    bundle_id: Uuid,
) -> sqlx::Result<Option<Vec<Proposed>>> {
    crate::bundles::proposal(pool, org_id, bundle_id).await
}

/// A person made by hand, ahead of any source (ADR-0020, decision 2).
#[derive(Debug, Clone)]
pub struct NewPerson<'a> {
    pub display_name: &'a str,
    pub email: &'a str,
    pub manager_id: Option<Uuid>,
}

/// What an operator gives to open a case.
#[derive(Debug, Clone)]
pub struct NewCase<'a> {
    pub kind: CaseKind,
    /// The person, when a source lists them.
    pub identity_id: Option<Uuid>,
    /// Else, the person to make.
    pub new_person: Option<NewPerson<'a>>,
    /// The last day, start date or first day away.
    pub effective_at: Option<Date>,
    /// Suspender: the planned return.
    pub until: Option<Date>,
    pub note: Option<&'a str>,
    /// Leaver: manual apps (no backing) to list as `check` items.
    pub manual_apps: &'a [Uuid],
    /// Joiner: the person whose access was copied.
    pub template_identity_id: Option<Uuid>,
    /// Joiner: the bundle it started from.
    pub bundle_id: Option<Uuid>,
    /// Joiner: what to add, as the operator ticked it.
    pub items: &'a [ProposedInput],
    /// Joiner: the manager's approval, recorded once for the case
    /// (decision 3).
    pub manager_approved: bool,
    /// Joiner and mover: carry each `add` on an entitlement by an access
    /// request. Off for a reinstatement, where the owners already agreed.
    pub open_requests: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    #[error("the case is not an open suspension")]
    NotASuspension,
    #[error("no such person")]
    UnknownPerson,
    #[error("say who the case is about: a person, or a name and email for one no source lists yet")]
    NeedsPerson,
    #[error("the manager named is not a person whomay knows")]
    UnknownManager,
    #[error("an open {0} case already exists for this person")]
    AlreadyOpen(&'static str),
    #[error(transparent)]
    Db(#[from] sqlx::Error),
}

/// Who opened a case: the console user, and the person they are when
/// their login is linked.
#[derive(Debug, Clone, Copy)]
pub struct Opener<'a> {
    pub user_id: Uuid,
    pub username: &'a str,
    pub identity_id: Option<Uuid>,
}

/// The owner that answers for an entitlement: its own, else its
/// resource's, else its system's; never `{person}`. Expects aliases `e`,
/// `r`, `s` for the entitlement, resource and system.
fn entitlement_assignee(person: &str) -> String {
    format!(
        "(select o.identity_id from owner o
           where upper_inf(o.validity) and o.identity_id <> {person}
             and ((o.subject_kind = 'entitlement' and o.subject_id = e.id)
               or (o.subject_kind = 'resource' and o.subject_id = r.id
                   and not exists (select 1 from owner o2 where o2.subject_kind = 'entitlement' and o2.subject_id = e.id
                                     and o2.identity_id <> {person} and upper_inf(o2.validity)))
               or (o.subject_kind = 'system' and o.subject_id = s.id
                   and not exists (select 1 from owner o2 where o2.subject_kind = 'entitlement' and o2.subject_id = e.id
                                     and o2.identity_id <> {person} and upper_inf(o2.validity))
                   and not exists (select 1 from owner o3 where o3.subject_kind = 'resource' and o3.subject_id = r.id
                                     and o3.identity_id <> {person} and upper_inf(o3.validity))))
           order by (select display_name from identity where id = o.identity_id) limit 1)"
    )
}

/// The owner of a subject of one kind, never `{person}`. Expects the
/// subject's id as `{subject}`.
fn owner_of(kind: &str, subject: &str, person: &str) -> String {
    format!(
        "(select o.identity_id from owner o
           where o.subject_kind = '{kind}' and o.subject_id = {subject} and upper_inf(o.validity)
             and o.identity_id <> {person}
           order by (select display_name from identity where id = o.identity_id) limit 1)"
    )
}

/// Adds a `check` item for a manual app to a case, handed to the app's
/// owner. Returns whether it was added (an app with a backing is not a
/// manual app, and an app already listed is listed once).
async fn add_app_item(
    conn: &mut PgConnection,
    case_id: Uuid,
    app_id: Uuid,
    identity_id: Uuid,
    org_id: Uuid,
) -> sqlx::Result<bool> {
    let sql = format!(
        "insert into lifecycle_item (case_id, kind, target, app_id, assignee_id)
         select $1, 'check', 'app', ap.id, {owner}
           from application ap
          where ap.id = $2 and ap.org_id = $4
            and not exists (select 1 from application_backing b where b.app_id = ap.id)
         on conflict do nothing",
        owner = owner_of("app", "ap.id", "$3")
    );
    let n = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(case_id)
        .bind(app_id)
        .bind(identity_id)
        .bind(org_id)
        .execute(conn)
        .await?
        .rows_affected();
    Ok(n > 0)
}

/// Makes a person nobody's source lists yet. Correlation adopts them by
/// email when one does.
async fn create_person(
    pool: &PgPool,
    org_id: Uuid,
    new: &NewPerson<'_>,
    by: Opener<'_>,
) -> Result<Uuid, OpenError> {
    if let Some(m) = new.manager_id {
        let known: bool = sqlx::query_scalar(
            "select exists(select 1 from identity where id = $1 and org_id = $2 and upper_inf(validity) and merged_into is null)",
        )
        .bind(m)
        .bind(org_id)
        .fetch_one(pool)
        .await?;
        if !known {
            return Err(OpenError::UnknownManager);
        }
    }
    let mut tx = pool.begin().await?;
    let id: Uuid = sqlx::query_scalar(
        "insert into identity (org_id, kind, status, display_name, primary_email)
         values ($1, 'person', 'active', $2, lower($3)) returning id",
    )
    .bind(org_id)
    .bind(new.display_name)
    .bind(new.email)
    .fetch_one(&mut *tx)
    .await?;
    crate::audit::record(
        &mut tx,
        org_id,
        crate::audit::Entry {
            actor_kind: "user",
            actor_id: by.username,
            action: "person.created",
            subject_kind: "identity",
            subject_id: Some(id),
            payload: serde_json::json!({
                "display_name": new.display_name,
                "email": new.email,
                "manager": new.manager_id,
                "why": "joiner case, ahead of the people source",
            }),
        },
    )
    .await?;
    tx.commit().await?;
    if new.manager_id.is_some() {
        crate::org::set_manager(pool, id, new.manager_id, LineSource::Manual).await?;
    }
    Ok(id)
}

/// Opens a case by hand and fills it. For a leaver: every account and
/// direct grant the person holds now, plus a `check` item per manual app
/// given. For a joiner: the items the operator ticked, each entitlement
/// carried by an access request opened for the person. The audit row and
/// the items land in one transaction; the requests and the notifications
/// follow it.
pub async fn open(
    pool: &PgPool,
    org_id: Uuid,
    new: NewCase<'_>,
    by: Opener<'_>,
) -> Result<Case, OpenError> {
    let identity_id = match (new.identity_id, &new.new_person) {
        (Some(id), _) => {
            let known: bool = sqlx::query_scalar(
                "select exists(select 1 from identity where id = $1 and org_id = $2 and kind = 'person'
                                  and upper_inf(validity) and merged_into is null)",
            )
            .bind(id)
            .bind(org_id)
            .fetch_one(pool)
            .await?;
            if !known {
                return Err(OpenError::UnknownPerson);
            }
            id
        }
        (None, Some(person)) if new.kind == CaseKind::Joiner => {
            create_person(pool, org_id, person, by).await?
        }
        _ => return Err(OpenError::NeedsPerson),
    };
    let mut tx = pool.begin().await?;
    let already: bool = sqlx::query_scalar(
        "select exists(select 1 from lifecycle_case where identity_id = $1 and kind = $2 and status = 'open')",
    )
    .bind(identity_id)
    .bind(new.kind.as_str())
    .fetch_one(&mut *tx)
    .await?;
    if already {
        return Err(OpenError::AlreadyOpen(new.kind.as_str()));
    }
    let id: Uuid = sqlx::query_scalar(
        "insert into lifecycle_case (org_id, identity_id, kind, opened_by, effective_at, until, note, template_identity_id, bundle_id)
         values ($1, $2, $3, $4, $5, $6, $7, $8, $9) returning id",
    )
    .bind(org_id)
    .bind(identity_id)
    .bind(new.kind.as_str())
    .bind(by.user_id)
    .bind(new.effective_at)
    .bind(new.until)
    .bind(new.note)
    .bind(new.template_identity_id)
    .bind(new.bundle_id)
    .fetch_one(&mut *tx)
    .await?;
    if new.kind == CaseKind::Joiner
        && let Some(day) = new.effective_at
    {
        sqlx::query(
            "update identity set starts_at = $2 where id = $1 and starts_at is distinct from $2",
        )
        .bind(identity_id)
        .bind(day)
        .execute(&mut *tx)
        .await?;
    }
    let mut listed = 0usize;
    match new.kind {
        CaseKind::Leaver => {
            listed += fill_leaver_items(&mut tx, org_id).await?;
            for app_id in new.manual_apps {
                if add_app_item(&mut tx, id, *app_id, identity_id, org_id).await? {
                    listed += 1;
                }
            }
        }
        CaseKind::Joiner | CaseKind::Mover => {
            for item in new.items {
                if item.kind == Some(ItemKind::Remove) {
                    if add_remove_item(&mut tx, id, item, identity_id, org_id).await? {
                        listed += 1;
                    }
                    continue;
                }
                let added = match item.target {
                    Target::Entitlement => {
                        let Some(entitlement_id) = item.entitlement_id else {
                            continue;
                        };
                        let sql = format!(
                            "insert into lifecycle_item (case_id, kind, target, entitlement_id, assignee_id)
                             select $1, 'add', 'entitlement', e.id, {owner}
                               from entitlement e
                               join resource r on r.id = e.resource_id
                               join system s on s.id = r.system_id
                              where e.id = $2 and s.org_id = $4 and upper_inf(e.validity)
                             on conflict do nothing",
                            owner = entitlement_assignee("$3")
                        );
                        sqlx::query(sqlx::AssertSqlSafe(sql))
                            .bind(id)
                            .bind(entitlement_id)
                            .bind(identity_id)
                            .bind(org_id)
                            .execute(&mut *tx)
                            .await?
                            .rows_affected()
                            > 0
                    }
                    Target::Account => {
                        let Some(system_id) = item.system_id else {
                            continue;
                        };
                        let sql = format!(
                            "insert into lifecycle_item (case_id, kind, target, system_id, assignee_id)
                             select $1, 'add', 'account', s.id, {owner}
                               from system s where s.id = $2 and s.org_id = $4
                             on conflict do nothing",
                            owner = owner_of("system", "s.id", "$3")
                        );
                        sqlx::query(sqlx::AssertSqlSafe(sql))
                            .bind(id)
                            .bind(system_id)
                            .bind(identity_id)
                            .bind(org_id)
                            .execute(&mut *tx)
                            .await?
                            .rows_affected()
                            > 0
                    }
                    Target::App => {
                        let Some(app_id) = item.app_id else {
                            continue;
                        };
                        add_app_item(&mut tx, id, app_id, identity_id, org_id).await?
                    }
                    Target::Grant => false,
                };
                if added {
                    listed += 1;
                }
            }
        }
        CaseKind::Suspender => {
            listed += fill_suspension_items(&mut tx, id, identity_id).await?;
        }
    }
    crate::audit::record(
        &mut tx,
        org_id,
        crate::audit::Entry {
            actor_kind: "user",
            actor_id: by.username,
            action: "case.opened",
            subject_kind: "case",
            subject_id: Some(id),
            payload: serde_json::json!({
                "kind": new.kind.as_str(),
                "person": identity_id,
                "effective_at": new.effective_at.map(|d| d.to_string()),
                "template": new.template_identity_id,
                "bundle": new.bundle_id,
                "items": listed,
            }),
        },
    )
    .await?;
    tx.commit().await?;

    if matches!(new.kind, CaseKind::Joiner | CaseKind::Mover) && new.open_requests {
        open_requests(pool, org_id, id, identity_id, &new, by).await?;
    }
    crate::notify::case_items(pool, org_id).await?;
    case(pool, id)
        .await?
        .ok_or(OpenError::Db(sqlx::Error::RowNotFound))
}

/// Lists for a mover what the person holds that the target lacks, as a
/// `remove` the owner keeps or removes.
async fn add_remove_item(
    conn: &mut PgConnection,
    case_id: Uuid,
    item: &ProposedInput,
    identity_id: Uuid,
    org_id: Uuid,
) -> sqlx::Result<bool> {
    let n = match (item.target, item.grant_id, item.account_id) {
        (Target::Entitlement | Target::Grant, Some(grant_id), _) => {
            let sql = format!(
                "insert into lifecycle_item (case_id, kind, target, account_id, grant_id, assignee_id)
                 select $1, 'remove', 'grant', a.id, g.id, {owner}
                   from access_grant g
                   join account a on a.id = g.principal_id and g.principal_kind = 'account'
                   join entitlement e on e.id = g.entitlement_id
                   join resource r on r.id = e.resource_id
                   join system s on s.id = r.system_id
                  where g.id = $2 and a.identity_id = $3 and s.org_id = $4 and upper_inf(g.validity)
                 on conflict do nothing",
                owner = entitlement_assignee("$3")
            );
            sqlx::query(sqlx::AssertSqlSafe(sql))
                .bind(case_id)
                .bind(grant_id)
                .bind(identity_id)
                .bind(org_id)
                .execute(conn)
                .await?
                .rows_affected()
        }
        (Target::Account, _, Some(account_id)) => {
            let sql = format!(
                "insert into lifecycle_item (case_id, kind, target, account_id, assignee_id)
                 select $1, 'remove', 'account', a.id, {owner}
                   from account a join system s on s.id = a.system_id
                  where a.id = $2 and a.identity_id = $3 and s.org_id = $4 and upper_inf(a.validity)
                 on conflict do nothing",
                owner = owner_of("system", "a.system_id", "$3")
            );
            sqlx::query(sqlx::AssertSqlSafe(sql))
                .bind(case_id)
                .bind(account_id)
                .bind(identity_id)
                .bind(org_id)
                .execute(conn)
                .await?
                .rows_affected()
        }
        (Target::App, _, _) => {
            let Some(app_id) = item.app_id else {
                return Ok(false);
            };
            // Taking a manual app away is a step for its owner.
            let sql = format!(
                "insert into lifecycle_item (case_id, kind, target, app_id, assignee_id)
                 select $1, 'remove', 'app', ap.id, {owner}
                   from application ap where ap.id = $2 and ap.org_id = $4
                 on conflict do nothing",
                owner = owner_of("app", "ap.id", "$3")
            );
            sqlx::query(sqlx::AssertSqlSafe(sql))
                .bind(case_id)
                .bind(app_id)
                .bind(identity_id)
                .bind(org_id)
                .execute(conn)
                .await?
                .rows_affected()
        }
        _ => 0,
    };
    Ok(n > 0)
}

/// A suspension's checklist (ADR-0020, decision 6): cut what connects,
/// as a `check` per connect-layer grant for whoever answers for it, and
/// disable each account at its source, as a `disable` for the source's
/// owner. Logins are left alone: that is what makes it not a leaver.
async fn fill_suspension_items(
    conn: &mut PgConnection,
    case_id: Uuid,
    identity_id: Uuid,
) -> sqlx::Result<usize> {
    let sql = format!(
        "insert into lifecycle_item (case_id, kind, target, account_id, grant_id, assignee_id)
         select $1, 'check', 'grant', a.id, g.id, {owner}
           from account a
           join access_grant g on g.principal_kind = 'account' and g.principal_id = a.id
                               and upper_inf(g.validity) and g.status = 'observed'
           join entitlement e on e.id = g.entitlement_id
           join resource r on r.id = e.resource_id
           join resource_type rt on rt.id = r.resource_type_id
           join system s on s.id = r.system_id
          where a.identity_id = $2 and upper_inf(a.validity) and rt.traits @> array['network']
         on conflict do nothing",
        owner = entitlement_assignee("$2")
    );
    let mut n = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(case_id)
        .bind(identity_id)
        .execute(&mut *conn)
        .await?
        .rows_affected() as usize;
    let sql = format!(
        "insert into lifecycle_item (case_id, kind, target, account_id, assignee_id)
         select $1, 'disable', 'account', a.id, {owner}
           from account a
          where a.identity_id = $2 and upper_inf(a.validity)
            and coalesce(a.attrs->>'status', 'enabled') not in ('disabled', 'suspended', 'deleted')
         on conflict do nothing",
        owner = owner_of("system", "a.system_id", "$2")
    );
    n += sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(case_id)
        .bind(identity_id)
        .execute(&mut *conn)
        .await?
        .rows_affected() as usize;
    Ok(n)
}

/// The person is back: closes the suspension and opens the reverse
/// checklist as a joiner-shaped case, an `add` per connect grant that was
/// cut and a re-enable (`check` on the account) per account disabled.
/// Returns the new case.
pub async fn reinstate(
    pool: &PgPool,
    org_id: Uuid,
    case_id: Uuid,
    by: Opener<'_>,
) -> Result<Case, OpenError> {
    let suspension = case(pool, case_id)
        .await?
        .filter(|c| c.kind == CaseKind::Suspender && c.status == "open")
        .ok_or(OpenError::NotASuspension)?;
    let items = case_items(pool, case_id).await?;
    let done: Vec<&CaseItem> = items
        .iter()
        .filter(|i| i.cleared || i.action == Some(ItemAction::Manual))
        .collect();
    let mut tx = pool.begin().await?;
    sqlx::query(
        "update lifecycle_case set status = 'closed', closed_at = now(), closed_by = $2, close_note = 'back at work'
          where id = $1 and status = 'open'",
    )
    .bind(case_id)
    .bind(by.user_id)
    .execute(&mut *tx)
    .await?;
    let id: Uuid = sqlx::query_scalar(
        "insert into lifecycle_case (org_id, identity_id, kind, opened_by, effective_at, note)
         values ($1, $2, 'joiner', $3, current_date, $4) returning id",
    )
    .bind(org_id)
    .bind(suspension.person.id)
    .bind(by.user_id)
    .bind("back from leave; restoring what the suspension cut")
    .fetch_one(&mut *tx)
    .await?;
    let mut listed = 0usize;
    for i in done {
        match (i.kind, i.target) {
            (ItemKind::Check, Target::Grant) => {
                let Some(e) = &i.entitlement else { continue };
                let sql = format!(
                    "insert into lifecycle_item (case_id, kind, target, entitlement_id, assignee_id)
                     select $1, 'add', 'entitlement', e.id, {owner}
                       from entitlement e
                       join resource r on r.id = e.resource_id
                       join system s on s.id = r.system_id
                      where e.id = $2 and upper_inf(e.validity)
                     on conflict do nothing",
                    owner = entitlement_assignee("$3")
                );
                listed += sqlx::query(sqlx::AssertSqlSafe(sql))
                    .bind(id)
                    .bind(e.id)
                    .bind(suspension.person.id)
                    .execute(&mut *tx)
                    .await?
                    .rows_affected() as usize;
            }
            (ItemKind::Disable, Target::Account) => {
                let Some(account_id) = i.account_id else {
                    continue;
                };
                let sql = format!(
                    "insert into lifecycle_item (case_id, kind, target, account_id, assignee_id)
                     select $1, 'check', 'account', a.id, {owner}
                       from account a where a.id = $2 and upper_inf(a.validity)
                     on conflict do nothing",
                    owner = owner_of("system", "a.system_id", "$3")
                );
                listed += sqlx::query(sqlx::AssertSqlSafe(sql))
                    .bind(id)
                    .bind(account_id)
                    .bind(suspension.person.id)
                    .execute(&mut *tx)
                    .await?
                    .rows_affected() as usize;
            }
            _ => {}
        }
    }
    crate::audit::record(
        &mut tx,
        org_id,
        crate::audit::Entry {
            actor_kind: "user",
            actor_id: by.username,
            action: "case.reinstated",
            subject_kind: "case",
            subject_id: Some(case_id),
            payload: serde_json::json!({ "person": suspension.person.id, "reverse_case": id, "items": listed }),
        },
    )
    .await?;
    tx.commit().await?;
    crate::notify::case_items(pool, org_id).await?;
    case(pool, id)
        .await?
        .ok_or(OpenError::Db(sqlx::Error::RowNotFound))
}

/// The person is not coming back: closes the suspension and opens a
/// leaver case with today as the last day, filled with everything they
/// hold. Returns the leaver case.
pub async fn to_leaver(
    pool: &PgPool,
    org_id: Uuid,
    case_id: Uuid,
    by: Opener<'_>,
) -> Result<Case, OpenError> {
    let suspension = case(pool, case_id)
        .await?
        .filter(|c| c.kind == CaseKind::Suspender && c.status == "open")
        .ok_or(OpenError::NotASuspension)?;
    sqlx::query(
        "update lifecycle_case set status = 'closed', closed_at = now(), closed_by = $2, close_note = 'not coming back'
          where id = $1 and status = 'open'",
    )
    .bind(case_id)
    .bind(by.user_id)
    .execute(pool)
    .await?;
    open(
        pool,
        org_id,
        NewCase {
            kind: CaseKind::Leaver,
            identity_id: Some(suspension.person.id),
            new_person: None,
            effective_at: Some(OffsetDateTime::now_utc().date()),
            until: None,
            note: Some("not coming back from leave"),
            manual_apps: &[],
            template_identity_id: None,
            bundle_id: None,
            items: &[],
            manager_approved: false,
            open_requests: false,
        },
        by,
    )
    .await
}

/// Opens an access request for every entitlement a joiner case lists,
/// and records the manager's approval on each when the operator says the
/// manager has given it.
async fn open_requests(
    pool: &PgPool,
    org_id: Uuid,
    case_id: Uuid,
    identity_id: Uuid,
    new: &NewCase<'_>,
    by: Opener<'_>,
) -> sqlx::Result<()> {
    let rows = sqlx::query(
        "select id, entitlement_id from lifecycle_item
          where case_id = $1 and target = 'entitlement' and request_id is null",
    )
    .bind(case_id)
    .fetch_all(pool)
    .await?;
    if rows.is_empty() {
        return Ok(());
    }
    let from = match (new.template_identity_id, new.bundle_id) {
        (Some(t), _) => crate::org::person_ref(pool, t)
            .await?
            .map(|p| format!("a copy of {}", p.display_name)),
        (None, Some(b)) => crate::bundles::by_id(pool, org_id, b)
            .await?
            .map(|b| format!("the bundle {}", b.name)),
        (None, None) => None,
    };
    let what = if new.kind == CaseKind::Mover {
        "Mover case"
    } else {
        "Joiner case"
    };
    let justification = match (new.note, from) {
        (Some(note), Some(f)) => format!("{what}, {f}: {note}"),
        (Some(note), None) => format!("{what}: {note}"),
        (None, Some(f)) => format!("{what}, {f}"),
        (None, None) => what.to_string(),
    };
    let manager: Option<Uuid> = sqlx::query_scalar("select manager_id from identity where id = $1")
        .bind(identity_id)
        .fetch_optional(pool)
        .await?
        .flatten();
    for r in rows {
        let item_id: Uuid = r.get("id");
        let entitlement_id: Uuid = r.get("entitlement_id");
        let request = crate::requests::create(
            pool,
            org_id,
            identity_id,
            None,
            entitlement_id,
            &justification,
            by.user_id,
            by.identity_id,
        )
        .await?;
        sqlx::query("update lifecycle_item set request_id = $2 where id = $1")
            .bind(item_id)
            .bind(request.id)
            .execute(pool)
            .await?;
        if new.manager_approved
            && let Some(m) = manager
        {
            let note = format!(
                "the manager's approval, recorded by {} for the joiner case",
                by.username
            );
            crate::requests::decide(
                pool,
                request.id,
                true,
                Some(&note),
                by.user_id,
                Some(m),
                false,
            )
            .await?;
        }
    }
    Ok(())
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReconcileReport {
    pub cases_opened: usize,
    pub items_added: usize,
    pub cases_closed: usize,
}

/// Lists in every open leaver case what its person holds that the case
/// does not list yet: an item per current account, handed to the source's
/// default owner, and one per current direct grant on those accounts,
/// handed to whoever answers for the entitlement. Things kept on purpose
/// in an earlier case of theirs are not listed again.
async fn fill_leaver_items(conn: &mut PgConnection, org_id: Uuid) -> sqlx::Result<usize> {
    let sql = format!(
        "insert into lifecycle_item (case_id, kind, target, account_id, assignee_id)
         select c.id, 'remove', 'account', a.id, {owner}
           from lifecycle_case c
           join account a on a.identity_id = c.identity_id and upper_inf(a.validity)
          where c.org_id = $1 and c.status = 'open' and c.kind = 'leaver'
            and not exists (select 1 from lifecycle_item li where li.case_id = c.id and li.target = 'account' and li.account_id = a.id)
            and not exists (select 1 from lifecycle_item li join lifecycle_case c2 on c2.id = li.case_id
                             where c2.identity_id = c.identity_id and li.target = 'account' and li.account_id = a.id
                               and li.action = 'kept')",
        owner = owner_of("system", "a.system_id", "c.identity_id")
    );
    let mut added = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(org_id)
        .execute(&mut *conn)
        .await?
        .rows_affected() as usize;

    let sql = format!(
        "insert into lifecycle_item (case_id, kind, target, account_id, grant_id, assignee_id)
         select c.id, 'remove', 'grant', a.id, g.id, {owner}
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
                               and li.action = 'kept')",
        owner = entitlement_assignee("c.identity_id")
    );
    added += sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(org_id)
        .execute(&mut *conn)
        .await?
        .rows_affected() as usize;
    Ok(added)
}

/// Brings cases in line with what the syncs show: attaches the source
/// dropping a person to the leaver case an operator opened for them,
/// opens one for each leaver who still holds something not yet tracked,
/// adds items for anything new, and closes cases with nothing left or
/// whose person is back. Run after every correlation.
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

    // Nothing left: everything settled or kept on purpose. A joiner with
    // nothing listed yet stays open for the operator to fill.
    let sql = format!(
        "update lifecycle_case c set status = 'closed', closed_at = now(),
                close_note = case c.kind when 'joiner' then 'everything in place'
                                         when 'mover' then 'the move is complete'
                                         else 'nothing left' end
          where c.org_id = $1 and c.status = 'open' and c.kind <> 'suspender'
            and exists (select 1 from lifecycle_item li where li.case_id = c.id)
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
/// people the people source began listing in the last thirty days, and
/// people made by hand whom no source lists a week after their start; for
/// the suspender, people the source marks suspended. Movers and leavers
/// have no prompt yet: title and manager changes are not kept as history,
/// and whomay opens leaver cases itself.
pub async fn prompts(pool: &PgPool, org_id: Uuid, kind: CaseKind) -> sqlx::Result<Vec<Prompt>> {
    let sql = match kind {
        CaseKind::Joiner => format!(
            "select {PROMPT_COLUMNS}, lower(p.validity) as since,
                    'new in ' || coalesce(s.name, 'the people source') as why
               from identity p
               left join system s on s.id = p.source_system_id
              where p.org_id = $1 and p.kind = 'person' and upper_inf(p.validity) and p.merged_into is null
                and p.status = 'active' and p.source_account_id is not null
                and lower(p.validity) > now() - interval '30 days'
                and (p.starts_at is null or p.starts_at <= current_date)
                and not exists (select 1 from lifecycle_case c where c.identity_id = p.id and c.kind = 'joiner')
             union all
             select {PROMPT_COLUMNS}, p.starts_at::timestamptz as since,
                    'starts on ' || p.starts_at::text || ', says ' || coalesce(s.name, 'the people source') as why
               from identity p
               left join system s on s.id = p.source_system_id
              where p.org_id = $1 and p.kind = 'person' and upper_inf(p.validity) and p.merged_into is null
                and p.starts_at > current_date
                and not exists (select 1 from lifecycle_case c where c.identity_id = p.id and c.kind = 'joiner')
             union all
             select {PROMPT_COLUMNS}, c.effective_at::timestamptz as since,
                    'started ' || c.effective_at::text || ', still in no source' as why
               from identity p
               join lifecycle_case c on c.identity_id = p.id and c.kind = 'joiner' and c.status = 'open'
              where p.org_id = $1 and upper_inf(p.validity) and p.merged_into is null
                and p.source_account_id is null and c.effective_at < current_date - 7
              order by since desc"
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
