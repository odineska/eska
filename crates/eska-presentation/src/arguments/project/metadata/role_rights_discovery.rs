//! Shape validation shared by the negotiated component route and Tools.

use std::collections::BTreeSet;

use serde_json::Value;

/// Accept only top-level logical IDs; this does not select supported metadata kinds.
#[must_use]
pub fn valid_role_rights_pair(object_id: &str, role_id: &str) -> bool {
    fn top_level(id: &str) -> bool {
        !id.contains(['/', '\\', '\0'])
            && id.split_once(':').is_some_and(|(kind, name)| {
                !kind.is_empty() && !name.is_empty() && !name.contains(':')
            })
    }
    top_level(object_id) && top_level(role_id) && role_id.starts_with("role:")
}

/// Validate the version-one request shape before any project operation.
/// Domain rules, current editable names and snapshot proofs remain in core.
#[must_use]
pub fn valid_role_rights_request(request: &Value, apply: bool) -> bool {
    let Some(fields) = request.as_object() else {
        return false;
    };
    let allowed = [
        "schemaVersion",
        "objectId",
        "roleId",
        "snapshot",
        "changes",
        "outputSnapshot",
    ];
    if fields.len() != if apply { 6 } else { 5 }
        || fields.keys().any(|key| !allowed.contains(&key.as_str()))
        || request["schemaVersion"].as_u64() != Some(1)
        || (!apply && fields.contains_key("outputSnapshot"))
        || ["objectId", "roleId", "snapshot"]
            .into_iter()
            .any(|field| !nonempty_text(&request[field]))
        || (apply && !nonempty_text(&request["outputSnapshot"]))
        || !valid_role_rights_pair(
            request["objectId"].as_str().unwrap_or_default(),
            request["roleId"].as_str().unwrap_or_default(),
        )
    {
        return false;
    }
    let Some(changes) = request["changes"]
        .as_array()
        .filter(|rows| !rows.is_empty())
    else {
        return false;
    };
    let mut names = BTreeSet::new();
    changes.iter().all(|change| {
        change.as_object().is_some_and(|fields| {
            fields.len() == 2
                && fields.contains_key("name")
                && fields.contains_key("enabled")
                && nonempty_text(&change["name"])
                && change["enabled"].is_boolean()
                && names.insert(change["name"].as_str())
        })
    })
}

fn nonempty_text(value: &Value) -> bool {
    value
        .as_str()
        .is_some_and(|text| !text.is_empty() && !text.contains('\0'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn pair_identifiers_are_top_level_logical_ids() {
        assert!(valid_role_rights_pair("catalog:Items", "role:Operator"));
        assert!(valid_role_rights_pair("futureKind:A%2FB", "role:Operator"));
        for object in [
            "",
            "catalog:",
            ":Items",
            "catalog:Items:Other",
            "/tmp/x",
            "catalog:Items/attribute:A",
            "C:\\temp",
            "catalog:A\0",
        ] {
            assert!(!valid_role_rights_pair(object, "role:Operator"));
        }
        for role in [
            "",
            "role:",
            "catalog:Operator",
            "role:A/B",
            "role:A:B",
            "role:A\\B",
        ] {
            assert!(!valid_role_rights_pair("catalog:Items", role));
        }
    }

    #[test]
    fn strict_shape_distinguishes_preview_and_apply() {
        let request = json!({"schemaVersion":1,"objectId":"catalog:Items","roleId":"role:Operator","snapshot":"opaque","changes":[{"name":"Edit","enabled":false}]});
        assert!(valid_role_rights_request(&request, false));
        assert!(!valid_role_rights_request(&request, true));
        let mut apply = request.clone();
        apply["outputSnapshot"] = json!("proof");
        assert!(valid_role_rights_request(&apply, true));
        assert!(!valid_role_rights_request(&apply, false));
        for value in [Value::Null, json!(""), json!(1), json!(true)] {
            apply["outputSnapshot"] = value;
            assert!(!valid_role_rights_request(&apply, true));
            assert!(!valid_role_rights_request(&apply, false));
        }
        for changes in [
            json!([]),
            json!([["Edit", false]]),
            json!([{"name":"Edit","enabled":false,"before":true}]),
            json!([{"name":"Edit","enabled":"false"}]),
            json!([{"name":"Edit","enabled":false},{"name":"Edit","enabled":true}]),
            json!([{"name":"Edit","enabled":false},{"name":"Edit","enabled":false}]),
        ] {
            let mut invalid = request.clone();
            invalid["changes"] = changes;
            assert!(!valid_role_rights_request(&invalid, false));
        }
        for field in ["objectId", "roleId", "snapshot"] {
            let mut invalid = request.clone();
            invalid[field] = json!("");
            assert!(!valid_role_rights_request(&invalid, false));
        }
        let mut invalid = request;
        invalid["schemaVersion"] = json!(1.0);
        assert!(!valid_role_rights_request(&invalid, false));
    }
}
