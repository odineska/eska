//! Standalone response schemas. Semantic validity and snapshot comparisons belong to the planner.

use serde_json::{Value, json};

use super::Family;

const DRAFT: &str = "https://json-schema.org/draft/2020-12/schema";

/// Require every listed member. Leave room for additive data except in saved-plan envelopes,
/// whose consumer explicitly rejects unknown fields.
fn record(properties: Value) -> Value {
    let required: Vec<_> = properties
        .as_object()
        .into_iter()
        .flat_map(serde_json::Map::keys)
        .collect();
    let mut schema = json!({"type":"object","required":required});
    schema["properties"] = properties;
    schema
}

pub(super) fn success(family: Family, apply: bool) -> Value {
    let mut result = match (family, apply) {
        (Family::Create, false) => create_plan(),
        (Family::Form, false) => form_plan(),
        (Family::Property, false) => property_preview(),
        (Family::Create, true) => record(json!({
            "schemaVersion":{"const":1},"changed":{"const":true},
            "objectId":{"type":"string"},"snapshot":{"type":"string"}
        })),
        (Family::Form, true) => record(json!({
            "schemaVersion":{"const":1},"changed":{"type":"boolean"},
            "form":{"type":"string"},"snapshot":{"type":"string"},"assignedIds":assigned_ids()
        })),
        (Family::Property, true) => record(json!({
            "applied":{"const":true},"objectId":{"type":"string"},
            "editing":record(json!({
                "snapshot":{"type":"string"},"contextSnapshot":{"type":["string","null"]},
                "source":path(),"writable":{"type":"boolean"},"fields":{"type":"array"}
            }))
        })),
    };
    let saved = !apply && family != Family::Property;
    if saved {
        result["additionalProperties"] = json!(false);
    }
    let mut schema = record(json!({"schema_version":{"const":1},"result":result}));
    schema["$schema"] = json!(DRAFT);
    if saved {
        schema["additionalProperties"] = json!(false);
    } else {
        schema["not"] = json!({"required":["error"]});
    }
    schema
}

pub(super) fn error() -> Value {
    // An internal workspace failure can also pass through as a code/message pair.
    let failure = record(json!({
        "kind":{"type":"string"},
        "details":{"type":"object","properties":{"writeOutcomeUnknown":{"type":"boolean"}}}
    }));
    let internal = record(json!({"code":{"type":"integer"},"message":{"type":"string"}}));
    let mut schema =
        record(json!({"schema_version":{"const":1},"error":{"oneOf":[failure,internal]}}));
    schema["$schema"] = json!(DRAFT);
    schema["not"] = json!({"required":["result"]});
    schema
}

fn path() -> Value {
    record(json!({"encoding":{"type":"string"},"value":{"type":"string"}}))
}

fn changes() -> Value {
    let offset = json!({"type":"integer","minimum":0});
    let range = record(json!({"start":offset,"end":offset}));
    let change = record(json!({"range":range,"replacement":{"type":"string"}}));
    json!({"type":"array","items":change})
}

fn create_plan() -> Value {
    // Both operations already use the create route. The input schema is supplied by the
    // selected project, not inferred from a serialized prepared request.
    let operation = json!({"enum":["create","create-document-form"]});
    let mut request = record(json!({"operation":operation,"name":{"type":"string"}}));
    request["if"] = json!({"properties":{"operation":{"const":"create"}}});
    request["then"] = json!({"required":["kind"],"properties":{"kind":{"type":"string"}}});
    request["else"] = record(json!({
        "owner":{"type":"string"},"preset":{"enum":["card","list"]},
        "fields":{"type":"array","items":{"type":"string"},"minItems":1,"uniqueItems":true},
        "makeDefault":{"type":"boolean"},"expectedDefault":{"type":["string","null"]}
    }));
    let mut prepared = record(json!({
        "request":request,
        "sourceSnapshot":{"type":"string"},"expectedOutputSnapshot":{"type":"string"},
        "identities":{"type":"object","additionalProperties":{"type":"string"}}
    }));
    prepared["additionalProperties"] = json!(false);
    let image =
        record(json!({"bytes":{"type":"integer","minimum":0},"snapshot":{"type":"string"}}));
    let file = record(json!({
        "path":path(),"action":{"type":"string"},
        "before":{"oneOf":[image,{"type":"null"}]},"after":{"oneOf":[image,{"type":"null"}]}
    }));
    let mut result = record(json!({
        "schemaVersion":{"const":1},"valid":{"const":true},"changed":{"type":"boolean"},
        "operation":operation,"objectId":{"type":"string"},"prepared":prepared,
        "inputs":{"type":"array","items":path()},"files":{"type":"array","items":file},
        "directories":{"type":"array"},"references":{"type":"array"}
    }));
    // The displayed operation is derived from the request that apply will replay.
    let prepared_operation = |name: &str| {
        json!({"properties":{"prepared":{"properties":{"request":{
            "properties":{"operation":{"const":name}}
        }}}}})
    };
    result["if"] = json!({"properties":{"operation":{"const":"create"}}});
    result["then"] = prepared_operation("create");
    result["else"] = prepared_operation("create-document-form");
    result
}

fn assigned_ids() -> Value {
    let assigned = record(json!({
        "operation":{"type":"integer","minimum":0},"target":{"type":"object"},
        "id":{"type":["integer","null"]}
    }));
    json!({"type":"array","items":assigned})
}

fn form_plan() -> Value {
    let mut request = record(json!({
        "form":{"type":"string"},"snapshot":{"type":"string"},"operations":{"type":"array"}
    }));
    request["additionalProperties"] = json!(false);
    let mut prepared = record(json!({
        "request":request,"sourceSnapshot":{"type":"string"},"expectedOutputSnapshot":{"type":"string"}
    }));
    prepared["additionalProperties"] = json!(false);
    record(json!({
        "schemaVersion":{"const":1},"valid":{"const":true},"changed":{"type":"boolean"},
        "operation":{"const":"form-edit"},"form":{"type":"string"},"source":path(),
        "prepared":prepared,"inputs":{"type":"array","items":path()},
        "assignedIds":assigned_ids(),"changes":changes()
    }))
}

fn property_preview() -> Value {
    let file = record(json!({
        "objectId":{"type":"string"},"source":path(),"snapshot":{"type":"string"},"changes":changes()
    }));
    let mut schema = record(json!({
        "valid":{"const":true},"changed":{"type":"boolean"},"snapshot":{"type":"string"},
        "changes":changes(),"files":{"type":"array","items":file}
    }));
    schema["properties"]["impact"] = json!({"type":"object"});
    schema
}
