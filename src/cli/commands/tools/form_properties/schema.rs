//! Discovery schemas for one form target or node kind.

use eska_presentation::arguments::project::metadata::form_properties::{
    SOURCES, VERSION, node_kinds,
};
use serde_json::{Value, json};

const DRAFT: &str = "https://json-schema.org/draft/2020-12/schema";
pub(super) const EDITORS: [&str; 13] = [
    "text",
    "localized",
    "boolean",
    "enum",
    "dialog",
    "binding",
    "reference",
    "shortcut",
    "color",
    "font",
    "number",
    "picture",
    "event",
];
pub(super) const CATEGORIES: [&str; 5] = ["main", "usage", "appearance", "layout", "events"];
pub(super) const UNIT_DEFAULTS: [&str; 5] = ["auto", "autoStretch", "empty", "dialog", "unknown"];
pub(super) const XML_STATUSES: [&str; 5] = [
    "unavailable",
    "missing",
    "malformed",
    "known",
    "unsupported",
];
pub(super) const MODE_STATUSES: [&str; 3] = ["unavailable", "missing", "observed"];
pub(super) const REASONS: [&str; 4] = [
    "duplicate_property",
    "structural_property",
    "unverified_property",
    "unsupported_value",
];

pub(super) fn describe(descriptor: &mut Value) {
    descriptor["discovery"] = json!({
        "version":VERSION,"sameProject":true,"backendNegotiated":false,"writableIsAuthorization":false,
        "targetsFrom":{"tool":"metadata.form_schema","sections":["nodes"],"pointer":"/result/nodes"},
        "editRequestSchemaFrom":{"tool":"metadata.object_schema","copyIfPresent":["project"],"pointer":"/result/requestSchemas/form-edit"},
        "booleanText":["true","false","1","0"],"previewRequired":true
    });
    let mut input = object(json!({
        "project":text(),"formId":text(),"target":reference("target"),
        "nodeKind":reference("nodeKind"),"property":reference("selector")
    }));
    input["required"] = json!(["formId"]);
    input["oneOf"] = json!([{"required":["target"]},{"required":["nodeKind"]}]);
    input["$schema"] = json!(DRAFT);
    input["$defs"] = common();
    descriptor["inputSchema"] = input;

    let mut definitions = common();
    for (name, schema) in output_definitions() {
        definitions[name] = schema;
    }
    let mut output = object(json!({"schema_version":{"const":1},"result":reference("result")}));
    output["$schema"] = json!(DRAFT);
    output["$defs"] = definitions;
    descriptor["outputSchema"] = output;
}

fn object(properties: Value) -> Value {
    let required: Vec<_> = properties
        .as_object()
        .into_iter()
        .flat_map(serde_json::Map::keys)
        .collect();
    let mut schema = json!({"type":"object","additionalProperties":false,"required":required});
    schema["properties"] = properties;
    schema
}

fn optional(mut schema: Value, properties: Value) -> Value {
    if let (Some(target), Value::Object(extra)) = (schema["properties"].as_object_mut(), properties)
    {
        target.extend(extra);
    }
    schema
}

fn reference(name: &str) -> Value {
    json!({"$ref":format!("#/$defs/{name}")})
}

fn text() -> Value {
    json!({"type":"string","minLength":1,"pattern":r"^[^\u0000]+$"})
}

fn array(items: Value) -> Value {
    let mut schema = json!({"type":"array"});
    schema["items"] = items;
    schema
}

fn dictionary(values: Value) -> Value {
    let mut schema = json!({"type":"object"});
    schema["additionalProperties"] = values;
    schema
}

fn common() -> Value {
    json!({
        "target":{"oneOf":[
            object(json!({"kind":{"const":"root"}})),
            object(json!({"kind":{"const":"element"},"id":{"type":"integer","minimum":i64::MIN,"maximum":i64::MAX}})),
            object(json!({"kind":{"enum":["attribute","command","parameter"]},"name":text()}))
        ]},
        "nodeKind":{"enum":node_kinds()},"source":{"enum":SOURCES},
        "selector":object(json!({"source":reference("source"),"name":text()}))
    })
}

fn output_definitions() -> Vec<(&'static str, Value)> {
    vec![
        ("result", result()),
        (
            "pair",
            object(json!({"ru-RU":{"type":"string"},"en-US":{"type":"string"}})),
        ),
        ("field", field()),
        ("xmlStatus", json!({"enum":XML_STATUSES})),
        (
            "version",
            object(json!({"status":reference("xmlStatus"),"version":{"type":["string","null"]}})),
        ),
        ("xmlContext", xml_context()),
        ("node", node()),
        ("row", row()),
        (
            "key",
            object(json!({"name":text(),"namespace":{"type":["string","null"]}})),
        ),
        (
            "qualifier",
            json!({"type":"array","prefixItems":[reference("key"),{"type":"string"}],"minItems":2,"maxItems":2}),
        ),
        (
            "current",
            object(
                json!({"key":reference("key"),"qualifiers":array(reference("qualifier")),"value":reference("value")}),
            ),
        ),
        ("value", value()),
    ]
}

fn result() -> Value {
    let mut result = optional(
        object(json!({
            "schemaVersion":{"const":1},"discoveryVersion":{"const":VERSION},"form":text(),
            "path":object(json!({"encoding":{"enum":["utf-8","percent","utf-16-percent"]},"value":text()})),
            "snapshot":{"type":"string","minLength":64,"maxLength":64,"pattern":"^[0-9a-f]{64}$"},
            "xmlContext":reference("xmlContext"),"writable":{"type":"boolean"},"nodeKind":reference("nodeKind"),
            "catalog":array(reference("field")),"propertyCaptions":dictionary(reference("pair")),
            "choiceCaptions":dictionary(dictionary(reference("pair")))
        })),
        json!({"node":reference("node"),"property":reference("selector")}),
    );
    result["allOf"] = json!([
        {"if":{"required":["property"]},"then":{"properties":{"catalog":{"maxItems":1}}}},
        {"if":{"properties":{"writable":{"const":false}}},"then":{"properties":{"node":{"properties":{"properties":{"items":{"properties":{"writable":{"const":false}}}}}}}}}
    ]);
    result
}

fn field() -> Value {
    let default = json!({"oneOf":[
        object(json!({"kind":{"enum":UNIT_DEFAULTS}})),
        object(json!({"kind":{"const":"boolean"},"value":{"type":"boolean"}})),
        object(json!({"kind":{"const":"number"},"value":{"type":"integer"}})),
        object(json!({"kind":{"const":"choice"},"value":{"type":"string"}}))
    ]});
    optional(
        object(json!({
            "id":text(),"name":text(),"source":reference("source"),
            "editor":{"enum":EDITORS},
            "category":{"enum":CATEGORIES},
            "values":array(json!({"type":"string"})),"default":default
        })),
        json!({"defaultCaption":reference("pair")}),
    )
}

fn xml_context() -> Value {
    optional(
        object(json!({
            "sourceFormat":{"const":"designer-xml"},"targetKind":{"const":"formPayload"},
            "rootXmlVersion":{"type":["string","null"]},"rootXmlStatus":reference("xmlStatus"),
            "targetXmlVersion":{"type":["string","null"]},"targetXmlStatus":reference("xmlStatus"),
            "formDescriptorXml":reference("version"),"mixedXml":{"type":["boolean","null"]},
            "configuredPlatformVersion":{"type":["string","null"]},"editingProfile":{"type":["string","null"]},
            "profileOrigin":text(),"compatibilityMode":{"type":["string","null"]},
            "compatibilityModeStatus":{"enum":MODE_STATUSES}
        })),
        json!({"formOwnerXml":reference("version")}),
    )
}

fn node() -> Value {
    optional(
        object(json!({
            "target":reference("target"),"parent":{"oneOf":[reference("target"),{"type":"null"}]},
            "kind":reference("nodeKind"),"name":{"type":["string","null"]},
            "properties":array(reference("row")),"qualifiers":array(reference("qualifier")),"layoutChild":{"type":"boolean"}
        })),
        json!({"ungroup":{"type":"boolean"},"renameAttribute":{"type":"boolean"},"tableParts":array(text()),"tablePart":text()}),
    )
}

fn row() -> Value {
    let mut row = optional(
        object(json!({"property":reference("current"),"writable":{"type":"boolean"}})),
        json!({
            "reason":{"enum":REASONS}
        }),
    );
    row["if"] = json!({"required":["reason"]});
    row["then"] = json!({"properties":{"writable":{"const":false}}});
    row
}

fn value() -> Value {
    let qualified = object(json!({"text":{"type":"string"},"key":reference("key")}));
    json!({"oneOf":[
        object(json!({"Text":{"type":"string"}})),
        object(json!({"QualifiedText":qualified})),
        object(json!({"TypedText":qualified})),
        object(json!({"Localized":array(object(json!({"language":{"type":"string"},"content":{"type":"string"}})))})),
        object(json!({"Record":array(reference("current"))})),
        object(json!({"Unsupported":{"enum":["MixedContent","InvalidLocalizedText"]}}))
    ]})
}
