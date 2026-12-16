//! Effective access: what a principal ends up holding once nested group
//! membership is followed, with every path that explains it.
//!
//! This is the core of "why does this person have this" and of simulation:
//! build an [`AccessGraph`] from a set of grants (real or hypothetical) and
//! ask it questions. No database involved.

use std::collections::{HashMap, VecDeque};

use time::OffsetDateTime;

use crate::{EntitlementId, Grant, GrantStatus, Principal};

/// An entitlement a principal holds, with every distinct chain of
/// membership entitlements that leads there. An empty path is a direct
/// grant. Paths never repeat a hop and come shortest first, so something
/// held both directly and through a group lists the direct path first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectiveGrant {
    pub entitlement: EntitlementId,
    pub paths: Vec<Vec<EntitlementId>>,
}

impl EffectiveGrant {
    pub fn is_direct(&self) -> bool {
        self.paths.iter().any(Vec::is_empty)
    }

    /// The shortest path; empty when held directly.
    pub fn shortest(&self) -> &[EntitlementId] {
        self.paths.first().map(Vec::as_slice).unwrap_or(&[])
    }
}

/// Bounds on path enumeration. Real directories have few hops, but a
/// pathological graph could have exponentially many simple paths.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Longest chain of memberships followed.
    pub max_depth: usize,
    /// Paths kept per entitlement; further ones are dropped.
    pub max_paths_per_entitlement: usize,
    /// Total (principal, path) states expanded before giving up.
    pub max_expansions: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_depth: 12,
            max_paths_per_entitlement: 32,
            max_expansions: 50_000,
        }
    }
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
            let held = holds.entry(g.principal).or_default();
            if !held.contains(&g.entitlement_id) {
                held.push(g.entitlement_id);
            }
        }
        Self { holds }
    }

    /// Everything `principal` holds, directly or through nested membership,
    /// with every path, under [`Limits::default`].
    pub fn effective(&self, principal: Principal) -> Vec<EffectiveGrant> {
        self.effective_with(principal, Limits::default())
    }

    /// Holding a membership entitlement makes its group a principal
    /// (`Principal::Entitlement`), whose own grants are then followed.
    /// Breadth-first over (principal, path) states, so paths arrive
    /// shortest first; a hop already on the path is not followed again,
    /// so cycles terminate.
    pub fn effective_with(&self, principal: Principal, limits: Limits) -> Vec<EffectiveGrant> {
        let mut order: Vec<EntitlementId> = Vec::new();
        let mut paths: HashMap<EntitlementId, Vec<Vec<EntitlementId>>> = HashMap::new();
        let mut queue: VecDeque<(Principal, Vec<EntitlementId>)> = VecDeque::new();
        queue.push_back((principal, Vec::new()));
        let mut expansions = 0usize;

        while let Some((p, path)) = queue.pop_front() {
            expansions += 1;
            if expansions > limits.max_expansions {
                break;
            }
            for &e in self.holds.get(&p).into_iter().flatten() {
                if path.contains(&e) {
                    continue;
                }
                let known = paths.entry(e).or_insert_with(|| {
                    order.push(e);
                    Vec::new()
                });
                if known.len() >= limits.max_paths_per_entitlement {
                    continue;
                }
                known.push(path.clone());
                if path.len() < limits.max_depth
                    && self.holds.contains_key(&Principal::Entitlement(e))
                {
                    let mut next = path.clone();
                    next.push(e);
                    queue.push_back((Principal::Entitlement(e), next));
                }
            }
        }

        order
            .into_iter()
            .map(|entitlement| EffectiveGrant {
                paths: paths.remove(&entitlement).unwrap_or_default(),
                entitlement,
            })
            .collect()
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
                    paths: vec![vec![]]
                },
                EffectiveGrant {
                    entitlement: admins,
                    paths: vec![vec![eng]]
                },
                EffectiveGrant {
                    entitlement: repo_admin,
                    paths: vec![vec![eng, admins]]
                },
            ]
        );
        assert!(got[0].is_direct());
        assert_eq!(got[2].shortest(), &[eng, admins]);
    }

    #[test]
    fn every_path_is_reported_direct_first() {
        let alice = Principal::Account(AccountId::new());
        let ops = EntitlementId::new(); // group "ops"
        let oncall = EntitlementId::new(); // group "on-call"
        let pager = EntitlementId::new(); // app access

        let grants = [
            grant(alice, pager),
            grant(alice, ops),
            grant(alice, oncall),
            grant(Principal::Entitlement(ops), pager),
            grant(Principal::Entitlement(ops), oncall),
            grant(Principal::Entitlement(oncall), pager),
        ];
        let got = AccessGraph::at(&grants, NOW).effective(alice);
        let pager_paths = &got.iter().find(|g| g.entitlement == pager).unwrap().paths;
        assert_eq!(
            pager_paths,
            &vec![vec![], vec![ops], vec![oncall], vec![ops, oncall]]
        );
        let oncall_paths = &got.iter().find(|g| g.entitlement == oncall).unwrap().paths;
        assert_eq!(oncall_paths, &vec![vec![], vec![ops]]);
    }

    #[test]
    fn cycles_terminate_and_limits_hold() {
        let alice = Principal::Account(AccountId::new());
        let a = EntitlementId::new();
        let b = EntitlementId::new();
        let grants = [
            grant(alice, a),
            grant(Principal::Entitlement(a), b),
            grant(Principal::Entitlement(b), a),
        ];
        let graph = AccessGraph::at(&grants, NOW);
        let got = graph.effective(alice);
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].paths, vec![vec![]]);
        assert_eq!(got[1].paths, vec![vec![a]]);

        let shallow = graph.effective_with(
            alice,
            Limits {
                max_depth: 0,
                ..Limits::default()
            },
        );
        assert_eq!(shallow.len(), 1, "depth 0 means direct grants only");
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
