//! Leaver cases: opened when the people source drops someone who still
//! holds accounts, items handed to owners, cleared by later syncs, closed
//! when nothing is left. Needs `DATABASE_URL`; skipped otherwise.

use serde_json::json;
use uuid::Uuid;
use whomay_connector::{
    EntitlementRef, Observation, ObservedEntitlement, ObservedGrant, ObservedResource,
    ObservedResourceType, ObservedUser, ResourceRef,
};
use whomay_core::EntitlementPurpose;
use whomay_db::cases::{
    self as leavers, CaseKind, ItemAction, ItemKind, NewCase, OpenError, Target,
};
use whomay_db::owners::{self, OwnerSource, OwnerSubject};

fn user_type() -> Observation {
    Observation::ResourceType(ObservedResourceType {
        slug: "user".into(),
        name: "User".into(),
        traits: vec!["user".into()],
        description: None,
    })
}

fn user(who: &str, domain: &str) -> Observation {
    let email = format!("{who}@{domain}");
    Observation::Resource(ObservedResource {
        r#ref: ResourceRef::new("user", who),
        display_name: who.split('+').next().unwrap().to_uppercase(),
        parent: None,
        attrs: json!({}),
        user: Some(ObservedUser {
            login: Some(email.clone()),
            primary_email: Some(email.clone()),
            emails: vec![email],
            ..Default::default()
        }),
    })
}

/// The people source: alice, bob, carol, and bob's privileged twin.
fn people(domain: &str, with_bob: bool) -> Vec<Observation> {
    let mut out = vec![user_type(), user("alice", domain), user("carol", domain)];
    if with_bob {
        out.push(user("bob", domain));
    }
    // The twin outlives bob: offboarding forgot it.
    out.push(user("bob+admin", domain));
    out
}

/// A second system where bob and carol have accounts and bob holds two
/// grants on a project carol owns, plus one on a project nobody owns.
fn apps(domain: &str, bob_holds_viewer: bool) -> Vec<Observation> {
    let apollo = ResourceRef::new("project", "p1");
    let zeus = ResourceRef::new("project", "p2");
    let mut out = vec![
        user_type(),
        Observation::ResourceType(ObservedResourceType {
            slug: "project".into(),
            name: "Project".into(),
            traits: vec![],
            description: None,
        }),
        user("bob", domain),
        user("carol", domain),
        Observation::Resource(ObservedResource {
            r#ref: apollo.clone(),
            display_name: "Apollo".into(),
            parent: None,
            attrs: json!({}),
            user: None,
        }),
        Observation::Resource(ObservedResource {
            r#ref: zeus.clone(),
            display_name: "Zeus".into(),
            parent: None,
            attrs: json!({}),
            user: None,
        }),
    ];
    for (res, slug, purpose) in [
        (&apollo, "owner", EntitlementPurpose::Ownership),
        (&apollo, "viewer", EntitlementPurpose::Permission),
        (&apollo, "editor", EntitlementPurpose::Permission),
        (&zeus, "viewer", EntitlementPurpose::Permission),
    ] {
        out.push(Observation::Entitlement(ObservedEntitlement {
            resource: res.clone(),
            external_id: format!("{}:{slug}", res.external_id),
            slug: slug.into(),
            display_name: slug.into(),
            description: None,
            purpose,
            attrs: json!({}),
        }));
    }
    let grant = |res: &ResourceRef, slug: &str, who: &str| {
        Observation::Grant(ObservedGrant {
            external_id: format!("{}:{slug}:{who}", res.external_id),
            entitlement: EntitlementRef {
                resource: res.clone(),
                external_id: format!("{}:{slug}", res.external_id),
                slug: slug.into(),
            },
            principal: ResourceRef::new("user", who),
            expands_via: vec![],
            attrs: json!({}),
        })
    };
    out.push(grant(&apollo, "owner", "carol"));
    out.push(grant(&apollo, "editor", "bob"));
    out.push(grant(&zeus, "viewer", "bob"));
    if bob_holds_viewer {
        out.push(grant(&apollo, "viewer", "bob"));
    }
    out
}

/// Both scenarios share the organisation, and a correlation counts every
/// leaver in it, so they run one after the other.
#[tokio::test]
async fn leaver_cases() {
    let Ok(url) = std::env::var("DATABASE_URL") else {
        eprintln!("DATABASE_URL not set; skipping");
        return;
    };
    let pool = whomay_db::connect(&url).await.unwrap();
    whomay_db::migrate(&pool).await.unwrap();
    let org_id = whomay_db::queries::default_org_id(&pool).await.unwrap();
    leavers_are_tracked_to_zero(&pool, org_id).await;
    an_operator_opens_a_leaver_case_ahead_of_the_last_day(&pool, org_id).await;
}

async fn leavers_are_tracked_to_zero(pool: &sqlx::PgPool, org_id: Uuid) {
    let pool = pool.clone();
    let run = Uuid::now_v7().simple().to_string();
    let domain = format!("{run}.example.test");
    let mk = |slug: String, source: bool| {
        let pool = pool.clone();
        async move {
            whomay_db::queries::upsert_system(
                &pool,
                org_id,
                &whomay_db::queries::SystemInput {
                    slug,
                    name: "t".into(),
                    connector: None,
                    config: json!({}),
                    identity_source: source,
                    provisioning: false,
                    sync_interval_secs: None,
                },
            )
            .await
            .unwrap()
        }
    };
    let people_sys = mk(format!("test-{run}-people"), true).await;
    let apps_sys = mk(format!("test-{run}-apps"), false).await;
    let user = whomay_db::users::create_user(
        &pool,
        org_id,
        &format!("test-{run}"),
        "t",
        "x",
        whomay_db::users::Role::Admin,
    )
    .await
    .unwrap();
    let outcome = tokio::spawn(scenario(
        pool.clone(),
        org_id,
        people_sys.id,
        apps_sys.id,
        user.id,
        domain,
    ))
    .await;
    cleanup(&pool, &[people_sys.id, apps_sys.id], user.id).await;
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

async fn status(pool: &sqlx::PgPool, id: Uuid) -> String {
    sqlx::query_scalar("select status::text from identity where id = $1")
        .bind(id)
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn scenario(
    pool: sqlx::PgPool,
    org_id: Uuid,
    people_sys: Uuid,
    apps_sys: Uuid,
    user: Uuid,
    domain: String,
) {
    let sync = |system: Uuid, obs: Vec<Observation>| {
        let pool = pool.clone();
        async move {
            whomay_sync::ingest::ingest(&pool, system, &obs)
                .await
                .unwrap();
            whomay_sync::people::correlate(&pool, org_id).await.unwrap()
        }
    };
    sync(people_sys, people(&domain, true)).await;
    sync(apps_sys, apps(&domain, true)).await;
    owners::derive_from_grants(&pool, org_id).await.unwrap();
    let bob = person(&pool, &format!("bob@{domain}")).await;
    let carol = person(&pool, &format!("carol@{domain}")).await;
    // Carol also answers for the apps system as a whole.
    owners::add_owner(
        &pool,
        OwnerSubject::System,
        apps_sys,
        carol,
        OwnerSource::Manual,
    )
    .await
    .unwrap();
    assert_eq!(status(&pool, bob).await, "active");
    assert!(
        leavers::case_for_person(&pool, bob, CaseKind::Leaver)
            .await
            .unwrap()
            .is_none()
    );

    // Bob leaves: the source drops him, but his privileged twin and his
    // apps account stay behind.
    let report = sync(people_sys, people(&domain, false)).await;
    assert_eq!(status(&pool, bob).await, "deprovisioned");
    assert_eq!(report.leavers, 1);
    assert_eq!(report.leaver_cases_opened, 1, "{report:?}");
    let case = leavers::case_for_person(&pool, bob, CaseKind::Leaver)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(case.status, "open");
    assert!(case.left_at.is_some());
    let items = leavers::case_items(&pool, case.id).await.unwrap();
    // Two accounts (twin in the source, one in apps) and three grants.
    let accounts: Vec<_> = items
        .iter()
        .filter(|i| i.target == Target::Account)
        .collect();
    let grants: Vec<_> = items.iter().filter(|i| i.target == Target::Grant).collect();
    assert_eq!(accounts.len(), 2, "{items:#?}");
    assert_eq!(grants.len(), 3, "{items:#?}");
    assert_eq!(case.items, 5);
    assert_eq!(case.open, 5);
    assert!(
        accounts
            .iter()
            .any(|a| a.account_classification.as_deref() == Some("privileged")),
        "the twin left behind is listed"
    );
    // Carol owns apollo, so its grants and the apps account go to her;
    // nobody owns zeus or the people system.
    let grant = |resource: &str, slug: &str| {
        grants
            .iter()
            .find(|g| {
                g.entitlement
                    .as_ref()
                    .is_some_and(|e| e.resource.display_name == resource && e.slug == slug)
            })
            .copied()
            .unwrap()
    };
    assert_eq!(
        grant("Apollo", "editor").assignee.as_ref().map(|p| p.id),
        Some(carol)
    );
    // Nobody owns zeus itself; the system default owner answers.
    assert_eq!(
        grant("Zeus", "viewer").assignee.as_ref().map(|p| p.id),
        Some(carol)
    );
    let apps_account = accounts
        .iter()
        .find(|a| a.system.as_ref().is_some_and(|s| s.slug.ends_with("-apps")))
        .unwrap();
    assert_eq!(apps_account.assignee.as_ref().map(|p| p.id), Some(carol));
    let twin = accounts
        .iter()
        .find(|a| {
            a.system
                .as_ref()
                .is_some_and(|s| s.slug.ends_with("-people"))
        })
        .unwrap();
    assert!(twin.assignee.is_none(), "nobody owns the people system");
    assert_eq!(leavers::open_count_for(&pool, carol).await.unwrap(), 4);
    assert_eq!(
        leavers::open_items(&pool, org_id, None)
            .await
            .unwrap()
            .len(),
        1
    );

    // Carol cannot act on the twin; an admin can. Carol marks apollo's
    // viewer as removed by hand.
    assert!(
        !leavers::act(&pool, twin.id, ItemAction::Manual, None, user, Some(carol))
            .await
            .unwrap()
    );
    let viewer = grant("Apollo", "viewer");
    assert!(
        leavers::act(
            &pool,
            viewer.id,
            ItemAction::Manual,
            Some("removed in the console"),
            user,
            Some(carol)
        )
        .await
        .unwrap()
    );
    let case = leavers::case(&pool, case.id).await.unwrap().unwrap();
    assert_eq!(case.waiting, 1);
    assert_eq!(case.open, 4);

    // A second sync of the same state adds nothing and closes nothing.
    let report = sync(apps_sys, apps(&domain, true)).await;
    assert_eq!(report.leaver_cases_opened, 0);
    assert_eq!(report.leaver_items_added, 0);
    assert_eq!(report.leaver_cases_closed, 0);

    // The viewer grant is gone in the next sync: cleared, whoever did it.
    sync(apps_sys, apps(&domain, false)).await;
    let viewer = leavers::item(&pool, viewer.id).await.unwrap().unwrap();
    assert!(viewer.cleared);
    assert!(viewer.cleared_at.is_some());
    let case = leavers::case(&pool, case.id).await.unwrap().unwrap();
    assert_eq!(case.cleared, 1);
    assert_eq!(case.waiting, 0);
    assert_eq!(case.status, "open");

    // The twin stays on purpose; the apps account and its grants go away
    // entirely: the case closes itself.
    assert!(
        leavers::act(
            &pool,
            twin.id,
            ItemAction::Kept,
            Some("break-glass account, kept for the handover"),
            user,
            None
        )
        .await
        .unwrap()
    );
    let mut without_bob = apps(&domain, false);
    without_bob.retain(|o| match o {
        Observation::Resource(r) => r.r#ref.external_id != "bob",
        Observation::Grant(g) => g.principal.external_id != "bob",
        _ => true,
    });
    let report = sync(apps_sys, without_bob).await;
    assert_eq!(report.leaver_cases_closed, 1, "{report:?}");
    let case = leavers::case(&pool, case.id).await.unwrap().unwrap();
    assert_eq!(case.status, "closed");
    assert_eq!(case.close_note.as_deref(), Some("nothing left"));
    assert!(case.closed_by.is_none());
    assert_eq!(case.cleared, 4);
    assert_eq!(case.kept, 1);

    // The kept twin does not reopen a case on the next sync.
    let report = sync(people_sys, people(&domain, false)).await;
    assert_eq!(report.leaver_cases_opened, 0);

    // Bob comes back: a new source account, the person is active again.
    sync(people_sys, people(&domain, true)).await;
    // Whether the person row is reused or not, nobody of ours is left in
    // an open case.
    let open = leavers::list_cases(&pool, org_id, Some(CaseKind::Leaver), Some("open"))
        .await
        .unwrap();
    assert!(
        open.iter().all(|c| !c
            .person
            .primary_email
            .as_deref()
            .is_some_and(|e| e.ends_with(&domain))),
        "{open:?}"
    );
}

async fn cleanup(pool: &sqlx::PgPool, systems: &[Uuid], user: Uuid) {
    for stmt in [
        "delete from notification where to_identity_id in (select id from identity where source_system_id = any($1)
            or id in (select identity_id from account where system_id = any($1)))",
        "delete from lifecycle_item li using lifecycle_case c where c.id = li.case_id
            and c.identity_id in (select id from identity where source_system_id = any($1)
                                  or id in (select identity_id from account where system_id = any($1)))",
        "delete from lifecycle_case where identity_id in (select id from identity where source_system_id = any($1)
            or id in (select identity_id from account where system_id = any($1)))",
        "delete from owner where identity_id in (select id from identity where source_system_id = any($1))
            or (subject_kind = 'system' and subject_id = any($1))",
        "delete from reports_to where identity_id in (select id from identity where source_system_id = any($1))",
        "update identity set manager_id = null where source_system_id = any($1)",
        "update account set identity_id = null where system_id = any($1)",
        "delete from identity where source_system_id = any($1)",
        "delete from access_grant where entitlement_id in (select e.id from entitlement e join resource r on r.id = e.resource_id where r.system_id = any($1))",
        "delete from account where system_id = any($1)",
        "delete from system where id = any($1)",
    ] {
        sqlx::query(stmt).bind(systems).execute(pool).await.unwrap();
    }
    sqlx::query("delete from notification where to_user_id = $1")
        .bind(user)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query("delete from app_user where id = $1")
        .bind(user)
        .execute(pool)
        .await
        .unwrap();
}

async fn make_system(
    pool: &sqlx::PgPool,
    org_id: Uuid,
    slug: String,
    source: bool,
) -> whomay_db::queries::SystemRow {
    whomay_db::queries::upsert_system(
        pool,
        org_id,
        &whomay_db::queries::SystemInput {
            slug,
            name: "t".into(),
            connector: None,
            config: json!({}),
            identity_source: source,
            provisioning: false,
            sync_interval_secs: None,
        },
    )
    .await
    .unwrap()
}

/// ADR-0020: an operator opens the case before the source knows, with a
/// last day and a manual app; the source dropping the person later
/// attaches to that case instead of opening a second.
async fn an_operator_opens_a_leaver_case_ahead_of_the_last_day(pool: &sqlx::PgPool, org_id: Uuid) {
    let pool = pool.clone();
    let run = Uuid::now_v7().simple().to_string();
    let domain = format!("{run}.example.test");
    let people_sys = make_system(&pool, org_id, format!("test-{run}-people"), true).await;
    let apps_sys = make_system(&pool, org_id, format!("test-{run}-apps"), false).await;
    let user = whomay_db::users::create_user(
        &pool,
        org_id,
        &format!("test-{run}"),
        "t",
        "x",
        whomay_db::users::Role::Operator,
    )
    .await
    .unwrap();
    let outcome = tokio::spawn(ahead_scenario(
        pool.clone(),
        org_id,
        people_sys.id,
        apps_sys.id,
        user.id,
        user.username.clone(),
        domain,
    ))
    .await;
    cleanup(&pool, &[people_sys.id, apps_sys.id], user.id).await;
    if let Err(e) = outcome {
        std::panic::resume_unwind(e.into_panic());
    }
}

async fn ahead_scenario(
    pool: sqlx::PgPool,
    org_id: Uuid,
    people_sys: Uuid,
    apps_sys: Uuid,
    user: Uuid,
    username: String,
    domain: String,
) {
    let sync = |system: Uuid, obs: Vec<Observation>| {
        let pool = pool.clone();
        async move {
            whomay_sync::ingest::ingest(&pool, system, &obs)
                .await
                .unwrap();
            whomay_sync::people::correlate(&pool, org_id).await.unwrap()
        }
    };
    sync(people_sys, people(&domain, true)).await;
    sync(apps_sys, apps(&domain, true)).await;
    owners::derive_from_grants(&pool, org_id).await.unwrap();
    let bob = person(&pool, &format!("bob@{domain}")).await;
    let carol = person(&pool, &format!("carol@{domain}")).await;
    let alice = person(&pool, &format!("alice@{domain}")).await;
    owners::add_owner(
        &pool,
        OwnerSubject::System,
        apps_sys,
        carol,
        OwnerSource::Manual,
    )
    .await
    .unwrap();

    // A manual app carol answers for: no source shows who holds it.
    let vpn = whomay_db::apps::create(
        &pool,
        org_id,
        &whomay_db::apps::AppInput {
            name: format!("VPN {domain}"),
            description: String::new(),
            instructions: "Revoke the certificate".into(),
        },
        &username,
    )
    .await
    .unwrap();
    owners::add_owner(&pool, OwnerSubject::App, vpn.id, carol, OwnerSource::Manual)
        .await
        .unwrap();

    // Bob's last day is known before the source is.
    let last_day = time::Date::from_calendar_date(2030, time::Month::January, 31).unwrap();
    let case = leavers::open(
        &pool,
        org_id,
        NewCase {
            kind: CaseKind::Leaver,
            identity_id: bob,
            effective_at: Some(last_day),
            note: Some("moving on"),
            manual_apps: &[vpn.id],
        },
        user,
        &username,
    )
    .await
    .unwrap();
    assert_eq!(case.kind, CaseKind::Leaver);
    assert_eq!(case.status, "open");
    assert_eq!(case.opened_by.as_deref(), Some(username.as_str()));
    assert_eq!(case.effective_at.as_deref(), Some("2030-01-31"));
    assert!(case.left_at.is_none());
    assert_eq!(case.note.as_deref(), Some("moving on"));

    // Three accounts (the source's, the apps system's, the privileged
    // twin), three grants, and the manual step for carol.
    let items = leavers::case_items(&pool, case.id).await.unwrap();
    let accounts = items.iter().filter(|i| i.target == Target::Account).count();
    let grants = items.iter().filter(|i| i.target == Target::Grant).count();
    let checks: Vec<_> = items.iter().filter(|i| i.target == Target::App).collect();
    assert_eq!(accounts, 3, "{items:#?}");
    assert_eq!(grants, 3, "{items:#?}");
    assert_eq!(checks.len(), 1, "{items:#?}");
    let check = checks[0];
    assert_eq!(check.kind, ItemKind::Check);
    assert_eq!(
        check.app.as_ref().map(|a| a.slug.as_str()),
        Some(vpn.slug.as_str())
    );
    assert_eq!(check.assignee.as_ref().map(|p| p.id), Some(carol));
    assert!(check.system.is_none());
    assert!(!check.cleared);
    assert!(items.iter().all(|i| i.action.is_none()));
    assert!(
        items
            .iter()
            .all(|i| matches!(i.kind, ItemKind::Remove | ItemKind::Check))
    );
    assert!(
        case.systems.iter().any(|s| s == &vpn.name),
        "{:?}",
        case.systems
    );

    // One open case of a kind per person; the other kinds do not open yet.
    let again = NewCase {
        kind: CaseKind::Leaver,
        identity_id: bob,
        effective_at: None,
        note: None,
        manual_apps: &[],
    };
    assert!(matches!(
        leavers::open(&pool, org_id, again.clone(), user, &username).await,
        Err(OpenError::AlreadyOpen(_))
    ));
    let joiner = NewCase {
        kind: CaseKind::Joiner,
        ..again
    };
    assert!(matches!(
        leavers::open(&pool, org_id, joiner, user, &username).await,
        Err(OpenError::NotYet)
    ));

    // The assignees were told, with a link to the case.
    let told: i64 =
        sqlx::query_scalar("select count(*) from notification where ref_id = $1 and path = $2")
            .bind(case.id)
            .bind(format!("/workflows/cases/{}", case.id))
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(told >= 1, "{told}");

    // The same observations again change nothing.
    let report = sync(people_sys, people(&domain, true)).await;
    assert_eq!(report.leaver_cases_opened, 0, "{report:?}");
    assert_eq!(report.leaver_items_added, 0, "{report:?}");
    assert_eq!(report.leaver_cases_closed, 0, "{report:?}");
    assert_eq!(status(&pool, bob).await, "active");

    // Carol does the manual step; on a manual app that is the clearing.
    assert!(
        leavers::act(
            &pool,
            check.id,
            ItemAction::Manual,
            Some("certificate revoked"),
            user,
            Some(carol)
        )
        .await
        .unwrap()
    );
    let check = leavers::item(&pool, check.id).await.unwrap().unwrap();
    assert!(check.cleared);
    assert!(check.cleared_at.is_some());
    let case = leavers::case(&pool, case.id).await.unwrap().unwrap();
    assert_eq!(case.cleared, 1);
    assert_eq!(case.open, 6);

    // The source drops bob: the observation attaches to the open case.
    let report = sync(people_sys, people(&domain, false)).await;
    assert_eq!(report.leaver_cases_opened, 0, "{report:?}");
    assert_eq!(status(&pool, bob).await, "deprovisioned");
    let after = leavers::case(&pool, case.id).await.unwrap().unwrap();
    assert_eq!(after.status, "open");
    assert!(after.left_at.is_some());
    let open = leavers::list_cases(&pool, org_id, Some(CaseKind::Leaver), Some("open"))
        .await
        .unwrap();
    assert_eq!(open.iter().filter(|c| c.person.id == bob).count(), 1);
    // His source account is gone: that item cleared itself.
    assert_eq!(after.cleared, 2, "{after:?}");

    // The tiles: an open leaver, and alice as a joiner prompt (new in the
    // source, no case).
    let summary = leavers::summary(&pool, org_id).await.unwrap();
    assert!(
        summary
            .iter()
            .any(|k| k.kind == CaseKind::Leaver && k.open >= 1),
        "{summary:?}"
    );
    let prompts = leavers::prompts(&pool, org_id, CaseKind::Joiner)
        .await
        .unwrap();
    assert!(prompts.iter().any(|p| p.person.id == alice), "{prompts:?}");

    whomay_db::apps::delete(&pool, org_id, vpn.id, &username)
        .await
        .unwrap();
}
