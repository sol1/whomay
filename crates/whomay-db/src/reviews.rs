//! Access reviews: campaigns and their items.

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
pub enum ReviewKind {
    /// Each manager certifies what their reports hold.
    Manager,
    /// Each owner certifies who holds what they own.
    Owner,
}

impl ReviewKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ReviewKind::Manager => "manager",
            ReviewKind::Owner => "owner",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "manager" => Some(ReviewKind::Manager),
            "owner" => Some(ReviewKind::Owner),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    Pending,
    Keep,
    Remove,
}

impl Decision {
    pub fn as_str(self) -> &'static str {
        match self {
            Decision::Pending => "pending",
            Decision::Keep => "keep",
            Decision::Remove => "remove",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "pending" => Some(Decision::Pending),
            "keep" => Some(Decision::Keep),
            "remove" => Some(Decision::Remove),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct Campaign {
    pub id: Uuid,
    pub name: String,
    pub kind: ReviewKind,
    /// The system reviewed, or every system.
    pub system: Option<SystemRef>,
    /// Only grants held by privileged accounts.
    pub privileged_only: bool,
    /// `open` or `closed`.
    pub status: String,
    #[serde(with = "time::serde::rfc3339::option")]
    pub due_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub closed_at: Option<OffsetDateTime>,
    pub items: i64,
    pub pending: i64,
    pub keep: i64,
    pub remove: i64,
    /// Items with no reviewer: nobody manages the holder, or nobody owns
    /// the thing. Admins decide these.
    pub unassigned: i64,
    /// Decided "remove" but the grant is still current.
    pub still_held: i64,
}

const CAMPAIGN_SELECT: &str = "
    select c.id, c.name, c.kind::text as kind, c.status::text as status, c.due_at, c.created_at, c.closed_at,
           c.privileged_only,
           s.slug as system_slug, s.name as system_name,
           (select count(*) from review_item i where i.campaign_id = c.id) as items,
           (select count(*) from review_item i where i.campaign_id = c.id and i.decision = 'pending') as pending,
           (select count(*) from review_item i where i.campaign_id = c.id and i.decision = 'keep') as keep,
           (select count(*) from review_item i where i.campaign_id = c.id and i.decision = 'remove') as remove,
           (select count(*) from review_item i where i.campaign_id = c.id and i.reviewer_id is null and i.decision = 'pending') as unassigned,
           (select count(*) from review_item i join access_grant g on g.id = i.grant_id
             where i.campaign_id = c.id and i.decision = 'remove' and upper_inf(g.validity)) as still_held
      from review_campaign c left join system s on s.id = c.system_id
";

fn campaign_from(r: &sqlx::postgres::PgRow) -> Campaign {
    let slug: Option<String> = r.get("system_slug");
    Campaign {
        id: r.get("id"),
        name: r.get("name"),
        kind: ReviewKind::parse(r.get::<String, _>("kind").as_str()).unwrap_or(ReviewKind::Manager),
        system: slug.map(|slug| SystemRef {
            slug,
            name: r.get("system_name"),
        }),
        privileged_only: r.get("privileged_only"),
        status: r.get("status"),
        due_at: r.get("due_at"),
        created_at: r.get("created_at"),
        closed_at: r.get("closed_at"),
        items: r.get("items"),
        pending: r.get("pending"),
        keep: r.get("keep"),
        remove: r.get("remove"),
        unassigned: r.get("unassigned"),
        still_held: r.get("still_held"),
    }
}

pub async fn list_campaigns(pool: &PgPool, org_id: Uuid) -> sqlx::Result<Vec<Campaign>> {
    let sql = format!(
        "{CAMPAIGN_SELECT} where c.org_id = $1 order by (c.status = 'open') desc, c.created_at desc"
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(org_id)
        .fetch_all(pool)
        .await?;
    Ok(rows.iter().map(campaign_from).collect())
}

pub async fn campaign(pool: &PgPool, id: Uuid) -> sqlx::Result<Option<Campaign>> {
    let sql = format!("{CAMPAIGN_SELECT} where c.id = $1");
    let row = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(id)
        .fetch_optional(pool)
        .await?;
    Ok(row.as_ref().map(campaign_from))
}

/// Opens a campaign and builds its items from every current account grant
/// in scope. Returns the campaign.
#[allow(clippy::too_many_arguments)]
pub async fn create_campaign(
    pool: &PgPool,
    org_id: Uuid,
    name: &str,
    kind: ReviewKind,
    system_id: Option<Uuid>,
    privileged_only: bool,
    due_at: Option<OffsetDateTime>,
    created_by: Uuid,
) -> sqlx::Result<Campaign> {
    let mut tx = pool.begin().await?;
    let id: Uuid = sqlx::query_scalar(
        "insert into review_campaign (org_id, name, kind, system_id, privileged_only, due_at, created_by)
         values ($1, $2, $3::review_kind, $4, $7, $5, $6) returning id",
    )
    .bind(org_id)
    .bind(name)
    .bind(kind.as_str())
    .bind(system_id)
    .bind(due_at)
    .bind(created_by)
    .bind(privileged_only)
    .fetch_one(&mut *tx)
    .await?;
    // The holder's person and, for manager reviews, their manager. For
    // owner reviews the owner that answers for the entitlement; when that
    // is the holder, their manager instead.
    let reviewer_sql = match kind {
        ReviewKind::Manager => "h.manager_id",
        ReviewKind::Owner => "coalesce(
            (select o.identity_id from owner o
              where upper_inf(o.validity) and o.identity_id is distinct from a.identity_id
                and ((o.subject_kind = 'entitlement' and o.subject_id = e.id)
                  or (o.subject_kind = 'resource' and o.subject_id = r.id
                      and not exists (select 1 from owner o2 where o2.subject_kind = 'entitlement' and o2.subject_id = e.id and upper_inf(o2.validity)))
                  or (o.subject_kind = 'system' and o.subject_id = s.id
                      and not exists (select 1 from owner o2 where o2.subject_kind = 'entitlement' and o2.subject_id = e.id and upper_inf(o2.validity))
                      and not exists (select 1 from owner o3 where o3.subject_kind = 'resource' and o3.subject_id = r.id and upper_inf(o3.validity))))
              order by (select display_name from identity where id = o.identity_id) limit 1),
            case when exists (select 1 from owner o where upper_inf(o.validity) and o.identity_id = a.identity_id
                                and ((o.subject_kind = 'entitlement' and o.subject_id = e.id)
                                  or (o.subject_kind = 'resource' and o.subject_id = r.id)
                                  or (o.subject_kind = 'system' and o.subject_id = s.id)))
                 then h.manager_id end)",
    };
    let sql = format!(
        "insert into review_item (campaign_id, grant_id, account_id, identity_id, reviewer_id)
         select $1, g.id, a.id, a.identity_id, {reviewer_sql}
           from access_grant g
           join entitlement e on e.id = g.entitlement_id and upper_inf(e.validity)
           join resource r on r.id = e.resource_id
           join system s on s.id = r.system_id
           join account a on g.principal_kind = 'account' and a.id = g.principal_id and upper_inf(a.validity)
           left join identity h on h.id = a.identity_id
          where s.org_id = $2 and upper_inf(g.validity) and g.status = 'observed'
            and ($3::uuid is null or s.id = $3)
            and (not $4 or a.classification = 'privileged')"
    );
    sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(id)
        .bind(org_id)
        .bind(system_id)
        .bind(privileged_only)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    crate::notify::campaign_opened(pool, id).await?;
    campaign(pool, id).await.map(|c| c.expect("just created"))
}

pub async fn close_campaign(pool: &PgPool, id: Uuid, by: Uuid) -> sqlx::Result<bool> {
    let n = sqlx::query(
        "update review_campaign set status = 'closed', closed_at = now(), closed_by = $2
          where id = $1 and status = 'open'",
    )
    .bind(id)
    .bind(by)
    .execute(pool)
    .await?
    .rows_affected();
    Ok(n > 0)
}

/// One grant under review.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ReviewItem {
    pub id: Uuid,
    pub campaign_id: Uuid,
    pub grant_id: Uuid,
    pub account_id: Uuid,
    pub account_name: String,
    /// The account is a privileged one.
    pub privileged: bool,
    pub system: SystemRef,
    /// The apps the grant leads to, when any is defined over it.
    pub apps: Vec<AppRef>,
    pub holder: Option<PersonRef>,
    pub reviewer: Option<PersonRef>,
    pub entitlement: EntitlementSummary,
    pub decision: Decision,
    #[serde(with = "time::serde::rfc3339::option")]
    pub decided_at: Option<OffsetDateTime>,
    pub decided_by: Option<String>,
    pub note: Option<String>,
    /// Whether the grant is still current.
    pub held: bool,
    /// When the grant was first observed.
    #[serde(with = "time::serde::rfc3339")]
    pub since: OffsetDateTime,
}

static ITEM_SELECT: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    ITEM_SELECT_TEMPLATE.replace("{ENTITLEMENT_APPS}", &apps::apps_from_entitlement("e.id"))
});

const ITEM_SELECT_TEMPLATE: &str = "
    select i.id, i.campaign_id, i.grant_id, i.account_id, a.display_name as account_name,
           coalesce(a.classification = 'privileged', false) as privileged,
           s.slug as system_slug, s.name as system_name,
           i.decision::text as decision, i.decided_at, i.note, u.username as decided_by,
           upper_inf(g.validity) as held, lower(g.validity) as since,
           h.id as h_id, h.display_name as h_display_name, h.primary_email as h_primary_email,
           h.title as h_title, h.status::text as h_status,
           v.id as v_id, v.display_name as v_display_name, v.primary_email as v_primary_email,
           v.title as v_title, v.status::text as v_status,
           e.id as entitlement_id, e.external_id as entitlement_external_id, e.slug as entitlement_slug, e.display_name as entitlement_name,
           e.purpose::text as purpose,
           r.id as resource_id, rt.slug as resource_type, rt.traits as resource_traits,
           r.external_id as resource_external_id, r.display_name as resource_name,
           {ENTITLEMENT_APPS} as apps
      from review_item i
      join access_grant g on g.id = i.grant_id
      join entitlement e on e.id = g.entitlement_id
      join resource r on r.id = e.resource_id
      join resource_type rt on rt.id = r.resource_type_id
      join system s on s.id = r.system_id
      join account a on a.id = i.account_id
      left join identity h on h.id = i.identity_id
      left join identity v on v.id = i.reviewer_id
      left join app_user u on u.id = i.decided_by
";

fn item_from(r: &sqlx::postgres::PgRow) -> ReviewItem {
    ReviewItem {
        id: r.get("id"),
        campaign_id: r.get("campaign_id"),
        grant_id: r.get("grant_id"),
        account_id: r.get("account_id"),
        account_name: r.get("account_name"),
        privileged: r.get("privileged"),
        system: SystemRef {
            slug: r.get("system_slug"),
            name: r.get("system_name"),
        },
        apps: apps::apps_from_json(r.get("apps")),
        holder: r
            .get::<Option<Uuid>, _>("h_id")
            .map(|_| person_ref_from(r, "h_")),
        reviewer: r
            .get::<Option<Uuid>, _>("v_id")
            .map(|_| person_ref_from(r, "v_")),
        entitlement: EntitlementSummary {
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
        },
        decision: Decision::parse(r.get::<String, _>("decision").as_str())
            .unwrap_or(Decision::Pending),
        decided_at: r.get("decided_at"),
        decided_by: r.get("decided_by"),
        note: r.get("note"),
        held: r.get("held"),
        since: r.get("since"),
    }
}

/// Items of a campaign, optionally only one reviewer's (`Some(None)` for
/// the unassigned ones) and only pending ones.
pub async fn campaign_items(
    pool: &PgPool,
    campaign_id: Uuid,
    reviewer: Option<Option<Uuid>>,
    pending_only: bool,
) -> sqlx::Result<Vec<ReviewItem>> {
    let (filter_reviewer, reviewer_id) = match reviewer {
        None => (false, None),
        Some(r) => (true, r),
    };
    let sql = format!(
        "{select} where i.campaign_id = $1
           and (not $2 or i.reviewer_id is not distinct from $3)
           and (not $4 or i.decision = 'pending')
         order by coalesce(h.display_name, a.display_name), s.slug, r.display_name, e.display_name",
        select = *ITEM_SELECT
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(campaign_id)
        .bind(filter_reviewer)
        .bind(reviewer_id)
        .bind(pending_only)
        .fetch_all(pool)
        .await?;
    Ok(rows.iter().map(item_from).collect())
}

/// Pending items across open campaigns for one reviewer.
pub async fn items_for_reviewer(pool: &PgPool, reviewer: Uuid) -> sqlx::Result<Vec<ReviewItem>> {
    let sql = format!(
        "{select} join review_campaign c on c.id = i.campaign_id
          where i.reviewer_id = $1 and i.decision = 'pending' and c.status = 'open'
          order by c.created_at, coalesce(h.display_name, a.display_name), s.slug, r.display_name, e.display_name", select = *ITEM_SELECT
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(reviewer)
        .fetch_all(pool)
        .await?;
    Ok(rows.iter().map(item_from).collect())
}

pub async fn item(pool: &PgPool, id: Uuid) -> sqlx::Result<Option<ReviewItem>> {
    let sql = format!("{select} where i.id = $1", select = *ITEM_SELECT);
    let row = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(id)
        .fetch_optional(pool)
        .await?;
    Ok(row.as_ref().map(item_from))
}

/// Records decisions on items of open campaigns. When `only_reviewer` is
/// given, only items assigned to that person change. Returns how many did.
pub async fn decide(
    pool: &PgPool,
    ids: &[Uuid],
    decision: Decision,
    note: Option<&str>,
    by: Uuid,
    only_reviewer: Option<Uuid>,
) -> sqlx::Result<usize> {
    let n = sqlx::query(
        "update review_item i set decision = $2::review_decision, decided_at = now(), decided_by = $3,
                note = coalesce($4, i.note)
           from review_campaign c
          where i.id = any($1) and c.id = i.campaign_id and c.status = 'open'
            and ($5::uuid is null or i.reviewer_id = $5)",
    )
    .bind(ids)
    .bind(decision.as_str())
    .bind(by)
    .bind(note)
    .bind(only_reviewer)
    .execute(pool)
    .await?
    .rows_affected();
    Ok(n as usize)
}

/// Pending review items waiting on a person, across open campaigns.
pub async fn pending_for(pool: &PgPool, reviewer: Uuid) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "select count(*) from review_item i join review_campaign c on c.id = i.campaign_id
          where i.reviewer_id = $1 and i.decision = 'pending' and c.status = 'open'",
    )
    .bind(reviewer)
    .fetch_one(pool)
    .await
}
