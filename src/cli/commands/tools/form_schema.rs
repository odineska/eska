//! The full response remains the source of editing contracts. A projection only verifies state.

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

pub(super) fn describe(descriptor: &mut Value) {
    descriptor["projection"] = json!({
        "version":FormSchemaSection::PROJECTION_VERSION,
        "default":"full","purpose":"verify","writableIsAuthorization":false,
        "catalogsFrom":{
            "tool":NAME,"copyIfPresent":["project","formId"],"omit":["sections"],
            "pointers":CATALOGS.map(|key| format!("/result/{key}"))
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
    let result = json!({
        "type":"object",
        "required":["schemaVersion","form","path","snapshot","xmlContext","writable","nodes"],
        "properties":{
            "schemaVersion":{"const":1},"form":text,
            "path":{"type":"object","required":["encoding","value"],
                "properties":{"encoding":text,"value":text}},
            "snapshot":{"type":"string","pattern":"^[0-9a-f]{64}$"},
            "xmlContext":{"type":"object","required":["targetKind"],
                "properties":{"targetKind":{"const":"formPayload"}}},
            "writable":{"type":"boolean"},"nodes":{"type":"array","items":node},
            "projection":{"const":FormSchemaSection::Nodes.projection()}
        },
        "oneOf":[
            {"required":CATALOGS,"not":{"required":["projection"]}},
            {"required":["projection"],"maxProperties":8}
        ]
    });
    descriptor["outputSchema"] = json!({
        "$schema":"https://json-schema.org/draft/2020-12/schema",
        "type":"object","required":["schema_version","result"],"additionalProperties":false,
        "properties":{"schema_version":{"const":1},"result":result}
    });
}

/// Check the requested branch even when a mismatched component reports success.
/// The caller has already checked the envelope version and exit status.
pub(super) fn valid_projection(response: &Value, form: &Value) -> bool {
    let result = &response["result"];
    let Some(writable) = result["writable"].as_bool() else {
        return false;
    };
    response.as_object().is_some_and(|map| map.len() == 2)
        && result.as_object().is_some_and(|map| map.len() == 8)
        && result["schemaVersion"] == 1
        && result["projection"] == FormSchemaSection::Nodes.projection()
        && &result["form"] == form
        && valid_path(&result["path"])
        && valid_snapshot(&result["snapshot"])
        && result["xmlContext"]["targetKind"] == "formPayload"
        && result["nodes"]
            .as_array()
            .is_some_and(|nodes| nodes.iter().all(|node| valid_node(node, writable)))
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
