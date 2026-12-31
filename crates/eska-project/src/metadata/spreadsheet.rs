//! Shared semantic spreadsheet CLI used by the AI tools and direct callers.
use super::{Value, failure, json, read_bytes};
use eska_presentation::arguments::project::metadata::REQUEST_LIMIT_BYTES;
use eska_project_core::project::{
    ProjectType,
    metadata_model::ObjectId,
    metadata_workspace::{ProjectSession, SpreadsheetInspectionQuery},
};
use std::path::Path;

fn input(path: &Path, allowed: &[&str]) -> Result<Value, Value> {
    let bytes = read_bytes(path, REQUEST_LIMIT_BYTES)?;
    let value =
        eska_presentation::json::parse_unique(&bytes).map_err(|_| failure("invalid_request"))?;
    if value["schemaVersion"] != 1
        || value
            .as_object()
            .is_none_or(|map| map.keys().any(|key| !allowed.contains(&key.as_str())))
    {
        return Err(failure("invalid_request"));
    }
    Ok(value)
}

const fn is_external(project: &ProjectSession) -> bool {
    matches!(
        project.project().configuration().project_type(),
        ProjectType::Report | ProjectType::Processing
    )
}

pub(super) fn read(project: &ProjectSession, path: &Path) -> Result<Value, Value> {
    let mut query = input(
        path,
        &[
            "schemaVersion",
            "objectId",
            "view",
            "snapshot",
            "offset",
            "limit",
            "range",
            "query",
        ],
    )?;
    let map = query
        .as_object_mut()
        .ok_or_else(|| failure("invalid_request"))?;
    map.remove("schemaVersion");
    let id: ObjectId = serde_json::from_value(
        map.remove("objectId")
            .ok_or_else(|| failure("invalid_request"))?,
    )
    .map_err(|_| failure("invalid_request"))?;
    let request: SpreadsheetInspectionQuery =
        serde_json::from_value(query).map_err(|_| failure("invalid_request"))?;
    let result = project
        .spreadsheet_inspection(&id, is_external(project), &request)
        .map_err(crate::ide::authoring::object_failure)?;
    let mut value = json!(result);
    value["paths"] = json!(
        result
            .paths
            .iter()
            .map(|path| crate::ide::dto::path(path))
            .collect::<Vec<_>>()
    );
    Ok(value)
}

pub(super) fn edit(project: &mut ProjectSession, path: &Path, apply: bool) -> Result<Value, Value> {
    let fields = [
        "schemaVersion",
        "objectId",
        "operation",
        "cell",
        "snapshot",
        "text",
        "patch",
        "cells",
        "styles",
        "geometry",
        "regions",
        "outputSnapshot",
    ];
    let args = input(path, &fields[..fields.len() - usize::from(!apply)])?;
    let operation = args["operation"]
        .as_str()
        .ok_or_else(|| failure("invalid_request"))?;
    if args["snapshot"].as_str().is_none() || apply && args["outputSnapshot"].as_str().is_none() {
        return Err(failure("invalid_request"));
    }
    let external = is_external(project);
    if operation == "editRegions" {
        if external
            || ["cell", "text", "patch", "cells", "styles", "geometry"]
                .into_iter()
                .any(|k| args.get(k).is_some())
        {
            return Err(failure("invalid_request"));
        }
        let mut result = crate::ide::spreadsheet_regions(project, &args, apply)?;
        result["objectId"] = args["objectId"].clone();
        result["operation"] = args["operation"].clone();
        return Ok(result);
    }
    if args.get("regions").is_some() {
        return Err(failure("invalid_request"));
    }
    if operation == "configureGeometry" {
        if external
            || ["cell", "text", "patch", "cells", "styles"]
                .into_iter()
                .any(|k| args.get(k).is_some())
        {
            return Err(failure("invalid_request"));
        }
        let mut result = crate::ide::spreadsheet_geometry(project, &args, apply)?;
        result["objectId"] = args["objectId"].clone();
        result["operation"] = args["operation"].clone();
        return Ok(result);
    }
    if args.get("geometry").is_some() {
        return Err(failure("invalid_request"));
    }
    if operation == "defineStyles" {
        if external
            || args.get("cell").is_some()
            || args.get("text").is_some()
            || args.get("patch").is_some()
            || args.get("cells").is_some()
        {
            return Err(failure("invalid_request"));
        }
        let mut result = crate::ide::spreadsheet_styles(project, &args, apply)?;
        result["objectId"] = args["objectId"].clone();
        result["operation"] = args["operation"].clone();
        return Ok(result);
    }
    if args.get("styles").is_some() {
        return Err(failure("invalid_request"));
    }
    if operation == "insertCells" {
        if external
            || args.get("cell").is_some()
            || args.get("text").is_some()
            || args.get("patch").is_some()
        {
            return Err(failure("invalid_request"));
        }
        let mut result = crate::ide::spreadsheet_insert(project, &args, apply)?;
        result["objectId"] = args["objectId"].clone();
        result["operation"] = args["operation"].clone();
        return Ok(result);
    }
    if args.get("cells").is_some() {
        return Err(failure("invalid_request"));
    }
    let mut result = match operation {
        "text" if args.get("patch").is_none() => {
            crate::ide::spreadsheet_cell(project, &args, false, apply, external)
        }
        "format" if args.get("text").is_none() && !external => {
            crate::ide::spreadsheet_format(project, &args, apply)
        }
        _ => return Err(failure("invalid_request")),
    }?;
    result["objectId"] = args["objectId"].clone();
    result["operation"] = args["operation"].clone();
    result["cell"] = args["cell"].clone();
    Ok(result)
}

pub(super) fn create(
    project: &mut ProjectSession,
    path: &Path,
    apply: bool,
) -> Result<Value, Value> {
    let fields = ["schemaVersion", "spec", "prepared"];
    let args = input(path, &fields[..if apply { 3 } else { 2 }])?;
    crate::ide::spreadsheet_create(project, &args, apply)
}
