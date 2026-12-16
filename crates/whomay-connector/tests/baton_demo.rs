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
