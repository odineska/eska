//! Optional evidence for a rejected property request. Formatting needs no session or source.

use super::{ChangeRequest, discovery, failure};
use crate::ide::{PROPERTY_DIAGNOSTICS_MINOR, envelope::domain};
use eska_project_core::project::{
    metadata_edit::{FieldStep, PropertyChange, PropertyDiagnostic},
    metadata_model::ObjectId,
    metadata_rename::validate_name,
    metadata_workspace::{PropertyEditError, PropertyFailure, WorkspaceError},
};
use serde_json::{Value, json};

const MD: &str = "http://v8.1c.ru/8.3/MDClasses";
const CORE: &str = "http://v8.1c.ru/8.1/data/core";

#[cfg(test)]
#[path = "diagnostics_tests.rs"]
mod tests;

pub(super) fn present(request: &ChangeRequest, error: PropertyFailure, minor: u32) -> Value {
    // A failed CFG lookup can build an undeclared target ID from the raw key suffix.
    if let PropertyFailure::Other(PropertyEditError::Workspace(workspace)) = &error
        && let WorkspaceError::UnknownObject(id) = workspace.as_ref()
        && matches!(request.change, PropertyChange::DataType { .. })
        && id != &request.object_id
        && !safe_id(id)
    {
        return domain("unknown_object", json!({}));
    }
    let details = match &error {
        PropertyFailure::Diagnosed(reason) if minor >= PROPERTY_DIAGNOSTICS_MINOR => {
            details(request, reason)
        }
        _ => None,
    };
    let mut response = failure(error.into());
    if let Some(details) = details {
        response["data"]["details"] = details;
    }
    response
}

// A diagnosed owner has already been resolved exactly. Limit diagnostic size independently
// of the request limits and omit unusual names rather than truncating a logical address.
fn safe_id(id: &ObjectId) -> bool {
    let id = id.as_str();
    id.len() <= 512
        && id.split('/').all(|part| {
            part.split_once(':').is_some_and(|(kind, name)| {
                !kind.is_empty()
                    && kind
                        .bytes()
                        .all(|byte| byte.is_ascii_lowercase() || byte == b'-')
                    && validate_name(name).is_ok()
            })
        })
}

fn digest(token: &str) -> bool {
    token.len() == 64
        && token
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn type_item(path: &[FieldStep]) -> bool {
    matches!(path, [root, item]
        if root.occurrence == 0 && root.key.namespace.as_deref() == Some(MD)
            && matches!(root.key.name.as_str(), "Type" | "CommandParameterType" | "Source")
            && item.key.namespace.as_deref() == Some(CORE) && item.key.name == "Type")
}

// The comparison precedes field lookup. Only copy complete, fixed structural addresses.
fn snapshot_path(path: &[FieldStep]) -> bool {
    if type_item(path) {
        return path[1].occurrence < 64;
    }
    matches!(path, [root, group, leaf]
        if root.occurrence == 0 && root.key.namespace.as_deref() == Some(MD)
            && root.key.name == "Type"
            && group.occurrence == 0 && group.key.namespace.as_deref() == Some(CORE)
            && group.key.name == "NumberQualifiers"
            && leaf.occurrence == 0 && leaf.key.namespace.as_deref() == Some(CORE)
            && matches!(leaf.key.name.as_str(), "Digits" | "FractionDigits" | "AllowedSign"))
}

fn details(request: &ChangeRequest, diagnostic: &PropertyDiagnostic) -> Option<Value> {
    if !safe_id(&request.object_id) {
        return None;
    }
    let reason = match diagnostic {
        PropertyDiagnostic::UnsupportedTypeKey => "unsupported_type_key",
        PropertyDiagnostic::DuplicateTypeKey => "duplicate_type_key",
        PropertyDiagnostic::SourceSnapshotMismatch { actual } => {
            if !digest(&request.snapshot) || !digest(actual) {
                return None;
            }
            let mut data = json!({
                "reason":"source_snapshot_mismatch","objectId":request.object_id,
                "expectedSnapshot":request.snapshot,"actualSnapshot":actual
            });
            if snapshot_path(&request.path) {
                data["path"] = json!(request.path);
            }
            return Some(data);
        }
        _ => return None,
    };
    if !matches!(request.change, PropertyChange::DataType { .. }) || !type_item(&request.path) {
        return None;
    }
    Some(json!({
        "reason":reason,"objectId":request.object_id,"path":request.path,
        "schemaVersion":discovery::SCHEMA_VERSION,"source":discovery::TYPES_TOOL,
        "inputPointer":"/change/key"
    }))
}
