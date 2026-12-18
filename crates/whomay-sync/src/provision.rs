//! Making changes in a target system through its connector: granting an
//! approved request, revoking a grant a review decided against.
//!
//! Only systems with `provisioning` on may be changed. The connector is
//! started with `BATON_PROVISIONING=true`, asked once, and stopped; the
//! next sync shows whether the change landed.

use sqlx::{PgPool, Row};
use uuid::Uuid;
use whomay_connector::{EntitlementRef, GrantRef, ObservedGrant, ResourceRef};
use whomay_db::queries::SystemRow;

use crate::{SyncError, connector_env, connector_for};

#[derive(Debug, thiserror::Error)]
pub enum ProvisionError {
    #[error("whomay may not make changes in {0}: provisioning is off for that system")]
    NotEnabled(String),
    #[error("{0}")]
    Missing(String),
    #[error(transparent)]
    Config(#[from] SyncError),
    #[error(transparent)]
    Connector(#[from] whomay_connector::Error),
    #[error(transparent)]
    Db(#[from] sqlx::Error),
}

/// An entitlement as the connector names it.
async fn entitlement_ref(
    pool: &PgPool,
    entitlement_id: Uuid,
) -> Result<EntitlementRef, ProvisionError> {
    let row = sqlx::query(
        "select e.slug, e.external_id, r.external_id as resource_external_id, rt.slug as resource_type
           from entitlement e join resource r on r.id = e.resource_id
           join resource_type rt on rt.id = r.resource_type_id
          where e.id = $1",
    )
    .bind(entitlement_id)
    .fetch_optional(pool)
    .await?
    .ok_or_else(|| ProvisionError::Missing(format!("entitlement {entitlement_id} not found")))?;
    let external_id: Option<String> = row.get("external_id");
    let external_id = external_id.ok_or_else(|| {
        ProvisionError::Missing(
            "the connector's id for this entitlement is not known yet; sync the system first"
                .into(),
        )
    })?;
    Ok(EntitlementRef {
        resource: ResourceRef::new(
            row.get::<String, _>("resource_type"),
            row.get::<String, _>("resource_external_id"),
        ),
        external_id,
        slug: row.get("slug"),
    })
}

/// An account as the connector names it: its user resource.
async fn account_ref(pool: &PgPool, account_id: Uuid) -> Result<ResourceRef, ProvisionError> {
    let row = sqlx::query(
        "select a.external_id,
                coalesce((select rt.slug from resource r join resource_type rt on rt.id = r.resource_type_id where r.id = a.resource_id),
                         (select rt.slug from resource_type rt where rt.system_id = a.system_id and rt.traits @> array['user'] order by rt.slug limit 1))
                    as resource_type
           from account a where a.id = $1",
    )
    .bind(account_id)
    .fetch_optional(pool)
    .await?
    .ok_or_else(|| ProvisionError::Missing(format!("account {account_id} not found")))?;
    let resource_type: Option<String> = row.get("resource_type");
    let resource_type = resource_type.ok_or_else(|| {
        ProvisionError::Missing("the system has no user resource type to grant to".into())
    })?;
    Ok(ResourceRef::new(
        resource_type,
        row.get::<String, _>("external_id"),
    ))
}

/// Grants `entitlement_id` to `account_id` in the system.
pub async fn grant(
    pool: &PgPool,
    system: &SystemRow,
    entitlement_id: Uuid,
    account_id: Uuid,
) -> Result<Vec<ObservedGrant>, ProvisionError> {
    if !system.provisioning {
        return Err(ProvisionError::NotEnabled(system.slug.clone()));
    }
    let entitlement = entitlement_ref(pool, entitlement_id).await?;
    let principal = account_ref(pool, account_id).await?;
    let connector = connector_for(system, connector_env(pool, system).await?)?;
    tracing::info!(system = %system.slug, ?entitlement, ?principal, "granting through the connector");
    Ok(connector.grant(&entitlement, &principal).await?)
}

/// Revokes a current grant held by an account in the system.
pub async fn revoke(
    pool: &PgPool,
    system: &SystemRow,
    grant_id: Uuid,
) -> Result<(), ProvisionError> {
    if !system.provisioning {
        return Err(ProvisionError::NotEnabled(system.slug.clone()));
    }
    let row = sqlx::query(
        "select g.entitlement_id, g.principal_kind::text as kind, g.principal_id, g.attrs->>'baton_id' as baton_id
           from access_grant g where g.id = $1",
    )
    .bind(grant_id)
    .fetch_optional(pool)
    .await?
    .ok_or_else(|| ProvisionError::Missing(format!("grant {grant_id} not found")))?;
    if row.get::<String, _>("kind") != "account" {
        return Err(ProvisionError::Missing(
            "only grants held by an account can be revoked".into(),
        ));
    }
    let entitlement = entitlement_ref(pool, row.get("entitlement_id")).await?;
    let principal = account_ref(pool, row.get("principal_id")).await?;
    let external_id: Option<String> = row.get("baton_id");
    let grant = GrantRef {
        external_id: external_id
            .unwrap_or_else(|| format!("{}:{}", entitlement.external_id, principal.external_id)),
        entitlement,
        principal,
    };
    let connector = connector_for(system, connector_env(pool, system).await?)?;
    tracing::info!(system = %system.slug, ?grant, "revoking through the connector");
    connector.revoke(&grant).await?;
    Ok(())
}
