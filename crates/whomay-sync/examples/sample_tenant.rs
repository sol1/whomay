//! Fills a whomay database with a fabricated company, for demos,
//! screenshots and trying the console with believable data. Nothing in it
//! is real: the company, the people and the addresses are invented.
//!
//! The database must have been migrated and have its first admin; the
//! admin's login is linked to the fabricated head of IT so the console
//! has things waiting on them. Run it once against an empty installation:
//!
//!   DATABASE_URL=postgres://whomay:whomay@127.0.0.1:5432/whomay \
//!     cargo run -p whomay-sync --example sample_tenant
//!
//! It refuses to run twice.

use serde_json::{Value, json};
use sqlx::Row;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;
use whomay_connector::{
    EntitlementRef, Observation, ObservedEntitlement, ObservedGrant, ObservedResource,
    ObservedResourceType, ObservedUser, ResourceRef,
};
use whomay_core::EntitlementPurpose;
use whomay_db::apps::{AppInput, BackingInput, BackingKind};
use whomay_db::cases::{CaseKind, NewCase, NewPerson, Opener, ProposedInput};
use whomay_db::owners::{self, OwnerSource, OwnerSubject};
use whomay_db::queries::SystemInput;
use whomay_db::reviews::ReviewKind;

const DOMAIN: &str = "marlow.example";

/// name, login, title, department, manager login
const PEOPLE: &[(&str, &str, &str, &str, Option<&str>)] = &[
    (
        "Dana Whitfield",
        "dana.whitfield",
        "Chief executive",
        "Leadership",
        None,
    ),
    (
        "Sam Ortiz",
        "sam.ortiz",
        "Head of IT",
        "IT",
        Some("dana.whitfield"),
    ),
    (
        "Priya Nair",
        "priya.nair",
        "Platform engineer",
        "IT",
        Some("sam.ortiz"),
    ),
    (
        "Tomas Lindqvist",
        "tomas.lindqvist",
        "Support engineer",
        "IT",
        Some("sam.ortiz"),
    ),
    (
        "Mei Chen",
        "mei.chen",
        "Support engineer",
        "IT",
        Some("sam.ortiz"),
    ),
    (
        "Felix Brandt",
        "felix.brandt",
        "Support engineer",
        "IT",
        Some("sam.ortiz"),
    ),
    (
        "Rebecca Adeyemi",
        "rebecca.adeyemi",
        "Finance manager",
        "Finance",
        Some("dana.whitfield"),
    ),
    (
        "Luca Moretti",
        "luca.moretti",
        "Accountant",
        "Finance",
        Some("rebecca.adeyemi"),
    ),
    (
        "Hannah Fox",
        "hannah.fox",
        "Operations manager",
        "Operations",
        Some("dana.whitfield"),
    ),
    (
        "Jonas Berg",
        "jonas.berg",
        "Dispatcher",
        "Operations",
        Some("hannah.fox"),
    ),
    (
        "Aisha Rahman",
        "aisha.rahman",
        "Dispatcher",
        "Operations",
        Some("hannah.fox"),
    ),
    (
        "Omar Haddad",
        "omar.haddad",
        "Sales lead",
        "Sales",
        Some("dana.whitfield"),
    ),
    (
        "Grace Kim",
        "grace.kim",
        "Account manager",
        "Sales",
        Some("omar.haddad"),
    ),
];

fn email(login: &str) -> String {
    format!("{login}@{DOMAIN}")
}

fn rtype(slug: &str, name: &str, traits: &[&str]) -> Observation {
    Observation::ResourceType(ObservedResourceType {
        slug: slug.into(),
        name: name.into(),
        traits: traits.iter().map(|t| t.to_string()).collect(),
        description: None,
    })
}

fn user(login: &str, name: &str, attrs: Value) -> Observation {
    let email = email(login);
    Observation::Resource(ObservedResource {
        r#ref: ResourceRef::new("user", login),
        display_name: name.into(),
        parent: None,
        attrs,
        user: Some(ObservedUser {
            login: Some(email.clone()),
            primary_email: Some(email.clone()),
            emails: vec![email],
            status: Some("enabled".into()),
            account_type: Some("human".into()),
            ..Default::default()
        }),
    })
}

fn resource(kind: &str, id: &str, name: &str, attrs: Value) -> Observation {
    Observation::Resource(ObservedResource {
        r#ref: ResourceRef::new(kind, id),
        display_name: name.into(),
        parent: None,
        attrs,
        user: None,
    })
}

fn entitlement(
    kind: &str,
    id: &str,
    slug: &str,
    name: &str,
    purpose: EntitlementPurpose,
) -> Observation {
    Observation::Entitlement(ObservedEntitlement {
        resource: ResourceRef::new(kind, id),
        external_id: format!("{id}:{slug}"),
        slug: slug.into(),
        display_name: name.into(),
        description: None,
        purpose,
        attrs: json!({}),
    })
}

fn grant(kind: &str, id: &str, slug: &str, principal_kind: &str, principal: &str) -> Observation {
    Observation::Grant(ObservedGrant {
        external_id: format!("{id}:{slug}:{principal}"),
        entitlement: EntitlementRef {
            resource: ResourceRef::new(kind, id),
            external_id: format!("{id}:{slug}"),
            slug: slug.into(),
        },
        principal: ResourceRef::new(principal_kind, principal),
        expands_via: vec![],
        attrs: json!({}),
    })
}

/// The directory: every person with their profile, the groups, and who
/// is in them. Priya has an admin twin.
fn directory() -> Vec<Observation> {
    let mut out = vec![
        rtype("user", "User", &["user"]),
        rtype("group", "Group", &["group"]),
    ];
    for (name, login, title, department, manager) in PEOPLE {
        let mut profile = json!({ "job_title": title, "department": department });
        if let Some(m) = manager {
            profile["manager_email"] = json!(email(m));
        }
        out.push(user(login, name, json!({ "profile": profile })));
    }
    // The platform engineer's privileged twin.
    let twin = "priya.nair+admin";
    out.push(user(twin, "Priya Nair (admin)", json!({})));
    type Group<'a> = (&'a str, &'a str, &'a [&'a str]);
    let groups: &[Group<'_>] = &[
        ("everyone", "Everyone", &[]),
        (
            "it",
            "IT",
            &[
                "sam.ortiz",
                "priya.nair",
                "tomas.lindqvist",
                "mei.chen",
                "felix.brandt",
                twin,
            ],
        ),
        ("finance", "Finance", &["rebecca.adeyemi", "luca.moretti"]),
        (
            "operations",
            "Operations",
            &["hannah.fox", "jonas.berg", "aisha.rahman"],
        ),
        ("sales", "Sales", &["omar.haddad", "grace.kim"]),
        (
            "vpn-users",
            "VPN users",
            &[
                "sam.ortiz",
                "priya.nair",
                "tomas.lindqvist",
                "mei.chen",
                "felix.brandt",
                "hannah.fox",
                "jonas.berg",
                "grace.kim",
            ],
        ),
    ];
    for (id, name, members) in groups {
        out.push(resource("group", id, name, json!({})));
        out.push(entitlement(
            "group",
            id,
            "member",
            "Member",
            EntitlementPurpose::Assignment,
        ));
        let all: Vec<&str> = if members.is_empty() {
            PEOPLE.iter().map(|p| p.1).collect()
        } else {
            members.to_vec()
        };
        for m in all {
            out.push(grant("group", id, "member", "user", m));
        }
    }
    out
}

fn github() -> Vec<Observation> {
    let mut out = vec![
        rtype("user", "User", &["user"]),
        rtype("org", "Organisation", &["app"]),
        rtype("repository", "Repository", &[]),
    ];
    for login in [
        "dana.whitfield",
        "sam.ortiz",
        "priya.nair",
        "tomas.lindqvist",
        "mei.chen",
        "felix.brandt",
        "hannah.fox",
        "jonas.berg",
        "grace.kim",
    ] {
        let name = PEOPLE
            .iter()
            .find(|p| p.1 == login)
            .map(|p| p.0)
            .unwrap_or(login);
        out.push(user(login, name, json!({})));
    }
    out.push(resource("org", "marlow", "marlow", json!({})));
    out.push(entitlement(
        "org",
        "marlow",
        "owner",
        "Owner",
        EntitlementPurpose::Ownership,
    ));
    out.push(entitlement(
        "org",
        "marlow",
        "member",
        "Member",
        EntitlementPurpose::Assignment,
    ));
    for owner in ["sam.ortiz", "priya.nair"] {
        out.push(grant("org", "marlow", "owner", "user", owner));
    }
    for member in [
        "dana.whitfield",
        "tomas.lindqvist",
        "mei.chen",
        "felix.brandt",
        "hannah.fox",
        "jonas.berg",
        "grace.kim",
    ] {
        out.push(grant("org", "marlow", "member", "user", member));
    }
    type Repo = (
        &'static str,
        &'static str,
        &'static [(&'static str, &'static str)],
    );
    let repos: &[Repo] = &[
        (
            "platform",
            "platform",
            &[
                ("admin", "priya.nair"),
                ("write", "tomas.lindqvist"),
                ("write", "felix.brandt"),
                ("read", "mei.chen"),
            ],
        ),
        (
            "dispatch-app",
            "dispatch-app",
            &[
                ("admin", "priya.nair"),
                ("write", "tomas.lindqvist"),
                ("write", "jonas.berg"),
                ("read", "hannah.fox"),
            ],
        ),
        (
            "billing-ledger",
            "billing-ledger",
            &[("admin", "sam.ortiz"), ("read", "grace.kim")],
        ),
    ];
    for (id, name, grants) in repos {
        out.push(resource("repository", id, name, json!({})));
        for (slug, label) in [("admin", "Admin"), ("write", "Write"), ("read", "Read")] {
            out.push(entitlement(
                "repository",
                id,
                slug,
                label,
                EntitlementPurpose::Permission,
            ));
        }
        for (slug, who) in *grants {
            out.push(grant("repository", id, slug, "user", who));
        }
    }
    out
}

fn aws() -> Vec<Observation> {
    let mut out = vec![
        rtype("user", "User", &["user"]),
        rtype("account", "AWS account", &["app"]),
    ];
    for login in ["sam.ortiz", "priya.nair", "tomas.lindqvist", "felix.brandt"] {
        let name = PEOPLE
            .iter()
            .find(|p| p.1 == login)
            .map(|p| p.0)
            .unwrap_or(login);
        out.push(user(login, name, json!({})));
    }
    for (id, name) in [("prod", "Production"), ("dev", "Development")] {
        out.push(resource("account", id, name, json!({})));
        out.push(entitlement(
            "account",
            id,
            "AdministratorAccess",
            "AdministratorAccess",
            EntitlementPurpose::Permission,
        ));
        out.push(entitlement(
            "account",
            id,
            "ReadOnlyAccess",
            "ReadOnlyAccess",
            EntitlementPurpose::Permission,
        ));
    }
    for (id, slug, who) in [
        ("prod", "AdministratorAccess", "sam.ortiz"),
        ("prod", "AdministratorAccess", "priya.nair"),
        ("prod", "ReadOnlyAccess", "tomas.lindqvist"),
        ("dev", "AdministratorAccess", "priya.nair"),
        ("dev", "AdministratorAccess", "tomas.lindqvist"),
        ("dev", "ReadOnlyAccess", "felix.brandt"),
    ] {
        out.push(grant("account", id, slug, "user", who));
    }
    out
}

/// A network control: who may reach what. The knoc type carries the
/// `network` trait, so its backings are on the connect layer.
fn knocknoc() -> Vec<Observation> {
    let mut out = vec![
        rtype("user", "User", &["user"]),
        rtype("knoc", "Knoc", &["app", "network"]),
    ];
    for login in [
        "sam.ortiz",
        "priya.nair",
        "tomas.lindqvist",
        "mei.chen",
        "felix.brandt",
        "hannah.fox",
        "jonas.berg",
        "grace.kim",
        "dana.whitfield",
    ] {
        let name = PEOPLE
            .iter()
            .find(|p| p.1 == login)
            .map(|p| p.0)
            .unwrap_or(login);
        out.push(user(login, name, json!({})));
    }
    out.push(resource(
        "knoc",
        "prod-bastion",
        "Production bastion",
        json!({
            "network": true, "url": "https://knoc.marlow.example/prod-bastion",
            "targets": [{"host": "bastion.prod.marlow.example", "ports": "22"}]
        }),
    ));
    out.push(resource(
        "knoc",
        "office",
        "Office network",
        json!({
            "network": true, "targets": [{"network": "10.20.0.0/16"}]
        }),
    ));
    for id in ["prod-bastion", "office"] {
        out.push(entitlement(
            "knoc",
            id,
            "access",
            "Access",
            EntitlementPurpose::Assignment,
        ));
    }
    for who in ["sam.ortiz", "priya.nair", "tomas.lindqvist"] {
        out.push(grant("knoc", "prod-bastion", "access", "user", who));
    }
    for who in [
        "sam.ortiz",
        "priya.nair",
        "tomas.lindqvist",
        "mei.chen",
        "felix.brandt",
        "hannah.fox",
        "jonas.berg",
        "grace.kim",
        "dana.whitfield",
    ] {
        out.push(grant("knoc", "office", "access", "user", who));
    }
    out
}

/// Slack: everyone, plus a contractor nobody in the directory matches.
fn slack() -> Vec<Observation> {
    let mut out = vec![rtype("user", "User", &["user"])];
    for (name, login, ..) in PEOPLE {
        out.push(user(login, name, json!({})));
    }
    out.push(Observation::Resource(ObservedResource {
        r#ref: ResourceRef::new("user", "contractor-ines"),
        display_name: "Inés Castro (guest)".into(),
        parent: None,
        attrs: json!({ "guest": true }),
        user: Some(ObservedUser {
            login: Some("ines@castrodesign.example".into()),
            primary_email: Some("ines@castrodesign.example".into()),
            emails: vec!["ines@castrodesign.example".into()],
            status: Some("enabled".into()),
            account_type: Some("human".into()),
            ..Default::default()
        }),
    }));
    out
}

async fn person(pool: &sqlx::PgPool, login: &str) -> Uuid {
    sqlx::query_scalar("select id from identity where lower(primary_email) = $1 and upper_inf(validity) and merged_into is null")
        .bind(email(login))
        .fetch_one(pool)
        .await
        .unwrap_or_else(|e| panic!("no person for {login}: {e}"))
}

async fn entitlement_id(pool: &sqlx::PgPool, system: Uuid, external_id: &str) -> Uuid {
    sqlx::query_scalar(
        "select e.id from entitlement e join resource r on r.id = e.resource_id
          where r.system_id = $1 and e.external_id = $2 and upper_inf(e.validity)",
    )
    .bind(system)
    .bind(external_id)
    .fetch_one(pool)
    .await
    .unwrap_or_else(|e| panic!("no entitlement {external_id}: {e}"))
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let url = std::env::var("DATABASE_URL").expect("DATABASE_URL");
    let pool = whomay_db::connect(&url).await?;
    whomay_db::migrate(&pool).await?;
    let org_id = whomay_db::queries::default_org_id(&pool).await?;
    let taken: bool = sqlx::query_scalar(
        "select exists (select 1 from system where org_id = $1 and slug = 'directory')",
    )
    .bind(org_id)
    .fetch_one(&pool)
    .await?;
    if taken {
        anyhow::bail!("this database already holds the sample tenant");
    }
    let admin = sqlx::query("select id, username, identity_id from app_user where role = 'admin' order by created_at limit 1")
        .fetch_optional(&pool)
        .await?
        .ok_or_else(|| anyhow::anyhow!("create the first admin in the console first"))?;
    let admin_id: Uuid = admin.get("id");
    let admin_name: String = admin.get("username");

    let sys = |slug: &str, name: &str, source: bool, config: Value| {
        let pool = pool.clone();
        let (slug, name) = (slug.to_string(), name.to_string());
        async move {
            whomay_db::queries::upsert_system(
                &pool,
                org_id,
                &SystemInput {
                    slug,
                    name,
                    connector: None,
                    config,
                    identity_source: source,
                    provisioning: false,
                    sync_interval_secs: None,
                },
            )
            .await
        }
    };
    let directory_sys = sys("directory", "Marlow Directory", true, json!({})).await?;
    let github_sys = sys("github", "GitHub", false, json!({})).await?;
    let aws_sys = sys("aws", "AWS", false, json!({})).await?;
    let knocknoc_sys = sys("knocknoc", "Knocknoc", false, json!({})).await?;
    let slack_sys = sys("slack", "Slack", false, json!({})).await?;

    for (system, obs) in [
        (&directory_sys, directory()),
        (&github_sys, github()),
        (&aws_sys, aws()),
        (&knocknoc_sys, knocknoc()),
        (&slack_sys, slack()),
    ] {
        let report = whomay_sync::ingest::ingest(&pool, system.id, &obs).await?;
        println!(
            "{}: {} resources, {} grants",
            system.name, report.resources, report.grants
        );
        whomay_sync::people::correlate(&pool, org_id).await?;
    }
    owners::derive_from_grants(&pool, org_id).await?;

    let sam = person(&pool, "sam.ortiz").await;
    let priya = person(&pool, "priya.nair").await;
    let tomas = person(&pool, "tomas.lindqvist").await;
    let felix = person(&pool, "felix.brandt").await;
    let rebecca = person(&pool, "rebecca.adeyemi").await;
    let luca = person(&pool, "luca.moretti").await;
    let hannah = person(&pool, "hannah.fox").await;
    let jonas = person(&pool, "jonas.berg").await;
    let aisha = person(&pool, "aisha.rahman").await;
    let dana = person(&pool, "dana.whitfield").await;
    let grace = person(&pool, "grace.kim").await;

    // The admin is the head of IT.
    sqlx::query("update app_user set identity_id = $2 where id = $1")
        .bind(admin_id)
        .bind(sam)
        .execute(&pool)
        .await?;

    // Owners.
    for (subject, id, who) in [
        (OwnerSubject::System, directory_sys.id, sam),
        (OwnerSubject::System, knocknoc_sys.id, sam),
        (OwnerSubject::System, aws_sys.id, priya),
        (OwnerSubject::System, github_sys.id, priya),
        (OwnerSubject::System, slack_sys.id, hannah),
    ] {
        owners::add_owner(&pool, subject, id, who, OwnerSource::Manual).await?;
    }

    // Apps.
    let actor = admin_name.as_str();
    let app = |name: &str, description: &str, instructions: &str| {
        let pool = pool.clone();
        let input = AppInput {
            name: name.into(),
            description: description.into(),
            instructions: instructions.into(),
        };
        async move { whomay_db::apps::create(&pool, org_id, &input, "sample").await }
    };
    let github_app = app(
        "GitHub",
        "Source code and reviews for everything we ship.",
        "",
    )
    .await?;
    let production = app(
        "Production",
        "The AWS production account and the bastion that reaches it.",
        "",
    )
    .await?;
    let office = app(
        "Office network",
        "The office LAN and Wi-Fi, through Knocknoc.",
        "",
    )
    .await?;
    let slack_app = app("Slack", "Company chat.", "").await?;
    let payroll = app(
        "Payroll portal",
        "The payroll provider's web portal. No connector: logins are made and removed by hand.",
        "Create the login under Settings, Users in the portal and send the welcome mail. On a last day, delete the login the same day.",
    )
    .await?;
    let backing =
        |app: Uuid, kind: BackingKind, source: &str, resource: Option<&str>, ent: Option<&str>| {
            let pool = pool.clone();
            let input = BackingInput {
                kind,
                source: source.into(),
                resource_external_id: resource.map(String::from),
                entitlement_external_id: ent.map(String::from),
            };
            async move {
                whomay_db::apps::add_backing(&pool, org_id, app, &input, "sample")
                    .await
                    .map(|r| r.map_err(|e| anyhow::anyhow!("{e:?}")))
            }
        };
    backing(
        github_app.id,
        BackingKind::Resource,
        "github",
        Some("marlow"),
        None,
    )
    .await??;
    backing(
        production.id,
        BackingKind::Resource,
        "aws",
        Some("prod"),
        None,
    )
    .await??;
    backing(
        production.id,
        BackingKind::Resource,
        "knocknoc",
        Some("prod-bastion"),
        None,
    )
    .await??;
    backing(
        office.id,
        BackingKind::Resource,
        "knocknoc",
        Some("office"),
        None,
    )
    .await??;
    backing(slack_app.id, BackingKind::Source, "slack", None, None).await??;
    for (app, who) in [
        (github_app.id, priya),
        (production.id, priya),
        (office.id, sam),
        (slack_app.id, hannah),
        (payroll.id, rebecca),
    ] {
        owners::add_owner(&pool, OwnerSubject::App, app, who, OwnerSource::Manual).await?;
    }
    // Who holds the manual app, as earlier cases would have recorded.
    for who in [dana, rebecca, luca, hannah, felix] {
        sqlx::query("insert into app_holding (org_id, app_id, identity_id) values ($1, $2, $3)")
            .bind(org_id)
            .bind(payroll.id)
            .bind(who)
            .execute(&pool)
            .await?;
    }

    let opener = Opener {
        user_id: admin_id,
        username: actor,
        identity_id: Some(sam),
    };
    let today = OffsetDateTime::now_utc().date();
    let blank = NewCase {
        kind: CaseKind::Leaver,
        identity_id: None,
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

    // Felix is leaving.
    whomay_db::cases::open(
        &pool,
        org_id,
        NewCase {
            kind: CaseKind::Leaver,
            identity_id: Some(felix),
            effective_at: Some(today + Duration::days(9)),
            note: Some("Contract ends; handing over to Mei"),
            manual_apps: &[payroll.id],
            ..blank.clone()
        },
        opener,
    )
    .await?;

    // Noor is joining support, set up like Tomas.
    let proposal = whomay_db::cases::proposal(&pool, org_id, tomas).await?;
    let items: Vec<ProposedInput> = proposal
        .iter()
        .map(|p| ProposedInput {
            target: p.target,
            kind: None,
            entitlement_id: p.entitlement.as_ref().map(|e| e.id),
            system_id: p.system_id,
            app_id: p.app_id,
            grant_id: None,
            account_id: None,
        })
        .collect();
    let noor_email = email("noor.siddiqui");
    whomay_db::cases::open(
        &pool,
        org_id,
        NewCase {
            kind: CaseKind::Joiner,
            new_person: Some(NewPerson {
                display_name: "Noor Siddiqui",
                email: &noor_email,
                manager_id: Some(sam),
            }),
            effective_at: Some(today + Duration::days(12)),
            note: Some("Support engineer, joining the platform team"),
            template_identity_id: Some(tomas),
            items: &items,
            manager_approved: true,
            ..blank.clone()
        },
        opener,
    )
    .await?;

    // Jonas is going on leave.
    whomay_db::cases::open(
        &pool,
        org_id,
        NewCase {
            kind: CaseKind::Suspender,
            identity_id: Some(jonas),
            effective_at: Some(today + Duration::days(3)),
            until: Some(today + Duration::days(45)),
            note: Some("Parental leave"),
            ..blank.clone()
        },
        opener,
    )
    .await?;

    // Grace moves into dispatch, set up like Aisha.
    let target = whomay_db::cases::proposal(&pool, org_id, aisha).await?;
    let diff = whomay_db::cases::diff(&pool, org_id, grace, target).await?;
    let items: Vec<ProposedInput> = diff
        .iter()
        .filter(|p| p.change != Some(whomay_db::cases::Change::Keep))
        .map(|p| ProposedInput {
            target: p.target,
            kind: Some(if p.change == Some(whomay_db::cases::Change::Remove) {
                whomay_db::cases::ItemKind::Remove
            } else {
                whomay_db::cases::ItemKind::Add
            }),
            entitlement_id: p.entitlement.as_ref().map(|e| e.id),
            system_id: p.system_id,
            app_id: p.app_id,
            grant_id: p.grant_id,
            account_id: p.account_id,
        })
        .collect();
    whomay_db::cases::open(
        &pool,
        org_id,
        NewCase {
            kind: CaseKind::Mover,
            identity_id: Some(grace),
            effective_at: Some(today + Duration::days(14)),
            note: Some("Moving from sales to dispatch"),
            template_identity_id: Some(aisha),
            items: &items,
            manager_approved: true,
            ..blank.clone()
        },
        opener,
    )
    .await?;

    // A review of who holds what, and a request waiting on its owner.
    whomay_db::reviews::create_campaign(
        &pool,
        org_id,
        "Quarterly review: who holds what",
        ReviewKind::Owner,
        None,
        false,
        Some(OffsetDateTime::now_utc() + Duration::days(14)),
        admin_id,
    )
    .await?;
    let member = entitlement_id(&pool, github_sys.id, "marlow:member").await;
    whomay_db::requests::create(
        &pool,
        org_id,
        luca,
        None,
        member,
        "Needs to read the billing-ledger repository for the year-end audit",
        admin_id,
        Some(sam),
    )
    .await?;

    println!(
        "sample tenant in place: {} people, head of IT is {}",
        PEOPLE.len(),
        actor
    );
    Ok(())
}
