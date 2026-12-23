//! Correlation: turning accounts into people.
//!
//! A system marked as an identity source (the HR system or the primary
//! directory) creates and maintains identities from its accounts: one
//! person per human account, named and emailed as the source says, active
//! while the source account is enabled. Accounts in every other system are
//! matched to those people by email. An account nobody matches is an
//! orphan; a person whose source account has gone is a leaver, and any
//! account they still hold elsewhere is what offboarding missed.
//!
//! A link made or broken by hand (`attrs.identity_link = "manual"`) is left
//! alone.
//!
//! The source's user profile (title, department, employee type and id,
//! location, manager) is read too. The manager is resolved to a person,
//! first by the source's own id for them, then by email, and recorded as a
//! reporting line unless someone set one by hand.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{PgPool, Row};
use uuid::Uuid;
use whomay_db::org::{self, LineSource, Profile};

use crate::classify;

#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CorrelationReport {
    pub people_created: usize,
    pub people_updated: usize,
    pub accounts_linked: usize,
    pub leavers: usize,
    /// Reporting lines set or changed from the source.
    pub lines_changed: usize,
    /// People whose source names a manager whomay could not find.
    pub managers_unresolved: usize,
    /// Accounts whose classification the rule changed.
    pub accounts_classified: usize,
    /// People created from a privileged account and now folded into the
    /// person behind the regular one.
    pub people_folded: usize,
    /// Leaver cases opened for people who still hold something.
    pub leaver_cases_opened: usize,
    /// Accounts and grants newly listed in open leaver cases.
    pub leaver_items_added: usize,
    /// Leaver cases closed: nothing left, or the person is back.
    pub leaver_cases_closed: usize,
}

struct SourceAccount {
    id: Uuid,
    identity_id: Option<Uuid>,
    display_name: String,
    attrs: Value,
    /// Attributes of the user resource behind the account, where the
    /// connector puts the profile.
    resource_attrs: Value,
    /// `regular`, `privileged`, `service` or unknown.
    classification: Option<String>,
}

/// How the source names a person's manager.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct ManagerHint {
    /// The source's own identifier for the manager.
    external_id: Option<String>,
    email: Option<String>,
}

fn first_str<'a>(obj: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter()
        .find_map(|k| obj.get(k).and_then(Value::as_str))
        .map(str::trim)
        .filter(|v| !v.is_empty())
}

/// Profile attributes and the manager hint from a user's attributes.
/// Connectors differ in their key names; the common spellings are read.
fn profile_of(attrs: &Value) -> (Profile, ManagerHint) {
    let empty = Value::Null;
    let p = attrs.get("profile").unwrap_or(&empty);
    let text = |keys: &[&str]| {
        first_str(p, keys)
            .or_else(|| first_str(attrs, keys))
            .map(String::from)
    };
    let profile = Profile {
        title: text(&["job_title", "jobTitle", "title"]),
        department: text(&["department"]),
        employee_type: text(&["employee_type", "employeeType", "user_type", "userType"]),
        employee_id: text(&[
            "employee_id",
            "employeeId",
            "employee_number",
            "employeeNumber",
        ]),
        location: text(&["location", "office", "officeLocation", "office_location"]),
        starts_at: text(&[
            "starts_at",
            "start_date",
            "startDate",
            "employee_hire_date",
            "employeeHireDate",
            "hire_date",
            "hireDate",
        ])
        .and_then(|d| whomay_db::org::parse_date(&d))
        .map(|d| d.to_string()),
    };
    let email = text(&["manager", "manager_email", "managerEmail"])
        .filter(|m| m.contains('@'))
        .map(|m| m.to_ascii_lowercase());
    let external_id = text(&["manager_id", "managerId"]);
    (profile, ManagerHint { external_id, email })
}

fn email_of(attrs: &Value) -> Option<String> {
    let email = attrs
        .get("primary_email")
        .and_then(Value::as_str)
        .or_else(|| {
            attrs
                .get("login")
                .and_then(Value::as_str)
                .filter(|l| l.contains('@'))
        })?;
    let email = email.trim().to_ascii_lowercase();
    (!email.is_empty()).then_some(email)
}

fn is_manual(attrs: &Value) -> bool {
    attrs.get("identity_link").and_then(Value::as_str) == Some("manual")
}

fn is_human(attrs: &Value) -> bool {
    !matches!(
        attrs.get("account_type").and_then(Value::as_str),
        Some("service") | Some("system")
    )
}

fn status_of(attrs: &Value) -> &'static str {
    match attrs.get("status").and_then(Value::as_str) {
        Some("disabled") | Some("suspended") | Some("pending") => "suspended",
        Some("deleted") => "deprovisioned",
        _ => "active",
    }
}

pub async fn correlate(pool: &PgPool, org_id: Uuid) -> sqlx::Result<CorrelationReport> {
    let mut report = CorrelationReport {
        accounts_classified: classify_accounts(pool, org_id).await?,
        ..Default::default()
    };

    // (person, system, hint): resolved after every person exists.
    let mut lines: Vec<(Uuid, Uuid, ManagerHint)> = Vec::new();

    for system in whomay_db::queries::identity_source_systems(pool, org_id).await? {
        // Placeholder resources (named by a grant, never listed) are not
        // people; they stay accounts until the source lists them.
        let rows = sqlx::query(
            "select a.id, a.identity_id, a.display_name, a.attrs, a.classification,
                    coalesce(r.attrs, '{}'::jsonb) as resource_attrs
               from account a
               left join resource r on r.id = a.resource_id
              where a.system_id = $1 and upper_inf(a.validity)
                and coalesce(r.attrs->>'stub', 'false') <> 'true'
              order by (a.classification = 'privileged'), a.display_name",
        )
        .bind(system.id)
        .fetch_all(pool)
        .await?;
        for row in rows {
            let account = SourceAccount {
                id: row.get("id"),
                identity_id: row.get("identity_id"),
                display_name: row.get("display_name"),
                attrs: row.get("attrs"),
                resource_attrs: row.get("resource_attrs"),
                classification: row.get("classification"),
            };
            if !is_human(&account.attrs) || account.classification.as_deref() == Some("service") {
                continue;
            }
            // A privileged account is the alter ego of the person behind
            // the regular one, never a person of its own.
            if account.classification.as_deref() == Some("privileged") {
                privileged_account(pool, org_id, &account, &mut report).await?;
                continue;
            }
            let identity_id = if is_manual(&account.attrs) {
                // Linked by hand: keep the link, still read the profile
                // when this is the person's source account.
                match account.identity_id {
                    Some(id) if is_source_account(pool, id, account.id).await? => id,
                    _ => continue,
                }
            } else {
                source_account(pool, org_id, system.id, &account, &mut report).await?
            };
            let (profile, hint) = profile_of(&account.resource_attrs);
            if org::update_profile(pool, identity_id, &profile).await? {
                report.people_updated += 1;
            }
            lines.push((identity_id, system.id, hint));
        }
    }

    for (identity_id, system_id, hint) in lines {
        let manager = resolve_manager(pool, org_id, system_id, identity_id, &hint).await?;
        if manager.is_none() && (hint.external_id.is_some() || hint.email.is_some()) {
            report.managers_unresolved += 1;
        }
        match org::set_manager(pool, identity_id, manager, LineSource::Source).await {
            Ok(true) => report.lines_changed += 1,
            Ok(false) => {}
            // A loop in the source's data: leave the line as it was.
            Err(sqlx::Error::Protocol(why)) => {
                tracing::warn!(%identity_id, %why, "reporting line from source rejected");
                report.managers_unresolved += 1;
            }
            Err(e) => return Err(e),
        }
    }

    // Accounts anywhere that nobody claims yet: match by email, and for a
    // privileged account by the email without its tag.
    let rows = sqlx::query(
        "select a.id, a.attrs, a.classification from account a join system s on s.id = a.system_id
          where s.org_id = $1 and a.identity_id is null and upper_inf(a.validity)",
    )
    .bind(org_id)
    .fetch_all(pool)
    .await?;
    for row in rows {
        let attrs: Value = row.get("attrs");
        if is_manual(&attrs) {
            continue;
        }
        let Some(email) = email_of(&attrs) else {
            continue;
        };
        let privileged =
            row.get::<Option<String>, _>("classification").as_deref() == Some("privileged");
        let base = if privileged {
            classify::base_email(&email)
        } else {
            None
        };
        let found: Option<Uuid> = sqlx::query_scalar(
            "select id from identity where org_id = $1 and upper_inf(validity)
                and (lower(primary_email) = $2 or ($3::text is not null and lower(primary_email) = $3))
              order by (lower(primary_email) = $2) desc, (status = 'active') desc limit 1",
        )
        .bind(org_id)
        .bind(&email)
        .bind(&base)
        .fetch_optional(pool)
        .await?;
        if let Some(identity_id) = found {
            sqlx::query("update account set identity_id = $2, recorded_at = now() where id = $1")
                .bind(row.get::<Uuid, _>("id"))
                .bind(identity_id)
                .execute(pool)
                .await?;
            report.accounts_linked += 1;
        }
    }

    // Leavers: the source account is gone.
    report.leavers = sqlx::query(
        "update identity i set status = 'deprovisioned', recorded_at = now()
          where i.org_id = $1 and upper_inf(i.validity) and i.status <> 'deprovisioned'
            and i.source_account_id is not null
            and not exists (select 1 from account a where a.id = i.source_account_id and upper_inf(a.validity))",
    )
    .bind(org_id)
    .execute(pool)
    .await?
    .rows_affected() as usize;

    // What leavers still hold becomes work to do.
    let leavers = whomay_db::cases::reconcile(pool, org_id).await?;
    report.leaver_cases_opened = leavers.cases_opened;
    report.leaver_items_added = leavers.items_added;
    report.leaver_cases_closed = leavers.cases_closed;

    Ok(report)
}

/// Applies each system's privileged pattern to its current accounts.
/// Returns how many classifications changed.
async fn classify_accounts(pool: &PgPool, org_id: Uuid) -> sqlx::Result<usize> {
    let mut changed = 0;
    let systems = sqlx::query("select id, slug, config from system where org_id = $1")
        .bind(org_id)
        .fetch_all(pool)
        .await?;
    for system in systems {
        let system_id: Uuid = system.get("id");
        let pattern = match classify::pattern_for(&system.get::<Value, _>("config")) {
            Ok(p) => p,
            Err(error) => {
                tracing::warn!(system = %system.get::<String, _>("slug"), %error, "privileged pattern does not compile; using the default");
                classify::pattern_for(&Value::Null).expect("default pattern compiles")
            }
        };
        let rows = sqlx::query(
            "select id, display_name, attrs, classification from account
              where system_id = $1 and upper_inf(validity) and classification_source is distinct from 'manual'",
        )
        .bind(system_id)
        .fetch_all(pool)
        .await?;
        for row in rows {
            let class = classify::classify(
                &pattern,
                &row.get::<String, _>("display_name"),
                &row.get::<Value, _>("attrs"),
            );
            if row.get::<Option<String>, _>("classification").as_deref() != Some(class) {
                sqlx::query(
                    "update account set classification = $2, classification_source = 'rule', recorded_at = now() where id = $1",
                )
                .bind(row.get::<Uuid, _>("id"))
                .bind(class)
                .execute(pool)
                .await?;
                changed += 1;
            }
        }
    }
    Ok(changed)
}

/// Links a privileged account to the person behind its regular twin. A
/// person created from the privileged account earlier is folded into
/// that one. Without a twin the account stays as it is: linked by hand,
/// or an orphan for someone to place.
async fn privileged_account(
    pool: &PgPool,
    org_id: Uuid,
    account: &SourceAccount,
    report: &mut CorrelationReport,
) -> sqlx::Result<()> {
    let Some(base) = email_of(&account.attrs).and_then(|e| classify::base_email(&e)) else {
        return Ok(());
    };
    let twin: Option<Uuid> = sqlx::query_scalar(
        "select id from identity where org_id = $1 and lower(primary_email) = $2 and upper_inf(validity)
          order by (status = 'active') desc limit 1",
    )
    .bind(org_id)
    .bind(&base)
    .fetch_optional(pool)
    .await?;
    let Some(twin) = twin else {
        return Ok(());
    };
    match account.identity_id {
        Some(current) if current == twin => Ok(()),
        Some(_) if is_manual(&account.attrs) => Ok(()),
        Some(current) => {
            if is_source_account(pool, current, account.id).await? {
                // The person exists only because of this account.
                if org::merge_people(pool, current, twin).await? {
                    report.people_folded += 1;
                }
            } else {
                link_account(pool, account.id, twin).await?;
                report.accounts_linked += 1;
            }
            Ok(())
        }
        None => {
            link_account(pool, account.id, twin).await?;
            report.accounts_linked += 1;
            Ok(())
        }
    }
}

async fn link_account(pool: &PgPool, account_id: Uuid, identity_id: Uuid) -> sqlx::Result<()> {
    sqlx::query("update account set identity_id = $2, recorded_at = now() where id = $1")
        .bind(account_id)
        .bind(identity_id)
        .execute(pool)
        .await?;
    Ok(())
}

async fn is_source_account(
    pool: &PgPool,
    identity_id: Uuid,
    account_id: Uuid,
) -> sqlx::Result<bool> {
    sqlx::query_scalar("select source_account_id = $2 from identity where id = $1")
        .bind(identity_id)
        .bind(account_id)
        .fetch_optional(pool)
        .await
        .map(|r: Option<Option<bool>>| r.flatten().unwrap_or(false))
}

/// The person a manager hint points at: the holder of the account with
/// that external id in the same system, else the person with that email
/// (or an account with it anywhere). Never the person themselves.
async fn resolve_manager(
    pool: &PgPool,
    org_id: Uuid,
    system_id: Uuid,
    identity_id: Uuid,
    hint: &ManagerHint,
) -> sqlx::Result<Option<Uuid>> {
    if let Some(ext) = &hint.external_id {
        let found: Option<Uuid> = sqlx::query_scalar(
            "select a.identity_id from account a
              where a.system_id = $1 and a.external_id = $2 and upper_inf(a.validity)
                and a.identity_id is not null limit 1",
        )
        .bind(system_id)
        .bind(ext)
        .fetch_optional(pool)
        .await?
        .flatten();
        if let Some(id) = found.filter(|id| *id != identity_id) {
            return Ok(Some(id));
        }
    }
    if let Some(email) = &hint.email {
        let found: Option<Uuid> = sqlx::query_scalar(
            "select id from identity where org_id = $1 and lower(primary_email) = $2
                and upper_inf(validity) and id <> $3
              order by (status = 'active') desc limit 1",
        )
        .bind(org_id)
        .bind(email)
        .bind(identity_id)
        .fetch_optional(pool)
        .await?;
        if found.is_some() {
            return Ok(found);
        }
        let found: Option<Uuid> = sqlx::query_scalar(
            "select a.identity_id from account a join system s on s.id = a.system_id
              where s.org_id = $1 and upper_inf(a.validity) and a.identity_id is not null
                and a.identity_id <> $3
                and (lower(a.attrs->>'primary_email') = $2 or lower(a.attrs->>'login') = $2)
              limit 1",
        )
        .bind(org_id)
        .bind(email)
        .bind(identity_id)
        .fetch_optional(pool)
        .await?
        .flatten();
        return Ok(found);
    }
    Ok(None)
}

async fn source_account(
    pool: &PgPool,
    org_id: Uuid,
    system_id: Uuid,
    account: &SourceAccount,
    report: &mut CorrelationReport,
) -> sqlx::Result<Uuid> {
    let email = email_of(&account.attrs);
    let status = status_of(&account.attrs);

    // The identity this account already feeds, or one with the same email
    // (a rejoiner, or a person first seen elsewhere).
    let existing: Option<Uuid> = sqlx::query_scalar(
        "select id from identity where org_id = $1 and upper_inf(validity)
            and (source_account_id = $2 or ($3::text is not null and lower(primary_email) = $3
                 and (source_account_id is null
                      or not exists (select 1 from account a where a.id = source_account_id and upper_inf(a.validity)))))
          order by (source_account_id = $2) desc limit 1",
    )
    .bind(org_id)
    .bind(account.id)
    .bind(&email)
    .fetch_optional(pool)
    .await?;

    let identity_id = match existing {
        Some(id) => {
            let changed = sqlx::query(
                "update identity set display_name = $2, primary_email = coalesce($3, primary_email),
                        status = $4::identity_status, source_system_id = $5, source_account_id = $6,
                        recorded_at = now()
                  where id = $1 and (display_name <> $2 or primary_email is distinct from coalesce($3, primary_email)
                        or status <> $4::identity_status or source_account_id is distinct from $6)",
            )
            .bind(id)
            .bind(&account.display_name)
            .bind(&email)
            .bind(status)
            .bind(system_id)
            .bind(account.id)
            .execute(pool)
            .await?
            .rows_affected();
            if changed > 0 {
                report.people_updated += 1;
            }
            id
        }
        None => {
            report.people_created += 1;
            sqlx::query_scalar(
                "insert into identity (org_id, kind, status, display_name, primary_email, source_system_id, source_account_id)
                 values ($1, 'person', $2::identity_status, $3, $4, $5, $6) returning id",
            )
            .bind(org_id)
            .bind(status)
            .bind(&account.display_name)
            .bind(&email)
            .bind(system_id)
            .bind(account.id)
            .fetch_one(pool)
            .await?
        }
    };

    if account.identity_id != Some(identity_id) {
        sqlx::query("update account set identity_id = $2, recorded_at = now() where id = $1")
            .bind(account.id)
            .bind(identity_id)
            .execute(pool)
            .await?;
        report.accounts_linked += 1;
    }
    Ok(identity_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn email_login_and_type_rules() {
        assert_eq!(
            email_of(&json!({"primary_email": " A@B.com "})),
            Some("a@b.com".into())
        );
        assert_eq!(
            email_of(&json!({"login": "x@y.org"})),
            Some("x@y.org".into())
        );
        assert_eq!(email_of(&json!({"login": "xy"})), None);
        assert!(is_human(&json!({})));
        assert!(!is_human(&json!({"account_type": "service"})));
        assert!(is_manual(&json!({"identity_link": "manual"})));
        assert_eq!(status_of(&json!({"status": "disabled"})), "suspended");
        assert_eq!(status_of(&json!({})), "active");
    }

    #[test]
    fn profile_reads_common_keys_and_skips_blanks() {
        let (p, m) = profile_of(&json!({
            "status": "enabled",
            "profile": {
                "job_title": "", "department": "Ops", "employee_type": "contractor",
                "manager": "Boss@Example.com", "manager_id": "abc"
            }
        }));
        assert_eq!(p.title, None);
        assert_eq!(p.department.as_deref(), Some("Ops"));
        assert_eq!(p.employee_type.as_deref(), Some("contractor"));
        assert_eq!(m.email.as_deref(), Some("boss@example.com"));
        assert_eq!(m.external_id.as_deref(), Some("abc"));
        let (p, m) = profile_of(&json!({"jobTitle": "CTO", "managerId": "x"}));
        assert_eq!(p.title.as_deref(), Some("CTO"));
        assert_eq!(m.external_id.as_deref(), Some("x"));
        assert_eq!(m.email, None);
    }
}
