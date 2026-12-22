//! Owners derived from ownership grants, set by hand, and resolved through
//! the system default. Needs `DATABASE_URL`; skipped otherwise.

use serde_json::json;
use uuid::Uuid;
use whomay_connector::{
    EntitlementRef, Observation, ObservedEntitlement, ObservedGrant, ObservedResource,
    ObservedResourceType, ObservedUser, ResourceRef,
};
use whomay_core::EntitlementPurpose;
use whomay_db::owners::{self, OwnerSource, OwnerSubject};

fn snapshot(domain: &str, owner_of_project: Option<&str>) -> Vec<Observation> {
    let project = ResourceRef::new("project", "p1");
    let other = ResourceRef::new("project", "p2");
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
    for who in ["alice", "bob"] {
        let email = format!("{who}@{domain}");
        out.push(Observation::Resource(ObservedResource {
            r#ref: ResourceRef::new("user", who),
            display_name: who.to_uppercase(),
            parent: None,
            attrs: json!({}),
            user: Some(ObservedUser {
                login: Some(email.clone()),
                primary_email: Some(email.clone()),
                emails: vec![email],
                ..Default::default()
            }),
        }));
    }
    for (r, name) in [(&project, "Apollo"), (&other, "Zeus")] {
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
    if let Some(who) = owner_of_project {
        out.push(grant("owner", &project, who));
    }
    out.push(grant("viewer", &project, "bob"));
    out.push(grant("viewer", &other, "bob"));
    out
}

#[tokio::test]
async fn owners_come_from_grants_or_hands_and_fall_back_to_the_system() {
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
    let outcome = tokio::spawn(scenario(pool.clone(), org_id, system.id, domain)).await;
    cleanup(&pool, system.id).await;
    if let Err(e) = outcome {
        std::panic::resume_unwind(e.into_panic());
    }
}

async fn resource_id(pool: &sqlx::PgPool, system_id: Uuid, ext: &str) -> Uuid {
    sqlx::query_scalar(
        "select id from resource where system_id = $1 and external_id = $2 and upper_inf(validity)",
    )
    .bind(system_id)
    .bind(ext)
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn scenario(pool: sqlx::PgPool, org_id: Uuid, system_id: Uuid, domain: String) {
    let before = owners::unowned_resources(&pool, org_id).await.unwrap();
    whomay_sync::ingest::ingest(&pool, system_id, &snapshot(&domain, Some("alice")))
        .await
        .unwrap();
    whomay_sync::people::correlate(&pool, org_id).await.unwrap();
    let (opened, closed) = owners::derive_from_grants(&pool, org_id).await.unwrap();
    assert_eq!((opened, closed), (1, 0));
    let alice: Uuid = sqlx::query_scalar(
        "select id from identity where primary_email = $1 and upper_inf(validity)",
    )
    .bind(format!("alice@{domain}"))
    .fetch_one(&pool)
    .await
    .unwrap();
    let bob: Uuid = sqlx::query_scalar(
        "select id from identity where primary_email = $1 and upper_inf(validity)",
    )
    .bind(format!("bob@{domain}"))
    .fetch_one(&pool)
    .await
    .unwrap();
    let apollo = resource_id(&pool, system_id, "p1").await;
    let zeus = resource_id(&pool, system_id, "p2").await;

    let apollo_owners = owners::resource_owners(&pool, apollo).await.unwrap();
    assert_eq!(apollo_owners.len(), 1);
    assert_eq!(apollo_owners[0].person.id, alice);
    assert_eq!(apollo_owners[0].source, OwnerSource::Connector);
    assert!(
        owners::resource_owners(&pool, zeus)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        owners::unowned_resources(&pool, org_id).await.unwrap(),
        before + 1,
        "zeus has a holder and no owner"
    );

    // A system default covers zeus; apollo keeps its own.
    assert!(
        owners::add_owner(
            &pool,
            OwnerSubject::System,
            system_id,
            bob,
            OwnerSource::Manual
        )
        .await
        .unwrap()
    );
    assert!(
        !owners::add_owner(
            &pool,
            OwnerSubject::System,
            system_id,
            bob,
            OwnerSource::Manual
        )
        .await
        .unwrap(),
        "already there"
    );
    let zeus_owners = owners::resource_owners(&pool, zeus).await.unwrap();
    assert_eq!(zeus_owners.len(), 1);
    assert_eq!(zeus_owners[0].person.id, bob);
    assert_eq!(zeus_owners[0].level, OwnerSubject::System);
    assert_eq!(
        owners::resource_owners(&pool, apollo).await.unwrap()[0]
            .person
            .id,
        alice
    );
    assert_eq!(
        owners::unowned_resources(&pool, org_id).await.unwrap(),
        before
    );
    let viewer: Uuid = sqlx::query_scalar(
        "select id from entitlement where resource_id = $1 and slug = 'viewer' and upper_inf(validity)",
    )
    .bind(zeus)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        owners::entitlement_owners(&pool, viewer).await.unwrap()[0]
            .person
            .id,
        bob
    );
    let owned = owners::owned_by(&pool, bob).await.unwrap();
    assert_eq!(owned.len(), 1);
    assert_eq!(owned[0].kind, OwnerSubject::System);

    // The ownership grant goes away: the derived owner closes.
    whomay_sync::ingest::ingest(&pool, system_id, &snapshot(&domain, None))
        .await
        .unwrap();
    let (opened, closed) = owners::derive_from_grants(&pool, org_id).await.unwrap();
    assert_eq!((opened, closed), (0, 1));
    assert_eq!(
        owners::resource_owners(&pool, apollo).await.unwrap()[0].level,
        OwnerSubject::System,
        "falls back to the default"
    );
    // Connector rows cannot be removed by hand; manual ones can.
    assert!(
        !owners::remove_owner(
            &pool,
            OwnerSubject::Resource,
            apollo,
            alice,
            OwnerSource::Manual
        )
        .await
        .unwrap()
    );
    assert!(
        owners::remove_owner(
            &pool,
            OwnerSubject::System,
            system_id,
            bob,
            OwnerSource::Manual
        )
        .await
        .unwrap()
    );
    assert!(
        owners::resource_owners(&pool, zeus)
            .await
            .unwrap()
            .is_empty()
    );
    let history: i64 =
        sqlx::query_scalar("select count(*) from owner where subject_id in ($1, $2, $3)")
            .bind(apollo)
            .bind(zeus)
            .bind(system_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(history, 2, "closed rows stay");
}

async fn cleanup(pool: &sqlx::PgPool, system_id: Uuid) {
    sqlx::query("delete from owner where subject_id = $1 or subject_id in (select id from resource where system_id = $1) or identity_id in (select id from identity where source_system_id = $1)")
        .bind(system_id).execute(pool).await.unwrap();
    sqlx::query("delete from reports_to where identity_id in (select id from identity where source_system_id = $1)")
        .bind(system_id).execute(pool).await.unwrap();
    sqlx::query("update account set identity_id = null where system_id = $1")
        .bind(system_id)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query("delete from notification where to_identity_id in (select id from identity where source_system_id = $1)")
        .bind(system_id).execute(pool).await.unwrap();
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
}
