//! Read queries and the few writes the API and CLI need directly. Sync
//! ingest lives in `whomay-sync`.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{PgPool, Row};
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct SystemRow {
    pub id: Uuid,
    pub org_id: Uuid,
    pub slug: String,
    pub name: String,
    /// Connector that observes it, e.g. `baton-jumpcloud`.
    pub connector: Option<String>,
    /// Non-secret connector configuration.
    pub config: Value,
    /// Accounts here create and maintain people (identities).
    pub identity_source: bool,
    /// Whomay may grant and revoke here through the connector.
    pub provisioning: bool,
    /// Seconds between scheduled syncs; `None` means manual only.
    pub sync_interval_secs: Option<i32>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub next_sync_at: Option<OffsetDateTime>,
}

/// What the API and CLI give to create or change a system.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct SystemInput {
    pub slug: String,
    pub name: String,
    pub connector: Option<String>,
    pub config: Value,
    #[serde(default)]
    pub identity_source: bool,
    #[serde(default)]
    pub provisioning: bool,
    pub sync_interval_secs: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct SyncRunRow {
    pub id: Uuid,
    pub system_id: Uuid,
    #[serde(with = "time::serde::rfc3339")]
    pub started_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub finished_at: Option<OffsetDateTime>,
    /// `running`, `succeeded` or `failed`.
    pub status: String,
    pub stats: Value,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct SystemSummary {
    #[serde(flatten)]
    pub system: SystemRow,
    pub last_sync: Option<SyncRunRow>,
    /// When the last successful sync finished.
    #[serde(with = "time::serde::rfc3339::option")]
    pub last_success_at: Option<OffsetDateTime>,
    pub accounts: i64,
    pub grants: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct AccountRow {
    pub id: Uuid,
    pub system_id: Uuid,
    pub resource_id: Option<Uuid>,
    /// `None` until correlated to an identity: an orphan.
    pub identity_id: Option<Uuid>,
    pub external_id: String,
    pub display_name: String,
    pub attrs: Value,
    /// `regular`, `privileged` or `service`; unknown until classified.
    pub classification: Option<String>,
    /// `rule` or `manual`.
    pub classification_source: Option<String>,
    /// When whomay first saw this version of the account.
    #[serde(with = "time::serde::rfc3339")]
    pub since: OffsetDateTime,
}

/// Enough of a system to link to it.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct SystemRef {
    pub slug: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ResourceRow {
    pub id: Uuid,
    pub system_id: Uuid,
    pub resource_type: String,
    pub resource_type_name: String,
    pub external_id: String,
    pub display_name: String,
    pub parent_id: Option<Uuid>,
    pub attrs: Value,
    /// Current entitlements on the resource.
    pub entitlements: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub since: OffsetDateTime,
}

/// One search result: an account or a resource somewhere.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct SearchHit {
    /// `account` or `resource`.
    pub kind: String,
    pub id: Uuid,
    pub display_name: String,
    /// Login or email for an account; the resource type for a resource.
    pub detail: String,
    pub system: SystemRef,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ResourceSummary {
    pub id: Uuid,
    pub resource_type: String,
    /// The resource type's traits: `user`, `group`, `role`, `app`, …
    pub traits: Vec<String>,
    pub external_id: String,
    pub display_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct EntitlementSummary {
    pub id: Uuid,
    /// The source's own identifier for it; what an app backing names.
    pub external_id: String,
    pub slug: String,
    pub display_name: String,
    pub purpose: String,
    pub resource: ResourceSummary,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct PrincipalSummary {
    /// `account`, `identity` or `entitlement`.
    pub kind: String,
    pub id: Uuid,
    pub display_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct GrantRow {
    pub id: Uuid,
    pub status: String,
    pub provenance: String,
    pub entitlement: EntitlementSummary,
    pub principal: PrincipalSummary,
    #[serde(with = "time::serde::rfc3339")]
    pub since: OffsetDateTime,
}

const SYSTEM_COLUMNS: &str = "id, org_id, slug, name, connector, config, identity_source, provisioning, sync_interval_secs, next_sync_at";

fn system_from(row: &sqlx::postgres::PgRow) -> SystemRow {
    SystemRow {
        id: row.get("id"),
        org_id: row.get("org_id"),
        slug: row.get("slug"),
        name: row.get("name"),
        connector: row.get("connector"),
        config: row.get("config"),
        identity_source: row.get("identity_source"),
        provisioning: row.get("provisioning"),
        sync_interval_secs: row.get("sync_interval_secs"),
        next_sync_at: row.get("next_sync_at"),
    }
}

fn sync_run_from(row: &sqlx::postgres::PgRow) -> SyncRunRow {
    SyncRunRow {
        id: row.get("id"),
        system_id: row.get("system_id"),
        started_at: row.get("started_at"),
        finished_at: row.get("finished_at"),
        status: row.get("status"),
        stats: row.get("stats"),
        error: row.get("error"),
    }
}

pub async fn default_org_id(pool: &PgPool) -> sqlx::Result<Uuid> {
    sqlx::query_scalar("select id from org where slug = 'default'")
        .fetch_one(pool)
        .await
}

pub async fn system_by_slug(pool: &PgPool, slug: &str) -> sqlx::Result<Option<SystemRow>> {
    let sql = format!("select {SYSTEM_COLUMNS} from system where slug = $1");
    let row = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(slug)
        .fetch_optional(pool)
        .await?;
    Ok(row.as_ref().map(system_from))
}

/// Creates the system or updates everything but its slug. A new or changed
/// interval schedules the next run from now.
pub async fn upsert_system(
    pool: &PgPool,
    org_id: Uuid,
    input: &SystemInput,
) -> sqlx::Result<SystemRow> {
    let sql = format!(
        "insert into system (org_id, slug, name, connector, config, identity_source, provisioning, sync_interval_secs, next_sync_at)
         values ($1, $2, $3, $4, $5, $6, $8, $7, case when $7::int is null then null else now() end)
         on conflict (org_id, slug) do update
             set name = excluded.name, connector = excluded.connector, config = excluded.config,
                 identity_source = excluded.identity_source, provisioning = excluded.provisioning,
                 sync_interval_secs = excluded.sync_interval_secs,
                 next_sync_at = case
                     when excluded.sync_interval_secs is null then null
                     when system.sync_interval_secs is distinct from excluded.sync_interval_secs
                         then now() + make_interval(secs => excluded.sync_interval_secs)
                     else system.next_sync_at end
         returning {SYSTEM_COLUMNS}"
    );
    let row = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(org_id)
        .bind(&input.slug)
        .bind(&input.name)
        .bind(&input.connector)
        .bind(&input.config)
        .bind(input.identity_source)
        .bind(input.sync_interval_secs)
        .bind(input.provisioning)
        .fetch_one(pool)
        .await?;
    Ok(system_from(&row))
}

/// Systems whose scheduled time has come. Claims them by moving
/// `next_sync_at` forward one interval, so a second scheduler would not
/// start the same run.
pub async fn claim_due_systems(pool: &PgPool) -> sqlx::Result<Vec<SystemRow>> {
    let sql = format!(
        "update system set next_sync_at = now() + make_interval(secs => sync_interval_secs)
          where sync_interval_secs is not null and (next_sync_at is null or next_sync_at <= now())
          returning {SYSTEM_COLUMNS}"
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .fetch_all(pool)
        .await?;
    Ok(rows.iter().map(system_from).collect())
}

pub async fn identity_source_systems(pool: &PgPool, org_id: Uuid) -> sqlx::Result<Vec<SystemRow>> {
    let sql = format!(
        "select {SYSTEM_COLUMNS} from system where org_id = $1 and identity_source order by slug"
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(org_id)
        .fetch_all(pool)
        .await?;
    Ok(rows.iter().map(system_from).collect())
}

pub async fn list_systems(pool: &PgPool) -> sqlx::Result<Vec<SystemSummary>> {
    let rows = sqlx::query(
        "select s.id, s.org_id, s.slug, s.name, s.connector, s.config, s.identity_source, s.provisioning,
                s.sync_interval_secs, s.next_sync_at,
                (select max(finished_at) from sync_run r where r.system_id = s.id and r.status = 'succeeded') as last_success_at,
                (select count(*) from account a where a.system_id = s.id and upper_inf(a.validity)) as accounts,
                (select count(*) from access_grant g
                    join entitlement e on e.id = g.entitlement_id
                    join resource r on r.id = e.resource_id
                  where r.system_id = s.id and upper_inf(g.validity)) as grants
           from system s order by s.slug",
    )
    .fetch_all(pool)
    .await?;
    let mut out = Vec::with_capacity(rows.len());
    for row in &rows {
        let system = system_from(row);
        let last_sync = list_sync_runs(pool, system.id, 1).await?.into_iter().next();
        out.push(SystemSummary {
            accounts: row.get("accounts"),
            grants: row.get("grants"),
            last_success_at: row.get("last_success_at"),
            system,
            last_sync,
        });
    }
    Ok(out)
}

pub async fn list_sync_runs(
    pool: &PgPool,
    system_id: Uuid,
    limit: i64,
) -> sqlx::Result<Vec<SyncRunRow>> {
    let rows = sqlx::query(
        "select id, system_id, started_at, finished_at, status, stats, error
           from sync_run where system_id = $1 order by started_at desc limit $2",
    )
    .bind(system_id)
    .bind(limit)
    .fetch_all(pool)
    .await?;
    Ok(rows.iter().map(sync_run_from).collect())
}

pub async fn list_accounts(pool: &PgPool, system_id: Uuid) -> sqlx::Result<Vec<AccountRow>> {
    let rows = sqlx::query(
        "select id, system_id, resource_id, identity_id, external_id, display_name, attrs,
                classification, classification_source, lower(validity) as since
           from account where system_id = $1 and upper_inf(validity)
          order by display_name",
    )
    .bind(system_id)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .iter()
        .map(|r| AccountRow {
            id: r.get("id"),
            system_id: r.get("system_id"),
            resource_id: r.get("resource_id"),
            identity_id: r.get("identity_id"),
            external_id: r.get("external_id"),
            display_name: r.get("display_name"),
            attrs: r.get("attrs"),
            classification: r.get("classification"),
            classification_source: r.get("classification_source"),
            since: r.get("since"),
        })
        .collect())
}

pub async fn account(pool: &PgPool, id: Uuid) -> sqlx::Result<Option<AccountRow>> {
    let row = sqlx::query(
        "select id, system_id, resource_id, identity_id, external_id, display_name, attrs,
                classification, classification_source, lower(validity) as since
           from account where id = $1",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|r| AccountRow {
        id: r.get("id"),
        system_id: r.get("system_id"),
        resource_id: r.get("resource_id"),
        identity_id: r.get("identity_id"),
        external_id: r.get("external_id"),
        display_name: r.get("display_name"),
        attrs: r.get("attrs"),
        classification: r.get("classification"),
        classification_source: r.get("classification_source"),
        since: r.get("since"),
    }))
}

const GRANT_SELECT: &str = "
    select g.id, g.status::text as status, g.provenance::text as provenance,
           lower(g.validity) as since,
           g.principal_kind::text as principal_kind, g.principal_id,
           coalesce(pa.display_name, pi.display_name,
                    pe.display_name || ' of ' || per.display_name, '?') as principal_name,
           e.id as entitlement_id, e.external_id as entitlement_external_id, e.slug as entitlement_slug,
           e.display_name as entitlement_name, e.purpose::text as purpose,
           r.id as resource_id, rt.slug as resource_type, rt.traits as resource_traits,
           r.external_id as resource_external_id, r.display_name as resource_name
      from access_grant g
      join entitlement e on e.id = g.entitlement_id
      join resource r on r.id = e.resource_id
      join resource_type rt on rt.id = r.resource_type_id
      left join account pa on g.principal_kind = 'account' and pa.id = g.principal_id
      left join identity pi on g.principal_kind = 'identity' and pi.id = g.principal_id
      left join entitlement pe on g.principal_kind = 'entitlement' and pe.id = g.principal_id
      left join resource per on per.id = pe.resource_id
";

fn grant_from(r: &sqlx::postgres::PgRow) -> GrantRow {
    GrantRow {
        id: r.get("id"),
        status: r.get("status"),
        provenance: r.get("provenance"),
        since: r.get("since"),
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
        principal: PrincipalSummary {
            kind: r.get("principal_kind"),
            id: r.get("principal_id"),
            display_name: r.get("principal_name"),
        },
    }
}

/// Current grants in a system, newest first.
pub async fn list_grants(
    pool: &PgPool,
    system_id: Uuid,
    limit: i64,
) -> sqlx::Result<Vec<GrantRow>> {
    let sql = format!(
        "{GRANT_SELECT} where r.system_id = $1 and upper_inf(g.validity)
         order by lower(g.validity) desc, g.id limit $2"
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(system_id)
        .bind(limit)
        .fetch_all(pool)
        .await?;
    Ok(rows.iter().map(grant_from).collect())
}

/// Every current grant in a system, as the domain model sees them, for the
/// derivation engine.
pub async fn current_grants(pool: &PgPool, system_id: Uuid) -> sqlx::Result<Vec<GrantRow>> {
    let sql = format!("{GRANT_SELECT} where r.system_id = $1 and upper_inf(g.validity)");
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(system_id)
        .fetch_all(pool)
        .await?;
    Ok(rows.iter().map(grant_from).collect())
}

impl GrantRow {
    /// The domain-model grant for this row.
    pub fn to_core(&self) -> Option<whomay_core::Grant> {
        use whomay_core::*;
        let principal = match self.principal.kind.as_str() {
            "account" => Principal::Account(AccountId::from(self.principal.id)),
            "identity" => Principal::Identity(IdentityId::from(self.principal.id)),
            "entitlement" => Principal::Entitlement(EntitlementId::from(self.principal.id)),
            _ => return None,
        };
        let status = match self.status.as_str() {
            "observed" => GrantStatus::Observed,
            "intended" => GrantStatus::Intended,
            "pending" => GrantStatus::Pending,
            "revoked" => GrantStatus::Revoked,
            _ => return None,
        };
        Some(Grant {
            id: GrantId::from(self.id),
            entitlement_id: EntitlementId::from(self.entitlement.id),
            principal,
            status,
            provenance: Provenance::Unknown,
            sync_run_id: None,
            validity: Validity::starting(self.since),
            recorded_at: self.since,
        })
    }
}

pub async fn system_by_id(pool: &PgPool, id: Uuid) -> sqlx::Result<Option<SystemRow>> {
    let sql = format!("select {SYSTEM_COLUMNS} from system where id = $1");
    let row = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(id)
        .fetch_optional(pool)
        .await?;
    Ok(row.as_ref().map(system_from))
}

const RESOURCE_SELECT: &str = "
    select r.id, r.system_id, rt.slug as resource_type, rt.name as resource_type_name,
           r.external_id, r.display_name, r.parent_id, r.attrs, lower(r.validity) as since,
           (select count(*) from entitlement e where e.resource_id = r.id and upper_inf(e.validity)) as entitlements
      from resource r join resource_type rt on rt.id = r.resource_type_id
";

fn resource_from(r: &sqlx::postgres::PgRow) -> ResourceRow {
    ResourceRow {
        id: r.get("id"),
        system_id: r.get("system_id"),
        resource_type: r.get("resource_type"),
        resource_type_name: r.get("resource_type_name"),
        external_id: r.get("external_id"),
        display_name: r.get("display_name"),
        parent_id: r.get("parent_id"),
        attrs: r.get("attrs"),
        entitlements: r.get("entitlements"),
        since: r.get("since"),
    }
}

/// Current resources in a system, optionally of one type.
pub async fn list_resources(
    pool: &PgPool,
    system_id: Uuid,
    resource_type: Option<&str>,
) -> sqlx::Result<Vec<ResourceRow>> {
    let sql = format!(
        "{RESOURCE_SELECT} where r.system_id = $1 and upper_inf(r.validity)
           and ($2::text is null or rt.slug = $2)
         order by rt.slug, r.display_name"
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(system_id)
        .bind(resource_type)
        .fetch_all(pool)
        .await?;
    Ok(rows.iter().map(resource_from).collect())
}

pub async fn resource(pool: &PgPool, id: Uuid) -> sqlx::Result<Option<ResourceRow>> {
    let sql = format!("{RESOURCE_SELECT} where r.id = $1");
    let row = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(id)
        .fetch_optional(pool)
        .await?;
    Ok(row.as_ref().map(resource_from))
}

/// Current entitlements on a resource.
pub async fn resource_entitlements(
    pool: &PgPool,
    resource_id: Uuid,
) -> sqlx::Result<Vec<EntitlementSummary>> {
    let rows = sqlx::query(
        "select e.id, e.external_id as entitlement_external_id, e.slug, e.display_name, e.purpose::text as purpose,
                r.id as resource_id, rt.slug as resource_type, rt.traits as resource_traits,
                r.external_id, r.display_name as resource_name
           from entitlement e
           join resource r on r.id = e.resource_id
           join resource_type rt on rt.id = r.resource_type_id
          where e.resource_id = $1 and upper_inf(e.validity)
          order by e.purpose, e.display_name",
    )
    .bind(resource_id)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .iter()
        .map(|r| EntitlementSummary {
            id: r.get("id"),
            external_id: r.get("entitlement_external_id"),
            slug: r.get("slug"),
            display_name: r.get("display_name"),
            purpose: r.get("purpose"),
            resource: ResourceSummary {
                id: r.get("resource_id"),
                resource_type: r.get("resource_type"),
                traits: r.get("resource_traits"),
                external_id: r.get("external_id"),
                display_name: r.get("resource_name"),
            },
        })
        .collect())
}

/// Accounts and resources whose name, identifier, login or email contains
/// the query, case-insensitively.
pub async fn search(pool: &PgPool, query: &str, limit: i64) -> sqlx::Result<Vec<SearchHit>> {
    let pattern = format!("%{}%", query.replace('%', "\\%").replace('_', "\\_"));
    let rows = sqlx::query(
        "select 'account' as kind, a.id, a.display_name,
                coalesce(a.attrs->>'primary_email', a.attrs->>'login', a.external_id) as detail,
                s.slug as system_slug, s.name as system_name
           from account a join system s on s.id = a.system_id
          where upper_inf(a.validity)
            and (a.display_name ilike $1 or a.external_id ilike $1
                 or a.attrs->>'login' ilike $1 or a.attrs->>'primary_email' ilike $1)
          order by a.display_name limit $2",
    )
    .bind(&pattern)
    .bind(limit)
    .fetch_all(pool)
    .await?;
    let mut hits: Vec<SearchHit> = rows.iter().map(hit_from).collect();
    let rows = sqlx::query(
        "select 'resource' as kind, r.id, r.display_name, rt.name as detail,
                s.slug as system_slug, s.name as system_name
           from resource r
           join resource_type rt on rt.id = r.resource_type_id
           join system s on s.id = r.system_id
          where upper_inf(r.validity) and not (rt.traits @> array['user'])
            and (r.display_name ilike $1 or r.external_id ilike $1)
          order by r.display_name limit $2",
    )
    .bind(&pattern)
    .bind(limit)
    .fetch_all(pool)
    .await?;
    hits.extend(rows.iter().map(hit_from));
    let rows = sqlx::query(
        "select 'person' as kind, i.id, i.display_name, coalesce(i.primary_email, i.status::text) as detail,
                '' as system_slug, '' as system_name
           from identity i
          where upper_inf(i.validity) and (i.display_name ilike $1 or i.primary_email ilike $1)
          order by i.display_name limit $2",
    )
    .bind(&pattern)
    .bind(limit)
    .fetch_all(pool)
    .await?;
    let people: Vec<SearchHit> = rows.iter().map(hit_from).collect();
    hits.splice(0..0, people);
    Ok(hits)
}

fn hit_from(r: &sqlx::postgres::PgRow) -> SearchHit {
    SearchHit {
        kind: r.get("kind"),
        id: r.get("id"),
        display_name: r.get("display_name"),
        detail: r.get("detail"),
        system: SystemRef {
            slug: r.get("system_slug"),
            name: r.get("system_name"),
        },
    }
}

/// A person (identity) as the console lists them.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct PersonRow {
    pub id: Uuid,
    pub display_name: String,
    pub primary_email: Option<String>,
    /// `person`, `service` or `bot`.
    pub kind: String,
    /// `active`, `suspended` or `deprovisioned`.
    pub status: String,
    /// The identity source the person came from, when they were created
    /// from an account there.
    pub source_system: Option<SystemRef>,
    /// Current accounts linked to this person, across systems.
    pub accounts: i64,
    /// Current accounts in systems other than the source: what a leaver
    /// still holds.
    pub other_accounts: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub since: OffsetDateTime,
    #[serde(flatten)]
    pub profile: crate::org::Profile,
    /// Who they report to now.
    pub manager: Option<crate::org::PersonRef>,
    /// Where that line came from: the identity source, or set by hand.
    pub manager_source: Option<crate::org::LineSource>,
    /// People reporting to them now.
    pub reports: i64,
    /// Current accounts classified privileged.
    pub privileged_accounts: i64,
    /// Set when this person was folded into another; the row is closed.
    pub merged_into: Option<Uuid>,
}

const PERSON_SELECT: &str = "
    select i.id, i.display_name, i.primary_email, i.kind::text as kind, i.status::text as status,
           ss.slug as source_slug, ss.name as source_name, lower(i.validity) as since,
           (select count(*) from account a where a.identity_id = i.id and upper_inf(a.validity)) as accounts,
           (select count(*) from account a where a.identity_id = i.id and upper_inf(a.validity)
               and (i.source_system_id is null or a.system_id <> i.source_system_id)) as other_accounts,
           i.title, i.department, i.employee_type, i.employee_id, i.location, i.starts_at,
           i.manager_source, i.merged_into,
           m.id as m_id, m.display_name as m_display_name, m.primary_email as m_primary_email,
           m.title as m_title, m.status::text as m_status,
           (select count(*) from identity r where r.manager_id = i.id and upper_inf(r.validity)) as reports,
           (select count(*) from account a where a.identity_id = i.id and upper_inf(a.validity)
               and a.classification = 'privileged') as privileged_accounts
      from identity i
      left join system ss on ss.id = i.source_system_id
      left join identity m on m.id = i.manager_id
";

fn person_from(r: &sqlx::postgres::PgRow) -> PersonRow {
    let source_slug: Option<String> = r.get("source_slug");
    PersonRow {
        id: r.get("id"),
        display_name: r.get("display_name"),
        primary_email: r.get("primary_email"),
        kind: r.get("kind"),
        status: r.get("status"),
        source_system: source_slug.map(|slug| SystemRef {
            slug,
            name: r.get("source_name"),
        }),
        accounts: r.get("accounts"),
        other_accounts: r.get("other_accounts"),
        since: r.get("since"),
        profile: crate::org::Profile {
            title: r.get("title"),
            department: r.get("department"),
            employee_type: r.get("employee_type"),
            employee_id: r.get("employee_id"),
            location: r.get("location"),
            starts_at: r
                .get::<Option<time::Date>, _>("starts_at")
                .map(|d| d.to_string()),
        },
        manager: r
            .get::<Option<Uuid>, _>("m_id")
            .map(|_| crate::org::person_ref_from(r, "m_")),
        manager_source: r
            .get::<Option<String>, _>("manager_source")
            .as_deref()
            .and_then(crate::org::LineSource::parse),
        reports: r.get("reports"),
        privileged_accounts: r.get("privileged_accounts"),
        merged_into: r.get("merged_into"),
    }
}

/// People in the organisation, optionally only those with a given status
/// or in a department.
pub async fn list_people(
    pool: &PgPool,
    org_id: Uuid,
    status: Option<&str>,
    department: Option<&str>,
) -> sqlx::Result<Vec<PersonRow>> {
    let sql = format!(
        "{PERSON_SELECT} where i.org_id = $1 and upper_inf(i.validity)
           and ($2::text is null or i.status::text = $2)
           and ($3::text is null or lower(i.department) = lower($3))
         order by i.display_name"
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(org_id)
        .bind(status)
        .bind(department)
        .fetch_all(pool)
        .await?;
    Ok(rows.iter().map(person_from).collect())
}

pub async fn person(pool: &PgPool, id: Uuid) -> sqlx::Result<Option<PersonRow>> {
    let sql = format!("{PERSON_SELECT} where i.id = $1");
    let row = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(id)
        .fetch_optional(pool)
        .await?;
    Ok(row.as_ref().map(person_from))
}

/// An account with the system it lives in, for cross-system views.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct AccountWithSystem {
    #[serde(flatten)]
    pub account: AccountRow,
    pub system: SystemRef,
    /// Current grants held directly by the account.
    pub grants: i64,
}

const ACCOUNT_WITH_SYSTEM: &str = "
    select a.id, a.system_id, a.resource_id, a.identity_id, a.external_id, a.display_name, a.attrs,
           a.classification, a.classification_source,
           lower(a.validity) as since, s.slug as system_slug, s.name as system_name,
           (select count(*) from access_grant g where g.principal_kind = 'account'
               and g.principal_id = a.id and upper_inf(g.validity)) as grants
      from account a join system s on s.id = a.system_id
";

fn account_with_system_from(r: &sqlx::postgres::PgRow) -> AccountWithSystem {
    AccountWithSystem {
        account: AccountRow {
            id: r.get("id"),
            system_id: r.get("system_id"),
            resource_id: r.get("resource_id"),
            identity_id: r.get("identity_id"),
            external_id: r.get("external_id"),
            display_name: r.get("display_name"),
            attrs: r.get("attrs"),
            classification: r.get("classification"),
            classification_source: r.get("classification_source"),
            since: r.get("since"),
        },
        system: SystemRef {
            slug: r.get("system_slug"),
            name: r.get("system_name"),
        },
        grants: r.get("grants"),
    }
}

pub async fn person_accounts(
    pool: &PgPool,
    identity_id: Uuid,
) -> sqlx::Result<Vec<AccountWithSystem>> {
    let sql = format!(
        "{ACCOUNT_WITH_SYSTEM} where a.identity_id = $1 and upper_inf(a.validity) order by s.slug, a.display_name"
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(identity_id)
        .fetch_all(pool)
        .await?;
    Ok(rows.iter().map(account_with_system_from).collect())
}

/// Current accounts not linked to any person.
pub async fn orphan_accounts(pool: &PgPool, org_id: Uuid) -> sqlx::Result<Vec<AccountWithSystem>> {
    let sql = format!(
        "{ACCOUNT_WITH_SYSTEM} where s.org_id = $1 and a.identity_id is null and upper_inf(a.validity)
          order by s.slug, a.display_name"
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(org_id)
        .fetch_all(pool)
        .await?;
    Ok(rows.iter().map(account_with_system_from).collect())
}

/// Links or unlinks an account by hand. A manual decision is recorded in
/// the account's attributes so correlation leaves it alone; `automatic`
/// clears that mark.
pub async fn set_account_identity(
    pool: &PgPool,
    account_id: Uuid,
    identity_id: Option<Uuid>,
    automatic: bool,
) -> sqlx::Result<bool> {
    let result = sqlx::query(
        "update account set identity_id = $2,
                attrs = case when $3 then attrs - 'identity_link'
                             else attrs || '{\"identity_link\": \"manual\"}'::jsonb end,
                recorded_at = now()
          where id = $1 and upper_inf(validity)",
    )
    .bind(account_id)
    .bind(identity_id)
    .bind(automatic)
    .execute(pool)
    .await?;
    Ok(result.rows_affected() > 0)
}

/// Classifies an account by hand (`Some`), or hands it back to the rule
/// (`None`), which is applied again at the next correlation.
pub async fn set_account_classification(
    pool: &PgPool,
    account_id: Uuid,
    classification: Option<&str>,
) -> sqlx::Result<bool> {
    let n = sqlx::query(
        "update account set classification = coalesce($2, classification),
                classification_source = case when $2 is null then null else 'manual' end,
                recorded_at = now()
          where id = $1 and upper_inf(validity)",
    )
    .bind(account_id)
    .bind(classification)
    .execute(pool)
    .await?
    .rows_affected();
    Ok(n > 0)
}

/// The numbers the home page leads with.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct Overview {
    pub systems: i64,
    /// Apps the organisation has defined (ADR-0018).
    pub apps: i64,
    pub accounts: i64,
    pub grants: i64,
    pub people: i64,
    /// Current accounts with no person.
    pub orphans: i64,
    /// Deprovisioned people who still have current accounts somewhere.
    pub leavers_with_access: i64,
    /// Systems with a schedule whose last successful sync is older than
    /// twice their interval, or that have never synced.
    pub stale_systems: i64,
    /// Resources somebody holds access on that nobody owns, directly or
    /// through a system default.
    pub unowned_resources: i64,
    /// Current accounts classified privileged.
    pub privileged_accounts: i64,
    /// Leavers whose accounts and grants are still being removed.
    pub open_leaver_cases: i64,
}

pub async fn overview(pool: &PgPool, org_id: Uuid) -> sqlx::Result<Overview> {
    let row = sqlx::query(
        "select
            (select count(*) from system where org_id = $1) as systems,
            (select count(*) from application where org_id = $1) as apps,
            (select count(*) from account a join system s on s.id = a.system_id
              where s.org_id = $1 and upper_inf(a.validity)) as accounts,
            (select count(*) from access_grant g join entitlement e on e.id = g.entitlement_id
               join resource r on r.id = e.resource_id join system s on s.id = r.system_id
              where s.org_id = $1 and upper_inf(g.validity)) as grants,
            (select count(*) from identity where org_id = $1 and upper_inf(validity)
                and status <> 'deprovisioned') as people,
            (select count(*) from account a join system s on s.id = a.system_id
              where s.org_id = $1 and a.identity_id is null and upper_inf(a.validity)) as orphans,
            (select count(*) from identity i where i.org_id = $1 and upper_inf(i.validity)
                and i.status = 'deprovisioned'
                and exists (select 1 from account a where a.identity_id = i.id and upper_inf(a.validity))) as leavers_with_access,
            (select count(*) from account a join system s on s.id = a.system_id
              where s.org_id = $1 and upper_inf(a.validity) and a.classification = 'privileged') as privileged_accounts,
            (select count(*) from system s where s.org_id = $1 and s.sync_interval_secs is not null
                and coalesce((select max(finished_at) from sync_run r where r.system_id = s.id and r.status = 'succeeded'),
                             'epoch'::timestamptz)
                    < now() - make_interval(secs => 2 * s.sync_interval_secs)) as stale_systems",
    )
    .bind(org_id)
    .fetch_one(pool)
    .await?;
    Ok(Overview {
        unowned_resources: crate::owners::unowned_resources(pool, org_id).await?,
        open_leaver_cases: crate::cases::open_cases(pool, org_id, crate::cases::CaseKind::Leaver)
            .await?,
        systems: row.get("systems"),
        apps: row.get("apps"),
        accounts: row.get("accounts"),
        grants: row.get("grants"),
        people: row.get("people"),
        orphans: row.get("orphans"),
        leavers_with_access: row.get("leavers_with_access"),
        stale_systems: row.get("stale_systems"),
        privileged_accounts: row.get("privileged_accounts"),
    })
}

/// What deleting a system takes with it.
#[derive(Debug, Clone, Copy, Default, Serialize, ToSchema)]
pub struct Removal {
    pub accounts: i64,
    pub resources: i64,
    pub grants: i64,
    /// People the system created: its accounts were their source.
    pub people: i64,
    pub requests: i64,
    pub review_items: i64,
    pub leaver_items: i64,
    /// Review campaigns scoped to the system alone.
    pub campaigns: i64,
}

/// The people a system created, plus non-person identities they answer
/// for, which cannot outlive their owner.
const CREATED_PEOPLE: &str = "select id from identity where source_system_id = $1
    union select id from identity where kind <> 'person'
      and owner_id in (select id from identity where source_system_id = $1)";
const SYSTEM_ACCOUNTS: &str = "select id from account where system_id = $1";
const SYSTEM_RESOURCES: &str = "select id from resource where system_id = $1";
const SYSTEM_ENTITLEMENTS: &str =
    "select e.id from entitlement e join resource r on r.id = e.resource_id where r.system_id = $1";
const SYSTEM_GRANTS: &str = "select g.id from access_grant g
    join entitlement e on e.id = g.entitlement_id
    join resource r on r.id = e.resource_id where r.system_id = $1";

async fn count(conn: &mut sqlx::PgConnection, sql: String, system_id: Uuid) -> sqlx::Result<i64> {
    sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
        .bind(system_id)
        .fetch_one(conn)
        .await
}

async fn removal_counts(conn: &mut sqlx::PgConnection, system_id: Uuid) -> sqlx::Result<Removal> {
    let current = |sql: &str| format!("select count(*) from ({sql}) x");
    Ok(Removal {
        accounts: count(conn, current(SYSTEM_ACCOUNTS), system_id).await?,
        resources: count(conn, current(SYSTEM_RESOURCES), system_id).await?,
        grants: count(conn, current(SYSTEM_GRANTS), system_id).await?,
        people: count(conn, current(CREATED_PEOPLE), system_id).await?,
        requests: count(
            conn,
            format!(
                "select count(*) from access_request where entitlement_id in ({SYSTEM_ENTITLEMENTS})
                    or account_id in ({SYSTEM_ACCOUNTS}) or identity_id in ({CREATED_PEOPLE})"
            ),
            system_id,
        )
        .await?,
        review_items: count(
            conn,
            format!(
                "select count(*) from review_item where account_id in ({SYSTEM_ACCOUNTS})
                    or grant_id in ({SYSTEM_GRANTS})
                    or campaign_id in (select id from review_campaign where system_id = $1)"
            ),
            system_id,
        )
        .await?,
        leaver_items: count(
            conn,
            format!(
                "select count(*) from lifecycle_item where account_id in ({SYSTEM_ACCOUNTS})
                    or grant_id in ({SYSTEM_GRANTS})
                    or case_id in (select id from lifecycle_case where identity_id in ({CREATED_PEOPLE}))"
            ),
            system_id,
        )
        .await?,
        campaigns: count(
            conn,
            "select count(*) from review_campaign where system_id = $1".into(),
            system_id,
        )
        .await?,
    })
}

/// What deleting the system would take with it, without doing it.
pub async fn removal_preview(pool: &PgPool, system_id: Uuid) -> sqlx::Result<Removal> {
    let mut conn = pool.acquire().await?;
    removal_counts(&mut conn, system_id).await
}

/// Deletes a system and everything known through it: its accounts,
/// resources, entitlements, grants and sync runs; the review items,
/// leaver items and requests about them; campaigns scoped to it; the
/// people it created, whose accounts elsewhere become accounts with no
/// person. One transaction, with an audit row by the admin who asked.
pub async fn delete_system(
    pool: &PgPool,
    system: &SystemRow,
    actor: &str,
) -> sqlx::Result<Removal> {
    let mut tx = pool.begin().await?;
    let id = system.id;
    let counts = removal_counts(&mut tx, id).await?;
    let steps = [
        format!(
            "update notification set to_identity_id = null where to_identity_id in ({CREATED_PEOPLE})"
        ),
        format!(
            "delete from lifecycle_item where account_id in ({SYSTEM_ACCOUNTS}) or grant_id in ({SYSTEM_GRANTS})"
        ),
        format!(
            "update lifecycle_item set assignee_id = null where assignee_id in ({CREATED_PEOPLE})"
        ),
        format!(
            "update lifecycle_case set template_identity_id = null where template_identity_id in ({CREATED_PEOPLE})"
        ),
        format!("delete from app_holding where identity_id in ({CREATED_PEOPLE})"),
        format!("delete from lifecycle_case where identity_id in ({CREATED_PEOPLE})"),
        format!(
            "delete from review_item where account_id in ({SYSTEM_ACCOUNTS}) or grant_id in ({SYSTEM_GRANTS})"
        ),
        format!(
            "update review_item set reviewer_id = null where reviewer_id in ({CREATED_PEOPLE})"
        ),
        format!(
            "update review_item set identity_id = null where identity_id in ({CREATED_PEOPLE})"
        ),
        "delete from review_campaign where system_id = $1".to_string(),
        format!(
            "delete from access_request where entitlement_id in ({SYSTEM_ENTITLEMENTS}) or account_id in ({SYSTEM_ACCOUNTS}) or identity_id in ({CREATED_PEOPLE})"
        ),
        format!(
            "update request_approval set approver_id = null where approver_id in ({CREATED_PEOPLE})"
        ),
        format!(
            "delete from owner where identity_id in ({CREATED_PEOPLE})
            or (subject_kind = 'system' and subject_id = $1)
            or (subject_kind = 'resource' and subject_id in ({SYSTEM_RESOURCES}))
            or (subject_kind = 'entitlement' and subject_id in ({SYSTEM_ENTITLEMENTS}))"
        ),
        format!(
            "delete from reports_to where identity_id in ({CREATED_PEOPLE}) or manager_id in ({CREATED_PEOPLE})"
        ),
        format!("update app_user set identity_id = null where identity_id in ({CREATED_PEOPLE})"),
        format!("update identity set merged_into = null where merged_into in ({CREATED_PEOPLE})"),
        format!("update identity set manager_id = null where manager_id in ({CREATED_PEOPLE})"),
        format!("update account set identity_id = null where identity_id in ({CREATED_PEOPLE})"),
        format!("delete from identity where id in ({CREATED_PEOPLE})"),
        // Grants first: they point at sync runs, which the system's own
        // cascade would otherwise reach before them.
        format!("delete from access_grant where id in ({SYSTEM_GRANTS})"),
        "delete from access_grant where sync_run_id in (select id from sync_run where system_id = $1)".to_string(),
        "delete from system where id = $1".to_string(),
    ];
    for sql in steps {
        sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    crate::audit::record(
        &mut tx,
        system.org_id,
        crate::audit::Entry {
            actor_kind: "user",
            actor_id: actor,
            action: "system.deleted",
            subject_kind: "system",
            subject_id: Some(id),
            payload: serde_json::json!({
                "slug": system.slug,
                "name": system.name,
                "connector": system.connector,
                "removed": counts,
            }),
        },
    )
    .await?;
    tx.commit().await?;
    Ok(counts)
}
