//! Groups carry roles, provider names map to them at sign-in, and a user's
//! effective role is the highest of their own and their groups'. Needs
//! `DATABASE_URL`; skipped otherwise.

use whomay_db::groups::{self, GroupInput};
use whomay_db::users::{self, Role};

#[tokio::test]
async fn groups_give_roles_and_follow_the_provider() {
    let Ok(url) = std::env::var("DATABASE_URL") else {
        eprintln!("DATABASE_URL not set; skipping");
        return;
    };
    let pool = whomay_db::connect(&url).await.unwrap();
    whomay_db::migrate(&pool).await.unwrap();
    let org_id = whomay_db::queries::default_org_id(&pool).await.unwrap();
    let tag = uuid::Uuid::now_v7().simple().to_string();

    let ops = groups::create(
        &pool,
        org_id,
        &GroupInput {
            name: format!("Test operators {tag}"),
            description: "Runs reviews".into(),
            role: Role::Operator,
            idp_groups: vec![format!("whomay-ops-{tag}"), " ".into()],
        },
    )
    .await
    .unwrap();
    let admins = groups::create(
        &pool,
        org_id,
        &GroupInput {
            name: format!("Test admins {tag}"),
            description: String::new(),
            role: Role::Admin,
            idp_groups: vec![format!("Whomay-Admins-{tag}")],
        },
    )
    .await
    .unwrap();
    assert_eq!(ops.slug, format!("test-operators-{tag}"));
    assert_eq!(
        ops.idp_groups,
        vec![format!("whomay-ops-{tag}")],
        "blank names dropped"
    );

    let hash = whomay_db::auth::hash_password("test-password-1").unwrap();
    let user = users::create_user(
        &pool,
        org_id,
        &format!("test-grp-{tag}"),
        "Grp Test",
        &hash,
        Role::Viewer,
    )
    .await
    .unwrap();
    assert_eq!(user.role, Role::Viewer);
    assert!(user.groups.is_empty());

    // The provider says they are in the ops group, case ignored.
    let claims = vec![format!("WHOMAY-OPS-{tag}"), "unrelated".into()];
    let mapped = groups::matching_claims(&pool, org_id, &claims)
        .await
        .unwrap();
    assert_eq!(
        mapped.iter().map(|g| g.id).collect::<Vec<_>>(),
        vec![ops.id]
    );
    groups::set_idp_memberships(&pool, user.id, &[ops.id])
        .await
        .unwrap();
    let user = users::user_by_id(&pool, user.id).await.unwrap().unwrap();
    assert_eq!(user.role, Role::Operator, "the group's role wins");
    assert_eq!(user.own_role, Role::Viewer);
    assert_eq!(user.groups, vec![ops.name.clone()]);

    // Added to the admins group by hand: the manual membership outlives
    // the next sign-in, the provider-sourced one does not.
    groups::add_member(&pool, admins.id, user.id).await.unwrap();
    let user = users::user_by_id(&pool, user.id).await.unwrap().unwrap();
    assert_eq!(user.role, Role::Admin);
    groups::set_idp_memberships(&pool, user.id, &[])
        .await
        .unwrap();
    let user = users::user_by_id(&pool, user.id).await.unwrap().unwrap();
    assert_eq!(user.role, Role::Admin);
    assert_eq!(user.groups, vec![admins.name.clone()]);
    let members = groups::members(&pool, admins.id).await.unwrap();
    assert_eq!(members.len(), 1);
    assert_eq!(members[0].source, "manual");

    // Renaming keeps the id; removing the group drops the role.
    let renamed = groups::update(
        &pool,
        admins.id,
        &GroupInput {
            name: format!("Test admins renamed {tag}"),
            description: String::new(),
            role: Role::Admin,
            idp_groups: vec![],
        },
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(renamed.slug, format!("test-admins-renamed-{tag}"));
    assert!(groups::delete(&pool, admins.id).await.unwrap());
    let user = users::user_by_id(&pool, user.id).await.unwrap().unwrap();
    assert_eq!(user.role, Role::Viewer);

    // Clean up.
    groups::delete(&pool, ops.id).await.unwrap();
    sqlx::query("delete from app_user where id = $1")
        .bind(user.id)
        .execute(&pool)
        .await
        .unwrap();
}
