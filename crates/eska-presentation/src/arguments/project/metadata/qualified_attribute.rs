//! Strict Tools transport for ordinary attributes. The component still resolves
//! the live owner profile and validates the values with the native planner.

use serde_json::{Value, json};

/// An older component rejects this extra envelope key before it can apply a
/// primitive plan using only its prepared member. Never accept it from Tools callers.
pub const VERSION_FIELD: &str = "qualifiedAttributeVersion";

pub const VERSION: u32 = 1;

/// Both ends of the transport must inspect the same semantic request.
#[must_use]
pub fn request<'a>(field: &str, body: &'a Value) -> &'a Value {
    match field {
        "request" => &body["request"],
        "plan" => &body["result"]["prepared"]["request"],
        _ => &Value::Null,
    }
}

/// The static plan and live request share a wire shape. The live owner supplies limits.
#[must_use]
pub fn string_schema() -> Value {
    json!({
        "type":"object","additionalProperties":false,"required":["kind","length","fixed"],
        "properties":{
            "kind":{"const":"string"},"length":{"type":"integer","minimum":0},"fixed":{"type":"boolean"}
        }
    })
}

#[must_use]
pub fn number_schema() -> Value {
    json!({
        "type":"object","additionalProperties":false,
        "required":["kind","digits","fractionDigits","nonNegative"],
        "properties":{
            "kind":{"const":"number"},"digits":{"type":"integer","minimum":0},
            "fractionDigits":{"type":"integer","minimum":0},"nonNegative":{"type":"boolean"}
        }
    })
}

fn owner_id(id: &str) -> bool {
    let mut parts = id.split('/');
    let Some(("catalog" | "document", name)) = parts.next().and_then(|s| s.split_once(':')) else {
        return false;
    };
    let valid = |name: &str| !name.is_empty() && !name.contains([':', '\\', '\0']);
    valid(name)
        && parts.next().is_none_or(|part| {
            part.strip_prefix("tabular-section:").is_some_and(valid) && parts.next().is_none()
        })
}

/// Check both request and saved-plan inputs before Serde supplies CLI defaults.
#[must_use]
pub fn matches_request(request: &Value) -> bool {
    if request["kind"] != "attribute" || !request["owner"].as_str().is_some_and(owner_id) {
        return false;
    }
    // Serde can decode a struct from a positional sequence. The Tools schema
    // permits only named language/content objects, including before preview.
    if let Some(synonyms) = request.get("synonyms")
        && !synonyms
            .as_array()
            .is_some_and(|items| items.iter().all(Value::is_object))
    {
        return false;
    }
    let Some([item]) = request["types"].as_array().map(Vec::as_slice) else {
        return false;
    };
    let Some(fields) = item.as_object() else {
        return false;
    };
    match item["kind"].as_str() {
        Some("string") => {
            fields.len() == 3 && item["length"].is_u64() && item["fixed"].is_boolean()
        }
        Some("number") => {
            fields.len() == 4
                && item["digits"].is_u64()
                && item["fractionDigits"].is_u64()
                && item["nonNegative"].is_boolean()
        }
        _ => false,
    }
}
