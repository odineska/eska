//! A WS reference owns a Designer WSDL snapshot, not a live service or a schema editor.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

use roxmltree::{Document, Node};
use serde::Serialize;

use super::{ProjectSession, PropertyEditError, WorkspaceError};
use crate::project::{
    ProjectType,
    metadata_edit::{EditError, EditPlan, Replacement, snapshot},
    metadata_model::{MetadataKind, ObjectId},
    metadata_rename::transaction::Guard,
    source_lock::SourceLease,
};

pub(super) const PAYLOAD: &str = "Ext/WSDefinition.xml";
pub const MAX_WSDL_BYTES: usize = 4 * 1024 * 1024;
const MAX_SUMMARY_ROWS: usize = 8_192;
const WSDL: &str = "http://schemas.xmlsoap.org/wsdl/";
const XS: &str = "http://www.w3.org/2001/XMLSchema";
const XSI: &str = "http://www.w3.org/2001/XMLSchema-instance";
const XML: &str = "http://www.w3.org/XML/1998/namespace";

pub(super) const EMPTY: &str = concat!(
    "\u{feff}<?xml version=\"1.0\" encoding=\"UTF-8\"?>\r\n",
    "<definitions xmlns=\"http://schemas.xmlsoap.org/wsdl/\"\r\n",
    "\t\txmlns:soap12bind=\"http://schemas.xmlsoap.org/wsdl/soap12/\"\r\n",
    "\t\txmlns:soapbind=\"http://schemas.xmlsoap.org/wsdl/soap/\"\r\n",
    "\t\txmlns:wsp=\"http://schemas.xmlsoap.org/ws/2004/09/policy\"\r\n",
    "\t\txmlns:wsu=\"http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-utility-1.0.xsd\"\r\n",
    "\t\txmlns:xsd=\"http://www.w3.org/2001/XMLSchema\"/>",
);

#[derive(Debug)]
pub enum WsReferenceError {
    Source(PropertyEditError),
    InvalidContract,
    Dependencies,
}

impl std::fmt::Display for WsReferenceError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Source(error) => write!(out, "{error:?}"),
            Self::InvalidContract => out.write_str("unsupported or malformed WSDL 1.1 contract"),
            Self::Dependencies => {
                out.write_str("WSDL has external dependencies or companion files")
            }
        }
    }
}

impl std::error::Error for WsReferenceError {}

impl From<PropertyEditError> for WsReferenceError {
    fn from(error: PropertyEditError) -> Self {
        Self::Source(error)
    }
}

impl From<EditError> for WsReferenceError {
    fn from(error: EditError) -> Self {
        Self::Source(error.into())
    }
}
impl From<WorkspaceError> for WsReferenceError {
    fn from(error: WorkspaceError) -> Self {
        Self::Source(error.into())
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WsContract {
    pub namespace: Option<String>,
    pub ports: Vec<WsPort>,
}

#[derive(Debug, Serialize)]
pub struct WsPort {
    pub service: String,
    pub port: String,
    pub operations: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WsReference {
    pub snapshot: String,
    pub writable: bool,
    #[serde(skip)]
    pub source_paths: [PathBuf; 3],
    pub contract: WsContract,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WsReplacement {
    pub snapshot: String,
    pub output_snapshot: String,
    pub input_snapshot: String,
    pub changed: bool,
    pub added_operations: Vec<WsOperation>,
    pub removed_operations: Vec<WsOperation>,
    pub before: WsContract,
    pub after: WsContract,
}

#[derive(Debug, Serialize)]
pub struct WsOperation {
    pub service: String,
    pub port: String,
    pub operation: String,
}

type OperationKey<'a> = (&'a str, &'a str, &'a str, &'a str);

fn operations(contract: &WsContract) -> BTreeSet<OperationKey<'_>> {
    let namespace = contract.namespace.as_deref().unwrap_or_default();
    contract
        .ports
        .iter()
        .flat_map(|port| {
            port.operations.iter().map(move |op| {
                (
                    namespace,
                    port.service.as_str(),
                    port.port.as_str(),
                    op.as_str(),
                )
            })
        })
        .collect()
}

fn operation_delta(
    new: &BTreeSet<OperationKey<'_>>,
    old: &BTreeSet<OperationKey<'_>>,
) -> Vec<WsOperation> {
    new.difference(old)
        .map(|(_, service, port, operation)| WsOperation {
            service: (*service).into(),
            port: (*port).into(),
            operation: (*operation).into(),
        })
        .collect()
}

struct Source {
    paths: [PathBuf; 3],
    input: String,
    snapshot: String,
    writable: bool,
}

impl ProjectSession {
    /// Read a declared main-configuration WS reference.
    ///
    /// # Errors
    /// Rejects unrecognized, unsafe or dependency-bearing resources.
    pub fn ws_reference(&self, id: &ObjectId) -> Result<WsReference, WsReferenceError> {
        let source = self.ws_source(id)?;
        Ok(WsReference {
            contract: contract(&source.input)?,
            snapshot: source.snapshot,
            writable: source.writable,
            source_paths: source.paths,
        })
    }

    /// Preview or replace from explicit local bytes, leaving the descriptor untouched.
    ///
    /// # Errors
    /// Rejects stale snapshots, unsupported WSDL, companion files and read-only resources.
    pub fn ws_replace(
        &mut self,
        id: &ObjectId,
        expected: &str,
        input: &str,
        output: Option<&str>,
    ) -> Result<WsReplacement, WsReferenceError> {
        let after = contract(input)?;
        let before = self.ws_source(id)?;
        if let Some(output) = output {
            let guard = Guard::acquire(self.project().root())?;
            guard.check_clear(self.project().source())?;
            let absolute = before
                .paths
                .each_ref()
                .map(|p| self.project().source().join(p));
            let _lease =
                SourceLease::acquire(self.project().root(), &absolute).map_err(|error| {
                    if error.kind() == std::io::ErrorKind::WouldBlock {
                        EditError::Busy
                    } else {
                        EditError::Io(error)
                    }
                })?;
            let current = self.ws_source(id)?;
            if current.paths != before.paths {
                return Err(EditError::Conflict.into());
            }
            let (summary, plan) = replacement(current, expected, input, after)?;
            if summary.output_snapshot != output {
                return Err(EditError::Conflict.into());
            }
            if summary.changed {
                self.generation
                    .checked_add(1)
                    .ok_or(WorkspaceError::GenerationExhausted)?;
                plan.publish(self.project().source(), &before.paths[2])?;
                self.changed_paths(&[before.paths[2].clone()])
                    .map_err(|error| PropertyEditError::Committed(Box::new(error)))?;
            }
            Ok(summary)
        } else {
            replacement(before, expected, input, after).map(|(summary, _)| summary)
        }
    }

    fn ws_source(&self, id: &ObjectId) -> Result<Source, WsReferenceError> {
        let mut current = Self::open(self.source.reopen().map_err(WorkspaceError::Source)?)?;
        current.source_protections = self.source_protections.clone();
        let entry = current.reveal_declared_object(id)?;
        if entry.kind != MetadataKind::WSReference
            || current.project().configuration().project_type() != ProjectType::Configuration
        {
            return Err(EditError::UnsupportedValue.into());
        }
        let root = current.source.descriptor().to_owned();
        let descriptor = current
            .source
            .object_descriptor(id)
            .map_err(WorkspaceError::Source)?
            .ok_or(EditError::Conflict)?
            .path;
        let payload = descriptor.with_extension("").join(PAYLOAD);
        let location = current
            .source
            .checked_file(&payload)
            .map_err(WorkspaceError::Source)?
            .ok_or(EditError::Conflict)?;
        if location != current.project().source().join(&payload) {
            return Err(EditError::UnsupportedValue.into());
        }
        only_contract(&location)?;
        let read = |path: &Path| -> Result<String, WsReferenceError> {
            Ok(current
                .source
                .read_xml(path)
                .map_err(WorkspaceError::Source)?
                .ok_or(EditError::Conflict)?)
        };
        let input = read(&payload)?;
        let fingerprint = snapshot(&format!(
            "{}\n{}\n{}",
            snapshot(&read(&root)?),
            snapshot(&read(&descriptor)?),
            snapshot(&input)
        ));
        let writable = current.can_edit(id, &descriptor)?
            && current.can_edit(id, &payload)?
            && !fs::metadata(location)
                .map_err(EditError::Io)?
                .permissions()
                .readonly();
        Ok(Source {
            paths: [root, descriptor, payload],
            input,
            snapshot: fingerprint,
            writable,
        })
    }
}

fn only_contract(path: &Path) -> Result<(), WsReferenceError> {
    let dir = path.parent().ok_or(EditError::UnsupportedValue)?;
    let mut entries = fs::read_dir(dir).map_err(EditError::Io)?;
    let first = entries
        .next()
        .ok_or(EditError::Conflict)?
        .map_err(EditError::Io)?;
    if first.file_name() != path.file_name().ok_or(EditError::Conflict)? || entries.next().is_some()
    {
        return Err(WsReferenceError::Dependencies);
    }
    Ok(())
}

fn replacement(
    source: Source,
    expected: &str,
    input: &str,
    after: WsContract,
) -> Result<(WsReplacement, EditPlan), WsReferenceError> {
    if source.snapshot != expected {
        return Err(EditError::Conflict.into());
    }
    if !source.writable {
        return Err(EditError::ReadOnly.into());
    }
    let before = contract(&source.input)?;
    let (old_ops, new_ops) = (operations(&before), operations(&after));
    let plan = EditPlan::from_replacements(
        &source.input,
        vec![Replacement {
            range: 0..source.input.len(),
            text: input.to_owned(),
        }],
    )?;
    Ok((
        WsReplacement {
            snapshot: source.snapshot,
            output_snapshot: crate::project::metadata_edit::reviewed_resource_output(
                "wsdl", expected, input,
            ),
            input_snapshot: snapshot(input),
            changed: !plan.is_empty(),
            added_operations: operation_delta(&new_ops, &old_ops),
            removed_operations: operation_delta(&old_ops, &new_ops),
            before,
            after,
        },
        plan,
    ))
}

fn contract(input: &str) -> Result<WsContract, WsReferenceError> {
    let invalid = WsReferenceError::InvalidContract;
    if input.len() > MAX_WSDL_BYTES
        || crate::project::metadata_parser::check_envelope(input).is_err()
    {
        return Err(invalid);
    }
    let doc = Document::parse_with_options(
        input,
        roxmltree::ParsingOptions {
            allow_dtd: false,
            nodes_limit: 100_000,
            ..Default::default()
        },
    )
    .map_err(|_| WsReferenceError::InvalidContract)?;
    let root = doc.root_element();
    if !root.has_tag_name((WSDL, "definitions")) {
        return Err(invalid);
    }
    require_self_contained(root)?;
    let namespace = root.attribute("targetNamespace").filter(|s| !s.is_empty());
    let bindings = bindings(root, namespace)?;
    let mut ports = Vec::new();
    let mut summary_rows = 0;
    let mut services = BTreeSet::new();
    for service in root
        .children()
        .filter(|n| n.has_tag_name((WSDL, "service")))
    {
        let name = named(service)?;
        if !services.insert(name) {
            return Err(WsReferenceError::InvalidContract);
        }
        let mut names = BTreeSet::new();
        for port in service
            .children()
            .filter(|n| n.has_tag_name((WSDL, "port")))
        {
            let port_name = named(port)?;
            if !names.insert(port_name) {
                return Err(WsReferenceError::InvalidContract);
            }
            let local = local_target(port, "binding", namespace)?;
            let operations = bindings
                .get(local)
                .ok_or(WsReferenceError::InvalidContract)?;
            summary_rows += 1 + operations.len();
            if summary_rows > MAX_SUMMARY_ROWS {
                return Err(WsReferenceError::InvalidContract);
            }
            let operations = operations.iter().map(ToString::to_string).collect();
            ports.push(WsPort {
                service: name.into(),
                port: port_name.into(),
                operations,
            });
        }
        if names.is_empty() {
            return Err(WsReferenceError::InvalidContract);
        }
    }
    if ports.is_empty()
        && root
            .children()
            .any(|n| n.is_element() && !n.has_tag_name((WSDL, "documentation")))
    {
        return Err(WsReferenceError::InvalidContract);
    }
    Ok(WsContract {
        namespace: namespace.map(str::to_owned),
        ports,
    })
}

fn require_self_contained(root: Node<'_, '_>) -> Result<(), WsReferenceError> {
    for node in root.descendants().filter(Node::is_element) {
        let tag = node.tag_name();
        if node.attribute((XML, "base")).is_some()
            || node.attribute((XSI, "schemaLocation")).is_some()
            || node.attribute((XSI, "noNamespaceSchemaLocation")).is_some()
            || matches!(
                tag.namespace(),
                Some(
                    "http://schemas.xmlsoap.org/ws/2004/09/policy"
                        | "http://www.w3.org/ns/ws-policy"
                )
            ) && tag.name() == "PolicyReference"
                && node
                    .attribute("URI")
                    .is_none_or(|value| !value.starts_with('#'))
            || matches!(
                (tag.namespace(), tag.name()),
                (Some(WSDL), "import") | (Some(XS), "include" | "import" | "redefine" | "override")
            )
        {
            return Err(WsReferenceError::Dependencies);
        }
    }
    Ok(())
}

fn local_target<'a>(
    node: Node<'a, '_>,
    field: &str,
    namespace: Option<&str>,
) -> Result<&'a str, WsReferenceError> {
    let value = node
        .attribute(field)
        .ok_or(WsReferenceError::InvalidContract)?;
    let (prefix, local) = value
        .split_once(':')
        .map_or((None, value), |(prefix, local)| (Some(prefix), local));
    if local.is_empty() || namespace.is_none() || node.lookup_namespace_uri(prefix) != namespace {
        return Err(WsReferenceError::InvalidContract);
    }
    Ok(local)
}

fn operation_names<'a>(node: Node<'a, '_>) -> Result<BTreeSet<&'a str>, WsReferenceError> {
    let mut result = BTreeSet::new();
    for op in node
        .children()
        .filter(|n| n.has_tag_name((WSDL, "operation")))
    {
        if !result.insert(named(op)?) {
            return Err(WsReferenceError::InvalidContract);
        }
    }
    Ok(result)
}

fn bindings<'a>(
    root: Node<'a, '_>,
    namespace: Option<&str>,
) -> Result<BTreeMap<&'a str, BTreeSet<&'a str>>, WsReferenceError> {
    let mut types = BTreeMap::new();
    for node in root
        .children()
        .filter(|n| n.has_tag_name((WSDL, "portType")))
    {
        if types.insert(named(node)?, operation_names(node)?).is_some() {
            return Err(WsReferenceError::InvalidContract);
        }
    }
    let mut bindings = BTreeMap::new();
    for node in root
        .children()
        .filter(|n| n.has_tag_name((WSDL, "binding")))
    {
        let name = named(node)?;
        let port_type = local_target(node, "type", namespace)?;
        let declared = types
            .get(port_type)
            .ok_or(WsReferenceError::InvalidContract)?;
        let operations = operation_names(node)?;
        if !operations.is_subset(declared) || bindings.insert(name, operations).is_some() {
            return Err(WsReferenceError::InvalidContract);
        }
    }
    Ok(bindings)
}

fn named<'a>(node: Node<'a, '_>) -> Result<&'a str, WsReferenceError> {
    node.attribute("name")
        .filter(|name| !name.is_empty() && !name.contains(char::is_whitespace))
        .ok_or(WsReferenceError::InvalidContract)
}
