//! Scope a predefined calculation base to the plans declared in its owner's descriptor.
use super::{
    ObjectSummary, ProjectSession, PropertyEditError, WorkspaceError,
    editing_references::PropertyReferenceChoice,
};
use crate::project::{
    ProjectType,
    metadata_edit::{
        EditError, EditPlan, FieldStep,
        predefined::{NS, OwnerKind},
        predefined_base as base, snapshot,
    },
    metadata_model::{MetadataKind, ObjectId},
    metadata_parser::{self, PropertiesMode},
    metadata_rename::validate_name,
};
use roxmltree::{Document, Node};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn path_is_base(path: &[FieldStep]) -> bool {
    matches!(path, [step] if step.occurrence == 0 && step.key == base::key())
}

pub(super) struct Scope {
    pub token: String,
    choices: BTreeMap<String, ObjectSummary>,
}

impl Scope {
    fn validate(&self, values: &[String]) -> Result<(), EditError> {
        if values.iter().all(|value| self.choices.contains_key(value)) {
            Ok(())
        } else {
            Err(EditError::InvalidValue)
        }
    }
}

impl ProjectSession {
    pub(super) fn calculation_base_scope(&self, id: &ObjectId) -> Result<Scope, PropertyEditError> {
        if self.project().configuration().project_type() != ProjectType::Configuration {
            return Err(EditError::UnsupportedValue.into());
        }
        let owner = owner(id)?;
        let owner_name = owner
            .as_str()
            .split_once(':')
            .ok_or(EditError::InvalidValue)?
            .1;
        let (_, definition) = self.editing_source(&owner)?;
        let configuration = self
            .source
            .read_xml(self.source.descriptor())
            .map_err(WorkspaceError::Source)?
            .ok_or(EditError::UnsupportedValue)?;
        let declarations = metadata_parser::parse(&configuration, None, PropertiesMode::Summary)
            .map_err(|_| EditError::InvalidXml)?;
        let check_declared = |id: &ObjectId| {
            if declarations
                .references
                .iter()
                .filter(|entry| &entry.id == id)
                .count()
                == 1
            {
                Ok(())
            } else {
                Err(EditError::Conflict)
            }
        };
        check_declared(&owner)?;
        let doc = Document::parse(&definition).map_err(|_| EditError::InvalidXml)?;
        let plans = base::declared_plans(&doc, owner_name)?;
        let mut hashes = vec![
            id.to_string(),
            snapshot(&configuration),
            snapshot(&definition),
        ];
        let mut choices = BTreeMap::new();
        for name in plans {
            let plan =
                ObjectId::from_parts(None, MetadataKind::ChartOfCalculationTypes.as_str(), name);
            check_declared(&plan)?;
            let (_, descriptor) = self.editing_source(&plan)?;
            let parsed = metadata_parser::parse(&descriptor, None, PropertiesMode::Summary)
                .map_err(|_| EditError::InvalidXml)?;
            if parsed
                .objects
                .first()
                .is_none_or(|object| object.metadata.id() != &plan)
            {
                return Err(EditError::Conflict.into());
            }
            hashes.push(snapshot(&descriptor));
            let path = self
                .source
                .predefined_path(&plan)
                .map_err(WorkspaceError::Source)?
                .ok_or(EditError::UnsupportedValue)?;
            let payload = self
                .source
                .read_xml(&path)
                .map_err(WorkspaceError::Source)?;
            if let Some(payload) = payload {
                hashes.push(snapshot(&payload));
                choices.extend(read_choices(&payload, &plan, name, id)?);
            } else {
                hashes.push("missing".to_owned());
            }
        }
        Ok(Scope {
            token: snapshot(&hashes.join("\0")),
            choices,
        })
    }

    pub(super) fn calculation_base_choices(
        &self,
        id: &ObjectId,
        existing: &[String],
    ) -> Result<Vec<PropertyReferenceChoice>, PropertyEditError> {
        let scope = self.calculation_base_scope(id)?;
        scope.validate(existing)?;
        Ok(scope
            .choices
            .into_iter()
            .map(|(value, object)| PropertyReferenceChoice {
                value,
                object,
                standard_attribute: None,
            })
            .collect())
    }

    pub(super) fn plan_calculation_base(
        &self,
        id: &ObjectId,
        input: &str,
        values: &[String],
        context: Option<&str>,
    ) -> Result<EditPlan, PropertyEditError> {
        let scope = self.calculation_base_scope(id)?;
        if context.ok_or(EditError::ContextRequired)? != scope.token {
            return Err(EditError::Conflict.into());
        }
        scope.validate(values)?;
        Ok(with_item(input, id, |item| {
            scope.validate(&base::values(item)?)?;
            base::replace(input, item, values)
        })?)
    }

    pub(super) fn validate_calculation_base_replay(
        &self,
        id: &ObjectId,
        plan: &EditPlan,
    ) -> Result<(), PropertyEditError> {
        let before = with_item(plan.original(), id, base::values);
        let after = with_item(plan.output(), id, base::values);
        match (before, after) {
            (Ok(before), Ok(after)) if before != after => {
                self.calculation_base_scope(id)?.validate(&after)?;
            }
            (Ok(_), Err(error)) => return Err(error.into()),
            _ => (),
        }
        Ok(())
    }
}

fn owner(id: &ObjectId) -> Result<ObjectId, EditError> {
    let (OwnerKind::CalculationTypes, owner) =
        OwnerKind::from_id(id).ok_or(EditError::UnsupportedValue)?
    else {
        return Err(EditError::UnsupportedValue);
    };
    if id.parent().as_ref() != Some(&owner) {
        return Err(EditError::UnsupportedValue);
    }
    Ok(owner)
}

fn read_choices(
    input: &str,
    owner: &ObjectId,
    plan: &str,
    source: &ObjectId,
) -> Result<BTreeMap<String, ObjectSummary>, EditError> {
    let parsed = metadata_parser::parse_predefined(input, owner, PropertiesMode::Summary)
        .map_err(|_| EditError::InvalidXml)?;
    let document = Document::parse(input).map_err(|_| EditError::InvalidXml)?;
    OwnerKind::CalculationTypes.validate_payload_type(document.root_element())?;
    let mut names = BTreeSet::new();
    let mut uuids = BTreeSet::new();
    let mut result = BTreeMap::new();
    for entry in parsed.objects {
        let item = &entry.metadata;
        let uuid = item.uuid().to_ascii_lowercase();
        if item.parent() != Some(owner)
            || !names.insert(item.name().to_lowercase())
            || !crate::project::metadata_objects::xml::valid_uuid(&uuid)
            || uuid == "00000000-0000-0000-0000-000000000000"
            || !uuids.insert(uuid)
        {
            return Err(EditError::InvalidValue);
        }
        validate_name(item.name()).map_err(|_| EditError::InvalidValue)?;
        if item.id() != source {
            result.insert(
                format!("ChartOfCalculationTypes.{plan}.{}", item.name()),
                ObjectSummary {
                    id: item.id().clone(),
                    kind: item.kind(),
                    name: item.name().to_owned(),
                    uuid: Some(item.uuid().to_owned()),
                    parent: Some(owner.clone()),
                    synonyms: entry.synonyms,
                },
            );
        }
    }
    Ok(result)
}

fn with_item<T>(
    input: &str,
    id: &ObjectId,
    action: impl FnOnce(Node<'_, '_>) -> Result<T, EditError>,
) -> Result<T, EditError> {
    let owner = owner(id)?;
    let parsed = metadata_parser::parse_predefined(input, &owner, PropertiesMode::Summary)
        .map_err(|_| EditError::InvalidXml)?;
    let entry = parsed
        .objects
        .iter()
        .find(|entry| entry.metadata.id() == id)
        .ok_or(EditError::Conflict)?;
    let document = Document::parse(input).map_err(|_| EditError::InvalidXml)?;
    OwnerKind::CalculationTypes.validate_payload_type(document.root_element())?;
    let item = document
        .root_element()
        .children()
        .find(|node| node.has_tag_name((NS, "Item")) && node.range() == entry.range)
        .ok_or(EditError::Conflict)?;
    action(item)
}
