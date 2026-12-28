//! Explicit opt-in contract; legacy CLI and RPC keep their original DTOs.

use super::{Value, failure, json, read_bytes};
use eska_presentation::arguments::project::metadata::{
    REQUEST_LIMIT_BYTES, RoleRightsArgs, valid_role_rights_pair, valid_role_rights_request,
};
use eska_project_core::project::{
    metadata_model::ObjectId,
    metadata_workspace::{MetadataWorkspace, RoleChange, RoleRightsDiscoveryError},
};
use std::path::Path;

pub(super) fn read(
    directory: &Path,
    selected: &[String],
    args: &RoleRightsArgs,
) -> Result<Value, Value> {
    let id = |value: &Option<String>| -> Result<ObjectId, Value> {
        let value = value
            .as_ref()
            .filter(|text| !text.is_empty() && !text.contains('\0'))
            .ok_or_else(|| failure("invalid_request"))?;
        serde_json::from_value(json!(value)).map_err(|_| failure("invalid_request"))
    };
    if args.discovery_version != Some(1)
        || args.restrictions
        || !valid_role_rights_pair(
            args.object.as_deref().unwrap_or_default(),
            args.role.as_deref().unwrap_or_default(),
        )
    {
        return Err(failure("invalid_request"));
    }
    let result = MetadataWorkspace::role_rights_discovery(
        directory,
        selected,
        &id(&args.object)?,
        &id(&args.role)?,
    )
    .map_err(crate::ide::authoring::object_failure)?
    .ok_or_else(|| failure("selection_invalid"))?;
    Ok(json!(result))
}

pub(super) fn edit(
    directory: &Path,
    selected: &[String],
    path: &Path,
    apply: bool,
) -> Result<Value, Value> {
    let bytes = read_bytes(path, REQUEST_LIMIT_BYTES)?;
    let input = decode(&bytes, apply)?;
    let id = |field: &str| -> Result<ObjectId, Value> {
        serde_json::from_value(input[field].clone()).map_err(|_| failure("invalid_request"))
    };
    let text = |field: &str| {
        input[field]
            .as_str()
            .ok_or_else(|| failure("invalid_request"))
    };
    let changes: Vec<RoleChange> =
        serde_json::from_value(input["changes"].clone()).map_err(|_| failure("invalid_request"))?;
    let result = MetadataWorkspace::edit_role_rights_discovery(
        directory,
        selected,
        (&id("objectId")?, &id("roleId")?),
        text("snapshot")?,
        &changes,
        apply.then(|| text("outputSnapshot")).transpose()?,
    )
    .map_err(|error| match error {
        RoleRightsDiscoveryError::Object(error) => crate::ide::authoring::object_failure(error),
        RoleRightsDiscoveryError::Dependencies(details) => {
            json!({"kind":"object_invalid","details":details})
        }
    })?
    .ok_or_else(|| failure("selection_invalid"))?;
    Ok(json!(result))
}

fn decode(bytes: &[u8], apply: bool) -> Result<Value, Value> {
    let input =
        eska_presentation::json::parse_unique(bytes).map_err(|_| failure("invalid_request"))?;
    if !valid_role_rights_request(&input, apply) {
        return Err(failure("invalid_request"));
    }
    Ok(input)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn negotiated_input_rejects_duplicate_keys_at_every_depth_and_trailing_json() {
        let valid = r#"{"schemaVersion":1,"objectId":"catalog:Items","roleId":"role:Operator","snapshot":"s","changes":[{"name":"Edit","enabled":false}]}"#;
        assert!(decode(valid.as_bytes(), false).is_ok());
        for invalid in [
            valid.replace(
                "\"schemaVersion\":1",
                "\"schemaVersion\":1,\"schemaVersion\":1",
            ),
            valid.replace("\"enabled\":false", "\"enabled\":false,\"enabled\":true"),
            valid.replace("\"name\":\"Edit\"", "\"name\":\"Edit\",\"name\":\"Update\""),
            format!("{valid} {{}}"),
        ] {
            assert_eq!(
                decode(invalid.as_bytes(), false),
                Err(failure("invalid_request"))
            );
        }
        // The opt-in parser must not change the old serde_json last-key behavior.
        let legacy = valid.replace("\"enabled\":false", "\"enabled\":false,\"enabled\":true");
        let old: Value = serde_json::from_str(&legacy).unwrap();
        assert_eq!(old["changes"][0]["enabled"], true);
    }
}
