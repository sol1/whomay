//! Writes one sync's observations into the inventory tables.
//!
//! Resources, accounts and entitlements are *incarnations*: a row keeps its
//! id for as long as the thing is continuously observed, so grants and
//! entitlements can reference it without dangling when its name or
//! attributes change. Those attributes are updated in place (with
//! `recorded_at` bumped). A thing that vanishes has its `validity` closed;
//! one that reappears is a new incarnation with a new id. Grants are
//! holding periods: one row per stretch of time a principal held an
//! entitlement. Nothing is ever deleted.
//!
//! Grants arrive keyed by the target's identifiers. A user principal becomes
//! `Principal::Account`; a group or role principal becomes
//! `Principal::Entitlement` through its membership entitlement, which is what
//! lets `whomay_core::derive` expand nested membership later.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgPool, Postgres, Row, Transaction};
use uuid::Uuid;
use whomay_connector::{
    EntitlementRef, Observation, ObservedEntitlement, ObservedGrant, ObservedResource,
    ObservedResourceType, ObservedUser, ResourceRef,
};
use whomay_core::EntitlementPurpose;

#[derive(Debug, thiserror::Error)]
pub enum IngestError {
    #[error(transparent)]
    Db(#[from] sqlx::Error),
}

#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct IngestReport {
    pub sync_run_id: Uuid,
    pub resource_types: usize,
    pub resources: usize,
    pub resources_new: usize,
    pub resources_changed: usize,
    pub accounts: usize,
    pub accounts_new: usize,
    pub accounts_changed: usize,
    pub entitlements: usize,
    pub entitlements_new: usize,
    pub entitlements_changed: usize,
    pub grants: usize,
    pub grants_new: usize,
    pub closed_resources: u64,
    pub closed_accounts: u64,
    pub closed_entitlements: u64,
    pub closed_grants: u64,
    /// Grants whose group or role principal has no membership entitlement
    /// to expand through. Recorded, not stored.
    pub unresolved_principals: usize,
    /// Resources referenced by a grant or entitlement but never listed.
    pub stub_resources: usize,
    /// Entitlements named by a grant but never listed.
    pub stub_entitlements: usize,
    /// Resources whose declared parent was never listed.
    pub missing_parents: usize,
}

/// Opens a sync run in the `running` state.
pub async fn start_run(pool: &PgPool, system_id: Uuid) -> Result<Uuid, IngestError> {
    Ok(
        sqlx::query_scalar("insert into sync_run (system_id) values ($1) returning id")
            .bind(system_id)
            .fetch_one(pool)
            .await?,
    )
}

/// Marks a run failed with the reason; used when the connector itself
/// fails before there is anything to ingest.
pub async fn fail_run(pool: &PgPool, run_id: Uuid, error: &str) -> Result<(), IngestError> {
    sqlx::query(
        "update sync_run set finished_at = now(), status = 'failed', error = $2 where id = $1",
    )
    .bind(run_id)
    .bind(error)
    .execute(pool)
    .await?;
    Ok(())
}

/// Marks every run still "running" as failed. Runs live in this process,
/// so after a restart none of them can still be going; left alone they
/// would read as syncing forever and block the next run for hours.
/// Returns how many were closed.
pub async fn fail_orphaned_runs(pool: &PgPool) -> Result<u64, IngestError> {
    let n = sqlx::query(
        "update sync_run set finished_at = now(), status = 'failed',
                error = 'the server restarted during the sync'
          where status = 'running'",
    )
    .execute(pool)
    .await?
    .rows_affected();
    Ok(n)
}

/// Starts a run and ingests into it.
pub async fn ingest(
    pool: &PgPool,
    system_id: Uuid,
    observations: &[Observation],
) -> Result<IngestReport, IngestError> {
    let run_id = start_run(pool, system_id).await?;
    ingest_into(pool, system_id, run_id, observations).await
}

/// Ingests into an open run and closes it as succeeded or failed.
pub async fn ingest_into(
    pool: &PgPool,
    system_id: Uuid,
    run_id: Uuid,
    observations: &[Observation],
) -> Result<IngestReport, IngestError> {
    // Resource types the source's config, or the resources themselves,
    // call network controls get the trait before anything is written.
    let config: Value = sqlx::query_scalar("select config from system where id = $1")
        .bind(system_id)
        .fetch_one(pool)
        .await?;
    let observations = crate::network::mark(observations, &config);
    let mut tx = pool.begin().await?;
    let result = apply(&mut tx, system_id, run_id, &observations).await;
    match result {
        Ok(report) => {
            tx.commit().await?;
            sqlx::query(
                "update sync_run set finished_at = now(), status = 'succeeded', stats = $2 where id = $1",
            )
            .bind(run_id)
            .bind(json!(report))
            .execute(pool)
            .await?;
            Ok(report)
        }
        Err(error) => {
            drop(tx);
            fail_run(pool, run_id, &error.to_string()).await?;
            Err(error)
        }
    }
}

type Tx<'a> = Transaction<'a, Postgres>;

struct Ingest<'a> {
    tx: &'a mut Tx<'static>,
    system_id: Uuid,
    run_id: Uuid,
    report: IngestReport,
    /// resource type slug → (row id, traits)
    types: HashMap<String, (Uuid, Vec<String>)>,
    /// current resource row for each observed resource
    resources: HashMap<ResourceRef, Uuid>,
    accounts: HashMap<ResourceRef, Uuid>,
    /// current entitlement row and purpose, by (resource, external id)
    entitlements: HashMap<(ResourceRef, String), (Uuid, EntitlementPurpose)>,
    /// the same rows by (resource, slug), for targets whose grants name
    /// entitlements differently from their listings
    entitlements_by_slug: HashMap<(ResourceRef, String), (Uuid, EntitlementPurpose)>,
    touched_resources: Vec<Uuid>,
    touched_accounts: Vec<Uuid>,
    touched_entitlements: Vec<Uuid>,
    touched_grants: Vec<Uuid>,
}

async fn apply(
    tx: &mut Tx<'static>,
    system_id: Uuid,
    run_id: Uuid,
    observations: &[Observation],
) -> Result<IngestReport, IngestError> {
    let mut ingest = Ingest {
        tx,
        system_id,
        run_id,
        report: IngestReport {
            sync_run_id: run_id,
            ..Default::default()
        },
        types: HashMap::new(),
        resources: HashMap::new(),
        accounts: HashMap::new(),
        entitlements: HashMap::new(),
        entitlements_by_slug: HashMap::new(),
        touched_resources: Vec::new(),
        touched_accounts: Vec::new(),
        touched_entitlements: Vec::new(),
        touched_grants: Vec::new(),
    };

    let mut resource_types = Vec::new();
    let mut resources = Vec::new();
    let mut entitlements = Vec::new();
    let mut grants = Vec::new();
    for o in observations {
        match o {
            Observation::ResourceType(rt) => resource_types.push(rt),
            Observation::Resource(r) => resources.push(r),
            Observation::Entitlement(e) => entitlements.push(e),
            Observation::Grant(g) => grants.push(g),
        }
    }

    for rt in resource_types {
        ingest.resource_type(rt).await?;
    }
    ingest.resources(&resources).await?;
    for e in entitlements {
        ingest.entitlement(e).await?;
    }
    for g in grants {
        ingest.grant(g).await?;
    }
    ingest.close_unobserved().await?;
    Ok(ingest.report)
}

/// What to call an account. Connectors sometimes give a nameless user its
/// own id as the display name; the email or login says more.
fn account_name(display_name: &str, external_id: &str, user: &ObservedUser) -> String {
    let given = display_name.trim();
    if !given.is_empty() && given != external_id {
        return given.to_string();
    }
    user.primary_email
        .as_deref()
        .or(user.login.as_deref())
        .or_else(|| user.emails.first().map(String::as_str))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(given)
        .to_string()
}

impl Ingest<'_> {
    async fn resource_type(&mut self, rt: &ObservedResourceType) -> Result<Uuid, IngestError> {
        let id: Uuid = sqlx::query_scalar(
            "insert into resource_type (system_id, slug, name, traits) values ($1, $2, $3, $4)
             on conflict (system_id, slug) do update set name = excluded.name, traits = excluded.traits
             returning id",
        )
        .bind(self.system_id)
        .bind(&rt.slug)
        .bind(&rt.name)
        .bind(&rt.traits)
        .fetch_one(&mut **self.tx)
        .await?;
        self.types.insert(rt.slug.clone(), (id, rt.traits.clone()));
        self.report.resource_types += 1;
        Ok(id)
    }

    /// The row id for a resource type slug, declaring it if the connector
    /// never listed it.
    async fn type_id(&mut self, slug: &str) -> Result<(Uuid, bool), IngestError> {
        if let Some((id, traits)) = self.types.get(slug) {
            return Ok((*id, traits.iter().any(|t| t == "user")));
        }
        tracing::warn!(
            slug,
            "resource type used but never listed; declaring it without traits"
        );
        let id = self
            .resource_type(&ObservedResourceType {
                slug: slug.into(),
                name: slug.into(),
                traits: vec![],
                description: None,
            })
            .await?;
        Ok((id, false))
    }

    /// Parents before children, so `parent_id` can be filled in on insert.
    async fn resources(&mut self, resources: &[&ObservedResource]) -> Result<(), IngestError> {
        let listed: HashSet<&ResourceRef> = resources.iter().map(|r| &r.r#ref).collect();
        let mut pending: Vec<&ObservedResource> = resources.to_vec();
        while !pending.is_empty() {
            let mut next = Vec::new();
            let mut progressed = false;
            for r in pending {
                let ready = match &r.parent {
                    None => true,
                    Some(p) => self.resources.contains_key(p) || !listed.contains(p),
                };
                if ready {
                    self.resource(r).await?;
                    progressed = true;
                } else {
                    next.push(r);
                }
            }
            pending = next;
            if !progressed {
                // Only cycles get here; break them by ignoring parents.
                for r in pending.drain(..) {
                    let mut detached = r.clone();
                    detached.parent = None;
                    self.report.missing_parents += 1;
                    self.resource(&detached).await?;
                }
            }
        }
        Ok(())
    }

    async fn resource(&mut self, r: &ObservedResource) -> Result<Uuid, IngestError> {
        if let Some(id) = self.resources.get(&r.r#ref) {
            return Ok(*id);
        }
        let (type_id, is_user) = self.type_id(&r.r#ref.resource_type).await?;
        let parent_id = match &r.parent {
            None => None,
            Some(p) => {
                let id = self.resources.get(p).copied();
                if id.is_none() {
                    self.report.missing_parents += 1;
                }
                id
            }
        };
        let existing = sqlx::query(
            "select id, display_name, parent_id, attrs from resource
              where system_id = $1 and resource_type_id = $2 and external_id = $3 and upper_inf(validity)",
        )
        .bind(self.system_id)
        .bind(type_id)
        .bind(&r.r#ref.external_id)
        .fetch_optional(&mut **self.tx)
        .await?;

        let id = match existing {
            Some(row) => {
                let id: Uuid = row.get("id");
                let unchanged = row.get::<String, _>("display_name") == r.display_name
                    && row.get::<Option<Uuid>, _>("parent_id") == parent_id
                    && row.get::<Value, _>("attrs") == r.attrs;
                if !unchanged {
                    self.report.resources_changed += 1;
                    sqlx::query(
                        "update resource set display_name = $2, parent_id = $3, attrs = $4, recorded_at = now()
                          where id = $1",
                    )
                    .bind(id)
                    .bind(&r.display_name)
                    .bind(parent_id)
                    .bind(&r.attrs)
                    .execute(&mut **self.tx)
                    .await?;
                }
                id
            }
            None => {
                self.report.resources_new += 1;
                sqlx::query_scalar(
                    "insert into resource (system_id, resource_type_id, external_id, display_name, parent_id, attrs)
                     values ($1, $2, $3, $4, $5, $6) returning id",
                )
                .bind(self.system_id)
                .bind(type_id)
                .bind(&r.r#ref.external_id)
                .bind(&r.display_name)
                .bind(parent_id)
                .bind(&r.attrs)
                .fetch_one(&mut **self.tx)
                .await?
            }
        };
        self.report.resources += 1;
        self.touched_resources.push(id);
        self.resources.insert(r.r#ref.clone(), id);

        if is_user {
            let user = r.user.clone().unwrap_or_default();
            let name = account_name(&r.display_name, &r.r#ref.external_id, &user);
            self.account(&r.r#ref, id, &name, &user).await?;
        }
        Ok(id)
    }

    async fn account(
        &mut self,
        r#ref: &ResourceRef,
        resource_id: Uuid,
        display_name: &str,
        user: &ObservedUser,
    ) -> Result<Uuid, IngestError> {
        let attrs = compact(serde_json::to_value(user).unwrap_or(Value::Null));
        let existing = sqlx::query(
            "select id, resource_id, display_name, attrs from account
              where system_id = $1 and external_id = $2 and upper_inf(validity)",
        )
        .bind(self.system_id)
        .bind(&r#ref.external_id)
        .fetch_optional(&mut **self.tx)
        .await?;
        let id = match existing {
            Some(row) => {
                let id: Uuid = row.get("id");
                let unchanged = row.get::<Option<Uuid>, _>("resource_id") == Some(resource_id)
                    && row.get::<String, _>("display_name") == display_name
                    && row.get::<Value, _>("attrs") == attrs;
                if !unchanged {
                    self.report.accounts_changed += 1;
                    sqlx::query(
                        "update account set resource_id = $2, display_name = $3, attrs = $4, recorded_at = now()
                          where id = $1",
                    )
                    .bind(id)
                    .bind(resource_id)
                    .bind(display_name)
                    .bind(&attrs)
                    .execute(&mut **self.tx)
                    .await?;
                }
                id
            }
            None => {
                self.report.accounts_new += 1;
                sqlx::query_scalar(
                    "insert into account (system_id, resource_id, external_id, display_name, attrs)
                     values ($1, $2, $3, $4, $5) returning id",
                )
                .bind(self.system_id)
                .bind(resource_id)
                .bind(&r#ref.external_id)
                .bind(display_name)
                .bind(&attrs)
                .fetch_one(&mut **self.tx)
                .await?
            }
        };
        self.report.accounts += 1;
        self.touched_accounts.push(id);
        self.accounts.insert(r#ref.clone(), id);
        Ok(id)
    }

    /// A resource referenced but never listed: recorded as a placeholder so
    /// the grant or entitlement that mentions it is not lost.
    async fn stub_resource(&mut self, r#ref: &ResourceRef) -> Result<Uuid, IngestError> {
        if let Some(id) = self.resources.get(r#ref) {
            return Ok(*id);
        }
        self.report.stub_resources += 1;
        self.resource(&ObservedResource {
            r#ref: r#ref.clone(),
            display_name: r#ref.external_id.clone(),
            parent: None,
            attrs: json!({ "stub": true }),
            user: None,
        })
        .await
    }

    async fn entitlement(&mut self, e: &ObservedEntitlement) -> Result<Uuid, IngestError> {
        let key = (e.resource.clone(), e.external_id.clone());
        if let Some((id, _)) = self.entitlements.get(&key) {
            return Ok(*id);
        }
        if let Some((id, _)) = self
            .entitlements_by_slug
            .get(&(e.resource.clone(), e.slug.clone()))
        {
            let id = *id;
            self.entitlements.insert(key, (id, e.purpose));
            return Ok(id);
        }
        let resource_id = self.stub_resource(&e.resource).await?;
        let purpose = purpose_name(e.purpose);
        let existing = sqlx::query(
            "select id, display_name, purpose::text as purpose, attrs, external_id from entitlement
              where resource_id = $1 and slug = $2 and upper_inf(validity)",
        )
        .bind(resource_id)
        .bind(&e.slug)
        .fetch_optional(&mut **self.tx)
        .await?;
        let id = match existing {
            Some(row) => {
                let id: Uuid = row.get("id");
                let unchanged = row.get::<String, _>("display_name") == e.display_name
                    && row.get::<String, _>("purpose") == purpose
                    && row.get::<Value, _>("attrs") == e.attrs
                    && row.get::<Option<String>, _>("external_id").as_deref()
                        == Some(e.external_id.as_str());
                if !unchanged {
                    self.report.entitlements_changed += 1;
                    sqlx::query(
                        "update entitlement set display_name = $2, purpose = $3::entitlement_purpose, attrs = $4,
                                external_id = $5, recorded_at = now() where id = $1",
                    )
                    .bind(id)
                    .bind(&e.display_name)
                    .bind(purpose)
                    .bind(&e.attrs)
                    .bind(&e.external_id)
                    .execute(&mut **self.tx)
                    .await?;
                }
                id
            }
            None => {
                self.report.entitlements_new += 1;
                sqlx::query_scalar(
                    "insert into entitlement (resource_id, slug, display_name, purpose, attrs, external_id)
                     values ($1, $2, $3, $4::entitlement_purpose, $5, $6) returning id",
                )
                .bind(resource_id)
                .bind(&e.slug)
                .bind(&e.display_name)
                .bind(purpose)
                .bind(&e.attrs)
                .bind(&e.external_id)
                .fetch_one(&mut **self.tx)
                .await?
            }
        };
        self.report.entitlements += 1;
        self.touched_entitlements.push(id);
        self.entitlements.insert(key, (id, e.purpose));
        self.entitlements_by_slug
            .insert((e.resource.clone(), e.slug.clone()), (id, e.purpose));
        Ok(id)
    }

    /// An entitlement a grant refers to, by the target's id first and the
    /// slug second.
    fn find_entitlement(&self, r#ref: &EntitlementRef) -> Option<Uuid> {
        self.entitlements
            .get(&(r#ref.resource.clone(), r#ref.external_id.clone()))
            .or_else(|| {
                self.entitlements_by_slug
                    .get(&(r#ref.resource.clone(), r#ref.slug.clone()))
            })
            .map(|(id, _)| *id)
    }

    /// Membership-style entitlement of a group or role principal, through
    /// which its members hold the grant. `hints` are external ids or slugs.
    fn membership_entitlement(&self, principal: &ResourceRef, hints: &[String]) -> Option<Uuid> {
        let find = |name: &str| {
            let key = (principal.clone(), name.to_string());
            self.entitlements
                .get(&key)
                .or_else(|| self.entitlements_by_slug.get(&key))
                .map(|(id, _)| *id)
        };
        hints
            .iter()
            .find_map(|s| find(s))
            .or_else(|| {
                ["member", "members", "membership", "assigned", "assignment"]
                    .iter()
                    .find_map(|s| find(s))
            })
            .or_else(|| {
                self.entitlements
                    .iter()
                    .filter(|((r, _), (_, p))| {
                        r == principal && *p == EntitlementPurpose::Assignment
                    })
                    .map(|(_, (id, _))| *id)
                    .next()
            })
    }

    async fn grant(&mut self, g: &ObservedGrant) -> Result<(), IngestError> {
        let entitlement_id = match self.find_entitlement(&g.entitlement) {
            Some(id) => id,
            None => {
                tracing::debug!(entitlement = ?g.entitlement, "grant names an entitlement that was never listed; declaring it");
                self.report.stub_entitlements += 1;
                self.entitlement(&ObservedEntitlement {
                    resource: g.entitlement.resource.clone(),
                    external_id: g.entitlement.external_id.clone(),
                    slug: g.entitlement.slug.clone(),
                    display_name: g.entitlement.slug.clone(),
                    description: None,
                    purpose: EntitlementPurpose::Permission,
                    attrs: json!({ "stub": true }),
                })
                .await?
            }
        };

        let (_, principal_is_user) = self.type_id(&g.principal.resource_type).await?;
        let (kind, principal_id) = if principal_is_user {
            let id = match self.accounts.get(&g.principal) {
                Some(id) => *id,
                None => {
                    self.stub_resource(&g.principal).await?;
                    match self.accounts.get(&g.principal) {
                        Some(id) => *id,
                        None => {
                            self.report.unresolved_principals += 1;
                            return Ok(());
                        }
                    }
                }
            };
            ("account", id)
        } else {
            self.stub_resource(&g.principal).await?;
            match self.membership_entitlement(&g.principal, &g.expands_via) {
                Some(id) => ("entitlement", id),
                None => {
                    tracing::debug!(principal = %g.principal, "no membership entitlement to expand the grant through");
                    self.report.unresolved_principals += 1;
                    return Ok(());
                }
            }
        };

        let existing: Option<Uuid> = sqlx::query_scalar(
            "select id from access_grant
              where entitlement_id = $1 and principal_kind = $2::principal_kind and principal_id = $3
                and status = 'observed' and upper_inf(validity)",
        )
        .bind(entitlement_id)
        .bind(kind)
        .bind(principal_id)
        .fetch_optional(&mut **self.tx)
        .await?;
        let id = match existing {
            Some(id) => id,
            None => {
                self.report.grants_new += 1;
                sqlx::query_scalar(
                    "insert into access_grant (entitlement_id, principal_kind, principal_id, status, provenance, sync_run_id, attrs)
                     values ($1, $2::principal_kind, $3, 'observed', 'direct', $4, $5) returning id",
                )
                .bind(entitlement_id)
                .bind(kind)
                .bind(principal_id)
                .bind(self.run_id)
                .bind(&g.attrs)
                .fetch_one(&mut **self.tx)
                .await?
            }
        };
        self.report.grants += 1;
        self.touched_grants.push(id);
        Ok(())
    }

    async fn close_unobserved(&mut self) -> Result<(), IngestError> {
        self.report.closed_grants = sqlx::query(
            "update access_grant g set validity = tstzrange(lower(g.validity), now(), '[)')
               from entitlement e join resource r on r.id = e.resource_id
              where g.entitlement_id = e.id and r.system_id = $1 and g.status = 'observed'
                and upper_inf(g.validity) and g.id <> all($2)",
        )
        .bind(self.system_id)
        .bind(&self.touched_grants)
        .execute(&mut **self.tx)
        .await?
        .rows_affected();
        self.report.closed_entitlements = sqlx::query(
            "update entitlement e set validity = tstzrange(lower(e.validity), now(), '[)')
               from resource r
              where e.resource_id = r.id and r.system_id = $1
                and upper_inf(e.validity) and e.id <> all($2)",
        )
        .bind(self.system_id)
        .bind(&self.touched_entitlements)
        .execute(&mut **self.tx)
        .await?
        .rows_affected();
        self.report.closed_accounts = sqlx::query(
            "update account set validity = tstzrange(lower(validity), now(), '[)')
              where system_id = $1 and upper_inf(validity) and id <> all($2)",
        )
        .bind(self.system_id)
        .bind(&self.touched_accounts)
        .execute(&mut **self.tx)
        .await?
        .rows_affected();
        self.report.closed_resources = sqlx::query(
            "update resource set validity = tstzrange(lower(validity), now(), '[)')
              where system_id = $1 and upper_inf(validity) and id <> all($2)",
        )
        .bind(self.system_id)
        .bind(&self.touched_resources)
        .execute(&mut **self.tx)
        .await?
        .rows_affected();
        Ok(())
    }
}

fn purpose_name(p: EntitlementPurpose) -> &'static str {
    match p {
        EntitlementPurpose::Assignment => "assignment",
        EntitlementPurpose::Permission => "permission",
        EntitlementPurpose::Ownership => "ownership",
    }
}

/// Drops nulls and empty arrays so stored attributes stay comparable and
/// small.
fn compact(value: Value) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.into_iter()
                .filter(|(_, v)| !matches!(v, Value::Null))
                .filter(|(_, v)| !matches!(v, Value::Array(a) if a.is_empty()))
                .map(|(k, v)| (k, compact(v)))
                .collect(),
        ),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nameless_accounts_take_their_email() {
        let user = ObservedUser {
            primary_email: Some("jane+admin@x.io".into()),
            login: Some("jane.admin".into()),
            ..Default::default()
        };
        assert_eq!(account_name("Jane Admin", "abc", &user), "Jane Admin");
        assert_eq!(account_name("abc", "abc", &user), "jane+admin@x.io");
        assert_eq!(account_name("", "abc", &user), "jane+admin@x.io");
        let login_only = ObservedUser {
            login: Some("svc".into()),
            ..Default::default()
        };
        assert_eq!(account_name("abc", "abc", &login_only), "svc");
        assert_eq!(account_name("abc", "abc", &ObservedUser::default()), "abc");
    }

    #[test]
    fn compact_drops_nulls_and_empty_lists() {
        let v = json!({"a": null, "b": [], "c": {"d": null, "e": 1}, "f": "x"});
        assert_eq!(compact(v), json!({"c": {"e": 1}, "f": "x"}));
    }
}
