//! Ingest against a real Postgres. Needs `DATABASE_URL`; skipped otherwise.
//! Uses a throwaway system slug so it can run against a shared database.

use serde_json::json;
use sqlx::Row;
use whomay_connector::{
    EntitlementRef, Observation, ObservedEntitlement, ObservedGrant, ObservedResource,
    ObservedResourceType, ObservedUser, ResourceRef,
};
use whomay_core::EntitlementPurpose;

fn snapshot(users: &[&str], members: &[&str], group_name: &str) -> Vec<Observation> {
    let group = ResourceRef::new("group", "g1");
    let mut out = vec![
        Observation::ResourceType(ObservedResourceType {
            slug: "user".into(),
            name: "User".into(),
            traits: vec!["user".into()],
            description: None,
        }),
        Observation::ResourceType(ObservedResourceType {
            slug: "group".into(),
            name: "Group".into(),
            traits: vec!["group".into()],
            description: None,
        }),
        Observation::Resource(ObservedResource {
            r#ref: group.clone(),
            display_name: group_name.into(),
            parent: None,
            attrs: json!({}),
            user: None,
        }),
        Observation::Entitlement(ObservedEntitlement {
            resource: group.clone(),
            external_id: "group:g1".into(),
            slug: "member".into(),
            display_name: "Member".into(),
            description: None,
            purpose: EntitlementPurpose::Assignment,
            attrs: json!({}),
        }),
    ];
    for u in users {
        out.push(Observation::Resource(ObservedResource {
            r#ref: ResourceRef::new("user", *u),
            display_name: u.to_uppercase(),
            parent: None,
            attrs: json!({}),
            user: Some(ObservedUser {
                login: Some(u.to_string()),
                ..Default::default()
            }),
        }));
    }
    for m in members {
        out.push(Observation::Grant(ObservedGrant {
            external_id: format!("g1:{m}"),
            // As baton-jumpcloud does: the grant names the entitlement by
            // id only, and the slug derived from it is useless.
            entitlement: EntitlementRef {
                resource: group.clone(),
                external_id: "group:g1".into(),
                slug: "group:g1".into(),
            },
            principal: ResourceRef::new("user", *m),
            expands_via: vec![],
            attrs: json!({}),
        }));
    }
    out
}

#[tokio::test]
async fn facts_are_closed_not_deleted() {
    let Ok(url) = std::env::var("DATABASE_URL") else {
        eprintln!("DATABASE_URL not set; skipping");
        return;
    };
    let pool = whomay_db::connect(&url).await.unwrap();
    whomay_db::migrate(&pool).await.unwrap();
    let org = whomay_db::queries::default_org_id(&pool).await.unwrap();
    let slug = format!("test-{}", uuid::Uuid::now_v7());
    let system = whomay_db::queries::upsert_system(
        &pool,
        org,
        &whomay_db::queries::SystemInput {
            slug: slug.clone(),
            name: "t".into(),
            connector: None,
            config: json!({}),
            identity_source: false,
            provisioning: false,
            sync_interval_secs: None,
        },
    )
    .await
    .unwrap();

    let first = whomay_sync::ingest::ingest(
        &pool,
        system.id,
        &snapshot(&["alice", "bob"], &["alice", "bob"], "Engineering"),
    )
    .await
    .unwrap();
    assert_eq!((first.accounts_new, first.grants_new), (2, 2), "{first:?}");
    assert_eq!(
        (first.entitlements, first.stub_entitlements),
        (1, 0),
        "grants matched the listed entitlement by id"
    );

    // Bob leaves the group, the group is renamed, nothing else changes.
    let second = whomay_sync::ingest::ingest(
        &pool,
        system.id,
        &snapshot(&["alice", "bob"], &["alice"], "Platform Engineering"),
    )
    .await
    .unwrap();
    assert_eq!(second.closed_grants, 1, "{second:?}");
    assert_eq!(
        second.resources_changed, 1,
        "renamed group is updated in place"
    );
    assert_eq!(second.resources_new, 0, "{second:?}");
    assert_eq!(
        second.closed_entitlements, 0,
        "the group's entitlement keeps its id"
    );
    assert_eq!(second.grants_new, 0, "alice's membership keeps its row");
    assert_eq!((second.accounts_new, second.closed_accounts), (0, 0));

    // The group kept its id and got its new name; bob's membership row
    // still exists, closed, and alice's is untouched.
    let group_rows: Vec<(String, bool)> = sqlx::query(
        "select display_name, upper_inf(validity) as current from resource r
          where r.system_id = $1 and r.external_id = 'g1' order by lower(validity)",
    )
    .bind(system.id)
    .fetch_all(&pool)
    .await
    .unwrap()
    .iter()
    .map(|r| (r.get("display_name"), r.get("current")))
    .collect();
    assert_eq!(group_rows, vec![("Platform Engineering".to_string(), true)]);
    let grants: Vec<(String, bool)> = sqlx::query(
        "select a.external_id, upper_inf(g.validity) as current
           from access_grant g join account a on a.id = g.principal_id
          where a.system_id = $1 order by a.external_id",
    )
    .bind(system.id)
    .fetch_all(&pool)
    .await
    .unwrap()
    .iter()
    .map(|r| (r.get("external_id"), r.get("current")))
    .collect();
    assert_eq!(
        grants,
        vec![("alice".to_string(), true), ("bob".to_string(), false)]
    );

    let current = whomay_db::queries::current_grants(&pool, system.id)
        .await
        .unwrap();
    assert_eq!(current.len(), 1);
    assert_eq!(current[0].principal.display_name, "ALICE");

    // Bob rejoins: a second holding period, the first stays closed.
    let third = whomay_sync::ingest::ingest(
        &pool,
        system.id,
        &snapshot(&["alice", "bob"], &["alice", "bob"], "Platform Engineering"),
    )
    .await
    .unwrap();
    assert_eq!((third.grants_new, third.closed_grants), (1, 0), "{third:?}");
    let bob_periods: i64 = sqlx::query_scalar(
        "select count(*) from access_grant g join account a on a.id = g.principal_id
          where a.system_id = $1 and a.external_id = 'bob'",
    )
    .bind(system.id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(bob_periods, 2);

    // Leave nothing behind in a shared database. Grants reference their
    // sync run without a cascade, so they go first; cascades take the rest.
    sqlx::query(
        "delete from access_grant where sync_run_id in (select id from sync_run where system_id = $1)",
    )
    .bind(system.id)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("delete from system where id = $1")
        .bind(system.id)
        .execute(&pool)
        .await
        .unwrap();
}
