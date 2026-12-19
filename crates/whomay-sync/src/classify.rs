//! Account classification: regular, privileged or service.
//!
//! Many organisations give a person two accounts, a regular one and a
//! privileged one, told apart by a naming convention such as a plus tag
//! (`jane@` and `jane+admin@`). Each system may carry a regular
//! expression, `config.privileged_pattern`, matched against the login,
//! email and display name; without one, a plus tag containing `admin`
//! counts. The connector's own account type marks service accounts, and an
//! enrichment that knows an account holds an administrative role marks it
//! privileged. A classification set by hand is left alone.

use regex::Regex;
use serde_json::Value;

/// The pattern used when a system sets none.
pub const DEFAULT_PRIVILEGED_PATTERN: &str = r"(?i)\+[^@\s]*admin[^@\s]*(@|$)";

pub fn pattern_for(config: &Value) -> Result<Regex, regex::Error> {
    let source = config
        .get("privileged_pattern")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .unwrap_or(DEFAULT_PRIVILEGED_PATTERN);
    Regex::new(source)
}

/// What the rule says about an account, from its attributes and name.
pub fn classify(pattern: &Regex, display_name: &str, attrs: &Value) -> &'static str {
    if matches!(
        attrs.get("account_type").and_then(Value::as_str),
        Some("service") | Some("system")
    ) {
        return "service";
    }
    // An enrichment that knows the account holds an administrative role
    // says so (JumpCloud's console administrators, for one).
    if attrs.get("privileged").and_then(Value::as_bool) == Some(true) {
        return "privileged";
    }
    let texts = [
        attrs.get("login").and_then(Value::as_str),
        attrs.get("primary_email").and_then(Value::as_str),
        Some(display_name),
    ];
    let emails = attrs
        .get("emails")
        .and_then(Value::as_array)
        .map(|v| v.iter().filter_map(Value::as_str).collect::<Vec<_>>())
        .unwrap_or_default();
    if texts
        .into_iter()
        .flatten()
        .chain(emails)
        .any(|t| pattern.is_match(t))
    {
        return "privileged";
    }
    "regular"
}

/// The email a privileged account's regular twin would have: the plus tag
/// removed. `None` when there is no tag.
pub fn base_email(email: &str) -> Option<String> {
    let (local, domain) = email.split_once('@')?;
    let (base, _tag) = local.split_once('+')?;
    (!base.is_empty()).then(|| {
        format!(
            "{}@{}",
            base.to_ascii_lowercase(),
            domain.to_ascii_lowercase()
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn default_pattern_catches_admin_plus_tags_only() {
        let p = pattern_for(&json!({})).unwrap();
        assert_eq!(
            classify(&p, "Jane", &json!({"primary_email": "jane+sol1admin@x.io"})),
            "privileged"
        );
        assert_eq!(
            classify(&p, "Jane", &json!({"primary_email": "jane+ADMIN@x.io"})),
            "privileged"
        );
        assert_eq!(
            classify(&p, "Jane", &json!({"login": "jane+admin"})),
            "privileged"
        );
        assert_eq!(
            classify(&p, "Jane", &json!({"primary_email": "jane+mtp@x.io"})),
            "regular"
        );
        assert_eq!(
            classify(&p, "Jane", &json!({"primary_email": "admin@x.io"})),
            "regular"
        );
        assert_eq!(
            classify(
                &p,
                "svc",
                &json!({"account_type": "service", "primary_email": "a+admin@x.io"})
            ),
            "service"
        );
    }

    #[test]
    fn a_privileged_mark_counts_without_any_pattern_match() {
        let p = pattern_for(&json!({})).unwrap();
        assert_eq!(
            classify(
                &p,
                "Andrew Foster",
                &json!({"primary_email": "andy@x.io", "privileged": true})
            ),
            "privileged"
        );
        assert_eq!(
            classify(
                &p,
                "Andrew Foster",
                &json!({"primary_email": "andy@x.io", "privileged": false})
            ),
            "regular"
        );
        assert_eq!(
            classify(
                &p,
                "svc",
                &json!({"account_type": "service", "privileged": true})
            ),
            "service",
            "the connector's own account type still wins"
        );
    }

    #[test]
    fn system_pattern_overrides_the_default() {
        let p = pattern_for(&json!({"privileged_pattern": r"\+(sol1admin|mtp)@"})).unwrap();
        assert_eq!(
            classify(&p, "N", &json!({"primary_email": "nathan+mtp@x.io"})),
            "privileged"
        );
        assert_eq!(
            classify(&p, "N", &json!({"primary_email": "nathan+other@x.io"})),
            "regular"
        );
        assert!(pattern_for(&json!({"privileged_pattern": "("})).is_err());
    }

    #[test]
    fn base_email_strips_the_tag() {
        assert_eq!(base_email("Jane+Admin@X.io").as_deref(), Some("jane@x.io"));
        assert_eq!(base_email("jane@x.io"), None);
        assert_eq!(base_email("+admin@x.io"), None);
    }
}
