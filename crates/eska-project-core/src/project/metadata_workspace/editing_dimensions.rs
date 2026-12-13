//! Scope account dimensions to fresh declared source and keep dependency tokens separate from XML history.

use super::{
    ObjectSummary, ProjectSession, PropertyEditError, WorkspaceError,
    editing_references::PropertyReferenceChoice,
};
use crate::project::{
    metadata_edit::{
        EditError, EditPlan, FieldStep,
        predefined::{NS, OwnerKind},
        predefined_dimensions as dimensions, snapshot,
    },
    metadata_model::{MetadataKind, ObjectId},
    metadata_parser::{self, PropertiesMode},
};
use roxmltree::{Document, Node};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn path_is_dimensions(path: &[FieldStep]) -> bool {
    matches!(path, [step] if step.occurrence == 0 && step.key == dimensions::key())
}

pub(super) struct Scope {
    snapshot: String,
    descriptor: String,
    choices: BTreeMap<String, ObjectSummary>,
}

impl Scope {
    pub(super) fn token(&self) -> &str {
        &self.snapshot
    }
}

impl ProjectSession {
    pub(super) fn account_dimension_scope(
        &self,
        id: &ObjectId,
    ) -> Result<Scope, PropertyEditError> {
        let (OwnerKind::Accounts, account) =
            OwnerKind::from_id(id).ok_or(EditError::UnsupportedValue)?
        else {
            return Err(EditError::UnsupportedValue.into());
        };
        let (_, descriptor) = self.editing_source(&account)?;
        let parsed = Document::parse(&descriptor).map_err(|_| EditError::InvalidXml)?;
        let rules = dimensions::Rules::from_descriptor(&parsed)?;
        let chart = ObjectId::from_parts(
            None,
            MetadataKind::ChartOfCharacteristicTypes.as_str(),
            rules.chart,
        );
        let configuration = self
            .source
            .read_xml(self.source.descriptor())
            .map_err(WorkspaceError::Source)?
            .ok_or(EditError::UnsupportedValue)?;
        let root = metadata_parser::parse(&configuration, None, PropertiesMode::Summary)
            .map_err(|_| EditError::InvalidXml)?;
        for owner in [&account, &chart] {
            if root
                .references
                .iter()
                .filter(|reference| &reference.id == owner)
                .count()
                != 1
            {
                return Err(EditError::InvalidValue.into());
            }
        }
        let (_, chart_definition) = self.editing_source(&chart)?;
        let chart_parsed = metadata_parser::parse(&chart_definition, None, PropertiesMode::Summary)
            .map_err(|_| EditError::InvalidXml)?;
        if chart_parsed
            .objects
            .first()
            .is_none_or(|object| object.metadata.id() != &chart)
            || ObjectId::from_parts(None, MetadataKind::ChartOfAccounts.as_str(), rules.owner)
                != account
        {
            return Err(EditError::Conflict.into());
        }
        let path = self
            .source
            .predefined_path(&chart)
            .map_err(WorkspaceError::Source)?
            .ok_or(EditError::UnsupportedValue)?;
        let payload = self
            .source
            .read_xml(&path)
            .map_err(WorkspaceError::Source)?;
        let token = snapshot(&format!(
            "{}{}{}{}",
            snapshot(&descriptor),
            snapshot(&configuration),
            snapshot(&chart_definition),
            payload
                .as_deref()
                .map_or_else(|| "missing".to_owned(), snapshot)
        ));
        let choices = payload.as_deref().map_or_else(
            || Ok(BTreeMap::new()),
            |input| dimension_choices(input, &chart, rules.chart),
        )?;
        Ok(Scope {
            snapshot: token,
            descriptor,
            choices,
        })
    }

    pub(super) fn account_dimension_choices(
        &self,
        id: &ObjectId,
        existing: &[String],
    ) -> Result<Vec<PropertyReferenceChoice>, PropertyEditError> {
        let scope = self.account_dimension_scope(id)?;
        if existing
            .iter()
            .any(|value| !scope.choices.contains_key(value))
        {
            return Err(EditError::InvalidValue.into());
        }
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

    pub(super) fn plan_account_dimensions(
        &self,
        id: &ObjectId,
        input: &str,
        values: &[String],
        context: Option<&str>,
    ) -> Result<EditPlan, PropertyEditError> {
        let scope = self.account_dimension_scope(id)?;
        if context.ok_or(EditError::ContextRequired)? != scope.token() {
            return Err(EditError::Conflict.into());
        }
        let descriptor = Document::parse(&scope.descriptor).map_err(|_| EditError::InvalidXml)?;
        let rules = dimensions::Rules::from_descriptor(&descriptor)?;
        let known = scope.choices.into_keys().collect();
        rules.validate(values, &known)?;
        Ok(with_account_item(input, id, |item| {
            rules.validate(&dimensions::values(item)?, &known)?;
            dimensions::replace(input, item, &rules, values)
        })?)
    }

    pub(super) fn validate_account_dimension_replay(
        &self,
        id: &ObjectId,
        plan: &EditPlan,
    ) -> Result<(), PropertyEditError> {
        let read = |input| with_account_item(input, id, dimensions::values);
        // Existing opaque payloads keep their scalar editors; inspect only a changed membership.
        match (read(plan.original()), read(plan.output())) {
            (Ok(before), Ok(after)) if before != after => {
                let scope = self.account_dimension_scope(id)?;
                let descriptor =
                    Document::parse(&scope.descriptor).map_err(|_| EditError::InvalidXml)?;
                dimensions::Rules::from_descriptor(&descriptor)?
                    .validate(&after, &scope.choices.into_keys().collect())?;
            }
            (Ok(_), Err(error)) => return Err(error.into()),
            _ => (),
        }
        Ok(())
    }
}

fn dimension_choices(
    input: &str,
    owner: &ObjectId,
    chart_name: &str,
) -> Result<BTreeMap<String, ObjectSummary>, EditError> {
    let descriptor = metadata_parser::parse_predefined(input, owner, PropertiesMode::Summary)
        .map_err(|_| EditError::InvalidXml)?;
    let document = Document::parse(input).map_err(|_| EditError::InvalidXml)?;
    OwnerKind::Characteristics.validate_payload_type(document.root_element())?;
    let nodes: BTreeMap<_, _> = document
        .descendants()
        .filter(|node| node.has_tag_name((NS, "Item")))
        .map(|node| (node.range().start, node))
        .collect();
    let mut names = BTreeSet::new();
    let mut uuids = BTreeSet::new();
    let mut result = BTreeMap::new();
    for item in descriptor.objects {
        let metadata = &item.metadata;
        if !names.insert(metadata.name().to_lowercase())
            || !crate::project::metadata_objects::xml::valid_uuid(metadata.uuid())
            || !uuids.insert(metadata.uuid().to_ascii_lowercase())
        {
            return Err(EditError::InvalidValue);
        }
        crate::project::metadata_rename::validate_name(metadata.name())
            .map_err(|_| EditError::InvalidValue)?;
        let node = nodes.get(&item.range.start).ok_or(EditError::Conflict)?;
        let mut folder = node
            .children()
            .filter(|node| node.has_tag_name((NS, "IsFolder")));
        let leaf = folder
            .next()
            .and_then(|node| node.text())
            .is_some_and(|value| matches!(value, "false" | "0"))
            && folder.next().is_none()
            && !node
                .children()
                .any(|node| node.has_tag_name((NS, "ChildItems")));
        if leaf {
            result.insert(
                format!(
                    "ChartOfCharacteristicTypes.{chart_name}.{}",
                    metadata.name()
                ),
                ObjectSummary {
                    id: metadata.id().clone(),
                    kind: metadata.kind(),
                    name: metadata.name().to_owned(),
                    uuid: Some(metadata.uuid().to_owned()),
                    parent: metadata.parent().cloned(),
                    synonyms: item.synonyms,
                },
            );
        }
    }
    Ok(result)
}

fn with_account_item<T>(
    input: &str,
    id: &ObjectId,
    run: impl FnOnce(Node<'_, '_>) -> Result<T, EditError>,
) -> Result<T, EditError> {
    let (OwnerKind::Accounts, owner) = OwnerKind::from_id(id).ok_or(EditError::UnsupportedValue)?
    else {
        return Err(EditError::UnsupportedValue);
    };
    let parsed = metadata_parser::parse_predefined(input, &owner, PropertiesMode::Summary)
        .map_err(|_| EditError::InvalidXml)?;
    let item = parsed
        .objects
        .iter()
        .find(|item| item.metadata.id() == id)
        .ok_or(EditError::Conflict)?;
    let document = Document::parse(input).map_err(|_| EditError::InvalidXml)?;
    OwnerKind::Accounts.validate_payload_type(document.root_element())?;
    let node = document
        .descendants()
        .find(|node| node.has_tag_name((NS, "Item")) && node.range() == item.range)
        .ok_or(EditError::Conflict)?;
    run(node)
}
