//! An organisation's own connector types: defined, listed after the
//! built-ins, matched by binary, changed and removed. Needs
//! `DATABASE_URL`; skipped otherwise.

use whomay_db::connectors::{self, ConnectorInput, ConnectorSetting, SettingKind};

#[tokio::test]
async fn custom_connector_types_round_trip() {
    let Ok(url) = std::env::var("DATABASE_URL") else {
        eprintln!("DATABASE_URL not set; skipping");
        return;
    };
    let pool = whomay_db::connect(&url).await.unwrap();
    whomay_db::migrate(&pool).await.unwrap();
    let org_id = whomay_db::queries::default_org_id(&pool).await.unwrap();
    let slug = format!("test-github-{}", uuid::Uuid::now_v7().simple());
    let binary = format!("baton-{slug}");

    let input = ConnectorInput {
        slug: slug.clone(),
        name: "GitHub (test)".into(),
        description: "Organisation members, teams and repository access".into(),
        binary: binary.clone(),
        docs_url: Some("https://github.com/ConductorOne/baton-github".into()),
        identity_source: false,
        provisioning: true,
        settings: vec![
            ConnectorSetting {
                key: "BATON_TOKEN".into(),
                label: "Token".into(),
                kind: SettingKind::Secret,
                required: true,
                help: None,
                placeholder: None,
            },
            ConnectorSetting {
                key: "--orgs".into(),
                label: "Organisations".into(),
                kind: SettingKind::Arg,
                required: false,
                help: Some("Comma separated".into()),
                placeholder: None,
            },
        ],
        notes: None,
        setup: vec!["Make a token".into(), "  ".into()],
        pastes: vec![],
    };
    let created = connectors::create_custom(&pool, org_id, &input)
        .await
        .unwrap();
    let id = created.id.expect("a defined type has an id");
    assert!(!created.builtin);
    assert_eq!(created.settings, input.settings);

    let all = connectors::all(&pool, org_id).await.unwrap();
    let builtin = connectors::builtin().len();
    assert!(all.len() > builtin, "custom types follow the built-ins");
    assert!(all[..builtin].iter().all(|t| t.builtin));
    let found =
        connectors::for_binary(&all, &format!("/opt/{binary}")).expect("matched on the file name");
    assert_eq!(found.id, Some(id));

    let mut changed = input.clone();
    changed.name = "GitHub".into();
    changed.provisioning = false;
    changed.settings.pop();
    let updated = connectors::update_custom(&pool, id, &changed)
        .await
        .unwrap()
        .expect("the type exists");
    assert_eq!(updated.name, "GitHub");
    assert!(!updated.provisioning);
    assert_eq!(updated.settings.len(), 1);
    assert_eq!(updated.slug, slug, "the slug does not change");

    assert!(connectors::delete_custom(&pool, id).await.unwrap());
    assert!(!connectors::delete_custom(&pool, id).await.unwrap());
    assert!(connectors::custom(&pool, id).await.unwrap().is_none());
}
