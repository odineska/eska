//! The component owns placement. Tools never retries without the standalone guard.

use serde_json::{Value, json};

pub(super) const NAME: &str = "project.new";
const REFUSAL: &str = "workspace_enrollment_required";
const LOCATIONS: [&str; 3] = ["workspaceRoot", "requestedDestination", "memberDestination"];
const ENCODINGS: [&str; 3] = ["utf-8", "percent", "utf-16-percent"];

pub(super) fn describe(descriptor: &mut Value) {
    let path = json!({
        "type":"object","required":["encoding","value"],
        "properties":{"encoding":{"enum":ENCODINGS},"value":{"type":"string","minLength":1}}
    });
    let result = json!({
        "type":"object","required":["root","source","project_type"],
        "properties":{"root":path,"source":path,"project_type":{"const":"configuration"}}
    });
    let failure = json!({
        "type":"object","required":["kind","details"],
        "properties":{
            "kind":{"type":"string","minLength":1},
            "details":{"type":"object","properties":{"writeOutcomeUnknown":{"type":"boolean"}}}
        },
        "if":{"properties":{"kind":{"const":REFUSAL}}},
        "then":{"properties":{"details":{
            "required":LOCATIONS,
            "properties":{"workspaceRoot":path,"requestedDestination":path,"memberDestination":path}
        }}}
    });
    for (schema, field, body) in [
        ("outputSchema", "result", result),
        ("errorSchema", "error", failure),
    ] {
        descriptor[schema] = json!({
            "$schema":"https://json-schema.org/draft/2020-12/schema",
            "type":"object","required":["schema_version",field],"additionalProperties":false,
            "properties":{"schema_version":{"const":1},(field):body}
        });
    }
    descriptor["outcomes"] = json!({
        "automaticRetry":false,
        "success":{"writeOutcome":"applied","nextAction":"refreshState"},
        "errors":[
            {"when":{"/error/details/writeOutcomeUnknown":true},"writeOutcome":"unknown","nextAction":"inspectState"},
            {"when":{"/error/kind":REFUSAL},"writeOutcome":"rejected","nextAction":"stop"},
            {"when":{"/error/kind":"write_flag_required"},"writeOutcome":"rejected","nextAction":"obtainApproval"}
        ],
        "fallback":{"writeOutcome":"unknown","nextAction":"inspectState"}
    });
}

/// A malformed or contradictory reply cannot establish whether a write took place.
pub(super) fn reply(response: &Value, exit: Option<i32>) -> Option<Value> {
    if response["schema_version"] != 1 || response.get("result").is_some() {
        return None;
    }
    let project = &response["project"];
    if exit == Some(0)
        && response["kind"] == "project-new"
        && response["status"] == "created"
        && response["vcs_initialized"] == false
        && response.get("error").is_none()
        && project["project_type"] == "configuration"
        && path(&project["root"])
        && path(&project["source"])
    {
        return Some(json!({"schema_version":1,"result":project}));
    }
    let code = response["error"]["code"].as_str()?;
    let data = &response["error"]["data"];
    if exit != Some(1)
        || response["kind"] != "project"
        || response["status"] != "error"
        || response.get("project").is_some()
        || code.is_empty()
        || !data.is_object()
        || data
            .get("writeOutcomeUnknown")
            .is_some_and(|v| !v.is_boolean())
        || (code == REFUSAL && !LOCATIONS.iter().all(|key| path(&data[*key])))
    {
        return None;
    }
    Some(super::error(code, data.clone()))
}

fn path(value: &Value) -> bool {
    value["encoding"]
        .as_str()
        .is_some_and(|encoding| ENCODINGS.contains(&encoding))
        && value["value"].as_str().is_some_and(|s| !s.is_empty())
}
