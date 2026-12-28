//! Structural metadata and form clients share plans, discovery and stable domain failures.

use std::collections::BTreeMap;

use eska_presentation::arguments::project::metadata::form_properties::{Filter, VERSION};
use eska_project_core::project::{
    forms::{AuthoringProperty, PlatformPropertyValue},
    metadata_edit::{ScalarSchema, snapshot_bytes},
    metadata_form_edit::{
        FormEditError, FormEditPlan, FormEditResult, FormEditSchema, FormPropertiesSchema,
        FormTypeOptionView,
    },
    metadata_objects::{
        ObjectCreationProperty, ObjectError, ObjectPlan, ObjectRequest, ObjectResult, ObjectSchema,
    },
    metadata_workspace::{PropertyEditError, RoleRights, XmlContext},
};
use serde_json::{Value, json};

use super::{
    dto::{self, Labels},
    editing,
    envelope::domain,
};

pub(super) mod contracts;
mod discovery;
mod rpc;
pub(super) use contracts::{form_operation_minor, request_schemas};
pub use discovery::{ListOptions, list};
pub(super) use rpc::{apply, query};

pub fn object_schema(labels: &Labels, schema: &ObjectSchema, minor: u32) -> Value {
    let mut result = json!(schema);
    if minor >= super::OBJECT_PROPERTIES_MINOR {
        // The reusable create schema describes syntax, independently of this owner.
        result["allowedKinds"] = json!(schema.kinds);
    }
    result["kindOptions"] = json!(
        schema
            .kinds
            .iter()
            .map(|kind| json!({
                "key":kind.as_str(), "value":kind,
                "caption":labels.caption(&format!("platform-kind-{}", kind.as_str())),
            }))
            .collect::<Vec<_>>()
    );
    result["moduleOptions"] = json!(
        schema
            .module_roles
            .iter()
            .map(|role| json!({
                "role":role, "caption":labels.caption(&format!("tree-module-{}",role.as_str())),
            }))
            .collect::<Vec<_>>()
    );
    result["requestSchemas"] = request_schemas(minor);
    result["propertyCaptions"] = Value::Object(
        schema
            .required_properties
            .values()
            .chain(schema.optional_properties.values())
            .chain(schema.reference_properties.values())
            .chain(schema.type_properties.values())
            .chain(schema.unique_properties.values())
            .flatten()
            .map(|key| {
                (
                    key.clone(),
                    key.strip_prefix("AccountingFlag.").map_or_else(
                        || {
                            labels.caption(&format!(
                                "platform-property-{}-{key}",
                                if schema
                                    .optional_properties
                                    .get("predefined-item")
                                    .is_some_and(|fields| fields.contains(key))
                                {
                                    "predef"
                                } else {
                                    "md"
                                }
                            ))
                        },
                        |name| json!({"ru-RU":name, "en-US":name}),
                    ),
                )
            })
            .collect(),
    );
    result
}

pub fn creation_properties(
    result: &mut Value,
    labels: &Labels,
    properties: Option<BTreeMap<String, ObjectCreationProperty>>,
    bootstrap: bool,
) {
    let coverage = if bootstrap {
        "complete"
    } else if properties.is_some() {
        "partial"
    } else {
        "unknown"
    };
    result["propertyScope"] = json!({"operation":"create","template":null,"coverage":coverage});
    let mut allowed = serde_json::Map::new();
    for (key, property) in properties.unwrap_or_default() {
        let mut field = match &property.schema {
            ScalarSchema::Types { domain, .. } => {
                json!({"input":"propertyTypes","kind":"types","domain":domain})
            }
            ScalarSchema::References { domain, .. } => {
                json!({"input":"propertyReferences","kind":"references","domain":domain})
            }
            scalar => {
                let mut field = json!(scalar);
                field["input"] = json!("propertyValues");
                if matches!(scalar, ScalarSchema::Boolean) {
                    field["values"] = json!(ScalarSchema::BOOLEAN_VALUES);
                }
                field
            }
        };
        field["required"] = json!(property.required);
        field["default"] = json!(property.default);
        result["propertyCaptions"][&key] = labels.caption(&format!("platform-property-md-{key}"));
        allowed.insert(key, field);
    }
    result["allowedProperties"] = Value::Object(allowed);
}

pub fn object_schema_for(
    labels: &Labels,
    project: &mut eska_project_core::project::metadata_workspace::ProjectSession,
    parent: Option<&eska_project_core::project::metadata_model::ObjectId>,
    kind: Option<eska_project_core::project::metadata_model::MetadataKind>,
    minor: u32,
    writable: bool,
) -> Result<Value, Value> {
    use eska_project_core::project::metadata_objects::ObjectInitialChoices;
    let (schema, context) = project
        .object_schema_with_context(parent)
        .map_err(object_failure)?;
    let mut result = object_schema(labels, &schema, minor);
    if minor >= super::XML_CONTEXT_MINOR {
        result["xmlContext"] = json!(context);
    }
    if let Some(kind) = kind {
        let fields = if minor >= super::OBJECT_PROPERTIES_MINOR {
            project.object_initial_fields_for_schema(&schema, kind)
        } else {
            project.object_initial_fields(parent, kind)
        }
        .map_err(|error| schema_failure(error, &result))?;
        if minor >= super::OBJECT_PROPERTIES_MINOR {
            creation_properties(
                &mut result,
                labels,
                project.object_creation_properties(&schema, &context, kind),
                false,
            );
        }
        if minor >= super::DOCUMENT_FORM_DISCOVERY_MINOR
            && kind == eska_project_core::project::metadata_model::MetadataKind::Form
            && let Some(owner) = &schema.parent
            && let Some(discovery) = project.document_form_presets(owner, writable)
        {
            contracts::document_form(&mut result, owner, &discovery);
        }
        if let Some(variant) =
            eska_project_core::project::metadata_objects::object_creation_variant(kind)
        {
            let caption = |key| labels.caption(&format!("platform-property-md-{key}"));
            let enum_caption = |domain, value| {
                editing::paired(labels, |locale| {
                    locale
                        .enum_caption(domain, value)
                        .unwrap_or_else(|| editing::reference_caption(locale, value))
                })
            };
            let mut options = Vec::new();
            for (value, binding) in variant.alternatives {
                let mut option = json!({
                    "value": value, "caption": enum_caption(variant.domain, value), "binding": binding,
                });
                if let Some((property, domain, values)) =
                    eska_project_core::project::metadata_objects::creation_choice_after(
                        variant.property,
                        value,
                    )
                {
                    option["after"] = json!({
                        "property": property, "kind": "values", "multiple": false,
                        "options": values.iter().map(|value| json!({
                            "value": value, "caption": enum_caption(domain, value),
                        })).collect::<Vec<_>>(),
                    });
                    result["propertyCaptions"][property] = caption(property);
                }
                options.push(option);
                result["propertyCaptions"][binding] = caption(binding);
            }
            result["creationVariant"] = json!({
                "property": variant.property, "caption": caption(variant.property), "options": options,
            });
        }
        result["selectedKind"] = json!(kind);
        result["initialFields"] = json!(fields.into_iter().map(|field| {
            let mut value = match field.choices {
                ObjectInitialChoices::Types(choices) => json!({"kind":"types","multiple":true,"options":choices.iter().map(|choice| editing::type_choice(labels,choice)).collect::<Vec<_>>()}),
                ObjectInitialChoices::References { multiple, choices } => json!({"kind":"references","multiple":multiple,"options":choices.iter().map(|choice| editing::reference_choice(labels,choice)).collect::<Vec<_>>()}),
                ObjectInitialChoices::Values { domain, values } => json!({"kind":"values","multiple":false,"options":values.into_iter().map(|value| json!({"caption":editing::paired(labels,|locale| if domain == "PredefinedRecordKind" {
                    locale.text(if value == "true" { "object-predefined-folder" } else { "object-predefined-record" })
                } else if domain == "PredefinedBoolean" {
                    locale.text(if value == "true" { "object-predefined-yes" } else { "object-predefined-no" })
                } else {
                    locale.enum_caption(&domain,&value).unwrap_or_else(|| editing::reference_caption(locale,&value))
                }),"value":value})).collect::<Vec<_>>()}),
            };
            value["property"] = json!(field.property);
            value
        }).collect::<Vec<_>>());
    }
    Ok(result)
}

pub fn schema_failure(error: ObjectError, schema: &Value) -> Value {
    if !matches!(error, ObjectError::Unsupported(_)) {
        return object_failure(error);
    }
    let mut failure = object_failure(error);
    if let Some(context) = schema.get("xmlContext") {
        failure["data"]["details"]["xmlContext"] = context.clone();
    }
    failure
}

pub fn object_plan(plan: &ObjectPlan) -> Value {
    json!({
        "schemaVersion":1,"valid":true,"changed":!plan.files.is_empty() || !plan.directories.is_empty(),
        "operation":object_operation(&plan.prepared.request),
        "objectId":plan.object_id,"prepared":plan.prepared,
        "inputs":plan.inputs.iter().map(|path| dto::path(path)).collect::<Vec<_>>(),
        "files":plan.files.iter().map(|file| json!({
            "path":dto::path(&file.path),
            "action":if file.before.is_none() {"create"} else if file.after.is_none() {"delete"} else {"update"},
            "before":file.before.as_ref().map(|bytes| json!({"bytes":bytes.len(),"snapshot":snapshot_bytes(bytes)})),
            "after":file.after.as_ref().map(|bytes| json!({"bytes":bytes.len(),"snapshot":snapshot_bytes(bytes)})),
        })).collect::<Vec<_>>(),
        "directories":plan.directories,
        "references":plan.references.iter().map(|reference| json!({
            "path":dto::path(&reference.path),"range":reference.range,"reason":reference.reason,"confirmed":reference.confirmed,
        })).collect::<Vec<_>>(),
    })
}

pub fn object_result(result: &ObjectResult) -> Value {
    json!({"schemaVersion":1,"changed":true,"objectId":result.object_id,"snapshot":result.snapshot})
}

pub const fn object_operation(request: &ObjectRequest) -> &'static str {
    match request {
        ObjectRequest::Create { .. } => "create",
        ObjectRequest::CreateModule { .. } => "create-module",
        ObjectRequest::Copy { .. } => "copy",
        ObjectRequest::Delete { .. } => "delete",
        ObjectRequest::CreateDocumentForm { .. } => "create-document-form",
    }
}

/// Attach project-independent captions only to known configuration permissions.
pub fn role_rights_result(labels: &Labels, value: &RoleRights) -> Value {
    let mut result = json!(value);
    if let Some(rows) = result["rights"].as_array_mut() {
        for row in rows {
            if row["category"].is_string()
                && let Some(name) = row["name"].as_str()
            {
                row["caption"] = labels.caption(&format!("role-configuration-right-{name}"));
            }
        }
    }
    result
}

pub fn object_failure(error: ObjectError) -> Value {
    match error {
        ObjectError::Workspace(error) => editing::failure(PropertyEditError::Workspace(error)),
        ObjectError::Edit(error) => editing::failure(PropertyEditError::Edit(error)),
        ObjectError::Name(reason) => domain("creation_invalid_name", json!({"reason":reason})),
        ObjectError::Collision(object) => domain("creation_collision", json!({"objectId":object})),
        ObjectError::Unsupported(kind) => {
            domain("object_unsupported", json!({"metadataKind":kind}))
        }
        ObjectError::Invalid { field, reason } => {
            domain("object_invalid", json!({"field":field,"reason":reason}))
        }
        ObjectError::RoleRightsReviewRequired => domain(
            "property_conflict",
            json!({"field":"snapshot","reason":"role_rights_review_required"}),
        ),
        ObjectError::RoleRightDependencies { right, missing } => domain(
            "object_invalid",
            json!({"field":"rights","reason":"role_right_dependencies","right":right,"missing":missing}),
        ),
        ObjectError::ReviewRequired(references) => {
            domain("object_references", json!({"references":references}))
        }
        ObjectError::Committed(_) => domain("object_committed_refresh_required", json!({})),
        ObjectError::Io { path, source } => domain(
            "object_io",
            json!({"path":dto::path(&path),"reason":format!("{:?}",source.kind())}),
        ),
        ObjectError::Identity(_) => domain("creation_identity_unavailable", json!({})),
        ObjectError::PropertyConflict {
            property,
            value,
            object,
        } => domain(
            "object_property_conflict",
            json!({"property":property,"value":value,"objectId":object}),
        ),
    }
}

pub fn form_schema(
    labels: &Labels,
    schema: &FormEditSchema,
    context: &XmlContext,
    minor: u32,
) -> Value {
    let mut result = json!(schema);
    if minor >= super::XML_CONTEXT_MINOR {
        result["xmlContext"] = json!(context);
    }
    for (index, kind) in schema.element_kinds.iter().enumerate() {
        result["elementKinds"][index]["catalog"] = form_catalog(labels, &kind.catalog);
    }
    for (index, kind) in schema.definition_kinds.iter().enumerate() {
        result["definitionKinds"][index]["catalog"] = form_catalog(labels, &kind.catalog);
    }
    let catalogs = schema
        .element_kinds
        .iter()
        .map(|kind| &kind.catalog)
        .chain(schema.definition_kinds.iter().map(|kind| &kind.catalog));
    form_captions(labels, catalogs.flatten(), &mut result, false);
    result["schemaVersion"] = json!(1);
    result["path"] = dto::path(&schema.path);
    result["requestSchemas"] = request_schemas(minor);
    result
}

/// Row permissions have already been evaluated against the whole selected palette.
pub fn form_properties(
    labels: &Labels,
    mut schema: FormPropertiesSchema,
    context: &XmlContext,
    filter: Option<&Filter<'_>>,
) -> Value {
    let mut result = json!({
        "schemaVersion":1, "discoveryVersion":VERSION,
        "form":schema.form, "path":dto::path(&schema.path), "snapshot":schema.snapshot,
        "xmlContext":context, "writable":schema.writable, "nodeKind":schema.node_kind,
    });
    if let Some(node) = schema.node {
        result["node"] = json!(node);
    }
    if let Some(filter) = filter {
        schema
            .catalog
            .retain(|field| field.source == filter.source && field.name == filter.name);
        result["property"] = json!({"source":filter.source,"name":filter.name});
    }
    result["catalog"] = form_catalog(labels, &schema.catalog);
    form_captions(labels, &schema.catalog, &mut result, true);
    result
}

fn form_captions<'a>(
    labels: &Labels,
    fields: impl IntoIterator<Item = &'a AuthoringProperty>,
    result: &mut Value,
    scoped: bool,
) {
    let mut property_captions = serde_json::Map::new();
    let mut choice_captions = BTreeMap::<_, serde_json::Map<String, Value>>::new();
    for field in fields {
        property_captions.entry(field.id).or_insert_with(|| {
            let key = eska_project_core::project::metadata_model::PropertyKey {
                namespace: Some(eska_project_core::project::forms::FORM_NAMESPACE.to_owned()),
                name: field.id.to_owned(),
            };
            editing::paired(labels, |locale| {
                locale
                    .property_caption(None, &key)
                    .unwrap_or_else(|| field.id.to_owned())
            })
        });
        let automatic = match field.default {
            PlatformPropertyValue::Auto => Some(("Auto", "auto")),
            PlatformPropertyValue::AutoStretch => Some(("Auto", "autoStretch")),
            _ => None,
        }
        .filter(|_| field.values.contains(&"Auto"));
        for (value, key) in automatic
            .into_iter()
            .chain(field.enum_captions.iter().copied())
        {
            if scoped && !field.values.contains(&value) {
                continue;
            }
            let choices = choice_captions.entry(field.id).or_default();
            choices.entry(value.to_owned()).or_insert_with(|| {
                editing::paired(labels, |locale| {
                    locale
                        .form_choice_caption(key)
                        .unwrap_or_else(|| value.to_owned())
                })
            });
        }
    }
    result["propertyCaptions"] = Value::Object(property_captions);
    result["choiceCaptions"] = json!(choice_captions);
}

/// Authoring may encode a concrete XML default; map it back to the shared display key.
fn form_catalog(labels: &Labels, fields: &[AuthoringProperty]) -> Value {
    json!(
        fields
            .iter()
            .map(|field| {
                let default = if let PlatformPropertyValue::Choice(value) = field.default {
                    PlatformPropertyValue::Choice(
                        field
                            .enum_captions
                            .iter()
                            .find_map(|(token, key)| (*token == value).then_some(*key))
                            .unwrap_or(value),
                    )
                } else {
                    field.default
                };
                let mut value = json!(field);
                if let Some(caption) = dto::translations(
                    labels.ru.form_default_caption(default),
                    labels.en.form_default_caption(default),
                ) {
                    value["defaultCaption"] = caption;
                }
                value
            })
            .collect::<Vec<_>>()
    )
}

pub fn form_type_options(
    labels: &Labels,
    project: &eska_project_core::project::metadata_workspace::ProjectSession,
) -> Value {
    render_form_types(labels, &project.form_type_option_views())
}

pub fn render_form_types(labels: &Labels, options: &[FormTypeOptionView<'_>]) -> Value {
    let mut categories = BTreeMap::new();
    let mut choices = Vec::with_capacity(options.len());
    for option in options {
        let key = &option.key;
        let caption = if let Some((prefix, name)) = key.name.split_once('.') {
            // All qualified form options are generated in the configuration namespace.
            let (ru, en) = categories.entry(prefix).or_insert_with(|| {
                use super::property_presentation::type_category;
                (
                    type_category(&labels.ru, prefix),
                    type_category(&labels.en, prefix),
                )
            });
            let caption = |category: Option<&str>| {
                category.map_or_else(
                    || key.name.clone(),
                    |category| format!("{category}: {name}"),
                )
            };
            json!({"ru-RU":caption(ru.as_deref()),"en-US":caption(en.as_deref())})
        } else if option.member == "TypeSet" {
            let family = if matches!(key.name.as_str(), "AnyRef" | "AnyIBRef") {
                key.name.as_str()
            } else {
                key.name.trim_end_matches("Ref")
            };
            labels.caption(&format!("platform-type-set-{family}"))
        } else {
            labels.type_caption(key)
        };
        let mut choice = json!({"key":key,"caption":null,"metadataKind":option.metadata_kind.map(eska_project_core::project::metadata_model::MetadataKind::as_str),"member":option.member});
        choice["caption"] = caption;
        if let Some((name, defaults)) = option.qualifier() {
            choice["qualifier"] = json!({"name":name,"defaults":defaults});
        }
        choices.push(choice);
    }
    let limits = eska_project_core::project::metadata_create::capabilities().limits;
    let mut result =
        json!({"choices":null,"limits":limits,"qualifiers":form_type_qualifiers(labels)});
    result["choices"] = Value::Array(choices);
    result
}

fn form_type_qualifiers(labels: &Labels) -> Value {
    let fields: &[(&str, &[&str])] = &[
        ("Length", &[]),
        ("Digits", &[]),
        ("FractionDigits", &[]),
        ("AllowedLength", &["Variable", "Fixed"]),
        ("AllowedSign", &["Any", "Nonnegative"]),
        ("DateFractions", &["Date", "Time", "DateTime"]),
    ];
    Value::Object(fields.iter().map(|(name, values)| {
        let caption = labels.caption(&format!("platform-property-core-{name}"));
        let choices: Vec<_> = values.iter().map(|value| json!({"value":value,"caption":labels.caption(&format!("platform-value-{name}-{value}"))})).collect();
        ((*name).to_owned(), json!({"caption":caption,"choices":choices}))
    }).collect())
}

pub fn form_plan(plan: &FormEditPlan) -> Value {
    json!({
        "schemaVersion":1,"operation":"form-edit","valid":true,"changed":!plan.is_empty(),
        "form":plan.prepared.request.form,"source":dto::path(&plan.path),"prepared":plan.prepared,
        "assignedIds":plan.assigned_ids,
        "inputs":plan.inputs.iter().map(|path| dto::path(path)).collect::<Vec<_>>(),
        "changes":plan.replacements().iter().map(|replacement| json!({
            "range":replacement.range,"replacement":replacement.text,
        })).collect::<Vec<_>>(),
    })
}

pub fn form_result(result: &FormEditResult) -> Value {
    json!({"schemaVersion":1,"changed":result.refresh.is_some(),"form":result.form,"snapshot":result.snapshot,"assignedIds":result.assigned_ids})
}

pub fn form_failure(error: FormEditError) -> Value {
    match error {
        FormEditError::Edit(error) => editing::failure(PropertyEditError::Edit(error)),
        FormEditError::Workspace(error) => editing::failure(PropertyEditError::Workspace(error)),
        FormEditError::Name(reason) => domain("creation_invalid_name", json!({"reason":reason})),
        FormEditError::Parse(_) => domain("form_invalid_xml", json!({})),
        FormEditError::Invalid { field, reason } => {
            domain("form_invalid", json!({"field":field,"reason":reason}))
        }
        FormEditError::MissingTarget(target) => {
            domain("form_target_missing", json!({"target":target}))
        }
        FormEditError::Collision(name) => domain("form_name_collision", json!({"name":name})),
        FormEditError::References { target, paths } => {
            domain("form_references", json!({"target":target,"paths":paths}))
        }
        FormEditError::Committed(_) => domain("form_committed_refresh_required", json!({})),
    }
}
