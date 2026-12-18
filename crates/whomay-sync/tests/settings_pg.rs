//! Settings round-trip through the database with secrets encrypted, and a
//! system's connector variables from the console override the
//! environment. Needs `DATABASE_URL`; skipped otherwise.

use serde_json::json;
use whomay_db::queries::SystemInput;
use whomay_db::settings::{self, MailSecurity, SettingsPatch};
use whomay_db::{secrets, settings as s};

#[tokio::test]
async fn settings_and_system_variables_round_trip() {
    let Ok(url) = std::env::var("DATABASE_URL") else {
        eprintln!("DATABASE_URL not set; skipping");
        return;
    };
    secrets::install_ephemeral();
    let pool = whomay_db::connect(&url).await.unwrap();
    whomay_db::migrate(&pool).await.unwrap();
    let org_id = whomay_db::queries::default_org_id(&pool).await.unwrap();

    // Server settings: plain values and a secret, then a clear.
    let patch: SettingsPatch = serde_json::from_value(json!({
        "base_url": "https://whomay.test/",
        "mail_host": "smtp.test",
        "mail_port": 587,
        "mail_security": "start_tls",
        "mail_username": "robot",
        "mail_password": "hunter2",
        "mail_from": "whomay <whomay@test>",
        "oidc_issuer": "https://idp.test/",
        "oidc_client_id": "abc",
        "oidc_client_secret": "shh",
        "oidc_name": "IdP",
        "oidc_auto_create": false
    }))
    .unwrap();
    s::save(&pool, org_id, &patch).await.unwrap();
    let loaded = s::load(&pool, org_id).await.unwrap();
    assert_eq!(loaded.base_url.as_deref(), Some("https://whomay.test"));
    assert!(loaded.https());
    assert_eq!(loaded.mail.host.as_deref(), Some("smtp.test"));
    assert_eq!(loaded.mail.port, Some(587));
    assert_eq!(loaded.mail.security, MailSecurity::StartTls);
    assert_eq!(loaded.mail.password.as_deref(), Some("hunter2"));
    assert!(loaded.mail.configured());
    assert_eq!(loaded.oidc.client_secret.as_deref(), Some("shh"));
    assert!(!loaded.oidc.auto_create);
    assert!(loaded.oidc.configured());
    assert_eq!(
        loaded.redirect_url().as_deref(),
        Some("https://whomay.test/api/v1/auth/oidc/callback")
    );
    assert!(
        loaded
            .from_env
            .iter()
            .all(|k| !k.starts_with("mail.") && !k.starts_with("oidc."))
    );

    // The stored secret is not the plain text.
    let raw: Vec<u8> = sqlx::query_scalar(
        "select value_enc from setting where org_id = $1 and key = 'mail.password'",
    )
    .bind(org_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(!raw.windows(7).any(|w| w == b"hunter2"));

    let clear: SettingsPatch =
        serde_json::from_value(json!({ "mail_password": null, "mail_host": "" })).unwrap();
    s::save(&pool, org_id, &clear).await.unwrap();
    let loaded = s::load(&pool, org_id).await.unwrap();
    assert!(loaded.mail.password.is_none());
    assert!(loaded.mail.host.is_none());
    assert!(!loaded.mail.configured());
    let view = s::SettingsView::from(&loaded);
    assert!(!view.mail_password_set);
    assert!(view.oidc_client_secret_set);

    // A system's variables: console over environment, secret or not.
    let slug = format!("test-settings-{}", uuid::Uuid::now_v7().simple());
    let system = whomay_db::queries::upsert_system(
        &pool,
        org_id,
        &SystemInput {
            slug: slug.clone(),
            name: "Settings test".into(),
            connector: Some("baton-demo".into()),
            config: json!({"baton": {"binary": "baton-demo", "args": [], "env_prefix": "SETTINGS_TEST_"}}),
            identity_source: false,
            provisioning: false,
            sync_interval_secs: None,
        },
    )
    .await
    .unwrap();
    // SAFETY-free: setting a process variable in a test that owns the prefix.
    unsafe { std::env::set_var("SETTINGS_TEST_BATON_API_KEY", "from-env") };
    unsafe { std::env::set_var("SETTINGS_TEST_BATON_ORG_ID", "env-org") };
    settings::set_system_value(
        &pool,
        system.id,
        "BATON_API_KEY",
        Some("from-console"),
        true,
    )
    .await
    .unwrap();
    settings::set_system_value(&pool, system.id, "BATON_EXTRA", Some("x"), false)
        .await
        .unwrap();
    let env = whomay_sync::connector_env(&pool, &system).await.unwrap();
    assert_eq!(
        env,
        vec![
            ("BATON_API_KEY".to_string(), "from-console".to_string()),
            ("BATON_EXTRA".to_string(), "x".to_string()),
            ("BATON_ORG_ID".to_string(), "env-org".to_string()),
        ]
    );
    let held = settings::system_values(&pool, system.id).await.unwrap();
    assert_eq!(held.len(), 2);
    assert!(
        held.iter()
            .any(|(k, v, secret)| k == "BATON_API_KEY" && v == "from-console" && *secret)
    );
    settings::set_system_value(&pool, system.id, "BATON_API_KEY", None, true)
        .await
        .unwrap();
    let env = whomay_sync::connector_env(&pool, &system).await.unwrap();
    assert!(
        env.iter()
            .any(|(k, v)| k == "BATON_API_KEY" && v == "from-env")
    );

    // Clean up.
    sqlx::query("delete from system where id = $1")
        .bind(system.id)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("delete from setting where org_id = $1")
        .bind(org_id)
        .execute(&pool)
        .await
        .unwrap();
}
