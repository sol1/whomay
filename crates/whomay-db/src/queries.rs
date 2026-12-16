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

fn system_from(row: &sqlx::postgres::PgRow) -> SystemRow {
    SystemRow {
        id: row.get("id"),
        org_id: row.get("org_id"),
        slug: row.get("slug"),
        name: row.get("name"),
        connector: row.get("connector"),
        config: row.get("config"),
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
    let row =
        sqlx::query("select id, org_id, slug, name, connector, config from system where slug = $1")
            .bind(slug)
            .fetch_optional(pool)
            .await?;
    Ok(row.as_ref().map(system_from))
}

/// Creates the system or updates its name, connector and config.
pub async fn upsert_system(
    pool: &PgPool,
    org_id: Uuid,
    slug: &str,
    name: &str,
    connector: Option<&str>,
    config: &Value,
) -> sqlx::Result<SystemRow> {
    let row = sqlx::query(
        "insert into system (org_id, slug, name, connector, config)
         values ($1, $2, $3, $4, $5)
         on conflict (org_id, slug) do update
             set name = excluded.name, connector = excluded.connector, config = excluded.config
         returning id, org_id, slug, name, connector, config",
    )
    .bind(org_id)
    .bind(slug)
    .bind(name)
    .bind(connector)
    .bind(config)
    .fetch_one(pool)
    .await?;
    Ok(system_from(&row))
}

pub async fn list_systems(pool: &PgPool) -> sqlx::Result<Vec<SystemSummary>> {
    let rows = sqlx::query(
        "select s.id, s.org_id, s.slug, s.name, s.connector, s.config,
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
                lower(validity) as since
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
            since: r.get("since"),
        })
        .collect())
}

pub async fn account(pool: &PgPool, id: Uuid) -> sqlx::Result<Option<AccountRow>> {
    let row = sqlx::query(
        "select id, system_id, resource_id, identity_id, external_id, display_name, attrs,
                lower(validity) as since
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
        since: r.get("since"),
    }))
}

const GRANT_SELECT: &str = "
    select g.id, g.status::text as status, g.provenance::text as provenance,
           lower(g.validity) as since,
           g.principal_kind::text as principal_kind, g.principal_id,
           coalesce(pa.display_name, pi.display_name,
                    pe.display_name || ' of ' || per.display_name, '?') as principal_name,
           e.id as entitlement_id, e.slug as entitlement_slug,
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
    let row =
        sqlx::query("select id, org_id, slug, name, connector, config from system where id = $1")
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
        "select e.id, e.slug, e.display_name, e.purpose::text as purpose,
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
