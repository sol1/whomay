//! Access requests: who approves, self-approval by asking, denial,
//! fulfilment. Needs `DATABASE_URL`; skipped otherwise.

use serde_json::json;
use uuid::Uuid;
use whomay_connector::{
    EntitlementRef, Observation, ObservedEntitlement, ObservedGrant, ObservedResource,
    ObservedResourceType, ObservedUser, ResourceRef,
};
use whomay_core::EntitlementPurpose;
use whomay_db::owners::{self, OwnerSource, OwnerSubject};
use whomay_db::requests::{self, ApprovalDecision, RequestStatus};

fn snapshot(domain: &str) -> Vec<Observation> {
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
        Observation::Resource(ObservedResource {
            r#ref: apollo.clone(),
            display_name: "Apollo".into(),
            parent: None,
            attrs: json!({}),
            user: None,
        }),
        // Nobody owns zeus.
        Observation::Resource(ObservedResource {
            r#ref: zeus.clone(),
            display_name: "Zeus".into(),
            parent: None,
            attrs: json!({}),
            user: None,
        }),
        Observation::Entitlement(ObservedEntitlement {
            resource: zeus.clone(),
            external_id: "p2:viewer".into(),
            slug: "viewer".into(),
            display_name: "viewer".into(),
            description: None,
            purpose: EntitlementPurpose::Permission,
            attrs: json!({}),
        }),
    ];
    for (slug, purpose) in [
        ("owner", EntitlementPurpose::Ownership),
        ("viewer", EntitlementPurpose::Permission),
    ] {
        out.push(Observation::Entitlement(ObservedEntitlement {
            resource: apollo.clone(),
            external_id: format!("p1:{slug}"),
            slug: slug.into(),
            display_name: slug.into(),
            description: None,
            purpose,
            attrs: json!({}),
        }));
    }
    // alice manages bob and carol; carol owns apollo; bob has a
    // privileged twin.
    for (who, manager) in [
        ("alice", None),
        ("bob", Some("alice")),
        ("bob+admin", Some("alice")),
        ("carol", Some("alice")),
    ] {
        let email = format!("{who}@{domain}");
        out.push(Observation::Resource(ObservedResource {
            r#ref: ResourceRef::new("user", who),
            display_name: who.split('+').next().unwrap().to_uppercase(),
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
    out.push(Observation::Grant(ObservedGrant {
        external_id: "p1:owner:carol".into(),
        entitlement: EntitlementRef {
            resource: apollo.clone(),
            external_id: "p1:owner".into(),
            slug: "owner".into(),
        },
        principal: ResourceRef::new("user", "carol"),
        expands_via: vec![],
        attrs: json!({}),
    }));
    out
}

#[tokio::test]
async fn requests_go_to_the_manager_and_the_owner() {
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
    let user = whomay_db::users::create_user(
        &pool,
        org_id,
        &format!("test-{run}"),
        "t",
        "x",
        whomay_db::users::Role::Viewer,
    )
    .await
    .unwrap();
    let outcome = tokio::spawn(scenario(pool.clone(), org_id, system.id, user.id, domain)).await;
    cleanup(&pool, system.id, user.id).await;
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

async fn scenario(pool: sqlx::PgPool, org_id: Uuid, system_id: Uuid, user: Uuid, domain: String) {
    whomay_sync::ingest::ingest(&pool, system_id, &snapshot(&domain))
        .await
        .unwrap();
    whomay_sync::people::correlate(&pool, org_id).await.unwrap();
    owners::derive_from_grants(&pool, org_id).await.unwrap();
    let alice = person(&pool, &format!("alice@{domain}")).await;
    let bob = person(&pool, &format!("bob@{domain}")).await;
    let carol = person(&pool, &format!("carol@{domain}")).await;
    let entitlement = |ext: &str| {
        let ext = ext.to_string();
        let pool = pool.clone();
        async move {
            sqlx::query_scalar::<_, Uuid>(
                "select e.id from entitlement e join resource r on r.id = e.resource_id
                  where r.system_id = $1 and r.external_id = $2 and e.slug = 'viewer' and upper_inf(e.validity)",
            )
            .bind(system_id)
            .bind(ext)
            .fetch_one(&pool)
            .await
            .unwrap()
        }
    };
    let viewer = entitlement("p1").await;
    let zeus_viewer = entitlement("p2").await;

    // Bob has two accounts here; the regular one comes first.
    let candidates = requests::candidate_accounts(&pool, bob, viewer)
        .await
        .unwrap();
    assert_eq!(candidates.len(), 2, "{candidates:?}");
    assert_eq!(candidates[0].2.as_deref(), Some("regular"));
    assert_eq!(candidates[1].2.as_deref(), Some("privileged"));

    // Bob asks for viewer on apollo: alice (manager) and carol (owner).
    let approvers = requests::approvers_for(&pool, bob, viewer).await.unwrap();
    assert_eq!(approvers.len(), 2, "{approvers:?}");
    let r = requests::create(
        &pool,
        org_id,
        bob,
        Some(candidates[1].0),
        viewer,
        "ops work",
        user,
        Some(bob),
    )
    .await
    .unwrap();
    assert_eq!(r.status, RequestStatus::Pending);
    assert_eq!(r.account_classification.as_deref(), Some("privileged"));
    assert_eq!(r.approvals.len(), 2);
    assert!(
        r.approvals
            .iter()
            .all(|a| a.decision == ApprovalDecision::Pending)
    );
    assert_eq!(requests::awaiting_count(&pool, alice).await.unwrap(), 1);
    assert_eq!(requests::awaiting_count(&pool, carol).await.unwrap(), 1);

    // Carol cannot approve for alice; alice approves hers; the request
    // waits for carol; carol approves; the request is approved.
    assert!(
        !requests::decide(&pool, r.id, true, None, user, Some(bob), false)
            .await
            .unwrap()
    );
    assert!(
        requests::decide(&pool, r.id, true, Some("fine"), user, Some(alice), false)
            .await
            .unwrap()
    );
    let r2 = requests::request(&pool, r.id).await.unwrap().unwrap();
    assert_eq!(r2.status, RequestStatus::Pending);
    assert!(
        requests::decide(&pool, r.id, true, None, user, Some(carol), false)
            .await
            .unwrap()
    );
    let r3 = requests::request(&pool, r.id).await.unwrap().unwrap();
    assert_eq!(r3.status, RequestStatus::Approved);
    assert!(!r3.granted);
    assert!(!r3.provisionable, "provisioning is off for the system");
    // Fulfilled by hand.
    assert!(
        requests::fulfilled(&pool, r.id, user, "manual")
            .await
            .unwrap()
    );
    let r4 = requests::request(&pool, r.id).await.unwrap().unwrap();
    assert_eq!(r4.status, RequestStatus::Fulfilled);
    assert_eq!(r4.fulfilment.as_deref(), Some("manual"));

    // Carol asks for herself: she owns apollo, so no owner approval is
    // needed; only alice, as her manager, is asked. Alice denies.
    let r = requests::create(
        &pool,
        org_id,
        carol,
        None,
        viewer,
        "need it",
        user,
        Some(carol),
    )
    .await
    .unwrap();
    assert_eq!(r.status, RequestStatus::Pending);
    assert_eq!(r.approvals.len(), 1, "{:?}", r.approvals);
    assert_eq!(r.approvals[0].role, "manager");
    assert!(
        requests::decide(&pool, r.id, false, Some("no"), user, Some(alice), false)
            .await
            .unwrap()
    );
    let denied = requests::request(&pool, r.id).await.unwrap().unwrap();
    assert_eq!(denied.status, RequestStatus::Denied);
    assert!(
        !requests::decide(&pool, r.id, true, None, user, Some(alice), false)
            .await
            .unwrap()
    );

    // Alice asks on bob's behalf: her own approval as his manager is
    // given by asking; carol, the owner, still has to agree.
    let r = requests::create(
        &pool,
        org_id,
        bob,
        None,
        viewer,
        "for the project",
        user,
        Some(alice),
    )
    .await
    .unwrap();
    assert_eq!(r.status, RequestStatus::Pending);
    let own = r.approvals.iter().find(|a| a.role == "manager").unwrap();
    assert_eq!(own.decision, ApprovalDecision::Approved);
    assert_eq!(own.note.as_deref(), Some("approved by asking"));
    assert_eq!(r.account_classification.as_deref(), Some("regular"));
    assert!(
        requests::decide(&pool, r.id, true, None, user, Some(carol), false)
            .await
            .unwrap()
    );
    assert_eq!(
        requests::request(&pool, r.id)
            .await
            .unwrap()
            .unwrap()
            .status,
        RequestStatus::Approved
    );

    // Alice asks for zeus: no manager, nobody owns it: admins decide.
    let r = requests::create(
        &pool,
        org_id,
        alice,
        None,
        zeus_viewer,
        "audit",
        user,
        Some(alice),
    )
    .await
    .unwrap();
    assert_eq!(r.approvals.len(), 1);
    assert_eq!(r.approvals[0].role, "admin");
    assert!(r.approvals[0].approver.is_none());
    assert!(
        !requests::decide(&pool, r.id, true, None, user, Some(alice), false)
            .await
            .unwrap()
    );
    assert!(
        requests::decide(&pool, r.id, true, None, user, None, true)
            .await
            .unwrap()
    );
    assert_eq!(
        requests::request(&pool, r.id)
            .await
            .unwrap()
            .unwrap()
            .status,
        RequestStatus::Approved
    );
    // A system default owner means the next request has one.
    owners::add_owner(
        &pool,
        OwnerSubject::System,
        system_id,
        bob,
        OwnerSource::Manual,
    )
    .await
    .unwrap();
    let approvers = requests::approvers_for(&pool, alice, zeus_viewer)
        .await
        .unwrap();
    assert_eq!(approvers.len(), 1, "bob owns the system: {approvers:?}");
    assert_eq!(approvers[0].0, "owner");
    // Cancel by the requester only.
    assert!(
        !requests::cancel(&pool, r.id, Some(Uuid::nil()))
            .await
            .unwrap()
    );
    assert!(requests::cancel(&pool, r.id, Some(user)).await.unwrap());
    assert_eq!(
        requests::request(&pool, r.id)
            .await
            .unwrap()
            .unwrap()
            .status,
        RequestStatus::Cancelled
    );
}

async fn cleanup(pool: &sqlx::PgPool, system_id: Uuid, user: Uuid) {
    sqlx::query("delete from access_request where entitlement_id in (select e.id from entitlement e join resource r on r.id = e.resource_id where r.system_id = $1)")
        .bind(system_id).execute(pool).await.unwrap();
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
        .bind(system_id).bind(user).execute(pool).await.unwrap();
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
        .bind(user)
        .execute(pool)
        .await
        .unwrap();
}
