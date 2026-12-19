//! Apps: the things people get access to, as the organisation names them
//! (ADR-0018). An app is backed by access paths in sources: a resource
//! (any grant on any of its entitlements), one entitlement (a group's
//! membership), or a whole source (an account there is the app); or by
//! nothing, when nobody syncs it. Backings name things by the source's
//! external ids, so they follow a resource across its incarnations.
//! Holders are derived from the backings every time they are asked for;
//! nothing here stores who has what.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use sqlx::Row;
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::PgPool;
use crate::groups::slug_of;
use crate::org::{PersonRef, person_ref_from};
use crate::queries::SystemRef;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum BackingKind {
    /// Any current grant on any entitlement of the resource.
    Resource,
    /// A current grant on one entitlement of the resource.
    Entitlement,
    /// A current account in the source.
    Source,
}

impl BackingKind {
    pub fn as_str(self) -> &'static str {
        match self {
            BackingKind::Resource => "resource",
            BackingKind::Entitlement => "entitlement",
            BackingKind::Source => "source",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "resource" => Some(BackingKind::Resource),
            "entitlement" => Some(BackingKind::Entitlement),
            "source" => Some(BackingKind::Source),
            _ => None,
        }
    }
}

/// One access path that means "has this app".
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct BackingRow {
    pub id: Uuid,
    pub kind: BackingKind,
    pub source: SystemRef,
    pub resource_external_id: Option<String>,
    pub entitlement_external_id: Option<String>,
    /// What the backing points at, as the source names it now; the
    /// external id when the source does not currently show it.
    pub display_name: String,
    /// The resource type, for a resource or an entitlement; empty for a
    /// source.
    pub detail: String,
    /// Whether the source currently shows the thing.
    pub live: bool,
    /// Current accounts this backing reaches.
    pub holders: i64,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct AppRow {
    pub id: Uuid,
    pub slug: String,
    pub name: String,
    pub description: String,
    /// How access is given and taken away by hand, for the parts no
    /// connector covers.
    pub instructions: String,
    pub backings: Vec<BackingRow>,
    /// Distinct current accounts any backing reaches.
    pub holders: i64,
    /// Distinct people among those accounts.
    pub people: i64,
    pub owners: Vec<PersonRef>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct AppInput {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub instructions: String,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct BackingInput {
    pub kind: BackingKind,
    /// The source's slug.
    pub source: String,
    pub resource_external_id: Option<String>,
    pub entitlement_external_id: Option<String>,
}

/// Why a backing could not be added.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BackingError {
    NoSuchSource,
    /// The source does not currently show that resource.
    NoSuchResource,
    /// The source does not currently show that entitlement on that resource.
    NoSuchEntitlement,
    /// The app already has this backing.
    Duplicate,
    /// A resource or entitlement backing without the ids it needs.
    Incomplete,
}

/// An account that holds the app now, and the person behind it.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct AppHolder {
    pub account_id: Uuid,
    pub account_name: String,
    pub source: SystemRef,
    pub classification: Option<String>,
    pub person: Option<PersonRef>,
    /// The backings that reach this account.
    pub via: Vec<Uuid>,
}

/// Something that looks like an app and backs none yet.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Suggestion {
    /// `resource` or `source`.
    pub kind: BackingKind,
    pub source: SystemRef,
    pub resource_external_id: Option<String>,
    pub display_name: String,
    /// The resource type; empty for a source.
    pub detail: String,
    /// Current accounts it reaches.
    pub holders: i64,
}

/// An app a person holds, and through which backings.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct AppHeld {
    pub id: Uuid,
    pub slug: String,
    pub name: String,
    /// Display names of the backings that reach one of their accounts.
    pub via: Vec<String>,
}

/// Every (app, backing, account) an app's backings reach now, for the
/// apps of one organisation. `$1` is the organisation.
const REACH: &str = "
    select b.app_id, b.id as backing_id, a.id as account_id
      from application_backing b
      join application ap on ap.id = b.app_id and ap.org_id = $1
      join account a on b.kind = 'source' and a.system_id = b.system_id and upper_inf(a.validity)
    union
    select b.app_id, b.id, g.principal_id
      from application_backing b
      join application ap on ap.id = b.app_id and ap.org_id = $1
      join resource r on b.kind = 'resource' and r.system_id = b.system_id
                     and r.external_id = b.resource_external_id and upper_inf(r.validity)
      join entitlement e on e.resource_id = r.id and upper_inf(e.validity)
      join access_grant g on g.entitlement_id = e.id and g.principal_kind = 'account'
                         and g.status = 'observed' and upper_inf(g.validity)
    union
    select b.app_id, b.id, g.principal_id
      from application_backing b
      join application ap on ap.id = b.app_id and ap.org_id = $1
      join resource r on b.kind = 'entitlement' and r.system_id = b.system_id
                     and r.external_id = b.resource_external_id and upper_inf(r.validity)
      join entitlement e on e.resource_id = r.id and e.external_id = b.entitlement_external_id
                        and upper_inf(e.validity)
      join access_grant g on g.entitlement_id = e.id and g.principal_kind = 'account'
                         and g.status = 'observed' and upper_inf(g.validity)
";

const BACKING_SELECT: &str = "
    select b.id, b.app_id, b.kind::text as kind, b.resource_external_id, b.entitlement_external_id,
           s.slug as source_slug, s.name as source_name,
           case b.kind
             when 'source' then s.name
             when 'resource' then coalesce(r.display_name, b.resource_external_id)
             else coalesce(e.display_name || ' on ' || r.display_name, b.entitlement_external_id)
           end as display_name,
           coalesce(rt.name, '') as detail,
           (b.kind = 'source' or (b.kind = 'resource' and r.id is not null) or e.id is not null) as live
      from application_backing b
      join application ap on ap.id = b.app_id
      join system s on s.id = b.system_id
      left join resource r on r.system_id = b.system_id and r.external_id = b.resource_external_id
                          and upper_inf(r.validity) and b.kind <> 'source'
      left join resource_type rt on rt.id = r.resource_type_id
      left join entitlement e on b.kind = 'entitlement' and e.resource_id = r.id
                             and e.external_id = b.entitlement_external_id and upper_inf(e.validity)
";

struct Reach {
    /// Distinct accounts per app, and the people among them.
    per_app: BTreeMap<Uuid, (BTreeSet<Uuid>, BTreeSet<Uuid>)>,
    per_backing: BTreeMap<Uuid, BTreeSet<Uuid>>,
}

async fn reach(pool: &PgPool, org_id: Uuid) -> sqlx::Result<Reach> {
    let sql = format!(
        "with reach as ({REACH})
         select reach.app_id, reach.backing_id, reach.account_id, a.identity_id
           from reach join account a on a.id = reach.account_id"
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(org_id)
        .fetch_all(pool)
        .await?;
    let mut out = Reach {
        per_app: BTreeMap::new(),
        per_backing: BTreeMap::new(),
    };
    for r in &rows {
        let app: Uuid = r.get("app_id");
        let backing: Uuid = r.get("backing_id");
        let account: Uuid = r.get("account_id");
        let person: Option<Uuid> = r.get("identity_id");
        let entry = out.per_app.entry(app).or_default();
        entry.0.insert(account);
        if let Some(p) = person {
            entry.1.insert(p);
        }
        out.per_backing.entry(backing).or_default().insert(account);
    }
    Ok(out)
}

fn backing_from(r: &sqlx::postgres::PgRow, holders: i64) -> BackingRow {
    BackingRow {
        id: r.get("id"),
        kind: BackingKind::parse(r.get::<String, _>("kind").as_str())
            .unwrap_or(BackingKind::Resource),
        source: SystemRef {
            slug: r.get("source_slug"),
            name: r.get("source_name"),
        },
        resource_external_id: r.get("resource_external_id"),
        entitlement_external_id: r.get("entitlement_external_id"),
        display_name: r.get("display_name"),
        detail: r.get("detail"),
        live: r.get("live"),
        holders,
    }
}

async fn backings_of_org(
    pool: &PgPool,
    org_id: Uuid,
    reach: &Reach,
) -> sqlx::Result<BTreeMap<Uuid, Vec<BackingRow>>> {
    let sql = format!("{BACKING_SELECT} where ap.org_id = $1 order by display_name");
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(org_id)
        .fetch_all(pool)
        .await?;
    let mut out: BTreeMap<Uuid, Vec<BackingRow>> = BTreeMap::new();
    for r in &rows {
        let id: Uuid = r.get("id");
        let holders = reach.per_backing.get(&id).map_or(0, |s| s.len()) as i64;
        out.entry(r.get("app_id"))
            .or_default()
            .push(backing_from(r, holders));
    }
    Ok(out)
}

async fn owners_of_org(
    pool: &PgPool,
    org_id: Uuid,
) -> sqlx::Result<BTreeMap<Uuid, Vec<PersonRef>>> {
    let rows = sqlx::query(
        "select o.subject_id as app_id,
                p.id as p_id, p.display_name as p_display_name, p.primary_email as p_primary_email,
                p.title as p_title, p.status::text as p_status
           from owner o
           join application ap on ap.id = o.subject_id and ap.org_id = $1
           join identity p on p.id = o.identity_id
          where o.subject_kind = 'app' and upper_inf(o.validity)
          order by p.display_name",
    )
    .bind(org_id)
    .fetch_all(pool)
    .await?;
    let mut out: BTreeMap<Uuid, Vec<PersonRef>> = BTreeMap::new();
    for r in &rows {
        out.entry(r.get("app_id"))
            .or_default()
            .push(person_ref_from(r, "p_"));
    }
    Ok(out)
}

fn assemble(
    rows: &[sqlx::postgres::PgRow],
    reach: &Reach,
    backings: &mut BTreeMap<Uuid, Vec<BackingRow>>,
    owners: &mut BTreeMap<Uuid, Vec<PersonRef>>,
) -> Vec<AppRow> {
    rows.iter()
        .map(|r| {
            let id: Uuid = r.get("id");
            let (holders, people) = reach
                .per_app
                .get(&id)
                .map_or((0, 0), |(a, p)| (a.len() as i64, p.len() as i64));
            AppRow {
                id,
                slug: r.get("slug"),
                name: r.get("name"),
                description: r.get("description"),
                instructions: r.get("instructions"),
                backings: backings.remove(&id).unwrap_or_default(),
                holders,
                people,
                owners: owners.remove(&id).unwrap_or_default(),
                created_at: r.get("created_at"),
                updated_at: r.get("updated_at"),
            }
        })
        .collect()
}

/// Every app of the organisation, with its backings, owners and how many
/// hold it now.
pub async fn list(pool: &PgPool, org_id: Uuid) -> sqlx::Result<Vec<AppRow>> {
    let rows = sqlx::query(
        "select id, slug, name, description, instructions, created_at, updated_at
           from application where org_id = $1 order by name",
    )
    .bind(org_id)
    .fetch_all(pool)
    .await?;
    let reach = reach(pool, org_id).await?;
    let mut backings = backings_of_org(pool, org_id, &reach).await?;
    let mut owners = owners_of_org(pool, org_id).await?;
    Ok(assemble(&rows, &reach, &mut backings, &mut owners))
}

/// One app by slug.
pub async fn by_slug(pool: &PgPool, org_id: Uuid, slug: &str) -> sqlx::Result<Option<AppRow>> {
    let rows = sqlx::query(
        "select id, slug, name, description, instructions, created_at, updated_at
           from application where org_id = $1 and slug = $2",
    )
    .bind(org_id)
    .bind(slug)
    .fetch_all(pool)
    .await?;
    if rows.is_empty() {
        return Ok(None);
    }
    let reach = reach(pool, org_id).await?;
    let mut backings = backings_of_org(pool, org_id, &reach).await?;
    let mut owners = owners_of_org(pool, org_id).await?;
    Ok(assemble(&rows, &reach, &mut backings, &mut owners).pop())
}

/// Whether the organisation already has an app with this name's slug,
/// other than the one being edited.
pub async fn slug_taken(
    pool: &PgPool,
    org_id: Uuid,
    name: &str,
    editing: Option<Uuid>,
) -> sqlx::Result<bool> {
    sqlx::query_scalar(
        "select exists (select 1 from application where org_id = $1 and slug = $2 and id is distinct from $3)",
    )
    .bind(org_id)
    .bind(slug_of(name))
    .bind(editing)
    .fetch_one(pool)
    .await
}

fn tidy(input: &AppInput) -> (String, String, String) {
    (
        input.name.trim().to_string(),
        input.description.trim().to_string(),
        input.instructions.trim().to_string(),
    )
}

/// Makes an app. The caller has checked the name and its slug.
pub async fn create(
    pool: &PgPool,
    org_id: Uuid,
    input: &AppInput,
    actor: &str,
) -> sqlx::Result<AppRow> {
    let (name, description, instructions) = tidy(input);
    let mut tx = pool.begin().await?;
    let id: Uuid = sqlx::query_scalar(
        "insert into application (org_id, slug, name, description, instructions)
         values ($1, $2, $3, $4, $5) returning id",
    )
    .bind(org_id)
    .bind(slug_of(&name))
    .bind(&name)
    .bind(&description)
    .bind(&instructions)
    .fetch_one(&mut *tx)
    .await?;
    crate::audit::record(
        &mut tx,
        org_id,
        crate::audit::Entry {
            actor_kind: "user",
            actor_id: actor,
            action: "app.created",
            subject_kind: "app",
            subject_id: Some(id),
            payload: serde_json::json!({ "name": name }),
        },
    )
    .await?;
    tx.commit().await?;
    let slug = slug_of(&name);
    by_slug(pool, org_id, &slug)
        .await?
        .ok_or(sqlx::Error::RowNotFound)
}

/// Renames or re-describes an app. `None` when there is no such app.
pub async fn update(
    pool: &PgPool,
    org_id: Uuid,
    id: Uuid,
    input: &AppInput,
    actor: &str,
) -> sqlx::Result<Option<AppRow>> {
    let (name, description, instructions) = tidy(input);
    let mut tx = pool.begin().await?;
    let slug: Option<String> = sqlx::query_scalar(
        "update application set slug = $3, name = $4, description = $5, instructions = $6, updated_at = now()
          where id = $1 and org_id = $2 returning slug",
    )
    .bind(id)
    .bind(org_id)
    .bind(slug_of(&name))
    .bind(&name)
    .bind(&description)
    .bind(&instructions)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(slug) = slug else {
        return Ok(None);
    };
    crate::audit::record(
        &mut tx,
        org_id,
        crate::audit::Entry {
            actor_kind: "user",
            actor_id: actor,
            action: "app.updated",
            subject_kind: "app",
            subject_id: Some(id),
            payload: serde_json::json!({ "name": name }),
        },
    )
    .await?;
    tx.commit().await?;
    by_slug(pool, org_id, &slug).await
}

/// Removes an app, its backings and its owner rows. Nothing observed is
/// touched: the grants and accounts it pointed at stay as they are.
pub async fn delete(pool: &PgPool, org_id: Uuid, id: Uuid, actor: &str) -> sqlx::Result<bool> {
    let mut tx = pool.begin().await?;
    let name: Option<String> =
        sqlx::query_scalar("delete from application where id = $1 and org_id = $2 returning name")
            .bind(id)
            .bind(org_id)
            .fetch_optional(&mut *tx)
            .await?;
    let Some(name) = name else {
        return Ok(false);
    };
    sqlx::query("delete from owner where subject_kind = 'app' and subject_id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    crate::audit::record(
        &mut tx,
        org_id,
        crate::audit::Entry {
            actor_kind: "user",
            actor_id: actor,
            action: "app.deleted",
            subject_kind: "app",
            subject_id: Some(id),
            payload: serde_json::json!({ "name": name }),
        },
    )
    .await?;
    tx.commit().await?;
    Ok(true)
}

/// Adds an access path to an app. The source must exist in the
/// organisation and, for a resource or an entitlement, the source must
/// currently show the thing.
pub async fn add_backing(
    pool: &PgPool,
    org_id: Uuid,
    app_id: Uuid,
    input: &BackingInput,
    actor: &str,
) -> sqlx::Result<Result<BackingRow, BackingError>> {
    let system_id: Option<Uuid> =
        sqlx::query_scalar("select id from system where org_id = $1 and slug = $2")
            .bind(org_id)
            .bind(input.source.trim())
            .fetch_optional(pool)
            .await?;
    let Some(system_id) = system_id else {
        return Ok(Err(BackingError::NoSuchSource));
    };
    let resource = input
        .resource_external_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let entitlement = input
        .entitlement_external_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let (resource, entitlement) = match input.kind {
        BackingKind::Source => (None, None),
        BackingKind::Resource => match resource {
            Some(r) => (Some(r), None),
            None => return Ok(Err(BackingError::Incomplete)),
        },
        BackingKind::Entitlement => match (resource, entitlement) {
            (Some(r), Some(e)) => (Some(r), Some(e)),
            _ => return Ok(Err(BackingError::Incomplete)),
        },
    };
    if let Some(r) = resource {
        let resource_id: Option<Uuid> = sqlx::query_scalar(
            "select id from resource where system_id = $1 and external_id = $2 and upper_inf(validity)",
        )
        .bind(system_id)
        .bind(r)
        .fetch_optional(pool)
        .await?;
        let Some(resource_id) = resource_id else {
            return Ok(Err(BackingError::NoSuchResource));
        };
        if let Some(e) = entitlement {
            let found: bool = sqlx::query_scalar(
                "select exists (select 1 from entitlement where resource_id = $1 and external_id = $2 and upper_inf(validity))",
            )
            .bind(resource_id)
            .bind(e)
            .fetch_one(pool)
            .await?;
            if !found {
                return Ok(Err(BackingError::NoSuchEntitlement));
            }
        }
    }
    let duplicate: bool = sqlx::query_scalar(
        "select exists (select 1 from application_backing
                         where app_id = $1 and kind = $2::app_backing_kind and system_id = $3
                           and coalesce(resource_external_id, '') = coalesce($4, '')
                           and coalesce(entitlement_external_id, '') = coalesce($5, ''))",
    )
    .bind(app_id)
    .bind(input.kind.as_str())
    .bind(system_id)
    .bind(resource)
    .bind(entitlement)
    .fetch_one(pool)
    .await?;
    if duplicate {
        return Ok(Err(BackingError::Duplicate));
    }
    let mut tx = pool.begin().await?;
    let id: Uuid = sqlx::query_scalar(
        "insert into application_backing (app_id, kind, system_id, resource_external_id, entitlement_external_id)
         values ($1, $2::app_backing_kind, $3, $4, $5) returning id",
    )
    .bind(app_id)
    .bind(input.kind.as_str())
    .bind(system_id)
    .bind(resource)
    .bind(entitlement)
    .fetch_one(&mut *tx)
    .await?;
    crate::audit::record(
        &mut tx,
        org_id,
        crate::audit::Entry {
            actor_kind: "user",
            actor_id: actor,
            action: "app.backing_added",
            subject_kind: "app",
            subject_id: Some(app_id),
            payload: serde_json::json!({
                "backing": id, "kind": input.kind.as_str(), "source": input.source.trim(),
                "resource": resource, "entitlement": entitlement,
            }),
        },
    )
    .await?;
    tx.commit().await?;
    let reach = reach(pool, org_id).await?;
    let sql = format!("{BACKING_SELECT} where b.id = $1");
    let row = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(id)
        .fetch_one(pool)
        .await?;
    let holders = reach.per_backing.get(&id).map_or(0, |s| s.len()) as i64;
    Ok(Ok(backing_from(&row, holders)))
}

/// Takes an access path off an app. `false` when it was not there.
pub async fn remove_backing(
    pool: &PgPool,
    org_id: Uuid,
    app_id: Uuid,
    backing_id: Uuid,
    actor: &str,
) -> sqlx::Result<bool> {
    let mut tx = pool.begin().await?;
    let gone: Option<String> = sqlx::query_scalar(
        "delete from application_backing b using application ap
          where b.id = $1 and b.app_id = $2 and ap.id = b.app_id and ap.org_id = $3
          returning b.kind::text",
    )
    .bind(backing_id)
    .bind(app_id)
    .bind(org_id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(kind) = gone else {
        return Ok(false);
    };
    crate::audit::record(
        &mut tx,
        org_id,
        crate::audit::Entry {
            actor_kind: "user",
            actor_id: actor,
            action: "app.backing_removed",
            subject_kind: "app",
            subject_id: Some(app_id),
            payload: serde_json::json!({ "backing": backing_id, "kind": kind }),
        },
    )
    .await?;
    tx.commit().await?;
    Ok(true)
}

/// Who holds the app now: one row per account any backing reaches, with
/// the person behind it and the backings that reach it.
pub async fn holders(pool: &PgPool, org_id: Uuid, app_id: Uuid) -> sqlx::Result<Vec<AppHolder>> {
    let sql = format!(
        "with reach as ({REACH})
         select reach.account_id, reach.backing_id,
                a.display_name as account_name, a.classification,
                s.slug as source_slug, s.name as source_name,
                p.id as p_id, p.display_name as p_display_name, p.primary_email as p_primary_email,
                p.title as p_title, p.status::text as p_status
           from reach
           join account a on a.id = reach.account_id
           join system s on s.id = a.system_id
           left join identity p on p.id = a.identity_id
          where reach.app_id = $2
          order by coalesce(p.display_name, a.display_name), a.display_name, reach.backing_id"
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(org_id)
        .bind(app_id)
        .fetch_all(pool)
        .await?;
    let mut out: Vec<AppHolder> = Vec::new();
    for r in &rows {
        let account_id: Uuid = r.get("account_id");
        let backing_id: Uuid = r.get("backing_id");
        if let Some(last) = out.last_mut()
            && last.account_id == account_id
        {
            last.via.push(backing_id);
            continue;
        }
        let person_id: Option<Uuid> = r.get("p_id");
        out.push(AppHolder {
            account_id,
            account_name: r.get("account_name"),
            source: SystemRef {
                slug: r.get("source_slug"),
                name: r.get("source_name"),
            },
            classification: r.get("classification"),
            person: person_id.map(|_| person_ref_from(r, "p_")),
            via: vec![backing_id],
        });
    }
    Ok(out)
}

/// Things that look like apps and back none yet: current resources with
/// the `app` or `license_profile` trait, and sources that are not people
/// sources. Most held first.
pub async fn suggestions(pool: &PgPool, org_id: Uuid) -> sqlx::Result<Vec<Suggestion>> {
    let rows = sqlx::query(
        "select 'resource' as kind, s.slug as source_slug, s.name as source_name,
                r.external_id as resource_external_id, r.display_name, rt.name as detail,
                (select count(distinct g.principal_id)
                   from entitlement e
                   join access_grant g on g.entitlement_id = e.id and g.principal_kind = 'account'
                                      and g.status = 'observed' and upper_inf(g.validity)
                  where e.resource_id = r.id and upper_inf(e.validity)) as holders
           from resource r
           join resource_type rt on rt.id = r.resource_type_id
           join system s on s.id = r.system_id
          where s.org_id = $1 and upper_inf(r.validity)
            and (rt.traits @> array['app'] or rt.traits @> array['license_profile'])
            and not exists (select 1 from application_backing b
                             where b.system_id = r.system_id and b.resource_external_id = r.external_id)
         union all
         select 'source', s.slug, s.name, null, s.name, '',
                (select count(*) from account a where a.system_id = s.id and upper_inf(a.validity))
           from system s
          where s.org_id = $1 and not s.identity_source
            and not exists (select 1 from application_backing b where b.system_id = s.id and b.kind = 'source')
         order by holders desc, display_name",
    )
    .bind(org_id)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .iter()
        .map(|r| Suggestion {
            kind: BackingKind::parse(r.get::<String, _>("kind").as_str())
                .unwrap_or(BackingKind::Resource),
            source: SystemRef {
                slug: r.get("source_slug"),
                name: r.get("source_name"),
            },
            resource_external_id: r.get("resource_external_id"),
            display_name: r.get("display_name"),
            detail: r.get("detail"),
            holders: r.get("holders"),
        })
        .collect())
}

/// The apps one person holds now, through which backings.
pub async fn held_by(pool: &PgPool, org_id: Uuid, identity_id: Uuid) -> sqlx::Result<Vec<AppHeld>> {
    let sql = format!(
        "with reach as ({REACH}),
         named as ({BACKING_SELECT})
         select ap.id, ap.slug, ap.name, named.display_name as via
           from reach
           join account a on a.id = reach.account_id and a.identity_id = $2
           join application ap on ap.id = reach.app_id
           join named on named.id = reach.backing_id
          group by ap.id, ap.slug, ap.name, named.display_name
          order by ap.name, via"
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(org_id)
        .bind(identity_id)
        .fetch_all(pool)
        .await?;
    let mut out: Vec<AppHeld> = Vec::new();
    for r in &rows {
        let id: Uuid = r.get("id");
        let via: String = r.get("via");
        if let Some(last) = out.last_mut()
            && last.id == id
        {
            last.via.push(via);
            continue;
        }
        out.push(AppHeld {
            id,
            slug: r.get("slug"),
            name: r.get("name"),
            via: vec![via],
        });
    }
    Ok(out)
}

/// How many apps the organisation has defined.
pub async fn count(pool: &PgPool, org_id: Uuid) -> sqlx::Result<i64> {
    sqlx::query_scalar("select count(*) from application where org_id = $1")
        .bind(org_id)
        .fetch_one(pool)
        .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backing_kinds_round_trip() {
        for k in [
            BackingKind::Resource,
            BackingKind::Entitlement,
            BackingKind::Source,
        ] {
            assert_eq!(BackingKind::parse(k.as_str()), Some(k));
        }
        assert_eq!(BackingKind::parse("group"), None);
    }

    #[test]
    fn input_is_trimmed() {
        let (n, d, i) = tidy(&AppInput {
            name: "  Droids ".into(),
            description: " Field service ".into(),
            instructions: "".into(),
        });
        assert_eq!(
            (n.as_str(), d.as_str(), i.as_str()),
            ("Droids", "Field service", "")
        );
    }
}
