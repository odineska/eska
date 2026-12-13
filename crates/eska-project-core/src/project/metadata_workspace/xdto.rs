//! XDTO types are lexical edits of the registered package payload, not descriptor fields.

use std::path::PathBuf;

use roxmltree::{Document, Node};
use serde::{Deserialize, Serialize};

mod property;
pub use property::{XdtoElementEdit, XdtoProperty};

use super::{ProjectSession, PropertyEditError, WorkspaceError};
use crate::project::{
    designer_source::DesignerSource,
    metadata_edit::{EditError, EditPlan, Replacement, snapshot, xml_replacements},
    metadata_model::ObjectId,
    metadata_objects::xml::MD,
    metadata_rename::transaction::Guard,
    source_lock::SourceLease,
};

const XDTO: &str = "http://v8.1c.ru/8.1/xdto";
const XS: &str = "http://www.w3.org/2001/XMLSchema";
const BASES: &[&str] = &[
    "string",
    "boolean",
    "decimal",
    "integer",
    "date",
    "dateTime",
    "base64Binary",
];

#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "kebab-case", deny_unknown_fields)]
pub enum XdtoTypeOperation {
    AddObject { name: String },
    AddValue { name: String, base: String },
    SetValueBase { name: String, base: String },
    AddElement { element: XdtoElementEdit },
    SetElement { element: XdtoElementEdit },
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct XdtoTypes {
    pub snapshot: String,
    pub namespace: String,
    pub writable: bool,
    #[serde(skip)]
    pub source_paths: [PathBuf; 3],
    pub available_bases: &'static [&'static str],
    pub types: Vec<XdtoType>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct XdtoType {
    pub name: String,
    pub kind: &'static str,
    pub base: Option<String>,
    pub base_editable: bool,
    pub can_add_element: bool,
    pub properties: Vec<XdtoProperty>,
}

struct Package {
    root: PathBuf,
    descriptor: PathBuf,
    payload: PathBuf,
    namespace: String,
    input: String,
    fingerprint: String,
}

impl ProjectSession {
    /// Read the type declarations without exposing arbitrary file access.
    ///
    /// # Errors
    /// Rejects missing, opaque, or inconsistent package resources.
    pub fn xdto_types(&self, object: &ObjectId) -> Result<XdtoTypes, PropertyEditError> {
        let (mut current, source) = self.xdto_source(object)?;
        let document = parse(&source.input)?;
        let types = type_nodes(document.root_element())
            .map(|node| {
                let base = base_name(node);
                XdtoType {
                    name: node.attribute("name").unwrap_or_default().into(),
                    kind: if node.has_tag_name((XDTO, "valueType")) {
                        "value"
                    } else {
                        "object"
                    },
                    base: base.map(str::to_owned),
                    base_editable: mutable_base(node),
                    can_add_element: property::can_add(document.root_element(), node),
                    properties: property::summaries(node),
                }
            })
            .collect();
        let writable = current.xdto_writable(object, &source)?;
        Ok(XdtoTypes {
            snapshot: source.fingerprint,
            namespace: source.namespace,
            writable,
            source_paths: [source.root, source.descriptor, source.payload],
            available_bases: BASES,
            types,
        })
    }

    /// Preview or publish a deterministic type change, conditional on all observed project inputs.
    ///
    /// # Errors
    /// Rejects changed source, protected or unsupported resources, and invalid operations.
    pub fn xdto_edit(
        &mut self,
        object: &ObjectId,
        expected: &str,
        operation: &XdtoTypeOperation,
        output: Option<&str>,
    ) -> Result<EditPlan, PropertyEditError> {
        if let Some(output) = output {
            let guard = Guard::acquire(self.project().root())?;
            guard.check_clear(self.project().source())?;
            let (_, before) = self.xdto_source(object)?;
            let absolute = [&before.root, &before.descriptor, &before.payload]
                .map(|x| self.project().source().join(x));
            let _lease =
                SourceLease::acquire(self.project().root(), &absolute).map_err(lock_error)?;
            let (mut current, source) = self.xdto_source(object)?;
            let plan = current.xdto_plan(object, expected, &source, operation)?;
            if [&source.root, &source.descriptor, &source.payload]
                != [&before.root, &before.descriptor, &before.payload]
                || crate::project::metadata_edit::reviewed_resource_output(
                    "xdto",
                    expected,
                    plan.output(),
                ) != output
            {
                return Err(EditError::Conflict.into());
            }
            if !plan.is_empty() {
                self.generation
                    .checked_add(1)
                    .ok_or(WorkspaceError::GenerationExhausted)?;
                plan.publish(self.project().source(), &source.payload)?;
                self.changed_paths(&[source.payload])
                    .map_err(|error| PropertyEditError::Committed(Box::new(error)))?;
            }
            Ok(plan)
        } else {
            let (mut current, source) = self.xdto_source(object)?;
            current.xdto_plan(object, expected, &source, operation)
        }
    }

    fn xdto_plan(
        &mut self,
        object: &ObjectId,
        expected: &str,
        source: &Package,
        operation: &XdtoTypeOperation,
    ) -> Result<EditPlan, PropertyEditError> {
        if source.fingerprint != expected {
            return Err(EditError::Conflict.into());
        }
        if !self.xdto_writable(object, source)? {
            return Err(EditError::ReadOnly.into());
        }
        Ok(type_plan(&source.input, operation)?)
    }

    fn xdto_writable(
        &mut self,
        object: &ObjectId,
        source: &Package,
    ) -> Result<bool, PropertyEditError> {
        Ok(self.can_edit(object, &source.descriptor)?
            && self.can_edit(object, &source.payload)?
            && !std::fs::metadata(self.project().source().join(&source.payload))
                .map_err(EditError::Io)?
                .permissions()
                .readonly())
    }

    fn xdto_source(&self, object: &ObjectId) -> Result<(Self, Package), PropertyEditError> {
        use crate::project::metadata_model::MetadataKind;
        let mut current = Self::open(self.source.reopen().map_err(WorkspaceError::Source)?)?;
        current.source_protections = self.source_protections.clone();
        let entry = current.reveal_declared_object(object)?;
        if entry.kind != MetadataKind::XDTOPackage
            || current.project().configuration().project_type()
                != crate::project::ProjectType::Configuration
        {
            return Err(EditError::UnsupportedValue.into());
        }
        let root = current.source.descriptor().to_owned();
        let root_input = read(&current.source, &root)?;
        let descriptor = current
            .source
            .object_descriptor(object)
            .map_err(WorkspaceError::Source)?
            .ok_or(EditError::InvalidXml)?
            .path;
        let descriptor_input = read(&current.source, &descriptor)?;
        let xml = parse(&descriptor_input)?;
        let namespace = xml
            .root_element()
            .children()
            .find(|node| node.has_tag_name((MD, "XDTOPackage")))
            .and_then(|node| {
                node.children()
                    .find(|node| node.has_tag_name((MD, "Properties")))
            })
            .and_then(|node| {
                node.children()
                    .find(|node| node.has_tag_name((MD, "Namespace")))
            })
            .and_then(|node| node.text())
            .filter(|value| !value.is_empty())
            .ok_or(EditError::InvalidXml)?;
        let payload = descriptor.with_extension("").join("Ext/Package.bin");
        let input = read(&current.source, &payload)?;
        let xml = parse(&input)?;
        let element = xml.root_element();
        if !element.has_tag_name((XDTO, "package"))
            || element.attribute("targetNamespace") != Some(namespace)
        {
            return Err(EditError::InvalidXml.into());
        }
        let fingerprint = snapshot(&format!(
            "{}\n{}\n{}",
            snapshot(&root_input),
            snapshot(&descriptor_input),
            snapshot(&input)
        ));
        Ok((
            current,
            Package {
                root,
                descriptor,
                payload,
                namespace: namespace.to_owned(),
                input,
                fingerprint,
            },
        ))
    }
}

fn read(source: &DesignerSource, path: &std::path::Path) -> Result<String, PropertyEditError> {
    Ok(source
        .read_xml(path)
        .map_err(WorkspaceError::Source)?
        .ok_or(EditError::Conflict)?)
}

fn lock_error(error: std::io::Error) -> EditError {
    if error.kind() == std::io::ErrorKind::WouldBlock {
        EditError::Busy
    } else {
        EditError::Io(error)
    }
}

fn parse(input: &str) -> Result<Document<'_>, EditError> {
    crate::project::metadata_parser::check_envelope(input).map_err(|_| EditError::InvalidXml)?;
    Document::parse_with_options(
        input,
        roxmltree::ParsingOptions {
            nodes_limit: 1_000_000,
            ..Default::default()
        },
    )
    .map_err(|_| EditError::InvalidXml)
}

fn type_nodes<'a, 'input>(root: Node<'a, 'input>) -> impl Iterator<Item = Node<'a, 'input>> {
    root.children().filter(|node| {
        node.has_tag_name((XDTO, "valueType")) || node.has_tag_name((XDTO, "objectType"))
    })
}

fn base_name<'a>(node: Node<'a, '_>) -> Option<&'a str> {
    let (prefix, name) = node.attribute("base")?.split_once(':')?;
    (node.lookup_namespace_uri(Some(prefix)) == Some(XS)).then_some(name)
}

fn mutable_base(node: Node<'_, '_>) -> bool {
    node.has_tag_name((XDTO, "valueType"))
        && node
            .attributes()
            .all(|attr| attr.namespace().is_none() && matches!(attr.name(), "name" | "base"))
        && node
            .children()
            .all(|child| child.is_text() && child.text().is_none_or(|text| text.trim().is_empty()))
        && base_name(node).is_some_and(|base| BASES.contains(&base))
}

fn type_plan(input: &str, operation: &XdtoTypeOperation) -> Result<EditPlan, EditError> {
    let xml = parse(input)?;
    let root = xml.root_element();
    let (name, base, replacing) = match operation {
        XdtoTypeOperation::AddObject { name } => (name, None, false),
        XdtoTypeOperation::AddValue { name, base } => (name, Some(base.as_str()), false),
        XdtoTypeOperation::SetValueBase { name, base } => (name, Some(base.as_str()), true),
        XdtoTypeOperation::AddElement { element } | XdtoTypeOperation::SetElement { element } => {
            let insert = matches!(operation, XdtoTypeOperation::AddElement { .. });
            return xml_replacements(input, property::plan(input, root, element, insert)?);
        }
    };
    if base.is_some_and(|base| !BASES.contains(&base))
        || (!replacing && crate::project::metadata_rename::validate_name(name).is_err())
    {
        return Err(EditError::InvalidValue);
    }
    let mut duplicates = type_nodes(root).filter(|node| node.attribute("name") == Some(name));
    let found = duplicates.next();
    if duplicates.next().is_some() || !replacing && found.is_some() {
        return Err(EditError::InvalidValue);
    }
    if replacing {
        let node = found
            .filter(|node| mutable_base(*node))
            .ok_or(EditError::UnsupportedValue)?;
        let attr = node.attribute_node("base").ok_or(EditError::InvalidXml)?;
        let (prefix, _) = attr.value().split_once(':').ok_or(EditError::InvalidXml)?;
        return xml_replacements(
            input,
            vec![Replacement {
                range: attr.range_value(),
                text: format!("{prefix}:{}", base.ok_or(EditError::InvalidValue)?),
            }],
        );
    }
    let name = crate::project::metadata_edit::escape_attribute(name)?;
    let element = base.map_or_else(
        || format!("<objectType xmlns=\"{XDTO}\" name=\"{name}\"/>"),
        |base| {
            format!(
                "<valueType xmlns=\"{XDTO}\" xmlns:xs=\"{XS}\" name=\"{name}\" base=\"xs:{base}\"/>"
            )
        },
    );
    let edit = append_type(input, root, &element)?;
    xml_replacements(input, vec![edit])
}

fn append_type(input: &str, root: Node<'_, '_>, element: &str) -> Result<Replacement, EditError> {
    let range = root.range();
    let span = &input[range.clone()];
    let eol = if span.contains("\r\n") || (!span.contains('\n') && input.contains("\r\n")) {
        "\r\n"
    } else {
        "\n"
    };
    if span.ends_with("/>") {
        let qname = span[1..]
            .split(|ch: char| ch.is_whitespace() || ch == '/' || ch == '>')
            .next()
            .ok_or(EditError::InvalidXml)?;
        let origin = input[..range.start].rfind('\n').map_or(0, |pos| pos + 1);
        let leading = &input[origin..range.start];
        let leading = if leading.bytes().all(|byte| matches!(byte, b' ' | b'\t')) {
            leading
        } else {
            ""
        };
        return Ok(Replacement {
            range: range.end - 2..range.end,
            text: format!(">{eol}{leading}\t{element}{eol}{leading}</{qname}>"),
        });
    }
    let close = range.start + span.rfind("</").ok_or(EditError::InvalidXml)?;
    // Native dumps order value types before object types; preserve neighboring definitions and whitespace.
    let before = if element.starts_with("<valueType ") {
        root.children()
            .find(|child| child.has_tag_name((XDTO, "objectType")))
            .map_or(close, |child| child.range().start)
    } else {
        close
    };
    let line = input[..before]
        .rfind('\n')
        .map_or(before, |previous| previous + 1);
    let indentation = &input[line..before];
    if line > range.start && indentation.bytes().all(|byte| matches!(byte, b' ' | b'\t')) {
        let indent = if before == close { "\t" } else { "" };
        Ok(Replacement {
            range: line..line,
            text: format!("{indentation}{indent}{element}{eol}"),
        })
    } else {
        Ok(Replacement {
            range: before..before,
            text: element.into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inserts_shared_types_in_order_without_rewriting_prefixes_or_nested_content() {
        let input = format!(
            "\u{feff}<d:package xmlns:d=\"{XDTO}\" targetNamespace=\"urn:demo\">\r\n\t<d:property name=\"Объект\"/>\r\n\t<d:objectType name=\"Заявка\"><d:property name=\"Номер\"/></d:objectType>\r\n</d:package>\r\n"
        );
        let add = XdtoTypeOperation::AddValue {
            name: "Строка".into(),
            base: "string".into(),
        };
        let plan = type_plan(&input, &add).unwrap();
        let added = format!(
            "\t<valueType xmlns=\"{XDTO}\" xmlns:xs=\"{XS}\" name=\"Строка\" base=\"xs:string\"/>\r\n"
        );
        assert_eq!(plan.output().replacen(&added, "", 1), input);
        let document = parse(plan.output()).unwrap();
        let mut nodes = type_nodes(document.root_element());
        assert_eq!(nodes.next().unwrap().attribute("name"), Some("Строка"));
        assert_eq!(nodes.next().unwrap().attribute("name"), Some("Заявка"));
        assert!(
            type_plan(
                plan.output(),
                &XdtoTypeOperation::AddObject {
                    name: "Строка".into()
                }
            )
            .is_err()
        );

        let empty = format!("<d:package xmlns:d=\"{XDTO}\" targetNamespace=\"urn:demo\"/>");
        let object = type_plan(
            &empty,
            &XdtoTypeOperation::AddObject {
                name: "Ответ".into(),
            },
        )
        .unwrap();
        let package = parse(object.output()).unwrap();
        assert_eq!(
            type_nodes(package.root_element())
                .next()
                .unwrap()
                .attribute("name"),
            Some("Ответ")
        );
    }

    #[test]
    fn retypes_only_plain_primitives_and_uses_the_node_local_namespace() {
        let input = format!(
            "<package xmlns=\"{XDTO}\" xmlns:q=\"urn:elsewhere\" targetNamespace=\"urn:demo\"><valueType xmlns:q=\"{XS}\" name=\"Тип\" base='q:string'/><valueType xmlns:q=\"{XS}\" name=\"Сумма\" base='q:decimal' totalDigits=\"18\"/><valueType name=\"Наследник\" base='q:string'/></package>"
        );
        let edit = |name: &str, base: &str| XdtoTypeOperation::SetValueBase {
            name: name.into(),
            base: base.into(),
        };
        let new = type_plan(&input, &edit("Тип", "boolean")).unwrap();
        assert_eq!(new.output(), input.replacen("q:string", "q:boolean", 1));
        assert!(
            type_plan(&input, &edit("Тип", "string"))
                .unwrap()
                .is_empty()
        );
        assert!(type_plan(&input, &edit("Тип", "missing")).is_err());
        assert!(type_plan(&input, &edit("Сумма", "boolean")).is_err());
        assert!(type_plan(&input, &edit("Наследник", "boolean")).is_err());
    }
}
