//! Check the published contract independently against serde and the RPC version gates.

use std::collections::{BTreeMap, BTreeSet};

use eska_project_core::project::metadata_form_edit::{FormEditRequest, FormOperation};
use serde_json::{Value, json};

use super::{check_client_version, error};
use crate::ide::{API_MINOR, authoring::request_schemas};

fn examples() -> Vec<Value> {
    serde_json::from_str(include_str!("../../../tests/fixtures/form-operations.json")).unwrap()
}

// No wildcard: adding a Core variant must trigger a contract review.
const fn since(operation: &FormOperation) -> u32 {
    use FormOperation as Op;
    match operation {
        Op::SetProperty { .. }
        | Op::RemoveProperty { .. }
        | Op::SetEvent { .. }
        | Op::AddElement { .. }
        | Op::CopyElement { .. }
        | Op::MoveElement { .. }
        | Op::AddDefinition { .. }
        | Op::Remove { .. } => 49,
        Op::SetConditionalAppearance { .. } => 51,
        Op::SetListConditionalAppearance { .. } => 52,
        Op::RenameAttribute { .. } => 57,
        Op::CopyElements { .. }
        | Op::PasteElements { .. }
        | Op::MoveElements { .. }
        | Op::GroupElements { .. }
        | Op::UngroupElements { .. } => 58,
        Op::AddTablePart { .. } => 59,
        Op::SetUseAlways { .. } => 127,
        Op::RemoveChoiceLink { .. } | Op::SetChoiceLinkSource { .. } => 129,
        Op::AddChoiceLink { .. } => 130,
    }
}

fn variants(schema: &Value) -> BTreeMap<&str, &Value> {
    let items = schema["$defs"]["formOperation"]["oneOf"]
        .as_array()
        .unwrap();
    let mut result = BTreeMap::new();
    for item in items {
        let kind = item["properties"]["kind"]["const"].as_str().unwrap();
        assert!(result.insert(kind, item).is_none(), "duplicate {kind}");
    }
    result
}

#[test]
fn form_edit_fields_and_required_keys_match_serde() {
    let schemas = request_schemas(API_MINOR);
    let schema = &schemas["form-edit"];
    assert_eq!(schema["properties"]["schemaVersion"], json!({"const":1}));
    assert_eq!(schema["additionalProperties"], false);
    let request = &schema["properties"]["request"];
    assert_eq!(request["additionalProperties"], false);
    assert_eq!(request["properties"]["operations"]["maxItems"], 1024);
    assert_eq!(
        request["properties"]["operations"]["items"]["$ref"],
        "#/$defs/formOperation"
    );
    let mut remaining = variants(schema);
    assert_eq!(remaining.len(), 21);
    for example in examples() {
        let input =
            json!({"form":"document:Sale/form:Card","snapshot":"snapshot","operations":[example]});
        let typed: FormEditRequest = serde_json::from_value(input).unwrap();
        // Serialization materializes optional fields omitted by the minimal examples.
        let full = json!(typed.operations[0]);
        let kind = example["kind"].as_str().unwrap();
        assert_eq!(full["kind"], kind);
        let variant = remaining
            .remove(kind)
            .unwrap_or_else(|| panic!("missing {kind}"));
        assert_eq!(variant["type"], "object");
        assert_eq!(variant["additionalProperties"], false);
        let fields = full.as_object().unwrap();
        let properties = variant["properties"].as_object().unwrap();
        assert_eq!(properties.len(), fields.len(), "{kind}");
        let mut required = BTreeSet::new();
        for field in fields.keys() {
            assert!(properties.contains_key(field), "{kind}.{field}");
            let mut omitted = full.clone();
            omitted.as_object_mut().unwrap().remove(field);
            if serde_json::from_value::<FormOperation>(omitted).is_err() {
                required.insert(field.as_str());
            }
        }
        let declared = variant["required"].as_array().unwrap();
        assert_eq!(declared.len(), required.len(), "{kind}");
        for key in declared {
            assert!(required.remove(key.as_str().unwrap()), "{kind}.{key}");
        }
        let mut extra = full;
        extra["unknown"] = json!(true);
        assert!(serde_json::from_value::<FormOperation>(extra).is_err());
    }
    assert!(remaining.is_empty(), "unexpected operations: {remaining:?}");
}

#[test]
fn cli_event_check_does_not_extend_negotiated_form_operations() {
    for minor in [49, API_MINOR] {
        let schemas = request_schemas(minor);
        let event = variants(&schemas["form-edit"])["setEvent"];
        assert!(event["properties"].get("requireExisting").is_none());
        for flag in [true, false] {
            let preview = json!({"request":{"operations":[{
                "kind":"setEvent","target":{"kind":"root"},"event":"OnOpen",
                "handler":"OpenCard","requireExisting":flag
            }]}});
            let apply = json!({"prepared":preview});
            for (method, args) in [
                ("metadata/previewFormEdit", &preview),
                ("metadata/applyFormEdit", &apply),
            ] {
                assert_eq!(
                    check_client_version(minor, method, args),
                    Err(error(-32602))
                );
            }
        }
    }
}

#[test]
fn form_edit_schema_tracks_preview_and_apply_versions() {
    let mut operations = examples();
    for operation in &mut operations {
        if operation["kind"] == "addDefinition" {
            operation.as_object_mut().unwrap().remove("table");
        }
    }
    for minor in [
        49, 50, 51, 52, 56, 57, 58, 59, 126, 127, 128, 129, 130, API_MINOR,
    ] {
        let schemas = request_schemas(minor);
        let schema = &schemas["form-edit"];
        let mut published = variants(schema);
        assert_eq!(schema["$defs"]["appearanceRule"].is_object(), minor >= 51);
        assert_eq!(
            published["addDefinition"]["properties"]
                .get("table")
                .is_some(),
            minor >= 59
        );
        for operation in &operations {
            let kind = operation["kind"].as_str().unwrap();
            let expected = minor >= since(&serde_json::from_value(operation.clone()).unwrap());
            assert_eq!(published.remove(kind).is_some(), expected, "{minor} {kind}");
            let preview = json!({"request":{"operations":[operation]}});
            let apply = json!({"prepared":preview});
            for (method, args) in [
                ("metadata/previewFormEdit", &preview),
                ("metadata/applyFormEdit", &apply),
            ] {
                let result = check_client_version(minor, method, args);
                assert_eq!(
                    result,
                    if expected { Ok(()) } else { Err(error(-32602)) },
                    "{minor} {kind} {method}"
                );
            }
        }
        assert!(published.is_empty());
    }
}

#[test]
fn form_edit_discovery_flags_require_the_negotiated_version() {
    for (method, first) in [
        ("metadata/formEditSchema", 49),
        ("metadata/previewFormEdit", 49),
        ("metadata/applyFormEdit", 49),
        ("metadata/formClipboard", 58),
    ] {
        assert_eq!(
            check_client_version(first - 1, method, &json!({})),
            Err(error(-32601))
        );
        assert!(check_client_version(first, method, &json!({})).is_ok());
    }
    for (flag, minor) in [
        ("includeUseAlways", 127),
        ("includeChoiceLinks", 129),
        ("includeChoiceLinkAdds", 130),
    ] {
        let args = json!({(flag):false});
        assert_eq!(
            check_client_version(minor - 1, "metadata/formEditSchema", &args),
            Err(error(-32602))
        );
        assert!(check_client_version(minor, "metadata/formEditSchema", &args).is_ok());
    }
}

#[test]
fn form_edit_extended_conditions_require_minor_52() {
    let preview = json!({"request":{"operations":[{"kind":"setConditionalAppearance","rules":[{
        "conditions":[{"kind":"group","enabled":true,"group":"OrGroup","items":[{
            "kind":"comparison","field":"Date","enabled":true,"operator":"InList",
            "operand":{"kind":"values","value":[{"kind":"date","value":"2026-12-26"}]}
        }]}]
    }]}]}});
    let apply = json!({"prepared":preview});
    for minor in [51, 52] {
        let schemas = request_schemas(minor);
        let condition =
            &schemas["form-edit"]["$defs"]["appearanceCondition"]["oneOf"][0]["properties"];
        assert_eq!(
            condition["operator"]["enum"]
                .as_array()
                .unwrap()
                .contains(&json!("InList")),
            minor == 52
        );
        assert_eq!(
            condition["operand"]["anyOf"][1]["properties"]["kind"]["enum"]
                .as_array()
                .unwrap()
                .contains(&json!("date")),
            minor == 52
        );
        for (method, args) in [
            ("metadata/previewFormEdit", &preview),
            ("metadata/applyFormEdit", &apply),
        ] {
            assert_eq!(
                check_client_version(minor, method, args).is_ok(),
                minor == 52
            );
        }
    }
}
