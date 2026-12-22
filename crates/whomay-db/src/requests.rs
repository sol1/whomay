//! Access requests and who must approve them.
//!
//! The policy: the target's manager approves, and so do the owners of
//! what is asked for. Nobody approves their own request; a requester who
//! is one of the approvers has approved by asking. When there is nobody
//! to ask, admins decide.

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
pub enum RequestStatus {
    Pending,
    Approved,
    Denied,
    Fulfilled,
    Cancelled,
}

impl RequestStatus {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "pending" => Some(Self::Pending),
            "approved" => Some(Self::Approved),
            "denied" => Some(Self::Denied),
            "fulfilled" => Some(Self::Fulfilled),
            "cancelled" => Some(Self::Cancelled),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalDecision {
    Pending,
    Approved,
    Denied,
}

impl ApprovalDecision {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "pending" => Some(Self::Pending),
            "approved" => Some(Self::Approved),
            "denied" => Some(Self::Denied),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct Approval {
    pub id: Uuid,
    /// `manager`, `owner` or `admin`.
    pub role: String,
    /// Who must decide; none means any admin.
    pub approver: Option<PersonRef>,
    pub decision: ApprovalDecision,
    #[serde(with = "time::serde::rfc3339::option")]
    pub decided_at: Option<OffsetDateTime>,
    pub decided_by: Option<String>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct Request {
    pub id: Uuid,
    pub status: RequestStatus,
    /// Who the access is for.
    pub person: PersonRef,
    /// Their account in the system, when they have one.
    pub account_id: Option<Uuid>,
    pub account_name: Option<String>,
    /// `regular`, `privileged` or `service`.
    pub account_classification: Option<String>,
    pub entitlement: EntitlementSummary,
    pub system: SystemRef,
    /// The apps the entitlement leads to, when any is defined over it.
    pub apps: Vec<AppRef>,
    pub justification: String,
    pub requested_by: String,
    pub requested_by_id: Uuid,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub decided_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub fulfilled_at: Option<OffsetDateTime>,
    /// `manual` or `connector`.
    pub fulfilment: Option<String>,
    pub error: Option<String>,
    /// Whether a sync has seen the account hold the entitlement.
    pub granted: bool,
    /// Whomay may grant this itself: the system allows provisioning.
    pub provisionable: bool,
    pub approvals: Vec<Approval>,
}

static REQUEST_SELECT: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    REQUEST_SELECT_TEMPLATE.replace("{ENTITLEMENT_APPS}", &apps::apps_from_entitlement("e.id"))
});

const REQUEST_SELECT_TEMPLATE: &str = "
    select q.id, q.status::text as status, q.account_id, a.display_name as account_name,
           a.classification as account_classification,
           q.justification, q.created_at, q.decided_at, q.fulfilled_at, q.fulfilment, q.error,
           q.requested_by as requested_by_id, u.username as requested_by,
           s.slug as system_slug, s.name as system_name, s.provisioning,
           p.id as p_id, p.display_name as p_display_name, p.primary_email as p_primary_email,
           p.title as p_title, p.status::text as p_status,
           e.id as entitlement_id, e.external_id as entitlement_external_id, e.slug as entitlement_slug, e.display_name as entitlement_name,
           e.purpose::text as purpose,
           r.id as resource_id, rt.slug as resource_type, rt.traits as resource_traits,
           r.external_id as resource_external_id, r.display_name as resource_name,
           exists (select 1 from access_grant g where g.entitlement_id = e.id and g.principal_kind = 'account'
                     and g.principal_id = q.account_id and upper_inf(g.validity)) as granted,
           {ENTITLEMENT_APPS} as apps
      from access_request q
      join identity p on p.id = q.identity_id
      join entitlement e on e.id = q.entitlement_id
      join resource r on r.id = e.resource_id
      join resource_type rt on rt.id = r.resource_type_id
      join system s on s.id = r.system_id
      join app_user u on u.id = q.requested_by
      left join account a on a.id = q.account_id
";

fn request_from(r: &sqlx::postgres::PgRow) -> Request {
    Request {
        id: r.get("id"),
        status: RequestStatus::parse(r.get::<String, _>("status").as_str())
            .unwrap_or(RequestStatus::Pending),
        person: person_ref_from(r, "p_"),
        account_id: r.get("account_id"),
        account_name: r.get("account_name"),
        account_classification: r.get("account_classification"),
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
        system: SystemRef {
            slug: r.get("system_slug"),
            name: r.get("system_name"),
        },
        apps: apps::apps_from_json(r.get("apps")),
        justification: r.get("justification"),
        requested_by: r.get("requested_by"),
        requested_by_id: r.get("requested_by_id"),
        created_at: r.get("created_at"),
        decided_at: r.get("decided_at"),
        fulfilled_at: r.get("fulfilled_at"),
        fulfilment: r.get("fulfilment"),
        error: r.get("error"),
        granted: r.get("granted"),
        provisionable: r.get("provisioning"),
        approvals: vec![],
    }
}

async fn approvals(pool: &PgPool, request_id: Uuid) -> sqlx::Result<Vec<Approval>> {
    let rows = sqlx::query(
        "select ap.id, ap.role, ap.decision::text as decision, ap.decided_at, ap.note, u.username as decided_by,
                v.id as v_id, v.display_name as v_display_name, v.primary_email as v_primary_email,
                v.title as v_title, v.status::text as v_status
           from request_approval ap
           left join identity v on v.id = ap.approver_id
           left join app_user u on u.id = ap.decided_by
          where ap.request_id = $1 order by ap.role, v.display_name",
    )
    .bind(request_id)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .iter()
        .map(|r| Approval {
            id: r.get("id"),
            role: r.get("role"),
            approver: r
                .get::<Option<Uuid>, _>("v_id")
                .map(|_| person_ref_from(r, "v_")),
            decision: ApprovalDecision::parse(r.get::<String, _>("decision").as_str())
                .unwrap_or(ApprovalDecision::Pending),
            decided_at: r.get("decided_at"),
            decided_by: r.get("decided_by"),
            note: r.get("note"),
        })
        .collect())
}

async fn with_approvals(pool: &PgPool, mut requests: Vec<Request>) -> sqlx::Result<Vec<Request>> {
    for r in &mut requests {
        r.approvals = approvals(pool, r.id).await?;
    }
    Ok(requests)
}

pub async fn request(pool: &PgPool, id: Uuid) -> sqlx::Result<Option<Request>> {
    let sql = format!("{select} where q.id = $1", select = *REQUEST_SELECT);
    let row = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(id)
        .fetch_optional(pool)
        .await?;
    match row {
        Some(r) => Ok(with_approvals(pool, vec![request_from(&r)]).await?.pop()),
        None => Ok(None),
    }
}

/// Which requests to list.
#[derive(Debug, Clone, Copy)]
pub enum Scope {
    /// Everything in the organisation.
    All,
    /// Requests for this person or made by this user.
    Mine { person: Option<Uuid>, user: Uuid },
}

pub async fn list(pool: &PgPool, org_id: Uuid, scope: Scope) -> sqlx::Result<Vec<Request>> {
    let (person, user, all) = match scope {
        Scope::All => (None, None, true),
        Scope::Mine { person, user } => (person, Some(user), false),
    };
    let sql = format!(
        "{select} where s.org_id = $1
           and ($2 or q.identity_id is not distinct from $3 or q.requested_by = $4)
         order by (q.status = 'pending') desc, (q.status = 'approved') desc, q.created_at desc",
        select = *REQUEST_SELECT
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(org_id)
        .bind(all)
        .bind(person)
        .bind(user)
        .fetch_all(pool)
        .await?;
    with_approvals(pool, rows.iter().map(request_from).collect()).await
}

/// Requests with an approval waiting on this person.
pub async fn awaiting(pool: &PgPool, approver: Uuid) -> sqlx::Result<Vec<Request>> {
    let sql = format!(
        "{select} where q.status = 'pending'
           and exists (select 1 from request_approval ap where ap.request_id = q.id
                         and ap.approver_id = $1 and ap.decision = 'pending')
         order by q.created_at",
        select = *REQUEST_SELECT
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(approver)
        .fetch_all(pool)
        .await?;
    with_approvals(pool, rows.iter().map(request_from).collect()).await
}

/// Pending requests with an approval that only admins can give.
pub async fn awaiting_admins(pool: &PgPool, org_id: Uuid) -> sqlx::Result<Vec<Request>> {
    let sql = format!(
        "{select} where s.org_id = $1 and q.status = 'pending'
           and exists (select 1 from request_approval ap where ap.request_id = q.id
                         and ap.approver_id is null and ap.decision = 'pending')
         order by q.created_at",
        select = *REQUEST_SELECT
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(org_id)
        .fetch_all(pool)
        .await?;
    with_approvals(pool, rows.iter().map(request_from).collect()).await
}

/// Who would have to approve a request for `identity_id` to get
/// `entitlement_id`: (role, approver). Empty means admins.
pub async fn approvers_for(
    pool: &PgPool,
    identity_id: Uuid,
    entitlement_id: Uuid,
) -> sqlx::Result<Vec<(String, Uuid)>> {
    let mut out: Vec<(String, Uuid)> = Vec::new();
    let manager: Option<Uuid> = sqlx::query_scalar("select manager_id from identity where id = $1")
        .bind(identity_id)
        .fetch_optional(pool)
        .await?
        .flatten();
    if let Some(m) = manager {
        out.push(("manager".into(), m));
    }
    for owner in crate::owners::entitlement_owners(pool, entitlement_id).await? {
        let id = owner.person.id;
        if id != identity_id && !out.iter().any(|(_, a)| *a == id) {
            out.push(("owner".into(), id));
        }
    }
    Ok(out)
}

/// Opens a request. `requester_person` is the person the requesting user
/// is, if known: their own approval, if one is needed, is given by asking.
/// The person's current accounts in the entitlement's system, regular
/// ones first.
pub async fn candidate_accounts(
    pool: &PgPool,
    identity_id: Uuid,
    entitlement_id: Uuid,
) -> sqlx::Result<Vec<(Uuid, String, Option<String>)>> {
    let rows = sqlx::query(
        "select a.id, a.display_name, a.classification from account a
           join entitlement e on e.id = $2
           join resource r on r.id = e.resource_id
          where a.identity_id = $1 and a.system_id = r.system_id and upper_inf(a.validity)
          order by (a.classification = 'privileged'), lower(a.validity)",
    )
    .bind(identity_id)
    .bind(entitlement_id)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .iter()
        .map(|r| (r.get("id"), r.get("display_name"), r.get("classification")))
        .collect())
}

#[allow(clippy::too_many_arguments)]
pub async fn create(
    pool: &PgPool,
    org_id: Uuid,
    identity_id: Uuid,
    account_id: Option<Uuid>,
    entitlement_id: Uuid,
    justification: &str,
    requested_by: Uuid,
    requester_person: Option<Uuid>,
) -> sqlx::Result<Request> {
    // Without a choice, the regular account comes first.
    let account_id = match account_id {
        Some(a) => Some(a),
        None => candidate_accounts(pool, identity_id, entitlement_id)
            .await?
            .first()
            .map(|(id, _, _)| *id),
    };
    let mut tx = pool.begin().await?;
    let id: Uuid = sqlx::query_scalar(
        "insert into access_request (org_id, identity_id, account_id, entitlement_id, justification, requested_by)
         values ($1, $2, $3, $4, $5, $6) returning id",
    )
    .bind(org_id)
    .bind(identity_id)
    .bind(account_id)
    .bind(entitlement_id)
    .bind(justification)
    .bind(requested_by)
    .fetch_one(&mut *tx)
    .await?;
    let approvers = approvers_for(pool, identity_id, entitlement_id).await?;
    if approvers.is_empty() {
        sqlx::query("insert into request_approval (request_id, role) values ($1, 'admin')")
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    let mut all_approved = !approvers.is_empty();
    for (role, approver) in approvers {
        let self_approved = requester_person == Some(approver);
        if !self_approved {
            all_approved = false;
        }
        sqlx::query(
            "insert into request_approval (request_id, role, approver_id, decision, decided_at, decided_by, note)
             values ($1, $2, $3, $4::approval_decision, case when $4 = 'approved' then now() end,
                     case when $4 = 'approved' then $5 end, case when $4 = 'approved' then 'approved by asking' end)",
        )
        .bind(id)
        .bind(&role)
        .bind(approver)
        .bind(if self_approved { "approved" } else { "pending" })
        .bind(requested_by)
        .execute(&mut *tx)
        .await?;
    }
    if all_approved {
        sqlx::query(
            "update access_request set status = 'approved', decided_at = now() where id = $1",
        )
        .bind(id)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    if all_approved {
        crate::notify::request_settled(pool, id).await?;
    } else {
        crate::notify::request_opened(pool, id).await?;
    }
    request(pool, id).await.map(|r| r.expect("just created"))
}

/// Records one approval decision and settles the request: denied as soon
/// as anyone denies, approved once every approval is in. When
/// `only_approver` is given, only an approval assigned to that person
/// changes; when `admin` is set, an unassigned approval may be given too.
/// Returns whether anything changed.
pub async fn decide(
    pool: &PgPool,
    request_id: Uuid,
    approve: bool,
    note: Option<&str>,
    by: Uuid,
    only_approver: Option<Uuid>,
    admin: bool,
) -> sqlx::Result<bool> {
    let mut tx = pool.begin().await?;
    let decision = if approve { "approved" } else { "denied" };
    let changed = sqlx::query(
        "update request_approval ap set decision = $2::approval_decision, decided_at = now(), decided_by = $3, note = $4
           from access_request q
          where ap.request_id = $1 and q.id = ap.request_id and q.status = 'pending' and ap.decision = 'pending'
            and (($5::uuid is not null and ap.approver_id = $5) or ($6 and ap.approver_id is null))",
    )
    .bind(request_id)
    .bind(decision)
    .bind(by)
    .bind(note)
    .bind(only_approver)
    .bind(admin)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if changed == 0 {
        tx.rollback().await?;
        return Ok(false);
    }
    sqlx::query(
        "update access_request q set
            status = case
                when exists (select 1 from request_approval ap where ap.request_id = q.id and ap.decision = 'denied') then 'denied'::request_status
                when not exists (select 1 from request_approval ap where ap.request_id = q.id and ap.decision = 'pending') then 'approved'::request_status
                else q.status end,
            decided_at = case
                when not exists (select 1 from request_approval ap where ap.request_id = q.id and ap.decision = 'pending')
                  or exists (select 1 from request_approval ap where ap.request_id = q.id and ap.decision = 'denied')
                then now() else q.decided_at end
          where q.id = $1 and q.status = 'pending'",
    )
    .bind(request_id)
    .execute(&mut *tx)
    .await?;
    let settled: bool = sqlx::query_scalar(
        "select status in ('approved', 'denied') from access_request where id = $1",
    )
    .bind(request_id)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    if settled {
        crate::notify::request_settled(pool, request_id).await?;
    }
    Ok(true)
}

/// Marks an approved request fulfilled, by hand or by the connector.
pub async fn fulfilled(pool: &PgPool, request_id: Uuid, by: Uuid, how: &str) -> sqlx::Result<bool> {
    let n = sqlx::query(
        "update access_request set status = 'fulfilled', fulfilled_at = now(), fulfilled_by = $2,
                fulfilment = $3, error = null
          where id = $1 and status = 'approved'",
    )
    .bind(request_id)
    .bind(by)
    .bind(how)
    .execute(pool)
    .await?
    .rows_affected();
    if n > 0 {
        crate::notify::request_settled(pool, request_id).await?;
    }
    Ok(n > 0)
}

/// Records that provisioning failed; the request stays approved.
pub async fn failed(pool: &PgPool, request_id: Uuid, error: &str) -> sqlx::Result<()> {
    sqlx::query("update access_request set error = $2 where id = $1")
        .bind(request_id)
        .bind(error)
        .execute(pool)
        .await?;
    Ok(())
}

/// Withdraws a request that is not yet fulfilled or denied.
pub async fn cancel(
    pool: &PgPool,
    request_id: Uuid,
    only_requested_by: Option<Uuid>,
) -> sqlx::Result<bool> {
    let n = sqlx::query(
        "update access_request set status = 'cancelled', decided_at = coalesce(decided_at, now())
          where id = $1 and status in ('pending', 'approved')
            and ($2::uuid is null or requested_by = $2)",
    )
    .bind(request_id)
    .bind(only_requested_by)
    .execute(pool)
    .await?
    .rows_affected();
    Ok(n > 0)
}

pub async fn awaiting_count(pool: &PgPool, approver: Uuid) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "select count(*) from request_approval ap join access_request q on q.id = ap.request_id
          where ap.approver_id = $1 and ap.decision = 'pending' and q.status = 'pending'",
    )
    .bind(approver)
    .fetch_one(pool)
    .await
}
