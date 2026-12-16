//! Effective access: what a principal ends up holding once nested group
//! membership is followed, with the path that explains it.
//!
//! This is the core of "why does this person have this" and of simulation:
//! build an [`AccessGraph`] from a set of grants (real or hypothetical) and
//! ask it questions. No database involved.

use std::collections::{HashMap, HashSet, VecDeque};

use time::OffsetDateTime;

use crate::{EntitlementId, Grant, GrantStatus, Principal};

/// An entitlement a principal holds, with the chain of membership
/// entitlements that leads there. `via` is empty for a direct grant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectiveGrant {
    pub entitlement: EntitlementId,
    pub via: Vec<EntitlementId>,
}

/// Direct grants in force at one instant, indexed by principal.
#[derive(Debug, Default)]
pub struct AccessGraph {
    holds: HashMap<Principal, Vec<EntitlementId>>,
}

impl AccessGraph {
    /// Build from grants, keeping those valid at `at` and not revoked.
    pub fn at<'a>(grants: impl IntoIterator<Item = &'a Grant>, at: OffsetDateTime) -> Self {
        let mut holds: HashMap<Principal, Vec<EntitlementId>> = HashMap::new();
        for g in grants {
            if g.status == GrantStatus::Revoked || !g.validity.contains(at) {
                continue;
            }
            holds.entry(g.principal).or_default().push(g.entitlement_id);
        }
        Self { holds }
    }

    /// Everything `principal` holds, directly or through nested membership.
    ///
    /// Holding a membership entitlement makes its group a principal
    /// (`Principal::Entitlement`), whose own grants are then followed.
    /// Breadth-first, so each entitlement is reported once, by a shortest
    /// path. Cycles terminate.
    pub fn effective(&self, principal: Principal) -> Vec<EffectiveGrant> {
        let mut out = Vec::new();
        let mut seen: HashSet<EntitlementId> = HashSet::new();
        let mut queue: VecDeque<(Principal, Vec<EntitlementId>)> = VecDeque::new();
        queue.push_back((principal, Vec::new()));

        while let Some((p, via)) = queue.pop_front() {
            for &e in self.holds.get(&p).into_iter().flatten() {
                if !seen.insert(e) {
                    continue;
                }
                out.push(EffectiveGrant {
                    entitlement: e,
                    via: via.clone(),
                });
                let mut next = via.clone();
                next.push(e);
                queue.push_back((Principal::Entitlement(e), next));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::*;
    use time::macros::datetime;

    const T0: OffsetDateTime = datetime!(2026-01-01 00:00 UTC);
    const NOW: OffsetDateTime = datetime!(2026-06-01 00:00 UTC);

    fn grant(principal: Principal, entitlement: EntitlementId) -> Grant {
        Grant {
            id: GrantId::new(),
            entitlement_id: entitlement,
            principal,
            status: GrantStatus::Observed,
            provenance: Provenance::Direct,
            sync_run_id: None,
            validity: Validity::starting(T0),
            recorded_at: T0,
        }
    }

    #[test]
    fn follows_nested_groups_and_explains_the_path() {
        let alice = Principal::Account(AccountId::new());
        let eng = EntitlementId::new(); // membership of group "engineering"
        let admins = EntitlementId::new(); // membership of group "repo-admins"
        let repo_admin = EntitlementId::new(); // permission on the repository

        let grants = [
            grant(alice, eng),
            grant(Principal::Entitlement(eng), admins),
            grant(Principal::Entitlement(admins), repo_admin),
        ];

        let got = AccessGraph::at(&grants, NOW).effective(alice);
        assert_eq!(
            got,
            vec![
                EffectiveGrant {
                    entitlement: eng,
                    via: vec![]
                },
                EffectiveGrant {
                    entitlement: admins,
                    via: vec![eng]
                },
                EffectiveGrant {
                    entitlement: repo_admin,
                    via: vec![eng, admins]
                },
            ]
        );
    }

    #[test]
    fn cycles_terminate() {
        let alice = Principal::Account(AccountId::new());
        let a = EntitlementId::new();
        let b = EntitlementId::new();
        let grants = [
            grant(alice, a),
            grant(Principal::Entitlement(a), b),
            grant(Principal::Entitlement(b), a),
        ];
        let got = AccessGraph::at(&grants, NOW).effective(alice);
        assert_eq!(got.len(), 2);
        assert_eq!(got[1].via, vec![a]);
    }

    #[test]
    fn expired_and_revoked_grants_are_ignored() {
        let alice = Principal::Account(AccountId::new());
        let mut expired = grant(alice, EntitlementId::new());
        expired.validity = Validity::between(T0, datetime!(2026-03-01 00:00 UTC));
        let mut revoked = grant(alice, EntitlementId::new());
        revoked.status = GrantStatus::Revoked;
        let future = {
            let mut g = grant(alice, EntitlementId::new());
            g.validity = Validity::starting(datetime!(2027-01-01 00:00 UTC));
            g
        };

        let graph = AccessGraph::at([&expired, &revoked, &future], NOW);
        assert!(graph.effective(alice).is_empty());
        assert_eq!(
            graph.effective(Principal::Account(AccountId::new())),
            vec![]
        );
    }
}
