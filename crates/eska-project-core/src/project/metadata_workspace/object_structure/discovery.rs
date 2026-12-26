//! New-object selectors are resolved lazily after the caller chooses a kind.

use super::ProjectSession;
use crate::project::{
    metadata_edit::{
        ScalarSchema, TextDomain, initial_field, reference_lists, references, type_sets,
    },
    metadata_model::{MetadataKind, ObjectId},
    metadata_objects::{
        ObjectError, ObjectInitialChoices, ObjectInitialField, ObjectSchema, templates,
    },
    metadata_workspace::PropertyEditError,
};

impl ProjectSession {
    /// Discover allowed values for required and unique properties without creating a temporary object.
    ///
    /// # Errors
    /// Rejects unsupported kinds/owners or unreadable reference declarations.
    pub fn object_initial_fields(
        &mut self,
        parent: Option<&ObjectId>,
        kind: MetadataKind,
    ) -> Result<Vec<ObjectInitialField>, ObjectError> {
        let schema = self.object_schema(parent)?;
        self.initial_fields(parent, kind, &schema)
    }

    /// Reuse the owner and kind checks from this request's live discovery.
    ///
    /// # Errors
    /// Rejects unsupported kinds or unreadable reference declarations.
    pub fn object_initial_fields_for_schema(
        &mut self,
        schema: &ObjectSchema,
        kind: MetadataKind,
    ) -> Result<Vec<ObjectInitialField>, ObjectError> {
        self.initial_fields(schema.parent.as_ref(), kind, schema)
    }

    fn initial_fields(
        &mut self,
        parent: Option<&ObjectId>,
        kind: MetadataKind,
        schema: &ObjectSchema,
    ) -> Result<Vec<ObjectInitialField>, ObjectError> {
        if !schema.kinds.contains(&kind) {
            return Err(ObjectError::Unsupported(kind));
        }
        if let Some(fields) = schema.optional_properties.get(kind.as_str())
            && kind == MetadataKind::PredefinedItem
        {
            return Ok(fields
                .iter()
                .filter_map(|field| {
                    let (domain, values) = match field.as_str() {
                        "IsFolder" => ("PredefinedRecordKind", &["false", "true"][..]),
                        "AccountType" => (
                            "AccountType",
                            crate::project::metadata_edit::predefined::ACCOUNT_TYPES,
                        ),
                        "OffBalance" | "ActionPeriodIsBase" => {
                            ("PredefinedBoolean", &["false", "true"][..])
                        }
                        name if name.starts_with("AccountingFlag.") => {
                            ("PredefinedBoolean", &["false", "true"][..])
                        }
                        _ => return None,
                    };
                    Some(ObjectInitialField {
                        property: field.clone(),
                        choices: ObjectInitialChoices::Values {
                            domain: domain.to_owned(),
                            values: values.iter().map(|value| (*value).to_owned()).collect(),
                        },
                    })
                })
                .collect());
        }
        let id = ObjectId::from_parts(parent, kind.as_str(), "Object");
        let mut result = Vec::new();
        let properties = initial_properties(kind, &id);
        for property in properties {
            let choices = if let Some(rule) = type_sets::rule(&id, property) {
                ObjectInitialChoices::Types(
                    self.type_set_choices(rule.domain, &id)
                        .map_err(property_error)?,
                )
            } else if let Some(rule) = reference_lists::rule(kind.designer_tag(), property) {
                ObjectInitialChoices::References {
                    multiple: true,
                    choices: self
                        .reference_list_choices(rule.domain)
                        .map_err(property_error)?,
                }
            } else {
                match initial_field(kind, property) {
                    Some(ScalarSchema::Reference { domain, .. }) => {
                        ObjectInitialChoices::References {
                            multiple: false,
                            choices: self
                                .reference_list_choices(&domain)
                                .map_err(property_error)?,
                        }
                    }
                    Some(ScalarSchema::Text {
                        domain: Some(TextDomain::CommandGroup),
                    }) => {
                        let mut values: Vec<_> = references::COMMAND_GROUPS
                            .iter()
                            .map(|value| (*value).to_owned())
                            .collect();
                        values.extend(
                            self.objects
                                .values()
                                .filter(|object| {
                                    object.kind == MetadataKind::CommandGroup
                                        && object.parent.is_none()
                                })
                                .map(|object| format!("CommandGroup.{}", object.name)),
                        );
                        ObjectInitialChoices::Values {
                            domain: "StandardCommandsGroup".to_owned(),
                            values,
                        }
                    }
                    Some(ScalarSchema::Enum { domain, values }) => {
                        ObjectInitialChoices::Values { domain, values }
                    }
                    _ => continue,
                }
            };
            result.push(ObjectInitialField {
                property: property.to_owned(),
                choices,
            });
        }
        Ok(result)
    }
}

fn initial_properties(kind: MetadataKind, id: &ObjectId) -> Vec<&'static str> {
    let mut properties = templates::required_properties_at(kind, id).to_vec();
    if kind == MetadataKind::ExternalDataFunction {
        properties.push("Type");
    }
    if let Some(property) = templates::unique_property(kind)
        && !properties.contains(&property)
    {
        properties.push(property);
    }
    properties
}

fn property_error(error: PropertyEditError) -> ObjectError {
    match error {
        PropertyEditError::Workspace(error) => ObjectError::Workspace(error),
        PropertyEditError::Edit(error) | PropertyEditError::Related { error, .. } => {
            ObjectError::Edit(error)
        }
        PropertyEditError::Committed(error) => ObjectError::Committed(error),
    }
}
