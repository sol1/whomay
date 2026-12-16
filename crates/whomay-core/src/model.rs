//! The domain model.
//!
//! The shape follows what every access-governance product converged on
//! (Baton, Veza, midPoint): an **identity** is a person or workload; a
//! **system** exposes a tree of **resources**; a resource offers
//! **entitlements**; a **grant** gives an entitlement to a principal. An
//! **account** is an identity's presence in a system and is an orphan until
//! correlated.
//!
//! Every fact carries a [`Validity`] (when it was true in the world) and a
//! `recorded_at` (when whomay learnt it). Facts are never deleted; their
//! validity is closed.

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use crate::ids::*;

/// Business time: when a fact was true in the world. The owning row's
/// `recorded_at` is transaction time: when whomay learnt it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Validity {
    #[serde(with = "time::serde::rfc3339")]
    pub from: OffsetDateTime,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub to: Option<OffsetDateTime>,
}

impl Validity {
    pub fn starting(from: OffsetDateTime) -> Self {
        Self { from, to: None }
    }

    pub fn between(from: OffsetDateTime, to: OffsetDateTime) -> Self {
        Self { from, to: Some(to) }
    }

    /// Half-open: `from <= at < to`.
    pub fn contains(&self, at: OffsetDateTime) -> bool {
        at >= self.from && self.to.is_none_or(|to| at < to)
    }

    pub fn is_current(&self) -> bool {
        self.to.is_none()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IdentityKind {
    Person,
    Service,
    Bot,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IdentityStatus {
    Active,
    Suspended,
    Deprovisioned,
}

/// A person, service account or bot. Every non-person identity has an
/// `owner_id`: the human who answers for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Identity {
    pub id: IdentityId,
    pub org_id: OrgId,
    pub kind: IdentityKind,
    pub status: IdentityStatus,
    pub display_name: String,
    pub primary_email: Option<String>,
    pub manager_id: Option<IdentityId>,
    pub owner_id: Option<IdentityId>,
    pub validity: Validity,
    #[serde(with = "time::serde::rfc3339")]
    pub recorded_at: OffsetDateTime,
}

impl Identity {
    /// A service or bot without a human owner is a governance gap.
    pub fn lacks_owner(&self) -> bool {
        self.kind != IdentityKind::Person && self.owner_id.is_none()
    }
}

/// An integrated application or platform.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct System {
    pub id: SystemId,
    pub org_id: OrgId,
    pub slug: String,
    pub name: String,
    /// Connector that observes it, e.g. `baton-okta` or `native-ldap`.
    pub connector: Option<String>,
}

/// Baton-style resource traits: what kind of thing a resource type is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trait {
    User,
    Group,
    Role,
    App,
    Secret,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceType {
    pub id: ResourceTypeId,
    pub system_id: SystemId,
    pub slug: String,
    pub name: String,
    pub traits: Vec<Trait>,
}

/// A thing inside a system that access can be granted on: an org, a
/// project, a repository, a group, a database.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resource {
    pub id: ResourceId,
    pub system_id: SystemId,
    pub resource_type_id: ResourceTypeId,
    pub external_id: String,
    pub display_name: String,
    pub parent_id: Option<ResourceId>,
    pub validity: Validity,
    #[serde(with = "time::serde::rfc3339")]
    pub recorded_at: OffsetDateTime,
}

/// An identity's presence in one system.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    pub id: AccountId,
    pub system_id: SystemId,
    /// `None` until correlated to an identity: an orphan account.
    pub identity_id: Option<IdentityId>,
    pub external_id: String,
    pub display_name: String,
    pub validity: Validity,
    #[serde(with = "time::serde::rfc3339")]
    pub recorded_at: OffsetDateTime,
}

impl Account {
    pub fn is_orphan(&self) -> bool {
        self.identity_id.is_none()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntitlementPurpose {
    /// Membership of something: a group, a role, a team.
    Assignment,
    /// A permission on the resource itself.
    Permission,
    /// Ownership of the resource: usually also a permission, called out so
    /// reviews can ask "who owns this".
    Ownership,
}

/// Something grantable on a resource.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entitlement {
    pub id: EntitlementId,
    pub resource_id: ResourceId,
    pub slug: String,
    pub display_name: String,
    pub purpose: EntitlementPurpose,
    pub validity: Validity,
    #[serde(with = "time::serde::rfc3339")]
    pub recorded_at: OffsetDateTime,
}

/// Who holds a grant. A group is a principal through its membership
/// entitlement: a grant to `Principal::Entitlement(members_of_g)` is held by
/// everyone who holds `members_of_g`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum Principal {
    Account(AccountId),
    Identity(IdentityId),
    Entitlement(EntitlementId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GrantStatus {
    /// Seen in the target system by a sync.
    Observed,
    /// Expected by policy or role; may or may not be observed yet.
    Intended,
    /// Requested or being provisioned.
    Pending,
    Revoked,
}

/// Why a grant exists. Governance is mostly the business of making this
/// something other than `Unknown`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Provenance {
    Direct,
    ViaGroup { group: EntitlementId },
    ViaRole { role: RoleId },
    Policy { policy: PolicyId },
    Request { request: RequestId },
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grant {
    pub id: GrantId,
    pub entitlement_id: EntitlementId,
    pub principal: Principal,
    pub status: GrantStatus,
    pub provenance: Provenance,
    pub sync_run_id: Option<SyncRunId>,
    pub validity: Validity,
    #[serde(with = "time::serde::rfc3339")]
    pub recorded_at: OffsetDateTime,
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::datetime;

    #[test]
    fn validity_is_half_open() {
        let v = Validity::between(
            datetime!(2026-01-01 00:00 UTC),
            datetime!(2026-02-01 00:00 UTC),
        );
        assert!(v.contains(datetime!(2026-01-01 00:00 UTC)));
        assert!(v.contains(datetime!(2026-01-31 23:59 UTC)));
        assert!(!v.contains(datetime!(2026-02-01 00:00 UTC)));
        assert!(!v.contains(datetime!(2025-12-31 23:59 UTC)));
        assert!(Validity::starting(datetime!(2026-01-01 00:00 UTC)).is_current());
    }

    #[test]
    fn principal_serialises_with_a_kind_tag() {
        let id = EntitlementId::new();
        let json = serde_json::to_value(Principal::Entitlement(id)).unwrap();
        assert_eq!(json["kind"], "entitlement");
        assert_eq!(json["id"], id.to_string());
    }
}
