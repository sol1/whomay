//! Correlation into people and the org chart, against a real Postgres.
//! Needs `DATABASE_URL`; skipped otherwise.

use serde_json::json;
use uuid::Uuid;
use whomay_connector::{
    Observation, ObservedResource, ObservedResourceType, ObservedUser, ResourceRef,
};
use whomay_db::org::{self, LineSource};

fn person(id: &str, name: &str, email: &str, profile: serde_json::Value) -> Observation {
    Observation::Resource(ObservedResource {
        r#ref: ResourceRef::new("user", id),
        display_name: name.into(),
        parent: None,
        attrs: json!({ "profile": profile }),
        user: Some(ObservedUser {
            login: Some(email.into()),
            primary_email: Some(email.into()),
            emails: vec![email.into()],
            ..Default::default()
        }),
    })
}

/// Emails carry a per-run domain so leftovers from an aborted run cannot
/// collide with this one.
fn snapshot(domain: &str) -> Vec<Observation> {
    let email = |local: &str| format!("{local}@{domain}");
    vec![
        Observation::ResourceType(ObservedResourceType {
            slug: "user".into(),
            name: "User".into(),
            traits: vec!["user".into()],
            description: None,
        }),
        person(
            "u-alice",
            "Alice Ng",
            &email("alice"),
            json!({"job_title": "CTO", "department": "Eng"}),
        ),
        // Manager named by the source's own id.
        person(
            "u-bob",
            "Bob Ray",
            &email("bob"),
            json!({"manager_id": "u-alice", "department": "Eng"}),
        ),
        // Manager named by email only.
        person(
            "u-carol",
            "Carol Ito",
            &email("carol"),
            json!({"manager": email("Alice")}),
        ),
        // Manager the source names but nobody knows.
        person(
            "u-dave",
            "Dave Lu",
            &email("dave"),
            json!({"manager": email("ghost")}),
        ),
        // Alice's second account: the same human.
        person(
            "u-alice2",
            "Alice Ng",
            &email("alice+admin"),
            json!({"manager_id": "u-alice"}),
        ),
        // Eve's second account carries a tag the rule does not know: a
        // real duplicate until someone says otherwise.
        person("u-eve", "Eve Ko", &email("eve"), json!({})),
        person("u-eve2", "Eve Ko", &email("eve+ops"), json!({})),
    ]
}

async fn line(pool: &sqlx::PgPool, id: Uuid) -> Option<(Option<Uuid>, LineSource)> {
    org::current_line(pool, id).await.unwrap()
}

async fn person_id(pool: &sqlx::PgPool, email: &str) -> Uuid {
    sqlx::query_scalar(
        "select id from identity where lower(primary_email) = $1 and upper_inf(validity)",
    )
    .bind(email)
    .fetch_one(pool)
    .await
    .unwrap()
}

#[tokio::test]
async fn reporting_lines_follow_the_source_unless_set_by_hand() {
    let Ok(url) = std::env::var("DATABASE_URL") else {
        eprintln!("DATABASE_URL not set; skipping");
        return;
    };
    let pool = whomay_db::connect(&url).await.unwrap();
    whomay_db::migrate(&pool).await.unwrap();
    let org_id = whomay_db::queries::default_org_id(&pool).await.unwrap();
    let run = Uuid::now_v7().simple().to_string();
    let slug = format!("test-{run}");
    let domain = format!("{run}.example.test");
    let system = whomay_db::queries::upsert_system(
        &pool,
        org_id,
        &whomay_db::queries::SystemInput {
            slug: slug.clone(),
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

    // The scenario runs in its own task so the scratch system is removed
    // even when an assertion fails; leftovers would pollute the next run.
    let outcome = tokio::spawn(scenario(pool.clone(), org_id, system.id, domain)).await;
    cleanup(&pool, system.id).await;
    if let Err(e) = outcome {
        std::panic::resume_unwind(e.into_panic());
    }
}

async fn scenario(pool: sqlx::PgPool, org_id: Uuid, system_id: Uuid, domain: String) {
    let email = |local: &str| format!("{local}@{domain}");
    whomay_sync::ingest::ingest(&pool, system_id, &snapshot(&domain))
        .await
        .unwrap();
    let report = whomay_sync::people::correlate(&pool, org_id).await.unwrap();
    // alice, bob, carol, dave, eve and eve's second account; alice's
    // privileged account joins alice instead of making a person.
    assert_eq!(report.people_created, 6, "{report:?}");
    assert_eq!(report.accounts_classified, 7, "{report:?}");
    assert_eq!(report.lines_changed, 2, "bob and carol: {report:?}");
    assert_eq!(report.managers_unresolved, 1, "dave's ghost manager");

    let alice = person_id(&pool, &email("alice")).await;
    let bob = person_id(&pool, &email("bob")).await;
    let carol = person_id(&pool, &email("carol")).await;
    let dave = person_id(&pool, &email("dave")).await;
    let eve = person_id(&pool, &email("eve")).await;
    let eve2 = person_id(&pool, &email("eve+ops")).await;

    // The privileged account belongs to alice.
    let alice_accounts = whomay_db::queries::person_accounts(&pool, alice)
        .await
        .unwrap();
    assert_eq!(alice_accounts.len(), 2, "{alice_accounts:?}");
    let privileged = alice_accounts
        .iter()
        .find(|a| a.account.external_id == "u-alice2")
        .unwrap();
    assert_eq!(
        privileged.account.classification.as_deref(),
        Some("privileged")
    );
    assert_eq!(
        privileged.account.classification_source.as_deref(),
        Some("rule")
    );
    let alice_row = whomay_db::queries::person(&pool, alice)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(alice_row.privileged_accounts, 1);
    assert_eq!(alice_row.profile.title.as_deref(), Some("CTO"));
    assert_eq!(alice_row.reports, 2);
    assert_eq!(
        line(&pool, bob).await,
        Some((Some(alice), LineSource::Source))
    );
    assert_eq!(
        line(&pool, carol).await,
        Some((Some(alice), LineSource::Source))
    );
    assert_eq!(line(&pool, dave).await, None);

    // Correlating again changes nothing.
    let again = whomay_sync::people::correlate(&pool, org_id).await.unwrap();
    assert_eq!(
        (
            again.lines_changed,
            again.people_updated,
            again.accounts_classified
        ),
        (0, 0, 0),
        "{again:?}"
    );

    // A hand-set line wins over the source until it is handed back.
    assert!(
        org::set_manager(&pool, dave, Some(bob), LineSource::Manual)
            .await
            .unwrap()
    );
    whomay_sync::people::correlate(&pool, org_id).await.unwrap();
    assert_eq!(
        line(&pool, dave).await,
        Some((Some(bob), LineSource::Manual))
    );
    assert!(
        org::set_manager(&pool, bob, Some(alice), LineSource::Manual)
            .await
            .unwrap()
    );
    whomay_sync::people::correlate(&pool, org_id).await.unwrap();
    assert_eq!(
        line(&pool, bob).await,
        Some((Some(alice), LineSource::Manual)),
        "manual, even though the source agrees"
    );
    assert!(org::clear_manual_manager(&pool, dave).await.unwrap());
    assert_eq!(line(&pool, dave).await, None);
    whomay_sync::people::correlate(&pool, org_id).await.unwrap();
    assert_eq!(
        line(&pool, dave).await,
        None,
        "the source still names a ghost"
    );

    // No loops, no self.
    assert!(
        org::set_manager(&pool, alice, Some(bob), LineSource::Manual)
            .await
            .is_err()
    );
    assert!(
        org::set_manager(&pool, alice, Some(alice), LineSource::Manual)
            .await
            .is_err()
    );

    // History: dave had bob, then nobody.
    let history = org::line_history(&pool, dave).await.unwrap();
    assert_eq!(history.len(), 1);
    assert!(history[0].until.is_some());
    assert_eq!(history[0].manager.as_ref().map(|m| m.id), Some(bob));

    // Eve's two people look like one human; alice's privileged account
    // does not count as one. Merging folds eve's.
    let dups = org::likely_duplicates(&pool, org_id).await.unwrap();
    assert!(
        dups.iter()
            .any(|d| [d.a.id, d.b.id].contains(&eve) && [d.a.id, d.b.id].contains(&eve2)),
        "{dups:?}"
    );
    assert!(
        !dups.iter().any(|d| [d.a.id, d.b.id].contains(&alice)),
        "{dups:?}"
    );
    assert!(org::merge_people(&pool, eve2, eve).await.unwrap());
    let merged = whomay_db::queries::person(&pool, eve2)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(merged.merged_into, Some(eve));
    let accounts = whomay_db::queries::person_accounts(&pool, eve)
        .await
        .unwrap();
    assert_eq!(accounts.len(), 2, "both accounts belong to eve now");
    let moved = accounts
        .iter()
        .find(|a| a.account.external_id == "u-eve2")
        .expect("the duplicate's account moved");
    assert_eq!(
        moved.account.attrs["identity_link"], "manual",
        "the moved account stays put"
    );
    let current: Vec<Uuid> =
        sqlx::query_scalar("select id from identity where id = $1 and upper_inf(validity)")
            .bind(eve2)
            .fetch_all(&pool)
            .await
            .unwrap();
    assert!(
        current.is_empty(),
        "the duplicate is no longer a current person"
    );
    let after = whomay_sync::people::correlate(&pool, org_id).await.unwrap();
    assert_eq!(after.people_created, 0, "{after:?}");
    assert!(
        !org::merge_people(&pool, eve2, eve).await.unwrap(),
        "already merged"
    );

    // Classifying by hand: unlink eve's second account so it makes a
    // person again, then mark it privileged; correlation folds that
    // person into eve and the rule leaves the hand-set class alone.
    let eve2_account = moved.account.id;
    sqlx::query(
        "update account set identity_id = null, attrs = attrs - 'identity_link' where id = $1",
    )
    .bind(eve2_account)
    .execute(&pool)
    .await
    .unwrap();
    let again = whomay_sync::people::correlate(&pool, org_id).await.unwrap();
    assert_eq!(again.people_created, 1, "{again:?}");
    assert!(
        whomay_db::queries::set_account_classification(&pool, eve2_account, Some("privileged"))
            .await
            .unwrap()
    );
    let folded = whomay_sync::people::correlate(&pool, org_id).await.unwrap();
    assert_eq!(folded.people_folded, 1, "{folded:?}");
    let eve_accounts = whomay_db::queries::person_accounts(&pool, eve)
        .await
        .unwrap();
    assert_eq!(eve_accounts.len(), 2);
    assert!(eve_accounts.iter().any(|a| a.account.id == eve2_account
        && a.account.classification_source.as_deref() == Some("manual")));
    let eve_row = whomay_db::queries::person(&pool, eve)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(eve_row.privileged_accounts, 1);
}

async fn cleanup(pool: &sqlx::PgPool, system_id: Uuid) {
    sqlx::query("delete from reports_to where identity_id in (select id from identity where source_system_id = $1) or manager_id in (select id from identity where source_system_id = $1)")
        .bind(system_id).execute(pool).await.unwrap();
    sqlx::query(
        "update identity set merged_into = null, manager_id = null where source_system_id = $1",
    )
    .bind(system_id)
    .execute(pool)
    .await
    .unwrap();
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
