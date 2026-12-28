//! Discovery v1 response schemas. The per-pair request schemas come from core.

use serde_json::{Value, json};

use super::{BLOCKER_STATES, workflow};

const DRAFT: &str = "https://json-schema.org/draft/2020-12/schema";

pub(in crate::cli::commands::tools) fn success(read: bool) -> Value {
    let text = json!({"type":"string","minLength":1});
    let result = if read {
        pair(&text)
    } else {
        json!({
            "type":"object","additionalProperties":false,
            "required":["snapshot","outputSnapshot","changed","paths","changes"],
            "properties":{
                "snapshot":text,"outputSnapshot":text,"changed":{"type":"boolean"},
                "paths":{"type":"array","items":text,"maxItems":1},
                "changes":{"type":"array","items":{
                    "type":"object","additionalProperties":false,
                    "required":["name","before","after"],
                    "properties":{
                        "name":text,"before":{"type":["boolean","null"]},"after":{"type":"boolean"}
                    }
                }}
            }
        })
    };
    json!({
        "$schema":DRAFT,"type":"object","additionalProperties":false,
        "required":["schema_version","result"],
        "properties":{"schema_version":{"const":1},"result":result}
    })
}

fn pair(text: &Value) -> Value {
    let names = json!({"type":"array","items":text,"uniqueItems":true});
    let row = json!({
        "type":"object","additionalProperties":false,
        "required":["name","declared","enabled","restricted","editable","requires","enabledDependents"],
        "properties":{
            "name":text,"declared":{"type":"boolean"},"enabled":{"type":"boolean"},
            "restricted":{"type":"boolean"},"editable":{"type":"boolean"},
            "requires":{"oneOf":[names,{"type":"null"}]},"enabledDependents":names
        }
    });
    let discovery = json!({
        "type":"object","additionalProperties":false,
        "required":["version","directOnly","unmodeledEnabled","requestSchemas"],
        "properties":{
            "version":{"const":1},"directOnly":{"const":true},"unmodeledEnabled":{"type":"boolean"},
            "requestSchemas":{
                "type":"object","additionalProperties":false,"required":["preview","apply"],
                "properties":{"preview":{"type":"object"},"apply":{"type":"object"}}
            }
        }
    });
    json!({
        "type":"object","additionalProperties":false,
        "required":["objectId","roleId","snapshot","writable","scope","rights","discovery"],
        "properties":{
            "objectId":text,"roleId":text,"snapshot":text,"writable":{"type":"boolean"},
            "scope":{"enum":["object","configuration"]},
            "rights":{"type":"array","items":row},"discovery":discovery
        }
    })
}

pub(in crate::cli::commands::tools) fn error() -> Value {
    let mut schema = workflow::error_schema();
    let text = json!({"type":"string","minLength":1});
    let blocker = json!({
        "type":"object","additionalProperties":false,"required":["prerequisite","state"],
        "properties":{"prerequisite":text,"state":{"enum":BLOCKER_STATES}}
    });
    let reason = json!({"const":"role_right_dependencies"});
    let details = json!({
        "type":"object","additionalProperties":false,
        "required":["field","reason","right","missing","blockers"],
        "properties":{
            "field":{"const":"rights"},"reason":reason,"right":text,
            "missing":{"type":"array","items":text,"minItems":1},
            "blockers":{"type":"array","items":blocker,"minItems":1}
        }
    });
    schema["properties"]["error"]["allOf"] = json!([{
        "if":{"required":["details"],"properties":{
            "details":{"properties":{"reason":reason},"required":["reason"]}
        }},
        "then":{"properties":{"kind":{"const":"object_invalid"},"details":details}}
    }]);
    schema
}
