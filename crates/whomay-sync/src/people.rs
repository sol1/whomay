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

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{PgPool, Row};
use uuid::Uuid;

#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CorrelationReport {
    pub people_created: usize,
    pub people_updated: usize,
    pub accounts_linked: usize,
    pub leavers: usize,
}

struct SourceAccount {
    id: Uuid,
    identity_id: Option<Uuid>,
    display_name: String,
    attrs: Value,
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
    let mut report = CorrelationReport::default();

    for system in whomay_db::queries::identity_source_systems(pool, org_id).await? {
        // Placeholder resources (named by a grant, never listed) are not
        // people; they stay accounts until the source lists them.
        let rows = sqlx::query(
            "select a.id, a.identity_id, a.display_name, a.attrs from account a
              left join resource r on r.id = a.resource_id
              where a.system_id = $1 and upper_inf(a.validity)
                and coalesce(r.attrs->>'stub', 'false') <> 'true'
              order by a.display_name",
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
            };
            if !is_human(&account.attrs) || is_manual(&account.attrs) {
                continue;
            }
            source_account(pool, org_id, system.id, &account, &mut report).await?;
        }
    }

    // Accounts anywhere that nobody claims yet: match by email.
    let rows = sqlx::query(
        "select a.id, a.attrs from account a join system s on s.id = a.system_id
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
        let found: Option<Uuid> = sqlx::query_scalar(
            "select id from identity where org_id = $1 and lower(primary_email) = $2 and upper_inf(validity)
              order by (status = 'active') desc limit 1",
        )
        .bind(org_id)
        .bind(&email)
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

    Ok(report)
}

async fn source_account(
    pool: &PgPool,
    org_id: Uuid,
    system_id: Uuid,
    account: &SourceAccount,
    report: &mut CorrelationReport,
) -> sqlx::Result<()> {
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
    Ok(())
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
}
