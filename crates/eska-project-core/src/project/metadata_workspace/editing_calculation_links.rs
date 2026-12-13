//! Scope the three calculation link editors to their permitted plans and source revision.
use super::{
    ObjectSummary, ProjectSession, PropertyEditError, WorkspaceError,
    editing_references::PropertyReferenceChoice,
};
use crate::project::{
    ProjectType,
    metadata_edit::{
        EditError, EditPlan, FieldStep,
        predefined::{NS, OwnerKind},
        predefined_calculation_links::{self as links, List},
        snapshot,
    },
    metadata_model::{MetadataKind, ObjectId},
    metadata_parser::{self, PropertiesMode},
    metadata_rename::validate_name,
};
use roxmltree::{Document, Node};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn calculation_list(path: &[FieldStep]) -> Option<List> {
    let [step] = path else {
        return None;
    };
    (step.occurrence == 0)
        .then(|| List::ALL.into_iter().find(|list| step.key == list.key()))
        .flatten()
}

pub(super) struct Scope {
    pub token: String,
    choices: BTreeMap<String, ObjectSummary>,
    base: Option<BTreeSet<ObjectId>>,
    displaced: Option<ObjectId>,
}

impl Scope {
    pub(super) const fn available(&self, list: List) -> bool {
        match list {
            List::Base => self.base.is_some(),
            List::Leading => true,
            List::Displaced => self.displaced.is_some(),
        }
    }

    fn includes(&self, list: List, choice: &ObjectSummary) -> bool {
        let Some(parent) = &choice.parent else {
            return false;
        };
        match list {
            List::Base => self
                .base
                .as_ref()
                .is_some_and(|plans| plans.contains(parent)),
            List::Leading => true,
            List::Displaced => self.displaced.as_ref() == Some(parent),
        }
    }

    fn validate(&self, list: List, values: &[String]) -> Result<(), EditError> {
        if !self.available(list) {
            return Err(EditError::UnsupportedValue);
        }
        if values.iter().all(|value| {
            self.choices
                .get(value)
                .is_some_and(|choice| self.includes(list, choice))
        }) {
            Ok(())
        } else {
            Err(EditError::InvalidValue)
        }
    }
}

impl ProjectSession {
    pub(super) fn calculation_scope(&self, id: &ObjectId) -> Result<Scope, PropertyEditError> {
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
        let base = links::declared_plans(&doc, owner_name)
            .ok()
            .map(|names| {
                names
                    .into_iter()
                    .map(|name| {
                        ObjectId::from_parts(
                            None,
                            MetadataKind::ChartOfCalculationTypes.as_str(),
                            name,
                        )
                    })
                    .collect::<BTreeSet<_>>()
            })
            .filter(|plans| plans.iter().all(|plan| check_declared(plan).is_ok()));
        let displaced = links::uses_action_period(&doc, owner_name)
            .unwrap_or(false)
            .then_some(owner);
        let plans = declarations
            .references
            .iter()
            .filter(|entry| entry.kind == MetadataKind::ChartOfCalculationTypes)
            .map(|entry| &entry.id)
            .collect::<BTreeSet<_>>();
        let mut hashes = vec![
            id.to_string(),
            snapshot(&configuration),
            snapshot(&definition),
        ];
        let mut choices = BTreeMap::new();
        for plan in plans {
            check_declared(plan)?;
            self.read_calculation_plan(plan, id, &mut hashes, &mut choices)?;
        }
        Ok(Scope {
            token: snapshot(&hashes.join("\0")),
            choices,
            base,
            displaced,
        })
    }

    fn read_calculation_plan(
        &self,
        plan: &ObjectId,
        id: &ObjectId,
        hashes: &mut Vec<String>,
        choices: &mut BTreeMap<String, ObjectSummary>,
    ) -> Result<(), PropertyEditError> {
        let name = plan
            .as_str()
            .split_once(':')
            .ok_or(EditError::InvalidValue)?
            .1;
        let (_, descriptor) = self.editing_source(plan)?;
        let parsed = metadata_parser::parse(&descriptor, None, PropertiesMode::Summary)
            .map_err(|_| EditError::InvalidXml)?;
        if parsed
            .objects
            .first()
            .is_none_or(|object| object.metadata.id() != plan)
        {
            return Err(EditError::Conflict.into());
        }
        hashes.push(snapshot(&descriptor));
        let path = self
            .source
            .predefined_path(plan)
            .map_err(WorkspaceError::Source)?
            .ok_or(EditError::UnsupportedValue)?;
        let payload = self
            .source
            .read_xml(&path)
            .map_err(WorkspaceError::Source)?;
        if let Some(payload) = payload {
            hashes.push(snapshot(&payload));
            choices.extend(read_choices(&payload, plan, name, id)?);
        } else {
            hashes.push("missing".to_owned());
        }
        Ok(())
    }

    pub(super) fn calculation_choices(
        &self,
        id: &ObjectId,
        list: List,
        existing: &[String],
    ) -> Result<Vec<PropertyReferenceChoice>, PropertyEditError> {
        let scope = self.calculation_scope(id)?;
        scope.validate(list, existing)?;
        Ok(scope
            .choices
            .iter()
            .filter(|(_, object)| scope.includes(list, object))
            .map(|(value, object)| PropertyReferenceChoice {
                value: value.clone(),
                object: object.clone(),
                standard_attribute: None,
            })
            .collect())
    }

    pub(super) fn plan_calculation_list(
        &self,
        id: &ObjectId,
        input: &str,
        list: List,
        values: &[String],
        context: Option<&str>,
    ) -> Result<EditPlan, PropertyEditError> {
        let scope = self.calculation_scope(id)?;
        if context.ok_or(EditError::ContextRequired)? != scope.token {
            return Err(EditError::Conflict.into());
        }
        scope.validate(list, values)?;
        Ok(with_item(input, id, |item| {
            scope.validate(list, &links::values(item, list)?)?;
            links::replace(input, item, list, values)
        })?)
    }

    pub(super) fn validate_calculation_replay(
        &self,
        id: &ObjectId,
        plan: &EditPlan,
    ) -> Result<(), PropertyEditError> {
        let read = |xml| {
            with_item(xml, id, |item| {
                Ok(List::ALL.map(|list| links::values(item, list)))
            })
        };
        let before = read(plan.original())?;
        let after = read(plan.output())?;
        let mut scope = None;
        for ((list, before), after) in List::ALL.into_iter().zip(before).zip(after) {
            match (before, after) {
                (Ok(before), Ok(after)) if before != after => {
                    let current = if let Some(current) = &scope {
                        current
                    } else {
                        scope.insert(self.calculation_scope(id)?)
                    };
                    current.validate(list, &after)?;
                }
                (Ok(_), Err(error)) => return Err(error.into()),
                _ => (),
            }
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
