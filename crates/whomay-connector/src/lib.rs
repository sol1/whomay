//! The connector contract: how whomay observes a system and acts on it.
//!
//! Two kinds of connector implement it: native Rust connectors (this trait,
//! directly) and ConductorOne Baton connectors driven over gRPC (the
//! [`baton`] module, behind the `baton` feature). Both produce the same
//! [`Observation`]s, keyed by the identifiers the target system uses, so the
//! rest of whomay never knows which it is talking to. Mapping those
//! observations onto whomay's own ids and bitemporal rows is the ingest
//! step's job, not the connector's.

#![deny(unsafe_code)]

#[cfg(feature = "baton")]
pub mod baton;

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use whomay_core::EntitlementPurpose;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    /// Full snapshot of resources, entitlements and grants.
    Sync,
    /// Grant and revoke entitlements in the target system.
    Provision,
    /// Open a ticket for a human to provision.
    Ticketing,
    /// Incremental change events between snapshots.
    EventFeed,
}

/// What a connector is and what it can do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Descriptor {
    pub slug: String,
    pub name: String,
    pub capabilities: Vec<Capability>,
}

/// A resource as the target system identifies it: its type's id and its own
/// id within that type. Stable across syncs; what whomay keys on.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ResourceRef {
    pub resource_type: String,
    pub external_id: String,
}

impl ResourceRef {
    pub fn new(resource_type: impl Into<String>, external_id: impl Into<String>) -> Self {
        Self {
            resource_type: resource_type.into(),
            external_id: external_id.into(),
        }
    }
}

impl std::fmt::Display for ResourceRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}", self.resource_type, self.external_id)
    }
}

/// An entitlement as the target identifies it. `external_id` is the
/// target's own identifier and is what grants are matched on; `slug` is
/// the human-scale name within the resource and the fallback when the
/// target gives grants and entitlements different identifiers.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct EntitlementRef {
    pub resource: ResourceRef,
    pub external_id: String,
    pub slug: String,
}

/// A kind of thing in the target system: user, group, app, role, repo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObservedResourceType {
    pub slug: String,
    pub name: String,
    /// Lower-case trait names: `user`, `group`, `role`, `app`, `secret`, and
    /// whatever else the connector declares.
    pub traits: Vec<String>,
    pub description: Option<String>,
}

impl ObservedResourceType {
    pub fn is_user(&self) -> bool {
        self.traits.iter().any(|t| t == "user")
    }
}

/// The user-specific facts a connector reports for a user-trait resource.
/// These become the account's attributes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObservedUser {
    pub login: Option<String>,
    pub login_aliases: Vec<String>,
    pub emails: Vec<String>,
    pub primary_email: Option<String>,
    pub employee_ids: Vec<String>,
    /// `enabled`, `disabled`, `deleted`, `pending`.
    pub status: Option<String>,
    /// `human`, `service`, `system`.
    pub account_type: Option<String>,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub last_login: Option<OffsetDateTime>,
    pub mfa_enabled: Option<bool>,
    pub sso_enabled: Option<bool>,
    pub given_name: Option<String>,
    pub family_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObservedResource {
    #[serde(rename = "ref")]
    pub r#ref: ResourceRef,
    pub display_name: String,
    pub parent: Option<ResourceRef>,
    /// Free-form facts about the resource: description, profile, status.
    pub attrs: serde_json::Value,
    /// Present when the resource's type has the `user` trait.
    pub user: Option<ObservedUser>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObservedEntitlement {
    pub resource: ResourceRef,
    /// The target's own identifier for the entitlement.
    pub external_id: String,
    pub slug: String,
    pub display_name: String,
    pub description: Option<String>,
    pub purpose: EntitlementPurpose,
    pub attrs: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObservedGrant {
    /// The target's own id for the grant, when it has one.
    pub external_id: String,
    pub entitlement: EntitlementRef,
    /// A user, or a group or role whose holders inherit the entitlement.
    pub principal: ResourceRef,
    /// For a non-user principal: identifiers (external ids or slugs) of the
    /// principal's entitlements whose holders inherit this grant (Baton's
    /// `GrantExpandable`). Empty means "use the principal's membership
    /// entitlement".
    pub expands_via: Vec<String>,
    pub attrs: serde_json::Value,
}

/// A grant to revoke: what the target holds, identified as the connector
/// reported it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrantRef {
    /// The target's own id for the grant (`ObservedGrant::external_id`).
    pub external_id: String,
    pub entitlement: EntitlementRef,
    pub principal: ResourceRef,
}

/// One fact seen in the target system during a sync.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Observation {
    ResourceType(ObservedResourceType),
    Resource(ObservedResource),
    Entitlement(ObservedEntitlement),
    Grant(ObservedGrant),
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncSummary {
    pub resource_types: usize,
    pub resources: usize,
    pub entitlements: usize,
    pub grants: usize,
}

impl SyncSummary {
    pub fn record(&mut self, observation: &Observation) {
        match observation {
            Observation::ResourceType(_) => self.resource_types += 1,
            Observation::Resource(_) => self.resources += 1,
            Observation::Entitlement(_) => self.entitlements += 1,
            Observation::Grant(_) => self.grants += 1,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("connector configuration: {0}")]
    Config(String),
    #[error("target system: {0}")]
    Target(String),
    #[error("connector process: {0}")]
    Process(String),
    #[error("connector protocol: {0}")]
    Protocol(String),
    #[error("not supported by this connector: {0}")]
    Unsupported(&'static str),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// Receives observations as a connector produces them. `Send` so a sync can
/// run on a background task.
pub trait Sink: Send {
    fn observe(&mut self, observation: Observation) -> Result<(), Error>;
}

/// A connector for one kind of system.
#[allow(async_fn_in_trait)]
pub trait Connector {
    fn descriptor(&self) -> Descriptor;

    /// Stream a full snapshot of the system into `sink`.
    async fn sync(&self, sink: &mut dyn Sink) -> Result<SyncSummary, Error>;
}

/// Keeps every observation in memory. For tests and small runs.
#[derive(Debug, Default)]
pub struct VecSink(pub Vec<Observation>);

impl Sink for VecSink {
    fn observe(&mut self, observation: Observation) -> Result<(), Error> {
        self.0.push(observation);
        Ok(())
    }
}
