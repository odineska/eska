//! Bind a read response to the requested form, selector and optional field.
//! A mismatched component must never silently switch the client to a full schema.

mod schema;

use std::collections::BTreeSet;

use eska_presentation::arguments::project::metadata::form_properties as contract;
use serde_json::{Value, json};

use super::{error, form_schema, workflow};

pub(super) const NAME: &str = "metadata.form_properties";

pub(super) fn describe(descriptor: &mut Value) {
    schema::describe(descriptor);
    descriptor["errorSchema"] = workflow::error_schema();
}

pub(super) fn envelope(failure: Value) -> Value {
    let mut reply = json!({"schema_version":1});
    reply["error"] = failure;
    reply
}

pub(super) fn arguments(input: &mut Value) -> Result<(Vec<String>, Vec<u8>), Value> {
    let mut flags = Vec::new();
    if let Some(project) = input.as_object_mut().and_then(|map| map.remove("project")) {
        if !super::Input::Text.accepts(&project) {
            return Err(error("invalid_field", json!({"field":"project"})));
        }
        flags.push(format!(
            "--project={}",
            project.as_str().unwrap_or_default()
        ));
    }
    contract::request(input).map_err(envelope)?;
    let payload = serde_json::to_vec(input).map_err(|_| error("invalid_arguments", json!({})))?;
    Ok((flags, payload))
}

pub(super) fn valid_response(response: &Value, input: &Value) -> bool {
    if response.as_object().is_none_or(|map| map.len() != 2) {
        return false;
    }
    if let Some(failure) = response.get("error") {
        return (failure["kind"].is_string() && failure["details"].is_object())
            || (failure["code"].is_i64() && failure["message"].is_string());
    }
    let result = &response["result"];
    let Some(writable) = result["writable"].as_bool() else {
        return false;
    };
    let Some(kind) = result["nodeKind"].as_str() else {
        return false;
    };
    let expected = 11
        + usize::from(input.get("target").is_some())
        + usize::from(input.get("property").is_some());
    result.as_object().is_some_and(|map| map.len() == expected)
        && result["schemaVersion"] == 1
        && result["discoveryVersion"] == contract::VERSION
        && result["form"] == input["formId"]
        && has_size(&result["path"], 2)
        && form_schema::valid_path(&result["path"])
        && form_schema::valid_snapshot(&result["snapshot"])
        && valid_context(&result["xmlContext"])
        && contract::node_kinds().contains(&kind)
        && result.get("property") == input.get("property")
        && input.get("target").map_or_else(
            || input["nodeKind"] == kind && result.get("node").is_none(),
            |target| {
                let node = &result["node"];
                &node["target"] == target
                    && node["kind"] == kind
                    && form_schema::valid_node(node, writable)
                    && node["layoutChild"].is_boolean()
                    && node["qualifiers"].is_array()
                    && node.get("parent").is_some()
                    && nullable_text(node, "name")
                    && node["properties"].as_array().is_some_and(|rows| {
                        rows.iter().all(|row| {
                            has_size(row, 2 + usize::from(row.get("reason").is_some()))
                                && row
                                    .get("reason")
                                    .is_none_or(|reason| member(reason, &schema::REASONS))
                        })
                    })
            },
        )
        && valid_catalog(result)
}

fn member(value: &Value, choices: &[&str]) -> bool {
    value.as_str().is_some_and(|s| choices.contains(&s))
}

fn has_size(value: &Value, size: usize) -> bool {
    value.as_object().is_some_and(|map| map.len() == size)
}

fn nullable_text(object: &Value, key: &str) -> bool {
    object
        .get(key)
        .is_some_and(|v| v.is_string() || v.is_null())
}

fn valid_version(value: &Value) -> bool {
    has_size(value, 2)
        && nullable_text(value, "version")
        && member(&value["status"], &schema::XML_STATUSES)
}

pub(super) fn valid_context(context: &Value) -> bool {
    let owner = context.get("formOwnerXml");
    has_size(context, 13 + usize::from(owner.is_some()))
        && context["targetKind"] == "formPayload"
        && context["sourceFormat"] == "designer-xml"
        && valid_version(&context["formDescriptorXml"])
        && owner.is_none_or(valid_version)
        && member(&context["rootXmlStatus"], &schema::XML_STATUSES)
        && member(&context["targetXmlStatus"], &schema::XML_STATUSES)
        && member(&context["compatibilityModeStatus"], &schema::MODE_STATUSES)
        && context["profileOrigin"].is_string()
        && context
            .get("mixedXml")
            .is_some_and(|v| v.is_boolean() || v.is_null())
        && [
            "rootXmlVersion",
            "targetXmlVersion",
            "configuredPlatformVersion",
            "editingProfile",
            "compatibilityMode",
        ]
        .iter()
        .all(|k| nullable_text(context, k))
}

fn pair(value: &Value) -> bool {
    has_size(value, 2) && value["ru-RU"].is_string() && value["en-US"].is_string()
}

fn valid_default(default: &Value) -> bool {
    if member(&default["kind"], &schema::UNIT_DEFAULTS) {
        return has_size(default, 1);
    }
    has_size(default, 2)
        && match default["kind"].as_str() {
            Some("boolean") => default["value"].is_boolean(),
            Some("number") => default["value"].is_i64(),
            Some("choice") => default["value"].is_string(),
            _ => false,
        }
}

fn valid_catalog(result: &Value) -> bool {
    let (Some(fields), Some(labels), Some(choices)) = (
        result["catalog"].as_array(),
        result["propertyCaptions"].as_object(),
        result["choiceCaptions"].as_object(),
    ) else {
        return false;
    };
    let mut ids = BTreeSet::new();
    let mut keys = BTreeSet::new();
    for field in fields {
        let (Some(id), Some(source), Some(name), Some(values)) = (
            field["id"].as_str(),
            field["source"].as_str(),
            field["name"].as_str(),
            field["values"].as_array(),
        ) else {
            return false;
        };
        if id.is_empty()
            || name.is_empty()
            || !keys.insert((source, name))
            || !contract::SOURCES.contains(&source)
            || !labels.get(id).is_some_and(pair)
            || !has_size(
                field,
                7 + usize::from(field.get("defaultCaption").is_some()),
            )
            || !member(&field["editor"], &schema::EDITORS)
            || !member(&field["category"], &schema::CATEGORIES)
            || !valid_default(&field["default"])
            || !values.iter().all(Value::is_string)
            || field.get("defaultCaption").is_some_and(|v| !pair(v))
            || result
                .get("property")
                .is_some_and(|p| p["source"] != source || p["name"] != name)
            || choices.get(id).is_some_and(|vs| {
                vs.as_object().is_none_or(|vs| {
                    vs.iter().any(|(token, caption)| {
                        !pair(caption) || !values.iter().any(|v| v == token)
                    })
                })
            })
        {
            return false;
        }
        ids.insert(id);
    }
    ids.len() == labels.len() && choices.keys().all(|id| ids.contains(id.as_str()))
}

#[cfg(test)]
mod tests {
    use super::{json, valid_catalog, valid_version};

    #[test]
    fn reject_incompatible_backend_catalogs_and_xml_observations() {
        let result = json!({
            "catalog":[{"id":"Visible","name":"Visible","source":"property","category":"main",
                        "editor":"boolean","default":{"kind":"boolean","value":true},"values":[]}],
            "propertyCaptions":{"Visible":{"ru-RU":"Видимость","en-US":"Visible"}},"choiceCaptions":{}
        });
        assert!(valid_catalog(&result));
        for (key, value) in [
            ("editor", json!("unexpected")),
            ("default", json!({"kind":"boolean"})),
            ("values", json!([42])),
            ("writable", json!(true)),
        ] {
            let mut bad = result.clone();
            bad["catalog"][0][key] = value;
            assert!(!valid_catalog(&bad));
        }
        assert!(valid_version(&json!({"version":null,"status":"missing"})));
        assert!(!valid_version(&json!({"status":"missing"})));
        assert!(!valid_version(&json!({"version":null,"status":"other"})));
    }
}
