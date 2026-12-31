//! Shared semantic spreadsheet CLI used by the AI tools and direct callers.
use super::{Value, failure, json, read_bytes};
use eska_presentation::arguments::project::metadata::REQUEST_LIMIT_BYTES;
use eska_project_core::project::{
    ProjectType,
    metadata_model::ObjectId,
    metadata_workspace::{ProjectSession, SpreadsheetComparisonQuery, SpreadsheetInspectionQuery},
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

pub(super) fn compare(project: &ProjectSession, path: &Path) -> Result<Value, Value> {
    let mut args = input(
        path,
        &[
            "schemaVersion",
            "beforeObjectId",
            "afterObjectId",
            "beforeSnapshot",
            "afterSnapshot",
            "view",
            "offset",
            "limit",
        ],
    )?;
    args.as_object_mut()
        .ok_or_else(|| failure("invalid_request"))?
        .remove("schemaVersion");
    let query: SpreadsheetComparisonQuery =
        serde_json::from_value(args).map_err(|_| failure("invalid_request"))?;
    project
        .spreadsheet_comparison(&query, is_external(project))
        .map_err(crate::ide::authoring::object_failure)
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
        "drawings",
        "replace",
        "paint",
        "rename",
        "copy",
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
    let payload_fields: &[&str] = match operation {
        "copyRange" if !external => &["copy"],
        "renameLayout" if !external => &["rename"],
        "paintFormat" if !external => &["paint"],
        "replaceText" if !external => &["replace"],
        "defineDrawings" if !external => &["drawings"],
        "editRegions" if !external => &["regions"],
        "configureGeometry" if !external => &["geometry"],
        "defineStyles" if !external => &["styles"],
        "insertCells" if !external => &["cells"],
        "text" => &["cell", "text"],
        "format" if !external => &["cell", "patch"],
        _ => return Err(failure("invalid_request")),
    };
    if [
        "cell", "text", "patch", "cells", "styles", "geometry", "regions", "drawings", "replace",
        "paint", "rename", "copy",
    ]
    .into_iter()
    .any(|key| args.get(key).is_some() && !payload_fields.contains(&key))
    {
        return Err(failure("invalid_request"));
    }
    project.set_spreadsheet_history_enabled(false);
    let mut result = match operation {
        "copyRange" => crate::ide::spreadsheet_copy_range(project, &args, apply),
        "renameLayout" => crate::ide::spreadsheet_rename_layout(project, &args, apply),
        "paintFormat" => crate::ide::spreadsheet_paint_format(project, &args, apply),
        "replaceText" => crate::ide::spreadsheet_replace_text(project, &args, apply),
        "defineDrawings" => crate::ide::spreadsheet_drawings(project, &args, apply),
        "editRegions" => crate::ide::spreadsheet_regions(project, &args, apply),
        "configureGeometry" => crate::ide::spreadsheet_geometry(project, &args, apply),
        "defineStyles" => crate::ide::spreadsheet_styles(project, &args, apply),
        "insertCells" => crate::ide::spreadsheet_insert(project, &args, apply),
        "text" => crate::ide::spreadsheet_cell(project, &args, false, apply, external),
        "format" => crate::ide::spreadsheet_format(project, &args, apply),
        _ => unreachable!("operation was validated above"),
    }?;
    result["objectId"] = args["objectId"].clone();
    result["operation"] = args["operation"].clone();
    if payload_fields.contains(&"cell") {
        result["cell"] = args["cell"].clone();
    }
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
