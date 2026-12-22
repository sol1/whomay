//! Apps (ADR-0018): backings reach holders, suggestions come and go, a
//! person's apps are listed. Needs `DATABASE_URL`; skipped otherwise.

use serde_json::json;
use uuid::Uuid;
use whomay_connector::{
    EntitlementRef, Observation, ObservedEntitlement, ObservedGrant, ObservedResource,
    ObservedResourceType, ObservedUser, ResourceRef,
};
use whomay_core::EntitlementPurpose;
use whomay_db::apps::{self, AppInput, BackingError, BackingInput, BackingKind};

fn snapshot(domain: &str) -> Vec<Observation> {
    let droids = ResourceRef::new("app", "app-droids");
    let vpn = ResourceRef::new("group", "grp-vpn");
    let mut out = vec![
        Observation::ResourceType(ObservedResourceType {
            slug: "user".into(),
            name: "User".into(),
            traits: vec!["user".into()],
            description: None,
        }),
        Observation::ResourceType(ObservedResourceType {
            slug: "app".into(),
            name: "Application".into(),
            traits: vec!["app".into()],
            description: None,
        }),
        Observation::ResourceType(ObservedResourceType {
            slug: "group".into(),
            name: "Group".into(),
            traits: vec!["group".into()],
            description: None,
        }),
        // A network control's resource type: the trait is derived at ingest
        // from the resources' profile (ADR-0019).
        Observation::ResourceType(ObservedResourceType {
            slug: "knoc".into(),
            name: "Knoc".into(),
            traits: vec!["app".into()],
            description: None,
        }),
    ];
    let door = ResourceRef::new("knoc", "knoc-netbox");
    out.push(Observation::Resource(ObservedResource {
        r#ref: door.clone(),
        display_name: "NetBox door".into(),
        parent: None,
        attrs: json!({"profile": {"network": true, "url": "https://netbox.example.test", "targets": [{"host": "netbox.example.test", "ports": [443]}]}}),
        user: None,
    }));
    out.push(Observation::Entitlement(ObservedEntitlement {
        resource: door.clone(),
        external_id: "knoc-netbox:open".into(),
        slug: "open".into(),
        display_name: "open".into(),
        description: None,
        purpose: EntitlementPurpose::Permission,
        attrs: json!({}),
    }));
    for who in ["alice", "bob", "carol"] {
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
    for (r, name) in [(&droids, "Droids"), (&vpn, "VPN users")] {
        out.push(Observation::Resource(ObservedResource {
            r#ref: r.clone(),
            display_name: name.into(),
            parent: None,
            attrs: json!({}),
            user: None,
        }));
        out.push(Observation::Entitlement(ObservedEntitlement {
            resource: r.clone(),
            external_id: format!("{}:member", r.external_id),
            slug: "member".into(),
            display_name: "member".into(),
            description: None,
            purpose: EntitlementPurpose::Assignment,
            attrs: json!({}),
        }));
    }
    let grant = |r: &ResourceRef, who: &str| {
        Observation::Grant(ObservedGrant {
            external_id: format!("{}:member:{who}", r.external_id),
            entitlement: EntitlementRef {
                resource: r.clone(),
                external_id: format!("{}:member", r.external_id),
                slug: "member".into(),
            },
            principal: ResourceRef::new("user", who),
            expands_via: vec![],
            attrs: json!({}),
        })
    };
    out.push(grant(&droids, "alice"));
    out.push(grant(&droids, "bob"));
    out.push(grant(&vpn, "bob"));
    // The VPN group may open the door too: its members hold it via the group.
    out.push(Observation::Grant(ObservedGrant {
        external_id: "knoc-netbox:open:grp-vpn".into(),
        entitlement: EntitlementRef {
            resource: door.clone(),
            external_id: "knoc-netbox:open".into(),
            slug: "open".into(),
        },
        principal: vpn.clone(),
        expands_via: vec![],
        attrs: json!({}),
    }));
    out.push(Observation::Grant(ObservedGrant {
        external_id: "knoc-netbox:open:alice".into(),
        entitlement: EntitlementRef {
            resource: door.clone(),
            external_id: "knoc-netbox:open".into(),
            slug: "open".into(),
        },
        principal: ResourceRef::new("user", "alice"),
        expands_via: vec![],
        attrs: json!({}),
    }));
    out
}

#[tokio::test]
async fn apps_are_backed_by_resources_entitlements_and_sources() {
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
            name: "Test source".into(),
            connector: None,
            config: json!({}),
            identity_source: true,
            provisioning: false,
            sync_interval_secs: None,
        },
    )
    .await
    .unwrap();
    let outcome = tokio::spawn(scenario(
        pool.clone(),
        org_id,
        system.id,
        system.slug.clone(),
        domain,
        run,
    ))
    .await;
    cleanup(&pool, system.id).await;
    if let Err(e) = outcome {
        std::panic::resume_unwind(e.into_panic());
    }
}

async fn scenario(
    pool: sqlx::PgPool,
    org_id: Uuid,
    system_id: Uuid,
    source: String,
    domain: String,
    run: String,
) {
    whomay_sync::ingest::ingest(&pool, system_id, &snapshot(&domain))
        .await
        .unwrap();
    whomay_sync::people::correlate(&pool, org_id).await.unwrap();

    // The app resource is suggested while nothing backs it; the group is not.
    let suggested = apps::suggestions(&pool, org_id).await.unwrap();
    let droids = suggested
        .iter()
        .find(|s| {
            s.source.slug == source && s.resource_external_id.as_deref() == Some("app-droids")
        })
        .expect("the app resource is suggested");
    assert_eq!((droids.kind, droids.holders), (BackingKind::Resource, 2));
    assert!(
        !suggested
            .iter()
            .any(|s| s.resource_external_id.as_deref() == Some("grp-vpn")),
        "groups are never suggested"
    );
    assert!(
        !suggested
            .iter()
            .any(|s| s.kind == BackingKind::Source && s.source.slug == source),
        "a people source is not suggested as an app"
    );

    let app = apps::create(
        &pool,
        org_id,
        &AppInput {
            name: format!("Droids {run}"),
            description: "Field service".into(),
            instructions: String::new(),
        },
        "tester",
    )
    .await
    .unwrap();
    assert_eq!(app.slug, format!("droids-{run}"));
    assert_eq!(
        (app.holders, app.backings.len()),
        (0, 0),
        "a manual app until backed"
    );

    // A resource backing reaches both grant holders.
    let backing = apps::add_backing(
        &pool,
        org_id,
        app.id,
        &BackingInput {
            kind: BackingKind::Resource,
            source: source.clone(),
            resource_external_id: Some("app-droids".into()),
            entitlement_external_id: None,
        },
        "tester",
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(
        (backing.live, backing.holders, backing.display_name.as_str()),
        (true, 2, "Droids")
    );
    let again = apps::add_backing(
        &pool,
        org_id,
        app.id,
        &BackingInput {
            kind: BackingKind::Resource,
            source: source.clone(),
            resource_external_id: Some("app-droids".into()),
            entitlement_external_id: None,
        },
        "tester",
    )
    .await
    .unwrap();
    assert_eq!(again.unwrap_err(), BackingError::Duplicate);
    let missing = apps::add_backing(
        &pool,
        org_id,
        app.id,
        &BackingInput {
            kind: BackingKind::Entitlement,
            source: source.clone(),
            resource_external_id: Some("grp-vpn".into()),
            entitlement_external_id: Some("grp-vpn:owner".into()),
        },
        "tester",
    )
    .await
    .unwrap();
    assert_eq!(missing.unwrap_err(), BackingError::NoSuchEntitlement);

    // An entitlement backing adds the group's one member; a source backing
    // adds everyone with an account.
    apps::add_backing(
        &pool,
        org_id,
        app.id,
        &BackingInput {
            kind: BackingKind::Entitlement,
            source: source.clone(),
            resource_external_id: Some("grp-vpn".into()),
            entitlement_external_id: Some("grp-vpn:member".into()),
        },
        "tester",
    )
    .await
    .unwrap()
    .unwrap();
    let app = apps::by_slug(&pool, org_id, &app.slug)
        .await
        .unwrap()
        .unwrap();
    assert_eq!((app.holders, app.people, app.backings.len()), (2, 2, 2));
    let holders = apps::holders(&pool, org_id, app.id).await.unwrap();
    let bob = holders.iter().find(|h| h.account_name == "BOB").unwrap();
    assert_eq!(bob.via.len(), 2, "bob is reached by both backings");
    assert!(bob.person.is_some());

    apps::add_backing(
        &pool,
        org_id,
        app.id,
        &BackingInput {
            kind: BackingKind::Source,
            source: source.clone(),
            resource_external_id: None,
            entitlement_external_id: None,
        },
        "tester",
    )
    .await
    .unwrap()
    .unwrap();
    let app = apps::by_slug(&pool, org_id, &app.slug)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(app.holders, 3, "carol holds it through her account alone");

    // The suggestion is gone now that the resource backs an app.
    assert!(
        !apps::suggestions(&pool, org_id)
            .await
            .unwrap()
            .iter()
            .any(|s| s.resource_external_id.as_deref() == Some("app-droids")
                && s.source.slug == source)
    );

    // The knoc got the network trait from its profile, and backing the app
    // with it makes the app gated: alice is on both layers, bob and carol
    // can log in but not connect.
    let knoc_type_traits: Vec<String> = sqlx::query_scalar(
        "select traits from resource_type where system_id = $1 and slug = 'knoc'",
    )
    .bind(system_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(knoc_type_traits.iter().any(|t| t == "network"));
    let gate = apps::add_backing(
        &pool,
        org_id,
        app.id,
        &BackingInput {
            kind: BackingKind::Resource,
            source: source.clone(),
            resource_external_id: Some("knoc-netbox".into()),
            entitlement_external_id: None,
        },
        "tester",
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(gate.layer, apps::Layer::Connect);
    let app = apps::by_slug(&pool, org_id, &app.slug)
        .await
        .unwrap()
        .unwrap();
    assert!(app.gated);
    // alice opens the door directly, bob through the VPN group; carol cannot connect.
    assert_eq!(
        (
            app.people_login,
            app.people_connect,
            app.people_both,
            app.people_connect_only,
            app.people_login_only
        ),
        (3, 2, 2, 0, 1)
    );
    let holders = apps::holders(&pool, org_id, app.id).await.unwrap();
    let alice = holders.iter().find(|h| h.account_name == "ALICE").unwrap();
    assert!(
        alice.layers.contains(&apps::Layer::Login) && alice.layers.contains(&apps::Layer::Connect)
    );
    let alice_id = alice.person.as_ref().unwrap().id;
    let reach = apps::reach_of(&pool, org_id, alice_id).await.unwrap();
    assert_eq!(reach.len(), 1);
    assert_eq!(reach[0].resource_name, "NetBox door");
    assert_eq!(reach[0].url.as_deref(), Some("https://netbox.example.test"));
    let held = apps::held_by(&pool, org_id, alice_id).await.unwrap();
    assert!(held[0].login && held[0].connect);
    let bob_id = holders
        .iter()
        .find(|h| h.account_name == "BOB")
        .unwrap()
        .person
        .as_ref()
        .unwrap()
        .id;
    let bob_reach = apps::reach_of(&pool, org_id, bob_id).await.unwrap();
    assert_eq!(bob_reach.len(), 1);
    assert_eq!(bob_reach[0].provenance, "via group");
    assert_eq!(reach[0].provenance, "direct");
    // What a grant or request of an entitlement leads to, as workflow
    // items say it: the group membership reaches the door through the
    // group, the app's own entitlement is plain login.
    let entitlement = |ext: &str| {
        sqlx::query_scalar::<_, Uuid>(
            "select e.id from entitlement e join resource r on r.id = e.resource_id
              where r.system_id = $1 and e.external_id = $2 and upper_inf(e.validity)",
        )
        .bind(system_id)
        .bind(ext.to_string())
        .fetch_one(&pool)
    };
    let via_group = apps::reached_from(&pool, entitlement("grp-vpn:member").await.unwrap())
        .await
        .unwrap();
    // The membership itself is a login backing, and through the group's
    // grant on the door it is a connect one too.
    assert_eq!(via_group.len(), 2);
    assert!(via_group.iter().all(|a| a.slug == app.slug));
    assert_eq!(via_group[0].layer, apps::Layer::Connect);
    assert_eq!(via_group[1].layer, apps::Layer::Login);
    let direct = apps::reached_from(&pool, entitlement("app-droids:member").await.unwrap())
        .await
        .unwrap();
    assert_eq!(direct.len(), 1);
    assert_eq!(direct[0].layer, apps::Layer::Login);
    apps::remove_backing(&pool, org_id, app.id, gate.id, "tester")
        .await
        .unwrap();

    // A person's apps, through which backings.
    let carol: Uuid = sqlx::query_scalar(
        "select id from identity where org_id = $1 and lower(primary_email) = $2 and upper_inf(validity)",
    )
    .bind(org_id)
    .bind(format!("carol@{domain}"))
    .fetch_one(&pool)
    .await
    .unwrap();
    let held = apps::held_by(&pool, org_id, carol).await.unwrap();
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].slug, app.slug);
    assert_eq!(held[0].via, vec!["Test source".to_string()]);

    // Renaming moves the slug; a taken name is noticed; deleting takes the backings.
    let renamed = apps::update(
        &pool,
        org_id,
        app.id,
        &AppInput {
            name: format!("Droids FS {run}"),
            description: String::new(),
            instructions: "Ask the ops desk".into(),
        },
        "tester",
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(renamed.slug, format!("droids-fs-{run}"));
    assert!(
        apps::slug_taken(&pool, org_id, &format!("Droids FS {run}"), None)
            .await
            .unwrap()
    );
    assert!(
        !apps::slug_taken(&pool, org_id, &format!("Droids FS {run}"), Some(app.id))
            .await
            .unwrap()
    );
    assert!(apps::delete(&pool, org_id, app.id, "tester").await.unwrap());
    let left: i64 =
        sqlx::query_scalar("select count(*) from application_backing where app_id = $1")
            .bind(app.id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(left, 0);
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
    // Backings go with the source (foreign key); apps the scenario left behind are harmless.
    sqlx::query("delete from system where id = $1")
        .bind(system_id)
        .execute(pool)
        .await
        .unwrap();
}
