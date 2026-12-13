//! Scope predefined characteristic types to the declared parent chart, with a fresh dependency token.

use super::{ProjectSession, PropertyEditError, PropertyTypeChoice, WorkspaceError};
use crate::project::{
    metadata_edit::{
        EditError, EditPlan, FieldStep, TypeDomain,
        predefined::OwnerKind,
        predefined_characteristic::{self, Description},
        snapshot, type_sets,
    },
    metadata_model::{ObjectId, PropertyKey},
    metadata_parser::{self, PropertiesMode},
};
use roxmltree::{Document, Node};

pub(super) fn path_is_characteristic_type(path: &[FieldStep]) -> bool {
    matches!(path, [step] if step.occurrence == 0 && step.key == predefined_characteristic::key())
}

impl ProjectSession {
    pub(super) fn characteristic_chart_source(
        &self,
        id: &ObjectId,
    ) -> Result<(ObjectId, String, String), PropertyEditError> {
        let (OwnerKind::Characteristics, owner) = OwnerKind::from_id(id)
            .filter(|(_, owner)| owner != id)
            .ok_or(EditError::UnsupportedValue)?
        else {
            return Err(EditError::UnsupportedValue.into());
        };
        let (_, definition) = self.editing_source(&owner)?;
        let config = self
            .source
            .read_xml(self.source.descriptor())
            .map_err(WorkspaceError::Source)?
            .ok_or(EditError::UnsupportedValue)?;
        let config_model = metadata_parser::parse(&config, None, PropertiesMode::Summary)
            .map_err(|_| EditError::InvalidXml)?;
        let chart_model = metadata_parser::parse(&definition, None, PropertiesMode::Summary)
            .map_err(|_| EditError::InvalidXml)?;
        if config_model
            .references
            .iter()
            .filter(|reference| reference.id == owner)
            .count()
            != 1
            || chart_model
                .objects
                .first()
                .is_none_or(|object| object.metadata.id() != &owner)
        {
            return Err(EditError::Conflict.into());
        }
        let xml = Document::parse(&definition).map_err(|_| EditError::InvalidXml)?;
        Description::from_chart(&xml)?;
        let token = snapshot(&format!("{}{}", snapshot(&config), snapshot(&definition)));
        Ok((owner, definition, token))
    }

    pub(super) fn characteristic_type_choices(
        &mut self,
        id: &ObjectId,
        path: &[FieldStep],
    ) -> Result<Vec<PropertyTypeChoice>, PropertyEditError> {
        if !path_is_characteristic_type(path) {
            return Err(EditError::UnsupportedValue.into());
        }
        let (owner, definition, _) = self.characteristic_chart_source(id)?;
        let chart = Document::parse(&definition).map_err(|_| EditError::InvalidXml)?;
        let chart = Description::from_chart(&chart)?;
        let (_, input) = self.editing_source(id)?;
        with_item(&input, id, &owner, |item| {
            Description::from_item(item)?.validate_subset(&chart)
        })?;
        let mut choices = Vec::new();
        for key in chart.keys() {
            let object = type_sets::target(TypeDomain::Value, &key)
                .map(|parts| self.property_reference(&parts))
                .transpose()?;
            choices.push(PropertyTypeChoice { key, object });
        }
        Ok(choices)
    }

    pub(super) fn plan_characteristic_types(
        &mut self,
        id: &ObjectId,
        input: &str,
        keys: &[PropertyKey],
        context: Option<&str>,
    ) -> Result<EditPlan, PropertyEditError> {
        let (owner, definition, token) = self.characteristic_chart_source(id)?;
        if context.ok_or(EditError::ContextRequired)? != token {
            return Err(EditError::Conflict.into());
        }
        let chart = Document::parse(&definition).map_err(|_| EditError::InvalidXml)?;
        let chart = Description::from_chart(&chart)?;
        let plan = with_item(input, id, &owner, |item| {
            Description::from_item(item)?.replace(input, &chart, keys)
        })?;
        for key in keys {
            if let Some(parts) = type_sets::target(TypeDomain::Value, key) {
                self.property_reference(&parts)?;
            }
        }
        with_item(plan.output(), id, &owner, |item| {
            Description::from_item(item)?.validate_subset(&chart)
        })?;
        Ok(plan)
    }

    pub(super) fn validate_characteristic_replay(
        &self,
        id: &ObjectId,
        plan: &EditPlan,
    ) -> Result<(), PropertyEditError> {
        let (_, owner) = OwnerKind::from_id(id).ok_or(EditError::UnsupportedValue)?;
        let read = |input| {
            with_item(input, id, &owner, |item| {
                let current = Description::from_item(item)?;
                Ok(current.keys())
            })
        };
        match (read(plan.original()), read(plan.output())) {
            (Ok(before), Ok(after)) if before != after => {
                let (_, definition, _) = self.characteristic_chart_source(id)?;
                let chart = Document::parse(&definition).map_err(|_| EditError::InvalidXml)?;
                let chart = Description::from_chart(&chart)?;
                with_item(plan.output(), id, &owner, |item| {
                    Description::from_item(item)?.validate_subset(&chart)
                })?;
            }
            (Ok(_), Err(error)) => return Err(error.into()),
            _ => (),
        }
        Ok(())
    }
}

impl super::PropertyEditPlan {
    /// Describe the exact reviewed XML snapshots, not a second potentially newer disk read.
    ///
    /// # Errors
    /// Invalid retained snapshots fail rather than reporting a different edit.
    pub fn characteristic_membership(&self) -> Result<Option<[Vec<PropertyKey>; 2]>, EditError> {
        let id = &self.primary.object_id;
        let Some((OwnerKind::Characteristics, owner)) = OwnerKind::from_id(id) else {
            return Ok(None);
        };
        if &owner == id {
            return Ok(None);
        }
        let read = |input| {
            with_item(input, id, &owner, |item| {
                Ok(Description::from_item(item)?.keys())
            })
        };
        Ok(Some([
            read(self.primary.plan.original())?,
            read(self.primary.plan.output())?,
        ]))
    }
}

fn with_item<T>(
    input: &str,
    id: &ObjectId,
    owner: &ObjectId,
    run: impl FnOnce(Node<'_, '_>) -> Result<T, EditError>,
) -> Result<T, EditError> {
    let descriptor = metadata_parser::parse_predefined(input, owner, PropertiesMode::Summary)
        .map_err(|_| EditError::InvalidXml)?;
    let target = descriptor
        .objects
        .iter()
        .find(|item| item.metadata.id() == id)
        .ok_or(EditError::Conflict)?;
    let document = Document::parse(input).map_err(|_| EditError::InvalidXml)?;
    OwnerKind::Characteristics.validate_payload_type(document.root_element())?;
    let node = document
        .descendants()
        .find(|node| node.is_element() && node.range() == target.range)
        .ok_or(EditError::Conflict)?;
    run(node)
}
