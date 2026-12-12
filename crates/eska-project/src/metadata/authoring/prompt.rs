//! Required fields come from the backend catalog, just as they do in the editor wizard.

use eska_presentation::localization::Localizer;
use eska_project_core::project::{
    metadata_objects::{ObjectRequest, object_creation_variant},
    metadata_workspace::ProjectSession,
};
use serde_json::Value;

use super::{super::creation::prompt, input};
use crate::ide::authoring as shared;

pub(super) fn required_properties(
    project: &mut ProjectSession,
    request: &mut ObjectRequest,
    locale: &Localizer,
) -> Result<(), Value> {
    let ObjectRequest::Create {
        kind,
        parent,
        template: None,
        property_values,
        property_references,
        property_types,
        ..
    } = request
    else {
        return Ok(());
    };
    let schema = project
        .object_schema(parent.as_ref())
        .map_err(shared::object_failure)?;
    let mut required = schema
        .required_properties
        .get(kind.as_str())
        .cloned()
        .unwrap_or_default();
    if let Some(variant) = object_creation_variant(*kind) {
        select_variant(&variant, &mut required, property_values, locale)?;
    }
    for property in &required {
        if property_values.contains_key(property)
            || property_references.contains_key(property)
            || property_types.contains_key(property)
        {
            continue;
        }
        let is_type = schema
            .type_properties
            .get(kind.as_str())
            .is_some_and(|fields| fields.contains(property));
        let is_reference = schema
            .reference_properties
            .get(kind.as_str())
            .is_some_and(|fields| fields.contains(property));
        if is_type {
            eprintln!("{}", locale.text("metadata-authoring-required-type-prompt"));
        } else if is_reference {
            eprintln!(
                "{}",
                locale.text("metadata-authoring-required-reference-prompt")
            );
        }
        let value = prompt::line(locale, &format!("platform-property-md-{property}"), None)?;
        if is_type {
            property_types.extend(input::types(&[format!("{property}={value}")])?);
        } else if is_reference {
            property_references.extend(input::references(&[format!("{property}={value}")])?);
        } else {
            property_values.insert(property.clone(), value);
        }
    }
    Ok(())
}

fn select_variant(
    variant: &eska_project_core::project::metadata_objects::ObjectCreationVariant,
    required: &mut Vec<String>,
    property_values: &mut std::collections::BTreeMap<String, String>,
    locale: &Localizer,
) -> Result<(), Value> {
    let default = variant.alternatives[0];
    let mode = if let Some(mode) = property_values.get(variant.property) {
        mode.clone()
    } else if property_values.contains_key(default.1) {
        default.0.to_owned() // preserve the existing invocation with a physical name
    } else {
        let choices = variant
            .alternatives
            .iter()
            .map(|(value, _)| {
                (
                    (*value).to_owned(),
                    locale
                        .enum_caption(variant.domain, value)
                        .unwrap_or_else(|| (*value).to_owned()),
                )
            })
            .collect::<Vec<_>>();
        let value = prompt::choose(
            locale,
            &format!("platform-property-md-{}", variant.property),
            &choices,
            Some(default.0),
        )?;
        property_values.insert(variant.property.to_owned(), value.clone());
        value
    };
    let binding = variant
        .alternatives
        .iter()
        .find_map(|(value, binding)| (*value == mode).then_some(*binding))
        .ok_or_else(|| {
            shared::object_failure(
                eska_project_core::project::metadata_objects::ObjectError::Invalid {
                    field: variant.property,
                    reason: "unsupported_property",
                },
            )
        })?;
    required.retain(|property| {
        !variant
            .alternatives
            .iter()
            .any(|(_, candidate)| property == candidate)
    });
    required.push(binding.to_owned());
    Ok(())
}
