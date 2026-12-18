//! The honesty box's state round-trips through `setting`: a key is
//! checked before it is kept, "later" expires, "never" sticks until
//! asked again. Needs `DATABASE_URL`; skipped otherwise.

use time::{Date, Month};
use whomay_core::support::{issue, public_key, signing_key};
use whomay_db::support::{self, SetKeyError, SupportStatus};

#[tokio::test]
async fn support_state_round_trips() {
    let Ok(url) = std::env::var("DATABASE_URL") else {
        eprintln!("DATABASE_URL not set; skipping");
        return;
    };
    let pool = whomay_db::connect(&url).await.unwrap();
    whomay_db::migrate(&pool).await.unwrap();
    let org_id = whomay_db::queries::default_org_id(&pool).await.unwrap();
    support::ask_again(&pool, org_id).await.unwrap();
    support::remove_key(&pool, org_id).await.unwrap();

    let sk = signing_key(&[3u8; 32]);
    let trusted = [public_key(&sk)];
    let day = Date::from_calendar_date(2026, Month::December, 18).unwrap();
    let key = issue(&sk, [0xab; 8], day);

    // Fresh: asks.
    let st = support::state_with(&pool, org_id, &trusted).await.unwrap();
    assert_eq!(st.status, SupportStatus::Ask);
    assert!(st.show);

    // Later: quiet for a month.
    support::later(&pool, org_id).await.unwrap();
    let st = support::state_with(&pool, org_id, &trusted).await.unwrap();
    assert_eq!(st.status, SupportStatus::Later);
    assert!(!st.show);
    assert!(st.snoozed_until.is_some());

    // Never: quiet for good, until asked again.
    support::never(&pool, org_id).await.unwrap();
    let st = support::state_with(&pool, org_id, &trusted).await.unwrap();
    assert_eq!(st.status, SupportStatus::Never);
    assert!(!st.show);
    support::ask_again(&pool, org_id).await.unwrap();
    assert!(
        support::state_with(&pool, org_id, &trusted)
            .await
            .unwrap()
            .show
    );

    // A bad key is refused and nothing is stored.
    let err = support::set_key_with(&pool, org_id, "WHOMAY-NOPE", &trusted)
        .await
        .unwrap_err();
    assert!(matches!(err, SetKeyError::Invalid(_)));
    assert!(
        support::state_with(&pool, org_id, &trusted)
            .await
            .unwrap()
            .key_id
            .is_none()
    );

    // A good one, typed sloppily, is kept and ends the ask.
    support::never(&pool, org_id).await.unwrap();
    let info = support::set_key_with(&pool, org_id, &key.to_ascii_lowercase(), &trusted)
        .await
        .unwrap();
    assert_eq!(info.id, "abababababababab");
    let st = support::state_with(&pool, org_id, &trusted).await.unwrap();
    assert_eq!(st.status, SupportStatus::Supported);
    assert!(!st.show);
    assert_eq!(st.key_id.as_deref(), Some("abababababababab"));
    assert_eq!(st.issued_on.as_deref(), Some("2026-12-18"));

    // Against a build that no longer trusts the signer, the key is
    // reported, not trusted.
    let st = support::state_with(&pool, org_id, &[[0u8; 32]])
        .await
        .unwrap();
    assert_eq!(st.status, SupportStatus::Ask);
    assert!(st.key_problem.is_some());

    support::remove_key(&pool, org_id).await.unwrap();
    assert_eq!(
        support::state_with(&pool, org_id, &trusted)
            .await
            .unwrap()
            .status,
        SupportStatus::Ask
    );
}
