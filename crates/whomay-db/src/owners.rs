//! Owners: who answers for a source, a resource, an entitlement or an app.
//!
//! Resolution walks up: an entitlement's owners, else its resource's, else
//! its system's. Connector rows are derived from ownership grants; manual
//! rows are set in whomay.

use serde::{Deserialize, Serialize};
use sqlx::{PgPool, Row};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::org::{PersonRef, person_ref_from};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum OwnerSubject {
    /// A source (the table is still called `system`).
    System,
    Resource,
    Entitlement,
    /// An app (ADR-0018). Nothing resolves through an app: its owners
    /// are its own.
    App,
}

impl OwnerSubject {
    pub fn as_str(self) -> &'static str {
        match self {
            OwnerSubject::System => "system",
            OwnerSubject::Resource => "resource",
            OwnerSubject::Entitlement => "entitlement",
            OwnerSubject::App => "app",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "system" => Some(OwnerSubject::System),
            "resource" => Some(OwnerSubject::Resource),
            "entitlement" => Some(OwnerSubject::Entitlement),
            "app" => Some(OwnerSubject::App),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum OwnerSource {
    /// Derived from an ownership grant the connector reported.
    Connector,
    /// Set in whomay.
    Manual,
}

impl OwnerSource {
    pub fn as_str(self) -> &'static str {
        match self {
            OwnerSource::Connector => "connector",
            OwnerSource::Manual => "manual",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "connector" => Some(OwnerSource::Connector),
            "manual" => Some(OwnerSource::Manual),
            _ => None,
        }
    }
}

/// One owner of something, and how whomay knows.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct OwnerRow {
    pub person: PersonRef,
    pub source: OwnerSource,
    /// Where the row sits: on the thing itself, or inherited from its
    /// resource or system.
    pub level: OwnerSubject,
}

fn owner_from(r: &sqlx::postgres::PgRow) -> OwnerRow {
    OwnerRow {
        person: person_ref_from(r, "p_"),
        source: OwnerSource::parse(r.get::<String, _>("source").as_str())
            .unwrap_or(OwnerSource::Manual),
        level: OwnerSubject::parse(r.get::<String, _>("subject_kind").as_str())
            .unwrap_or(OwnerSubject::Resource),
    }
}

const OWNER_SELECT: &str = "
    select o.subject_kind::text as subject_kind, o.source::text as source,
           p.id as p_id, p.display_name as p_display_name, p.primary_email as p_primary_email,
           p.title as p_title, p.status::text as p_status
      from owner o join identity p on p.id = o.identity_id
";

/// Owners recorded on exactly this subject.
pub async fn direct_owners(
    pool: &PgPool,
    kind: OwnerSubject,
    id: Uuid,
) -> sqlx::Result<Vec<OwnerRow>> {
    let sql = format!(
        "{OWNER_SELECT} where o.subject_kind = $1::owner_subject and o.subject_id = $2 and upper_inf(o.validity)
         order by p.display_name"
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(kind.as_str())
        .bind(id)
        .fetch_all(pool)
        .await?;
    Ok(rows.iter().map(owner_from).collect())
}

/// The owners that answer for a resource: its own, else its system's.
pub async fn resource_owners(pool: &PgPool, resource_id: Uuid) -> sqlx::Result<Vec<OwnerRow>> {
    let own = direct_owners(pool, OwnerSubject::Resource, resource_id).await?;
    if !own.is_empty() {
        return Ok(own);
    }
    let system_id: Option<Uuid> =
        sqlx::query_scalar("select system_id from resource where id = $1")
            .bind(resource_id)
            .fetch_optional(pool)
            .await?;
    match system_id {
        Some(s) => direct_owners(pool, OwnerSubject::System, s).await,
        None => Ok(vec![]),
    }
}

/// The owners that answer for an entitlement: its own, else its
/// resource's, else its system's.
pub async fn entitlement_owners(
    pool: &PgPool,
    entitlement_id: Uuid,
) -> sqlx::Result<Vec<OwnerRow>> {
    let own = direct_owners(pool, OwnerSubject::Entitlement, entitlement_id).await?;
    if !own.is_empty() {
        return Ok(own);
    }
    let resource_id: Option<Uuid> =
        sqlx::query_scalar("select resource_id from entitlement where id = $1")
            .bind(entitlement_id)
            .fetch_optional(pool)
            .await?;
    match resource_id {
        Some(r) => resource_owners(pool, r).await,
        None => Ok(vec![]),
    }
}

/// Records an owner. A no-op when the same row is already open.
pub async fn add_owner(
    pool: &PgPool,
    kind: OwnerSubject,
    id: Uuid,
    identity_id: Uuid,
    source: OwnerSource,
) -> sqlx::Result<bool> {
    let n = sqlx::query(
        "insert into owner (subject_kind, subject_id, identity_id, source)
         select $1::owner_subject, $2, $3, $4::owner_source
          where not exists (select 1 from owner where subject_kind = $1::owner_subject and subject_id = $2
                              and identity_id = $3 and source = $4::owner_source and upper_inf(validity))",
    )
    .bind(kind.as_str())
    .bind(id)
    .bind(identity_id)
    .bind(source.as_str())
    .execute(pool)
    .await?
    .rows_affected();
    Ok(n > 0)
}

/// Closes an owner row. Returns whether one was open.
pub async fn remove_owner(
    pool: &PgPool,
    kind: OwnerSubject,
    id: Uuid,
    identity_id: Uuid,
    source: OwnerSource,
) -> sqlx::Result<bool> {
    let n = sqlx::query(
        "update owner set validity = tstzrange(lower(validity), now(), '[)')
          where subject_kind = $1::owner_subject and subject_id = $2 and identity_id = $3
            and source = $4::owner_source and upper_inf(validity)",
    )
    .bind(kind.as_str())
    .bind(id)
    .bind(identity_id)
    .bind(source.as_str())
    .execute(pool)
    .await?
    .rows_affected();
    Ok(n > 0)
}

/// Something a person owns.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct Owned {
    pub kind: OwnerSubject,
    pub id: Uuid,
    pub display_name: String,
    /// The resource type for a resource; the entitlement's resource for
    /// an entitlement; the slug for an app; empty for a source.
    pub detail: String,
    pub system: crate::queries::SystemRef,
    pub source: OwnerSource,
}

/// Everything a person owns now, systems first.
pub async fn owned_by(pool: &PgPool, identity_id: Uuid) -> sqlx::Result<Vec<Owned>> {
    let rows = sqlx::query(
        "select o.subject_kind::text as kind, o.subject_id as id, o.source::text as source,
                coalesce(s.name, r.display_name, e.display_name, a.name, '?') as display_name,
                coalesce(rt.name, er.display_name, a.slug, '') as detail,
                coalesce(s.slug, rs.slug, ers.slug, '') as system_slug,
                coalesce(s.name, rs.name, ers.name, '') as system_name
           from owner o
           left join system s on o.subject_kind = 'system' and s.id = o.subject_id
           left join application a on o.subject_kind = 'app' and a.id = o.subject_id
           left join resource r on o.subject_kind = 'resource' and r.id = o.subject_id
           left join resource_type rt on rt.id = r.resource_type_id
           left join system rs on rs.id = r.system_id
           left join entitlement e on o.subject_kind = 'entitlement' and e.id = o.subject_id
           left join resource er on er.id = e.resource_id
           left join system ers on ers.id = er.system_id
          where o.identity_id = $1 and upper_inf(o.validity)
          order by o.subject_kind, display_name",
    )
    .bind(identity_id)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .iter()
        .map(|r| Owned {
            kind: OwnerSubject::parse(r.get::<String, _>("kind").as_str())
                .unwrap_or(OwnerSubject::Resource),
            id: r.get("id"),
            display_name: r.get("display_name"),
            detail: r.get("detail"),
            system: crate::queries::SystemRef {
                slug: r.get("system_slug"),
                name: r.get("system_name"),
            },
            source: OwnerSource::parse(r.get::<String, _>("source").as_str())
                .unwrap_or(OwnerSource::Manual),
        })
        .collect())
}

/// Derives connector owners from current grants on ownership-purpose
/// entitlements: the holder's person owns the resource. Rows no longer
/// backed by such a grant are closed. Returns (opened, closed).
pub async fn derive_from_grants(pool: &PgPool, org_id: Uuid) -> sqlx::Result<(usize, usize)> {
    let opened = sqlx::query(
        "insert into owner (subject_kind, subject_id, identity_id, source)
         select distinct 'resource'::owner_subject, r.id, a.identity_id, 'connector'::owner_source
           from access_grant g
           join entitlement e on e.id = g.entitlement_id and e.purpose = 'ownership' and upper_inf(e.validity)
           join resource r on r.id = e.resource_id
           join system s on s.id = r.system_id
           join account a on g.principal_kind = 'account' and a.id = g.principal_id and upper_inf(a.validity)
          where s.org_id = $1 and upper_inf(g.validity) and a.identity_id is not null
            and not exists (select 1 from owner o where o.subject_kind = 'resource' and o.subject_id = r.id
                              and o.identity_id = a.identity_id and o.source = 'connector' and upper_inf(o.validity))",
    )
    .bind(org_id)
    .execute(pool)
    .await?
    .rows_affected() as usize;
    let closed = sqlx::query(
        "update owner o set validity = tstzrange(lower(o.validity), now(), '[)')
           from resource r join system s on s.id = r.system_id
          where o.subject_kind = 'resource' and o.subject_id = r.id and o.source = 'connector'
            and upper_inf(o.validity) and s.org_id = $1
            and not exists (
                select 1 from access_grant g
                  join entitlement e on e.id = g.entitlement_id and e.purpose = 'ownership' and upper_inf(e.validity)
                  join account a on g.principal_kind = 'account' and a.id = g.principal_id and upper_inf(a.validity)
                 where e.resource_id = r.id and upper_inf(g.validity) and a.identity_id = o.identity_id)",
    )
    .bind(org_id)
    .execute(pool)
    .await?
    .rows_affected() as usize;
    Ok((opened, closed))
}

/// Current resources that somebody holds something on, but nobody owns,
/// directly or through a system default.
pub async fn unowned_resources(pool: &PgPool, org_id: Uuid) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "select count(*) from resource r join system s on s.id = r.system_id
          where s.org_id = $1 and upper_inf(r.validity)
            and exists (select 1 from access_grant g join entitlement e on e.id = g.entitlement_id
                         where e.resource_id = r.id and upper_inf(g.validity))
            and not exists (select 1 from owner o where o.subject_kind = 'resource' and o.subject_id = r.id and upper_inf(o.validity))
            and not exists (select 1 from owner o where o.subject_kind = 'system' and o.subject_id = s.id and upper_inf(o.validity))",
    )
    .bind(org_id)
    .fetch_one(pool)
    .await
}
