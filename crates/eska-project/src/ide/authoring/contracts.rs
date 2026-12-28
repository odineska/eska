//! JSON Schema describes semantic requests; live discovery supplies valid owners and properties.

use eska_project_core::project::{
    metadata_form_edit::FormGroupDirection,
    metadata_model::{MetadataKind, ObjectId},
    metadata_objects::DocumentFormDiscovery,
    metadata_rename::MAX_NAME_UTF16_UNITS,
};
use serde_json::{Value, json};

/// Clients can discover request shapes without reading help or guessing XML structure.
pub(in crate::ide) fn request_schemas(minor: u32) -> Value {
    let string = json!({"type":"string"});
    let optional_id = json!({"type":["string","null"]});
    let values = string_map();
    let references = json!({"type":"object","additionalProperties":{"type":"array","maxItems":100_000,"items":{"type":"string"}}});
    let types = json!({"type":"object","additionalProperties":{"type":"array","maxItems":64,"items":property_key()}});
    let create = object(
        json!({
            "operation":{"const":"create"},"kind":{"enum":MetadataKind::ALL},"name":string,
            "parent":optional_id,"template":optional_id,"propertyValues":values,"propertyReferences":references,"propertyTypes":types,
        }),
        &["operation", "kind", "name"],
    );
    let copy = object(
        json!({
            "operation":{"const":"copy"},"source":string,"name":string,"parent":optional_id,"propertyValues":values,"propertyReferences":references,"propertyTypes":types,
        }),
        &["operation", "source", "name"],
    );
    let delete = object(
        json!({
            "operation":{"const":"delete"},"object":string,"force":{"type":"boolean","default":false},
        }),
        &["operation", "object"],
    );
    json!({
        "create-module":envelope(object(json!({"operation":{"const":"create-module"},"owner":string,"role":{"type":"string"}}), &["operation","owner","role"])),
        "create":envelope(create),"copy":envelope(copy),"delete":envelope(delete),"form-edit":form_edit_schema(minor),
    })
}

/// Keep the generic create contract stable. A wizard request only exists for a
/// concrete owner, and each preset has its own selection and default assignment.
pub(super) fn document_form(
    result: &mut Value,
    owner: &ObjectId,
    discovery: &DocumentFormDiscovery,
) {
    let mut presets = Vec::new();
    let mut supported = Vec::new();
    let mut branches = Vec::new();
    for (preset, state) in &discovery.presets {
        let mut row = json!(state);
        row["preset"] = json!(preset);
        presets.push(row);
        if !state.supported {
            continue;
        }
        supported.push(preset);
        let keys: Vec<_> = state.fields.iter().map(|field| &field.key).collect();
        // Serde treats an absent Option as None. Only replacing an existing
        // assignment requires the member, and only makeDefault compares it.
        let mut check = json!({"properties":{"expectedDefault":{"const":state.default_form}}});
        if state.default_form.is_some() {
            check["required"] = json!(["expectedDefault"]);
        }
        branches.push(json!({
            "properties":{
                "preset":{"const":preset},
                "name":{"default":state.default_name},
                "fields":{"items":{"enum":keys},"maxItems":keys.len()},
                "expectedDefault":{"default":state.default_form}
            },
            "if":{"properties":{"makeDefault":{"const":true}}},
            "then":check
        }));
    }
    result["documentFormWizard"] = json!({
        "owner":owner, "ownerSnapshot":discovery.owner_snapshot,
        "configurationSnapshot":discovery.configuration_snapshot, "presets":presets
    });
    if supported.is_empty() {
        return;
    }
    let mut request = object(
        json!({
            "operation":{"const":"create-document-form"},"owner":{"const":owner},
            "name":{"type":"string","minLength":1,"maxLength":MAX_NAME_UTF16_UNITS},
            "preset":{"enum":supported},
            "fields":{"type":"array","minItems":1,"uniqueItems":true},
            "makeDefault":{"type":"boolean"},"expectedDefault":{"type":["string","null"]}
        }),
        &[
            "operation",
            "owner",
            "name",
            "preset",
            "fields",
            "makeDefault",
        ],
    );
    request["oneOf"] = Value::Array(branches);
    result["requestSchemas"]["create-document-form"] = envelope(request);
    if let Some(operations) = result["operations"].as_array_mut() {
        operations.push(json!("create-document-form"));
    }
}

fn envelope(request: Value) -> Value {
    let mut properties = json!({"schemaVersion":{"const":1}});
    properties["request"] = request;
    let mut schema = object(properties, &["schemaVersion", "request"]);
    schema["$schema"] = json!("https://json-schema.org/draft/2020-12/schema");
    schema
}

pub(in crate::ide) fn object(properties: Value, required: &[&str]) -> Value {
    let mut schema = json!({"type":"object","required":required,"additionalProperties":false});
    schema["properties"] = properties;
    schema
}

fn string_map() -> Value {
    json!({"type":"object","additionalProperties":{"type":"string"}})
}

pub(in crate::ide) fn operation(kind: &str, mut properties: Value, required: &[&str]) -> Value {
    properties["kind"] = json!({"const":kind});
    let mut fields = vec!["kind"];
    fields.extend_from_slice(required);
    object(properties, &fields)
}

/// The same minimum versions govern RPC admission and both discovery responses.
pub(in crate::ide) fn form_operation_minor(kind: &str) -> u32 {
    match kind {
        "setConditionalAppearance" => 51,
        "setListConditionalAppearance" => 52,
        "renameAttribute" => 57,
        "groupElements" | "ungroupElements" | "moveElements" | "copyElements" | "pasteElements" => {
            58
        }
        "addTablePart" => 59,
        "setUseAlways" => 127,
        "setChoiceLinkSource" | "removeChoiceLink" => 129,
        "addChoiceLink" => 130,
        _ => 49,
    }
}

fn form_edit_schema(minor: u32) -> Value {
    let mut operations =
        json!({"type":"array","maxItems":1024,"items":{"$ref":"#/$defs/formOperation"}});
    // Choice link insertion and removal each require a standalone request.
    let exclusive: Vec<_> = ["addChoiceLink", "removeChoiceLink"]
        .into_iter()
        .filter(|kind| minor >= form_operation_minor(kind))
        .collect();
    if !exclusive.is_empty() {
        operations["if"] = json!({"contains":{"type":"object","required":["kind"],"properties":{"kind":{"enum":exclusive}}}});
        operations["then"] = json!({"maxItems":1});
    }
    let form = object(
        json!({"form":{"type":"string"},"snapshot":{"type":"string"},"operations":operations}),
        &["form", "snapshot", "operations"],
    );
    let mut schema = envelope(form);
    schema["$defs"] = form_definitions(minor);
    schema
}

fn form_definitions(minor: u32) -> Value {
    let string = json!({"type":"string"});
    let key = property_key();
    let named = |kind| {
        object(
            json!({"kind":{"const":kind},"name":string}),
            &["kind", "name"],
        )
    };
    let root = object(json!({"kind":{"const":"root"}}), &["kind"]);
    let element_target = object(
        json!({"kind":{"const":"element"},"id":{"type":"integer","minimum":i64::MIN,"maximum":i64::MAX}}),
        &["kind", "id"],
    );
    let attribute_target = named("attribute");
    let target = json!({"oneOf":[
        root,{"$ref":"#/$defs/elementTarget"},{"$ref":"#/$defs/attributeTarget"},named("command"),named("parameter"),
    ]});
    let record = json!({"type":"array","items":{"$ref":"#/$defs/property"}});
    let value = json!({"oneOf":[
        object(json!({"Text":string}), &["Text"]),
        object(json!({"QualifiedText":object(json!({"text":string,"key":key}), &["text","key"])}), &["QualifiedText"]),
        object(json!({"TypedText":object(json!({"text":string,"key":key}), &["text","key"])}), &["TypedText"]),
        object(json!({"Localized":{"type":"array","items":object(json!({"language":string,"content":string}), &["language","content"])}}), &["Localized"]),
        object(json!({"Record":record}), &["Record"]),
    ]});
    let property = object(
        json!({
            "key":key,"qualifiers":{"type":"array","items":{"type":"array","prefixItems":[key,string],"minItems":2,"maxItems":2}},
            "value":{"$ref":"#/$defs/value"},
        }),
        &["key", "qualifiers", "value"],
    );
    let element = object(
        json!({
            "kind":string,"name":string,"properties":record,
            "children":{"type":"array","items":{"$ref":"#/$defs/element"}},
            "auxiliary":{"type":"array","items":{"$ref":"#/$defs/element"}},
        }),
        &["kind", "name"],
    );
    let mut definitions = json!({
        "target":target,"property":property,"value":value,"element":element,
        "elementTarget":element_target,"attributeTarget":attribute_target,
        "layoutParent":{"oneOf":[root,{"$ref":"#/$defs/elementTarget"}]},
        "formOperation":{"oneOf":form_operations(minor, &record)},
    });
    if minor >= form_operation_minor("setConditionalAppearance") {
        let (rule, condition, value) =
            appearance_definitions(minor >= form_operation_minor("setListConditionalAppearance"));
        definitions["appearanceRule"] = rule;
        definitions["appearanceCondition"] = condition;
        definitions["appearanceValue"] = value;
    }
    definitions
}

fn form_operations(minor: u32, record: &Value) -> Vec<Value> {
    let string = json!({"type":"string"});
    let target_ref = json!({"$ref":"#/$defs/target"});
    let element = json!({"$ref":"#/$defs/elementTarget"});
    let rules = json!({"type":"array","maxItems":512,"items":{"$ref":"#/$defs/appearanceRule"}});
    let choice_source = |kind| {
        operation(
            kind,
            json!({"target":element,"parameter":string,"source":string}),
            &["target", "parameter", "source"],
        )
    };
    let mut definition = json!({
        "section":{"enum":["attribute","command","parameter"]},
        "parent":{"anyOf":[target_ref,{"type":"null"}]},"name":string,
        "properties":record,
    });
    if minor >= 59 {
        definition["table"] = json!({"type":["string","null"]});
    }
    let mut operations = vec![
        operation(
            "setConditionalAppearance",
            json!({"rules":rules}),
            &["rules"],
        ),
        operation(
            "setListConditionalAppearance",
            json!({"attribute":string,"rules":rules}),
            &["attribute", "rules"],
        ),
        choice_source("addChoiceLink"),
        operation(
            "removeChoiceLink",
            json!({"target":element,"parameter":string}),
            &["target", "parameter"],
        ),
        choice_source("setChoiceLinkSource"),
        operation(
            "setUseAlways",
            json!({"path":string,"enabled":{"type":"boolean"}}),
            &["path", "enabled"],
        ),
        operation(
            "setProperty",
            json!({"target":target_ref,"property":{"$ref":"#/$defs/property"}}),
            &["target", "property"],
        ),
        operation(
            "removeProperty",
            json!({"target":target_ref,"key":property_key()}),
            &["target", "key"],
        ),
        operation(
            "setEvent",
            json!({"target":target_ref,"event":string,"handler":{"type":["string","null"]}}),
            &["target", "event"],
        ),
    ];
    operations.extend(layout_operations());
    operations.extend([
        operation("addDefinition", definition, &["section", "name"]),
        operation(
            "renameAttribute",
            json!({"target":{"$ref":"#/$defs/attributeTarget"},"name":string}),
            &["target", "name"],
        ),
        operation(
            "remove",
            json!({"target":target_ref,"force":{"type":"boolean","default":false}}),
            &["target"],
        ),
    ]);
    operations.retain(|item| {
        item["properties"]["kind"]["const"]
            .as_str()
            .is_some_and(|kind| minor >= form_operation_minor(kind))
    });
    operations
}

fn layout_operations() -> [Value; 9] {
    let string = json!({"type":"string"});
    let element = json!({"$ref":"#/$defs/elementTarget"});
    let parent = json!({"$ref":"#/$defs/layoutParent"});
    let before = json!({"type":["integer","null"],"minimum":i64::MIN,"maximum":i64::MAX});
    let targets = |minimum| {
        json!({
            "type":"array","minItems":minimum,"maxItems":1024,"uniqueItems":true,"items":element,
        })
    };
    let transfer = |kind| {
        operation(
            kind,
            json!({"targets":targets(1),"parent":parent,"before":before}),
            &["targets", "parent"],
        )
    };
    let mapping = string_map();
    let bindings = object(
        json!({"data":mapping,"commands":mapping,"handlers":mapping}),
        &[],
    );
    [
        operation(
            "addElement",
            json!({"parent":parent,"before":before,"element":{"$ref":"#/$defs/element"}}),
            &["parent", "element"],
        ),
        operation(
            "addTablePart",
            json!({"table":element,"part":{"enum":["ContextMenu","AutoCommandBar","ExtendedTooltip","SearchStringAddition","ViewStatusAddition","SearchControlAddition"]},"name":string}),
            &["table", "part", "name"],
        ),
        operation(
            "copyElement",
            json!({"target":element,"parent":parent,"before":before,"name":string}),
            &["target", "parent", "name"],
        ),
        transfer("copyElements"),
        operation(
            "pasteElements",
            json!({
                "fragment":{"type":"string","minLength":1,"contentMediaType":"application/xml",
                    "$comment":"metadata/formClipboard.result.xml"},
                "bindings":bindings,"parent":parent,"before":before,
            }),
            &["fragment", "bindings", "parent"],
        ),
        operation(
            "moveElement",
            json!({"target":element,"parent":parent,"before":before}),
            &["target", "parent"],
        ),
        transfer("moveElements"),
        operation(
            "groupElements",
            json!({"targets":targets(2),"name":string,"group":{"enum":[FormGroupDirection::Horizontal,FormGroupDirection::Vertical]}}),
            &["targets", "name", "group"],
        ),
        operation(
            "ungroupElements",
            json!({"targets":targets(1)}),
            &["targets"],
        ),
    ]
}

fn appearance_definitions(extended: bool) -> (Value, Value, Value) {
    let string = json!({"type":"string"});
    let appearance_rule = object(
        json!({
            "original":{"type":["integer","null"],"minimum":0},
            "enabled":{"type":["boolean","null"]},
            "fields":{"type":["array","null"],"maxItems":512,"items":object(json!({"name":string,"enabled":{"type":"boolean"}}), &["name","enabled"])},
            "conditions":{"type":["array","null"],"maxItems":512,"items":{"$ref":"#/$defs/appearanceCondition"}},
            "format":{"type":["array","null"],"maxItems":9,"items":object(json!({
                "parameter":{"enum":["background","foreground","font","text","visible","enabled","readOnly","display","markIncomplete"]},
                "enabled":{"type":"boolean"},"value":{"$ref":"#/$defs/appearanceValue"},
            }), &["parameter","enabled","value"])}
        }),
        &[],
    );
    let mut operators = vec![
        "Equal",
        "NotEqual",
        "Greater",
        "GreaterOrEqual",
        "Less",
        "LessOrEqual",
        "Filled",
        "NotFilled",
    ];
    let mut kinds = vec!["string", "number", "reference"];
    if extended {
        kinds.push("date");
        operators.extend([
            "InList",
            "NotInList",
            "InListByHierarchy",
            "NotInListByHierarchy",
        ]);
    }
    let boolean = object(
        json!({"kind":{"const":"boolean"},"value":{"type":"boolean"}}),
        &["kind", "value"],
    );
    let mut text_kinds = kinds.clone();
    text_kinds.push("field");
    let string_operand = |kinds: Vec<&str>| {
        object(
            json!({"kind":{"enum":kinds},"value":string}),
            &["kind", "value"],
        )
    };
    let mut operands = vec![
        json!({"type":"null"}),
        string_operand(text_kinds),
        boolean.clone(),
    ];
    if extended {
        operands.push(object(
            json!({"kind":{"const":"values"},"value":{
                "type":"array","maxItems":512,"items":{"oneOf":[string_operand(kinds),boolean]}
            }}),
            &["kind", "value"],
        ));
    }
    let appearance_condition = json!({"oneOf":[
        object(json!({"kind":{"const":"comparison"},"enabled":{"type":"boolean"},"field":string,
            "operator":{"enum":operators},
            "operand":{"anyOf":operands}
        }), &["kind","enabled","field","operator"]),
        object(json!({"kind":{"const":"group"},"enabled":{"type":"boolean"},"group":{"enum":["AndGroup","OrGroup","NotGroup"]},
            "items":{"type":"array","minItems":1,"maxItems":512,"items":{"$ref":"#/$defs/appearanceCondition"}}
        }), &["kind","enabled","group","items"])
    ]});
    let appearance_value = json!({"oneOf":[
        object(json!({"kind":{"const":"color"},"value":string}), &["kind","value"]),
        object(json!({"kind":{"const":"boolean"},"value":{"type":"boolean"}}), &["kind","value"]),
        object(json!({"kind":{"const":"localized"},"value":{"type":"array","items":object(json!({"language":string,"content":string}), &["language","content"])}}), &["kind","value"]),
        object(json!({"kind":{"const":"font"},"value":object(json!({"reference":string,"effects":{"type":"array","uniqueItems":true,"maxItems":4,"items":{"enum":["bold","italic","underline","strikeout"]}},
            "scale":{"type":["integer","null"],"minimum":1,"maximum":65535}
        }), &["reference","effects"])}), &["kind","value"])
    ]});
    (appearance_rule, appearance_condition, appearance_value)
}

pub(in crate::ide) fn property_key() -> Value {
    object(
        json!({"namespace":{"type":["string","null"]},"name":{"type":"string","minLength":1}}),
        &["name"],
    )
}

#[test]
fn document_form_schema_matches_serde_and_omits_unwritable_presets() {
    use eska_project_core::project::metadata_objects::{
        DocumentFormField, DocumentFormPreset, DocumentFormWizard, ObjectRequest,
    };

    let owner: ObjectId = serde_json::from_value(json!("document:Sale")).unwrap();
    let state = |supported| DocumentFormWizard {
        supported,
        default_name: "NewForm".into(),
        default_form: Some("Document.Sale.Form.Old".into()),
        fields: vec![DocumentFormField {
            key: "Number".into(),
            caption: std::collections::BTreeMap::new(),
            selected: true,
        }],
    };
    let discovery = DocumentFormDiscovery {
        owner_snapshot: String::new(),
        configuration_snapshot: String::new(),
        presets: vec![
            (DocumentFormPreset::Card, state(true)),
            (DocumentFormPreset::List, state(false)),
        ],
    };
    let mut result = json!({"operations":["create"],"requestSchemas":{}});
    document_form(&mut result, &owner, &discovery);
    let contract = &result["requestSchemas"]["create-document-form"]["properties"]["request"];
    let properties = &contract["properties"];
    let input = json!(ObjectRequest::CreateDocumentForm {
        owner,
        name: "NewForm".into(),
        preset: DocumentFormPreset::Card,
        fields: vec!["Number".into()],
        make_default: true,
        expected_default: discovery.presets[0].1.default_form.clone(),
    });
    let keys = |value: &Value| {
        value
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect::<std::collections::BTreeSet<_>>()
    };
    assert_eq!(keys(properties), keys(&input));
    assert_eq!(properties["operation"]["const"], input["operation"]);
    assert_eq!(properties["preset"]["enum"], json!([input["preset"]]));
    assert_eq!(contract["oneOf"].as_array().unwrap().len(), 1);
    let condition = &contract["oneOf"][0];
    assert_eq!(condition["if"]["properties"]["makeDefault"]["const"], true);
    assert_eq!(condition["then"]["required"], json!(["expectedDefault"]));
    assert_eq!(
        condition["then"]["properties"]["expectedDefault"]["const"],
        input["expectedDefault"]
    );
}
