//! Human and machine clients share semantic creation plans and platform captions.

use super::{
    dto::{self, Labels},
    editing,
    envelope::{domain, error},
    metadata, params,
    server::{ProjectState, Server},
};
use eska_presentation::arguments::project::metadata::qualified_attribute;
use eska_project_core::project::{
    metadata_create::{
        CreateRequest, CreateType, CreationCapabilities, CreationError, CreationKind, CreationPlan,
        CreationReference, CreationResult, CreationSchema, PreparedCreate, RegisterCreationSchema,
    },
    metadata_model::{MetadataKind, ObjectId},
    metadata_workspace::{ProjectSession, PropertyEditError},
};
use serde_json::{Value, json};

/// Captions enrich the existing machine vocabulary without making it depend on a locale.
pub fn capabilities(labels: &Labels, value: &CreationCapabilities) -> Value {
    let mut result = labeled_capabilities(labels, value);
    result["kindOptions"] = kind_options(labels, &value.kinds);
    result["ownerOptions"] = json!(
        value
            .owner_kinds
            .iter()
            .map(|kind| { json!({"value":kind,"caption":kind_caption(labels, *kind)}) })
            .collect::<Vec<_>>()
    );
    result["fieldCaptions"] = field_captions(
        labels,
        value.owner_kinds == [MetadataKind::AccumulationRegister],
        accumulation_field(value).is_none() || !value.number_qualifiers.is_empty(),
        !value.date_fractions.is_empty(),
    );
    result
}

fn accumulation_field(value: &CreationCapabilities) -> Option<CreationKind> {
    match value.kinds.as_slice() {
        [kind @ (CreationKind::Attribute | CreationKind::Dimension)]
            if value.owner_kinds == [MetadataKind::AccumulationRegister] =>
        {
            Some(*kind)
        }
        _ => None,
    }
}

fn field_captions(
    labels: &Labels,
    accumulation: bool,
    has_numbers: bool,
    has_dates: bool,
) -> Value {
    let properties = [
        ("name", "md", "Name"),
        ("synonym", "md", "Synonym"),
        ("comment", "md", "Comment"),
        ("type", "md", "Type"),
        ("length", "core", "Length"),
        ("fixed", "core", "AllowedLength"),
        ("digits", "core", "Digits"),
        ("fractionDigits", "core", "FractionDigits"),
        ("nonNegative", "core", "AllowedSign"),
        ("fractions", "core", "DateFractions"),
    ];
    Value::Object(
        properties
            .into_iter()
            .filter(|(key, _, _)| match *key {
                "length" | "fixed" => !accumulation,
                "fractions" => !accumulation || has_dates,
                "digits" | "fractionDigits" | "nonNegative" => has_numbers,
                _ => true,
            })
            .map(|(key, namespace, property)| {
                (
                    key.to_owned(),
                    labels.caption(&format!("platform-property-{namespace}-{property}")),
                )
            })
            .collect(),
    )
}

fn labeled_capabilities(labels: &Labels, value: &CreationCapabilities) -> Value {
    let mut result = json!(value);
    let accumulation = value.owner_kinds == [MetadataKind::AccumulationRegister];
    if accumulation && let Some(limits) = result["limits"].as_object_mut() {
        limits.retain(|key, _| {
            !key.starts_with("string")
                && (!key.starts_with("number") || !value.number_qualifiers.is_empty())
        });
    }
    if let Some(combinations) = result
        .get_mut("sameFamilyReferenceCombinations")
        .and_then(Value::as_array_mut)
    {
        for (choice, native) in combinations
            .iter_mut()
            .zip(&value.same_family_reference_combinations)
        {
            choice["caption"] = kind_caption(labels, native.kind);
        }
    }
    if let Some(combinations) = result
        .get_mut("mixedReferenceCombinations")
        .and_then(Value::as_array_mut)
    {
        for (choice, native) in combinations
            .iter_mut()
            .zip(&value.mixed_reference_combinations)
        {
            choice["caption"] = if native.kinds == [MetadataKind::Catalog, MetadataKind::Enum] {
                json!({"ru-RU":"Справочники и перечисления","en-US":"Catalogs and enums"})
            } else if native.kinds == [MetadataKind::Catalog, MetadataKind::ChartOfAccounts] {
                json!({"ru-RU":"Справочники и планы счетов","en-US":"Catalogs and charts of accounts"})
            } else {
                json!({"ru-RU":"Справочники и документы","en-US":"Catalogs and documents"})
            };
        }
    }
    if let Some(pair) = result.get_mut("referenceStringCombination") {
        pair["caption"] = json!({"ru-RU":"Ссылка и строка","en-US":"Reference and string"});
    }
    if let Some(pair) = result.get_mut("referenceNumberCombination") {
        pair["caption"] = json!({"ru-RU":"Справочник и число","en-US":"Catalog and number"});
    }
    result["dateFractions"] = json!(
        value
            .date_fractions
            .iter()
            .map(|fraction| json!({
                "value":fraction,
                "caption":enum_caption(labels,"DateFractions",fraction.designer_token())
            }))
            .collect::<Vec<_>>()
    );
    result["allowedLength"] = json!(
        [(false, "Variable"), (true, "Fixed"),]
            .into_iter()
            .filter(|(fixed, _)| !accumulation && (!fixed || value.string_fixed_supported))
            .map(|(value, token)| json!({"value":value,
        "caption":enum_caption(labels,"AllowedLength",token)}))
            .collect::<Vec<_>>()
    );
    result["allowedSign"] = json!(
        [(false, "Any"), (true, "Nonnegative"),]
            .into_iter()
            .filter(|(sign, _)| {
                (!accumulation && value.number_qualifiers.is_empty())
                    || value
                        .number_qualifiers
                        .iter()
                        .any(|q| q.non_negative == *sign)
            })
            .map(|(value, token)| json!({"value":value,
        "caption":enum_caption(labels,"AllowedSign",token)}))
            .collect::<Vec<_>>()
    );
    if let Some(types) = result["primitiveTypes"].as_array_mut() {
        for (choice, native) in types.iter_mut().zip(&value.primitive_types) {
            choice["caption"] = labels.type_caption(&native.key);
            if native.default.special_core_name().is_some() {
                choice["singleOnly"] = json!(true);
            }
        }
    }
    result
}

fn label_reference(labels: &Labels, choice: &mut Value, native: &CreationReference) {
    choice["caption"] = if native.characteristic_value() {
        json!({"ru-RU":format!("Значение характеристики: {}",native.name),"en-US":format!("Characteristic value: {}",native.name)})
    } else {
        labels.type_caption(&native.key)
    };
    if native.single_only() || native.characteristic_value() {
        choice["singleOnly"] = json!(true);
    }
}

/// Discovery carries the same defaults, limits and reference identities to every client.
pub fn schema(labels: &Labels, value: &CreationSchema) -> Value {
    let mut result = json!(value);
    result["schemaVersion"] = json!(1);
    result["capabilities"] = capabilities(labels, &value.capabilities);
    result["kindOptions"] = kind_options(labels, &value.kinds);
    if let Some(references) = result["references"].as_array_mut() {
        for (choice, native) in references.iter_mut().zip(&value.references) {
            label_reference(labels, choice, native);
        }
    }
    if value.writable
        && let Some(kind) = accumulation_field(&value.capabilities)
    {
        let ids: Vec<_> = value.references.iter().map(|r| &r.object).collect();
        result["requestSchemas"]["add"] = field_request(
            kind,
            &value.owner,
            &value.snapshot,
            &ids,
            &value.capabilities,
        );
    }
    result
}

fn accumulation_attribute(owner: &ObjectId, kind: CreationKind) -> bool {
    kind == CreationKind::Attribute && owner.as_str().starts_with("accumulation-register:")
}

// Other owners allow Serde's implicit Any. This closed wire schema requires
// an explicit sign even when the request is nested in a portable plan.
pub fn explicit_number_sign(request: &CreateRequest, wire: &Value) -> bool {
    !accumulation_attribute(&request.owner, request.kind)
        || !matches!(request.types.as_slice(), [CreateType::Number { .. }])
        || wire["types"][0]["nonNegative"].is_boolean()
}

// Apply the same projection to discovery and plans imported from another connection.
fn type_available(minor: u32, owner: &ObjectId, kind: CreationKind, value: &CreateType) -> bool {
    if matches!(value, CreateType::CharacteristicValue { .. }) {
        return minor >= super::CHARACTERISTIC_VALUE_MINOR;
    }
    !accumulation_attribute(owner, kind)
        || match value {
            CreateType::Boolean {} => minor >= super::ACCUMULATION_BOOLEAN_MINOR,
            CreateType::Number { .. } => minor >= super::ACCUMULATION_NUMBER_MINOR,
            _ => true,
        }
}

fn project_types(minor: u32, owner: &ObjectId, caps: &mut CreationCapabilities) {
    if minor < super::LARGE_DOCUMENT_DIMENSION_MINOR {
        for group in &mut caps.same_family_reference_combinations {
            if group.kind == MetadataKind::Document {
                group.max_members = group.max_members.min(4);
            }
        }
    }
    if minor < super::REFERENCE_NUMBER_MINOR {
        caps.reference_number_combination = None;
    }
    if minor < super::REFERENCE_STRING_MINOR {
        caps.reference_string_combination = None;
    }
    if minor < super::MIXED_REFERENCE_MINOR {
        caps.mixed_reference_combinations.clear();
    }
    if let Some(kind) = accumulation_field(caps) {
        caps.primitive_types
            .retain(|choice| type_available(minor, owner, kind, &choice.default));
        if !caps
            .primitive_types
            .iter()
            .any(|choice| matches!(choice.default, CreateType::Number { .. }))
        {
            caps.number_qualifiers.clear();
        }
    }
}

fn check_types(minor: u32, request: &CreateRequest) -> Result<(), Value> {
    // Older clients cannot discover heterogeneous register combinations.
    let mixed = minor < super::MIXED_REFERENCE_MINOR
        && request.owner.as_str().starts_with("information-register:")
        && request.types.iter().any(|value| matches!(value, CreateType::Reference { object } if object.as_str().starts_with("catalog:")))
        && request.types.iter().any(|value| matches!(value, CreateType::Reference { object }
            if object.as_str().starts_with("document:") || object.as_str().starts_with("chart-of-accounts:")
                || request.kind==CreationKind::Resource && object.as_str().starts_with("enum:")));
    let reference_string = minor < super::REFERENCE_STRING_MINOR
        && request.owner.as_str().starts_with("information-register:")
        && request.types.iter().any(|value| {
            matches!(value, CreateType::Reference { object }
            if object.as_str().starts_with("catalog:") || object.as_str().starts_with("enum:"))
        })
        && request
            .types
            .iter()
            .any(|value| matches!(value, CreateType::String { .. }));
    let reference_number = minor < super::REFERENCE_NUMBER_MINOR
        && request.owner.as_str().starts_with("information-register:")
        && request.kind == CreationKind::Resource
        && request.types.iter().any(|value| {
            matches!(value, CreateType::Reference { object }
            if object.as_str().starts_with("catalog:"))
        })
        && request
            .types
            .iter()
            .any(|value| matches!(value, CreateType::Number { .. }));
    let large_document = minor < super::LARGE_DOCUMENT_DIMENSION_MINOR
        && matches!(request.kind, CreationKind::Dimension | CreationKind::Resource)
        && request.owner.as_str().starts_with("information-register:")
        && request.types.len() > 4
        && request.types.iter().all(|value| matches!(value, CreateType::Reference { object } if object.as_str().starts_with("document:")));
    if !large_document
        && !mixed
        && !reference_string
        && !reference_number
        && request
            .types
            .iter()
            .all(|value| type_available(minor, &request.owner, request.kind, value))
    {
        return Ok(());
    }
    Err(failure(CreationError::Invalid {
        field: "types",
        reason: "unsupported_type",
    }))
}

#[cfg(test)]
#[test]
fn old_protocol_refuses_catalog_account_pair_but_keeps_single_chart() {
    for kind in ["resource", "dimension"] {
        let make_request = |types: Vec<Value>| -> CreateRequest {
            serde_json::from_value(json!({
                "owner": "information-register:Codes", "snapshot": "test",
                "kind": kind, "name": "Account", "types": types,
            }))
            .expect("creation request")
        };
        let catalog = json!({"kind":"reference","object":"catalog:Goods"});
        let account = json!({"kind":"reference","object":"chart-of-accounts:Accounts"});
        let minor = super::MIXED_REFERENCE_MINOR;
        assert!(
            check_types(
                minor - 1,
                &make_request(vec![catalog.clone(), account.clone()])
            )
            .is_err()
        );
        assert!(
            check_types(
                minor - 1,
                &make_request(vec![account.clone(), catalog.clone()])
            )
            .is_err()
        );
        assert!(check_types(minor, &make_request(vec![catalog, account.clone()])).is_ok());
        assert!(check_types(minor - 1, &make_request(vec![account])).is_ok());
    }
}

#[cfg(test)]
#[test]
fn old_protocol_refuses_large_document_resource_but_keeps_four() {
    let request = |count| -> CreateRequest {
        let types: Vec<_> = (0..count)
            .map(|i| json!({"kind":"reference","object":format!("document:Member{i}")}))
            .collect();
        serde_json::from_value(json!({"owner":"information-register:Codes","snapshot":"test","kind":"resource","name":"DocumentResource","types":types})).unwrap()
    };
    let minor = super::LARGE_DOCUMENT_DIMENSION_MINOR;
    assert!(check_types(minor - 1, &request(4)).is_ok());
    assert!(check_types(minor - 1, &request(5)).is_err());
    assert!(check_types(minor, &request(35)).is_ok());
}

#[cfg(test)]
#[test]
fn old_protocol_refuses_characteristic_value_domain_but_keeps_reference() {
    let request = |kind| -> CreateRequest {
        serde_json::from_value(json!({"owner":"information-register:Codes","snapshot":"test","kind":"resource","name":"Value","types":[{"kind":kind,"object":"chart-of-characteristic-types:Values"}]})).unwrap()
    };
    let minor = super::CHARACTERISTIC_VALUE_MINOR;
    assert!(check_types(minor - 1, &request("characteristicValue")).is_err());
    assert!(check_types(minor, &request("characteristicValue")).is_ok());
    assert!(check_types(minor - 1, &request("reference")).is_ok());
}

// Each accumulation scalar is an exact wire value. Derive the closed alternatives
// from the same choices as the picker, including all required qualifiers.
fn field_request(
    kind: CreationKind,
    owner: &ObjectId,
    snapshot: &str,
    ids: &[&ObjectId],
    capabilities: &CreationCapabilities,
) -> Value {
    let item = if capabilities.primitive_types.is_empty() {
        json!({
            "type":"object","additionalProperties":false,"required":["kind","object"],
            "properties":{"kind":{"const":"reference"},"object":{"enum":ids}}
        })
    } else if let [choice] = capabilities.primitive_types.as_slice() {
        scalar_item(&choice.default)
    } else {
        let alternatives: Vec<_> = capabilities
            .primitive_types
            .iter()
            .map(|choice| scalar_item(&choice.default))
            .collect();
        json!({"oneOf":alternatives})
    };
    add_request(kind, owner, snapshot, item)
}

fn scalar_item(value: &CreateType) -> Value {
    match value {
        CreateType::Date { fractions } => json!({
            "type":"object","additionalProperties":false,"required":["kind","fractions"],
            "properties":{"kind":{"const":"date"},"fractions":{"const":fractions}}
        }),
        CreateType::Boolean {} => json!({
            "type":"object","additionalProperties":false,"required":["kind"],
            "properties":{"kind":{"const":"boolean"}}
        }),
        CreateType::Number {
            digits,
            fraction_digits,
            non_negative,
        } => json!({
            "type":"object","additionalProperties":false,
            "required":["kind","digits","fractionDigits","nonNegative"],
            "properties":{"kind":{"const":"number"},"digits":{"const":digits},
                "fractionDigits":{"const":fraction_digits},"nonNegative":{"const":non_negative}}
        }),
        // A new primitive needs its own closed schema before a client may submit it.
        _ => Value::Bool(false),
    }
}

fn add_request(kind: CreationKind, owner: &ObjectId, snapshot: &str, item: Value) -> Value {
    let mut envelope = json!({
        "$schema":"https://json-schema.org/draft/2020-12/schema",
        "type":"object","additionalProperties":false,"required":["schemaVersion","request"],
        "properties":{"schemaVersion":{"const":1},"request":{
            "type":"object","additionalProperties":false,
            "required":["owner","snapshot","kind","name","types"],
            "properties":{
                "owner":{"const":owner},"snapshot":{"const":snapshot},
                "kind":{"const":kind},"name":{"type":"string","minLength":1},
                "comment":{"type":"string"},
                "synonyms":{"type":"array","items":{"type":"object","additionalProperties":false,
                    "required":["language","content"],"properties":{"language":{"type":"string"},"content":{"type":"string"}}}},
                "types":{"type":"array","minItems":1,"maxItems":1}
            }
        }}
    });
    envelope["properties"]["request"]["properties"]["types"]["items"] = item;
    envelope
}

fn qualified_request(schema: &CreationSchema) -> Option<Value> {
    let caps = &schema.capabilities;
    let limits = &caps.limits;
    let mut choices = Vec::new();
    for choice in &caps.primitive_types {
        match &choice.default {
            CreateType::String { .. } => {
                let mut string = qualified_attribute::string_schema();
                string["properties"]["length"]["minimum"] = json!(limits.string_length_min);
                string["properties"]["length"]["maximum"] = json!(limits.string_length_max);
                if caps.string_fixed_supported {
                    string["if"] = json!({"properties":{"fixed":{"const":true}}});
                    string["then"] = json!({"properties":{"length":{
                        "minimum":limits.string_fixed_length_min,"maximum":limits.string_fixed_length_max
                    }}});
                } else {
                    string["properties"]["fixed"] = json!({"const":false});
                }
                choices.push(string);
            }
            CreateType::Number { .. } if caps.number_qualifiers.is_empty() => {
                // JSON Schema has no comparison between sibling values. The
                // finite precision range lets us express scale <= digits exactly.
                let scales = (limits.number_digits_min..=limits.number_digits_max)
                    .map(|digits| {
                        json!({"properties":{
                            "digits":{"const":digits},"fractionDigits":{"maximum":digits}
                        }})
                    })
                    .collect();
                let mut number = qualified_attribute::number_schema();
                number["properties"]["digits"]["minimum"] = json!(limits.number_digits_min);
                number["properties"]["digits"]["maximum"] = json!(limits.number_digits_max);
                number["properties"]["fractionDigits"]["maximum"] = json!(limits.number_digits_max);
                number["oneOf"] = Value::Array(scales);
                choices.push(number);
            }
            _ => (),
        }
    }
    if choices.is_empty() {
        return None;
    }
    let mut item = json!({});
    item["oneOf"] = Value::Array(choices);
    let mut request = add_request(
        CreationKind::Attribute,
        &schema.owner,
        &schema.snapshot,
        item,
    );
    let fields = &mut request["properties"]["request"]["properties"];
    fields["name"]["maxLength"] = json!(limits.name_utf16_max);
    if !schema.languages.is_empty() {
        fields["synonyms"]["items"]["properties"]["language"]["enum"] = Value::Array(
            schema
                .languages
                .iter()
                .map(|lang| json!(lang.code))
                .collect(),
        );
    }
    Some(request)
}

pub fn schema_for(
    labels: &Labels,
    project: &ProjectSession,
    owner: &ObjectId,
    kind: Option<CreationKind>,
    minor: u32,
    include_qualified: bool,
) -> Result<Value, Value> {
    let (mut value, context, qualified) = project
        .creation_schema_with_profile(owner, kind)
        .map_err(failure)?;
    project_types(minor, owner, &mut value.capabilities);
    if minor < super::CHARACTERISTIC_VALUE_MINOR {
        value
            .references
            .retain(|reference| !reference.characteristic_value());
    }
    let mut result = schema(labels, &value);
    if include_qualified
        && qualified
        && let Some(request) = qualified_request(&value)
    {
        result["requestSchemas"]["add"] = request;
    }
    if minor >= super::XML_CONTEXT_MINOR {
        result["xmlContext"] = json!(context);
    }
    Ok(result)
}

// A value domain and a reference to the same chart are distinct
// choices in allKinds, not two spellings of the same type.
fn reference_choice_id(reference: &CreationReference) -> String {
    if reference.characteristic_value() {
        format!("characteristic-value:{}", reference.object.as_str())
    } else {
        reference.object.to_string()
    }
}

#[cfg(test)]
#[test]
fn aggregate_keeps_chart_reference_and_value_domain_separate() {
    use eska_project_core::project::metadata_model::PropertyKey;
    let mut reference = CreationReference {
        object: serde_json::from_value(json!("chart-of-characteristic-types:Properties")).unwrap(),
        kind: MetadataKind::ChartOfCharacteristicTypes,
        name: "Properties".into(),
        key: PropertyKey {
            namespace: Some("http://v8.1c.ru/8.1/data/enterprise/current-config".into()),
            name: "ChartOfCharacteristicTypesRef.Properties".into(),
        },
    };
    assert_eq!(
        reference_choice_id(&reference),
        "chart-of-characteristic-types:Properties"
    );
    reference.key.name = "Characteristic.Properties".into();
    assert_eq!(
        reference_choice_id(&reference),
        "characteristic-value:chart-of-characteristic-types:Properties"
    );
    assert_eq!(
        reference.object.as_str(),
        "chart-of-characteristic-types:Properties"
    );
}

/// Each kind links to one complete set of constraints. A shared reference
/// descriptor alone never grants that reference to a different field kind.
pub fn register_schema(
    labels: &Labels,
    project: &ProjectSession,
    owner: &ObjectId,
    minor: u32,
) -> Result<Value, Value> {
    let (schema, context) = project.register_creation_schema(owner).map_err(failure)?;
    let mut references = serde_json::Map::new();
    let mut sets = Vec::new();
    let mut options = Vec::new();
    let mut available = Vec::new();
    let accumulation = schema.fields.first().is_some_and(|field| {
        field.capabilities.owner_kinds == [MetadataKind::AccumulationRegister]
    });
    let has_dates = schema
        .fields
        .iter()
        .any(|field| !field.capabilities.date_fractions.is_empty());
    let mut requests = serde_json::Map::new();
    let mut links = Vec::new();
    for mut field in schema.fields {
        project_types(minor, owner, &mut field.capabilities);
        if minor < super::CHARACTERISTIC_VALUE_MINOR {
            field
                .references
                .retain(|reference| !reference.characteristic_value());
        }
        let mut ids = Vec::with_capacity(field.references.len());
        let mut request_ids = Vec::new();
        for reference in field.references {
            let id = reference_choice_id(&reference);
            references.entry(id.clone()).or_insert_with(|| {
                let mut result = json!(reference);
                label_reference(labels, &mut result, &reference);
                result
            });
            ids.push(id);
            if accumulation {
                request_ids.push(reference.object);
            }
        }
        if field.writable
            && let Some(kind) = accumulation_field(&field.capabilities)
        {
            // Preserve the dimension contract at its original pointer.
            let key = if kind == CreationKind::Attribute {
                "addAttribute"
            } else {
                "add"
            };
            let choices: Vec<_> = request_ids.iter().collect();
            requests.insert(
                key.to_owned(),
                field_request(
                    kind,
                    &schema.owner,
                    &schema.snapshot,
                    &choices,
                    &field.capabilities,
                ),
            );
            links.push((options.len(), key));
        }
        let mut types = labeled_capabilities(labels, &field.capabilities);
        if let Some(fields) = types.as_object_mut() {
            fields.remove("ownerKinds");
            fields.remove("kinds");
        }
        let set = json!({"capabilities":types,"referenceIds":ids});
        let index = sets
            .iter()
            .position(|known| *known == set)
            .unwrap_or_else(|| {
                sets.push(set);
                sets.len() - 1
            });
        if field.writable {
            available.push(field.kind);
        }
        let mut option = kind_option(labels, field.kind);
        option["writable"] = json!(field.writable);
        option["typeSet"] = json!(index);
        options.push(option);
    }
    // Preserve the legacy response when add is the only possible route.
    if requests.keys().any(|key| key != "add") {
        for (index, key) in links {
            options[index]["requestSchemaPointer"] = format!("/result/requestSchemas/{key}").into();
        }
    }
    let mut result = json!({
        "schemaVersion":1, "owner":schema.owner, "snapshot":schema.snapshot,
        "xmlContext":context, "languages":schema.languages, "fieldCaptions":field_captions(labels, accumulation, true, has_dates),
        "defaultKind":RegisterCreationSchema::DEFAULT_KIND, "kindRequired":true,
        "writable":!available.is_empty(), "availableKinds":available,
        "kindOptions":options,
    });
    if !requests.is_empty() {
        result["requestSchemas"] = Value::Object(requests);
    }
    result["typeSets"] = Value::Array(sets);
    result["referencesById"] = Value::Object(references);
    Ok(result)
}

/// Preview exposes computed replacements; only its typed prepared input can be applied.
pub fn plan(value: &CreationPlan) -> Value {
    json!({
        "schemaVersion":1,
        "valid":true,
        "changed":true,
        "objectId":value.object_id,
        "source":dto::path(&value.path),
        "snapshot":value.prepared.request.snapshot,
        "prepared":value.prepared,
        "changes":value.replacements().iter().map(|replacement| json!({
            "range":{"start":replacement.range.start,"end":replacement.range.end},
            "replacement":replacement.text,
        })).collect::<Vec<_>>(),
    })
}

/// Acknowledgement identifies the committed object so callers can inspect after an interrupted reply.
pub fn result(value: &CreationResult) -> Value {
    json!({"schemaVersion":1,"changed":true,"objectId":value.object_id,
        "uuid":value.uuid,"snapshot":value.snapshot})
}

/// Existing protection/conflict errors retain their meaning across property and structural edits.
pub fn failure(value: CreationError) -> Value {
    match value {
        CreationError::Workspace(error) => editing::failure(PropertyEditError::Workspace(error)),
        CreationError::ReviewMismatch => domain(
            "creation_input_invalid",
            json!({"field":"plan","reason":"invalid_result"}),
        ),
        CreationError::Committed(_) => domain("creation_committed_refresh_required", json!({})),
        CreationError::Edit(error) => editing::failure(PropertyEditError::Edit(error)),
        CreationError::Name(reason) => domain("creation_invalid_name", json!({"reason":reason})),
        CreationError::Collision(id) => domain("creation_collision", json!({"objectId":id})),
        CreationError::UnsupportedOwner(kind) => {
            domain("creation_unsupported_owner", json!({"metadataKind":kind}))
        }
        CreationError::Invalid { field, reason } => {
            domain("creation_invalid", json!({"field":field,"reason":reason}))
        }
        CreationError::Random(_) => domain("creation_identity_unavailable", json!({})),
    }
}

fn kind_options(labels: &Labels, kinds: &[CreationKind]) -> Value {
    Value::Array(
        kinds
            .iter()
            .map(|&kind| kind_option(labels, kind))
            .collect(),
    )
}

fn kind_option(labels: &Labels, kind: CreationKind) -> Value {
    json!({
        "value":kind,"metadataKind":kind.metadata_kind(),
        "caption":kind_caption(labels,kind.metadata_kind()),
    })
}

fn kind_caption(labels: &Labels, kind: MetadataKind) -> Value {
    labels.caption(&format!("platform-kind-{}", kind.as_str()))
}

fn enum_caption(labels: &Labels, domain: &str, token: &str) -> Value {
    json!({
        "ru-RU":labels.ru.enum_caption(domain,token).unwrap_or_else(||token.to_owned()),
        "en-US":labels.en.enum_caption(domain,token).unwrap_or_else(||token.to_owned()),
    })
}

/// Nested semantic inputs are strict while the outer envelope retains the normal IDE context.
pub(super) fn query(
    labels: &Labels,
    project: &mut ProjectSession,
    method: &str,
    args: &Value,
    minor: u32,
) -> Result<Value, Value> {
    match method {
        "metadata/creationSchema" => {
            let owner: ObjectId = params::decode(&args["owner"])?;
            let kind = args.get("kind").map(params::decode).transpose()?;
            if args
                .get("allKinds")
                .map(params::decode::<bool>)
                .transpose()?
                .unwrap_or(false)
            {
                if kind.is_some() {
                    return Err(error(-32602));
                }
                return register_schema(labels, project, &owner, minor);
            }
            schema_for(labels, project, &owner, kind, minor, false)
        }
        "metadata/previewCreate" => {
            let request: CreateRequest = params::decode(&args["request"])?;
            if !explicit_number_sign(&request, &args["request"]) {
                return Err(error(-32602));
            }
            let value = project.preview_create(&request).map_err(failure)?;
            check_types(minor, &request)?;
            Ok(plan(&value))
        }
        _ => Err(error(-32601)),
    }
}

/// Publish once and send invalidation before the reply, including a committed-refresh failure.
pub(super) fn apply(
    session: &str,
    state: &mut ProjectState,
    project: &mut ProjectSession,
    args: &Value,
    minor: u32,
    events: &mut Vec<Value>,
) -> Result<Value, Value> {
    if state.event == u64::MAX {
        return Err(domain("generation_exhausted", json!({})));
    }
    let prepared: PreparedCreate = params::decode(&args["prepared"])?;
    if !explicit_number_sign(&prepared.request, &args["prepared"]["request"]) {
        return Err(error(-32602));
    }
    if let Err(reason) = check_types(minor, &prepared.request) {
        // Preserve core diagnostics for other profiles and stale inputs. A rejected
        // plan never enters the publication path, even if it is otherwise valid.
        project
            .preview_prepared_create(&prepared)
            .map_err(failure)?;
        return Err(reason);
    }
    let generation = project.generation();
    let created = project.apply_create(&prepared);
    if project.generation() != generation {
        state.refresh = created.is_err();
        let affected = created
            .as_ref()
            .map_or(Value::Null, |value| json!(value.refresh.affected));
        metadata::changed(session, state, project, affected, events)?;
        Server::progress_event(session, state, project, events);
    }
    created.map(|value| result(&value)).map_err(failure)
}
