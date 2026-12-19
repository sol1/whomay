//! The `network` trait (ADR-0019): a resource type whose resources are
//! reached rather than logged into. Baton has no such trait, so it is
//! derived here before ingest: from the source's `network_types` config,
//! or from resources whose profile says `network: true`.

use std::collections::BTreeSet;

use serde_json::Value;
use whomay_connector::Observation;

pub const TRAIT: &str = "network";

/// Resource type slugs the source's config names as network controls.
pub fn configured_types(config: &Value) -> BTreeSet<String> {
    config
        .get("network_types")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

fn says_network(attrs: &Value) -> bool {
    attrs
        .get("profile")
        .and_then(|p| p.get("network"))
        .or_else(|| attrs.get("network"))
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// The observations with the `network` trait added to every resource
/// type that the config names or whose resources mark themselves.
pub fn mark(observations: &[Observation], config: &Value) -> Vec<Observation> {
    let mut slugs = configured_types(config);
    for o in observations {
        if let Observation::Resource(r) = o
            && says_network(&r.attrs)
        {
            slugs.insert(r.r#ref.resource_type.clone());
        }
    }
    if slugs.is_empty() {
        return observations.to_vec();
    }
    observations
        .iter()
        .cloned()
        .map(|o| match o {
            Observation::ResourceType(mut rt) if slugs.contains(&rt.slug) => {
                if !rt.traits.iter().any(|t| t == TRAIT) {
                    rt.traits.push(TRAIT.into());
                }
                Observation::ResourceType(rt)
            }
            other => other,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use whomay_connector::{ObservedResource, ObservedResourceType, ResourceRef};

    fn rt(slug: &str) -> Observation {
        Observation::ResourceType(ObservedResourceType {
            slug: slug.into(),
            name: slug.into(),
            traits: vec!["app".into()],
            description: None,
        })
    }

    fn res(ty: &str, attrs: Value) -> Observation {
        Observation::Resource(ObservedResource {
            r#ref: ResourceRef::new(ty, "x"),
            display_name: "x".into(),
            parent: None,
            attrs,
            user: None,
        })
    }

    fn traits(o: &[Observation], slug: &str) -> Vec<String> {
        o.iter()
            .find_map(|o| match o {
                Observation::ResourceType(rt) if rt.slug == slug => Some(rt.traits.clone()),
                _ => None,
            })
            .unwrap()
    }

    #[test]
    fn config_names_the_types() {
        let out = mark(
            &[rt("knoc"), rt("group")],
            &json!({"network_types": ["knoc", " "]}),
        );
        assert_eq!(traits(&out, "knoc"), vec!["app", "network"]);
        assert_eq!(traits(&out, "group"), vec!["app"]);
    }

    #[test]
    fn a_resource_can_mark_its_own_type() {
        let out = mark(
            &[
                rt("knoc"),
                res(
                    "knoc",
                    json!({"profile": {"network": true, "url": "https://x"}}),
                ),
            ],
            &json!({}),
        );
        assert_eq!(traits(&out, "knoc"), vec!["app", "network"]);
        let untouched = mark(
            &[
                rt("knoc"),
                res("knoc", json!({"profile": {"url": "https://x"}})),
            ],
            &json!({}),
        );
        assert_eq!(traits(&untouched, "knoc"), vec!["app"]);
    }

    #[test]
    fn the_trait_is_not_doubled() {
        let mut already = rt("knoc");
        if let Observation::ResourceType(t) = &mut already {
            t.traits.push("network".into());
        }
        let out = mark(&[already], &json!({"network_types": ["knoc"]}));
        assert_eq!(traits(&out, "knoc"), vec!["app", "network"]);
    }
}
