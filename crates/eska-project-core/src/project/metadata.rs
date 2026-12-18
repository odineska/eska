//! Designer XML paths and metadata documents projected into logical 1C object identifiers.

use std::collections::{BTreeMap, BTreeSet};

use bstr::{BStr, ByteSlice};

use super::ProjectType;

const MD_NAMESPACE: &str = "http://v8.1c.ru/8.3/MDClasses";

/// One logical path part. `kind` is stable and localized only by the CLI layer.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct MetadataPart {
    pub kind: &'static str,
    pub name: Option<String>,
}

/// A Configurator-style identifier grouped by its top-level metadata type.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct MetadataPath {
    pub group: &'static str,
    pub parts: Vec<MetadataPart>,
}

impl MetadataPath {
    /// Append a nested metadata child to an existing owner path.
    #[must_use]
    pub fn with_suffix(&self, suffix: &[MetadataPart]) -> Self {
        let mut parts = self.parts.clone();
        parts.extend_from_slice(suffix);
        Self {
            group: self.group,
            parts,
        }
    }
}

/// One physical source and its logical metadata path.
#[derive(Debug, PartialEq, Eq)]
pub struct MetadataSourcePath<'a> {
    pub logical: MetadataPath,
    pub artifact: Option<SourceArtifact<'a>>,
}

/// Additional caption for a file that shares its logical path with other sources.
#[derive(Debug, PartialEq, Eq)]
pub struct SourceArtifact<'a> {
    pub kind: &'static str,
    pub name: Option<&'a str>,
}

/// Resolve a project-relative Designer XML path when its ownership is unambiguous.
#[must_use]
pub fn from_path(project_type: ProjectType, path: &BStr) -> Option<MetadataPath> {
    from_source_path(project_type, path, None).map(|source| source.logical)
}

/// Resolve the caption of a Designer XML source without opening its descriptor or payload.
/// A direct external export has no owner directory, so its root name comes from the caller.
#[must_use]
pub fn from_source_path<'a>(
    project_type: ProjectType,
    path: &'a BStr,
    external_root: Option<&str>,
) -> Option<MetadataSourcePath<'a>> {
    let path = path.to_str().ok()?;
    let (first, rest) = split_component(path);
    if first == "Configuration.xml" {
        return Some(descriptor_path(root_path("configuration", None)));
    }
    let external_kind = match project_type {
        ProjectType::Processing => Some("data-processor"),
        ProjectType::Report => Some("report"),
        ProjectType::Configuration | ProjectType::Extension => None,
    };
    if let (Some(kind), Some(root)) = (external_kind, external_root)
        && rest.is_some()
        && matches!(first, "Ext" | "Forms" | "Templates" | "Commands")
    {
        // A wrapped export can use a root name that is also a collection directory.
        if first == root
            && let Some(wrapped) = object_path(kind, path)
        {
            return Some(wrapped);
        }
        return nested_path(root_path(kind, Some(root)), Some(path));
    }
    if first == "Ext" {
        return root_extension_path(project_type, rest);
    }
    if let Some(rest) = rest
        && let Some(kind) = top_level_kind(first)
    {
        return object_path(kind, rest);
    }
    object_path(external_kind?, path)
}

/// Tell whether a path is the main XML descriptor whose children can be compared semantically.
#[must_use]
pub fn is_main_descriptor(project_type: ProjectType, path: &BStr) -> bool {
    let Ok(path) = path.to_str() else {
        return false;
    };
    let components: Vec<_> = path.split('/').collect();
    match components.as_slice() {
        ["Configuration.xml"] => true,
        [folder, file] => top_level_kind(folder).is_some() && has_extension(file, "xml"),
        [file] => {
            matches!(project_type, ProjectType::Processing | ProjectType::Report)
                && has_extension(file, "xml")
        }
        _ => false,
    }
}

/// Tell whether a path is a metadata descriptor represented as a logical object.
#[must_use]
pub fn is_object_descriptor(project_type: ProjectType, path: &BStr) -> bool {
    let Ok(path) = path.to_str() else {
        return false;
    };
    let components: Vec<_> = path.split('/').collect();
    match project_type {
        ProjectType::Configuration | ProjectType::Extension => match components.as_slice() {
            ["Configuration.xml"] => true,
            [collection, file]
                if top_level_kind(collection).is_some() && has_extension(file, "xml") =>
            {
                true
            }
            [
                "ExternalDataSources",
                _owner,
                "Cubes",
                _cube,
                "DimensionTables",
                file,
            ] if has_extension(file, "xml") => true,
            [
                "ExternalDataSources",
                _owner,
                "Cubes",
                _cube,
                "DimensionTables",
                _table,
                nested @ ..,
            ] => is_nested_descriptor(nested),
            ["ExternalDataSources", _owner, "Tables" | "Cubes", file]
                if has_extension(file, "xml") =>
            {
                true
            }
            [
                "ExternalDataSources",
                _owner,
                "Tables" | "Cubes",
                _table,
                nested @ ..,
            ] => is_nested_descriptor(nested),
            [collection, _owner, nested @ ..] if top_level_kind(collection).is_some() => {
                is_nested_descriptor(nested)
            }
            _ => false,
        },
        ProjectType::Processing | ProjectType::Report => match components.as_slice() {
            [file] if has_extension(file, "xml") => true,
            ["Forms" | "Templates" | "Commands", file] if has_extension(file, "xml") => true,
            [_owner, nested @ ..] => is_nested_descriptor(nested),
            _ => false,
        },
    }
}

/// Recognize a descriptor below a named nested metadata collection.
fn is_nested_descriptor(components: &[&str]) -> bool {
    match components {
        [
            "Forms" | "Templates" | "Commands" | "Subsystems" | "Recalculations",
            file,
        ] => has_extension(file, "xml"),
        ["Subsystems", _owner, nested @ ..] => is_nested_descriptor(nested),
        _ => false,
    }
}

/// Compare metadata child objects in two UTF-8 Designer XML descriptor snapshots.
#[must_use]
pub fn changed_children(before: &[u8], after: &[u8]) -> Option<Vec<Vec<MetadataPart>>> {
    let before = parse_children(before)?;
    let after = parse_children(after)?;
    let mut keys: BTreeSet<_> = before.children.keys().cloned().collect();
    keys.extend(after.children.keys().cloned());
    let mut changed = Vec::new();
    if before.properties != after.properties {
        changed.push(Vec::new());
    }
    changed.extend(
        keys.into_iter()
            .filter(|key| before.children.get(key) != after.children.get(key)),
    );
    Some(changed)
}

/// Resolve descriptor edits that only register or unregister named child objects.
#[must_use]
pub fn changed_child_references(before: &[u8], after: &[u8]) -> Option<Vec<(MetadataPart, bool)>> {
    let (old_signature, old) = reference_snapshot(before)?;
    let (new_signature, new) = reference_snapshot(after)?;
    if old_signature != new_signature {
        return None;
    }
    let old_set: BTreeSet<_> = old.iter().map(|(part, _)| part.clone()).collect();
    let new_set: BTreeSet<_> = new.iter().map(|(part, _)| part.clone()).collect();
    if old_set.len() != old.len()
        || new_set.len() != new.len()
        || !old
            .iter()
            .filter(|(child, _)| new_set.contains(child))
            .eq(new.iter().filter(|(child, _)| old_set.contains(child)))
    {
        return None;
    }
    Some(
        old_set
            .difference(&new_set)
            .cloned()
            .map(|child| (child, false))
            .chain(
                new_set
                    .difference(&old_set)
                    .cloned()
                    .map(|child| (child, true)),
            )
            .collect(),
    )
}

type ReferenceSnapshot = (String, Vec<(MetadataPart, usize)>);

/// Preserve non-reference XML and declaration order across retained references.
fn reference_snapshot(bytes: &[u8]) -> Option<ReferenceSnapshot> {
    let xml = std::str::from_utf8(bytes)
        .ok()?
        .trim_start_matches('\u{feff}');
    let document = roxmltree::Document::parse(xml).ok()?;
    let root = document.root_element();
    if !root.has_tag_name((MD_NAMESPACE, "MetaDataObject")) {
        return None;
    }
    let mut objects = root.children().filter(roxmltree::Node::is_element);
    let owner = objects.next()?;
    if objects.next().is_some() || owner.tag_name().namespace() != Some(MD_NAMESPACE) {
        return None;
    }
    let mut containers = owner
        .children()
        .filter(|node| node.has_tag_name((MD_NAMESPACE, "ChildObjects")));
    let children = containers.next();
    if containers.next().is_some() || children.is_some_and(|node| node.attributes().len() != 0) {
        return None;
    }
    let mut signature = String::new();
    fingerprint_without(root, &mut signature, children);
    let mut references = Vec::new();
    if let Some(children) = children {
        let mut inline_objects = 0;
        for child in children.children() {
            if let Some(kind) = reference_kind(child, owner.tag_name().name()) {
                let name = child.text()?;
                if child.attributes().len() != 0
                    || child.children().count() != 1
                    || name.is_empty()
                    || name.trim() != name
                    || name.contains(['/', '\\', ':'])
                {
                    return None;
                }
                references.push((
                    MetadataPart {
                        kind,
                        name: Some(name.to_owned()),
                    },
                    inline_objects,
                ));
            } else {
                inline_objects += usize::from(child.is_element());
                fingerprint_into(child, &mut signature);
            }
        }
    }
    Some((signature, references))
}

fn reference_kind(child: roxmltree::Node<'_, '_>, owner: &str) -> Option<&'static str> {
    if child.tag_name().namespace() != Some(MD_NAMESPACE) {
        return None;
    }
    match (owner, child.tag_name().name()) {
        ("Catalog" | "Document" | "DataProcessor" | "Report", "Form") => Some("form"),
        ("Catalog" | "Document" | "DataProcessor" | "Report", "Template") => Some("template"),
        ("Catalog" | "Document" | "DataProcessor" | "Report", "Command") => Some("command"),
        ("Subsystem", "Subsystem") => Some("subsystem"),
        _ => None,
    }
}

/// Build the logical root for a top-level metadata object or an external object export.
fn object_path<'a>(kind: &'static str, path: &'a str) -> Option<MetadataSourcePath<'a>> {
    let (file, rest) = split_component(path);
    let object = file.strip_suffix(".xml").unwrap_or(file);
    if object.is_empty() {
        return None;
    }
    let base = root_path(kind, Some(object));
    if rest.is_none() && has_extension(file, "xml") {
        return Some(descriptor_path(base));
    }
    nested_path(base, rest)
}

/// Resolve configuration-level modules and artifacts below `Ext`.
fn root_extension_path(
    project_type: ProjectType,
    rest: Option<&str>,
) -> Option<MetadataSourcePath<'_>> {
    let kind = match project_type {
        ProjectType::Configuration | ProjectType::Extension => "configuration",
        ProjectType::Processing | ProjectType::Report => return None,
    };
    nested_path(root_path(kind, None), rest)
}

/// Construct the first Configurator-style segment.
fn root_path(kind: &'static str, name: Option<&str>) -> MetadataPath {
    MetadataPath {
        group: kind,
        parts: vec![MetadataPart {
            kind,
            name: name.map(str::to_owned),
        }],
    }
}

fn split_component(path: &str) -> (&str, Option<&str>) {
    match path.split_once('/') {
        Some((first, rest)) => (first, Some(rest)),
        None => (path, None),
    }
}

const fn descriptor_path(logical: MetadataPath) -> MetadataSourcePath<'static> {
    MetadataSourcePath {
        logical,
        artifact: Some(SourceArtifact {
            kind: "properties",
            name: None,
        }),
    }
}

/// Resolve nested metadata collections and Designer-owned artifact files.
fn nested_path(mut base: MetadataPath, tail: Option<&str>) -> Option<MetadataSourcePath<'_>> {
    let Some(tail) = tail.filter(|tail| *tail != "Ext") else {
        return Some(MetadataSourcePath {
            logical: base,
            artifact: None,
        });
    };
    let tail = tail.strip_prefix("Ext/").unwrap_or(tail);
    let (first, rest) = split_component(tail);
    if let Some(rest) = rest
        && let Some(kind) = nested_collection_kind(base.parts.last()?.kind, first)
    {
        let (item, rest) = split_component(rest);
        base.parts.push(MetadataPart {
            kind,
            name: Some(item.strip_suffix(".xml").unwrap_or(item).to_owned()),
        });
        if has_extension(item, "xml") {
            return rest.is_none().then(|| descriptor_path(base));
        }
        return nested_path(base, rest);
    }
    if rest.is_none()
        && let Some(module) = module_kind(first)
    {
        let artifact = if module_belongs_to_owner(&base, module) {
            Some(SourceArtifact {
                kind: module,
                name: None,
            })
        } else {
            base.parts.push(MetadataPart {
                kind: module,
                name: None,
            });
            None
        };
        return Some(MetadataSourcePath {
            logical: base,
            artifact,
        });
    }
    owner_artifact(base, first, rest)
}

/// Resolve a nested collection to the Configurator node it introduces.
fn nested_collection_kind(owner: &str, collection: &str) -> Option<&'static str> {
    Some(match collection {
        "Forms" => "form",
        "Templates" => "template",
        "Commands" => "command",
        "Subsystems" if owner == "subsystem" => "subsystem",
        "Recalculations" if owner == "calculation-register" => "recalculation",
        "Tables" if owner == "external-data-source" => "external-data-table",
        "Cubes" if owner == "external-data-source" => "external-data-cube",
        "DimensionTables" if owner == "external-data-cube" => "external-dimension-table",
        _ => return None,
    })
}

/// Compare a filename extension without imposing platform case sensitivity.
fn has_extension(file: &str, expected: &str) -> bool {
    std::path::Path::new(file)
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case(expected))
}

/// Translate a standard Designer XML module filename into a logical child kind.
fn module_kind(file: &str) -> Option<&'static str> {
    let stem = file
        .strip_suffix(".bsl")
        .or_else(|| file.strip_suffix(".bin"))?;
    Some(match stem {
        "Module" => "module",
        "ObjectModule" => "object-module",
        "ManagerModule" => "manager-module",
        "RecordSetModule" => "record-set-module",
        "ValueManagerModule" => "value-manager-module",
        "ManagedApplicationModule" => "managed-application-module",
        "OrdinaryApplicationModule" => "ordinary-application-module",
        "SessionModule" => "session-module",
        "ExternalConnectionModule" => "external-connection-module",
        _ => return None,
    })
}

/// Tell whether a module file is implementation of the owner rather than a child node.
fn module_belongs_to_owner(path: &MetadataPath, module: &str) -> bool {
    (path.group == "common-module" || is_form_owner(path)) && module == "module"
}

/// Resolve files that share the owner's identity in logical diffs.
fn owner_artifact<'a>(
    logical: MetadataPath,
    file: &'a str,
    rest: Option<&'a str>,
) -> Option<MetadataSourcePath<'a>> {
    let (kind, name) = match (file, rest) {
        ("Form.xml" | "Form.bin", None) if is_form_owner(&logical) => {
            return Some(MetadataSourcePath {
                logical,
                artifact: None,
            });
        }
        (file, None) if is_template_owner(&logical) && file.starts_with("Template.") => {
            return Some(MetadataSourcePath {
                logical,
                artifact: None,
            });
        }
        ("Form", Some("Module.bsl" | "Module.bin")) if is_form_owner(&logical) => ("module", None),
        ("Form", rest) if is_form_owner(&logical) => ("resource", rest),
        ("Template", rest) if is_template_owner(&logical) => ("resource", rest),
        ("CommandModule.bsl", None) if is_command_owner(&logical) => ("command-module", None),
        ("Help.xml", None) => ("help", None),
        ("Help", rest) => ("help", rest),
        ("Picture.xml", None) if logical.group == "common-picture" => ("picture", None),
        ("Picture", rest) if logical.group == "common-picture" => ("picture", rest),
        ("Package.bin", None) if logical.group == "xdto-package" => ("package", None),
        (file, None) if logical.group == "ws-reference" && has_extension(file, "xsd") => {
            ("schema", Some(file))
        }
        ("Rights.xml", None) => ("rights", None),
        ("Schedule.xml", None) => ("schedule", None),
        ("Predefined.xml", None) => ("predefined-data", None),
        ("CommandInterface.xml", None) => ("command-interface", None),
        ("Content.xml", None) => ("content", None),
        ("Flowchart.xml", None) => ("flowchart", None),
        ("MainSectionPicture.xml", None) if logical.group == "configuration" => {
            ("main-section-picture", None)
        }
        ("MainSectionPicture", rest) if logical.group == "configuration" => {
            ("main-section-picture", rest)
        }
        ("Splash.xml", None) if logical.group == "configuration" => ("splash", None),
        ("Splash", rest) if logical.group == "configuration" => ("splash", rest),
        ("ParentConfigurations.bin", None) if logical.group == "configuration" => {
            ("parent-configurations", None)
        }
        ("ParentConfigurations", rest) if logical.group == "configuration" => {
            ("parent-configurations", rest)
        }
        ("MobileClientSignature.bin", None) if logical.group == "configuration" => {
            ("mobile-client-signature", None)
        }
        (file, None) if has_extension(file, "xml") => ("source-file", Some(file)),
        _ => return None,
    };
    Some(MetadataSourcePath {
        logical,
        artifact: Some(SourceArtifact { kind, name }),
    })
}

/// Forms own their module and embedded item resources in the Configurator tree.
fn is_form_owner(path: &MetadataPath) -> bool {
    path.group == "common-form" || path.parts.last().is_some_and(|part| part.kind == "form")
}

/// Template payload files belong to the named template node.
fn is_template_owner(path: &MetadataPath) -> bool {
    path.group == "common-template"
        || path
            .parts
            .last()
            .is_some_and(|part| part.kind == "template")
}

/// Command modules are implementation of the named command node.
fn is_command_owner(path: &MetadataPath) -> bool {
    path.group == "common-command" || path.parts.last().is_some_and(|part| part.kind == "command")
}

/// Map Designer XML top-level collection folders to stable metadata kind identifiers.
fn top_level_kind(folder: &str) -> Option<&'static str> {
    super::metadata_model::MetadataKind::from_collection_folder(folder)
        .map(super::metadata_model::MetadataKind::as_str)
}

struct ParsedMetadata {
    properties: String,
    children: BTreeMap<Vec<MetadataPart>, String>,
}

/// Parse only logical identities and normalized properties from one metadata descriptor.
fn parse_children(content: &[u8]) -> Option<ParsedMetadata> {
    let content = std::str::from_utf8(content)
        .ok()?
        .trim_start_matches('\u{feff}');
    let document = roxmltree::Document::parse(content).ok()?;
    let object = document
        .root_element()
        .children()
        .find(|node| node.is_element() && node.tag_name().namespace() == Some(MD_NAMESPACE))?;
    let properties = object
        .children()
        .find(|node| node.has_tag_name((MD_NAMESPACE, "Properties")))
        .map_or_else(String::new, fingerprint);
    let mut children = BTreeMap::new();
    collect_children(object, &mut Vec::new(), &mut children);
    Some(ParsedMetadata {
        properties,
        children,
    })
}

/// Recursively collect named children while preserving their owner hierarchy.
fn collect_children(
    owner: roxmltree::Node<'_, '_>,
    prefix: &mut Vec<MetadataPart>,
    children: &mut BTreeMap<Vec<MetadataPart>, String>,
) {
    let Some(container) = owner
        .children()
        .find(|node| node.has_tag_name((MD_NAMESPACE, "ChildObjects")))
    else {
        return;
    };
    for child in container.children().filter(roxmltree::Node::is_element) {
        let Some(kind) = child_kind(child.tag_name().name()) else {
            continue;
        };
        let Some(properties) = child
            .children()
            .find(|node| node.has_tag_name((MD_NAMESPACE, "Properties")))
        else {
            continue;
        };
        let Some(name) = properties
            .children()
            .find(|node| node.has_tag_name((MD_NAMESPACE, "Name")))
            .and_then(|node| node.text())
        else {
            continue;
        };
        prefix.push(MetadataPart {
            kind,
            name: Some(name.to_owned()),
        });
        children.insert(prefix.clone(), fingerprint(properties));
        collect_children(child, prefix, children);
        prefix.pop();
    }
}

/// Map metadata child XML tags to stable logical segment identifiers.
fn child_kind(tag: &str) -> Option<&'static str> {
    Some(match tag {
        "Attribute" => "attribute",
        "TabularSection" => "tabular-section",
        "Dimension" => "dimension",
        "Resource" => "resource",
        "Requisite" => "requisite",
        "EnumValue" => "enum-value",
        "AccountingFlag" => "accounting-flag",
        "ExtDimensionAccountingFlag" => "ext-dimension-accounting-flag",
        "Recalculation" => "recalculation",
        "Field" => "external-data-field",
        "Function" => "external-data-function",
        "Column" => "column",
        _ => return None,
    })
}

/// Map a Designer XML object tag to its stable machine-facing metadata type.
pub fn kind_from_tag(tag: &str) -> Option<&'static str> {
    super::metadata_model::MetadataKind::from_xml_tag(tag)
        .ok()
        .map(super::metadata_model::MetadataKind::as_str)
}

/// Normalize an XML subtree structurally so formatting-only changes are ignored.
fn fingerprint(node: roxmltree::Node<'_, '_>) -> String {
    let mut value = String::new();
    fingerprint_into(node, &mut value);
    value
}

/// Append one normalized XML subtree to a deterministic string.
fn fingerprint_into(node: roxmltree::Node<'_, '_>, output: &mut String) {
    fingerprint_without(node, output, None);
}

fn fingerprint_without<'a, 'input>(
    node: roxmltree::Node<'a, 'input>,
    output: &mut String,
    omitted: Option<roxmltree::Node<'a, 'input>>,
) {
    use std::fmt::Write as _;
    if Some(node) == omitted {
        return;
    }

    if node.is_element() {
        write!(
            output,
            "<{}:{}",
            node.tag_name().namespace().unwrap_or_default(),
            node.tag_name().name()
        )
        .expect("writing to String cannot fail");
        let mut attributes: Vec<_> = node.attributes().collect();
        attributes.sort_by_key(|attribute| (attribute.namespace(), attribute.name()));
        for attribute in attributes {
            write!(
                output,
                " {}:{}={:?}",
                attribute.namespace().unwrap_or_default(),
                attribute.name(),
                attribute.value()
            )
            .expect("writing to String cannot fail");
        }
        output.push('>');
        for child in node.children() {
            fingerprint_without(child, output, omitted);
        }
        output.push_str("</>");
    } else if node.is_text() {
        let text = node.text().unwrap_or_default();
        if !text.trim().is_empty() {
            write!(output, "{text:?}").expect("writing to String cannot fail");
        }
    }
}

/// Recognize standard Designer BSL implementation module names.
#[must_use]
pub fn is_module_path(path: &std::path::Path) -> bool {
    let Some(file) = path.file_name().and_then(|value| value.to_str()) else {
        return false;
    };
    matches!(
        file,
        "Module.bsl"
            | "Module.bin"
            | "ObjectModule.bsl"
            | "ObjectModule.bin"
            | "ManagerModule.bsl"
            | "ManagerModule.bin"
            | "RecordSetModule.bsl"
            | "RecordSetModule.bin"
            | "ValueManagerModule.bsl"
            | "ValueManagerModule.bin"
            | "ManagedApplicationModule.bsl"
            | "OrdinaryApplicationModule.bsl"
            | "SessionModule.bsl"
            | "ExternalConnectionModule.bsl"
            | "CommandModule.bsl"
    )
}

#[cfg(test)]
mod tests {
    use bstr::ByteSlice;

    use super::{changed_children, from_path};
    use crate::project::ProjectType;

    /// Designer paths resolve to Configurator ownership rather than filesystem layout.
    #[test]
    fn resolves_objects_modules_forms_and_fallback_boundaries() {
        let catalog = from_path(
            ProjectType::Configuration,
            b"Catalogs/Partners/Ext/ObjectModule.bsl".as_bstr(),
        )
        .unwrap();
        assert_eq!(catalog.group, "catalog");
        assert_eq!(catalog.parts[0].name.as_deref(), Some("Partners"));
        assert_eq!(catalog.parts[1].kind, "object-module");

        let form = from_path(
            ProjectType::Configuration,
            b"Catalogs/Partners/Forms/ItemForm/Ext/Form.xml".as_bstr(),
        )
        .unwrap();
        assert_eq!(form.parts[1].kind, "form");
        assert_eq!(form.parts[1].name.as_deref(), Some("ItemForm"));
        assert_eq!(
            from_path(
                ProjectType::Configuration,
                b"Catalogs/Partners/Forms/ItemForm/Ext/Form/Module.bsl".as_bstr(),
            ),
            Some(form.clone())
        );
        assert_eq!(
            from_path(
                ProjectType::Configuration,
                b"Catalogs/Partners/Forms/ItemForm.xml".as_bstr(),
            ),
            Some(form)
        );
        assert!(from_path(ProjectType::Configuration, b"notes/readme.txt".as_bstr()).is_none());
    }

    /// Designer payload files collapse into the same Configurator owner as their descriptor.
    #[test]
    fn resolves_owned_help_command_form_template_and_package_payloads() {
        for (descriptor, payload) in [
            (
                "CommonCommands/Refresh.xml",
                "CommonCommands/Refresh/Ext/CommandModule.bsl",
            ),
            (
                "CommonForms/Choice.xml",
                "CommonForms/Choice/Ext/Form/Module.bsl",
            ),
            (
                "CommonPictures/Logo.xml",
                "CommonPictures/Logo/Ext/Picture/Picture.svg",
            ),
            (
                "CommonTemplates/Help.xml",
                "CommonTemplates/Help/Ext/Template/ru.html",
            ),
            (
                "Reports/Sales/Templates/Layout.xml",
                "Reports/Sales/Templates/Layout/Ext/Template/Items/Logo/Picture.png",
            ),
            (
                "Reports/Sales/Forms/Main.xml",
                "Reports/Sales/Forms/Main/Ext/Help/_files/example.png",
            ),
            (
                "XDTOPackages/Exchange.xml",
                "XDTOPackages/Exchange/Ext/Package.bin",
            ),
            (
                "WSReferences/Statistics.xml",
                "WSReferences/Statistics/Ext/1.xsd",
            ),
        ] {
            assert_eq!(
                resolve(descriptor),
                resolve(payload),
                "payload `{payload}` must resolve to `{descriptor}`"
            );
        }
        assert_eq!(
            resolve("DataProcessors/Import/Ext/ObjectModule.bsl"),
            resolve("DataProcessors/Import/Ext/ObjectModule.bin")
        );
    }

    /// Recursive subsystems, numerators and root payloads retain their nearest logical owner.
    #[test]
    fn resolves_nested_subsystems_numerators_and_configuration_payloads() {
        let subsystem = resolve("Subsystems/Accounting/Subsystems/Taxes.xml");
        assert_eq!(subsystem.parts.len(), 2);
        assert_eq!(subsystem.parts[1].kind, "subsystem");
        assert_eq!(subsystem.parts[1].name.as_deref(), Some("Taxes"));
        assert_eq!(
            subsystem,
            resolve("Subsystems/Accounting/Subsystems/Taxes/Ext/CommandInterface.xml")
        );
        assert_eq!(
            resolve("Configuration.xml"),
            resolve("Ext/ParentConfigurations/Base.cf")
        );
        assert_eq!(
            resolve("Configuration.xml"),
            resolve("Ext/MainSectionPicture/Picture.svg")
        );

        let numerator = resolve("DocumentNumerators/Invoices.xml");
        assert_eq!(numerator.group, "document-numerator");
        assert_eq!(numerator.parts[0].name.as_deref(), Some("Invoices"));
        assert!(
            from_path(
                ProjectType::Configuration,
                b"Catalogs/Partners/Ext/unknown.dat".as_bstr()
            )
            .is_none()
        );
    }

    /// Child comparison identifies a changed attribute and ignores formatting around elements.
    #[test]
    fn detects_changed_child_properties() {
        let before = descriptor("Old");
        let after = descriptor("New");
        let changes = changed_children(before.as_bytes(), after.as_bytes()).unwrap();
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0][0].kind, "attribute");
        assert_eq!(changes[0][0].name.as_deref(), Some("Code"));
    }

    /// Build a minimal Designer XML owner with one attribute for semantic tests.
    fn descriptor(comment: &str) -> String {
        format!(
            r#"<MetaDataObject xmlns="{MD}"><Catalog><Properties><Name>Partners</Name></Properties><ChildObjects><Attribute><Properties><Name>Code</Name><Comment>{comment}</Comment></Properties></Attribute></ChildObjects></Catalog></MetaDataObject>"#,
            MD = super::MD_NAMESPACE
        )
    }

    /// Resolve one UTF-8 fixture path for concise ownership comparisons.
    fn resolve(path: &str) -> super::MetadataPath {
        from_path(ProjectType::Configuration, path.as_bytes().as_bstr()).unwrap()
    }
}
