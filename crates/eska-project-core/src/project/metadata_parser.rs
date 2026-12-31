//! Bounded, per-descriptor Designer parsing into owned summaries and optional properties.

mod predefined;
mod root_children;
pub(crate) mod values;
pub(crate) use predefined::parse as parse_predefined;

use std::{
    collections::{BTreeSet, HashSet},
    ops::Range,
    path::PathBuf,
};

use roxmltree::{Document, Node, ParsingOptions};

use super::{
    designer_source::{DesignerSource, SourceError, SourceLocation},
    metadata_model::{LocalizedText, MetadataKind, MetadataObject, MetadataProperty, ObjectId},
};

pub(super) const MD_NAMESPACE: &str = "http://v8.1c.ru/8.3/MDClasses";
pub(super) const MAX_DESCRIPTOR_NODES: u32 = 1_000_000;
/// Maximum accepted size of a Designer XML descriptor, including in Git snapshots.
pub const MAX_DESCRIPTOR_BYTES: usize = 64 * 1024 * 1024;
const MAX_DEPTH: usize = 64;

/// Summaries suffice for tree/search; complete property values are opt-in.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Eq, PartialEq)]
pub enum PropertiesMode {
    Summary,
    All,
}

/// A property retains a byte address in the unchanged UTF-8 descriptor, including any BOM.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Eq, PartialEq)]
pub struct LocatedProperty {
    pub property: MetadataProperty,
    pub range: Range<usize>,
}

/// One inline or standalone object; children contain IDs in declaration order.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Eq, PartialEq)]
pub struct ParsedObject {
    pub metadata: MetadataObject,
    pub synonyms: Vec<LocalizedText>,
    pub range: Range<usize>,
    pub children: Vec<ObjectId>,
    /// None means not requested, rather than an object without properties.
    pub properties: Option<Vec<LocatedProperty>>,
}

/// A named child in another descriptor; resolving it never happens during parsing.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Eq, PartialEq)]
pub struct MetadataReference {
    pub id: ObjectId,
    pub owner: ObjectId,
    pub kind: MetadataKind,
    pub name: String,
    pub range: Range<usize>,
}

/// Recoverable unsupported fragments remain visible to consumers as diagnostics.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Eq, PartialEq)]
pub struct Diagnostic {
    pub range: Range<usize>,
    pub issue: ParseIssue,
}

/// Machine-facing parse failures, independent of presentation and locale.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Eq, PartialEq)]
pub enum ParseIssue {
    UnsupportedRoot,
    UnknownKind {
        namespace: Option<String>,
        name: String,
    },
    InvalidObject,
    DuplicateIdentity(ObjectId),
    UnsupportedValue,
}

/// No DOM, source buffer, payload or module content survives in this result.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Eq, PartialEq)]
pub struct ParsedDescriptor {
    pub version: Option<String>,
    pub objects: Vec<ParsedObject>,
    pub references: Vec<MetadataReference>,
    pub diagnostics: Vec<Diagnostic>,
    /// Identities accepted for browsing that cannot prove an exact Designer reference.
    /// Keep only exceptions, since a configuration can declare thousands of objects.
    pub(crate) noncanonical_ids: BTreeSet<ObjectId>,
    /// Namespace-resolved `FixedArray` evidence, keyed by owning property byte start and original row.
    /// Full descriptors only; no per-property storage or public wire change.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) choice_fixed_arrays: Vec<(usize, usize)>,
    /// Exact ownership evidence from both native Configuration locations.
    /// Only requested full root descriptors retain this private fact.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) configuration_is_own: Option<bool>,
}

impl ParsedDescriptor {
    /// Inline objects and tolerant browsing aliases cannot establish a root reference.
    pub(super) fn canonical_root(&self, id: &ObjectId) -> Option<&ParsedObject> {
        self.objects
            .first()
            .filter(|o| o.metadata.id() == id && !self.noncanonical_ids.contains(id))
    }
}

/// A failure is local to this descriptor, not a failed project-wide discovery.
#[derive(Debug)]
pub enum ParseError {
    TooLarge,
    TooDeep,
    Envelope(quick_xml::Error),
    Xml(roxmltree::Error),
    Invalid(Diagnostic),
}

/// File loading preserves both source and parse errors without guessing an object.
#[derive(Debug)]
pub enum LoadError {
    Source(SourceError),
    MissingDescriptor(ObjectId),
    Parse { path: PathBuf, source: ParseError },
    ObjectNotFound(ObjectId),
}

/// Resolve and read once when a caller also needs to inspect the original descriptor bytes.
pub(super) fn descriptor_source(
    source: &DesignerSource,
    id: &ObjectId,
) -> Result<(SourceLocation, String), LoadError> {
    let location = source
        .object_descriptor(id)
        .map_err(LoadError::Source)?
        .ok_or_else(|| LoadError::MissingDescriptor(id.clone()))?;
    let input = source
        .read_xml(&location.path)
        .map_err(LoadError::Source)?
        .ok_or_else(|| LoadError::MissingDescriptor(id.clone()))?;
    Ok((location, input))
}

/// Read exactly one owning descriptor, including inline ancestors, without opening children.
///
/// # Errors
/// Returns a missing/unsafe source, descriptor parse failure or absent requested identity.
pub fn load(
    source: &DesignerSource,
    id: &ObjectId,
    mode: PropertiesMode,
) -> Result<ParsedDescriptor, LoadError> {
    let (location, input) = descriptor_source(source, id)?;
    let descriptor_id = location
        .descriptor_id(id)
        .ok_or_else(|| LoadError::ObjectNotFound(id.clone()))?;
    let parsed = (if location
        .inline
        .first()
        .is_some_and(|item| item.kind == MetadataKind::PredefinedItem)
    {
        parse_predefined(&input, &descriptor_id, mode)
    } else {
        parse(&input, descriptor_id.parent(), mode)
    })
    .map_err(|source| LoadError::Parse {
        path: location.path,
        source,
    })?;
    if !parsed
        .objects
        .iter()
        .any(|object| object.metadata.id() == id)
    {
        return Err(LoadError::ObjectNotFound(id.clone()));
    }
    Ok(parsed)
}

/// Parse a single descriptor; parent is supplied only for a separate nested object's file.
///
/// Byte ranges refer to the exact input. Unknown children produce diagnostics; invalid roots
/// fail. Child references remain references even if their files are missing or malformed.
///
/// # Errors
/// Returns bounded-input failures, malformed XML, or an invalid root object.
pub fn parse(
    input: &str,
    parent: Option<ObjectId>,
    mode: PropertiesMode,
) -> Result<ParsedDescriptor, ParseError> {
    let document = parse_xml(input, MAX_DESCRIPTOR_NODES)?;
    parse_descriptor(&document, parent, mode)
}

/// Read a summary for the requested configuration collections. Other root references
/// are omitted. Inline objects and the full XML envelope still receive normal validation.
///
/// # Errors
/// Returns the same document and root validation failures as [`parse`].
pub fn configuration_collection_summary(
    input: &str,
    include: impl Fn(MetadataKind) -> bool,
) -> Result<ParsedDescriptor, ParseError> {
    let document = parse_xml(input, MAX_DESCRIPTOR_NODES)?;
    read_descriptor(&document, None, PropertiesMode::Summary, Some(&include))
}

pub(super) fn parse_xml(input: &str, nodes_limit: u32) -> Result<Document<'_>, ParseError> {
    check_envelope(input)?;
    parse_bounded_dom(input, nodes_limit)
}

fn parse_bounded_dom(input: &str, nodes_limit: u32) -> Result<Document<'_>, ParseError> {
    Document::parse_with_options(
        input,
        ParsingOptions {
            nodes_limit,
            ..Default::default()
        },
    )
    .map_err(ParseError::Xml)
}

pub(super) fn parse_descriptor(
    document: &Document<'_>,
    parent: Option<ObjectId>,
    mode: PropertiesMode,
) -> Result<ParsedDescriptor, ParseError> {
    read_descriptor(document, parent, mode, None)
}

fn read_descriptor(
    document: &Document<'_>,
    parent: Option<ObjectId>,
    mode: PropertiesMode,
    configuration_collections: Option<&dyn Fn(MetadataKind) -> bool>,
) -> Result<ParsedDescriptor, ParseError> {
    let root = document.root_element();
    let object = root_object(document)?;
    let mut parser = Parser {
        result: ParsedDescriptor {
            version: root.attribute("version").map(str::to_owned),
            objects: Vec::new(),
            references: Vec::new(),
            diagnostics: Vec::new(),
            noncanonical_ids: BTreeSet::new(),
            choice_fixed_arrays: Vec::new(),
            configuration_is_own: None,
        },
        identities: HashSet::new(),
        mode,
    };
    parser
        .object(object, parent, configuration_collections)
        .map_err(ParseError::Invalid)?;
    Ok(parser.result)
}

/// Resolve the canonical top-level identity without collecting summaries of all
/// descendants. Creation reference validation needs the same root checks as a
/// full descriptor parse, but does not consume child summaries or diagnostics.
pub(super) fn descriptor_identity(document: &Document<'_>) -> Result<ObjectId, ParseError> {
    let (metadata, _, _) =
        object_metadata(root_object(document)?, None).map_err(ParseError::Invalid)?;
    Ok(metadata.id().clone())
}

/// A verified root list needs only the canonical document/catalog and localized names.
/// Validate the entire XML, including the tail after Properties. Only a nested
/// Configuration could give a descendant the same unqualified ID as the root.
pub(super) fn reference_root_summary(
    input: &str,
    id: &ObjectId,
    kind: MetadataKind,
    scratch: &mut String,
) -> Result<ParsedObject, ParseError> {
    let mut children = root_children::Children::default();
    scan_envelope(input, |depth, offset, event| {
        children.observe(depth, offset, event);
    })?;
    if let Some(summary) = children.summary(input, id, kind, scratch) {
        return Ok(summary);
    }
    summarize_reference_root(&parse_bounded_dom(input, MAX_DESCRIPTOR_NODES)?, id, kind)
}

fn summarize_reference_root(
    document: &Document<'_>,
    id: &ObjectId,
    kind: MetadataKind,
) -> Result<ParsedObject, ParseError> {
    let node = root_object(document)?;
    let (metadata, properties, canonical) =
        object_metadata(node, None).map_err(ParseError::Invalid)?;
    let mut groups = node
        .children()
        .filter(|n| n.has_tag_name((MD_NAMESPACE, "ChildObjects")));
    let children = groups.next();
    if !canonical
        || !matches!(kind, MetadataKind::Document | MetadataKind::Catalog)
        || metadata.kind() != kind
        || metadata.id() != id
        || groups.next().is_some()
    {
        return Err(ParseError::Invalid(invalid(node)));
    }
    if children.is_some_and(|group| {
        group
            .descendants()
            .any(|n| n.has_tag_name((MD_NAMESPACE, "Configuration")))
    }) {
        let parsed = parse_descriptor(document, None, PropertiesMode::Summary)?;
        if parsed.canonical_root(id).is_none() {
            return Err(ParseError::Invalid(invalid(node)));
        }
    }
    Ok(ParsedObject {
        metadata,
        synonyms: object_synonyms(properties, &mut Vec::new()),
        range: node.range(),
        children: Vec::new(),
        properties: None,
    })
}

fn object_synonyms(
    properties: Node<'_, '_>,
    diagnostics: &mut Vec<Diagnostic>,
) -> Vec<LocalizedText> {
    let mut synonyms = Vec::new();
    for synonym in properties
        .children()
        .filter(|node| node.has_tag_name((MD_NAMESPACE, "Synonym")))
    {
        match values::localized(synonym) {
            Some(texts) => synonyms.extend(texts),
            None => diagnostics.push(Diagnostic {
                range: synonym.range(),
                issue: ParseIssue::UnsupportedValue,
            }),
        }
    }
    synonyms
}

fn root_object<'a, 'i>(document: &'a Document<'i>) -> Result<Node<'a, 'i>, ParseError> {
    let root = document.root_element();
    let mut children = root.children().filter(Node::is_element);
    children
        .next()
        .filter(|_| root.has_tag_name((MD_NAMESPACE, "MetaDataObject")))
        .filter(|_| children.next().is_none())
        .ok_or_else(|| {
            ParseError::Invalid(Diagnostic {
                range: root.range(),
                issue: ParseIssue::UnsupportedRoot,
            })
        })
}

fn object_metadata<'a, 'i>(
    node: Node<'a, 'i>,
    parent: Option<ObjectId>,
) -> Result<(MetadataObject, Node<'a, 'i>, bool), Diagnostic> {
    let kind = kind(node)?;
    let mut property_nodes = node
        .children()
        .filter(|node| node.has_tag_name((MD_NAMESPACE, "Properties")));
    let properties = property_nodes
        .next()
        .filter(|_| property_nodes.next().is_none())
        .ok_or_else(|| invalid(node))?;
    let mut names = properties
        .children()
        .filter(|node| node.has_tag_name((MD_NAMESPACE, "Name")));
    let name_node = names
        .next()
        .filter(|_| names.next().is_none())
        .ok_or_else(|| invalid(node))?;
    let name = simple_text(name_node).ok_or_else(|| invalid(node))?;
    let canonical = node.tag_name().name() == kind.designer_tag()
        && name_node.attributes().len() == 0
        && name == name.trim();
    let uuid = node
        .attribute("uuid")
        .filter(|uuid| !uuid.is_empty())
        .ok_or_else(|| invalid(node))?;
    let metadata = MetadataObject::new(kind, name.trim().to_owned(), uuid.to_owned(), parent)
        .map_err(|_| invalid(node))?;
    Ok((metadata, properties, canonical))
}

#[cfg(test)]
thread_local! {
    pub(super) static XML_ENVELOPE_CHECKS: std::cell::Cell<usize> =
        const { std::cell::Cell::new(0) };
}

/// Bound nesting before entering roxmltree's recursive tokenizer, including debug builds.
pub(super) fn check_envelope(input: &str) -> Result<(), ParseError> {
    scan_envelope(input, |_, _, _| {})
}

fn scan_envelope(
    input: &str,
    mut observe: impl FnMut(usize, usize, &quick_xml::events::Event<'_>),
) -> Result<(), ParseError> {
    use quick_xml::events::Event;
    #[cfg(test)]
    XML_ENVELOPE_CHECKS.set(XML_ENVELOPE_CHECKS.get() + 1);

    if input.len() > MAX_DESCRIPTOR_BYTES {
        return Err(ParseError::TooLarge);
    }
    let mut reader = quick_xml::Reader::from_str(input);
    let mut depth = 0_usize;
    loop {
        let event = reader.read_event().map_err(ParseError::Envelope)?;
        observe(depth, input.len() - reader.get_ref().len(), &event);
        match event {
            Event::Start(_) => {
                depth += 1;
                if depth > MAX_DEPTH {
                    return Err(ParseError::TooDeep);
                }
            }
            Event::Empty(_) if depth == MAX_DEPTH => return Err(ParseError::TooDeep),
            Event::End(_) => {
                depth = depth.saturating_sub(1);
            }
            Event::Eof => return Ok(()),
            _ => {}
        }
    }
}

struct Parser {
    result: ParsedDescriptor,
    identities: HashSet<ObjectId>,
    mode: PropertiesMode,
}

impl Parser {
    /// Extract the object's own data before walking only its `ChildObjects` elements.
    fn object(
        &mut self,
        node: Node<'_, '_>,
        parent: Option<ObjectId>,
        configuration_collections: Option<&dyn Fn(MetadataKind) -> bool>,
    ) -> Result<ObjectId, Diagnostic> {
        let (metadata, properties, canonical) = object_metadata(node, parent)?;
        let kind = metadata.kind();
        let id = metadata.id().clone();
        // A configuration child with inline properties is not a declaration
        // of a separate descriptor, even if a matching file exists on disk.
        if !canonical || (!self.result.objects.is_empty() && metadata.parent().is_none()) {
            self.result.noncanonical_ids.insert(id.clone());
        }
        if !self.identities.insert(id.clone()) {
            return Err(Diagnostic {
                range: node.range(),
                issue: ParseIssue::DuplicateIdentity(id),
            });
        }
        let synonyms = object_synonyms(properties, &mut self.result.diagnostics);
        if self.mode == PropertiesMode::All
            && self.result.objects.is_empty()
            && kind == MetadataKind::Configuration
        {
            let marker = |child: Node<'_, '_>| {
                let tag = child.tag_name();
                tag.namespace() == Some(MD_NAMESPACE)
                    && matches!(
                        tag.name(),
                        "ObjectBelonging" | "ExtendedConfigurationObject"
                    )
            };
            self.result.configuration_is_own =
                Some(!node.children().chain(properties.children()).any(marker));
        }
        let all = (self.mode == PropertiesMode::All).then(|| {
            properties
                .children()
                .filter(Node::is_element)
                .map(|node| {
                    if matches!(
                        kind,
                        MetadataKind::Attribute | MetadataKind::Dimension | MetadataKind::Resource
                    ) {
                        values::collect_choice_fixed_arrays(
                            node,
                            &mut self.result.choice_fixed_arrays,
                        );
                    }
                    LocatedProperty {
                        property: values::property(node, &mut self.result.diagnostics),
                        range: node.range(),
                    }
                })
                .collect()
        });
        let index = self.result.objects.len();
        self.result.objects.push(ParsedObject {
            metadata,
            synonyms,
            range: node.range(),
            children: Vec::new(),
            properties: all,
        });
        let mut groups = node
            .children()
            .filter(|node| node.has_tag_name((MD_NAMESPACE, "ChildObjects")))
            .peekable();
        let first = groups.next();
        if groups.peek().is_some() {
            self.result.noncanonical_ids.insert(id.clone());
        }
        for child in first
            .into_iter()
            .chain(groups)
            .flat_map(|node| node.children())
            .filter(Node::is_element)
        {
            // Configuration collections have historically unqualified top-level identities.
            let parent = (kind != MetadataKind::Configuration).then(|| id.clone());
            let result = if child.children().any(|node| node.is_element()) {
                self.object(child, parent, None)
            } else {
                if let Some(include) = configuration_collections
                    && kind == MetadataKind::Configuration
                    && let Ok(reference_kind) = self::kind(child)
                    && !include(reference_kind)
                {
                    continue;
                }
                self.reference(child, &id, parent.as_ref())
            };
            match result {
                Ok(child_id) => self.result.objects[index].children.push(child_id),
                Err(diagnostic) => {
                    if let ParseIssue::DuplicateIdentity(id) = &diagnostic.issue {
                        self.result.noncanonical_ids.insert(id.clone());
                    }
                    self.result.diagnostics.push(diagnostic);
                }
            }
        }
        Ok(id)
    }

    /// Keep unresolved references and their owner without inventing UUIDs for parsed objects.
    fn reference(
        &mut self,
        node: Node<'_, '_>,
        owner: &ObjectId,
        parent: Option<&ObjectId>,
    ) -> Result<ObjectId, Diagnostic> {
        let kind = kind(node)?;
        let text = simple_text(node)
            .filter(|name| !name.trim().is_empty())
            .ok_or_else(|| invalid(node))?;
        let name = text.trim();
        let id = ObjectId::from_parts(parent, kind.as_str(), name);
        if !self.identities.insert(id.clone()) {
            return Err(Diagnostic {
                range: node.range(),
                issue: ParseIssue::DuplicateIdentity(id),
            });
        }
        if node.tag_name().name() != kind.designer_tag()
            || node.attributes().len() != 0
            || text != name
            || (parent.is_none() && self.result.objects[0].metadata.id() != owner)
        {
            self.result.noncanonical_ids.insert(id.clone());
        }
        self.result.references.push(MetadataReference {
            id: id.clone(),
            owner: owner.clone(),
            kind,
            name: if text.len() == name.len() {
                text
            } else {
                name.to_owned()
            },
            range: node.range(),
        });
        Ok(id)
    }
}

/// Resolve by namespace URI, never by an XML prefix or foreign lookalike tag.
fn kind(node: Node<'_, '_>) -> Result<MetadataKind, Diagnostic> {
    let tag = node.tag_name();
    (tag.namespace() == Some(MD_NAMESPACE))
        .then(|| MetadataKind::from_xml_tag(tag.name()).ok())
        .flatten()
        .ok_or_else(|| Diagnostic {
            range: node.range(),
            issue: ParseIssue::UnknownKind {
                namespace: tag.namespace().map(str::to_owned),
                name: tag.name().to_owned(),
            },
        })
}

/// Preserve all decoded text segments, including text separated by comments or CDATA.
pub(crate) fn simple_text(node: Node<'_, '_>) -> Option<String> {
    (!node.children().any(|node| node.is_element())).then(|| {
        node.children()
            .filter(Node::is_text)
            .filter_map(|node| node.text())
            .collect()
    })
}

/// Construct a local structural failure at the offending metadata element.
fn invalid(node: Node<'_, '_>) -> Diagnostic {
    Diagnostic {
        range: node.range(),
        issue: ParseIssue::InvalidObject,
    }
}

#[cfg(test)]
mod tests;
