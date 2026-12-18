//! Deleting a system takes everything known through it, including the
//! people it created, and leaves other systems' facts standing. Needs
//! `DATABASE_URL`; skipped otherwise.

use serde_json::json;
use whomay_connector::{
    EntitlementRef, Observation, ObservedEntitlement, ObservedGrant, ObservedResource,
    ObservedResourceType, ObservedUser, ResourceRef,
};
use whomay_core::EntitlementPurpose;
use whomay_db::queries::{self, SystemInput};

fn snapshot(domain: &str, who: &[&str]) -> Vec<Observation> {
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
            display_name: "Everyone".into(),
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
    for w in who {
        let email = format!("{w}@{domain}");
        out.push(Observation::Resource(ObservedResource {
            r#ref: ResourceRef::new("user", *w),
            display_name: w.to_uppercase(),
            parent: None,
            attrs: json!({}),
            user: Some(ObservedUser {
                login: Some(email.clone()),
                primary_email: Some(email.clone()),
                emails: vec![email],
                ..Default::default()
            }),
        }));
        out.push(Observation::Grant(ObservedGrant {
            external_id: format!("g1:{w}"),
            entitlement: EntitlementRef {
                resource: group.clone(),
                external_id: "group:g1".into(),
                slug: "member".into(),
            },
            principal: ResourceRef::new("user", *w),
            expands_via: vec![],
            attrs: json!({}),
        }));
    }
    out
}

async fn system(
    pool: &whomay_db::PgPool,
    org_id: uuid::Uuid,
    slug: &str,
    identity_source: bool,
    observations: &[Observation],
) -> queries::SystemRow {
    let system = queries::upsert_system(
        pool,
        org_id,
        &SystemInput {
            slug: slug.into(),
            name: slug.into(),
            connector: None,
            config: json!({}),
            identity_source,
            provisioning: false,
            sync_interval_secs: None,
        },
    )
    .await
    .unwrap();
    let run = whomay_sync::ingest::start_run(pool, system.id)
        .await
        .unwrap();
    whomay_sync::ingest::ingest_into(pool, system.id, run, observations)
        .await
        .unwrap();
    system
}

#[tokio::test]
async fn deleting_a_system_takes_its_people_and_leaves_the_rest() {
    let Ok(url) = std::env::var("DATABASE_URL") else {
        eprintln!("DATABASE_URL not set; skipping");
        return;
    };
    let pool = whomay_db::connect(&url).await.unwrap();
    whomay_db::migrate(&pool).await.unwrap();
    let org_id = whomay_db::queries::default_org_id(&pool).await.unwrap();
    let tag = uuid::Uuid::now_v7().simple().to_string();
    let domain = format!("{tag}.test");

    let people = system(
        &pool,
        org_id,
        &format!("test-people-{tag}"),
        true,
        &snapshot(&domain, &["ann", "ben"]),
    )
    .await;
    let apps = system(
        &pool,
        org_id,
        &format!("test-apps-{tag}"),
        false,
        &snapshot(&domain, &["ann"]),
    )
    .await;
    whomay_sync::people::correlate(&pool, org_id).await.unwrap();

    let created: i64 =
        sqlx::query_scalar("select count(*) from identity where source_system_id = $1")
            .bind(people.id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(created, 2);
    let linked_elsewhere: i64 = sqlx::query_scalar(
        "select count(*) from account where system_id = $1 and identity_id is not null",
    )
    .bind(apps.id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        linked_elsewhere, 1,
        "ann's apps account is matched to her person"
    );

    let preview = queries::removal_preview(&pool, people.id).await.unwrap();
    assert_eq!(
        (
            preview.accounts,
            preview.resources,
            preview.grants,
            preview.people
        ),
        (2, 3, 2, 2)
    );

    let before: i64 = sqlx::query_scalar("select count(*) from audit_log where org_id = $1")
        .bind(org_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    let removed = queries::delete_system(&pool, &people, "test-admin")
        .await
        .unwrap();
    assert_eq!(removed.people, 2);

    assert!(
        queries::system_by_slug(&pool, &people.slug)
            .await
            .unwrap()
            .is_none()
    );
    let left: i64 = sqlx::query_scalar("select count(*) from identity where source_system_id = $1")
        .bind(people.id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
    let apps_accounts: i64 =
        sqlx::query_scalar("select count(*) from account where system_id = $1")
            .bind(apps.id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(apps_accounts, 1, "the other system keeps its accounts");
    let still_linked: i64 = sqlx::query_scalar(
        "select count(*) from account where system_id = $1 and identity_id is not null",
    )
    .bind(apps.id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(still_linked, 0, "and they are accounts with no person now");
    let after: i64 = sqlx::query_scalar("select count(*) from audit_log where org_id = $1")
        .bind(org_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(after, before + 1, "the deletion is in the audit log");
    let (action, actor): (String, String) = sqlx::query_as(
        "select action, actor_id from audit_log where org_id = $1 order by seq desc limit 1",
    )
    .bind(org_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        (action.as_str(), actor.as_str()),
        ("system.deleted", "test-admin")
    );

    // The other system goes the same way, and nothing of this run is left.
    queries::delete_system(&pool, &apps, "test-admin")
        .await
        .unwrap();
    assert!(
        queries::system_by_slug(&pool, &apps.slug)
            .await
            .unwrap()
            .is_none()
    );
}
