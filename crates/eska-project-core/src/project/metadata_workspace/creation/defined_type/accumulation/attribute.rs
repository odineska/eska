//! Only complete native rows authorize a new accumulation attribute.

use super::{
    APP, CORE, CreationKind, DefinedTypeProfile, MD, MetadataKind, Node, XR, XSI,
    accumulation_owner, catalog, dimension_namespaces, identity, nonzero_uuid, one, plain_children,
    same_name, scalar, validate_name,
};
use crate::project::{
    metadata_create::accumulation_controls,
    metadata_rename::validate_standard_child_name,
    metadata_workspace::creation::defined_type::{
        decimal_qualifiers, exact_reference_family_members, is_xs_member,
    },
};
use std::collections::BTreeSet;

pub(super) struct Peers<'a> {
    pub ids: BTreeSet<String>,
    pub catalog: &'a str,
    pub prior: Prior<'a>,
}

#[derive(Clone, Copy)]
pub(super) enum Prior<'a> {
    None,
    State(&'a str),
    Date,
}

impl Prior<'_> {
    pub(super) const fn profile(self) -> DefinedTypeProfile {
        match self {
            Self::None | Self::State(_) => DefinedTypeProfile::AccumulationAttribute220,
            Self::Date => DefinedTypeProfile::AccumulationPriorDateAttribute220,
        }
    }

    pub(super) fn accepts_enum(self, name: &str) -> bool {
        match self {
            Self::None => true,
            Self::State(prior) => prior == name,
            Self::Date => false,
        }
    }
}

pub(super) fn peers<'a>(item: Node<'a, '_>, name: &str) -> Option<Peers<'a>> {
    if !accumulation_owner(item, name) {
        return None;
    }
    let properties = one(item, MD, "Properties")?;
    let value = |key| one(properties, MD, key).and_then(scalar);
    if value("UseStandardCommands") != Some("true")
        || value("IncludeHelpInContents") != Some("false")
    {
        return None;
    }
    let children = one(item, MD, "ChildObjects")?;
    let mut fields = children.children().filter(Node::is_element);
    let row = (value("RegisterType")?, value("DataLockControlMode")?);
    let mut names = Vec::new();
    let (_, amount) = peer(fields.next()?, CreationKind::Resource, &mut names)?;
    if !plain_children(amount, 2)
        || !is_xs_member(one(amount, CORE, "Type")?, "decimal")
        || !decimal_qualifiers(one(amount, CORE, "NumberQualifiers")?, "10", "0", &["Any"])
    {
        return None;
    }
    let prior = if row == ("Turnovers", "Automatic") && plain_children(children, 2) {
        Prior::None
    } else if plain_children(children, 3) {
        let (name, ty) = peer(fields.next()?, CreationKind::Attribute, &mut names)?;
        match (row, name) {
            (("Turnovers", "Automatic"), "PriorDate") if date_only(ty) => Prior::Date,
            (("Balance" | "Turnovers", "Managed"), "PriorState") => {
                Prior::State(reference(ty, MetadataKind::Enum)?)
            }
            _ => return None,
        }
    } else {
        return None;
    };
    let (_, key) = peer(fields.next()?, CreationKind::Dimension, &mut names)?;
    Some(Peers {
        ids: descriptor(item)?,
        catalog: reference(key, MetadataKind::Catalog)?,
        prior,
    })
}

fn date_only(ty: Node<'_, '_>) -> bool {
    let mut members = ty.children().filter(Node::is_element);
    plain_children(ty, 2)
        && members
            .next()
            .is_some_and(|node| is_xs_member(node, "dateTime"))
        && members.next().is_some_and(|node| {
            node.has_tag_name((CORE, "DateQualifiers"))
                && plain_children(node, 1)
                && one(node, CORE, "DateFractions").and_then(scalar) == Some("Date")
        })
}

fn reference<'a>(ty: Node<'a, '_>, kind: MetadataKind) -> Option<&'a str> {
    let members = exact_reference_family_members(ty, kind, &[1])?;
    let (_, name) = members.into_iter().next()?;
    validate_name(name).ok()?;
    Some(name)
}

fn peer<'a, 'i>(
    field: Node<'a, 'i>,
    kind: CreationKind,
    names: &mut Vec<&'a str>,
) -> Option<(&'a str, Node<'a, 'i>)> {
    let metadata = kind.metadata_kind();
    if !field.has_tag_name((MD, metadata.designer_tag()))
        || field.attributes().len() != 1
        || field.children().filter(Node::is_element).count() != 1
    {
        return None;
    }
    identity(field)?;
    let properties = one(field, MD, "Properties")?;
    let name = scalar(one(properties, MD, "Name")?)?;
    validate_name(name).ok()?;
    validate_standard_child_name("AccumulationRegister", metadata, name).ok()?;
    if names.iter().any(|other| same_name(other, name)) {
        return None;
    }
    names.push(name);
    if !plain_children(properties, 4 + accumulation_controls(kind).count()) {
        return None;
    }
    let mut members = properties.children().filter(Node::is_element);
    for tag in ["Name", "Synonym", "Comment", "Type"] {
        if !members.next()?.has_tag_name((MD, tag)) {
            return None;
        }
    }
    for (tag, expected) in accumulation_controls(kind) {
        let node = members.next()?;
        let valid = match expected {
            None => node.attributes().len() == 1 && node.attribute((XSI, "nil")) == Some("true"),
            Some("") => plain_children(node, 0),
            Some(value) => scalar(node) == Some(value),
        };
        if !valid || !node.has_tag_name((MD, tag)) {
            return None;
        }
    }
    Some((name, one(properties, MD, "Type")?))
}

// The catalog already used by ProbeKey is flat. It is a dependency, never
// a choice for the new attribute or a relaxation of the dimension profile.
pub(super) fn key_catalog(root: Node<'_, '_>, name: &str) -> Option<BTreeSet<String>> {
    let item = one(root, MD, "Catalog")?;
    let properties = one(item, MD, "Properties")?;
    if scalar(one(properties, MD, "Name")?)? != name {
        return None;
    }
    catalog(item, properties, name, false)?;
    descriptor(item)
}

// enumeration() has already checked ownership, generated reference and value IDs.
pub(in crate::project::metadata_workspace::creation::defined_type) fn enum_shape(
    item: Node<'_, '_>,
    reserved: &BTreeSet<String>,
) -> Option<()> {
    let values = one(item, MD, "ChildObjects")?;
    (plain_children(values, 2)
        && values
            .children()
            .filter(Node::is_element)
            .all(|child| child.has_tag_name((MD, "EnumValue")))
        && descriptor(item)?.is_disjoint(reserved))
    .then_some(())
}

// Checked IDs travel with the input snapshot, so comparing dependencies
// never requires reopening an XML file or scanning unrelated declarations.
pub(super) fn descriptor(item: Node<'_, '_>) -> Option<BTreeSet<String>> {
    let root = item.document().root_element();
    if root.attribute("version") != Some("2.20")
        || root.attributes().len() != 1
        || item.attributes().len() != 1
        || item.parent() != Some(root)
        || root.children().filter(Node::is_element).count() != 1
        || identity(item).is_none()
        || !dimension_namespaces(root)
    {
        return None;
    }
    let mut ids = BTreeSet::new();
    item.descendants()
        .filter(Node::is_element)
        .all(|node| {
            let tag = node.tag_name().name();
            if !valid_namespace(node)
                || matches!(
                    tag,
                    "ObjectBelonging" | "ExtendedConfigurationObject" | "Extension"
                )
                || node.has_attribute((XSI, "nil")) && !matches!(tag, "MinValue" | "MaxValue")
                || node.has_attribute((XSI, "type"))
                    && !matches!(
                        (
                            node.tag_name().namespace(),
                            tag,
                            node.attribute((XSI, "type"))
                        ),
                        (Some(XR), "Item", Some("xr:MDObjectRef"))
                            | (Some(CORE), "Value", Some("app:ApplicationUsePurpose"))
                    )
            {
                return false;
            }
            let id = match tag {
                "TypeId" | "ValueId" | "ObjectId" | "ClassId" => {
                    let Some(value) =
                        scalar(node).filter(|_| node.tag_name().namespace() == Some(XR))
                    else {
                        return false;
                    };
                    Some(value)
                }
                _ => node.attribute("uuid"),
            };
            id.is_none_or(|value| nonzero_uuid(value) && ids.insert(value.to_ascii_lowercase()))
        })
        .then_some(ids)
}

// A well-bound foreign prefix can still shadow a required MD property.
fn valid_namespace(node: Node<'_, '_>) -> bool {
    let ns = node.tag_name().namespace();
    match node.tag_name().name() {
        "Properties"
        | "Name"
        | "ChildObjects"
        | "InternalInfo"
        | "Posting"
        | "RegisterRecords"
        | "CompatibilityMode"
        | "DataLockControlMode"
        | "RegisterType"
        | "EnableTotalsSplitting"
        | "UseStandardCommands"
        | "IncludeHelpInContents"
        | "FullTextSearch"
        | "EnumValue"
        | "Hierarchical"
        | "HierarchyType"
        | "Owners" => ns == Some(MD),
        "GeneratedType" | "ContainedObject" => ns == Some(XR),
        _ => matches!(ns, Some(MD | XR | CORE | APP)),
    }
}

// document_records_register checks the selected register. Also reject a
// malformed or duplicate entry elsewhere in the same direct list.
pub(super) fn recorder(item: Node<'_, '_>) -> Option<BTreeSet<String>> {
    let properties = one(item, MD, "Properties")?;
    let list = one(properties, MD, "RegisterRecords")?;
    let mut links = BTreeSet::new();
    if list.attributes().len() != 0 {
        return None;
    }
    for entry in list.children() {
        if entry.is_text() && entry.text()?.trim().is_empty() {
            continue;
        }
        let value = entry.text()?;
        let (kind, name) = value.split_once('.')?;
        if !entry.has_tag_name((XR, "Item"))
            || entry.attributes().len() != 1
            || entry.attribute((XSI, "type")) != Some("xr:MDObjectRef")
            || !entry.children().all(|node| node.is_text())
            || validate_name(kind).is_err()
            || validate_name(name).is_err()
            || !links.insert(value.to_lowercase())
        {
            return None;
        }
    }
    descriptor(item)
}

// A split or padded declaration can otherwise alias a valid name in the
// parsed root while bypassing a comparison of direct text nodes.
pub(super) fn declarations(children: Node<'_, '_>) -> bool {
    children.children().filter(Node::is_element).all(|node| {
        let tag = node.tag_name().name();
        !matches!(
            tag,
            "AccumulationRegister" | "Document" | "Catalog" | "Enum"
        ) || (node.has_tag_name((MD, tag))
            && scalar(node).is_some_and(|name| validate_name(name).is_ok()))
    })
}

// With exactly two declarations, the root and these two reviewed files
// completely determine recorder membership. No unpinned scan can change it.
pub(super) fn second_name<'a>(children: Node<'a, '_>, first: &str) -> Option<&'a str> {
    let mut documents = children
        .children()
        .filter(|node| node.tag_name().name() == "Document");
    let a = documents.next()?;
    let b = documents.next()?;
    let name = scalar(b)?;
    (a.has_tag_name((MD, "Document"))
        && b.has_tag_name((MD, "Document"))
        && scalar(a)? == first
        && !same_name(first, name)
        && documents.next().is_none())
    .then_some(name)
}
