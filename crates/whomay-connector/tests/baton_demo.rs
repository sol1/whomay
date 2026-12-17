//! Drives a real Baton connector binary end to end. Needs `WHOMAY_BATON_DEMO`
//! pointing at a `baton-demo` binary (release tarballs are on GitHub under
//! ConductorOne/baton-demo); the test is skipped otherwise.

#![cfg(feature = "baton")]

use whomay_connector::baton::BatonConnector;
use whomay_connector::{Connector, Observation, VecSink};

#[tokio::test]
async fn syncs_the_demo_connector() {
    let Ok(binary) = std::env::var("WHOMAY_BATON_DEMO") else {
        eprintln!("WHOMAY_BATON_DEMO not set; skipping");
        return;
    };
    let dir = std::env::temp_dir().join(format!("whomay-baton-demo-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let connector = BatonConnector::new("demo", binary)
        .env(
            "BATON_DB_FILE_NAME",
            dir.join("demo.db").display().to_string(),
        )
        .env("BATON_LOG_LEVEL", "warn");

    let mut sink = VecSink::default();
    let summary = connector.sync(&mut sink).await.expect("sync");
    let _ = std::fs::remove_dir_all(&dir);

    assert!(summary.resource_types > 0, "{summary:?}");
    assert!(summary.resources > 0, "{summary:?}");
    assert!(summary.grants > 0, "{summary:?}");
    let users = sink
        .0
        .iter()
        .filter(|o| matches!(o, Observation::Resource(r) if r.user.is_some()))
        .count();
    assert!(users > 0, "no user-trait resources observed");
    let group_grants = sink
        .0
        .iter()
        .any(|o| matches!(o, Observation::Grant(g) if g.principal.resource_type == "group"));
    eprintln!("{summary:?}; users={users}; group-principal grants={group_grants}");
}

#[tokio::test]
async fn grants_and_revokes_through_the_demo_connector() {
    let Ok(binary) = std::env::var("WHOMAY_BATON_DEMO") else {
        eprintln!("WHOMAY_BATON_DEMO not set; skipping");
        return;
    };
    let dir = std::env::temp_dir().join(format!("whomay-baton-demo-prov-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let db = dir.join("demo.db").display().to_string();
    let observe = BatonConnector::new("demo", &binary)
        .env("BATON_DB_FILE_NAME", &db)
        .env("BATON_LOG_LEVEL", "warn");
    let mut sink = VecSink::default();
    observe.sync(&mut sink).await.expect("sync");

    // A group membership entitlement, and a user who does not hold it.
    let membership = sink
        .0
        .iter()
        .find_map(|o| match o {
            Observation::Entitlement(e)
                if e.resource.resource_type == "group" && e.slug == "member" =>
            {
                Some(e.clone())
            }
            _ => None,
        })
        .expect("a group member entitlement");
    let holders: Vec<_> = sink
        .0
        .iter()
        .filter_map(|o| match o {
            Observation::Grant(g) if g.entitlement.external_id == membership.external_id => {
                Some(g.principal.clone())
            }
            _ => None,
        })
        .collect();
    let user = sink
        .0
        .iter()
        .find_map(|o| match o {
            Observation::Resource(r) if r.user.is_some() && !holders.contains(&r.r#ref) => {
                Some(r.r#ref.clone())
            }
            _ => None,
        })
        .expect("a user outside the group");
    let entitlement = whomay_connector::EntitlementRef {
        resource: membership.resource.clone(),
        external_id: membership.external_id.clone(),
        slug: membership.slug.clone(),
    };

    // Without provisioning on, the connector refuses.
    let refused = observe.grant(&entitlement, &user).await;
    assert!(
        matches!(refused, Err(whomay_connector::Error::Target(_))),
        "{refused:?}"
    );

    let provision = BatonConnector::new("demo", &binary)
        .env("BATON_DB_FILE_NAME", &db)
        .env("BATON_LOG_LEVEL", "warn")
        .env("BATON_PROVISIONING", "true");
    assert!(provision.provisioning_enabled());
    let granted = provision.grant(&entitlement, &user).await.expect("grant");
    eprintln!("granted: {granted:?}");
    let grant = whomay_connector::GrantRef {
        external_id: granted
            .first()
            .map(|g| g.external_id.clone())
            .unwrap_or_else(|| format!("{}:{}", membership.external_id, user.external_id)),
        entitlement: entitlement.clone(),
        principal: user.clone(),
    };
    provision.revoke(&grant).await.expect("revoke");
    let _ = std::fs::remove_dir_all(&dir);
}
