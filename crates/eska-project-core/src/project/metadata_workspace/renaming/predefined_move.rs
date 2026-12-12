//! Reparent a native predefined declaration without changing its UUID, code or runtime name.

use super::{ProjectSession, RenameError, WorkspaceError};
use crate::project::{
    ProjectType,
    metadata_edit::{
        EditError, EditPlan, Replacement,
        predefined::{NS, OwnerFields, OwnerKind},
        snapshot,
    },
    metadata_model::{MetadataKind, ObjectId},
    metadata_objects::xml::{self, valid_uuid},
    metadata_parser::{self, ParsedDescriptor, PropertiesMode},
    metadata_rename::{RenameFile, RenamePlan, RenameReplacement, inventory, transaction::Guard},
};
use roxmltree::{Document, Node};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

const XML: &str = "http://www.w3.org/XML/1998/namespace";

/// A source-validated destination in the existing chart, ordered by Designer source order.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PredefinedMoveTarget {
    pub id: ObjectId,
    pub path: Vec<String>,
}

/// The transaction hash is independent of the public token that also binds the destination.
pub struct PredefinedMovePlan {
    pub plan: RenamePlan,
    pub token: String,
}

struct Input {
    owner: ObjectId,
    kind: OwnerKind,
    descriptor_path: PathBuf,
    descriptor: String,
    path: PathBuf,
    xml: String,
    config_path: PathBuf,
    config: String,
}

impl ProjectSession {
    /// Whether this identity can be reparented in a known main-configuration schema.
    pub fn predefined_move_available(&self, id: &ObjectId) -> bool {
        self.project().configuration().project_type() == ProjectType::Configuration
            && matches!(OwnerKind::from_id(id), Some((kind, owner)) if owner != *id && kind != OwnerKind::CalculationTypes)
    }

    /// Show only groups/accounts outside the moving subtree, in the same native owner.
    ///
    /// # Errors
    /// Malformed, unsupported and undeclared predefined source is rejected.
    pub fn predefined_move_targets(
        &mut self,
        id: &ObjectId,
    ) -> Result<Vec<PredefinedMoveTarget>, RenameError> {
        let input = self.read_predefined_move(id)?;
        let parsed = input.parse()?;
        let xml = document(&input.xml)?;
        let descriptor = document(&input.descriptor)?;
        let rules = input.rules(&descriptor)?;
        let item = item_node(&xml, &parsed, id)?;
        let source = item.parent_element().ok_or(EditError::InvalidXml)?;
        let current = id.parent().ok_or(EditError::UnsupportedValue)?;
        let mut targets = Vec::new();
        if current != input.owner && equivalent_scope(source, xml.root_element()) {
            targets.push(PredefinedMoveTarget {
                id: input.owner.clone(),
                path: Vec::new(),
            });
        }
        let nodes: BTreeMap<_, _> = xml
            .descendants()
            .filter(|node| node.has_tag_name((NS, "Item")))
            .map(|node| (node.range().start, node))
            .collect();
        let mut labels = BTreeMap::new();
        for entry in &parsed.objects {
            let item_id = entry.metadata.id();
            let parent = entry.metadata.parent().ok_or(EditError::InvalidXml)?;
            let mut path: Vec<String> = labels.get(parent).cloned().unwrap_or_default();
            path.push(entry.metadata.name().to_owned());
            labels.insert(item_id.clone(), path.clone());
            let node = *nodes.get(&entry.range.start).ok_or(EditError::Conflict)?;
            if item_id != &current
                && !inside(item_id, id)
                && rules.accepts_parent(node)
                && destination(node).is_ok_and(|container| equivalent_scope(source, container))
            {
                targets.push(PredefinedMoveTarget {
                    id: item_id.clone(),
                    path,
                });
            }
        }
        Ok(targets)
    }

    /// Preview only local declaration edits, leaving runtime names and references unchanged.
    ///
    /// # Errors
    /// Rejects a stale, cross-owner, cyclic or lexically unsafe destination.
    pub fn preview_predefined_move(
        &mut self,
        id: &ObjectId,
        parent: &ObjectId,
    ) -> Result<PredefinedMovePlan, RenameError> {
        let source = self.source.reopen().map_err(WorkspaceError::Source)?;
        let mut fresh = Self::open(source)?;
        fresh.source_protections = self.source_protections.clone();
        let input = fresh.read_predefined_move(id)?;
        let mut plan = input.plan(id, parent)?;
        fresh.rename_support(&mut plan)?;
        let token = snapshot(&format!(
            "{}\0{}",
            plan.snapshot,
            plan.new_object_id.as_str()
        ));
        Ok(PredefinedMovePlan { plan, token })
    }

    /// Rebuild the preview under the existing reversible source transaction.
    ///
    /// # Errors
    /// Rejects stale destination consent, changed source, protected records and blocked dependencies.
    pub fn apply_predefined_move(
        &mut self,
        id: &ObjectId,
        parent: &ObjectId,
        token: &str,
    ) -> Result<RenamePlan, RenameError> {
        let guard = Guard::acquire(self.project().root())?;
        guard.check_clear(self.project().source())?;
        let preview = self.preview_predefined_move(id, parent)?;
        if preview.token != token {
            return Err(EditError::Conflict.into());
        }
        self.publish_identity_change(&guard, preview.plan, true)
    }

    fn read_predefined_move(&mut self, id: &ObjectId) -> Result<Input, RenameError> {
        if !self.predefined_move_available(id) {
            return Err(EditError::UnsupportedValue.into());
        }
        let (kind, owner) = OwnerKind::from_id(id).ok_or(EditError::UnsupportedValue)?;
        self.reveal_declared_object(id)?;
        let definition = self
            .source
            .object_descriptor(&owner)
            .map_err(WorkspaceError::Source)?
            .ok_or(EditError::UnsupportedValue)?;
        let read = |path| {
            self.source
                .read_xml(path)
                .map_err(WorkspaceError::Source)
                .and_then(|input| input.ok_or_else(|| WorkspaceError::UnknownObject(id.clone())))
        };
        let descriptor_path = definition.path;
        let descriptor = read(&descriptor_path)?;
        let path = descriptor_path
            .with_extension("")
            .join("Ext/Predefined.xml");
        let xml = read(&path)?;
        let config_path = self.source.descriptor().to_owned();
        let config = read(&config_path)?;
        let parsed = metadata_parser::parse(&config, None, PropertiesMode::Summary)
            .map_err(|_| EditError::InvalidXml)?;
        if parsed
            .references
            .iter()
            .filter(|reference| reference.id == owner)
            .count()
            != 1
        {
            return Err(EditError::Conflict.into());
        }
        Ok(Input {
            owner,
            kind,
            descriptor_path,
            descriptor,
            path,
            xml,
            config_path,
            config,
        })
    }
}

impl Input {
    fn parse(&self) -> Result<ParsedDescriptor, EditError> {
        let parsed =
            metadata_parser::parse_predefined(&self.xml, &self.owner, PropertiesMode::Summary)
                .map_err(|_| EditError::InvalidXml)?;
        let mut names = BTreeSet::new();
        let mut ids = BTreeSet::new();
        for item in &parsed.objects {
            let uuid = item.metadata.uuid();
            if !valid_uuid(uuid)
                || !ids.insert(uuid.to_ascii_lowercase())
                || !names.insert(item.metadata.name().to_lowercase())
            {
                return Err(EditError::InvalidValue);
            }
        }
        Ok(parsed)
    }

    fn rules(&self, descriptor: &Document<'_>) -> Result<OwnerFields, EditError> {
        let object = descriptor
            .root_element()
            .children()
            .find(|node| node.has_tag_name((xml::MD, self.kind.metadata_kind().designer_tag())))
            .ok_or(EditError::InvalidXml)?;
        OwnerFields::read(
            self.kind,
            xml::properties(object).map_err(|_| EditError::InvalidXml)?,
        )
    }

    fn plan(&self, id: &ObjectId, parent: &ObjectId) -> Result<RenamePlan, EditError> {
        if inside(parent, id)
            || id.parent().as_ref() == Some(parent)
            || OwnerKind::from_id(parent)
                .is_none_or(|(kind, owner)| kind != self.kind || owner != self.owner)
        {
            return Err(EditError::InvalidValue);
        }
        let parsed = self.parse()?;
        let original = document(&self.xml)?;
        self.kind.validate_payload_type(original.root_element())?;
        let item = item_node(&original, &parsed, id)?;
        let source = item.parent_element().ok_or(EditError::InvalidXml)?;
        let target = if parent == &self.owner {
            original.root_element()
        } else {
            let group = item_node(&original, &parsed, parent)?;
            let descriptor = document(&self.descriptor)?;
            if !self.rules(&descriptor)?.accepts_parent(group) {
                return Err(EditError::InvalidValue);
            }
            group
        };
        let container = destination(target)?;
        if !equivalent_scope(source, container) {
            return Err(EditError::UnsupportedValue);
        }
        let from = item.range();
        let bytes = &self.xml[from.clone()];
        let extra = if target == container && target.has_tag_name((NS, "Item")) {
            let prefix = container
                .lookup_prefix(NS)
                .map_or_else(String::new, |prefix| format!("{prefix}:"));
            format!("<{prefix}ChildItems>{bytes}</{prefix}ChildItems>")
        } else {
            bytes.to_owned()
        };
        let insert = append(&self.xml, container, extra)?;
        let edit = EditPlan::from_replacements(
            &self.xml,
            vec![
                Replacement {
                    range: from,
                    text: String::new(),
                },
                insert,
            ],
        )?;
        let metadata = &parsed
            .objects
            .iter()
            .find(|candidate| candidate.metadata.id() == id)
            .ok_or(EditError::Conflict)?
            .metadata;
        let name = metadata.name().to_owned();
        let new_id =
            ObjectId::from_parts(Some(parent), MetadataKind::PredefinedItem.as_str(), &name);
        validate_result(edit.output(), &self.owner, &parsed, id, &new_id, bytes)?;
        Ok(self.transaction(id, new_id, name, metadata.uuid().to_owned(), &edit))
    }

    fn transaction(
        &self,
        id: &ObjectId,
        new_id: ObjectId,
        name: String,
        uuid: String,
        edit: &EditPlan,
    ) -> RenamePlan {
        let inputs = [
            (self.config_path.as_path(), self.config.as_str()),
            (&self.descriptor_path, &self.descriptor),
            (&self.path, &self.xml),
        ];
        RenamePlan {
            object_id: id.clone(),
            new_object_id: new_id,
            uuid,
            old_name: name.clone(),
            snapshot: inventory::snapshot_scoped_inputs(id.as_str(), &name, &inputs),
            new_name: name,
            files: vec![RenameFile {
                path: self.path.clone(),
                snapshot: snapshot(&self.xml),
                uncertain: Vec::new(),
                replacements: edit
                    .replacements()
                    .iter()
                    .map(|change| RenameReplacement {
                        range: change.range.clone(),
                        before: self.xml[change.range.clone()].to_owned(),
                        after: change.text.clone(),
                    })
                    .collect(),
            }],
            moves: Vec::new(),
            issues: Vec::new(),
            scope: Some(vec![
                self.config_path.clone(),
                self.descriptor_path.clone(),
                self.path.clone(),
            ]),
        }
    }
}

fn inside(id: &ObjectId, root: &ObjectId) -> bool {
    id == root
        || id
            .as_str()
            .strip_prefix(root.as_str())
            .is_some_and(|tail| tail.starts_with('/'))
}

fn item_node<'a, 'b>(
    document: &'a Document<'b>,
    parsed: &ParsedDescriptor,
    id: &ObjectId,
) -> Result<Node<'a, 'b>, EditError> {
    let item = parsed
        .objects
        .iter()
        .find(|item| item.metadata.id() == id)
        .ok_or(EditError::Conflict)?;
    document
        .descendants()
        .find(|node| node.has_tag_name((NS, "Item")) && node.range() == item.range)
        .ok_or(EditError::Conflict)
}

fn destination<'a, 'b>(node: Node<'a, 'b>) -> Result<Node<'a, 'b>, EditError> {
    let mut children = node
        .children()
        .filter(|child| child.has_tag_name((NS, "ChildItems")));
    let container = children.next().unwrap_or(node);
    if children.next().is_some() {
        return Err(EditError::InvalidXml);
    }
    Ok(container)
}

/// Preserve all inherited `QName` and XML semantic context of the verbatim subtree.
fn equivalent_scope(left: Node<'_, '_>, right: Node<'_, '_>) -> bool {
    let bindings = |node: Node<'_, '_>| {
        node.namespaces()
            .map(|ns| (ns.name().map(str::to_owned), ns.uri().to_owned()))
            .collect::<BTreeMap<_, _>>()
    };
    bindings(left) == bindings(right)
        && ["base", "lang", "space"].into_iter().all(|key| {
            let inherited = |node: Node<'_, '_>| {
                node.ancestors()
                    .filter_map(|ancestor| ancestor.attribute((XML, key)))
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            };
            inherited(left) == inherited(right)
        })
}

fn document(input: &str) -> Result<Document<'_>, EditError> {
    xml::document(input).map_err(|_| EditError::InvalidXml)
}

fn append(input: &str, node: Node<'_, '_>, value: String) -> Result<Replacement, EditError> {
    let range = node.range();
    let raw = &input[range.clone()];
    if let Some(offset) = raw.rfind("</") {
        let at = range.start + offset;
        return Ok(Replacement {
            range: at..at,
            text: value,
        });
    }
    if !raw.ends_with("/>") {
        return Err(EditError::InvalidXml);
    }
    let tag = raw[1..]
        .split(|c: char| c.is_whitespace() || c == '/')
        .next()
        .ok_or(EditError::InvalidXml)?;
    Ok(Replacement {
        range: range.end - 2..range.end,
        text: format!(">{value}</{tag}>"),
    })
}

fn validate_result(
    output: &str,
    owner: &ObjectId,
    before: &ParsedDescriptor,
    id: &ObjectId,
    new_id: &ObjectId,
    bytes: &str,
) -> Result<(), EditError> {
    let after = metadata_parser::parse_predefined(output, owner, PropertiesMode::Summary)
        .map_err(|_| EditError::InvalidXml)?;
    let identity =
        |item: &metadata_parser::ParsedObject, key| (key, item.metadata.uuid().to_owned());
    let expected: BTreeMap<_, _> = before
        .objects
        .iter()
        .map(|item| identity(item, item.metadata.id().renamed(id, new_id)))
        .collect();
    let observed: BTreeMap<_, _> = after
        .objects
        .iter()
        .map(|item| identity(item, item.metadata.id().clone()))
        .collect();
    let document = document(output)?;
    if expected != observed || &output[item_node(&document, &after, new_id)?.range()] != bytes {
        return Err(EditError::Conflict);
    }
    Ok(())
}
