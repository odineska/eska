//! Check the opt-in wire contract before exposing a component response to the caller.
//! Only core resolves identities, computes dependencies and decides whether to write.

pub(super) mod schema;

use std::collections::{BTreeMap, BTreeSet};

use eska_presentation::arguments::project::metadata::{
    REQUEST_LIMIT_BYTES, role_rights_request_schemas, valid_role_rights_pair,
    valid_role_rights_request,
};
use serde_json::{Value, json};

use super::{error, workflow};

pub(super) const READ: &str = "metadata.role_rights";
const BLOCKER_STATES: [&str; 4] = ["absent", "disabled", "restricted", "unavailable"];

pub(super) fn handles(tool: &str) -> bool {
    tool == READ || tool == workflow::ROLE_RIGHTS.preview || tool == workflow::ROLE_RIGHTS.apply
}

pub(super) fn validate_input(tool: &str, input: &Value, bytes: usize) -> Result<(), Value> {
    if bytes as u64 > REQUEST_LIMIT_BYTES {
        return Err(error(
            "input_too_large",
            json!({"limitBytes":REQUEST_LIMIT_BYTES,"field":"request"}),
        ));
    }
    let valid = if tool == READ {
        valid_role_rights_pair(
            input["objectId"].as_str().unwrap_or_default(),
            input["roleId"].as_str().unwrap_or_default(),
        )
    } else {
        valid_role_rights_request(&input["request"], tool == workflow::ROLE_RIGHTS.apply)
    };
    if !valid {
        return Err(error("invalid_request", json!({})));
    }
    Ok(())
}

fn size(value: &Value, fields: usize) -> bool {
    value.as_object().is_some_and(|map| map.len() == fields)
}

fn text(value: &Value) -> Option<&str> {
    value
        .as_str()
        .filter(|s| !s.is_empty() && !s.contains('\0'))
}

fn names(value: &Value) -> bool {
    let mut unique = BTreeSet::new();
    value.as_array().is_some_and(|items| {
        items
            .iter()
            .all(|item| text(item).is_some_and(|name| unique.insert(name)))
    })
}

pub(super) fn valid_response(tool: &str, response: &Value, input: &Value) -> bool {
    if !size(response, 2) {
        return false;
    }
    if let Some(failure) = response.get("error") {
        return valid_error(failure);
    }
    if tool == READ {
        return valid_pair(&response["result"], input);
    }
    valid_edit(
        &response["result"],
        &input["request"],
        tool == workflow::ROLE_RIGHTS.apply,
    )
}

fn valid_error(failure: &Value) -> bool {
    if !size(failure, 2) {
        return false;
    }
    if failure["code"].is_i64() && failure["message"].is_string() {
        return true;
    }
    let details = &failure["details"];
    if text(&failure["kind"]).is_none()
        || !details.is_object()
        || details
            .get("writeOutcomeUnknown")
            .is_some_and(|v| !v.is_boolean())
    {
        return false;
    }
    if details["reason"] != "role_right_dependencies" {
        return true;
    }
    let (Some(missing), Some(blockers)) = (
        details["missing"].as_array(),
        details["blockers"].as_array(),
    ) else {
        return false;
    };
    failure["kind"] == "object_invalid"
        && size(details, 5)
        && details["field"] == "rights"
        && text(&details["right"]).is_some()
        && !missing.is_empty()
        && names(&details["missing"])
        && missing.len() == blockers.len()
        && missing.iter().zip(blockers).all(|(name, blocker)| {
            size(blocker, 2)
                && &blocker["prerequisite"] == name
                && text(&blocker["state"]).is_some_and(|state| BLOCKER_STATES.contains(&state))
        })
}

fn valid_pair(result: &Value, input: &Value) -> bool {
    let (Some(object), Some(role), Some(snapshot), Some(rows), Some(writable)) = (
        text(&result["objectId"]),
        text(&result["roleId"]),
        text(&result["snapshot"]),
        result["rights"].as_array(),
        result["writable"].as_bool(),
    ) else {
        return false;
    };
    let scope = if object.starts_with("configuration:") {
        "configuration"
    } else {
        "object"
    };
    let discovery = &result["discovery"];
    if !size(result, 7)
        || result["objectId"] != input["objectId"]
        || result["roleId"] != input["roleId"]
        || result["scope"] != scope
        || !size(discovery, 4)
        || discovery["version"] != 1
        || discovery["directOnly"] != true
        || !discovery["unmodeledEnabled"].is_boolean()
    {
        return false;
    }
    let mut seen = BTreeSet::new();
    let mut editable = Vec::new();
    for row in rows {
        let Some(name) = text(&row["name"]) else {
            return false;
        };
        if !size(row, 7)
            || !seen.insert(name)
            || !row["declared"].is_boolean()
            || !row["enabled"].is_boolean()
            || !row["restricted"].is_boolean()
            || !row["editable"].is_boolean()
            || (row["declared"] == false && (row["enabled"] == true || row["restricted"] == true))
            || !row.get("requires").is_some_and(|v| v.is_null() || names(v))
            || !names(&row["enabledDependents"])
        {
            return false;
        }
        if row["editable"] == true {
            if row["restricted"] == true || row["requires"].is_null() {
                return false;
            }
            if writable {
                editable.push(name);
            }
        }
    }
    // Verify both schemas, including all consts and the read-only branch, with the
    // producer's own schema builder. Never accept a missing schema as unrestricted.
    discovery["requestSchemas"] == role_rights_request_schemas(object, role, snapshot, &editable)
}

fn valid_edit(result: &Value, request: &Value, apply: bool) -> bool {
    let (Some(changed), Some(paths), Some(delta), Some(requested)) = (
        result["changed"].as_bool(),
        result["paths"].as_array(),
        result["changes"].as_array(),
        request["changes"].as_array(),
    ) else {
        return false;
    };
    if !size(result, 5)
        || result["snapshot"] != request["snapshot"]
        || text(&result["outputSnapshot"]).is_none()
        || (apply && (!changed || result["outputSnapshot"] != request["outputSnapshot"]))
        || changed == delta.is_empty()
        || paths.len() != usize::from(changed)
        || (changed && !rights_path(&paths[0], &request["roleId"]))
    {
        return false;
    }
    // No-op entries may be omitted. A delta can never add a different change.
    let mut expected: BTreeMap<_, _> = requested
        .iter()
        .filter_map(|item| Some((text(&item["name"])?, &item["enabled"])))
        .collect();
    delta.iter().all(|item| {
        size(item, 3)
            && item["after"].is_boolean()
            && text(&item["name"]).and_then(|name| expected.remove(name)) == Some(&item["after"])
            && item.get("before").is_some_and(|before| {
                (before.is_boolean() && before != &item["after"])
                    || (before.is_null() && item["after"] == true)
            })
    })
}

fn rights_path(value: &Value, role: &Value) -> bool {
    let Some(name) = text(role).and_then(|s| s.strip_prefix("role:")) else {
        return false;
    };
    let Some(path) = text(value) else {
        return false;
    };
    let mut parts = path.split(['/', '\\']);
    matches!(
        (parts.next(), parts.next(), parts.next(), parts.next(), parts.next()),
        (Some("Roles"), Some(owner), Some("Ext"), Some("Rights.xml"), None)
            if owner != "." && owner != ".." && owner.replace('%', "%25").replace(':', "%3A") == name
    )
}
