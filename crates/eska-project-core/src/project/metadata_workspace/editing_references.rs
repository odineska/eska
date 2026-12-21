//! Resolve selector values against declared objects, without allowing free-form XML references.

use super::{ObjectSummary, ProjectSession, PropertyEditError};
use crate::project::{
    configurator::TreeOptions,
    metadata_edit::{
        EditError, FieldStep, PropertyChange, ScalarSchema, choice_fields, reference_lists,
        references, type_links, types,
    },
    metadata_model::{MetadataKind, NodeId, ObjectId, PropertyKey},
};

/// One allowed Designer reference, with its object identity and human presentation context.
pub struct PropertyReferenceChoice {
    pub value: String,
    pub object: ObjectSummary,
    pub standard_attribute: Option<String>,
}

impl ProjectSession {
    /// Enumerate references in the property's declared domain, preserving existing list membership.
    ///
    /// # Errors
    /// Rejects unknown objects, fields without a reference domain and invalid source mappings.
    pub fn property_reference_choices(
        &mut self,
        id: &ObjectId,
        path: &[FieldStep],
    ) -> Result<Vec<PropertyReferenceChoice>, PropertyEditError> {
        if crate::project::metadata_edit::choice_links::list_path(path) {
            if self.project().configuration().project_type()
                != crate::project::ProjectType::Configuration
            {
                return Err(EditError::UnsupportedValue.into());
            }
            return Ok(self
                .property_link_fields(id, path)?
                .into_iter()
                .filter(|choice| choice.standard_attribute.is_none())
                .collect());
        }
        self.property_scalar_reference_choices(id, path)
    }

    fn property_scalar_reference_choices(
        &mut self,
        id: &ObjectId,
        path: &[FieldStep],
    ) -> Result<Vec<PropertyReferenceChoice>, PropertyEditError> {
        let editing = self.property_fields(id)?;
        let field = editing
            .properties
            .fields
            .iter()
            .find(|field| field.path == path)
            .ok_or(EditError::UnsupportedValue)?;
        if let ScalarSchema::References { domain, values } = &field.schema {
            return self.scoped_list_choices(id, domain, values);
        }
        let ScalarSchema::Reference {
            domain,
            reference_type,
            ..
        } = &field.schema
        else {
            return Err(EditError::UnsupportedValue.into());
        };
        if domain == crate::project::metadata_edit::external_hierarchy::PARENT_DOMAIN {
            let (_, input) = self.editing_source(id)?;
            let valid =
                crate::project::metadata_edit::external_hierarchy::parent_choices(&input, id)?;
            return Ok(self
                .external_table_field_choices(id)?
                .into_iter()
                .filter(|target| valid.contains(&target.value))
                .collect());
        }
        if domain == "FunctionalOptionLocation" {
            return self.reference_list_choices(domain);
        }
        if matches!(domain.as_str(), choice_fields::DOMAIN | type_links::DOMAIN) {
            return self.property_link_fields(id, path);
        }
        let (kind, parent_kind) = references::target(domain).ok_or(EditError::UnsupportedValue)?;
        let mut owner = self.object(id)?.clone();
        let parent = if domain == "BasicForm" {
            if path
                .last()
                .is_some_and(|step| step.key.name == "ChoiceForm")
            {
                let Some(target) = self.choice_form_owner(reference_type.as_ref())? else {
                    return Ok(Vec::new());
                };
                owner = target;
            } else if !matches!(
                owner.kind,
                MetadataKind::Report
                    | MetadataKind::DataProcessor
                    | MetadataKind::ExternalDataCube
                    | MetadataKind::ExternalDimensionTable
            ) {
                return Err(EditError::UnsupportedValue.into());
            }
            self.children(&NodeId::Object(owner.id.clone()), TreeOptions::default())?;
            Some(owner.id.clone())
        } else if let Some(parent_kind) = parent_kind {
            if owner.kind != parent_kind {
                return Err(EditError::UnsupportedValue.into());
            }
            self.children(&NodeId::Object(id.clone()), TreeOptions::default())?;
            Some(id.clone())
        } else {
            None
        };
        let prefix = parent
            .as_ref()
            .map(|_| self.property_child_reference_prefix(&owner))
            .transpose()?;
        let mut result = Vec::new();
        for candidate in self
            .objects
            .values()
            .filter(|object| object.kind == kind && object.parent == parent)
        {
            let suffix = format!("{}.{}", kind.designer_tag(), candidate.name);
            let value = prefix
                .as_ref()
                .map_or_else(|| suffix.clone(), |prefix| format!("{prefix}.{suffix}"));
            let duplicate = !matches!(field.schema, ScalarSchema::Reference { nullable: true, .. })
                && editing.properties.fields.iter().any(|other| {
                    other.path != field.path
                        && other.path.len() == path.len()
                        && other.path[..path.len() - 1] == path[..path.len() - 1]
                        && other.value == value
                });
            if !duplicate {
                result.push(PropertyReferenceChoice {
                    value,
                    object: candidate.clone(),
                    standard_attribute: None,
                });
            }
        }
        result.sort_by(|left, right| left.value.cmp(&right.value));
        Ok(result)
    }

    fn property_child_reference_prefix(
        &self,
        owner: &ObjectSummary,
    ) -> Result<String, PropertyEditError> {
        let parts = crate::project::designer_source::identity_parts(&owner.id)
            .map_err(super::WorkspaceError::Source)?;
        if &owner.id == self.source.root().id() {
            let tag = match self.project().configuration().project_type() {
                crate::project::ProjectType::Processing => "ExternalDataProcessor",
                crate::project::ProjectType::Report => "ExternalReport",
                _ => owner.kind.designer_tag(),
            };
            return Ok(format!("{tag}.{}", owner.name));
        }
        Ok(parts
            .iter()
            .flat_map(|part| [part.kind.designer_tag(), part.name.as_str()])
            .collect::<Vec<_>>()
            .join("."))
    }

    /// Follow the field's single generated reference type instead of offering unrelated forms.
    fn choice_form_owner(
        &mut self,
        key: Option<&PropertyKey>,
    ) -> Result<Option<ObjectSummary>, PropertyEditError> {
        let Some(key) = key else {
            return Ok(None);
        };
        let (prefix, name) = key
            .name
            .split_once('.')
            .ok_or(EditError::UnsupportedValue)?;
        let tag = types::REFERENCE_TYPES
            .iter()
            .find_map(|(family, tag)| (*family == prefix).then_some(*tag))
            .ok_or(EditError::UnsupportedValue)?;
        let kind = MetadataKind::from_xml_tag(tag).map_err(|_| EditError::UnsupportedValue)?;
        Ok(Some(self.property_reference(&[(kind, name)])?))
    }

    fn scoped_list_choices(
        &mut self,
        id: &ObjectId,
        domain: &str,
        values: &[String],
    ) -> Result<Vec<PropertyReferenceChoice>, PropertyEditError> {
        match domain {
            crate::project::metadata_edit::predefined_dimensions::DOMAIN => {
                self.account_dimension_choices(id, values)
            }
            crate::project::metadata_edit::predefined_calculation_links::DOMAIN => self
                .calculation_choices(
                    id,
                    crate::project::metadata_edit::predefined_calculation_links::List::Base,
                    values,
                ),
            crate::project::metadata_edit::predefined_calculation_links::LEADING_DOMAIN => self
                .calculation_choices(
                    id,
                    crate::project::metadata_edit::predefined_calculation_links::List::Leading,
                    values,
                ),
            crate::project::metadata_edit::predefined_calculation_links::DISPLACED_DOMAIN => self
                .calculation_choices(
                    id,
                    crate::project::metadata_edit::predefined_calculation_links::List::Displaced,
                    values,
                ),
            reference_lists::EXTERNAL_TABLE_FIELDS => self.external_table_field_choices(id),
            _ => self.reference_list_choices(domain),
        }
    }

    /// Both CLI and IDE writes must select an existing object of the exact permitted class and scope.
    pub(super) fn validate_property_reference(
        &mut self,
        id: &ObjectId,
        path: &[FieldStep],
        change: &PropertyChange,
    ) -> Result<(), PropertyEditError> {
        if let PropertyChange::References { values } = change {
            let editing = self.property_fields(id)?;
            let field = editing
                .properties
                .fields
                .iter()
                .find(|field| field.path == path)
                .ok_or(EditError::UnsupportedValue)?;
            let ScalarSchema::References { domain, .. } = &field.schema else {
                return Err(EditError::UnsupportedValue.into());
            };
            reference_lists::validate(domain, values)?;
            for value in values {
                let parts = references::parts(value).ok_or(EditError::InvalidValue)?;
                let target = self.property_reference(&parts)?;
                if domain == reference_lists::EXTERNAL_TABLE_FIELDS
                    && target.parent.as_ref() != Some(id)
                {
                    return Err(EditError::InvalidValue.into());
                }
            }
            return Ok(());
        }
        let PropertyChange::Text { value } = change else {
            return Ok(());
        };
        let editing = self.property_fields(id)?;
        let field = editing
            .properties
            .fields
            .iter()
            .find(|field| field.path == path)
            .ok_or(EditError::UnsupportedValue)?;
        if matches!(
            field.schema,
            ScalarSchema::Text {
                domain: Some(crate::project::metadata_edit::TextDomain::CommandGroup)
            }
        ) && !references::COMMAND_GROUPS.contains(&value.as_str())
        {
            let parts = references::parts(value).ok_or(EditError::InvalidValue)?;
            self.property_reference(&parts)?;
        }
        if let ScalarSchema::Reference {
            nullable,
            ref domain,
            ..
        } = field.schema
        {
            if value.is_empty() && nullable {
                return Ok(());
            }
            if domain == "FunctionalOptionLocation" {
                let parts = references::parts(value).ok_or(EditError::InvalidValue)?;
                if !references::accepts(domain, &parts) {
                    return Err(EditError::InvalidValue.into());
                }
                self.property_reference(&parts)?;
                return Ok(());
            }
            if !self
                .property_reference_choices(id, path)?
                .iter()
                .any(|choice| &choice.value == value)
            {
                return Err(EditError::InvalidValue.into());
            }
            if matches!(domain.as_str(), choice_fields::DOMAIN | type_links::DOMAIN) {
                return Ok(());
            }
            let parts = references::parts(value).ok_or(EditError::InvalidValue)?;
            self.property_reference(&parts)?;
        }
        Ok(())
    }

    fn external_table_field_choices(
        &mut self,
        id: &ObjectId,
    ) -> Result<Vec<PropertyReferenceChoice>, PropertyEditError> {
        if self.reveal_declared_object(id)?.kind != MetadataKind::ExternalDataTable {
            return Err(EditError::UnsupportedValue.into());
        }
        self.children(&NodeId::Object(id.clone()), TreeOptions::default())?;
        let prefix = crate::project::designer_source::identity_parts(id)
            .map_err(super::WorkspaceError::Source)?
            .iter()
            .flat_map(|part| [part.kind.designer_tag(), part.name.as_str()])
            .collect::<Vec<_>>()
            .join(".");
        let mut choices: Vec<_> = self
            .objects
            .values()
            .filter(|object| {
                object.kind == MetadataKind::ExternalDataField && object.parent.as_ref() == Some(id)
            })
            .map(|object| PropertyReferenceChoice {
                value: format!("{prefix}.Field.{}", object.name),
                object: object.clone(),
                standard_attribute: None,
            })
            .collect();
        choices.sort_by(|left, right| left.value.cmp(&right.value));
        Ok(choices)
    }

    pub(super) fn reference_list_choices(
        &mut self,
        domain: &str,
    ) -> Result<Vec<PropertyReferenceChoice>, PropertyEditError> {
        let owners: Vec<_> = self
            .objects
            .values()
            .filter(|object| {
                object.parent.is_none()
                    && matches!(
                        (domain, object.kind),
                        (
                            "FunctionalOptionParameterUse" | "FunctionalOptionLocation",
                            MetadataKind::InformationRegister
                        ) | ("FunctionalOptionLocation", MetadataKind::Catalog)
                            | ("DocumentAttribute", MetadataKind::Document)
                    )
            })
            .map(|object| object.id.clone())
            .collect();
        for owner in owners {
            self.children(&NodeId::Object(owner), TreeOptions::default())?;
        }
        let mut choices = Vec::new();
        for object in self.objects.values() {
            let Ok(parts) = crate::project::designer_source::identity_parts(&object.id) else {
                continue;
            };
            let borrowed: Vec<_> = parts
                .iter()
                .map(|part| (part.kind, part.name.as_str()))
                .collect();
            if !reference_lists::accepts(domain, &borrowed) {
                continue;
            }
            let value = borrowed
                .iter()
                .flat_map(|(kind, name)| [kind.designer_tag(), *name])
                .collect::<Vec<_>>()
                .join(".");
            choices.push(PropertyReferenceChoice {
                value,
                object: object.clone(),
                standard_attribute: None,
            });
        }
        choices.sort_by(|left, right| left.value.cmp(&right.value));
        Ok(choices)
    }
}
