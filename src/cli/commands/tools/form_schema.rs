//! Form projections read either nodes or the generated types of one declared owner.

use eska_presentation::arguments::project::metadata::FormSchemaSection;
use serde::de::{self, Deserializer, MapAccess, Visitor};
use serde_json::{Value, json};

pub(super) const NAME: &str = "metadata.form_schema";
pub(super) const SECTION: &str = FormSchemaSection::Nodes.as_str();

const CATALOGS: [&str; 6] = [
    "elementKinds",
    "definitionKinds",
    "propertyCaptions",
    "choiceCaptions",
    "requestSchemas",
    "typeOptions",
];

/// Reject duplicate selectors before a JSON map can silently keep only the last one.
pub(super) fn parse_fields(bytes: &[u8]) -> serde_json::Result<Value> {
    struct Fields;
    impl<'de> Visitor<'de> for Fields {
        type Value = Value;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("form schema arguments")
        }

        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
            let mut fields = serde_json::Map::new();
            while let Some((key, value)) = map.next_entry::<String, Value>()? {
                if fields.insert(key, value).is_some() {
                    return Err(de::Error::custom("duplicate field"));
                }
            }
            Ok(Value::Object(fields))
        }
    }
    let mut parser = serde_json::Deserializer::from_slice(bytes);
    let value = parser.deserialize_map(Fields)?;
    parser.end()?;
    Ok(value)
}

pub(super) fn owner_schema() -> Value {
    json!({"type":"string","pattern":r"^(catalog|document):[^/\\:\u0000]+$"})
}

pub(super) fn valid_owner(id: &str) -> bool {
    id.split_once(':').is_some_and(|(kind, name)| {
        matches!(kind, "catalog" | "document")
            && !name.is_empty()
            && !name.contains(['/', '\\', ':', '\0'])
    })
}

pub(super) fn describe(descriptor: &mut Value) {
    descriptor["inputSchema"]["$schema"] = json!("https://json-schema.org/draft/2020-12/schema");
    descriptor["inputSchema"]["not"] = json!({"required":["sections","typeOwnerId"]});
    descriptor["inputSchema"]["examples"] = json!([
        {"formId":"document:Sale/form:Card","typeOwnerId":"catalog:Goods"}
    ]);
    descriptor["projection"] = json!({
        "version":FormSchemaSection::PROJECTION_VERSION,
        "default":"full","purpose":"verify","writableIsAuthorization":false,
        "catalogsFrom":{
            "tool":NAME,"copyIfPresent":["project","formId"],"omit":["sections","typeOwnerId"],
            "pointers":CATALOGS.map(|key| format!("/result/{key}"))
        },
        "typeOptionsFrom":{
            "tool":NAME,"copyIfPresent":["project","formId"],"omit":["sections"],
            "field":"typeOwnerId","pointer":"/result/typeOptions/choices",
            "ownerFrom":{"tool":"metadata.list","copyIfPresent":["project"],
                "kinds":["catalog","document"],"topLevel":true,
                "pointer":"/result/objects","itemPointer":"/id/objectId"},
            "editRequestSchemaFrom":{"tool":"metadata.object_schema","copyIfPresent":["project"],
                "pointer":"/result/requestSchemas/form-edit"},
            "sameProject":true,"previewRequired":true,"automaticRetry":false
        }
    });
    let text = json!({"type":"string","minLength":1});
    let property = json!({
        "type":"object","required":["property","writable"],
        "properties":{"property":{"type":"object"},"writable":{"type":"boolean"}}
    });
    let node = json!({
        "type":"object","required":["target","kind","properties"],
        "properties":{
            "target":{"type":"object","required":["kind"],"properties":{"kind":text}},
            "kind":text,"properties":{"type":"array","items":property}
        }
    });
    let mut full = CATALOGS.to_vec();
    full.push("nodes");
    let result = json!({
        "type":"object",
        "required":["schemaVersion","form","path","snapshot","xmlContext","writable"],
        "properties":{
            "schemaVersion":{"const":1},"form":text,
            "path":{"type":"object","required":["encoding","value"],
                "properties":{"encoding":text,"value":text}},
            "snapshot":{"type":"string","pattern":"^[0-9a-f]{64}$"},
            "xmlContext":{"type":"object","required":["targetKind"],
                "properties":{"targetKind":{"const":"formPayload"}}},
            "writable":{"type":"boolean"},"nodes":{"type":"array","items":node}
        },
        "oneOf":[
            {"required":full,"not":{"required":["projection"]}},
            {"required":["projection","nodes"],"maxProperties":8,
                "properties":{"projection":{"const":FormSchemaSection::Nodes.projection()}}},
            type_branch(&text)
        ]
    });
    descriptor["outputSchema"] = json!({
        "$schema":"https://json-schema.org/draft/2020-12/schema",
        "type":"object","required":["schema_version","result"],"additionalProperties":false,
        "properties":{"schema_version":{"const":1},"result":result}
    });
}

fn type_branch(text: &Value) -> Value {
    let projection = json!({
        "type":"object","required":["version","sections","typeOwnerId"],"additionalProperties":false,
        "properties":{"version":{"const":FormSchemaSection::PROJECTION_VERSION},
            "sections":{"const":["typeOptions"]},"typeOwnerId":owner_schema()}
    });
    let choice = json!({
        "type":"object","required":["key","member","metadataKind","caption"],
        "properties":{
            "key":{"type":"object","required":["namespace","name"],
                "properties":{"namespace":text,"name":text}},
            "member":{"const":"Type"},"metadataKind":{"enum":["catalog","document"]},
            "caption":{"type":"object","required":["ru-RU","en-US"],
                "properties":{"ru-RU":text,"en-US":text}}
        }
    });
    json!({
        "required":["projection","typeOptions"],"maxProperties":8,
        "properties":{"projection":projection,"typeOptions":{
            "type":"object","required":["choices","limits","qualifiers"],"additionalProperties":false,
            "properties":{"choices":{"type":"array","minItems":1,"uniqueItems":true,"items":choice},
                "limits":{"type":"object"},"qualifiers":{"type":"object"}}
        }}
    })
}

/// Check the requested branch even when a mismatched component reports success.
/// The caller has already checked the envelope version and exit status.
pub(super) fn valid_projection(response: &Value, input: &Value) -> bool {
    let result = &response["result"];
    let Some(writable) = result["writable"].as_bool() else {
        return false;
    };
    response.as_object().is_some_and(|map| map.len() == 2)
        && result.as_object().is_some_and(|map| map.len() == 8)
        && result["schemaVersion"] == 1
        && result["form"] == input["formId"]
        && valid_path(&result["path"])
        && valid_snapshot(&result["snapshot"])
        && result["xmlContext"]["targetKind"] == "formPayload"
        && input["typeOwnerId"].as_str().map_or_else(
            || {
                result["projection"] == FormSchemaSection::Nodes.projection()
                    && result["nodes"]
                        .as_array()
                        .is_some_and(|nodes| nodes.iter().all(|node| valid_node(node, writable)))
            },
            |owner| {
                result["projection"] == FormSchemaSection::type_projection(owner)
                    && super::form_properties::valid_context(&result["xmlContext"])
                    && valid_types(&result["typeOptions"], owner)
            },
        )
}

fn valid_types(options: &Value, owner: &str) -> bool {
    let Some((kind, _)) = owner.split_once(':') else {
        return false;
    };
    options.as_object().is_some_and(|map| map.len() == 3)
        && options["limits"].is_object()
        && options["qualifiers"].is_object()
        && options["choices"].as_array().is_some_and(|choices| {
            FormSchemaSection::matches_type_owner(choices, owner)
                && choices.iter().all(|choice| {
                    choice["metadataKind"] == kind
                        && choice["member"] == "Type"
                        && nonempty(&choice["caption"]["ru-RU"])
                        && nonempty(&choice["caption"]["en-US"])
                })
        })
}

pub(super) fn valid_snapshot(value: &Value) -> bool {
    value.as_str().is_some_and(|hash| {
        hash.len() == 64 && hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    })
}

pub(super) fn valid_path(path: &Value) -> bool {
    let Some(value) = path["value"].as_str().filter(|s| !s.is_empty()) else {
        return false;
    };
    let width = match path["encoding"].as_str() {
        Some("utf-8") => {
            return !value.contains('\0')
                && std::path::Path::new(value)
                    .components()
                    .all(|part| matches!(part, std::path::Component::Normal(_)));
        }
        Some("percent") => 3,
        Some("utf-16-percent") => 5,
        _ => return false,
    };
    // The path DTO escapes every byte or UTF-16 code unit, including literal '%'.
    value.as_bytes().chunks(width).all(|chunk| {
        chunk.len() == width && chunk[0] == b'%' && chunk[1..].iter().all(u8::is_ascii_hexdigit)
    })
}

pub(super) fn valid_node(node: &Value, writable: bool) -> bool {
    nonempty(&node["target"]["kind"])
        && nonempty(&node["kind"])
        && node["properties"].as_array().is_some_and(|rows| {
            rows.iter().all(|row| {
                row["property"].is_object()
                    && match row["writable"].as_bool() {
                        Some(true) => writable && row.get("reason").is_none(),
                        Some(false) => true,
                        None => false,
                    }
            })
        })
}

fn nonempty(value: &Value) -> bool {
    value
        .as_str()
        .is_some_and(|s| !s.is_empty() && !s.contains('\0'))
}
