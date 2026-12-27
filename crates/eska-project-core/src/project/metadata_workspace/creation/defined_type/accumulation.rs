//! Native 2.20 accumulation fields. A register's resource profile does not grant dimensions.

use std::collections::{BTreeMap, BTreeSet};

use quick_xml::{Reader, events::Event};
use roxmltree::Node;

use super::{
    DefinedTypeProfile, ProjectSession, ReferenceMember, TargetInput, accumulation_owner,
    has_borrowed_identity, one, plain_children, reference_descriptor, scalar,
};
use crate::project::{
    ProjectType,
    metadata_create::{
        CORE, CreationError, CreationIdentity, CreationKind, MD, RegisterCreationSchema, XS,
    },
    metadata_edit::{snapshot, snapshot_digest, types},
    metadata_model::MetadataKind,
    metadata_objects::xml::{XR, valid_uuid},
    metadata_parser::simple_text,
    metadata_rename::{same_name, validate_name},
    metadata_workspace::{
        ObjectSummary, WorkspaceError, creation::ProfileSources,
        object_structure::document_records_register,
    },
};

const XSI: &str = "http://www.w3.org/2001/XMLSchema-instance";
const APP: &str = "http://v8.1c.ru/8.2/managed-application/core";
pub(super) const DIMENSION_TARGETS: &[MetadataKind] = &[MetadataKind::Catalog, MetadataKind::Enum];

// The r1 writer reuses bindings visible at ChildObjects. Only the canonical
// Designer prefixes were verified, including in the three supporting files.
fn dimension_namespaces(root: Node<'_, '_>) -> bool {
    root.has_tag_name((MD, "MetaDataObject"))
        && ["cfg", "v8", "xs", "xsi", "xr"]
            .iter()
            .all(|prefix| root.lookup_namespace_uri(Some(prefix)).is_some())
        && root.descendants().filter(Node::is_element).all(|node| {
            node.namespaces().all(|ns| match ns.name() {
                None => ns.uri() == MD,
                Some("cfg") => ns.uri() == types::CFG,
                Some("v8") => ns.uri() == CORE,
                Some("xs") => ns.uri() == XS,
                Some("xsi") => ns.uri() == XSI,
                Some("xr") => ns.uri() == XR,
                Some("app") => ns.uri() == APP,
                _ => !matches!(ns.uri(), MD | types::CFG | CORE | XS | XSI | XR | APP),
            }) && node.attributes().all(|attr| match attr.name() {
                "nil" => {
                    attr.namespace() == Some(XSI)
                        && matches!(attr.value(), "true" | "1")
                        && !node.has_children()
                        && !node.has_attribute((XSI, "type"))
                }
                "type" => attr.namespace() == Some(XSI) && instance_type(node, attr.value()),
                _ => true,
            })
        })
}

fn instance_type(node: Node<'_, '_>, value: &str) -> bool {
    // Only values may carry a runtime type. A structural node cannot
    // masquerade as a scalar even with a correctly bound xsi prefix.
    if node.has_attribute("uuid")
        || matches!(
            node.tag_name().name(),
            "MetaDataObject" | "InternalInfo" | "Properties" | "ChildObjects" | "RegisterRecords"
        )
    {
        return false;
    }
    if node.has_tag_name((CORE, "Value"))
        && node
            .parent()
            .is_some_and(|parent| parent.has_tag_name((MD, "UsePurposes")))
    {
        return value == "app:ApplicationUsePurpose"
            && node.lookup_namespace_uri(Some("app")) == Some(APP);
    }
    let Some((prefix, local)) = value.split_once(':') else {
        return false;
    };
    let uri = node.lookup_namespace_uri(Some(prefix));
    match local {
        "MDObjectRef" => uri == Some(XR),
        "ApplicationUsePurpose" => uri == Some(APP),
        _ => {
            matches!(uri, Some(MD | types::CFG | CORE | XS | XR | APP))
                && local.split('.').all(|part| validate_name(part).is_ok())
        }
    }
}

pub(super) fn profile(
    item: Node<'_, '_>,
    name: &str,
    kind: CreationKind,
) -> Option<DefinedTypeProfile> {
    if !accumulation_owner(item, name) {
        return None;
    }
    match kind {
        CreationKind::Resource => Some(DefinedTypeProfile::AccumulationResource220),
        CreationKind::Dimension => {
            // Keep dimension admission bounded by its own native controls.
            const PROFILES: [(&str, &str); 4] = [
                ("Balance", "Automatic"),
                ("Balance", "Managed"),
                ("Turnovers", "Managed"),
                ("Turnovers", "Automatic"),
            ];
            let properties = one(item, MD, "Properties")?;
            let value = |key| one(properties, MD, key).and_then(scalar);
            let children = one(item, MD, "ChildObjects")?;
            let mut ids = BTreeSet::from([identity(item)?.to_ascii_lowercase()]);
            (PROFILES.contains(&(value("RegisterType")?, value("DataLockControlMode")?))
                && value("UseStandardCommands") == Some("true")
                && value("IncludeHelpInContents") == Some("false")
                && !has_borrowed_identity(item)
                && dimension_namespaces(item.document().root_element())
                && existing_fields(children, "Resource", &mut ids)
                && existing_fields(children, "Dimension", &mut ids))
            .then_some(DefinedTypeProfile::AccumulationDimension220)
        }
        _ => None,
    }
}

// The control appended to an existing key. Empty groups and bare declarations
// cannot supply an insertion peer in a populated register.
fn existing_fields(children: Node<'_, '_>, tag: &str, ids: &mut BTreeSet<String>) -> bool {
    let mut found = false;
    for field in children
        .children()
        .filter(|child| child.has_tag_name((MD, tag)))
    {
        let Some(properties) = one(field, MD, "Properties") else {
            return false;
        };
        if has_borrowed_identity(field)
            || !identity(field).is_some_and(|id| ids.insert(id.to_ascii_lowercase()))
            || has_borrowed_identity(properties)
            || one(properties, MD, "Name")
                .and_then(scalar)
                .is_none_or(|name| name.trim().is_empty())
            || !one(properties, MD, "Type").is_some_and(existing_type)
        {
            return false;
        }
        found = true;
    }
    found
}

fn existing_type(description: Node<'_, '_>) -> bool {
    if description.attributes().len() != 0 {
        return false;
    }
    let mut found = false;
    for node in description.children().filter(Node::is_element) {
        if node.tag_name().namespace() != Some(CORE) {
            return false;
        }
        match node.tag_name().name() {
            "Type" | "TypeSet" => {
                if !scalar(node).is_some_and(|text| type_member(node, text)) {
                    return false;
                }
                found = true;
            }
            "NumberQualifiers" | "StringQualifiers" | "DateQualifiers" | "BinaryDataQualifiers" => {
                if node
                    .children()
                    .filter(Node::is_element)
                    .any(|child| child.tag_name().namespace() != Some(CORE))
                {
                    return false;
                }
            }
            _ => return false,
        }
    }
    found
}

fn type_member(node: Node<'_, '_>, text: &str) -> bool {
    let Some((prefix, local)) = text.split_once(':') else {
        return false;
    };
    let Some(uri) = node.lookup_namespace_uri(Some(prefix)) else {
        return false;
    };
    let set = node.has_tag_name((CORE, "TypeSet"));
    if uri != types::CFG {
        return !set && types::PRIMITIVES.contains(&(uri, local));
    }
    if set
        && types::REFERENCE_TYPES
            .iter()
            .any(|&(family, _)| family == local)
    {
        return true;
    }
    local.split_once('.').is_some_and(|(family, name)| {
        validate_name(name).is_ok()
            && if set {
                matches!(family, "DefinedType" | "Characteristic")
            } else {
                types::REFERENCE_TYPES
                    .iter()
                    .any(|&(kind, _)| kind == family)
            }
    })
}

fn nonzero_uuid(value: &str) -> bool {
    valid_uuid(value) && value != "00000000-0000-0000-0000-000000000000"
}

fn identity<'a>(item: Node<'a, '_>) -> Option<&'a str> {
    item.attribute("uuid").filter(|id| nonzero_uuid(id))
}

// The native target was an unowned folder tree. Other hierarchies and
// subordinate catalogs occur in the survey but were not part of the migration.
pub(super) fn catalog(item: Node<'_, '_>, properties: Node<'_, '_>, name: &str) -> Option<()> {
    if scalar(one(properties, MD, "Hierarchical")?)? != "true"
        || scalar(one(properties, MD, "HierarchyType")?)? != "HierarchyFoldersAndItems"
        || !plain_children(one(properties, MD, "Owners")?, 0)
    {
        return None;
    }
    reference_ids(item, &format!("CatalogRef.{name}"))?;
    Some(())
}

pub(super) fn enumeration(item: Node<'_, '_>, name: &str) -> Option<()> {
    let ids = reference_ids(item, &format!("EnumRef.{name}"))?;
    let mut ids = BTreeSet::from(ids.map(str::to_ascii_lowercase));
    let mut names = BTreeSet::new();
    let children = one(item, MD, "ChildObjects")?;
    for value in item
        .descendants()
        .filter(|node| node.tag_name().name() == "EnumValue")
    {
        let properties = one(value, MD, "Properties")?;
        let name = scalar(one(properties, MD, "Name")?)?;
        if !value.has_tag_name((MD, "EnumValue"))
            || value.parent() != Some(children)
            || value.attributes().len() != 1
            || has_borrowed_identity(value)
            || has_borrowed_identity(properties)
            || validate_name(name).is_err()
            || !names.insert(name.to_lowercase())
            || !ids.insert(identity(value)?.to_ascii_lowercase())
        {
            return None;
        }
    }
    (!names.is_empty()).then_some(())
}

// A second declaration claiming either the name or the Ref category makes
// the type ambiguous. Other generated families (Manager, List) are independent.
fn reference_ids<'a>(item: Node<'a, '_>, expected: &str) -> Option<[&'a str; 3]> {
    let id = identity(item)?;
    if has_borrowed_identity(item) || !dimension_namespaces(item.document().root_element()) {
        return None;
    }
    let info = one(item, MD, "InternalInfo")?;
    let mut generated = item.descendants().filter(|node| {
        node.tag_name().name() == "GeneratedType"
            && (node.attribute("category") == Some("Ref")
                || node
                    .attribute("name")
                    .is_some_and(|name| same_name(name, expected)))
    });
    let reference = generated.next()?;
    if generated.next().is_some()
        || reference.parent() != Some(info)
        || !reference.has_tag_name((XR, "GeneratedType"))
        || reference.attribute("category") != Some("Ref")
        || reference.attribute("name") != Some(expected)
        || reference.attributes().len() != 2
        || reference.children().filter(Node::is_element).count() != 2
        || reference
            .children()
            .any(|child| child.is_text() && child.text().is_some_and(|s| !s.trim().is_empty()))
    {
        return None;
    }
    let ty = scalar(one(reference, XR, "TypeId")?)?;
    let value = scalar(one(reference, XR, "ValueId")?)?;
    (nonzero_uuid(ty)
        && nonzero_uuid(value)
        && !ty.eq_ignore_ascii_case(value)
        && !id.eq_ignore_ascii_case(ty)
        && !id.eq_ignore_ascii_case(value))
    .then_some([id, ty, value])
}

struct Context {
    sources: ProfileSources,
    targets: BTreeSet<ReferenceMember>,
}

// Only direct declarations participate. Duplicate spellings invalidate the
// whole case-insensitive group within its kind, never a namesake of another kind.
fn dimension_targets(children: Node<'_, '_>) -> BTreeSet<ReferenceMember> {
    let mut unique = BTreeMap::new();
    for node in children.children().filter(Node::is_element) {
        let Some(&kind) = DIMENSION_TARGETS
            .iter()
            .find(|kind| node.has_tag_name((MD, kind.designer_tag())))
        else {
            continue;
        };
        let Some(name) = scalar(node) else {
            // Keep the original first-text check even for malformed children.
            // The root parser also joins text separated by comments.
            if let Some(first) = node.text() {
                unique.insert((kind, first.trim().to_lowercase()), None);
            }
            if let Some(joined) = simple_text(node) {
                unique.insert((kind, joined.trim().to_lowercase()), None);
            }
            continue;
        };
        unique
            .entry((kind, name.trim().to_lowercase()))
            .and_modify(|entry| *entry = None)
            .or_insert_with(|| validate_name(name).is_ok().then_some(name));
    }
    unique
        .into_iter()
        .filter_map(|((kind, _), name)| Some((kind, name?.to_owned())))
        .collect()
}

impl ProjectSession {
    pub(in crate::project::metadata_workspace::creation) fn accumulation_schema(
        &mut self,
        object: &ObjectSummary,
        kinds: &[CreationKind],
        enumerate: bool,
        proposed: Option<&CreationIdentity>,
    ) -> Result<(RegisterCreationSchema, ProfileSources), CreationError> {
        if object.parent.is_some()
            || self.project().configuration().project_type() != ProjectType::Configuration
        {
            return Err(CreationError::UnsupportedOwner(object.kind));
        }
        let owner = &object.id;
        let (location, input) = self.editing_source(owner)?;
        let snapshot = snapshot(&input);
        if self
            .fingerprints
            .get(&location.path)
            .is_none_or(|hash| snapshot_digest(hash) != snapshot)
        {
            return Err(WorkspaceError::SourceChanged(location.path).into());
        }
        let document = reference_descriptor(&input, &location.path, owner)?;
        let root = document.root_element();
        let item = one(root, MD, "AccumulationRegister")
            .filter(|_| root.attribute("version") == Some("2.20"));
        let mut profiles: Vec<_> = kinds
            .iter()
            .map(|&kind| {
                (
                    kind,
                    item.and_then(|node| profile(node, &object.name, kind)),
                )
            })
            .collect();
        let dimension = profiles
            .iter()
            .any(|(kind, profile)| *kind == CreationKind::Dimension && profile.is_some())
            && self.exact_descriptor(&location.path);
        // A protected register cannot expose choices. Avoid looking for recorders
        // or loading target descriptors when the access policy already denies it.
        let supported = profiles.iter().any(|(_, profile)| profile.is_some());
        let writable = self.creation_access(owner, &location.path, supported)?;
        let context = if writable {
            self.accumulation_sources(&object.name, dimension, proposed)
                .transpose()?
        } else {
            None
        };
        if writable && context.is_none() {
            for (_, profile) in &mut profiles {
                *profile = None;
            }
        }
        let mut fields = self.register_fields(&profiles, writable, false);
        for field in &mut fields {
            let capabilities = &mut field.capabilities;
            capabilities.owner_kinds = vec![object.kind];
            capabilities.kinds = vec![field.kind];
            capabilities.date_fractions = &[];
            capabilities.string_fixed_supported = false;
            if field.kind == CreationKind::Dimension
                && let Some(context) = &context
            {
                // Explicit requests validate only the selected descriptor in
                // direct_creation_sources, using the bytes retained for apply.
                let valid = enumerate.then(|| {
                    self.resolve_reference_targets(
                        &context.targets,
                        DefinedTypeProfile::AccumulationDimension220,
                        TargetInput::checked,
                    )
                });
                field.references.retain(|reference| {
                    let member = (reference.kind, reference.name.clone());
                    valid.as_ref().map_or_else(
                        || context.targets.contains(&member),
                        |checked| checked.contains_key(&member),
                    )
                });
                field.writable &= !field.references.is_empty();
            }
        }
        let languages = self.creation_languages()?;
        self.verify_source(&self.source.root().id().clone())?;
        self.verify_source(owner)?;
        Ok((
            RegisterCreationSchema {
                owner: owner.clone(),
                snapshot,
                languages,
                fields,
            },
            context.map_or_default(|ctx| ctx.sources),
        ))
    }

    // Only the first live posting-enabled recorder is required. Its exact identity
    // and bytes travel with a dimension preview, even if another recorder exists.
    fn accumulation_sources(
        &self,
        name: &str,
        dimension: bool,
        proposed: Option<&CreationIdentity>,
    ) -> Option<Result<Context, CreationError>> {
        let path = self.source.descriptor();
        let input = self.source.read_xml(path).ok()??;
        let document = reference_descriptor(&input, path, self.source.root().id()).ok()?;
        let root = document.root_element();
        let config = one(root, MD, "Configuration")?;
        let properties = one(config, MD, "Properties")?;
        if root.attribute("version") != Some("2.20")
            || has_borrowed_identity(properties)
            || one(properties, MD, "DataLockControlMode").and_then(scalar) != Some("Managed")
            || one(properties, MD, "CompatibilityMode").and_then(scalar) != Some("Version8_3_27")
        {
            return None;
        }
        let children = one(config, MD, "ChildObjects")?;
        if !declared_once(children, "AccumulationRegister", name) {
            return None;
        }
        let mut dimension = dimension
            && identity(config).is_some()
            && !has_borrowed_identity(config)
            && dimension_namespaces(root)
            && self.exact_descriptor(path);
        let target = format!("AccumulationRegister.{name}");
        let (recorder, checked) = children
            .children()
            .filter(|node| node.has_tag_name((MD, "Document")))
            .filter_map(scalar)
            .find_map(|name| {
                let source = self.read_reference_target(MetadataKind::Document, name, None)?;
                if !may_record(&source.input, &target) {
                    return None;
                }
                let Ok(doc) = reference_descriptor(&source.input, &source.path, &source.id) else {
                    dimension = false;
                    return None;
                };
                let item = one(doc.root_element(), MD, "Document")?;
                let properties = one(item, MD, "Properties")?;
                let records = document_records_register(&doc, name, &target);
                let valid = records
                    && !has_borrowed_identity(properties)
                    && identity(item).is_some()
                    && declared_once(children, "Document", name);
                // Only a correctly qualified Deny makes this link irrelevant.
                // A shadowed Posting or RegisterRecords must not let a second
                // recorder hide the invalid first one.
                if dimension
                    && one(properties, MD, "Posting").and_then(scalar) != Some("Deny")
                    && properties.children().any(|list| {
                        list.has_tag_name("RegisterRecords")
                            && list
                                .children()
                                .any(|entry| entry.is_element() && entry.text() == Some(&target))
                    })
                {
                    dimension = valid
                        && !has_borrowed_identity(item)
                        && dimension_namespaces(doc.root_element())
                        && self.exact_descriptor(&source.path);
                }
                if !valid {
                    return None;
                }
                // Use the parsed dependencies that supplied the snapshots.
                // A collision must fail the plan, never select the next recorder.
                let checked = match proposed {
                    Some(id) if dimension => id
                        .validate(CreationKind::Dimension, &document)
                        .and_then(|()| id.validate(CreationKind::Dimension, &doc)),
                    _ => Ok(()),
                };
                Some(((source.id, (source.path, snapshot(&source.input))), checked))
            })?;
        let targets = if dimension {
            dimension_targets(children)
        } else {
            BTreeSet::new()
        };
        let sources = BTreeMap::from([
            (
                self.source.root().id().clone(),
                (path.to_owned(), snapshot(&input)),
            ),
            recorder,
        ]);
        Some(checked.map(|()| Context { sources, targets }))
    }

    fn exact_descriptor(&self, path: &std::path::Path) -> bool {
        self.source
            .checked_file(path)
            .ok()
            .flatten()
            .is_some_and(|real| real.strip_prefix(self.project().source()).ok() == Some(path))
    }
}

// Stream just the document header. A potential match is always rechecked by
// document_records_register using the parsed descriptor, including xsi:type.
fn may_record(input: &str, target: &str) -> bool {
    let mut reader = Reader::from_str(input);
    let mut records = false;
    loop {
        match reader.read_event() {
            Ok(Event::Start(tag)) if tag.local_name().as_ref() == "RegisterRecords" => {
                records = true;
            }
            Ok(Event::Text(value)) if records && value.as_ref() == target => return true,
            Ok(Event::GeneralRef(_) | Event::CData(_)) if records => return true,
            // A second list may name this register and make the first candidate ambiguous.
            Ok(Event::End(tag)) if tag.local_name().as_ref() == "RegisterRecords" => {
                records = false;
            }
            Ok(Event::Start(tag)) if tag.local_name().as_ref() == "ChildObjects" => return false,
            Ok(Event::Eof) | Err(_) => return false,
            _ => (),
        }
    }
}

fn declared_once(children: Node<'_, '_>, tag: &str, name: &str) -> bool {
    let mut declarations = children.children().filter(|node| {
        node.has_tag_name((MD, tag)) && node.text().is_some_and(|text| same_name(text, name))
    });
    declarations.next().and_then(scalar) == Some(name) && declarations.next().is_none()
}

#[cfg(test)]
mod enum_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::metadata_create::CreateType;

    #[test]
    fn accumulation_dimension_requires_a_supported_pair_and_its_own_guards() {
        let base = include_str!(
            "../../../../../../../tests/fixtures/accumulation-dimension/F_AccumBalance.xml"
        );
        let admits = |xml: &str, kind| {
            let doc = roxmltree::Document::parse(xml).unwrap();
            let item = one(doc.root_element(), MD, "AccumulationRegister").unwrap();
            profile(item, "F_AccumBalance", kind).is_some()
        };
        for register in ["Balance", "Turnovers", "BalanceAndTurnovers", ""] {
            for lock in ["Automatic", "Managed", "ManagedAndAutomatic", ""] {
                let xml = base
                    .replace(">Balance</", &format!(">{register}</"))
                    .replace(">Automatic</", &format!(">{lock}</"));
                let supported = matches!(register, "Balance" | "Turnovers")
                    && matches!(lock, "Managed" | "Automatic");
                assert_eq!(admits(&xml, CreationKind::Dimension), supported);
                assert_eq!(admits(&xml, CreationKind::Resource), supported);
                if !supported {
                    continue;
                }
                for (key, value) in [
                    ("RegisterType", register),
                    ("DataLockControlMode", lock),
                    ("EnableTotalsSplitting", "true"),
                    ("FullTextSearch", "DontUse"),
                    ("UseStandardCommands", "true"),
                    ("IncludeHelpInContents", "false"),
                ] {
                    let field = format!("<{key}>{value}</{key}>");
                    for replacement in [String::new(), field.repeat(2)] {
                        let changed = xml.replace(&field, &replacement);
                        assert!(
                            !admits(&changed, CreationKind::Dimension),
                            "{register}/{lock} {key}"
                        );
                    }
                }
                for (from, to) in [
                    (
                        "true</EnableTotalsSplitting>",
                        "false</EnableTotalsSplitting>",
                    ),
                    ("DontUse</FullTextSearch>", "Use</FullTextSearch>"),
                    ("true</UseStandardCommands>", "false</UseStandardCommands>"),
                    (
                        "false</IncludeHelpInContents>",
                        "true</IncludeHelpInContents>",
                    ),
                    ("cfg:CatalogRef.F_Buckets", "xs:CatalogRef.F_Buckets"),
                    ("xs:decimal", "cfg:decimal"),
                    ("<Name>ProbeKey</Name>", "<Name> </Name>"),
                    ("<Name>ProbeValue</Name>", "<Name/>"),
                    // UUID comparisons include peers and the owner, irrespective of case.
                    (
                        "fa40ab4f-da6d-5548-9b09-4c81a7991ef5",
                        "F9E9A089-E0BF-5AEA-9829-1B4392CBECC7",
                    ),
                    (
                        "f9e9a089-e0bf-5aea-9829-1b4392cbecc7",
                        "402b1ad0-b661-5ff9-9b49-372195fdad52",
                    ),
                    (
                        "fa40ab4f-da6d-5548-9b09-4c81a7991ef5",
                        "00000000-0000-0000-0000-000000000000",
                    ),
                ] {
                    assert!(!admits(&xml.replace(from, to), CreationKind::Dimension));
                }
                let no_commands =
                    xml.replace("true</UseStandardCommands>", "false</UseStandardCommands>");
                assert!(admits(&no_commands, CreationKind::Resource));
            }
        }
    }

    #[test]
    fn accumulation_dimension_resolves_every_member_where_it_is_declared() {
        let valid = |members: &str| {
            let body = format!(
                r#"<Type xmlns="{MD}" xmlns:v8="{CORE}" xmlns:xs="{XS}" xmlns:cfg="{}">{members}</Type>"#,
                types::CFG
            );
            existing_type(roxmltree::Document::parse(&body).unwrap().root_element())
        };
        assert!(valid(
            "<v8:Type>cfg:CatalogRef.Товары</v8:Type><v8:Type>xs:boolean</v8:Type>"
        ));
        assert!(valid("<v8:TypeSet>cfg:DefinedType.Amount</v8:TypeSet>"));
        for member in [
            "<v8:Type>cfg:CatalogRef.</v8:Type>",
            "<v8:Type>cfg:CatalogRef.Bad:Name</v8:Type>",
            "<v8:Type>cfg:decimal</v8:Type>",
            "<v8:Type>xs:CatalogRef.Key</v8:Type>",
            "<v8:Type>unknown:CatalogRef.Key</v8:Type>",
            "<v8:Type>xs:boolean</v8:Type><v8:Type xmlns:cfg='urn:foreign'>cfg:CatalogRef.Key</v8:Type>",
            "<v8:TypeSet xmlns:cfg='urn:foreign'>cfg:DefinedType.Amount</v8:TypeSet>",
            "<v8:Type xmlns:v8='urn:foreign'>cfg:CatalogRef.Key</v8:Type>",
            "<v8:NumberQualifiers/>",
        ] {
            assert!(!valid(member), "{member}");
        }
    }

    #[test]
    fn accumulation_dimension_only_accepts_one_direct_catalog_or_enum() {
        let dimension = DefinedTypeProfile::AccumulationDimension220;
        assert_eq!(
            dimension.direct_reference_kinds(),
            &[MetadataKind::Catalog, MetadataKind::Enum]
        );
        assert!(!dimension.has_named_types());
        for &kind in dimension.direct_reference_kinds() {
            assert_eq!(dimension.same_family_reference_limit(kind), None);
        }
        assert_eq!(
            DefinedTypeProfile::AccumulationResource220.direct_reference_kinds(),
            []
        );
        assert_eq!(
            DefinedTypeProfile::DirectRecorderDimension220.direct_reference_kinds(),
            &[MetadataKind::Catalog]
        );
        for value in [
            CreateType::Boolean {},
            CreateType::Number {
                digits: 15,
                fraction_digits: 2,
                non_negative: false,
            },
            CreateType::Uuid {},
            CreateType::ValueStorage {},
        ] {
            assert!(!dimension.supports_special_primitive(&value));
            assert!(!dimension.supports_register_primitive(&value));
        }
    }

    #[test]
    fn accumulation_dimension_needs_valid_peers_and_unambiguous_declarations() {
        let body = format!(
            r#"<ChildObjects xmlns="{MD}" xmlns:v8="{CORE}" xmlns:xs="{XS}">
          <Dimension uuid="fa40ab4f-da6d-5548-9b09-4c81a7991ef5">
          <Properties><Name>Key</Name><Type><v8:Type>xs:boolean</v8:Type></Type></Properties>
          </Dimension><Document>Write</Document><Document>write</Document></ChildObjects>"#
        );
        let doc = roxmltree::Document::parse(&body).unwrap();
        let children = doc.root_element();
        let mut ids = BTreeSet::new();
        assert!(existing_fields(children, "Dimension", &mut ids));
        assert!(!existing_fields(children, "Resource", &mut ids));
        assert!(!existing_fields(children, "Dimension", &mut ids));
        assert!(!declared_once(children, "Document", "Write"));
        let invalid = body.replace("<Type>", "<ObjectBelonging>Adopted</ObjectBelonging><Type>");
        let doc = roxmltree::Document::parse(&invalid).unwrap();
        assert!(!existing_fields(
            doc.root_element(),
            "Dimension",
            &mut BTreeSet::new()
        ));
    }
}
