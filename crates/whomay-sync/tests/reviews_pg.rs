//! Review campaigns: who gets asked, who may decide, and what is still
//! held afterwards. Needs `DATABASE_URL`; skipped otherwise.

use serde_json::json;
use uuid::Uuid;
use whomay_connector::{
    EntitlementRef, Observation, ObservedEntitlement, ObservedGrant, ObservedResource,
    ObservedResourceType, ObservedUser, ResourceRef,
};
use whomay_core::EntitlementPurpose;
use whomay_db::owners::{self, OwnerSource, OwnerSubject};
use whomay_db::reviews::{self, Decision, ReviewKind};

fn snapshot(domain: &str, carol_views_zeus: bool) -> Vec<Observation> {
    let apollo = ResourceRef::new("project", "p1");
    let zeus = ResourceRef::new("project", "p2");
    let mut out = vec![
        Observation::ResourceType(ObservedResourceType {
            slug: "user".into(),
            name: "User".into(),
            traits: vec!["user".into()],
            description: None,
        }),
        Observation::ResourceType(ObservedResourceType {
            slug: "project".into(),
            name: "Project".into(),
            traits: vec![],
            description: None,
        }),
    ];
    for (who, manager) in [
        ("alice", None),
        ("bob", Some("alice")),
        ("carol", Some("alice")),
    ] {
        let email = format!("{who}@{domain}");
        out.push(Observation::Resource(ObservedResource {
            r#ref: ResourceRef::new("user", who),
            display_name: who.to_uppercase(),
            parent: None,
            attrs: json!({ "profile": { "manager_id": manager } }),
            user: Some(ObservedUser {
                login: Some(email.clone()),
                primary_email: Some(email.clone()),
                emails: vec![email],
                ..Default::default()
            }),
        }));
    }
    for (r, name) in [(&apollo, "Apollo"), (&zeus, "Zeus")] {
        out.push(Observation::Resource(ObservedResource {
            r#ref: r.clone(),
            display_name: name.into(),
            parent: None,
            attrs: json!({}),
            user: None,
        }));
        for (slug, purpose) in [
            ("owner", EntitlementPurpose::Ownership),
            ("viewer", EntitlementPurpose::Permission),
        ] {
            out.push(Observation::Entitlement(ObservedEntitlement {
                resource: r.clone(),
                external_id: format!("{}:{slug}", r.external_id),
                slug: slug.into(),
                display_name: slug.into(),
                description: None,
                purpose,
                attrs: json!({}),
            }));
        }
    }
    let grant = |ent: &str, r: &ResourceRef, who: &str| {
        Observation::Grant(ObservedGrant {
            external_id: format!("{}:{ent}:{who}", r.external_id),
            entitlement: EntitlementRef {
                resource: r.clone(),
                external_id: format!("{}:{ent}", r.external_id),
                slug: ent.into(),
            },
            principal: ResourceRef::new("user", who),
            expands_via: vec![],
            attrs: json!({}),
        })
    };
    out.push(grant("owner", &apollo, "alice"));
    out.push(grant("viewer", &apollo, "alice"));
    out.push(grant("viewer", &apollo, "bob"));
    if carol_views_zeus {
        out.push(grant("viewer", &zeus, "carol"));
    }
    out
}

#[tokio::test]
async fn campaigns_ask_managers_or_owners_and_track_what_is_still_held() {
    let Ok(url) = std::env::var("DATABASE_URL") else {
        eprintln!("DATABASE_URL not set; skipping");
        return;
    };
    let pool = whomay_db::connect(&url).await.unwrap();
    whomay_db::migrate(&pool).await.unwrap();
    let org_id = whomay_db::queries::default_org_id(&pool).await.unwrap();
    let run = Uuid::now_v7().simple().to_string();
    let domain = format!("{run}.example.test");
    let system = whomay_db::queries::upsert_system(
        &pool,
        org_id,
        &whomay_db::queries::SystemInput {
            slug: format!("test-{run}"),
            name: "t".into(),
            connector: None,
            config: json!({}),
            identity_source: true,
            provisioning: false,
            sync_interval_secs: None,
        },
    )
    .await
    .unwrap();
    let admin = whomay_db::users::create_user(
        &pool,
        org_id,
        &format!("test-{run}"),
        "t",
        "x",
        whomay_db::users::Role::Admin,
    )
    .await
    .unwrap();
    let outcome = tokio::spawn(scenario(pool.clone(), org_id, system.id, admin.id, domain)).await;
    cleanup(&pool, system.id, admin.id).await;
    if let Err(e) = outcome {
        std::panic::resume_unwind(e.into_panic());
    }
}

async fn person(pool: &sqlx::PgPool, email: &str) -> Uuid {
    sqlx::query_scalar("select id from identity where primary_email = $1 and upper_inf(validity)")
        .bind(email)
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn scenario(pool: sqlx::PgPool, org_id: Uuid, system_id: Uuid, admin: Uuid, domain: String) {
    whomay_sync::ingest::ingest(&pool, system_id, &snapshot(&domain, true))
        .await
        .unwrap();
    whomay_sync::people::correlate(&pool, org_id).await.unwrap();
    owners::derive_from_grants(&pool, org_id).await.unwrap();
    let alice = person(&pool, &format!("alice@{domain}")).await;
    let bob = person(&pool, &format!("bob@{domain}")).await;
    let carol = person(&pool, &format!("carol@{domain}")).await;

    // Manager review: alice has no manager, so her two grants are
    // unassigned; bob's and carol's go to alice.
    let by_manager = reviews::create_campaign(
        &pool,
        org_id,
        "Q1 managers",
        ReviewKind::Manager,
        Some(system_id),
        false,
        None,
        admin,
    )
    .await
    .unwrap();
    assert_eq!(
        (by_manager.items, by_manager.pending, by_manager.unassigned),
        (4, 4, 2)
    );
    let alices = reviews::campaign_items(&pool, by_manager.id, Some(Some(alice)), true)
        .await
        .unwrap();
    assert_eq!(alices.len(), 2);
    assert!(
        alices
            .iter()
            .all(|i| i.reviewer.as_ref().map(|r| r.id) == Some(alice))
    );
    assert!(
        alices
            .iter()
            .any(|i| i.holder.as_ref().map(|h| h.id) == Some(bob))
    );
    assert_eq!(reviews::pending_for(&pool, alice).await.unwrap(), 2);

    // Owner review: alice owns apollo (from the grant), so bob's viewer
    // goes to her; her own grants fall to her manager, who does not
    // exist; zeus has no owner at all.
    let by_owner = reviews::create_campaign(
        &pool,
        org_id,
        "Q1 owners",
        ReviewKind::Owner,
        Some(system_id),
        false,
        None,
        admin,
    )
    .await
    .unwrap();
    assert_eq!((by_owner.items, by_owner.unassigned), (4, 3));
    let bobs_viewer = reviews::campaign_items(&pool, by_owner.id, Some(Some(alice)), true)
        .await
        .unwrap();
    assert_eq!(bobs_viewer.len(), 1);
    assert_eq!(bobs_viewer[0].holder.as_ref().unwrap().id, bob);
    // A system default owner picks up zeus on a new campaign.
    owners::add_owner(
        &pool,
        OwnerSubject::System,
        system_id,
        bob,
        OwnerSource::Manual,
    )
    .await
    .unwrap();
    let with_default = reviews::create_campaign(
        &pool,
        org_id,
        "Q1 owners again",
        ReviewKind::Owner,
        Some(system_id),
        false,
        None,
        admin,
    )
    .await
    .unwrap();
    let bobs = reviews::campaign_items(&pool, with_default.id, Some(Some(bob)), true)
        .await
        .unwrap();
    assert_eq!(bobs.len(), 1, "zeus's viewer, held by carol");
    assert_eq!(bobs[0].holder.as_ref().unwrap().id, carol);

    // Alice may decide her items and nobody else's; the admin decides all.
    let own_item = reviews::campaign_items(&pool, by_manager.id, Some(None), true)
        .await
        .unwrap();
    let ids: Vec<Uuid> = alices.iter().map(|i| i.id).collect();
    let changed = reviews::decide(&pool, &ids, Decision::Keep, None, admin, Some(alice))
        .await
        .unwrap();
    assert_eq!(changed, 2);
    let changed = reviews::decide(
        &pool,
        &[own_item[0].id],
        Decision::Keep,
        None,
        admin,
        Some(alice),
    )
    .await
    .unwrap();
    assert_eq!(changed, 0, "not alice's to decide");
    let carols_zeus = reviews::campaign_items(&pool, by_manager.id, Some(Some(alice)), false)
        .await
        .unwrap()
        .into_iter()
        .find(|i| i.holder.as_ref().map(|h| h.id) == Some(carol))
        .unwrap();
    let changed = reviews::decide(
        &pool,
        &[carols_zeus.id],
        Decision::Remove,
        Some("left the project"),
        admin,
        None,
    )
    .await
    .unwrap();
    assert_eq!(changed, 1);
    let c = reviews::campaign(&pool, by_manager.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!((c.keep, c.remove, c.pending, c.still_held), (1, 1, 2, 1));

    // The next sync shows carol's grant gone: nothing is still held.
    whomay_sync::ingest::ingest(&pool, system_id, &snapshot(&domain, false))
        .await
        .unwrap();
    let c = reviews::campaign(&pool, by_manager.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(c.still_held, 0);
    let item = reviews::item(&pool, carols_zeus.id).await.unwrap().unwrap();
    assert!(!item.held);
    assert_eq!(item.note.as_deref(), Some("left the project"));

    // Closing stops decisions.
    assert!(
        reviews::close_campaign(&pool, by_manager.id, admin)
            .await
            .unwrap()
    );
    assert!(
        !reviews::close_campaign(&pool, by_manager.id, admin)
            .await
            .unwrap()
    );
    let changed = reviews::decide(&pool, &[own_item[0].id], Decision::Keep, None, admin, None)
        .await
        .unwrap();
    assert_eq!(changed, 0);
    assert_eq!(
        reviews::pending_for(&pool, alice).await.unwrap(),
        2,
        "bob's viewer in each of the two open owner campaigns"
    );
}

async fn cleanup(pool: &sqlx::PgPool, system_id: Uuid, admin: Uuid) {
    sqlx::query("delete from review_campaign where system_id = $1")
        .bind(system_id)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query("delete from owner where subject_id = $1 or subject_id in (select id from resource where system_id = $1) or identity_id in (select id from identity where source_system_id = $1)")
        .bind(system_id).execute(pool).await.unwrap();
    sqlx::query("delete from reports_to where identity_id in (select id from identity where source_system_id = $1)")
        .bind(system_id).execute(pool).await.unwrap();
    sqlx::query("update account set identity_id = null where system_id = $1")
        .bind(system_id)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query("update identity set manager_id = null where source_system_id = $1")
        .bind(system_id)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query("delete from notification where to_identity_id in (select id from identity where source_system_id = $1) or to_user_id = $2")
        .bind(system_id).bind(admin).execute(pool).await.unwrap();
    sqlx::query("delete from lifecycle_item where case_id in (select id from lifecycle_case where identity_id in (select id from identity where source_system_id = $1))")
        .bind(system_id).execute(pool).await.unwrap();
    sqlx::query("delete from lifecycle_case where identity_id in (select id from identity where source_system_id = $1)")
        .bind(system_id).execute(pool).await.unwrap();
    sqlx::query("delete from identity where source_system_id = $1")
        .bind(system_id)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query("delete from access_grant where sync_run_id in (select id from sync_run where system_id = $1)")
        .bind(system_id).execute(pool).await.unwrap();
    sqlx::query("delete from system where id = $1")
        .bind(system_id)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query("delete from app_user where id = $1")
        .bind(admin)
        .execute(pool)
        .await
        .unwrap();
}
