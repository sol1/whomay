//! Bundles (ADR-0020): named sets of apps a joiner or mover case can start
//! from, kept beside the apps. A line is an app and, for a backed app, the
//! entitlement to grant, named by external id like a backing (ADR-0018);
//! without one, a source-backed app means an account there and a manual
//! app means a step. "Clone" is the bundle implied by what a person holds,
//! and can be saved as one. A bundle may name the title it suits.

use serde::{Deserialize, Serialize};
use sqlx::{PgPool, Row};
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::apps::{self, AppRef, Layer};
use crate::cases::{Proposed, Target};
use crate::groups::slug_of;
use crate::queries::{EntitlementSummary, ResourceSummary, SystemRef};

/// A bundle, named.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct BundleRef {
    pub id: Uuid,
    pub slug: String,
    pub name: String,
}

/// One line of a bundle.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct BundleItem {
    pub id: Uuid,
    pub app: AppRef,
    pub app_id: Uuid,
    /// What the line asks for: an entitlement, an account in a source, or
    /// a manual app's step.
    pub target: Target,
    pub system: Option<SystemRef>,
    pub system_id: Option<Uuid>,
    pub resource_external_id: Option<String>,
    pub entitlement_external_id: Option<String>,
    /// What the source shows for the entitlement now; its external id
    /// when the source does not currently show it.
    pub display_name: String,
    /// Whether the source currently shows what the line names.
    pub live: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct Bundle {
    pub id: Uuid,
    pub slug: String,
    pub name: String,
    pub description: String,
    /// The title this bundle suits, if any.
    pub title_match: Option<String>,
    pub items: Vec<BundleItem>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct BundleInput {
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub title_match: Option<String>,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct BundleItemInput {
    pub app_id: Uuid,
    /// For an entitlement or an account: the source.
    pub system_id: Option<Uuid>,
    pub resource_external_id: Option<String>,
    pub entitlement_external_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BundleError {
    NameTaken,
    NoSuchApp,
    NoSuchSource,
    /// An entitlement line without its resource, or a source line for an
    /// app the source does not back.
    Incomplete,
    Duplicate,
}

const ITEM_SELECT: &str = "
    select bi.id, bi.bundle_id, bi.app_id, bi.system_id, bi.resource_external_id, bi.entitlement_external_id,
           ap.slug as app_slug, ap.name as app_name,
           s.slug as system_slug, s.name as system_name,
           case when bi.entitlement_external_id is not null then coalesce(e.display_name || ' on ' || r.display_name, bi.entitlement_external_id)
                when bi.system_id is not null then 'an account in ' || s.name
                else ap.name end as display_name,
           case when bi.entitlement_external_id is not null then e.id is not null else true end as live,
           coalesce(rt.traits @> array['network'], false) as network
      from bundle_item bi
      join application ap on ap.id = bi.app_id
      left join system s on s.id = bi.system_id
      left join resource r on bi.resource_external_id is not null and r.system_id = bi.system_id
                          and r.external_id = bi.resource_external_id and upper_inf(r.validity)
      left join resource_type rt on rt.id = r.resource_type_id
      left join entitlement e on bi.entitlement_external_id is not null and e.resource_id = r.id
                             and e.external_id = bi.entitlement_external_id and upper_inf(e.validity)
";

fn item_from(r: &sqlx::postgres::PgRow) -> BundleItem {
    let entitlement: Option<String> = r.get("entitlement_external_id");
    let system_id: Option<Uuid> = r.get("system_id");
    let target = if entitlement.is_some() {
        Target::Entitlement
    } else if system_id.is_some() {
        Target::Account
    } else {
        Target::App
    };
    BundleItem {
        id: r.get("id"),
        app: AppRef {
            slug: r.get("app_slug"),
            name: r.get("app_name"),
            layer: Layer::of(r.get("network")),
        },
        app_id: r.get("app_id"),
        target,
        system: r
            .get::<Option<String>, _>("system_slug")
            .map(|slug| SystemRef {
                slug,
                name: r.get("system_name"),
            }),
        system_id,
        resource_external_id: r.get("resource_external_id"),
        entitlement_external_id: entitlement,
        display_name: r.get("display_name"),
        live: r.get("live"),
    }
}

async fn items_of(pool: &PgPool, bundle_ids: &[Uuid]) -> sqlx::Result<Vec<(Uuid, BundleItem)>> {
    let sql = format!("{ITEM_SELECT} where bi.bundle_id = any($1) order by ap.name, display_name");
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(bundle_ids)
        .fetch_all(pool)
        .await?;
    Ok(rows
        .iter()
        .map(|r| (r.get::<Uuid, _>("bundle_id"), item_from(r)))
        .collect())
}

const BUNDLE_SELECT: &str =
    "select id, slug, name, description, title_match, created_at, updated_at from bundle";

async fn assemble(pool: &PgPool, rows: Vec<sqlx::postgres::PgRow>) -> sqlx::Result<Vec<Bundle>> {
    let ids: Vec<Uuid> = rows.iter().map(|r| r.get("id")).collect();
    let mut items: std::collections::BTreeMap<Uuid, Vec<BundleItem>> =
        std::collections::BTreeMap::new();
    for (bundle_id, item) in items_of(pool, &ids).await? {
        items.entry(bundle_id).or_default().push(item);
    }
    Ok(rows
        .iter()
        .map(|r| {
            let id: Uuid = r.get("id");
            let mine = items.remove(&id).unwrap_or_default();
            Bundle {
                id,
                slug: r.get("slug"),
                name: r.get("name"),
                description: r.get("description"),
                title_match: r.get("title_match"),
                items: mine,
                created_at: r.get("created_at"),
                updated_at: r.get("updated_at"),
            }
        })
        .collect())
}

pub async fn list(pool: &PgPool, org_id: Uuid) -> sqlx::Result<Vec<Bundle>> {
    let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
        "{BUNDLE_SELECT} where org_id = $1 order by name"
    )))
    .bind(org_id)
    .fetch_all(pool)
    .await?;
    assemble(pool, rows).await
}

pub async fn by_slug(pool: &PgPool, org_id: Uuid, slug: &str) -> sqlx::Result<Option<Bundle>> {
    let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
        "{BUNDLE_SELECT} where org_id = $1 and slug = $2"
    )))
    .bind(org_id)
    .bind(slug)
    .fetch_all(pool)
    .await?;
    Ok(assemble(pool, rows).await?.pop())
}

pub async fn by_id(pool: &PgPool, org_id: Uuid, id: Uuid) -> sqlx::Result<Option<Bundle>> {
    let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
        "{BUNDLE_SELECT} where org_id = $1 and id = $2"
    )))
    .bind(org_id)
    .bind(id)
    .fetch_all(pool)
    .await?;
    Ok(assemble(pool, rows).await?.pop())
}

fn tidy(input: &BundleInput) -> (String, String, Option<String>) {
    let name = input.name.trim().to_string();
    let title = input
        .title_match
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_string);
    (name, input.description.trim().to_string(), title)
}

pub async fn create(
    pool: &PgPool,
    org_id: Uuid,
    input: &BundleInput,
    actor: &str,
) -> sqlx::Result<Result<Bundle, BundleError>> {
    let (name, description, title) = tidy(input);
    let slug = slug_of(&name);
    if name.is_empty() || slug.is_empty() {
        return Ok(Err(BundleError::Incomplete));
    }
    let taken: bool =
        sqlx::query_scalar("select exists (select 1 from bundle where org_id = $1 and slug = $2)")
            .bind(org_id)
            .bind(&slug)
            .fetch_one(pool)
            .await?;
    if taken {
        return Ok(Err(BundleError::NameTaken));
    }
    let mut tx = pool.begin().await?;
    let id: Uuid = sqlx::query_scalar(
        "insert into bundle (org_id, slug, name, description, title_match) values ($1, $2, $3, $4, $5) returning id",
    )
    .bind(org_id)
    .bind(&slug)
    .bind(&name)
    .bind(&description)
    .bind(&title)
    .fetch_one(&mut *tx)
    .await?;
    crate::audit::record(
        &mut tx,
        org_id,
        crate::audit::Entry {
            actor_kind: "user",
            actor_id: actor,
            action: "bundle.created",
            subject_kind: "bundle",
            subject_id: Some(id),
            payload: serde_json::json!({ "name": name, "slug": slug, "title_match": title }),
        },
    )
    .await?;
    tx.commit().await?;
    Ok(Ok(by_id(pool, org_id, id).await?.expect("just created")))
}

pub async fn update(
    pool: &PgPool,
    org_id: Uuid,
    id: Uuid,
    input: &BundleInput,
    actor: &str,
) -> sqlx::Result<Result<Option<Bundle>, BundleError>> {
    let (name, description, title) = tidy(input);
    let slug = slug_of(&name);
    if name.is_empty() || slug.is_empty() {
        return Ok(Err(BundleError::Incomplete));
    }
    let taken: bool = sqlx::query_scalar(
        "select exists (select 1 from bundle where org_id = $1 and slug = $2 and id <> $3)",
    )
    .bind(org_id)
    .bind(&slug)
    .bind(id)
    .fetch_one(pool)
    .await?;
    if taken {
        return Ok(Err(BundleError::NameTaken));
    }
    let mut tx = pool.begin().await?;
    let n = sqlx::query(
        "update bundle set slug = $3, name = $4, description = $5, title_match = $6, updated_at = now()
          where id = $1 and org_id = $2",
    )
    .bind(id)
    .bind(org_id)
    .bind(&slug)
    .bind(&name)
    .bind(&description)
    .bind(&title)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if n == 0 {
        return Ok(Ok(None));
    }
    crate::audit::record(
        &mut tx,
        org_id,
        crate::audit::Entry {
            actor_kind: "user",
            actor_id: actor,
            action: "bundle.updated",
            subject_kind: "bundle",
            subject_id: Some(id),
            payload: serde_json::json!({ "name": name, "slug": slug, "title_match": title }),
        },
    )
    .await?;
    tx.commit().await?;
    Ok(Ok(by_id(pool, org_id, id).await?))
}

pub async fn delete(pool: &PgPool, org_id: Uuid, id: Uuid, actor: &str) -> sqlx::Result<bool> {
    let mut tx = pool.begin().await?;
    let name: Option<String> =
        sqlx::query_scalar("delete from bundle where id = $1 and org_id = $2 returning name")
            .bind(id)
            .bind(org_id)
            .fetch_optional(&mut *tx)
            .await?;
    let Some(name) = name else {
        return Ok(false);
    };
    crate::audit::record(
        &mut tx,
        org_id,
        crate::audit::Entry {
            actor_kind: "user",
            actor_id: actor,
            action: "bundle.deleted",
            subject_kind: "bundle",
            subject_id: Some(id),
            payload: serde_json::json!({ "name": name }),
        },
    )
    .await?;
    tx.commit().await?;
    Ok(true)
}

/// Adds a line. The app must be the organisation's; an entitlement line
/// names its source and resource; a source line names a source that
/// backs the app.
pub async fn add_item(
    pool: &PgPool,
    org_id: Uuid,
    bundle_id: Uuid,
    input: &BundleItemInput,
    actor: &str,
) -> sqlx::Result<Result<BundleItem, BundleError>> {
    let app_ok: bool = sqlx::query_scalar(
        "select exists (select 1 from application where id = $1 and org_id = $2)",
    )
    .bind(input.app_id)
    .bind(org_id)
    .fetch_one(pool)
    .await?;
    if !app_ok {
        return Ok(Err(BundleError::NoSuchApp));
    }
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
    if entitlement.is_some() && (input.system_id.is_none() || resource.is_none()) {
        return Ok(Err(BundleError::Incomplete));
    }
    if let Some(system_id) = input.system_id {
        let source_ok: bool = sqlx::query_scalar(
            "select exists (select 1 from application_backing b join system s on s.id = b.system_id
                             where b.app_id = $1 and b.system_id = $2 and s.org_id = $3)",
        )
        .bind(input.app_id)
        .bind(system_id)
        .bind(org_id)
        .fetch_one(pool)
        .await?;
        if !source_ok {
            return Ok(Err(BundleError::NoSuchSource));
        }
    }
    let mut tx = pool.begin().await?;
    let id: Option<Uuid> = sqlx::query_scalar(
        "insert into bundle_item (bundle_id, app_id, system_id, resource_external_id, entitlement_external_id)
         select $1, $2, $3, $4, $5 from bundle where id = $1 and org_id = $6
         on conflict do nothing returning id",
    )
    .bind(bundle_id)
    .bind(input.app_id)
    .bind(input.system_id)
    .bind(resource)
    .bind(entitlement)
    .bind(org_id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(id) = id else {
        return Ok(Err(BundleError::Duplicate));
    };
    crate::audit::record(
        &mut tx,
        org_id,
        crate::audit::Entry {
            actor_kind: "user",
            actor_id: actor,
            action: "bundle.item_added",
            subject_kind: "bundle",
            subject_id: Some(bundle_id),
            payload: serde_json::json!({
                "app": input.app_id, "system": input.system_id,
                "resource": resource, "entitlement": entitlement,
            }),
        },
    )
    .await?;
    sqlx::query("update bundle set updated_at = now() where id = $1")
        .bind(bundle_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    let sql = format!("{ITEM_SELECT} where bi.id = $1");
    let row = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(id)
        .fetch_one(pool)
        .await?;
    Ok(Ok(item_from(&row)))
}

pub async fn remove_item(
    pool: &PgPool,
    org_id: Uuid,
    bundle_id: Uuid,
    item_id: Uuid,
    actor: &str,
) -> sqlx::Result<bool> {
    let mut tx = pool.begin().await?;
    let n = sqlx::query(
        "delete from bundle_item bi using bundle b
          where bi.id = $1 and bi.bundle_id = $2 and b.id = bi.bundle_id and b.org_id = $3",
    )
    .bind(item_id)
    .bind(bundle_id)
    .bind(org_id)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if n == 0 {
        return Ok(false);
    }
    crate::audit::record(
        &mut tx,
        org_id,
        crate::audit::Entry {
            actor_kind: "user",
            actor_id: actor,
            action: "bundle.item_removed",
            subject_kind: "bundle",
            subject_id: Some(bundle_id),
            payload: serde_json::json!({ "item": item_id }),
        },
    )
    .await?;
    sqlx::query("update bundle set updated_at = now() where id = $1")
        .bind(bundle_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(true)
}

/// Saves what a person holds as a bundle: one line per entitlement that
/// leads to an app, per source an app is backed by, per manual app. The
/// lines are named by external id, so they outlive the person's grants.
pub async fn save_from_person(
    pool: &PgPool,
    org_id: Uuid,
    identity_id: Uuid,
    input: &BundleInput,
    actor: &str,
) -> sqlx::Result<Result<Bundle, BundleError>> {
    let holdings = crate::cases::holdings(pool, org_id, identity_id, "").await?;
    let bundle = match create(pool, org_id, input, actor).await? {
        Ok(b) => b,
        Err(e) => return Ok(Err(e)),
    };
    let app_ids: std::collections::HashMap<String, Uuid> =
        sqlx::query("select id, slug from application where org_id = $1")
            .bind(org_id)
            .fetch_all(pool)
            .await?
            .iter()
            .map(|r| (r.get::<String, _>("slug"), r.get::<Uuid, _>("id")))
            .collect();
    for p in &holdings {
        let item = match p.target {
            Target::Entitlement => {
                let Some(e) = &p.entitlement else { continue };
                let Some(system) = &p.system else { continue };
                let system_id: Option<Uuid> =
                    sqlx::query_scalar("select id from system where org_id = $1 and slug = $2")
                        .bind(org_id)
                        .bind(&system.slug)
                        .fetch_optional(pool)
                        .await?;
                let Some(system_id) = system_id else { continue };
                // The entitlement may lead to several apps; the bundle
                // lists it under each.
                let mut added = 0;
                for app in &p.apps {
                    let Some(app_id) = app_ids.get(&app.slug) else {
                        continue;
                    };
                    let input = BundleItemInput {
                        app_id: *app_id,
                        system_id: Some(system_id),
                        resource_external_id: Some(e.resource.external_id.clone()),
                        entitlement_external_id: Some(e.external_id.clone()),
                    };
                    if add_item(pool, org_id, bundle.id, &input, actor)
                        .await?
                        .is_ok()
                    {
                        added += 1;
                    }
                }
                let _ = added;
                continue;
            }
            Target::Account => {
                let Some(system_id) = p.system_id else {
                    continue;
                };
                let Some(app) = p.apps.first() else { continue };
                let Some(app_id) = app_ids.get(&app.slug) else {
                    continue;
                };
                BundleItemInput {
                    app_id: *app_id,
                    system_id: Some(system_id),
                    resource_external_id: None,
                    entitlement_external_id: None,
                }
            }
            Target::App => {
                let Some(app_id) = p.app_id else { continue };
                BundleItemInput {
                    app_id,
                    system_id: None,
                    resource_external_id: None,
                    entitlement_external_id: None,
                }
            }
            Target::Grant => continue,
        };
        // Duplicates and dead lines are skipped, not errors.
        let _ = add_item(pool, org_id, bundle.id, &item, actor).await?;
    }
    Ok(Ok(by_id(pool, org_id, bundle.id)
        .await?
        .expect("just created")))
}

/// Each line of a bundle as a proposal, resolved to what the sources show
/// now. A line the source no longer shows is left out.
pub async fn proposal(
    pool: &PgPool,
    org_id: Uuid,
    bundle_id: Uuid,
) -> sqlx::Result<Option<Vec<Proposed>>> {
    let Some(bundle) = by_id(pool, org_id, bundle_id).await? else {
        return Ok(None);
    };
    let why = format!("in the bundle {}", bundle.name);
    let mut out = Vec::new();
    for item in &bundle.items {
        match item.target {
            Target::Entitlement => {
                let (Some(system_id), Some(resource), Some(entitlement)) = (
                    item.system_id,
                    &item.resource_external_id,
                    &item.entitlement_external_id,
                ) else {
                    continue;
                };
                let row = sqlx::query(
                    "select e.id as entitlement_id, e.external_id as entitlement_external_id, e.slug as entitlement_slug,
                            e.display_name as entitlement_name, e.purpose::text as purpose,
                            r.id as resource_id, rt.slug as resource_type, rt.traits as resource_traits,
                            r.external_id as resource_external_id, r.display_name as resource_name,
                            s.slug as system_slug, s.name as system_name
                       from entitlement e
                       join resource r on r.id = e.resource_id
                       join resource_type rt on rt.id = r.resource_type_id
                       join system s on s.id = r.system_id
                      where r.system_id = $1 and r.external_id = $2 and e.external_id = $3
                        and upper_inf(r.validity) and upper_inf(e.validity)",
                )
                .bind(system_id)
                .bind(resource)
                .bind(entitlement)
                .fetch_optional(pool)
                .await?;
                let Some(r) = row else { continue };
                let entitlement_id: Uuid = r.get("entitlement_id");
                if out.iter().any(|p: &Proposed| {
                    p.entitlement
                        .as_ref()
                        .is_some_and(|e| e.id == entitlement_id)
                }) {
                    continue;
                }
                out.push(Proposed {
                    change: None,
                    grant_id: None,
                    account_id: None,
                    target: Target::Entitlement,
                    entitlement: Some(EntitlementSummary {
                        id: entitlement_id,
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
                    apps: apps::reached_from(pool, entitlement_id).await?,
                    why: why.clone(),
                });
            }
            Target::Account => {
                let Some(system_id) = item.system_id else {
                    continue;
                };
                if out.iter().any(|p: &Proposed| {
                    p.target == Target::Account && p.system_id == Some(system_id)
                }) {
                    continue;
                }
                out.push(Proposed {
                    change: None,
                    grant_id: None,
                    account_id: None,
                    target: Target::Account,
                    entitlement: None,
                    system: item.system.clone(),
                    system_id: Some(system_id),
                    app: None,
                    app_id: None,
                    apps: apps::over_source(pool, system_id).await?,
                    why: why.clone(),
                });
            }
            Target::App => {
                out.push(Proposed {
                    change: None,
                    grant_id: None,
                    account_id: None,
                    target: Target::App,
                    entitlement: None,
                    system: None,
                    system_id: None,
                    app: Some(item.app.clone()),
                    app_id: Some(item.app_id),
                    apps: vec![item.app.clone()],
                    why: why.clone(),
                });
            }
            Target::Grant => {}
        }
    }
    Ok(Some(out))
}
