//! Lifecycle cases (ADR-0020). Leaver cases: opened when the people
//! source drops someone who still holds accounts, or by an operator ahead
//! of the last day; items handed to owners, cleared by later syncs, closed
//! when nothing is left. Joiner cases: opened from a copy of a colleague,
//! items carried by requests, cleared when a sync shows the grant. Needs
//! `DATABASE_URL`; skipped otherwise.

use serde_json::json;
use uuid::Uuid;
use whomay_connector::{
    EntitlementRef, Observation, ObservedEntitlement, ObservedGrant, ObservedResource,
    ObservedResourceType, ObservedUser, ResourceRef,
};
use whomay_core::EntitlementPurpose;
use whomay_db::cases::{
    self as leavers, CaseKind, ItemAction, ItemKind, NewCase, NewPerson, OpenError, Opener,
    ProposedInput, Target,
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

fn user_obs(who: &str, domain: &str) -> Observation {
    user(who, domain)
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
    a_joiner_is_set_up_from_a_copy_of_a_colleague(&pool, org_id).await;
    movers_and_suspensions(&pool, org_id).await;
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
        "delete from request_approval where request_id in (select id from access_request where identity_id in
            (select id from identity where source_system_id = any($1) or id in (select identity_id from account where system_id = any($1))))",
        "delete from access_request where identity_id in (select id from identity where source_system_id = any($1)
            or id in (select identity_id from account where system_id = any($1)))",
        "update lifecycle_case set template_identity_id = null where template_identity_id in
            (select id from identity where source_system_id = any($1) or id in (select identity_id from account where system_id = any($1)))",
        "delete from app_holding where identity_id in (select id from identity where source_system_id = any($1)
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
    let opener = Opener {
        user_id: user,
        username: &username,
        identity_id: None,
    };
    let case = leavers::open(
        &pool,
        org_id,
        NewCase {
            kind: CaseKind::Leaver,
            identity_id: Some(bob),
            new_person: None,
            effective_at: Some(last_day),
            until: None,
            note: Some("moving on"),
            manual_apps: &[vpn.id],
            template_identity_id: None,
            bundle_id: None,
            items: &[],
            manager_approved: false,
            open_requests: true,
        },
        opener,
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
        identity_id: Some(bob),
        new_person: None,
        effective_at: None,
        until: None,
        note: None,
        manual_apps: &[],
        template_identity_id: None,
        bundle_id: None,
        items: &[],
        manager_approved: false,
        open_requests: true,
    };
    assert!(matches!(
        leavers::open(&pool, org_id, again.clone(), opener).await,
        Err(OpenError::AlreadyOpen(_))
    ));
    let nobody = NewCase {
        kind: CaseKind::Joiner,
        identity_id: None,
        ..again
    };
    assert!(matches!(
        leavers::open(&pool, org_id, nobody, opener).await,
        Err(OpenError::NeedsPerson)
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

/// ADR-0020: a joiner from a copy of a colleague, for a person no source
/// lists yet. Items carry requests with the manager's approval recorded;
/// the person is adopted when the source lists them; items clear when a
/// sync shows the grant; the case closes when everything is in place.
async fn a_joiner_is_set_up_from_a_copy_of_a_colleague(pool: &sqlx::PgPool, org_id: Uuid) {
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
    let outcome = tokio::spawn(joiner_scenario(
        pool.clone(),
        org_id,
        people_sys.clone(),
        apps_sys.clone(),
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

fn grant_of(resource: &str, slug: &str, who: &str) -> Observation {
    let res = ResourceRef::new("project", resource);
    Observation::Grant(ObservedGrant {
        external_id: format!("{resource}:{slug}:{who}"),
        entitlement: EntitlementRef {
            resource: res,
            external_id: format!("{resource}:{slug}"),
            slug: slug.into(),
        },
        principal: ResourceRef::new("user", who),
        expands_via: vec![],
        attrs: json!({}),
    })
}

async fn joiner_scenario(
    pool: sqlx::PgPool,
    org_id: Uuid,
    people_sys: whomay_db::queries::SystemRow,
    apps_sys: whomay_db::queries::SystemRow,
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
    sync(people_sys.id, people(&domain, true)).await;
    sync(apps_sys.id, apps(&domain, true)).await;
    owners::derive_from_grants(&pool, org_id).await.unwrap();
    let bob = person(&pool, &format!("bob@{domain}")).await;
    let carol = person(&pool, &format!("carol@{domain}")).await;
    owners::add_owner(
        &pool,
        OwnerSubject::System,
        apps_sys.id,
        carol,
        OwnerSource::Manual,
    )
    .await
    .unwrap();

    // An app over the project Apollo: copying bob proposes his grants on
    // it, and nothing on Zeus, which no app is defined over.
    let app = whomay_db::apps::create(
        &pool,
        org_id,
        &whomay_db::apps::AppInput {
            name: format!("Apollo {domain}"),
            description: String::new(),
            instructions: String::new(),
        },
        &username,
    )
    .await
    .unwrap();
    whomay_db::apps::add_backing(
        &pool,
        org_id,
        app.id,
        &whomay_db::apps::BackingInput {
            kind: whomay_db::apps::BackingKind::Resource,
            source: apps_sys.slug.clone(),
            resource_external_id: Some("p1".into()),
            entitlement_external_id: None,
        },
        &username,
    )
    .await
    .unwrap()
    .unwrap();
    let proposal = leavers::proposal(&pool, org_id, bob).await.unwrap();
    let entitlements: Vec<_> = proposal
        .iter()
        .filter(|p| p.target == Target::Entitlement)
        .collect();
    assert_eq!(entitlements.len(), 2, "{proposal:#?}");
    assert!(
        entitlements
            .iter()
            .all(|p| p.apps.iter().any(|a| a.slug == app.slug)),
        "{proposal:#?}"
    );
    assert!(
        proposal.iter().all(|p| p.why == "held by BOB"),
        "{proposal:#?}"
    );
    assert_eq!(
        proposal
            .iter()
            .filter(|p| p.target != Target::Entitlement)
            .count(),
        0,
        "{proposal:#?}"
    );

    // Dan starts in February, reporting to carol. No source lists him yet.
    let items: Vec<ProposedInput> = entitlements
        .iter()
        .map(|p| ProposedInput {
            target: Target::Entitlement,
            kind: None,
            entitlement_id: p.entitlement.as_ref().map(|e| e.id),
            system_id: None,
            app_id: None,
            grant_id: None,
            account_id: None,
        })
        .collect();
    let start = time::Date::from_calendar_date(2030, time::Month::February, 3).unwrap();
    let dan_email = format!("dan@{domain}");
    let opener = Opener {
        user_id: user,
        username: &username,
        identity_id: None,
    };
    let case = leavers::open(
        &pool,
        org_id,
        NewCase {
            kind: CaseKind::Joiner,
            identity_id: None,
            new_person: Some(NewPerson {
                display_name: "Dan",
                email: &dan_email,
                manager_id: Some(carol),
            }),
            effective_at: Some(start),
            until: None,
            note: Some("starts in support"),
            manual_apps: &[],
            template_identity_id: Some(bob),
            bundle_id: None,
            items: &items,
            manager_approved: true,
            open_requests: true,
        },
        opener,
    )
    .await
    .unwrap();
    assert_eq!(case.kind, CaseKind::Joiner);
    assert_eq!(case.status, "open");
    assert_eq!(case.template.as_ref().map(|t| t.id), Some(bob));
    assert_eq!(case.effective_at.as_deref(), Some("2030-02-03"));
    assert_eq!(case.items, 2);
    assert_eq!(case.open, 2);
    let dan = case.person.id;
    let manager: Option<Uuid> = sqlx::query_scalar("select manager_id from identity where id = $1")
        .bind(dan)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(manager, Some(carol));

    // Each item is an add carried by a request. Carol is both dan's
    // manager and Apollo's owner, so her one approval settles each, and
    // the operator recorded it for her.
    let case_items = leavers::case_items(&pool, case.id).await.unwrap();
    for i in &case_items {
        assert_eq!(i.kind, ItemKind::Add);
        assert_eq!(i.target, Target::Entitlement);
        assert!(i.request_id.is_some(), "{i:#?}");
        assert_eq!(i.request_status.as_deref(), Some("approved"), "{i:#?}");
        assert!(!i.cleared);
        assert!(i.apps.iter().any(|a| a.slug == app.slug));
    }
    let request = whomay_db::requests::request(&pool, case_items[0].request_id.unwrap())
        .await
        .unwrap()
        .unwrap();
    assert!(
        request.justification.contains("copy of BOB"),
        "{}",
        request.justification
    );
    assert!(request.justification.contains("starts in support"));
    assert!(
        request
            .approvals
            .iter()
            .any(|a| a.role == "manager"
                && a.note.as_deref().is_some_and(|n| n.contains("recorded by"))),
        "{:#?}",
        request.approvals
    );

    // Approved items wait on carol, who answers for the apps system.
    assert!(
        leavers::open_items(&pool, org_id, Some(carol))
            .await
            .unwrap()
            .iter()
            .any(|i| i.case_id == case.id)
    );

    // The people source lists dan: the hand-made person is adopted, not
    // doubled.
    let mut listed = people(&domain, true);
    listed.push(user_obs("dan", &domain));
    sync(people_sys.id, listed.clone()).await;
    let dans: i64 = sqlx::query_scalar(
        "select count(*) from identity where lower(primary_email) = $1 and upper_inf(validity)",
    )
    .bind(&dan_email)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(dans, 1);
    let adopted: Option<Uuid> =
        sqlx::query_scalar("select source_account_id from identity where id = $1")
            .bind(dan)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(adopted.is_some(), "the source account was not attached");
    assert_eq!(status(&pool, dan).await, "active");

    // The apps source shows dan as editor on Apollo: that item clears.
    let mut with_dan = apps(&domain, true);
    with_dan.push(user_obs("dan", &domain));
    with_dan.push(grant_of("p1", "editor", "dan"));
    sync(apps_sys.id, with_dan.clone()).await;
    let case_items = leavers::case_items(&pool, case.id).await.unwrap();
    let editor = case_items
        .iter()
        .find(|i| i.entitlement.as_ref().is_some_and(|e| e.slug == "editor"))
        .unwrap();
    let viewer = case_items
        .iter()
        .find(|i| i.entitlement.as_ref().is_some_and(|e| e.slug == "viewer"))
        .unwrap();
    assert!(editor.cleared, "{editor:#?}");
    assert!(editor.cleared_at.is_some());
    assert!(!viewer.cleared);
    let after = leavers::case(&pool, case.id).await.unwrap().unwrap();
    assert_eq!(after.cleared, 1);
    assert_eq!(after.status, "open");

    // Viewer turns out not to be needed; the next correlation closes the
    // case.
    assert!(
        leavers::act(
            &pool,
            viewer.id,
            ItemAction::Kept,
            Some("not in support"),
            user,
            None
        )
        .await
        .unwrap()
    );
    sync(people_sys.id, listed).await;
    let closed = leavers::case(&pool, case.id).await.unwrap().unwrap();
    assert_eq!(closed.status, "closed", "{closed:#?}");
    assert_eq!(closed.close_note.as_deref(), Some("everything in place"));
    assert!(closed.closed_by.is_none());

    // Dan now holds the app, as derived from the source.
    let held = whomay_db::apps::held_by(&pool, org_id, dan).await.unwrap();
    assert!(held.iter().any(|h| h.slug == app.slug), "{held:#?}");

    // Dan's peers: bob also reports to carol, so what bob holds is what
    // one of one peers has.
    whomay_db::org::set_manager(&pool, bob, Some(carol), whomay_db::org::LineSource::Manual)
        .await
        .unwrap();
    let peers = leavers::peer_proposal(&pool, org_id, leavers::Peers::Of(dan))
        .await
        .unwrap();
    assert_eq!(peers.len(), 2, "{peers:#?}");
    assert!(
        peers.iter().all(|p| p.why == "1 of 1 peer has this"),
        "{peers:#?}"
    );
    let under = leavers::peer_proposal(&pool, org_id, leavers::Peers::Under(carol))
        .await
        .unwrap();
    // Under carol: bob and dan both hold editor now, only bob holds viewer.
    assert!(
        under.iter().any(|p| p.why == "2 of 2 peers have this"
            && p.entitlement.as_ref().is_some_and(|e| e.slug == "editor")),
        "{under:#?}"
    );
    // Dan's start date landed on the person.
    let starts: Option<String> =
        sqlx::query_scalar("select starts_at::text from identity where id = $1")
            .bind(dan)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(starts.as_deref(), Some("2030-02-03"));

    // Bob's access, saved as a bundle: one line per entitlement that
    // leads to the app, named by external id.
    let bundle = whomay_db::bundles::save_from_person(
        &pool,
        org_id,
        bob,
        &whomay_db::bundles::BundleInput {
            name: format!("Support {domain}"),
            description: "What support holds".into(),
            title_match: Some("Support engineer".into()),
        },
        &username,
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(bundle.items.len(), 2, "{bundle:#?}");
    assert!(bundle.items.iter().all(|i| i.live && i.app_id == app.id));
    assert!(
        bundle
            .items
            .iter()
            .all(|i| i.resource_external_id.as_deref() == Some("p1")),
        "{bundle:#?}"
    );
    let from_bundle = leavers::proposal_from_bundle(&pool, org_id, bundle.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(from_bundle.len(), 2, "{from_bundle:#?}");
    assert!(
        from_bundle
            .iter()
            .all(|p| p.target == Target::Entitlement && p.why.contains("in the bundle")),
        "{from_bundle:#?}"
    );
    // A joiner from the bundle, for alice, whom the source already lists.
    let alice = person(&pool, &format!("alice@{domain}")).await;
    let bundle_items: Vec<ProposedInput> = from_bundle
        .iter()
        .map(|p| ProposedInput {
            target: Target::Entitlement,
            kind: None,
            entitlement_id: p.entitlement.as_ref().map(|e| e.id),
            system_id: None,
            app_id: None,
            grant_id: None,
            account_id: None,
        })
        .collect();
    let from_bundle_case = leavers::open(
        &pool,
        org_id,
        NewCase {
            kind: CaseKind::Joiner,
            identity_id: Some(alice),
            new_person: None,
            effective_at: None,
            until: None,
            note: None,
            manual_apps: &[],
            template_identity_id: None,
            bundle_id: Some(bundle.id),
            items: &bundle_items,
            manager_approved: false,
            open_requests: true,
        },
        opener,
    )
    .await
    .unwrap();
    assert_eq!(
        from_bundle_case.bundle.as_ref().map(|b| b.id),
        Some(bundle.id)
    );
    assert_eq!(from_bundle_case.items, 2);
    let first = leavers::case_items(&pool, from_bundle_case.id)
        .await
        .unwrap();
    let request = whomay_db::requests::request(&pool, first[0].request_id.unwrap())
        .await
        .unwrap()
        .unwrap();
    assert!(
        request.justification.contains("the bundle Support"),
        "{}",
        request.justification
    );
    // Alice has no manager, so nobody approved for her: the request waits.
    assert_eq!(request.status, whomay_db::requests::RequestStatus::Pending);
    assert!(
        whomay_db::bundles::delete(&pool, org_id, bundle.id, &username)
            .await
            .unwrap()
    );
    let after_delete = leavers::case(&pool, from_bundle_case.id)
        .await
        .unwrap()
        .unwrap();
    assert!(after_delete.bundle.is_none());
    assert_eq!(after_delete.items, 2, "the case keeps its items");

    whomay_db::apps::delete(&pool, org_id, app.id, &username)
        .await
        .unwrap();
}

/// ADR-0020: a mover is the diff against a target, adds through requests
/// and removes to the owners; a suspension is a checklist, reinstated as
/// the reverse checklist or converted to a leaver.
async fn movers_and_suspensions(pool: &sqlx::PgPool, org_id: Uuid) {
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
    let outcome = tokio::spawn(mover_scenario(
        pool.clone(),
        org_id,
        people_sys.clone(),
        apps_sys.clone(),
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

async fn mover_scenario(
    pool: sqlx::PgPool,
    org_id: Uuid,
    people_sys: whomay_db::queries::SystemRow,
    apps_sys: whomay_db::queries::SystemRow,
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
    sync(people_sys.id, people(&domain, true)).await;
    sync(apps_sys.id, apps(&domain, true)).await;
    owners::derive_from_grants(&pool, org_id).await.unwrap();
    let bob = person(&pool, &format!("bob@{domain}")).await;
    let carol = person(&pool, &format!("carol@{domain}")).await;
    owners::add_owner(
        &pool,
        OwnerSubject::System,
        apps_sys.id,
        carol,
        OwnerSource::Manual,
    )
    .await
    .unwrap();
    let app = whomay_db::apps::create(
        &pool,
        org_id,
        &whomay_db::apps::AppInput {
            name: format!("Apollo {domain}"),
            description: String::new(),
            instructions: String::new(),
        },
        &username,
    )
    .await
    .unwrap();
    whomay_db::apps::add_backing(
        &pool,
        org_id,
        app.id,
        &whomay_db::apps::BackingInput {
            kind: whomay_db::apps::BackingKind::Resource,
            source: apps_sys.slug.clone(),
            resource_external_id: Some("p1".into()),
            entitlement_external_id: None,
        },
        &username,
    )
    .await
    .unwrap()
    .unwrap();
    let opener = Opener {
        user_id: user,
        username: &username,
        identity_id: None,
    };

    // Bob moves into carol's role: her owner grant is to add, his editor
    // and viewer are to go or be kept.
    let target = leavers::proposal(&pool, org_id, carol).await.unwrap();
    let diff = leavers::diff(&pool, org_id, bob, target).await.unwrap();
    let adds: Vec<_> = diff
        .iter()
        .filter(|p| p.change == Some(leavers::Change::Add))
        .collect();
    let removes: Vec<_> = diff
        .iter()
        .filter(|p| p.change == Some(leavers::Change::Remove))
        .collect();
    assert_eq!(adds.len(), 1, "{diff:#?}");
    assert_eq!(removes.len(), 2, "{diff:#?}");
    assert!(removes.iter().all(|p| p.grant_id.is_some()), "{removes:#?}");
    let items: Vec<ProposedInput> = diff
        .iter()
        .filter(|p| p.change != Some(leavers::Change::Keep))
        .map(|p| ProposedInput {
            target: p.target,
            kind: Some(if p.change == Some(leavers::Change::Add) {
                ItemKind::Add
            } else {
                ItemKind::Remove
            }),
            entitlement_id: p.entitlement.as_ref().map(|e| e.id),
            system_id: p.system_id,
            app_id: p.app_id,
            grant_id: p.grant_id,
            account_id: p.account_id,
        })
        .collect();
    let mover = leavers::open(
        &pool,
        org_id,
        NewCase {
            kind: CaseKind::Mover,
            identity_id: Some(bob),
            new_person: None,
            effective_at: None,
            until: None,
            note: Some("into carol's role"),
            manual_apps: &[],
            template_identity_id: Some(carol),
            bundle_id: None,
            items: &items,
            manager_approved: false,
            open_requests: true,
        },
        opener,
    )
    .await
    .unwrap();
    assert_eq!(mover.kind, CaseKind::Mover);
    assert_eq!(mover.items, 3, "{mover:#?}");
    let mover_items = leavers::case_items(&pool, mover.id).await.unwrap();
    let add = mover_items
        .iter()
        .find(|i| i.kind == ItemKind::Add)
        .unwrap();
    assert_eq!(add.target, Target::Entitlement);
    assert!(add.request_id.is_some());
    assert_eq!(add.request_status.as_deref(), Some("pending"), "{add:#?}");
    let removes: Vec<_> = mover_items
        .iter()
        .filter(|i| i.kind == ItemKind::Remove)
        .collect();
    assert_eq!(removes.len(), 2);
    assert!(
        removes
            .iter()
            .all(|i| i.target == Target::Grant && !i.cleared)
    );
    assert!(
        removes
            .iter()
            .all(|i| i.assignee.as_ref().map(|p| p.id) == Some(carol)),
        "{removes:#?}"
    );
    // Carol keeps one and the apps source drops the other.
    let viewer = removes
        .iter()
        .find(|i| i.entitlement.as_ref().is_some_and(|e| e.slug == "viewer"))
        .unwrap();
    assert!(
        leavers::act(
            &pool,
            viewer.id,
            ItemAction::Kept,
            Some("still useful"),
            user,
            Some(carol)
        )
        .await
        .unwrap()
    );
    let mut without_editor = apps(&domain, true);
    without_editor.retain(|o| match o {
        Observation::Grant(g) => {
            !(g.principal.external_id == "bob" && g.entitlement.slug == "editor")
        }
        _ => true,
    });
    sync(apps_sys.id, without_editor).await;
    let mover = leavers::case(&pool, mover.id).await.unwrap().unwrap();
    assert_eq!(mover.cleared, 1, "{mover:#?}");
    assert_eq!(mover.kept, 1);
    assert_eq!(mover.open, 1, "the add waits on its request");

    // Carol goes on leave: a checklist, one disable per account. Nothing
    // of hers connects, so no grant to cut.
    let away = time::Date::from_calendar_date(2030, time::Month::March, 1).unwrap();
    let back = time::Date::from_calendar_date(2030, time::Month::April, 1).unwrap();
    let suspension = leavers::open(
        &pool,
        org_id,
        NewCase {
            kind: CaseKind::Suspender,
            identity_id: Some(carol),
            new_person: None,
            effective_at: Some(away),
            until: Some(back),
            note: Some("long service leave"),
            manual_apps: &[],
            template_identity_id: None,
            bundle_id: None,
            items: &[],
            manager_approved: false,
            open_requests: false,
        },
        opener,
    )
    .await
    .unwrap();
    assert_eq!(suspension.kind, CaseKind::Suspender);
    assert_eq!(suspension.until.as_deref(), Some("2030-04-01"));
    let checklist = leavers::case_items(&pool, suspension.id).await.unwrap();
    assert_eq!(checklist.len(), 2, "{checklist:#?}");
    assert!(
        checklist
            .iter()
            .all(|i| i.kind == ItemKind::Disable && i.target == Target::Account && !i.cleared),
        "{checklist:#?}"
    );
    // The source owner disables the apps account; that is the clearing.
    let apps_account = checklist
        .iter()
        .find(|i| i.system.as_ref().is_some_and(|s| s.slug == apps_sys.slug))
        .unwrap();
    assert!(
        leavers::act(&pool, apps_account.id, ItemAction::Manual, None, user, None)
            .await
            .unwrap()
    );
    let done = leavers::item(&pool, apps_account.id)
        .await
        .unwrap()
        .unwrap();
    assert!(done.cleared, "{done:#?}");
    // A suspension does not close itself when everything is done.
    sync(people_sys.id, people(&domain, true)).await;
    let still = leavers::case(&pool, suspension.id).await.unwrap().unwrap();
    assert_eq!(still.status, "open");

    // Carol is back: the reverse checklist re-enables what was disabled.
    let reverse = leavers::reinstate(&pool, org_id, suspension.id, opener)
        .await
        .unwrap();
    assert_eq!(reverse.kind, CaseKind::Joiner);
    assert_eq!(reverse.person.id, carol);
    let closed = leavers::case(&pool, suspension.id).await.unwrap().unwrap();
    assert_eq!(closed.status, "closed");
    assert_eq!(closed.close_note.as_deref(), Some("back at work"));
    let reverse_items = leavers::case_items(&pool, reverse.id).await.unwrap();
    assert_eq!(reverse_items.len(), 1, "{reverse_items:#?}");
    assert_eq!(reverse_items[0].kind, ItemKind::Check);
    assert_eq!(reverse_items[0].target, Target::Account);
    assert_eq!(reverse_items[0].account_id, apps_account.account_id);
    // Reinstating twice is refused.
    assert!(matches!(
        leavers::reinstate(&pool, org_id, suspension.id, opener).await,
        Err(OpenError::NotASuspension)
    ));

    // Bob goes on leave and does not come back: the suspension becomes a
    // leaver case for today.
    let bob_away = leavers::open(
        &pool,
        org_id,
        NewCase {
            kind: CaseKind::Suspender,
            identity_id: Some(bob),
            new_person: None,
            effective_at: Some(away),
            until: None,
            note: None,
            manual_apps: &[],
            template_identity_id: None,
            bundle_id: None,
            items: &[],
            manager_approved: false,
            open_requests: false,
        },
        opener,
    )
    .await
    .unwrap();
    let leaver = leavers::to_leaver(&pool, org_id, bob_away.id, opener)
        .await
        .unwrap();
    assert_eq!(leaver.kind, CaseKind::Leaver);
    assert_eq!(leaver.person.id, bob);
    assert!(leaver.items >= 3, "{leaver:#?}");
    assert_eq!(leaver.note.as_deref(), Some("not coming back from leave"));
    let was = leavers::case(&pool, bob_away.id).await.unwrap().unwrap();
    assert_eq!(was.close_note.as_deref(), Some("not coming back"));

    whomay_db::apps::delete(&pool, org_id, app.id, &username)
        .await
        .unwrap();
}
