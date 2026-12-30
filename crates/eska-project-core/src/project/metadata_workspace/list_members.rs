//! Read Designer list members without expanding the referenced branches.

mod accounting_flags;
pub use accounting_flags::accounting_flag_properties;
mod catalog_owners;
mod characteristic_fields;
mod configuration_selectors;
pub use characteristic_fields::{
    CharacteristicField, is_characteristic_field, supports_characteristic_fields,
};
pub use configuration_selectors::{ConfigurationSelector, configuration_scalar_properties};
mod field_links;
mod own_fields;
mod saved_selectors;
pub use saved_selectors::{SavedSelector, supports_command_group, supports_picture_reference};
mod form_members;
mod module_methods;
mod named_members;
pub use module_methods::ModuleMethodMember;
mod root_scalars;
mod service_routine;
mod task_addressing;
mod web_service_packages;
pub use field_links::{
    ChoiceValueLocation, FieldLinkList, FieldLinkMember, FieldPropertyMember, FieldTypeSelections,
    StandardFieldLink, StandardFieldMember, direct_reference_type_profile,
    is_choice_array_candidate, is_choice_array_value_candidate, is_choice_value_candidate,
    is_direct_reference_type_candidate, is_empty_fill_candidate, is_empty_fill_reference,
    is_enum_fill_candidate, is_predefined_fill_candidate, is_root_type_members_candidate,
    is_standard_empty_candidate, root_type_members_profile, standard_empty_profile,
    standard_link_list, supports_field_links,
};
pub use own_fields::{OwnFieldList, OwnFieldMember};
pub use root_scalars::{root_scalar_properties, root_scalar_target};

use super::{ProjectSession, WorkspaceError};
use crate::project::{
    ProjectType,
    configurator::ConfiguratorSchema,
    metadata_edit::{TypeDomain, reference_parts, references, type_sets},
    metadata_model::{
        CollectionKind, MetadataKind as K, MetadataProperty, MetadataValue, NodeId, ObjectId,
    },
    metadata_parser::{ParsedDescriptor, ParsedObject, PropertiesMode},
    metadata_rename::validate_name,
};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

const MD: &str = "http://v8.1c.ru/8.3/MDClasses";
const CORE: &str = "http://v8.1c.ru/8.1/data/core";
const CFG: &str = "http://v8.1c.ru/8.1/data/enterprise/current-config";
const XSI: &str = "http://www.w3.org/2001/XMLSchema-instance";
const READABLE: &str = "http://v8.1c.ru/8.3/xcf/readable";
// Limit descriptor fan-out independently of the XML parser's byte and node limits.
pub(super) const MAX_MEMBERS: usize = 1024;
// The observed largest subsystem contains 2,407 entries. Keep a separate bound.
const MAX_SUBSYSTEM_MEMBERS: usize = 4096;
const MAX_SUBSYSTEM_OWNER_DEPTH: usize = 32;
const MAX_MEMBER_PATH_BYTES: usize = 1024;
const MAX_MEMBER_DEPTH: usize = 4;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MemberIssue {
    Missing,
    Unavailable,
}

/// Borrow the verified chain while its descriptor is resident.
pub struct ListMember<'a> {
    /// Original XML row, or None for a verified scalar selector.
    pub index: Option<usize>,
    pub kind: K,
    pub name: &'a str,
    pub path: Result<&'a [&'a ParsedObject], MemberIssue>,
}

/// An explicit event source family or a named selector. A family is never a target.
pub enum EventSourceMember<'a> {
    Family {
        index: usize,
        kind: K,
        family: &'a str,
    },
    Named {
        family: &'a str,
        member: ListMember<'a>,
    },
}

struct Row<'a> {
    index: Option<usize>,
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

/// Common attribute rows contain an explicit metadata selector and independent use flags.
fn common_attribute_member(field: &MetadataProperty) -> Option<&str> {
    if field.key.name != "Item" || !field.qualifiers.is_empty() {
        return None;
    }
    let MetadataValue::Record(children) = &field.value else {
        return None;
    };
    let [metadata, usage, condition] = children.as_slice() else {
        return None;
    };
    let plain = |field: &MetadataProperty, key| {
        field.key.namespace.as_deref() == Some(READABLE)
            && field.key.name == key
            && field.qualifiers.is_empty()
    };
    if !plain(metadata, "Metadata")
        || !plain(usage, "Use")
        || !plain(condition, "ConditionalSeparation")
    {
        return None;
    }
    match (&metadata.value, &usage.value, &condition.value) {
        (MetadataValue::Text(raw), MetadataValue::Text(usage), MetadataValue::Text(condition))
            if matches!(usage.as_str(), "Auto" | "Use" | "DontUse") && condition.is_empty() =>
        {
            Some(raw)
        }
        _ => None,
    }
}

/// The parser resolves the `QName` at the item, including locally rebound prefixes.
/// Typed list items also require the prefixed spelling and exactly one attribute.
fn member_text(owner: K, field: &MetadataProperty) -> Option<&str> {
    if field.key.namespace.as_deref() != Some(READABLE) {
        return None;
    }
    if owner == K::CommonAttribute {
        return common_attribute_member(field);
    }
    match (
        owner,
        field.key.name.as_str(),
        &field.value,
        field.qualifiers.as_slice(),
    ) {
        (K::FunctionalOption, "Object", MetadataValue::Text(raw), []) => Some(raw),
        (
            K::Document
            | K::Catalog
            | K::BusinessProcess
            | K::DocumentJournal
            | K::Sequence
            | K::FunctionalOptionsParameter
            | K::FilterCriterion
            | K::Column
            | K::Subsystem
            | K::Configuration,
            "Item",
            MetadataValue::TypedText { text, key },
            [(attr, value)],
        ) if key.namespace.as_deref() == Some(READABLE)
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

fn member_parts(raw: &str) -> Option<Vec<(K, &str)>> {
    if raw.len() > MAX_MEMBER_PATH_BYTES || raw.matches('.').count() >= 2 * MAX_MEMBER_DEPTH {
        return None;
    }
    let parts = reference_parts(raw)?;
    parts
        .iter()
        .zip(raw.split('.').step_by(2))
        .all(|((kind, name), tag)| kind.designer_tag() == tag && validate_name(name).is_ok())
        .then_some(parts)
}

/// The complete registered-document list is needed to prove column membership.
fn registered_documents(root: &ParsedObject) -> Option<HashSet<&str>> {
    let fields = root.properties.as_ref()?;
    let mut matching = fields.iter().filter(|field| {
        field.property.key.namespace.as_deref() == Some(MD)
            && field.property.key.name == "RegisteredDocuments"
    });
    let field = &matching.next()?.property;
    if matching.next().is_some() || !field.qualifiers.is_empty() {
        return None;
    }
    let MetadataValue::Record(items) = &field.value else {
        return None;
    };
    if items.len() > MAX_MEMBERS {
        return None;
    }
    let mut registered = HashSet::with_capacity(items.len());
    let mut folded = HashSet::with_capacity(items.len());
    for item in items {
        let raw = member_text(K::DocumentJournal, item)?;
        let name = raw.strip_prefix("Document.")?;
        if raw.len() > MAX_MEMBER_PATH_BYTES
            || validate_name(name).is_err()
            || !folded.insert(collision_key(name))
        {
            return None;
        }
        registered.insert(name);
    }
    Some(registered)
}

fn rows<'a>(
    owner: K,
    fields: &'a [MetadataProperty],
    scalar: Option<&'a str>,
    based_on: bool,
) -> Vec<Row<'a>> {
    let mut unique = HashMap::new();
    for (index, field) in fields.iter().enumerate() {
        let Some(raw) = member_text(owner, field) else {
            continue;
        };
        let Some(parts) = member_parts(raw) else {
            continue;
        };
        let supported = if based_on {
            // BasedOn lists only explicit inputs to the current object, not the inverse.
            matches!(
                (owner, parts.as_slice()),
                (K::Document | K::Catalog, [(K::Document | K::Catalog, _)])
                    | (K::BusinessProcess, [(K::Catalog | K::Task, _)])
            )
        } else {
            match owner {
                K::Configuration => matches!(parts.as_slice(), [(K::Role, _)]),
                K::Document => references::accepts("BasicRegister", &parts),
                K::DocumentJournal | K::Sequence => references::accepts("Document", &parts),
                K::Column => references::accepts("DocumentAttribute", &parts),
                K::CommonAttribute => {
                    matches!(parts.as_slice(), [(kind, _)] if kind.collection_folder().is_some())
                }
                K::Subsystem => {
                    matches!(parts.as_slice(), [(kind, _)] if kind.collection_folder().is_some())
                        || parts.iter().all(|(kind, _)| *kind == K::Subsystem)
                }
                K::FunctionalOption => option_member(&parts),
                K::FilterCriterion => match parts.as_slice() {
                    [(root, _), (K::Attribute, _)] => {
                        ConfiguratorSchema::collections(*root).contains(&K::Attribute)
                    }
                    [(root, _), (K::TabularSection, _), (K::Attribute, _)] => {
                        ConfiguratorSchema::collections(*root).contains(&K::TabularSection)
                    }
                    _ => false,
                },
                K::FunctionalOptionsParameter => {
                    references::accepts("FunctionalOptionParameterUse", &parts)
                }
                _ => false,
            }
        };
        if !supported {
            continue;
        }
        // One attribute per document type in a journal column, not one per path.
        let key = if owner == K::Column { parts[0].1 } else { raw };
        unique
            .entry(collision_key(key))
            .and_modify(|row| *row = None)
            .or_insert(Some(Row {
                index: Some(index),
                parts,
            }));
    }
    let mut rows = unique.into_values().flatten().collect::<Vec<_>>();
    // Location and Content are independent, even when they name the same object.
    // Group them only after checking duplicates, to read each descriptor once.
    if let Some(parts) = scalar.and_then(member_parts)
        && match owner {
            K::FunctionalOption => references::accepts("FunctionalOptionLocation", &parts),
            _ => false,
        }
    {
        rows.push(Row { index: None, parts });
    }
    rows.sort_unstable_by(|a, b| a.parts.cmp(&b.parts));
    rows
}

/// Resolve only an exact, unambiguous declared child subsystem.
fn subsystem_child<'a>(
    parsed: &'a ParsedDescriptor,
    owner: &ObjectId,
    name: &str,
) -> Result<&'a ObjectId, MemberIssue> {
    let mut matches = parsed.references.iter().filter(|item| {
        item.kind == K::Subsystem
            && &item.owner == owner
            && crate::project::metadata_rename::same_name(&item.name, name)
    });
    match matches.next() {
        Some(item) if matches.next().is_some() || parsed.noncanonical_ids.contains(&item.id) => {
            Err(MemberIssue::Unavailable)
        }
        Some(item) if item.name == name => Ok(&item.id),
        _ => Err(MemberIssue::Missing),
    }
}

/// Designer stores named `DefinedType` sources in `TypeSet`, not `Type`.
/// Keep qualified family identity: object and manager for one metadata object
/// are distinct source selectors. Do not change the writer's separate domain.
struct EventSourceRows<'a> {
    named: Vec<Row<'a>>,
    families: Vec<(usize, K, &'a str)>,
}

fn event_source_rows(fields: &[MetadataProperty]) -> Option<EventSourceRows<'_>> {
    if fields.is_empty() || fields.len() > MAX_MEMBERS {
        return None;
    }
    let families = type_sets::families(TypeDomain::EventSource);
    let families: HashMap<_, _> = families
        .iter()
        .map(|(family, kind)| (family.as_str(), *kind))
        .collect();
    let mut unique = HashSet::with_capacity(fields.len());
    let mut rows = Vec::with_capacity(fields.len());
    let mut sets = Vec::new();
    for (index, field) in fields.iter().enumerate() {
        let MetadataValue::QualifiedText { text, key } = &field.value else {
            return None;
        };
        if field.key.namespace.as_deref() != Some(CORE)
            || !field.qualifiers.is_empty()
            || key.namespace.as_deref() != Some(CFG)
            || text.trim() != text
            || !text.contains(':')
            || key.name.len() > MAX_MEMBER_PATH_BYTES
            || !unique.insert(collision_key(&key.name))
        {
            return None;
        }
        let (family, name) = key
            .name
            .split_once('.')
            .map_or((key.name.as_str(), None), |(f, n)| (f, Some(n)));
        let kind = *families.get(family)?;
        match (field.key.name.as_str(), name) {
            ("TypeSet", None) if kind != K::DefinedType => sets.push((index, kind, family)),
            // Designer also emits unqualified manager families as Type.
            ("Type", None) if family.ends_with("Manager") && family != "ConstantValueManager" => {
                sets.push((index, kind, family));
            }
            ("Type", Some(name)) if kind != K::DefinedType && kind != K::Recalculation => {
                validate_name(name).ok()?;
                rows.push(Row {
                    index: Some(index),
                    parts: vec![(kind, name)],
                });
            }
            ("TypeSet", Some(name)) if kind == K::DefinedType => {
                validate_name(name).ok()?;
                rows.push(Row {
                    index: Some(index),
                    parts: vec![(kind, name)],
                });
            }
            // Named recalculation paths have a different ownership discriminator.
            _ => return None,
        }
    }
    rows.sort_unstable_by(|a, b| a.parts.cmp(&b.parts));
    Some(EventSourceRows {
        named: rows,
        families: sets,
    })
}

#[derive(Clone, Copy)]
struct RootBatchKinds {
    documents: bool,
    catalogs: bool,
}

impl RootBatchKinds {
    /// Batch only previously verified, individually declared root profiles.
    /// Nested targets and other metadata kinds keep ordinary admission.
    fn for_explicit_list(rows: &[Row<'_>]) -> Self {
        let enough = |target| {
            rows.iter()
                .filter(|row| matches!(row.parts.as_slice(), [(k, _)] if *k == target))
                .take(2)
                .count()
                == 2
        };
        Self {
            documents: enough(K::Document),
            catalogs: enough(K::Catalog),
        }
    }
}

impl ProjectSession {
    /// Resolve verified root selectors and document journal column references.
    /// Unsupported and repeated rows remain raw. No search index or module probes.
    pub fn list_members(
        &mut self,
        id: &ObjectId,
        fields: &[MetadataProperty],
        scalar: Option<&str>,
        emit: impl FnMut(ListMember<'_>),
    ) {
        self.list_members_for(id, fields, scalar, false, emit);
    }

    /// Verified inputs to an observed `BasedOn` owner; never traverse the inverse or fill fields.
    pub fn based_on_members(
        &mut self,
        id: &ObjectId,
        fields: &[MetadataProperty],
        emit: impl FnMut(ListMember<'_>),
    ) {
        self.list_members_for(id, fields, None, true, emit);
    }

    fn list_members_for(
        &mut self,
        id: &ObjectId,
        fields: &[MetadataProperty],
        scalar: Option<&str>,
        based_on: bool,
        mut emit: impl FnMut(ListMember<'_>),
    ) {
        if self.project().configuration().project_type() != ProjectType::Configuration {
            return;
        }
        let Ok(owner) = self.object(id) else {
            return;
        };
        let kind = owner.kind;
        let limit = if !based_on && kind == K::Subsystem {
            MAX_SUBSYSTEM_MEMBERS
        } else {
            MAX_MEMBERS
        };
        let fields = if fields.len() > limit { &[] } else { fields };
        let mut rows = rows(kind, fields, scalar, based_on);
        if rows.is_empty() {
            return;
        }
        if kind == K::Column {
            if !self.journal_column_rows(id, &mut rows) || rows.is_empty() {
                return;
            }
        } else if kind == K::Subsystem {
            if self.subsystem_list_owner(id).is_none() {
                return;
            }
        } else if self.list_owner(id).is_none() {
            return;
        }
        if based_on || kind == K::FunctionalOption {
            // Only the actual saved list goes through this path. A scalar
            // Location in a group with a nested target still uses full admission.
            self.resolve_rows_with_root_batch(
                id,
                RootBatchKinds::for_explicit_list(&rows),
                &rows,
                &mut emit,
            );
        } else {
            self.resolve_rows(id, kind, &rows, &mut emit);
        }
    }

    /// Only a canonical, complete event source list is projected. No family expansion.
    pub fn event_source_members(
        &mut self,
        id: &ObjectId,
        fields: &[MetadataProperty],
        mut emit: impl FnMut(EventSourceMember<'_>),
    ) -> bool {
        if self.project().configuration().project_type() != ProjectType::Configuration
            || !self
                .object(id)
                .is_ok_and(|owner| owner.kind == K::EventSubscription)
        {
            return false;
        }
        let Some(rows) = event_source_rows(fields) else {
            return false;
        };
        if self.list_owner(id).is_none() {
            return false;
        }
        self.emit_event_source_rows(id, fields, rows, &mut emit);
        true
    }

    fn emit_event_source_rows(
        &mut self,
        id: &ObjectId,
        fields: &[MetadataProperty],
        rows: EventSourceRows<'_>,
        emit: &mut impl FnMut(EventSourceMember<'_>),
    ) {
        for (index, kind, family) in rows.families {
            emit(EventSourceMember::Family {
                index,
                kind,
                family,
            });
        }
        self.resolve_rows(id, K::EventSubscription, &rows.named, &mut |member| {
            let Some(index) = member.index else { return };
            let MetadataValue::QualifiedText { key, .. } = &fields[index].value else {
                return;
            };
            let Some((family, _)) = key.name.split_once('.') else {
                return;
            };
            emit(EventSourceMember::Named { family, member });
        });
    }

    fn resolve_rows(
        &mut self,
        id: &ObjectId,
        kind: K,
        rows: &[Row<'_>],
        emit: &mut impl FnMut(ListMember<'_>),
    ) {
        let batch = if kind == K::Subsystem {
            RootBatchKinds::for_explicit_list(rows)
        } else {
            RootBatchKinds {
                documents: matches!(kind, K::DocumentJournal | K::Sequence),
                catalogs: false,
            }
        };
        self.resolve_rows_with_root_batch(id, batch, rows, emit);
    }

    fn resolve_rows_with_root_batch(
        &mut self,
        id: &ObjectId,
        batch: RootBatchKinds,
        rows: &[Row<'_>],
        emit: &mut impl FnMut(ListMember<'_>),
    ) {
        let mut summaries =
            (batch.documents || batch.catalogs).then(|| self.root_summary_batch(id));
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
                if ((kind == K::Document && batch.documents)
                    || (kind == K::Catalog && batch.catalogs))
                    && let (Some(batch), [row]) = (&mut summaries, owners)
                    && row.parts.len() == 1
                    && let Some(index) = row.index
                {
                    if let Err(issue) = declared.and_then(|id| {
                        self.root_summary_member(batch, index, id, kind, |object| {
                            row.present(Ok(&[object]), emit);
                        })
                    }) {
                        row.present(Err(issue), emit);
                    }
                } else {
                    self.member_group(owners, declared, &[], emit);
                }
            }
        }
    }

    fn list_owner(&mut self, id: &ObjectId) -> Option<Arc<ParsedDescriptor>> {
        let owner = self.object(id).ok()?;
        if owner.parent.is_some()
            || validate_name(&owner.name).is_err()
            || self.noncanonical_root_ids.contains(self.source.root().id())
            || self
                .root_declarations(owner.kind, [owner.name.as_str()])
                .get(owner.name.as_str())
                != Some(&Some(id.clone()))
        {
            return None;
        }
        let root = self.source.root().id().clone();
        self.verify_source(&root).ok()?;
        let parsed = self.load(id, PropertiesMode::All).ok()?;
        parsed.canonical_root(id)?;
        Some(parsed)
    }

    /// Verify a separately stored subsystem through its exact declared ancestry.
    /// Do not treat other descendants as root selector owners.
    fn subsystem_list_owner(&mut self, id: &ObjectId) -> Option<Arc<ParsedDescriptor>> {
        let parts = crate::project::designer_source::identity_parts(id).ok()?;
        if parts.len() > MAX_SUBSYSTEM_OWNER_DEPTH
            || parts
                .iter()
                .any(|part| part.kind != K::Subsystem || validate_name(&part.name).is_err())
        {
            return None;
        }
        let (root, rest) = parts.split_first()?;
        let mut owner = ObjectId::from_parts(None, K::Subsystem.as_str(), &root.name);
        let mut parsed = self.list_owner(&owner)?;
        for child in rest {
            let target = subsystem_child(&parsed, &owner, &child.name).ok()?;
            let next = ObjectId::from_parts(Some(&owner), K::Subsystem.as_str(), &child.name);
            if target != &next {
                return None;
            }
            parsed = self.member_descriptor(&next).ok()?;
            owner = next;
        }
        (&owner == id).then_some(parsed)
    }

    /// A column may name only an attribute of a document registered in its own journal.
    /// Do not allow other inline objects to bypass root-owner admission.
    fn journal_column_rows(&mut self, id: &ObjectId, rows: &mut Vec<Row<'_>>) -> bool {
        let Some((parent, name)) = self
            .object(id)
            .ok()
            .and_then(|owner| Some((owner.parent.clone()?, owner.name.clone())))
        else {
            return false;
        };
        if validate_name(&name).is_err()
            || !self
                .object(&parent)
                .is_ok_and(|owner| owner.kind == K::DocumentJournal)
        {
            return false;
        }
        let Some(parsed) = self.list_owner(&parent) else {
            return false;
        };
        if self.verify_source(&parent).is_err() {
            return false;
        }
        let Some(root) = parsed.canonical_root(&parent) else {
            return false;
        };
        let mut matches = parsed.objects.iter().filter(|object| {
            let meta = &object.metadata;
            meta.kind() == K::Column
                && meta.parent() == Some(&parent)
                && crate::project::metadata_rename::same_name(meta.name(), &name)
        });
        if !matches
            .next()
            .is_some_and(|object| object.metadata.id() == id && object.metadata.name() == name)
            || matches.next().is_some()
            || parsed.noncanonical_ids.contains(id)
            || root.children.iter().filter(|child| *child == id).count() != 1
        {
            return false;
        }
        let Some(registered) = registered_documents(root) else {
            return false;
        };
        rows.retain(|row| registered.contains(row.parts[0].1));
        true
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
        parsed.canonical_root(id).ok_or(MemberIssue::Unavailable)?;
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
                let target = subsystem_child(&parsed, object.metadata.id(), name);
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
        // A scalar selector needs all spelling collisions, but no index of
        // unrelated siblings. Reuse the same folded key as the batch lookup.
        let single = match rows {
            [row] if row.parts.len() == 2 => {
                let (kind, name) = row.parts[1];
                Some((kind, collision_key(name)))
            }
            _ => None,
        };
        let mut folded = String::new();
        let mut children = HashMap::new();
        for object in parsed.objects.iter().skip(1) {
            let meta = &object.metadata;
            if let Some((kind, wanted)) = &single {
                if meta.kind() != *kind || meta.parent() != Some(path[0].metadata.id()) {
                    continue;
                }
                folded.clear();
                append_key(&mut folded, meta.name());
                if &folded != wanted {
                    continue;
                }
            }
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

#[cfg(test)]
mod tests {
    use super::{K, rows};

    #[test]
    fn functional_option_location_accepts_exact_editor_paths_only() {
        for raw in [
            "Constant.Enabled",
            "Catalog.Settings.Attribute.Active",
            "InformationRegister.Settings.Resource.Active",
            "InformationRegister.Settings.Attribute.Active",
        ] {
            let candidates = rows(K::FunctionalOption, &[], Some(raw), false);
            assert_eq!(candidates.len(), 1, "{raw}");
            assert_eq!(candidates[0].index, None);
            assert!(rows(K::Document, &[], Some(raw), false).is_empty());
        }
        for raw in [
            "Catalog.Settings",
            "Catalog.Settings.TabularSection.Items.Attribute.Active",
            "InformationRegister.Settings.Dimension.Active",
            "Document.Order.Attribute.Active",
            "Constant.Enabled/Other",
            "Constant. Enabled",
            "Constant.123",
            "Constant..Enabled",
        ] {
            assert!(
                rows(K::FunctionalOption, &[], Some(raw), false).is_empty(),
                "{raw}"
            );
        }
    }
}
