//! The field selects a request shape. Only the existing planner can validate a concrete edit.

use crate::ide::authoring::contracts::{object, operation, property_key};
use eska_project_core::project::{
    metadata_edit::{EditableField, ScalarSchema, ValueConstraints, ValueDomain},
    metadata_model::{MetadataKind, ObjectId},
    metadata_workspace::property_requires_context,
};
use serde_json::{Value, json};

pub(super) const TYPES_TOOL: &str = "metadata.property_types";
pub(super) const SCHEMA_VERSION: u32 = 1;

/// Keep potentially large project choices lazy. The CLI envelope is replaced by context in RPC.
pub(super) fn routes(id: &ObjectId) -> Value {
    json!({
        "schemaVersion":SCHEMA_VERSION, "objectId":id, "scope":"fields", "unlistedFields":"unsupported",
        "resultList":"choices",
        "rpcContext":["sessionId","projectId","generation"],
        "preview":{"cli":"check","tool":"metadata.property_preview","rpc":"metadata/previewProperty","requestSchema":"change"},
        "sources":{
            "types":{"cli":"types","tool":TYPES_TOOL,"rpc":"metadata/propertyTypeChoices",
                "requestSchema":"types","resultMember":"key","requiresKey":false},
            "choices":{"cli":"choices","tool":"metadata.property_choices","rpc":"metadata/propertyReferenceChoices",
                "requestSchema":"choices","resultMember":"value","requiresKey":false},
            "valueChoices":{"cli":"choices","tool":"metadata.property_choices","rpc":"metadata/propertyValueChoices",
                "requestSchema":"choices","resultMember":"value","requiresKey":true}
        }
    })
}

/// The editor kind alone is insufficient: a typed reference selects its values by the chosen key.
pub(super) const fn value_source(constraints: &ValueConstraints) -> &'static str {
    match constraints {
        ValueConstraints::Reference => "valueChoices",
        ValueConstraints::Boolean
        | ValueConstraints::String { .. }
        | ValueConstraints::Number { .. }
        | ValueConstraints::Date { .. } => "schema",
    }
}

pub(super) fn field(
    owner: MetadataKind,
    field: &EditableField,
    writable: bool,
    has_context: bool,
) -> Value {
    let context = property_requires_context(owner, &field.path);
    let (kind, input, multiple, source) = match &field.schema {
        ScalarSchema::Text { .. }
        | ScalarSchema::Boolean
        | ScalarSchema::Integer { .. }
        | ScalarSchema::UnsignedInteger { .. }
        | ScalarSchema::Decimal { .. }
        | ScalarSchema::Enum { .. } => ("text", "value", false, "schema"),
        ScalarSchema::Reference { .. } => ("text", "value", false, "choices"),
        ScalarSchema::References { .. } => ("references", "values", true, "choices"),
        ScalarSchema::DataType { .. } => ("dataType", "key", false, "types"),
        ScalarSchema::Types { .. } => ("types", "keys", true, "types"),
        ScalarSchema::Value { .. } => ("value", "value", false, "schema"),
    };
    let status = if !writable {
        "readOnly"
    } else if context && !has_context {
        "dependencyUnavailable"
    } else {
        "previewRequired"
    };
    let mut result = json!({
        "status":status, "changeKind":kind, "input":input, "multiple":multiple,
        "source":source, "contextSnapshotRequired":context
    });
    match &field.schema {
        ScalarSchema::Boolean => result["values"] = json!(ScalarSchema::BOOLEAN_VALUES),
        ScalarSchema::Enum { values, .. } => result["values"] = json!(values),
        ScalarSchema::Reference { nullable: true, .. }
        | ScalarSchema::Decimal { nullable: true } => {
            result["clear"] = json!({"value":""});
        }
        ScalarSchema::Value { key, types, domain } => {
            result["keySource"] = json!("schema.types");
            result["clear"] = json!({"key":null,"value":""});
            // A stored annotation need not be one of the safe keys of the current attribute.
            result["currentKeyStatus"] = json!(match key {
                None => "unset",
                Some(key) if types.iter().any(|choice| choice.key == *key) => "listed",
                Some(_) => "unknown",
            });
            if matches!(domain, Some(ValueDomain::ChoiceParameter)) {
                // Primitive keys are already described in schema.types, only new references need resolution.
                result["additionalKeys"] =
                    json!({"source":"types","excludeListedKeys":true,"valueSource":"valueChoices"});
            }
        }
        _ => (),
    }
    result
}

/// Standalone Draft 2020-12 schemas for the inner CLI/Tools request, not the outer tool arguments.
pub(super) fn request_schemas() -> Value {
    let key = property_key();
    let step = object(
        json!({"key":key,"occurrence":{"type":"integer","minimum":0,"maximum":usize::MAX}}),
        &["key", "occurrence"],
    );
    let base = json!({
        "schemaVersion":{"const":SCHEMA_VERSION}, "objectId":{"type":"string","minLength":1},
        "path":{"type":"array","minItems":1,"items":step}
    });
    let request = |properties: Value, extra: &[&str]| {
        let mut required = vec!["schemaVersion", "objectId", "path"];
        required.extend_from_slice(extra);
        let mut schema = object(properties, &required);
        schema["$schema"] = json!("https://json-schema.org/draft/2020-12/schema");
        schema
    };
    let types = request(base.clone(), &[]);
    let mut choices = base.clone();
    choices["key"] = key;
    let mut change = base;
    change["snapshot"] = json!({"type":"string"});
    change["contextSnapshot"] = json!({"type":["string","null"]});
    change["change"] = change_schema();
    json!({
        "types":types,
        "choices":request(choices, &[]),
        "change":request(change, &["snapshot","change"])
    })
}

fn change_schema() -> Value {
    let key = property_key();
    let string = json!({"type":"string"});
    let mut typed = operation(
        "value",
        json!({"key":{"oneOf":[key,{"type":"null"}]},"value":string}),
        &["value"],
    );
    // Option<PropertyKey> accepts a missing key for nil, but nil never carries text.
    typed["if"] = json!({"required":["key"],"properties":{"key":{"type":"object"}}});
    typed["else"] = json!({"properties":{"value":{"const":""}}});
    json!({"oneOf":[
        operation("text", json!({"value":string}), &["value"]),
        operation("dataType", json!({"key":key}), &["key"]),
        operation("references", json!({"values":{"type":"array","items":string}}), &["values"]),
        operation("types", json!({"keys":{"type":"array","items":key}}), &["keys"]),
        typed,
        // These two shapes address choiceLinkList only, never an editable leaf.
        operation("addChoiceLink", json!({"name":string,"source":string}), &["name","source"]),
        operation("removeChoiceLink", json!({"name":string}), &["name"])
    ]})
}

#[cfg(test)]
mod tests {
    use super::*;
    use eska_project_core::project::{
        metadata_edit::{FieldStep, PropertyChange},
        metadata_model::PropertyKey,
    };
    use std::collections::BTreeSet;

    #[test]
    fn property_discovery_schemas_cover_serialized_change_shapes() {
        let key = PropertyKey {
            namespace: Some("urn:test".to_owned()),
            name: "T".to_owned(),
        };
        let samples = [
            PropertyChange::Text {
                value: "true".to_owned(),
            },
            PropertyChange::DataType { key: key.clone() },
            PropertyChange::References {
                values: vec!["Document.D".to_owned()],
            },
            PropertyChange::Types {
                keys: vec![key.clone()],
            },
            PropertyChange::Value {
                key: Some(key),
                value: String::new(),
            },
            PropertyChange::AddChoiceLink {
                name: "N".to_owned(),
                source: "S".to_owned(),
            },
            PropertyChange::RemoveChoiceLink {
                name: "N".to_owned(),
            },
        ];
        let schemas = request_schemas();
        let variants = schemas["change"]["properties"]["change"]["oneOf"]
            .as_array()
            .unwrap();
        assert_eq!(samples.len(), variants.len());
        for sample in samples {
            let wire = json!(sample);
            let schema = variants
                .iter()
                .find(|s| s["properties"]["kind"]["const"] == wire["kind"])
                .unwrap();
            assert_eq!(schema["additionalProperties"], false);
            assert_eq!(
                schema["properties"]
                    .as_object()
                    .unwrap()
                    .keys()
                    .collect::<BTreeSet<_>>(),
                wire.as_object().unwrap().keys().collect::<BTreeSet<_>>()
            );
            assert!(
                schema["required"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|key| wire.get(key.as_str().unwrap()).is_some())
            );
        }
        assert!(schemas["types"]["properties"].get("key").is_none());
        assert!(schemas["choices"]["properties"]["key"].is_object());
        for name in ["types", "choices"] {
            assert_eq!(
                schemas[name]["required"],
                json!(["schemaVersion", "objectId", "path"])
            );
            assert_eq!(schemas[name]["additionalProperties"], false);
            assert!(schemas[name]["properties"].get("snapshot").is_none());
        }
    }

    #[test]
    fn property_discovery_does_not_offer_an_unknown_stored_type() {
        let unknown = PropertyKey {
            namespace: Some("urn:unknown".to_owned()),
            name: "Missing".to_owned(),
        };
        let item = EditableField {
            path: vec![FieldStep {
                key: unknown.clone(),
                occurrence: 0,
            }],
            language: None,
            value: "opaque".to_owned(),
            schema: ScalarSchema::Value {
                key: Some(unknown),
                domain: None,
                types: Vec::new(),
            },
        };
        let result = field(MetadataKind::Attribute, &item, true, false);
        assert_eq!(result["currentKeyStatus"], "unknown");
        assert_eq!(result["keySource"], "schema.types");
        assert!(result.get("additionalKeys").is_none());
        assert_eq!(
            field(MetadataKind::Attribute, &item, false, false)["status"],
            "readOnly"
        );
    }
}
