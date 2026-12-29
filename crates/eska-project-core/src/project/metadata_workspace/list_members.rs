//! Read Designer option members and document registers without expanding the referenced branches.

use super::{ProjectSession, WorkspaceError};
use crate::project::{
    ProjectType,
    configurator::ConfiguratorSchema,
    metadata_edit::{reference_lists, reference_parts},
    metadata_model::{
        CollectionKind, MetadataKind as K, MetadataProperty, MetadataValue, NodeId, ObjectId,
    },
    metadata_parser::{ParsedDescriptor, ParsedObject, PropertiesMode},
    metadata_rename::validate_name,
};
use std::{collections::HashMap, sync::Arc};

const XSI: &str = "http://www.w3.org/2001/XMLSchema-instance";
const READABLE: &str = "http://v8.1c.ru/8.3/xcf/readable";
// Limit descriptor fan-out independently of the XML parser's byte and node limits.
const MAX_MEMBERS: usize = 1024;
const MAX_MEMBER_PATH_BYTES: usize = 1024;
const MAX_MEMBER_DEPTH: usize = 4;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MemberIssue {
    Missing,
    Unavailable,
}

/// Borrow the verified chain while its descriptor is resident. The index always
/// refers to the original XML row, even when siblings are resolved together.
pub struct ListMember<'a> {
    pub index: usize,
    pub kind: K,
    pub name: &'a str,
    pub path: Result<&'a [&'a ParsedObject], MemberIssue>,
}

struct Row<'a> {
    index: usize,
    parts: Vec<(K, &'a str)>,
}

impl Row<'_> {
    fn present(
        &self,
        path: Result<&[&ParsedObject], MemberIssue>,
        emit: &mut impl FnMut(ListMember<'_>),
    ) {
        if let Some(&(kind, name)) = self.parts.last() {
            emit(ListMember {
                index: self.index,
                kind,
                name,
                path,
            });
        }
    }
}

/// Only observed configuration members, with inline fields constrained by the
/// actual owner's collections. Subsystems use separate descriptors at every level.
fn option_member(parts: &[(K, &str)]) -> bool {
    let [(root, _), rest @ ..] = parts else {
        return false;
    };
    if *root == K::Subsystem {
        return rest.iter().all(|(kind, _)| *kind == K::Subsystem);
    }
    if !matches!(
        root,
        K::Document
            | K::Catalog
            | K::InformationRegister
            | K::AccumulationRegister
            | K::AccountingRegister
            | K::CommonCommand
            | K::Enum
            | K::Report
            | K::DataProcessor
            | K::CommonForm
            | K::Constant
            | K::DocumentJournal
            | K::ChartOfCharacteristicTypes
            | K::Task
            | K::CommonAttribute
            | K::BusinessProcess
            | K::ChartOfCalculationTypes
            | K::ChartOfAccounts
            | K::ExchangePlan
    ) {
        return false;
    }
    match rest {
        [] => true,
        [(kind, _)] => {
            matches!(
                kind,
                K::Attribute
                    | K::Dimension
                    | K::Resource
                    | K::TabularSection
                    | K::Command
                    | K::AccountingFlag
                    | K::ExtDimensionAccountingFlag
            ) && ConfiguratorSchema::collections(*root).contains(kind)
        }
        [(K::TabularSection, _), (K::Attribute, _)] => {
            ConfiguratorSchema::collections(*root).contains(&K::TabularSection)
        }
        _ => false,
    }
}

/// Detect both lowercase and uppercase collisions, including final sigma.
/// Preserve character boundaries: expanding one letter must not merge it
/// with two distinct letters. Only the original spelling can resolve a path.
fn append_key(key: &mut String, name: &str) {
    for letter in name.chars() {
        if letter.is_ascii() {
            key.push(letter.to_ascii_uppercase());
        } else {
            key.extend(letter.to_lowercase().flat_map(char::to_uppercase));
        }
        key.push('\0');
    }
}

fn collision_key(name: &str) -> String {
    let mut key = String::with_capacity(name.len() * 2);
    append_key(&mut key, name);
    key
}

/// The parser resolves the `QName` at the item, including locally rebound prefixes.
/// Register rows also require the prefixed spelling and exactly one attribute.
fn member_text(owner: K, field: &MetadataProperty) -> Option<&str> {
    if field.key.namespace.as_deref() != Some(READABLE) {
        return None;
    }
    match (
        owner,
        field.key.name.as_str(),
        &field.value,
        field.qualifiers.as_slice(),
    ) {
        (K::FunctionalOption, "Object", MetadataValue::Text(raw), []) => Some(raw),
        (K::Document, "Item", MetadataValue::TypedText { text, key }, [(attr, value)])
            if key.namespace.as_deref() == Some(READABLE)
                && key.name == "MDObjectRef"
                && attr.namespace.as_deref() == Some(XSI)
                && attr.name == "type"
                && value.trim() == value
                && value.contains(':') =>
        {
            Some(text)
        }
        _ => None,
    }
}

fn rows(owner: K, fields: &[MetadataProperty]) -> Vec<Row<'_>> {
    let mut unique = HashMap::new();
    for (index, field) in fields.iter().enumerate() {
        let Some(raw) = member_text(owner, field) else {
            continue;
        };
        if raw.len() > MAX_MEMBER_PATH_BYTES || raw.matches('.').count() >= 2 * MAX_MEMBER_DEPTH {
            continue;
        }
        let Some(parts) = reference_parts(raw) else {
            continue;
        };
        let supported = match owner {
            K::Document => reference_lists::accepts("BasicRegister", &parts),
            K::FunctionalOption => option_member(&parts),
            _ => false,
        };
        if !supported
            || parts
                .iter()
                .zip(raw.split('.').step_by(2))
                .any(|((kind, name), tag)| {
                    kind.designer_tag() != tag || validate_name(name).is_err()
                })
        {
            continue;
        }
        unique
            .entry(collision_key(raw))
            .and_modify(|row| *row = None)
            .or_insert(Some(Row { index, parts }));
    }
    let mut rows = unique.into_values().flatten().collect::<Vec<_>>();
    rows.sort_unstable_by(|a, b| a.parts.cmp(&b.parts));
    rows
}

impl ProjectSession {
    /// Resolve a direct `Content` or `RegisterRecords` list from the selected configuration.
    /// Unsupported and repeated rows remain raw. No search index or module probes.
    pub fn list_members(
        &mut self,
        id: &ObjectId,
        fields: &[MetadataProperty],
        mut emit: impl FnMut(ListMember<'_>),
    ) {
        if fields.len() > MAX_MEMBERS
            || self.project().configuration().project_type() != ProjectType::Configuration
        {
            return;
        }
        let Ok(owner) = self.object(id) else {
            return;
        };
        let rows = rows(owner.kind, fields);
        if rows.is_empty() || !self.list_owner(id) {
            return;
        }
        for group in rows.chunk_by(|a, b| a.parts[0].0 == b.parts[0].0) {
            let kind = group[0].parts[0].0;
            let by_owner = || group.chunk_by(|a, b| a.parts[0] == b.parts[0]);
            let declarations =
                self.root_declarations(kind, by_owner().map(|rows| rows[0].parts[0].1));
            for owners in by_owner() {
                let (_, name) = owners[0].parts[0];
                let declared = declarations
                    .get(name)
                    .ok_or(MemberIssue::Missing)
                    .and_then(|id| id.as_ref().ok_or(MemberIssue::Unavailable));
                self.member_group(owners, declared, &[], &mut emit);
            }
        }
    }

    fn list_owner(&mut self, id: &ObjectId) -> bool {
        let Ok(owner) = self.object(id) else {
            return false;
        };
        if owner.parent.is_some()
            || validate_name(&owner.name).is_err()
            || self.noncanonical_root_ids.contains(self.source.root().id())
            || self
                .root_declarations(owner.kind, [owner.name.as_str()])
                .get(owner.name.as_str())
                != Some(&Some(id.clone()))
        {
            return false;
        }
        let root = self.source.root().id().clone();
        self.verify_source(&root).is_ok()
            && self.load(id, PropertiesMode::All).is_ok_and(|parsed| {
                parsed
                    .objects
                    .first()
                    .is_some_and(|o| o.metadata.id() == id)
                    && !parsed.noncanonical_ids.contains(id)
            })
    }

    /// Check only the referenced root collections. Fold names to detect collisions,
    /// but require the exact spelling for lookup and never navigate by folded name.
    fn root_declarations<'a>(
        &self,
        kind: K,
        names: impl IntoIterator<Item = &'a str>,
    ) -> HashMap<&'a str, Option<ObjectId>> {
        let mut requested = HashMap::new();
        let mut found = HashMap::new();
        for name in names {
            let id = ObjectId::from_parts(None, kind.as_str(), name);
            if self.objects.contains_key(&id) {
                requested.insert(collision_key(name), 0_usize);
                found.insert(name, Some(id));
            }
        }
        if found.is_empty() {
            return found;
        }
        let collection = NodeId::Collection {
            owner: self.source.root().id().clone(),
            kind: CollectionKind::Metadata(kind),
        };
        let Ok(node) = self.node(&collection) else {
            return HashMap::new();
        };
        let mut folded = String::new();
        for child in &node.children {
            if let NodeId::Object(id) = child
                && let Some(entry) = self.objects.get(id)
            {
                folded.clear();
                append_key(&mut folded, &entry.name);
                if let Some(count) = requested.get_mut(&folded) {
                    *count += 1;
                }
            }
        }
        for (name, entry) in &mut found {
            if requested.get(&collision_key(name)) != Some(&1)
                || entry
                    .as_ref()
                    .is_some_and(|id| self.noncanonical_root_ids.contains(id))
            {
                *entry = None;
            }
        }
        found
    }

    fn member_descriptor(&mut self, id: &ObjectId) -> Result<Arc<ParsedDescriptor>, MemberIssue> {
        // A cold load already verifies the source twice during admission.
        // Only previously cached summaries require a fresh read here.
        let parsed = if let Some(parsed) = self.cached_descriptor_summary(id) {
            self.verify_source(id)
                .map_err(|_| MemberIssue::Unavailable)?;
            parsed
        } else {
            self.load(id, PropertiesMode::Summary)
                .map_err(|error| match error {
                    WorkspaceError::MissingSource(_) => MemberIssue::Missing,
                    _ => MemberIssue::Unavailable,
                })?
        };
        if parsed.noncanonical_ids.contains(id)
            || parsed.objects.first().is_none_or(|o| o.metadata.id() != id)
        {
            return Err(MemberIssue::Unavailable);
        }
        Ok(parsed)
    }

    fn member_group(
        &mut self,
        rows: &[Row<'_>],
        declared: Result<&ObjectId, MemberIssue>,
        parents: &[&ParsedObject],
        emit: &mut impl FnMut(ListMember<'_>),
    ) {
        let parsed = match declared.and_then(|id| self.member_descriptor(id)) {
            Ok(parsed) => parsed,
            Err(issue) => {
                for row in rows {
                    row.present(Err(issue), emit);
                }
                return;
            }
        };
        let object = &parsed.objects[0];
        let mut path = parents.to_vec();
        path.push(object);
        let depth = path.len();
        let (direct, nested) = rows.split_at(rows.partition_point(|row| row.parts.len() == depth));
        for row in direct {
            row.present(Ok(&path), emit);
        }
        if nested.is_empty() {
            return;
        }
        if object.metadata.kind() == K::Subsystem {
            for children in nested.chunk_by(|a, b| a.parts[depth] == b.parts[depth]) {
                let name = children[0].parts[depth].1;
                let mut matches = parsed.references.iter().filter(|item| {
                    item.kind == K::Subsystem
                        && &item.owner == object.metadata.id()
                        && crate::project::metadata_rename::same_name(&item.name, name)
                });
                let target = match matches.next() {
                    Some(item)
                        if matches.next().is_some()
                            || parsed.noncanonical_ids.contains(&item.id) =>
                    {
                        Err(MemberIssue::Unavailable)
                    }
                    Some(item) if item.name == name => Ok(&item.id),
                    _ => Err(MemberIssue::Missing),
                };
                self.member_group(children, target, &path, emit);
            }
        } else {
            self.inline_members(&parsed, nested, &mut path, emit);
        }
    }

    fn inline_members<'a>(
        &self,
        parsed: &'a ParsedDescriptor,
        rows: &[Row<'_>],
        path: &mut Vec<&'a ParsedObject>,
        emit: &mut impl FnMut(ListMember<'_>),
    ) {
        let mut children = HashMap::new();
        for object in parsed.objects.iter().skip(1) {
            let meta = &object.metadata;
            children
                .entry((meta.parent(), meta.kind(), collision_key(meta.name())))
                .and_modify(|value| *value = None)
                .or_insert(Some(object));
        }
        for row in rows {
            path.truncate(1);
            let resolved = row.parts[1..].iter().try_for_each(|&(kind, name)| {
                let parent = path.last().map(|o| o.metadata.id());
                let object = children
                    .get(&(parent, kind, collision_key(name)))
                    .ok_or(MemberIssue::Missing)?
                    .ok_or(MemberIssue::Unavailable)?;
                let id = object.metadata.id();
                if object.metadata.name() != name {
                    return Err(MemberIssue::Missing);
                }
                if parsed.noncanonical_ids.contains(id)
                    || (kind == K::Command
                        && !self
                            .source
                            .descriptor_candidates(id)
                            .is_ok_and(|(owner, _)| &owner == path[0].metadata.id()))
                {
                    return Err(MemberIssue::Unavailable);
                }
                path.push(object);
                Ok(())
            });
            row.present(resolved.map(|()| path.as_slice()), emit);
        }
    }
}
