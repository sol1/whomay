//! Baton protobuf messages to whomay observations.

use prost::Name;
use prost_types::{Any, Struct, Timestamp, Value, value::Kind};
use serde_json::{Map, json};
use time::OffsetDateTime;
use whomay_core::EntitlementPurpose;

use super::proto::c1::connector::v2;
use crate::{
    EntitlementRef, ObservedEntitlement, ObservedGrant, ObservedResource, ObservedResourceType,
    ObservedUser, ResourceRef,
};

/// `TRAIT_USER` → `user`. `None` for unspecified or unknown values.
pub fn trait_name(value: i32) -> Option<String> {
    let t = v2::resource_type::Trait::try_from(value).ok()?;
    if t == v2::resource_type::Trait::Unspecified {
        return None;
    }
    Some(
        t.as_str_name()
            .trim_start_matches("TRAIT_")
            .to_ascii_lowercase(),
    )
}

pub fn resource_type(rt: &v2::ResourceType) -> ObservedResourceType {
    ObservedResourceType {
        slug: rt.id.clone(),
        name: non_empty(&rt.display_name).unwrap_or_else(|| rt.id.clone()),
        traits: rt.traits.iter().filter_map(|t| trait_name(*t)).collect(),
        description: non_empty(&rt.description),
    }
}

pub fn resource_ref(id: &v2::ResourceId) -> ResourceRef {
    ResourceRef::new(&id.resource_type, &id.resource)
}

/// `None` when the resource has no id, which the SDK also treats as invalid.
pub fn resource(r: &v2::Resource, is_user: bool) -> Option<ObservedResource> {
    let id = r.id.as_ref()?;
    if id.resource_type.is_empty() || id.resource.is_empty() {
        return None;
    }
    let r#ref = resource_ref(id);
    let mut attrs = Map::new();
    if let Some(d) = non_empty(&r.description) {
        attrs.insert("description".into(), json!(d));
    }
    if let Some(p) = &r.profile {
        attrs.insert("profile".into(), struct_to_json(p));
    }
    if let Some(s) = &r.status {
        if let Some(name) = resource_status(s.status) {
            attrs.insert("status".into(), json!(name));
        }
        if let Some(d) = non_empty(&s.details) {
            attrs.insert("status_details".into(), json!(d));
        }
    }
    if let Some(ts) = r.created_at.as_ref().and_then(timestamp) {
        attrs.insert("created_at".into(), json!(rfc3339(ts)));
    }
    if let Some(g) = decode::<v2::GroupTrait>(&r.annotations) {
        if let Some(t) = non_empty(&g.group_source_type) {
            attrs.insert("group_source_type".into(), json!(t));
        }
    }
    if let Some(a) = decode::<v2::AppTrait>(&r.annotations) {
        if let Some(u) = non_empty(&a.help_url) {
            attrs.insert("help_url".into(), json!(u));
        }
        if let Some(t) = non_empty(&a.app_source_type) {
            attrs.insert("app_source_type".into(), json!(t));
        }
        let flags: Vec<String> = a
            .flags
            .iter()
            .filter_map(|f| v2::app_trait::AppFlag::try_from(*f).ok())
            .filter(|f| *f != v2::app_trait::AppFlag::Unspecified)
            .map(|f| {
                f.as_str_name()
                    .trim_start_matches("APP_FLAG_")
                    .to_ascii_lowercase()
            })
            .collect();
        if !flags.is_empty() {
            attrs.insert("app_flags".into(), json!(flags));
        }
    }
    // A link the source publishes for the resource: an SSO application's
    // address, a knoc's URL. The join key between layers (ADR-0019).
    if let Some(l) = decode::<v2::ExternalLink>(&r.annotations)
        && let Some(u) = non_empty(&l.url)
    {
        attrs.insert("url".into(), json!(u));
    }
    let user = if is_user {
        let mut u = user(decode::<v2::UserTrait>(&r.annotations).as_ref());
        // `Resource.status` is the current field and wins over the
        // deprecated `UserTrait.status`: baton-slack, for one, marks a
        // deactivated user deleted on the resource while the trait still
        // says enabled.
        if let Some(name) = r.status.as_ref().and_then(|s| resource_status(s.status)) {
            u.status = Some(name.to_string());
        }
        Some(u)
    } else {
        None
    };
    Some(ObservedResource {
        display_name: non_empty(&r.display_name).unwrap_or_else(|| id.resource.clone()),
        r#ref,
        parent: r.parent_resource_id.as_ref().map(resource_ref),
        attrs: serde_json::Value::Object(attrs),
        user,
    })
}

/// `UserTrait.status` is marked deprecated in favour of `Resource.status`,
/// but connectors still set it, so it is read here too.
#[allow(deprecated)]
fn user(t: Option<&v2::UserTrait>) -> ObservedUser {
    let Some(t) = t else {
        return ObservedUser::default();
    };
    let emails: Vec<String> = t
        .emails
        .iter()
        .filter_map(|e| non_empty(&e.address))
        .collect();
    let primary_email = t
        .emails
        .iter()
        .find(|e| e.is_primary)
        .and_then(|e| non_empty(&e.address))
        .or_else(|| emails.first().cloned());
    let status = t.status.as_ref().and_then(|s| {
        let s = v2::user_trait::status::Status::try_from(s.status).ok()?;
        (s != v2::user_trait::status::Status::Unspecified).then(|| {
            s.as_str_name()
                .trim_start_matches("STATUS_")
                .to_ascii_lowercase()
        })
    });
    let account_type = v2::user_trait::AccountType::try_from(t.account_type)
        .ok()
        .filter(|a| *a != v2::user_trait::AccountType::Unspecified)
        .map(|a| {
            a.as_str_name()
                .trim_start_matches("ACCOUNT_TYPE_")
                .to_ascii_lowercase()
        });
    ObservedUser {
        login: non_empty(&t.login),
        login_aliases: t.login_aliases.clone(),
        emails,
        primary_email,
        employee_ids: t.employee_ids.clone(),
        status,
        account_type,
        last_login: t.last_login.as_ref().and_then(timestamp),
        mfa_enabled: t.mfa_status.as_ref().map(|m| m.mfa_enabled),
        sso_enabled: t.sso_status.as_ref().map(|s| s.sso_enabled),
        given_name: t
            .structured_name
            .as_ref()
            .and_then(|n| non_empty(&n.given_name)),
        family_name: t
            .structured_name
            .as_ref()
            .and_then(|n| non_empty(&n.family_name)),
    }
}

/// Resource types to list underneath this resource.
pub fn child_resource_types(r: &v2::Resource) -> Vec<String> {
    decode_all::<v2::ChildResourceType>(&r.annotations)
        .into_iter()
        .map(|c| c.resource_type_id)
        .filter(|id| !id.is_empty())
        .collect()
}

/// `(skip entitlements, skip grants)` as the resource's annotations ask.
pub fn skips(r: &v2::Resource) -> (bool, bool) {
    let both = has::<v2::SkipEntitlementsAndGrants>(&r.annotations);
    (
        both || has::<v2::SkipEntitlements>(&r.annotations),
        both || has::<v2::SkipGrants>(&r.annotations),
    )
}

pub fn entitlement(e: &v2::Entitlement) -> Option<ObservedEntitlement> {
    let resource = e.resource.as_ref()?.id.as_ref().map(resource_ref)?;
    let slug = entitlement_slug(e, &resource);
    let purpose = match v2::entitlement::PurposeValue::try_from(e.purpose).ok()? {
        v2::entitlement::PurposeValue::Assignment => EntitlementPurpose::Assignment,
        v2::entitlement::PurposeValue::Permission => EntitlementPurpose::Permission,
        v2::entitlement::PurposeValue::Ownership => EntitlementPurpose::Ownership,
        v2::entitlement::PurposeValue::Unspecified => {
            if matches!(slug.as_str(), "member" | "members" | "membership") {
                EntitlementPurpose::Assignment
            } else {
                EntitlementPurpose::Permission
            }
        }
    };
    let grantable_to: Vec<&str> = e.grantable_to.iter().map(|t| t.id.as_str()).collect();
    Some(ObservedEntitlement {
        display_name: non_empty(&e.display_name).unwrap_or_else(|| slug.clone()),
        description: non_empty(&e.description),
        attrs: json!({ "grantable_to": grantable_to }),
        external_id: e.id.clone(),
        resource,
        slug,
        purpose,
    })
}

/// Baton entitlement ids are `<type>:<resource>:<slug>`; newer connectors
/// also fill `slug`. Fall back to the whole id when neither applies.
pub fn entitlement_slug(e: &v2::Entitlement, resource: &ResourceRef) -> String {
    if let Some(slug) = non_empty(&e.slug) {
        return slug;
    }
    slug_relative_to(&e.id, resource)
}

fn slug_relative_to(entitlement_id: &str, resource: &ResourceRef) -> String {
    let prefix = format!("{}:{}:", resource.resource_type, resource.external_id);
    match entitlement_id.strip_prefix(&prefix) {
        Some(rest) if !rest.is_empty() => rest.to_string(),
        _ => entitlement_id.to_string(),
    }
}

pub fn grant(g: &v2::Grant) -> Option<ObservedGrant> {
    let e = g.entitlement.as_ref()?;
    let resource = e.resource.as_ref()?.id.as_ref().map(resource_ref)?;
    let entitlement = EntitlementRef {
        slug: entitlement_slug(e, &resource),
        external_id: e.id.clone(),
        resource,
    };
    let principal = g.principal.as_ref()?.id.as_ref().map(resource_ref)?;
    let expands_via = decode::<v2::GrantExpandable>(&g.annotations)
        .map(|x| x.entitlement_ids)
        .unwrap_or_default();
    let mut attrs = Map::new();
    if !g.id.is_empty() {
        attrs.insert("baton_id".into(), json!(g.id));
    }
    if let Some(sources) = &g.sources {
        let direct: Vec<&String> = sources
            .sources
            .iter()
            .filter(|(_, s)| s.is_direct)
            .map(|(k, _)| k)
            .collect();
        attrs.insert(
            "sources".into(),
            json!(sources.sources.keys().collect::<Vec<_>>()),
        );
        attrs.insert("direct_sources".into(), json!(direct));
    }
    if let Some(m) = decode::<v2::GrantMetadata>(&g.annotations) {
        if let Some(s) = &m.metadata {
            attrs.insert("metadata".into(), struct_to_json(s));
        }
    }
    if has::<v2::GrantImmutable>(&g.annotations) {
        attrs.insert("immutable".into(), json!(true));
    }
    Some(ObservedGrant {
        external_id: g.id.clone(),
        entitlement,
        principal,
        expands_via,
        attrs: serde_json::Value::Object(attrs),
    })
}

fn resource_status(value: i32) -> Option<&'static str> {
    use v2::status::ResourceStatus as S;
    match S::try_from(value).ok()? {
        S::Unspecified => None,
        S::Enabled => Some("enabled"),
        S::Disabled => Some("disabled"),
        S::Deleted => Some("deleted"),
        S::Pending => Some("pending"),
    }
}

pub fn decode<M: Name + Default>(annotations: &[Any]) -> Option<M> {
    annotations.iter().find_map(|a| a.to_msg::<M>().ok())
}

pub fn decode_all<M: Name + Default>(annotations: &[Any]) -> Vec<M> {
    annotations
        .iter()
        .filter_map(|a| a.to_msg::<M>().ok())
        .collect()
}

pub fn has<M: Name + Default>(annotations: &[Any]) -> bool {
    let url = M::type_url();
    annotations.iter().any(|a| a.type_url == url)
}

pub fn timestamp(ts: &Timestamp) -> Option<OffsetDateTime> {
    let nanos = i128::from(ts.seconds) * 1_000_000_000 + i128::from(ts.nanos);
    OffsetDateTime::from_unix_timestamp_nanos(nanos).ok()
}

fn rfc3339(ts: OffsetDateTime) -> String {
    ts.format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_default()
}

pub fn struct_to_json(s: &Struct) -> serde_json::Value {
    serde_json::Value::Object(
        s.fields
            .iter()
            .map(|(k, v)| (k.clone(), value_to_json(v)))
            .collect(),
    )
}

fn value_to_json(v: &Value) -> serde_json::Value {
    match &v.kind {
        None | Some(Kind::NullValue(_)) => serde_json::Value::Null,
        Some(Kind::NumberValue(n)) => json!(n),
        Some(Kind::StringValue(s)) => json!(s),
        Some(Kind::BoolValue(b)) => json!(b),
        Some(Kind::StructValue(s)) => struct_to_json(s),
        Some(Kind::ListValue(l)) => {
            serde_json::Value::Array(l.values.iter().map(value_to_json).collect())
        }
    }
}

fn non_empty(s: &str) -> Option<String> {
    let s = s.trim();
    (!s.is_empty()).then(|| s.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs_come_from_the_slug_field_or_the_id_suffix() {
        let r = ResourceRef::new("group", "g:1");
        let e = v2::Entitlement {
            id: "group:g:1:member".into(),
            ..Default::default()
        };
        assert_eq!(entitlement_slug(&e, &r), "member");
        let e = v2::Entitlement {
            id: "something-else".into(),
            slug: "admin".into(),
            ..Default::default()
        };
        assert_eq!(entitlement_slug(&e, &r), "admin");
        let e = v2::Entitlement {
            id: "something-else".into(),
            ..Default::default()
        };
        assert_eq!(entitlement_slug(&e, &r), "something-else");
    }

    #[test]
    fn annotations_round_trip_through_any() {
        let anno = Any::from_msg(&v2::ChildResourceType {
            resource_type_id: "repo".into(),
        })
        .unwrap();
        assert_eq!(
            anno.type_url,
            "type.googleapis.com/c1.connector.v2.ChildResourceType"
        );
        let r = v2::Resource {
            annotations: vec![anno],
            ..Default::default()
        };
        assert_eq!(child_resource_types(&r), vec!["repo".to_string()]);
        assert!(!has::<v2::SkipGrants>(&r.annotations));
    }

    #[test]
    #[allow(deprecated)]
    fn user_trait_feeds_account_attributes() {
        let trait_ = v2::UserTrait {
            emails: vec![
                v2::user_trait::Email {
                    address: "a@example.com".into(),
                    is_primary: false,
                },
                v2::user_trait::Email {
                    address: "b@example.com".into(),
                    is_primary: true,
                },
            ],
            login: "alice".into(),
            account_type: v2::user_trait::AccountType::Human as i32,
            status: Some(v2::user_trait::Status {
                status: v2::user_trait::status::Status::Enabled as i32,
                details: String::new(),
            }),
            ..Default::default()
        };
        let r = v2::Resource {
            id: Some(v2::ResourceId {
                resource_type: "user".into(),
                resource: "u1".into(),
                baton_resource: false,
            }),
            display_name: "Alice".into(),
            annotations: vec![Any::from_msg(&trait_).unwrap()],
            ..Default::default()
        };
        let obs = resource(&r, true).unwrap();
        let user = obs.user.unwrap();
        assert_eq!(user.primary_email.as_deref(), Some("b@example.com"));
        assert_eq!(user.login.as_deref(), Some("alice"));
        assert_eq!(user.status.as_deref(), Some("enabled"));
        assert_eq!(user.account_type.as_deref(), Some("human"));
        assert_eq!(obs.r#ref.to_string(), "user:u1");
    }

    #[test]
    #[allow(deprecated)]
    fn resource_status_wins_over_the_deprecated_user_status() {
        let trait_ = v2::UserTrait {
            login: "arjen".into(),
            status: Some(v2::user_trait::Status {
                status: v2::user_trait::status::Status::Enabled as i32,
                details: String::new(),
            }),
            ..Default::default()
        };
        let mut r = v2::Resource {
            id: Some(v2::ResourceId {
                resource_type: "user".into(),
                resource: "u2".into(),
                baton_resource: false,
            }),
            display_name: "Arjen".into(),
            annotations: vec![Any::from_msg(&trait_).unwrap()],
            status: Some(v2::Status {
                status: v2::status::ResourceStatus::Deleted as i32,
                details: String::new(),
            }),
            ..Default::default()
        };
        let obs = resource(&r, true).unwrap();
        assert_eq!(obs.user.unwrap().status.as_deref(), Some("deleted"));
        assert_eq!(obs.attrs["status"], "deleted");

        // An unspecified resource status leaves the trait's answer alone.
        r.status = Some(v2::Status {
            status: v2::status::ResourceStatus::Unspecified as i32,
            details: String::new(),
        });
        let obs = resource(&r, true).unwrap();
        assert_eq!(obs.user.unwrap().status.as_deref(), Some("enabled"));
    }

    #[test]
    fn struct_converts_to_json() {
        let mut s = Struct::default();
        s.fields.insert(
            "n".into(),
            Value {
                kind: Some(Kind::NumberValue(2.5)),
            },
        );
        s.fields.insert(
            "l".into(),
            Value {
                kind: Some(Kind::ListValue(prost_types::ListValue {
                    values: vec![Value {
                        kind: Some(Kind::BoolValue(true)),
                    }],
                })),
            },
        );
        assert_eq!(struct_to_json(&s), json!({"n": 2.5, "l": [true]}));
    }
}
