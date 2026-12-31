//! Generation-checked metadata queries and explicit refresh commit boundaries.

use super::{
    authoring::form_operation_minor,
    dto,
    envelope::{domain, error},
    errors, params,
    server::{ProjectState, Server},
};
use eska_project_core::project::{
    configurator::TreeOptions,
    metadata_model::{NodeId, ObjectId},
    metadata_workspace::{
        ProjectSession, SpreadsheetCellCursor, WorkspaceError,
        search::{IndexFailure, SearchOptions},
    },
};
use serde::Deserialize;
use serde_json::{Value, json};

#[cfg(test)]
mod form_contract;

/// Source mutations share write permission and late-cancellation policy across the transport.
pub(super) fn writes(method: &str) -> bool {
    super::resource_import::method(method)
        .is_some_and(|(_, action)| action == super::resource_import::Action::Apply)
        || matches!(
            method,
            "metadata/updateProperty"
                | "metadata/undoProperty"
                | "metadata/renameApply"
                | "metadata/roleRightsApply"
                | "metadata/roleRestrictionApply"
                | "metadata/styleColorOverrideApply"
                | "metadata/styleFontHeightOverrideApply"
                | "metadata/spreadsheetCellApply"
                | "metadata/spreadsheetFormatApply"
                | "metadata/spreadsheetCreateApply"
                | "metadata/spreadsheetInsertApply"
                | "metadata/spreadsheetReplaceTextApply"
                | "metadata/spreadsheetPaintFormatApply"
                | "metadata/spreadsheetCopyRangeApply"
                | "metadata/spreadsheetRenameLayoutApply"
                | "metadata/spreadsheetHistoryApply"
                | "metadata/spreadsheetDrawingsApply"
                | "metadata/spreadsheetRegionsApply"
                | "metadata/spreadsheetGeometryApply"
                | "metadata/spreadsheetStylesApply"
                | "metadata/externalSpreadsheetCellApply"
                | "metadata/applyXdtoEdit"
                | "metadata/predefinedMoveApply"
                | "metadata/create"
                | "metadata/applyObject"
                | "metadata/applyFormEdit"
                | "metadata/replayFormEdit"
        )
}

/// Recognize request-only methods before validating metadata parameters.
pub(super) fn is_method(method: &str) -> bool {
    if style_color_method(method)
        || restriction_edit_method(method)
        || super::resource_import::method(method).is_some()
    {
        return true;
    }
    matches!(
        method,
        "metadata/roleRights"
            | "metadata/roleDirectRelations"
            | "metadata/roleRightsPreview"
            | "metadata/roleRightsApply"
            | "metadata/spreadsheetCell"
            | "metadata/spreadsheetCells"
            | "metadata/spreadsheetLayout"
            | "metadata/spreadsheetReferences"
            | "metadata/spreadsheetDiagnostics"
            | "metadata/spreadsheetReplaceTextPreview"
            | "metadata/spreadsheetPaintFormatPreview"
            | "metadata/spreadsheetCopyRangePreview"
            | "metadata/spreadsheetRenameLayoutPreview"
            | "metadata/spreadsheetHistoryPreview"
            | "metadata/spreadsheetReplaceTextApply"
            | "metadata/spreadsheetPaintFormatApply"
            | "metadata/spreadsheetCopyRangeApply"
            | "metadata/spreadsheetRenameLayoutApply"
            | "metadata/spreadsheetHistoryApply"
            | "metadata/spreadsheetDrawingsPreview"
            | "metadata/spreadsheetDrawingsApply"
            | "metadata/spreadsheetRegionsPreview"
            | "metadata/spreadsheetRegionsApply"
            | "metadata/spreadsheetGeometryPreview"
            | "metadata/spreadsheetGeometryApply"
            | "metadata/spreadsheetStylesPreview"
            | "metadata/spreadsheetStylesApply"
            | "metadata/spreadsheetInsertPreview"
            | "metadata/spreadsheetInsertApply"
            | "metadata/spreadsheetCreatePreview"
            | "metadata/spreadsheetCreateApply"
            | "metadata/spreadsheetFormatPreview"
            | "metadata/spreadsheetFormatApply"
            | "metadata/externalSpreadsheetLayout"
            | "metadata/spreadsheetPictures"
            | "metadata/externalSpreadsheetPictures"
            | "metadata/spreadsheetCellPreview"
            | "metadata/spreadsheetCellApply"
            | "metadata/externalSpreadsheetCell"
            | "metadata/externalSpreadsheetCells"
            | "metadata/externalSpreadsheetCellPreview"
            | "metadata/externalSpreadsheetCellApply"
            | "metadata/support"
            | "metadata/propertyEditing"
            | "metadata/propertyTypeChoices"
            | "metadata/propertyReferenceChoices"
            | "metadata/propertyValueChoices"
            | "metadata/previewProperty"
            | "metadata/updateProperty"
            | "metadata/undoProperty"
            | "metadata/renamePreview"
            | "metadata/xdtoTypes"
            | "metadata/previewXdtoEdit"
            | "metadata/predefinedMoveTargets"
            | "metadata/predefinedMovePreview"
            | "metadata/renameApply"
            | "metadata/applyXdtoEdit"
            | "metadata/predefinedMoveApply"
            | "metadata/creationSchema"
            | "metadata/previewCreate"
            | "metadata/create"
            | "metadata/documentFormWizard"
            | "metadata/objectSchema"
            | "metadata/previewObject"
            | "metadata/applyObject"
            | "metadata/formEditSchema"
            | "metadata/formEditHistory"
            | "metadata/formClipboard"
            | "metadata/previewFormEdit"
            | "metadata/applyFormEdit"
            | "metadata/replayFormEdit"
            | "metadata/supportFiles"
            | "metadata/supportObjects"
            | "metadata/root"
            | "metadata/children"
            | "metadata/get"
            | "metadata/properties"
            | "metadata/source"
            | "metadata/search"
            | "metadata/reveal"
            | "metadata/revealSource"
            | "metadata/sourceLabels"
            | "metadata/refresh"
            | "metadata/index"
            | "metadata/indexErrors"
    )
}

impl Server {
    /// Resolve context, enforce recovery state, then expose only current-generation data.
    pub(super) fn metadata(
        &mut self,
        method: &str,
        args: &Value,
        events: &mut Vec<Value>,
    ) -> Result<Value, Value> {
        let input: params::Context = params::decode(args)?;
        check_client_version(self.client_minor, method, args)?;

        if self
            .session
            .as_ref()
            .is_none_or(|session| session.id != input.session_id)
        {
            return Err(domain(
                "unknown_session",
                json!({"sessionId": input.session_id}),
            ));
        }
        params::counter(&input.generation)?;
        let session = self.session.as_mut().ok_or_else(|| error(-32603))?;
        let state = session
            .projects
            .iter_mut()
            .find(|state| state.id == input.project_id)
            .ok_or_else(|| domain("unknown_project", json!({"projectId":input.project_id})))?;
        if state.inactive.is_some() {
            return Err(domain("project_inactive", json!({"projectId":state.id})));
        }
        let project = session
            .workspace
            .project_mut(&state.scope)
            .map_err(|failure| errors::workspace(&failure))?;
        let result = if style_color_method(method) {
            style_color_request(
                project,
                state,
                &session.id,
                method,
                args,
                events,
                self.property_editing,
            )
        } else if role_method(method) || restriction_edit_method(method) {
            check_pair_edit_access(self.property_editing, read_role_method(method))?;
            let context = (&self.labels, session.id.as_str());
            role_request(context, project, state, (method, args), events)
        } else if let Some(action) = super::resource_import::method(method) {
            let access = check_resource_access(
                self.property_editing,
                action.1,
                project,
                state,
                method,
                args,
            );
            access.and_then(|()| {
                session
                    .resource_import
                    .request(action, args, &session.id, state, project, events)
            })
        } else if method == "metadata/children" {
            check_metadata_request(project, state, method, args).and_then(|()| {
                metadata_children(&self.labels, project, args, self.property_editing)
            })
        } else {
            metadata_request(
                &self.labels,
                (self.client_minor, self.property_editing),
                (method, args),
                &session.id,
                state,
                project,
                events,
            )
        };
        result
            .and_then(|mut result| {
                constrain_writable(
                    &mut result,
                    method,
                    self.client_minor,
                    self.property_editing,
                );
                if method == "metadata/formEditSchema"
                    && let Some(items) = style_items(
                        project,
                        session
                            .activity
                            .as_ref()
                            .map(|activity| &activity.snapshot.state),
                        args,
                    )?
                {
                    result["styleItems"] = items;
                }
                constrain_schema(
                    &mut result,
                    method,
                    self.client_minor,
                    self.property_editing,
                );
                attach_context(&mut result, &session.id, state, project.generation());
                Ok(result)
            })
            .map_err(|failure| metadata_context_error(failure, &session.id, state, project))
    }
}

fn metadata_context_error(
    mut failure: Value,
    session_id: &str,
    state: &ProjectState,
    project: &ProjectSession,
) -> Value {
    if let Some(data) = failure.get_mut("data") {
        data["sessionId"] = json!(session_id);
        data["projectId"] = json!(state.id);
        data["generation"] = json!(project.generation().to_string());
    }
    failure
}

fn attach_context(result: &mut Value, session_id: &str, state: &ProjectState, generation: u64) {
    result["sessionId"] = json!(session_id);
    result["projectId"] = json!(state.id);
    result["generation"] = json!(generation.to_string());
    result["eventSequence"] = json!(state.event.to_string());
}

fn style_items(
    project: &ProjectSession,
    activity: Option<&eska_project_core::project::activity::State>,
    args: &Value,
) -> Result<Option<Value>, Value> {
    if !args
        .get("includeStyleItems")
        .map(params::decode::<bool>)
        .transpose()?
        .unwrap_or_default()
    {
        return Ok(None);
    }
    let application = args
        .get("application")
        .map(params::decode::<String>)
        .transpose()?;
    if application.as_ref().is_some_and(String::is_empty) {
        return Err(error(-32602));
    }
    let form = params::decode(&args["form"])?;
    let items = project
        .form_style_items(&form, application.as_deref(), activity)
        .map_err(super::forms::preview_error)?;
    Ok(Some(json!(items)))
}

fn check_resource_access(
    property_editing: bool,
    action: super::resource_import::Action,
    project: &ProjectSession,
    state: &ProjectState,
    method: &str,
    args: &Value,
) -> Result<(), Value> {
    use super::resource_import::Action::{Close, Info, Languages};
    if !property_editing && !matches!(action, Info | Languages) {
        return Err(domain(
            "property_read_only",
            json!({"reason":"client_read_only"}),
        ));
    }
    if action == Close {
        Ok(())
    } else {
        check_metadata_request(project, state, method, args)
    }
}

fn check_pair_edit_access(writable: bool, read_only_request: bool) -> Result<(), Value> {
    if !writable && !read_only_request {
        return Err(domain(
            "property_read_only",
            json!({"reason":"client_read_only"}),
        ));
    }
    Ok(())
}

fn read_role_method(method: &str) -> bool {
    matches!(
        method,
        "metadata/roleRights" | "metadata/roleDirectRelations"
    )
}

fn role_method(method: &str) -> bool {
    read_role_method(method)
        || matches!(
            method,
            "metadata/roleRightsPreview" | "metadata/roleRightsApply"
        )
}

fn restriction_edit_method(method: &str) -> bool {
    matches!(
        method,
        "metadata/roleRestrictionPreview" | "metadata/roleRestrictionApply"
    )
}

fn style_color_method(method: &str) -> bool {
    matches!(
        method,
        "metadata/styleColorOverride"
            | "metadata/styleColorOverrides"
            | "metadata/styleColorOverridePreview"
            | "metadata/styleColorOverrideApply"
            | "metadata/styleFontHeightOverride"
            | "metadata/styleFontHeightOverridePreview"
            | "metadata/styleFontHeightOverrideApply"
    )
}

fn constrain_writable(result: &mut Value, method: &str, minor: u32, writable: bool) {
    if !writable && has_writable_field(method) {
        result["writable"] = json!(false);
    }
    if matches!(
        method,
        "metadata/spreadsheetLayout" | "metadata/externalSpreadsheetLayout"
    ) && (!writable || minor < 146)
    {
        result["formatWritable"] = json!(false);
    }
}

fn has_writable_field(method: &str) -> bool {
    matches!(
        method,
        "metadata/roleRights"
            | "metadata/styleColorOverride"
            | "metadata/styleFontHeightOverride"
            | "metadata/spreadsheetCell"
            | "metadata/spreadsheetCells"
            | "metadata/spreadsheetLayout"
            | "metadata/externalSpreadsheetLayout"
            | "metadata/externalSpreadsheetCell"
            | "metadata/externalSpreadsheetCells"
            | "metadata/documentSpreadsheetTemplate"
            | "metadata/reportSpreadsheetTemplate"
            | "metadata/dataProcessorSpreadsheetTemplate"
            | "metadata/dataProcessorTextTemplate"
            | "metadata/reportTextTemplate"
            | "metadata/reportBinaryTemplate"
            | "metadata/externalSpreadsheetTemplate"
            | "metadata/xdtoTypes"
            | "metadata/wsReference"
            | "metadata/commonPicture"
            | "metadata/externalTextTemplate"
            | "metadata/externalBinaryTemplate"
            | "metadata/commonTextTemplate"
            | "metadata/commonHtmlTemplate"
            | "metadata/externalHtmlTemplate"
            | "metadata/dataProcessorHtmlTemplate"
    )
}

fn spreadsheet_minor(method: &str) -> Option<u32> {
    match method {
        "metadata/spreadsheetDiagnostics" => Some(154),
        "metadata/spreadsheetReferences" => Some(153),
        "metadata/spreadsheetHistoryPreview" | "metadata/spreadsheetHistoryApply" => Some(157),
        "metadata/spreadsheetCopyRangePreview" | "metadata/spreadsheetCopyRangeApply" => Some(159),
        "metadata/spreadsheetRenameLayoutPreview" | "metadata/spreadsheetRenameLayoutApply" => {
            Some(158)
        }
        "metadata/spreadsheetPaintFormatPreview" | "metadata/spreadsheetPaintFormatApply" => {
            Some(156)
        }
        "metadata/spreadsheetReplaceTextPreview" | "metadata/spreadsheetReplaceTextApply" => {
            Some(155)
        }
        "metadata/spreadsheetDrawingsPreview" | "metadata/spreadsheetDrawingsApply" => Some(152),
        "metadata/spreadsheetRegionsPreview" | "metadata/spreadsheetRegionsApply" => Some(151),
        "metadata/spreadsheetGeometryPreview" | "metadata/spreadsheetGeometryApply" => Some(150),
        "metadata/spreadsheetStylesPreview" | "metadata/spreadsheetStylesApply" => Some(149),
        "metadata/spreadsheetInsertPreview" | "metadata/spreadsheetInsertApply" => Some(148),
        "metadata/spreadsheetCreatePreview" | "metadata/spreadsheetCreateApply" => Some(147),
        "metadata/spreadsheetFormatPreview" | "metadata/spreadsheetFormatApply" => Some(146),
        "metadata/spreadsheetPictures" | "metadata/externalSpreadsheetPictures" => Some(145),
        "metadata/spreadsheetLayout" | "metadata/externalSpreadsheetLayout" => Some(144),
        _ => None,
    }
}
fn required_minor(method: &str, args: &Value) -> u32 {
    if let Some(minor) = spreadsheet_minor(method) {
        return minor;
    }
    match method {
        "metadata/documentFormWizard" => 114,
        "metadata/styleFontHeightOverride"
        | "metadata/styleFontHeightOverridePreview"
        | "metadata/styleFontHeightOverrideApply" => 120,
        "metadata/styleColorOverrides" if args.get("includeFontHeights").is_some() => 120,
        "metadata/styleColorOverrides" => 116,
        method if style_color_method(method) => 115,
        "metadata/previewObject" | "metadata/applyObject"
            if args["request"]["operation"] == "create-document-form"
                || args["prepared"]["request"]["operation"] == "create-document-form" =>
        {
            114
        }
        "metadata/objectSchema"
        | "metadata/previewObject"
        | "metadata/applyObject"
        | "metadata/formEditSchema"
        | "metadata/previewFormEdit"
        | "metadata/applyFormEdit" => 49,
        "metadata/formEditHistory" | "metadata/replayFormEdit" => 52,
        "metadata/formClipboard" => 58,
        "metadata/creationSchema" | "metadata/previewCreate" | "metadata/create" => 48,
        "metadata/revealSource" => 24,
        "metadata/sourceLabels" => 54,
        "metadata/supportObjects" => 25,
        "metadata/renamePreview" | "metadata/renameApply" => 9,
        "metadata/predefinedMoveTargets"
        | "metadata/predefinedMovePreview"
        | "metadata/predefinedMoveApply" => 65,
        "metadata/roleDirectRelations" => 119,
        method if restriction_edit_method(method) => 118,
        "metadata/roleRights" if args["includeRestrictions"] == true => 117,
        method if role_method(method) => 86,
        "metadata/externalSpreadsheetCells"
        | "metadata/externalSpreadsheetCell"
        | "metadata/externalSpreadsheetCellPreview"
        | "metadata/externalSpreadsheetCellApply" => 92,
        "metadata/spreadsheetCells"
        | "metadata/spreadsheetCell"
        | "metadata/spreadsheetCellPreview"
        | "metadata/spreadsheetCellApply"
            if args["objectId"].as_str().is_some_and(|id| {
                id.starts_with("data-processor:") && id.contains("/template:")
            }) =>
        {
            90
        }
        "metadata/spreadsheetCells"
        | "metadata/spreadsheetCell"
        | "metadata/spreadsheetCellPreview"
        | "metadata/spreadsheetCellApply"
            if args["objectId"]
                .as_str()
                .is_some_and(|id| id.starts_with("report:") && id.contains("/template:")) =>
        {
            88
        }
        "metadata/spreadsheetCells"
        | "metadata/spreadsheetCell"
        | "metadata/spreadsheetCellPreview"
        | "metadata/spreadsheetCellApply"
            if args["objectId"]
                .as_str()
                .is_some_and(|id| id.starts_with("document:") && id.contains("/template:")) =>
        {
            87
        }
        "metadata/spreadsheetCells" => 83,
        "metadata/spreadsheetCell"
        | "metadata/spreadsheetCellPreview"
        | "metadata/spreadsheetCellApply" => 82,
        "metadata/xdtoTypes" | "metadata/previewXdtoEdit" | "metadata/applyXdtoEdit" => 68,
        "metadata/propertyReferenceChoices" => 7,
        "metadata/propertyValueChoices" => 8,
        "metadata/htmlTemplateCreateLanguages" => 73,
        "metadata/htmlTemplateImportBegin" if args.get("name").is_some() => 73,
        "metadata/binaryTemplateImportBegin" if args.get("name").is_some() => 75,
        "metadata/spreadsheetTemplateImportBegin" if args.get("name").is_some() => 81,
        "metadata/documentSpreadsheetTemplateImportBegin" if args.get("name").is_some() => 85,
        "metadata/dataProcessorHtmlTemplateImportBegin" if args.get("name").is_some() => 109,
        "metadata/dataProcessorTextTemplateImportBegin" if args.get("name").is_some() => 106,
        "metadata/documentTextTemplateImportBegin"
        | "metadata/documentBinaryTemplateImportBegin"
            if args.get("name").is_some() =>
        {
            104
        }
        _ => super::resource_import::method(method).map_or(0, |(kind, _)| kind.api_minor()),
    }
}

fn check_form_control_versions(minor: u32, method: &str, args: &Value) -> Result<(), Value> {
    // Only CLI discovery advertises this field. Keep the negotiated RPC contract closed.
    let operations = match method {
        "metadata/previewFormEdit" => &args["request"]["operations"],
        "metadata/applyFormEdit" => &args["prepared"]["request"]["operations"],
        _ => &Value::Null,
    };
    if operations.as_array().is_some_and(|items| {
        items
            .iter()
            .any(|item| item.get("requireExisting").is_some())
    }) {
        return Err(error(-32602));
    }
    for (flag, operation) in [
        ("includeUseAlways", "setUseAlways"),
        ("includeChoiceLinks", "setChoiceLinkSource"),
        ("includeChoiceLinks", "removeChoiceLink"),
        ("includeChoiceLinkAdds", "addChoiceLink"),
    ] {
        if minor < form_operation_minor(operation)
            && (method == "metadata/formEditSchema" && args.get(flag).is_some()
                || operations
                    .as_array()
                    .is_some_and(|ops| ops.iter().any(|op| op["kind"] == operation)))
        {
            return Err(error(-32602));
        }
    }
    Ok(())
}

fn special_creation_type(value: &Value) -> bool {
    matches!(value["kind"].as_str(), Some("uuid" | "valueStorage"))
}

fn check_named_creation_versions(minor: u32, method: &str, args: &Value) -> Result<(), Value> {
    if minor < super::REGISTER_FIELD_DISCOVERY_MINOR
        && method == "metadata/creationSchema"
        && args.get("allKinds").is_some()
    {
        return Err(error(-32602));
    }
    if minor < 133
        && matches!(method, "metadata/previewCreate" | "metadata/create")
        && [&args["request"], &args["prepared"]["request"]]
            .iter()
            .any(|request| {
                request["types"]
                    .as_array()
                    .is_some_and(|types| types.iter().any(special_creation_type))
            })
    {
        return Err(error(-32602));
    }
    if minor < 131
        && ((method == "metadata/creationSchema" && args.get("kind").is_some())
            || (matches!(method, "metadata/previewCreate" | "metadata/create")
                && (args["request"]["kind"] == "dimension"
                    || args["prepared"]["request"]["kind"] == "dimension")))
    {
        return Err(error(-32602));
    }
    if minor < 132 {
        let register_attribute = |request: &Value| {
            request["kind"] == "attribute"
                && request["owner"].as_str().is_some_and(|owner| {
                    owner.starts_with("information-register:")
                        || owner.starts_with("accumulation-register:")
                })
        };
        if (method == "metadata/creationSchema" && register_attribute(args))
            || (matches!(method, "metadata/previewCreate" | "metadata/create")
                && (register_attribute(&args["request"])
                    || register_attribute(&args["prepared"]["request"])))
        {
            return Err(error(-32602));
        }
    }
    Ok(())
}

fn check_client_version(minor: u32, method: &str, args: &Value) -> Result<(), Value> {
    if minor < 54 && is_standard_node(&args["node"]) {
        return Err(error(-32602));
    }
    check_named_creation_versions(minor, method, args)?;
    let required = required_minor(method, args);
    if minor < 50
        && (args["request"]["operation"] == "create-module"
            || args["prepared"]["request"]["operation"] == "create-module")
    {
        return Err(error(-32602));
    }
    if minor < required {
        return Err(error(-32601));
    }
    if minor < 53
        && (method == "metadata/previewFormEdit" && args.get("includeDraft").is_some()
            || method == "metadata/applyFormEdit" && args.get("steps").is_some())
    {
        return Err(error(-32602));
    }
    check_form_control_versions(minor, method, args)?;
    if minor < 59
        && matches!(
            method,
            "metadata/previewFormEdit" | "metadata/applyFormEdit"
        )
    {
        let operations = if method == "metadata/previewFormEdit" {
            &args["request"]["operations"]
        } else {
            &args["prepared"]["request"]["operations"]
        };
        if operations.as_array().is_some_and(|items| {
            items.iter().any(|item| match item["kind"].as_str() {
                Some(kind) if minor < form_operation_minor(kind) => true,
                Some("addDefinition") => item.get("table").is_some(),
                Some("setConditionalAppearance") => {
                    minor < 52
                        && item["rules"].as_array().is_some_and(|rules| {
                            rules
                                .iter()
                                .any(|rule| extended_conditions(&rule["conditions"]))
                        })
                }
                _ => false,
            })
        }) {
            return Err(error(-32602));
        }
    }
    if minor < 128
        && ((matches!(
            method,
            "metadata/previewProperty" | "metadata/updateProperty"
        ) && matches!(
            args["change"]["kind"].as_str(),
            Some("addChoiceLink" | "removeChoiceLink")
        )) || (method == "metadata/propertyReferenceChoices"
            && args["path"].as_array().is_some_and(|path| path.len() == 1)
            && args["path"][0]["key"]["name"] == "ChoiceParameterLinks"))
    {
        return Err(error(-32602));
    }
    if minor < 49
        && matches!(
            method,
            "metadata/previewProperty" | "metadata/updateProperty"
        )
        && matches!(
            args["change"]["kind"].as_str(),
            Some("references" | "types")
        )
    {
        return Err(error(-32602));
    }
    Ok(())
}

fn extended_conditions(conditions: &Value) -> bool {
    conditions.as_array().is_some_and(|items| {
        items.iter().any(|item| {
            matches!(
                item["operator"].as_str(),
                Some("InList" | "NotInList" | "InListByHierarchy" | "NotInListByHierarchy")
            ) || matches!(item["operand"]["kind"].as_str(), Some("date" | "values"))
                || extended_conditions(&item["items"])
        })
    })
}

#[cfg(test)]
#[test]
fn table_parts_and_nested_columns_are_negotiated_for_preview_and_apply() {
    for operation in [
        json!({"kind":"addTablePart","table":{"kind":"element","id":1},"part":"ContextMenu","name":"RowsMenu"}),
        json!({"kind":"addDefinition","section":"attribute","parent":{"kind":"attribute","name":"Object"},"table":"Object.Rows","name":"Kind"}),
    ] {
        let preview = json!({"request":{"operations":[operation]}});
        let apply = json!({"prepared":preview});
        for (method, args) in [
            ("metadata/previewFormEdit", &preview),
            ("metadata/applyFormEdit", &apply),
        ] {
            assert_eq!(check_client_version(58, method, args), Err(error(-32602)));
            assert!(check_client_version(59, method, args).is_ok());
        }
    }
    assert!(
        check_client_version(
            58,
            "metadata/previewFormEdit",
            &json!({"request":{"operations":[{"kind":"addDefinition","section":"attribute","name":"Kind"}]}}),
        )
        .is_ok()
    );
    let schema = json!({
        "nodes":[{"tableParts":["ContextMenu"],"ungroup":true},{"tablePart":"AutoCommandBar"}],
        "additionalColumns":true,
    });
    let mut legacy = schema.clone();
    constrain_schema(&mut legacy, "metadata/formEditSchema", 58, true);
    assert_eq!(legacy, json!({"nodes":[{"ungroup":true},{}]}));
    let mut current = schema.clone();
    constrain_schema(&mut current, "metadata/formEditSchema", 59, true);
    assert_eq!(current, schema);
}

fn constrain_form_appearance(result: &mut Value, minor: u32) {
    let Some(result) = result.as_object_mut() else {
        return;
    };
    result.remove("dynamicListAppearance");
    result.remove("typeOptions");
    result.remove("typeOptionsHash");
    if minor < 51 {
        for key in [
            "conditionalAppearance",
            "propertyCaptions",
            "choiceCaptions",
        ] {
            result.remove(key);
        }
    } else if let Some(Value::Object(appearance)) = result.get_mut("conditionalAppearance") {
        if let Some(Value::Array(comparisons)) = appearance.get_mut("comparisons") {
            comparisons.retain(|item| item["usesList"] != true);
            for item in comparisons.iter_mut().filter_map(Value::as_object_mut) {
                item.remove("usesList");
            }
        }
        if let Some(Value::Array(rules)) = appearance.get_mut("rules") {
            for rule in rules {
                if extended_conditions(&rule["conditions"]) {
                    rule["conditions"] = Value::Null;
                }
            }
        }
    }
}

fn constrain_creation_schema(result: &mut Value, minor: u32, writable: bool) {
    if !writable && let Some(fields) = result.as_object_mut() {
        fields.remove("requestSchemas");
    }
    if !writable && result.get("availableKinds").is_some() {
        result["availableKinds"] = json!([]);
        if let Some(options) = result["kindOptions"].as_array_mut() {
            for option in options {
                option["writable"] = json!(false);
                if let Some(fields) = option.as_object_mut() {
                    fields.remove("requestSchemaPointer");
                }
            }
        }
    }

    if minor < 133
        && let Some(choices) = result
            .get_mut("capabilities")
            .and_then(|caps| caps.get_mut("primitiveTypes"))
            .and_then(Value::as_array_mut)
    {
        choices.retain(|choice| !special_creation_type(&choice["default"]));
    }
}

fn constrain_form_nodes(result: &mut Value, method: &str, minor: u32, writable: bool) {
    const PROPERTY_REASON_MINOR: u32 = 134;
    if minor >= PROPERTY_REASON_MINOR && writable {
        return;
    }
    let nodes = match method {
        "metadata/previewFormEdit" => result
            .get_mut("draft")
            .and_then(|draft| draft.get_mut("nodes")),
        "metadata/formEditSchema" => result.get_mut("nodes"),
        _ => None,
    };
    let Some(nodes) = nodes.and_then(Value::as_array_mut) else {
        return;
    };
    for node in nodes.iter_mut().filter_map(Value::as_object_mut) {
        if minor < 59 || !writable {
            node.remove("tableParts");
            node.remove("tablePart");
        }
        if minor < 58 || !writable {
            node.remove("ungroup");
        }
        if let Some(fields) = node.get_mut("properties").and_then(Value::as_array_mut) {
            for field in fields {
                if !writable {
                    field["writable"] = json!(false);
                }
                if minor < PROPERTY_REASON_MINOR
                    && let Some(row) = field.as_object_mut()
                {
                    row.remove("reason");
                }
            }
        }
    }
}

fn constrain_schema(result: &mut Value, method: &str, minor: u32, writable: bool) {
    if method == "metadata/creationSchema" {
        constrain_creation_schema(result, minor, writable);
    }
    if method == "metadata/formEditSchema"
        && !writable
        && let Some(fields) = result.as_object_mut()
    {
        fields.remove("useAlwaysPaths");
        fields.remove("listUseAlwaysPaths");
    }
    if method == "metadata/documentFormWizard" && !writable {
        result["supported"] = json!(false);
    }
    constrain_form_nodes(result, method, minor, writable);
    if method == "metadata/formEditSchema"
        && (minor < 59 || !writable)
        && let Some(fields) = result.as_object_mut()
    {
        fields.remove("additionalColumns");
    }
    if minor < 54
        && let Some(nodes) = result.get_mut("nodes").and_then(Value::as_array_mut)
    {
        nodes.retain(|node| !is_standard_node(&node["id"]));
    }
    if minor < 52 && method == "metadata/formEditSchema" {
        constrain_form_appearance(result, minor);
    }
    if method == "metadata/objectSchema"
        && (minor < 50 || !writable)
        && let Some(result) = result.as_object_mut()
    {
        result.remove("moduleOptions");
        result.remove("moduleRoles");
        if let Some(schemas) = result
            .get_mut("requestSchemas")
            .and_then(Value::as_object_mut)
        {
            schemas.remove("create-module");
            schemas.remove("create-document-form");
        }
        if let Some(presets) = result
            .get_mut("documentFormWizard")
            .and_then(|wizard| wizard.get_mut("presets"))
            .and_then(Value::as_array_mut)
        {
            for preset in presets {
                preset["supported"] = json!(false);
            }
        }
    }
    if !writable {
        match method {
            "metadata/creationSchema" | "metadata/formEditSchema" => {
                result["writable"] = json!(false);
            }
            "metadata/objectSchema" => result["operations"] = json!([]),
            _ => (),
        }
    }
    let schema = if method == "metadata/propertyEditing" {
        Some(result)
    } else {
        result.get_mut("editing")
    };
    if let Some(schema) = schema {
        if !writable && let Some(schema) = schema.as_object_mut() {
            schema.remove("choiceLinkList");
            // Legacy writable describes the source, independently of this connection's opt-in.
            if let Some(fields) = schema.get_mut("fields").and_then(Value::as_array_mut) {
                for field in fields {
                    if let Some(discovery) = field.get_mut("discovery") {
                        discovery["status"] = json!("readOnly");
                    }
                }
            }
        }
        if minor < 9
            && let Some(schema) = schema.as_object_mut()
        {
            for key in ["renameAvailable", "undoRename", "redoRename"] {
                schema.remove(key);
            }
        }
        if minor < 65
            && let Some(schema) = schema.as_object_mut()
        {
            schema.remove("predefinedMoveAvailable");
        }
        // The property field set is independent of subsequent error-only API additions.
        if minor < 135 {
            super::editing::retain_legacy_fields(schema, minor);
        }
    }
}

fn spreadsheet_read_request(
    project: &mut ProjectSession,
    method: &str,
    args: &Value,
    access: (u32, bool),
) -> Option<Result<Value, Value>> {
    let result = match method {
        "metadata/spreadsheetReferences" | "metadata/spreadsheetDiagnostics" => {
            spreadsheet_inspection_page(project, args, method == "metadata/spreadsheetReferences")
        }
        "metadata/spreadsheetPictures"
        | "metadata/externalSpreadsheetPictures"
        | "metadata/spreadsheetLayout"
        | "metadata/externalSpreadsheetLayout" => {
            spreadsheet_projection(project, method, args, access)
        }
        "metadata/spreadsheetCells" | "metadata/externalSpreadsheetCells" => {
            spreadsheet_cells(project, args, method == "metadata/externalSpreadsheetCells")
        }
        "metadata/spreadsheetCell" | "metadata/externalSpreadsheetCell" => spreadsheet_cell(
            project,
            args,
            true,
            false,
            method == "metadata/externalSpreadsheetCell",
        ),
        _ => return None,
    };
    Some(result)
}

/// Recovery refresh skips stale-generation checks only for the exact root node.
fn metadata_request(
    labels: &dto::Labels,
    (minor, writable): (u32, bool),
    (method, args): (&str, &Value),
    session: &str,
    state: &mut ProjectState,
    project: &mut ProjectSession,
    events: &mut Vec<Value>,
) -> Result<Value, Value> {
    check_metadata_request(project, state, method, args)?;
    project.set_spreadsheet_history_enabled(minor >= 157 && writable);
    if let Some(result) = spreadsheet_read_request(project, method, args, (minor, writable)) {
        return result;
    }
    match method {
        "metadata/spreadsheetCellPreview" => spreadsheet_cell(project, args, false, false, false),
        "metadata/externalSpreadsheetCellPreview" => {
            spreadsheet_cell(project, args, false, false, true)
        }
        "metadata/spreadsheetCreatePreview"
        | "metadata/spreadsheetFormatPreview"
        | "metadata/spreadsheetInsertPreview"
        | "metadata/spreadsheetReplaceTextPreview"
        | "metadata/spreadsheetPaintFormatPreview"
        | "metadata/spreadsheetCopyRangePreview"
        | "metadata/spreadsheetRenameLayoutPreview"
        | "metadata/spreadsheetHistoryPreview"
        | "metadata/spreadsheetDrawingsPreview"
        | "metadata/spreadsheetRegionsPreview"
        | "metadata/spreadsheetGeometryPreview"
        | "metadata/spreadsheetStylesPreview" => {
            check_pair_edit_access(writable, false)?;
            spreadsheet_mutation(project, method, args, false)
        }
        "metadata/spreadsheetCellApply"
        | "metadata/externalSpreadsheetCellApply"
        | "metadata/spreadsheetFormatApply"
        | "metadata/spreadsheetCreateApply"
        | "metadata/spreadsheetInsertApply"
        | "metadata/spreadsheetReplaceTextApply"
        | "metadata/spreadsheetPaintFormatApply"
        | "metadata/spreadsheetCopyRangeApply"
        | "metadata/spreadsheetRenameLayoutApply"
        | "metadata/spreadsheetHistoryApply"
        | "metadata/spreadsheetDrawingsApply"
        | "metadata/spreadsheetRegionsApply"
        | "metadata/spreadsheetGeometryApply"
        | "metadata/spreadsheetStylesApply" => {
            spreadsheet_apply_request(session, state, project, (method, args), events)
        }

        "metadata/propertyEditing"
        | "metadata/propertyTypeChoices"
        | "metadata/propertyReferenceChoices"
        | "metadata/propertyValueChoices"
        | "metadata/previewProperty" => super::editing::query(labels, project, method, args, minor),
        "metadata/updateProperty" | "metadata/undoProperty" => update_property(
            labels,
            session,
            state,
            project,
            (method, args),
            minor,
            events,
        ),
        "metadata/xdtoTypes" => {
            let id = params::decode(&args["objectId"])?;
            let info = project.xdto_types(&id).map_err(super::editing::failure)?;
            let mut result = json!(info);
            result["paths"] = json!(info.source_paths.each_ref().map(|path| dto::path(path)));
            Ok(result)
        }
        "metadata/previewXdtoEdit" | "metadata/applyXdtoEdit" => {
            xdto_edit(session, state, project, method, args, events)
        }
        "metadata/renamePreview" => super::renaming::preview(project, args),
        "metadata/predefinedMoveTargets" | "metadata/predefinedMovePreview" => {
            super::renaming::move_query(project, method, args)
        }
        "metadata/renameApply" | "metadata/predefinedMoveApply" => {
            super::renaming::apply(labels, session, state, project, method, args, events)
        }
        "metadata/creationSchema" | "metadata/previewCreate" => {
            super::creation::query(labels, project, method, args, minor)
        }
        "metadata/create" => super::creation::apply(session, state, project, args, minor, events),
        "metadata/objectSchema"
        | "metadata/documentFormWizard"
        | "metadata/previewObject"
        | "metadata/formEditSchema"
        | "metadata/formEditHistory"
        | "metadata/formClipboard"
        | "metadata/previewFormEdit" => {
            super::authoring::query(labels, project, method, args, minor, writable)
        }
        "metadata/applyObject" | "metadata/applyFormEdit" | "metadata/replayFormEdit" => {
            super::authoring::apply(session, state, project, method, args, events)
        }
        _ => metadata_read(labels, session, state, project, method, args, events),
    }
}

fn spreadsheet_apply_request(
    session: &str,
    state: &mut ProjectState,
    project: &mut ProjectSession,
    (method, args): (&str, &Value),
    events: &mut Vec<Value>,
) -> Result<Value, Value> {
    if state.event == u64::MAX {
        return Err(domain("generation_exhausted", json!({})));
    }
    let generation = project.generation();
    let result = spreadsheet_mutation(project, method, args, true);
    let committed = result
        .as_ref()
        .is_err_and(|failure| failure["data"]["kind"] == "object_committed_refresh_required");
    if project.generation() != generation || committed {
        state.refresh = result.is_err();
        changed(session, state, project, Value::Null, events)?;
        Server::progress_event(session, state, project, events);
    }
    result
}

fn spreadsheet_mutation(
    project: &mut ProjectSession,
    method: &str,
    args: &Value,
    apply: bool,
) -> Result<Value, Value> {
    match method {
        "metadata/spreadsheetCreateApply" | "metadata/spreadsheetCreatePreview" => {
            spreadsheet_create(project, args, apply)
        }
        "metadata/spreadsheetFormatApply" | "metadata/spreadsheetFormatPreview" => {
            spreadsheet_format(project, args, apply)
        }
        "metadata/spreadsheetInsertApply" | "metadata/spreadsheetInsertPreview" => {
            spreadsheet_insert(project, args, apply)
        }
        "metadata/spreadsheetHistoryApply" | "metadata/spreadsheetHistoryPreview" => {
            spreadsheet_history(project, args, apply)
        }
        "metadata/spreadsheetCopyRangeApply" | "metadata/spreadsheetCopyRangePreview" => {
            spreadsheet_copy_range(project, args, apply)
        }
        "metadata/spreadsheetRenameLayoutApply" | "metadata/spreadsheetRenameLayoutPreview" => {
            spreadsheet_rename_layout(project, args, apply)
        }
        "metadata/spreadsheetPaintFormatApply" | "metadata/spreadsheetPaintFormatPreview" => {
            spreadsheet_paint_format(project, args, apply)
        }
        "metadata/spreadsheetReplaceTextApply" | "metadata/spreadsheetReplaceTextPreview" => {
            spreadsheet_replace_text(project, args, apply)
        }
        "metadata/spreadsheetDrawingsApply" | "metadata/spreadsheetDrawingsPreview" => {
            spreadsheet_drawings(project, args, apply)
        }
        "metadata/spreadsheetRegionsApply" | "metadata/spreadsheetRegionsPreview" => {
            spreadsheet_regions(project, args, apply)
        }
        "metadata/spreadsheetGeometryApply" | "metadata/spreadsheetGeometryPreview" => {
            spreadsheet_geometry(project, args, apply)
        }
        "metadata/spreadsheetStylesApply" | "metadata/spreadsheetStylesPreview" => {
            spreadsheet_styles(project, args, apply)
        }
        _ => spreadsheet_cell(
            project,
            args,
            false,
            apply,
            method == "metadata/externalSpreadsheetCellApply",
        ),
    }
}

fn spreadsheet_projection(
    project: &ProjectSession,
    method: &str,
    args: &Value,
    (minor, writable): (u32, bool),
) -> Result<Value, Value> {
    let format_access = minor >= 146 && writable;
    let insert_access = minor >= 148 && writable;
    let style_access = minor >= 149 && writable;
    let geometry_access = minor >= 150 && writable;
    let regions_access = minor >= 151 && writable;
    let drawings_access = minor >= 152 && writable;
    match method {
        "metadata/spreadsheetPictures" | "metadata/externalSpreadsheetPictures" => {
            let id = params::decode(&args["objectId"])?;
            let indices: Vec<u32> = params::decode(&args["pictureIndices"])?;
            let snapshot = args["snapshot"].as_str().ok_or_else(|| error(-32602))?;
            project
                .spreadsheet_pictures(
                    &id,
                    method == "metadata/externalSpreadsheetPictures",
                    snapshot,
                    &indices,
                )
                .map(|result| json!(result))
                .map_err(super::authoring::object_failure)
        }
        "metadata/spreadsheetLayout" | "metadata/externalSpreadsheetLayout" => {
            let id = params::decode(&args["objectId"])?;
            let layout = project
                .spreadsheet_layout(
                    &id,
                    method == "metadata/externalSpreadsheetLayout",
                    format_access,
                )
                .map_err(super::authoring::object_failure)?;
            let mut result = json!(layout);
            if minor >= 157
                && writable
                && method == "metadata/spreadsheetLayout"
                && result["formatWritable"] == true
            {
                let snapshot = result["snapshot"].as_str().ok_or_else(|| error(-32602))?;
                result["history"] = json!(project.spreadsheet_edit_history(&id, snapshot));
            }
            if !insert_access {
                result["insertWritable"] = json!(false);
            }
            if !drawings_access {
                result["drawingsWritable"] = json!(false);
            }
            if !regions_access {
                result["regionsWritable"] = json!(false);
            }
            if !geometry_access {
                result["geometryWritable"] = json!(false);
            }
            if !style_access {
                result["styleWritable"] = json!(false);
            }
            result["paths"] = json!(
                layout
                    .paths
                    .iter()
                    .map(|path| dto::path(path))
                    .collect::<Vec<_>>()
            );
            Ok(result)
        }
        _ => Err(error(-32601)),
    }
}

pub fn spreadsheet_cells(
    project: &ProjectSession,
    args: &Value,
    external: bool,
) -> Result<Value, Value> {
    let id = params::decode(&args["objectId"])?;
    let cursor: Option<SpreadsheetCellCursor> = params::decode(&args["cursor"])?;
    let page = if external {
        project.external_spreadsheet_cells(&id, cursor.as_ref())
    } else {
        project.spreadsheet_cells(&id, cursor.as_ref())
    }
    .map_err(super::authoring::object_failure)?;
    Ok(json!(page))
}

pub fn spreadsheet_cell(
    project: &mut ProjectSession,
    args: &Value,
    read_only: bool,
    apply: bool,
    external: bool,
) -> Result<Value, Value> {
    let id = params::decode(&args["objectId"])?;
    let address = params::decode(&args["cell"])?;
    let failure = super::authoring::object_failure;
    if read_only {
        let state = if external {
            project.external_spreadsheet_cell(&id, &address)
        } else {
            project.spreadsheet_cell(&id, &address)
        }
        .map_err(failure)?;
        let mut result = json!(state);
        result["paths"] = json!(
            state
                .paths
                .iter()
                .map(|path| dto::path(path))
                .collect::<Vec<_>>()
        );
        return Ok(result);
    }
    let previous = args["snapshot"].as_str().ok_or_else(|| error(-32602))?;
    let text = args["text"].as_str().ok_or_else(|| error(-32602))?;
    let output = if apply {
        Some(
            args["outputSnapshot"]
                .as_str()
                .ok_or_else(|| error(-32602))?,
        )
    } else {
        None
    };
    let edit = if external {
        project.edit_external_spreadsheet_cell(&id, &address, previous, text, output)
    } else {
        project.edit_spreadsheet_cell(&id, &address, previous, text, output)
    }
    .map_err(failure)?;
    let mut result = json!(edit);
    result["paths"] = json!(
        edit.paths
            .iter()
            .map(|path| dto::path(path))
            .collect::<Vec<_>>()
    );
    Ok(result)
}

pub fn spreadsheet_format(
    project: &mut ProjectSession,
    args: &Value,
    apply: bool,
) -> Result<Value, Value> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Address {
        row: u32,
        column: u32,
    }
    let id = params::decode(&args["objectId"])?;
    let address: Address = params::decode(&args["cell"])?;
    let patch = params::decode(&args["patch"])?;
    let snapshot = args["snapshot"].as_str().ok_or_else(|| error(-32602))?;
    let output = if apply {
        Some(
            args["outputSnapshot"]
                .as_str()
                .ok_or_else(|| error(-32602))?,
        )
    } else {
        None
    };
    let edit = project
        .edit_spreadsheet_format(&id, address.row, address.column, snapshot, &patch, output)
        .map_err(super::authoring::object_failure)?;
    let mut result = json!(edit);
    result["paths"] = json!(
        edit.paths
            .iter()
            .map(|path| dto::path(path))
            .collect::<Vec<_>>()
    );
    Ok(result)
}

fn style_color_request(
    project: &mut ProjectSession,
    state: &mut ProjectState,
    session: &str,
    method: &str,
    args: &Value,
    events: &mut Vec<Value>,
    writable: bool,
) -> Result<Value, Value> {
    check_metadata_request(project, state, method, args)?;
    check_pair_edit_access(
        writable,
        matches!(
            method,
            "metadata/styleColorOverride"
                | "metadata/styleColorOverrides"
                | "metadata/styleFontHeightOverride"
        ),
    )?;
    let style: ObjectId = params::decode(&args["styleId"])?;
    let fail = super::authoring::object_failure;
    if method == "metadata/styleColorOverrides" {
        let unpack = args
            .get("includeFontHeights")
            .map(params::decode::<bool>)
            .transpose()?;
        let mut items = project
            .style_override_rows_with_fonts(&style, unpack.unwrap_or(false))
            .map_err(fail)?;
        if !writable {
            for row in &mut items {
                row.writable = false;
                if let Some(height) = &mut row.font_height {
                    height.writable = false;
                }
            }
        }
        return Ok(json!({"items":items}));
    }
    let item: ObjectId = params::decode(&args["itemId"])?;
    let font = method.starts_with("metadata/styleFontHeightOverride");
    if matches!(
        method,
        "metadata/styleColorOverride" | "metadata/styleFontHeightOverride"
    ) {
        let read = if font {
            project.style_font_height_override(&style, &item)
        } else {
            project.style_color_override(&style, &item)
        }
        .map_err(fail)?;
        let mut result = json!(read);
        result["paths"] = json!(read.paths.iter().map(|p| dto::path(p)).collect::<Vec<_>>());
        return Ok(result);
    }
    let text = |key| args[key].as_str().ok_or_else(|| error(-32602));
    let output = if writes(method) {
        if state.event == u64::MAX {
            return Err(domain("generation_exhausted", json!({})));
        }
        Some(text("outputSnapshot")?)
    } else {
        None
    };
    let generation = project.generation();
    let edit = if font {
        ProjectSession::edit_style_font_height_override
    } else {
        ProjectSession::edit_style_color_override
    };
    let result = edit(
        project,
        &style,
        &item,
        text("snapshot")?,
        text("value")?,
        output,
    )
    .map_err(fail);
    let committed = result
        .as_ref()
        .is_err_and(|failure| failure["data"]["kind"] == "object_committed_refresh_required");
    if generation != project.generation() || committed {
        state.refresh = result.is_err();
        let affected = if committed {
            Value::Null
        } else {
            json!([style])
        };
        changed(session, state, project, affected, events)?;
        Server::progress_event(session, state, project, events);
    }
    let edit = result?;
    let mut result = json!(edit);
    result["paths"] = json!(edit.paths.iter().map(|p| dto::path(p)).collect::<Vec<_>>());
    Ok(result)
}

fn role_request(
    (labels, session): (&dto::Labels, &str),
    project: &mut ProjectSession,
    state: &mut ProjectState,
    (method, args): (&str, &Value),
    events: &mut Vec<Value>,
) -> Result<Value, Value> {
    check_metadata_request(project, state, method, args)?;
    let ids = (
        params::decode::<Option<ObjectId>>(&args["objectId"])?,
        params::decode::<Option<ObjectId>>(&args["roleId"])?,
    );
    let fail = super::authoring::object_failure;
    if method == "metadata/roleDirectRelations" {
        return project
            .role_direct_relations(ids.0.as_ref(), ids.1.as_ref())
            .map(|result| json!(result))
            .map_err(fail);
    }
    if method == "metadata/roleRights" {
        let include = params::decode::<Option<bool>>(&args["includeRestrictions"])?;
        let read = if include == Some(true) {
            project.role_rights_with_restrictions(ids.0.as_ref(), ids.1.as_ref())
        } else {
            project.role_rights(ids.0.as_ref(), ids.1.as_ref())
        }
        .map_err(fail)?;
        let mut result = super::authoring::role_rights_result(labels, &read);
        result["paths"] = json!(read.paths.iter().map(|p| dto::path(p)).collect::<Vec<_>>());
        return Ok(result);
    }
    let snapshot = args["snapshot"].as_str().ok_or_else(|| error(-32602))?;
    let (Some(object), Some(role)) = ids else {
        return Err(error(-32602));
    };
    let output = if writes(method) {
        if state.event == u64::MAX {
            return Err(domain("generation_exhausted", json!({})));
        }
        Some(
            args["outputSnapshot"]
                .as_str()
                .ok_or_else(|| error(-32602))?,
        )
    } else {
        None
    };
    let generation = project.generation();
    let result = if restriction_edit_method(method) {
        let change = params::decode(&args["change"])?;
        project
            .edit_role_restriction_condition(&object, &role, snapshot, &change, output)
            .map(|edit| (json!(edit), edit.paths))
    } else {
        let changes: Vec<eska_project_core::project::metadata_workspace::RoleChange> =
            params::decode(&args["changes"])?;
        project
            .edit_role_rights(&object, &role, snapshot, &changes, output)
            .map(|edit| (json!(edit), edit.paths))
    }
    .map_err(fail);
    let committed = result
        .as_ref()
        .is_err_and(|failure| failure["data"]["kind"] == "object_committed_refresh_required");
    if generation != project.generation() || committed {
        state.refresh = result.is_err();
        changed(session, state, project, Value::Null, events)?;
        Server::progress_event(session, state, project, events);
    }
    let (mut result, paths) = result?;
    result["paths"] = json!(paths.iter().map(|p| dto::path(p)).collect::<Vec<_>>());
    Ok(result)
}

/// The client supplies a typed intent and hashes only; all paths and replacements are Rust-owned.
fn xdto_edit(
    session: &str,
    state: &mut ProjectState,
    project: &mut ProjectSession,
    method: &str,
    args: &Value,
    events: &mut Vec<Value>,
) -> Result<Value, Value> {
    let id: ObjectId = params::decode(&args["objectId"])?;
    let operation = params::decode(&args["operation"])?;
    let expected = args["snapshot"].as_str().ok_or_else(|| error(-32602))?;
    let output = if method == "metadata/applyXdtoEdit" {
        if state.event == u64::MAX {
            return Err(domain("generation_exhausted", json!({})));
        }
        Some(
            args["outputSnapshot"]
                .as_str()
                .ok_or_else(|| error(-32602))?,
        )
    } else {
        None
    };
    let generation = project.generation();
    let result = project.xdto_edit(&id, expected, &operation, output);
    if project.generation() != generation
        || matches!(
            &result,
            Err(eska_project_core::project::metadata_workspace::PropertyEditError::Committed(_))
        )
    {
        state.refresh = result.is_err();
        changed(session, state, project, Value::Null, events)?;
        Server::progress_event(session, state, project, events);
    }
    let plan = result.map_err(super::editing::failure)?;
    Ok(json!({
        "changed": !plan.is_empty(),
        "outputSnapshot": eska_project_core::project::metadata_edit::reviewed_resource_output("xdto", expected, plan.output()),
        "replacements": plan.replacements().iter().map(|edit| json!({"start":edit.range.start,"end":edit.range.end,"before":&plan.original()[edit.range.clone()],"text":edit.text})).collect::<Vec<_>>(),
    }))
}

/// Every metadata action observes the same generation and recovery boundary before reading inputs.
fn check_metadata_request(
    project: &ProjectSession,
    state: &ProjectState,
    method: &str,
    args: &Value,
) -> Result<(), Value> {
    let generation = params::counter(args["generation"].as_str().ok_or_else(|| error(-32602))?)?;
    if state.reopen {
        return Err(domain(
            "reopen_required",
            json!({"reason":"manifest_changed"}),
        ));
    }
    let root_refresh =
        method == "metadata/refresh" && params::node(&args["node"])? == *project.root();
    if state.refresh && !root_refresh && !(method == "metadata/index" && args["action"] == "status")
    {
        return Err(domain("resync_required", json!({"reason":"file_events"})));
    }
    if !(state.refresh && root_refresh) {
        project
            .check_generation(generation)
            .map_err(|failure| errors::workspace(&failure))?;
    }
    Ok(())
}

fn metadata_children(
    labels: &dto::Labels,
    project: &mut ProjectSession,
    args: &Value,
    writable: bool,
) -> Result<Value, Value> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Options {
        hide_empty_root_sections: Option<bool>,
    }
    let options: Options = params::decode(args)?;
    let id = params::node(&args["node"])?;
    let nodes = project
        .children_for_authoring(
            &id,
            TreeOptions {
                hide_empty_root_sections: options.hide_empty_root_sections.unwrap_or(true),
            },
            writable,
        )
        .map_err(|failure| errors::workspace(&failure))?;
    let mut result = json!({});
    result["nodes"] = Value::Array(nodes.into_iter().map(|node| labels.node(node)).collect());
    Ok(result)
}

fn metadata_read(
    labels: &dto::Labels,
    session: &str,
    state: &mut ProjectState,
    project: &mut ProjectSession,
    method: &str,
    args: &Value,
    events: &mut Vec<Value>,
) -> Result<Value, Value> {
    match method {
        "metadata/supportFiles" => support_files(project, args),
        "metadata/supportObjects" => support_objects(project, args),
        "metadata/support" => {
            let offset = match args.get("offset") {
                None => 0,
                Some(value) => value
                    .as_u64()
                    .and_then(|value| usize::try_from(value).ok())
                    .ok_or_else(|| error(-32602))?,
            };
            let snapshot = project.support_page(offset).ok_or_else(|| error(-32602))?;
            Ok(
                json!({"objects":snapshot.objects,"files":snapshot.files.iter().map(|file| json!({"path":dto::path(&file.path),"objects":file.objects,"readOnly":file.read_only,"reason":file.reason,"mixed":file.mixed,"unknown":file.unknown})).collect::<Vec<_>>(),"diagnostics":snapshot.diagnostics,"suppliers":snapshot.suppliers.iter().map(|supplier|json!({"id":supplier.id,"configurationUuid":supplier.configuration_uuid,"name":supplier.name,"vendor":supplier.vendor,"version":supplier.version,"locked":supplier.locked})).collect::<Vec<_>>(),"nextOffset":snapshot.next_offset,"freshness":"current"}),
            )
        }
        "metadata/root" => Ok(
            json!({"node":labels.node(project.node(project.root()).map_err(|failure| errors::workspace(&failure))?)}),
        ),
        "metadata/get" => {
            let id: ObjectId = params::decode(&args["objectId"])?;
            Ok(
                json!({"object":dto::object(project.object(&id).map_err(|failure|errors::workspace(&failure))?)}),
            )
        }
        "metadata/properties" => properties(labels, project, args),
        "metadata/source" => {
            let id = params::node(&args["node"])?;
            let sources = project
                .source(&id)
                .map_err(|failure| errors::workspace(&failure))?;
            if sources.is_empty() {
                return Err(domain(
                    "source_missing",
                    json!({"node":dto::node_id(&id),"reason":"not_file"}),
                ));
            }
            Ok(json!({"sources":sources.iter().map(dto::source).collect::<Vec<_>>()}))
        }
        "metadata/search" => search(project, args),
        "metadata/revealSource" => reveal_source(labels, project, args),
        "metadata/sourceLabels" => super::source_labels::workspace_labels(labels, project, args),
        "metadata/reveal" => {
            let id: ObjectId = params::decode(&args["objectId"])?;
            let ancestry = reveal_ancestry(project, &id)?;
            Ok(json!({"ancestry":ancestry.iter().map(dto::node_id).collect::<Vec<_>>()}))
        }
        "metadata/refresh" => refresh(session, state, project, args, events),
        "metadata/index" => index(session, state, project, args, events),
        "metadata/indexErrors" => index_errors(project, args),
        _ => Err(error(-32601)),
    }
}

/// Return only the selected source's ancestry, avoiding transport and client retention of every sibling.
fn reveal_source(
    labels: &dto::Labels,
    project: &mut ProjectSession,
    args: &Value,
) -> Result<Value, Value> {
    let path: params::Path = params::decode(&args["path"])?;
    let Some(navigation) = project
        .reveal_source(&path.native()?)
        .map_err(|failure| errors::workspace(&failure))?
    else {
        return Ok(json!({"source":null,"nodes":[]}));
    };
    let nodes = navigation
        .ancestry
        .iter()
        .map(|id| {
            project
                .node(id)
                .map(|node| labels.node(node))
                .map_err(|failure| errors::workspace(&failure))
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(json!({"source":dto::source(&navigation.source),"nodes":nodes}))
}

/// Reuse visible and indexed ancestry, then walk declarations when an invalidation
/// temporarily removes a known exact identity from the lazy index.
fn reveal_ancestry(project: &mut ProjectSession, id: &ObjectId) -> Result<Vec<NodeId>, Value> {
    if let Ok(ancestry) = project.ancestry(&NodeId::Object(id.clone())) {
        return Ok(ancestry);
    }
    match project.reveal_indexed_object(id) {
        Ok(ancestry) => Ok(ancestry),
        Err(failure @ WorkspaceError::UnknownObject(_)) => {
            if project.reveal_declared_object(id).is_err() {
                return Err(errors::workspace(&failure));
            }
            project
                .ancestry(&NodeId::Object(id.clone()))
                .map_err(|failure| errors::workspace(&failure))
        }
        Err(failure) => Err(errors::workspace(&failure)),
    }
}

/// Mutations publish an ordered invalidation once; clients must never replay them after a lost reply.
fn update_property(
    labels: &dto::Labels,
    session: &str,
    state: &mut ProjectState,
    project: &mut ProjectSession,
    (method, args): (&str, &Value),
    minor: u32,
    events: &mut Vec<Value>,
) -> Result<Value, Value> {
    if state.event == u64::MAX {
        return Err(domain("generation_exhausted", json!({})));
    }
    let id: ObjectId = params::decode(&args["objectId"])?;
    let generation = project.generation();
    let result = if method == "metadata/updateProperty" {
        let request: super::editing::ChangeRequest = params::decode(args)?;
        super::editing::update(project, &request, minor).map(|refresh| {
            eska_project_core::project::metadata_workspace::PropertyReplay {
                object_id: id.clone(),
                refresh,
            }
        })
    } else {
        let undo = match args["direction"].as_str() {
            Some("undo") => true,
            Some("redo") => false,
            _ => return Err(error(-32602)),
        };
        project
            .undo_property(
                &id,
                args["snapshot"].as_str().ok_or_else(|| error(-32602))?,
                args.get("contextSnapshot")
                    .map(|value| value.as_str().ok_or_else(|| error(-32602)))
                    .transpose()?,
                undo,
            )
            .map_err(super::editing::failure)
    };
    if project.generation() != generation {
        state.refresh = result.is_err();
        let affected = result
            .as_ref()
            .map_or(Value::Null, |report| json!(report.refresh.affected));
        changed(session, state, project, affected, events)?;
        if let Ok(replay) = &result {
            super::renaming::annotate_event(events, &id, &replay.object_id);
        }
        Server::progress_event(session, state, project, events);
    }
    let replay = result?;
    let mut result = edited_properties(labels, project, &replay.object_id)?;
    if id != replay.object_id {
        result["renamed"] = super::renaming::transition(&id, &replay.object_id);
    }
    Ok(result)
}

/// A committed mutation cannot be reported as a retryable failure when rereading the sheet fails.
pub(super) fn edited_properties(
    labels: &dto::Labels,
    project: &mut ProjectSession,
    id: &ObjectId,
) -> Result<Value, Value> {
    let committed = |failure: Value| {
        domain(
            "property_committed_refresh_required",
            json!({"cause":failure["data"]}),
        )
    };
    let mut result = properties(labels, project, &json!({"objectId":id})).map_err(committed)?;
    result["editing"] = super::editing::describe(labels, project, id, false).map_err(committed)?;
    Ok(result)
}

/// Preview data is optional and never turns a readable property sheet into an error.
fn properties(
    labels: &dto::Labels,
    project: &mut ProjectSession,
    args: &Value,
) -> Result<Value, Value> {
    if let Some(node) = args.get("node") {
        if args.get("objectId").is_some() {
            return Err(error(-32602));
        }
        let node = params::node(node)?;
        let NodeId::StandardAttribute { owner, name } = &node else {
            return Err(error(-32602));
        };
        let kind = project
            .object(owner)
            .map_err(|failure| errors::workspace(&failure))?
            .kind;
        let properties = project
            .standard_attribute_properties(&node)
            .map_err(|failure| errors::workspace(&failure))?;
        let label = project
            .node(&node)
            .map_err(|failure| errors::workspace(&failure))?
            .label
            .clone();
        let mut presentation = super::property_presentation::Presenter::new(labels, project, kind);
        let mut values: Vec<_> = properties
            .iter()
            .map(|property| {
                let mut value = dto::standard_attribute_property(labels, kind, &label, property);
                presentation.annotate_virtual_standard(property, &mut value, name);
                value
            })
            .collect();
        presentation.annotate_virtual_standard_links(owner, name, &properties, &mut values);
        return Ok(json!({"properties": values, "readOnly":true, "sourceAvailable":false}));
    }
    let id: ObjectId = params::decode(&args["objectId"])?;
    // Reading the sheet may materialize a nested ID absent from the current tree.
    let properties = project
        .properties(&id)
        .map_err(|failure| errors::workspace(&failure))?;
    let owner = project
        .object(&id)
        .map_err(|failure| errors::workspace(&failure))?
        .kind;
    let values = dto::properties(
        labels,
        project,
        &id,
        owner,
        &properties,
        dto::PropertyView::Ide,
    );
    // A single register list can contain hundreds of fully presented rows.
    let mut result = json!({});
    result["properties"] = Value::Array(values);
    if let Some(picture) = project
        .picture_preview(&id)
        .map_err(|failure| errors::workspace(&failure))?
    {
        result["picture"] = dto::picture(&picture);
    }
    Ok(result)
}

fn is_standard_node(node: &Value) -> bool {
    node["kind"] == "standardAttribute"
        || node["kind"] == "collection" && node["collection"]["kind"] == "standardAttributes"
}

/// Literal search never schedules indexing implicitly.
fn search(project: &ProjectSession, args: &Value) -> Result<Value, Value> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Search {
        text: String,
        limit: Option<usize>,
        synonym_language: Option<String>,
    }
    let input: Search = params::decode(args)?;
    let limit = limit(input.limit)?;
    let result = project.search(
        &input.text,
        &SearchOptions {
            limit,
            synonym_language: input.synonym_language,
        },
    );
    Ok(
        json!({"progress":dto::progress(&result.progress),"hits":result.hits.iter().map(dto::hit).collect::<Vec<_>>(),"truncated":result.truncated}),
    )
}

/// Refresh publishes changed state even when rereading the root fails.
fn refresh(
    session: &str,
    state: &mut ProjectState,
    project: &mut ProjectSession,
    args: &Value,
    events: &mut Vec<Value>,
) -> Result<Value, Value> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Options {
        reset_file_sequence: Option<bool>,
    }
    let options: Options = params::decode(args)?;
    let node = params::node(&args["node"])?;
    let root = &node == project.root();
    if options.reset_file_sequence.unwrap_or(false) && !root {
        return Err(error(-32602));
    }
    // Validate identity before claiming that a source mutation has occurred.
    project
        .node(&node)
        .map_err(|failure| errors::workspace(&failure))?;
    let result = project
        .refresh(&node)
        .map_err(|failure| errors::workspace(&failure));
    if root {
        state.refresh = result.is_err();
    }
    if result.is_ok() && options.reset_file_sequence.unwrap_or(false) {
        state.file = 0;
    }
    let affected = result
        .as_ref()
        .map_or(Value::Null, |report| json!(report.affected));
    changed(session, state, project, affected, events)?;
    Server::progress_event(session, state, project, events);
    result.map(|report| json!({"affected":report.affected}))
}

/// Start and resume return immediately; the worker schedules bounded descriptor steps later.
fn index(
    session: &str,
    state: &mut ProjectState,
    project: &mut ProjectSession,
    args: &Value,
    events: &mut Vec<Value>,
) -> Result<Value, Value> {
    match args["action"].as_str() {
        Some("start") => project.start_search_index(),
        Some("cancel") => project.cancel_search_index(),
        Some("resume") => project.resume_search_index(),
        Some("status") => (),
        _ => return Err(error(-32602)),
    }
    Server::progress_event(session, state, project, events);
    Ok(json!({"progress":dto::progress(&project.search_progress())}))
}

/// Paginate the current stable `ObjectId` ordering without retaining stale page snapshots.
fn index_errors(project: &ProjectSession, args: &Value) -> Result<Value, Value> {
    #[derive(Deserialize)]
    struct Options {
        offset: Option<usize>,
        limit: Option<usize>,
    }
    let input: Options = params::decode(args)?;
    let count = limit(input.limit)?;
    let offset = input.offset.unwrap_or(0);
    let mut entries = project.search_failures().skip(offset);
    let errors: Vec<_> = entries.by_ref().take(count).map(|(id, failure)| {
        let (code, details) = match failure {
            IndexFailure::Read(value) => { let failure = errors::workspace(value); (failure["data"]["kind"].clone(), failure["data"]["details"].clone()) }
            IndexFailure::Unsupported(diagnostics) => (json!("unsupported_metadata"), json!({"diagnostics":diagnostics.iter().map(dto::diagnostic).collect::<Vec<_>>()})),
        };
        json!({"objectId":id.as_str(),"code":code,"details":details})
    }).collect();
    let next = entries
        .next()
        .and_then(|_| offset.checked_add(errors.len()));
    Ok(json!({"errors":errors,"nextOffset":next}))
}

/// Reject out-of-contract limits rather than silently clamping client input.
fn limit(value: Option<usize>) -> Result<usize, Value> {
    let value = value.unwrap_or(50);
    if (1..=500).contains(&value) {
        Ok(value)
    } else {
        Err(error(-32602))
    }
}

/// Each invalidation has its own counter, including failed changes with unchanged generation.
pub(super) fn changed(
    session: &str,
    state: &mut ProjectState,
    project: &ProjectSession,
    affected: Value,
    events: &mut Vec<Value>,
) -> Result<(), Value> {
    state.event = state
        .event
        .checked_add(1)
        .ok_or_else(|| domain("generation_exhausted", json!({})))?;
    let mut notification = json!({"jsonrpc":"2.0","method":"metadata/changed","params":{"sessionId":session,"projectId":state.id,"generation":project.generation().to_string(),"eventSequence":state.event.to_string(),"affected":null,"requiresRefresh":state.refresh,"requiresReopen":state.reopen}});
    notification["params"]["affected"] = affected;
    notification["params"]["supportUnchanged"] =
        json!(!state.refresh && !state.reopen && project.support_is_current());
    if serde_json::to_vec(&notification)
        .map_or(true, |body| body.len() > super::framing::MAX_RESPONSE)
    {
        notification["params"]["affected"] = Value::Null;
    }
    events.push(notification);
    Ok(())
}

/// Return display policy in bounded batches without resolving source paths in every IDE adapter.
fn support_objects(project: &mut ProjectSession, args: &Value) -> Result<Value, Value> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Objects {
        object_ids: Vec<ObjectId>,
    }
    let input: Objects = params::decode(args)?;
    if input.object_ids.is_empty() || input.object_ids.len() > 128 {
        return Err(error(-32602));
    }
    let snapshot = project.support_objects(&input.object_ids);
    Ok(json!({"objects":snapshot.objects,"diagnostics":snapshot.diagnostics,"freshness":"current"}))
}

/// Classify a bounded set of source-relative paths without starting a support inventory.
fn support_files(project: &mut ProjectSession, args: &Value) -> Result<Value, Value> {
    #[derive(Deserialize)]
    struct Files {
        paths: Vec<params::Path>,
    }
    let input: Files = params::decode(args)?;
    if input.paths.is_empty() || input.paths.len() > 128 {
        return Err(error(-32602));
    }
    let paths = input
        .paths
        .iter()
        .map(params::Path::native)
        .collect::<Result<Vec<_>, _>>()?;
    let snapshot = project
        .support_files(&paths)
        .map_err(|failure| errors::workspace(&failure))?;
    Ok(
        json!({"objects":snapshot.objects,"files":snapshot.files.iter().map(|file| json!({"path":dto::path(&file.path),"objects":file.objects,"readOnly":file.read_only,"reason":file.reason,"mixed":file.mixed,"unknown":file.unknown})).collect::<Vec<_>>(),"diagnostics":snapshot.diagnostics,"freshness":"current"}),
    )
}

/// Same semantic creation operation is shared by RPC and direct CLI.
pub fn spreadsheet_create(
    project: &mut ProjectSession,
    args: &Value,
    apply: bool,
) -> Result<Value, Value> {
    use eska_project_core::project::{
        metadata_objects::PreparedObject, metadata_workspace::BlankSpreadsheetSpec,
    };
    let spec: BlankSpreadsheetSpec = params::decode(&args["spec"])?;
    let mut result = if apply {
        let prepared: PreparedObject = params::decode(&args["prepared"])?;
        let outcome = project
            .apply_create_blank_spreadsheet(&spec, &prepared)
            .map_err(super::authoring::object_failure)?;
        super::authoring::object_result(&outcome)
    } else {
        if args.get("prepared").is_some() {
            return Err(error(-32602));
        }
        let plan = project
            .preview_create_blank_spreadsheet(&spec)
            .map_err(super::authoring::object_failure)?;
        super::authoring::object_plan(&plan)
    };
    result["spec"] = json!(spec);
    Ok(result)
}

/// Shared RPC/CLI insertion of an atomic batch of previously absent cells.
pub fn spreadsheet_insert(
    project: &mut ProjectSession,
    args: &Value,
    apply: bool,
) -> Result<Value, Value> {
    use eska_project_core::project::metadata_workspace::NewSpreadsheetCell;
    let id = params::decode(&args["objectId"])?;
    let snapshot = args["snapshot"].as_str().ok_or_else(|| error(-32602))?;
    let cells: Vec<NewSpreadsheetCell> = params::decode(&args["cells"])?;
    let output = if apply {
        Some(
            args["outputSnapshot"]
                .as_str()
                .ok_or_else(|| error(-32602))?,
        )
    } else {
        if args.get("outputSnapshot").is_some() {
            return Err(error(-32602));
        }
        None
    };
    let result = project
        .insert_spreadsheet_cells(&id, snapshot, &cells, output)
        .map_err(super::authoring::object_failure)?;
    let mut value = json!(result);
    value["paths"] = json!(
        result
            .paths
            .iter()
            .map(|path| dto::path(path))
            .collect::<Vec<_>>()
    );
    Ok(value)
}

/// Shared RPC and CLI reviewed creation of reusable style records.
pub fn spreadsheet_styles(
    project: &mut ProjectSession,
    args: &Value,
    apply: bool,
) -> Result<Value, Value> {
    use eska_project_core::project::metadata_workspace::StyleBookRequest;
    let id = params::decode(&args["objectId"])?;
    let snapshot = args["snapshot"].as_str().ok_or_else(|| error(-32602))?;
    let styles: StyleBookRequest = params::decode(&args["styles"])?;
    let output = if apply {
        Some(
            args["outputSnapshot"]
                .as_str()
                .ok_or_else(|| error(-32602))?,
        )
    } else {
        if args.get("outputSnapshot").is_some() {
            return Err(error(-32602));
        }
        None
    };
    let result = project
        .define_spreadsheet_styles(&id, snapshot, &styles, output)
        .map_err(super::authoring::object_failure)?;
    let mut value = json!(result);
    value["paths"] = json!(
        result
            .paths
            .iter()
            .map(|path| dto::path(path))
            .collect::<Vec<_>>()
    );
    Ok(value)
}

/// Shared RPC and CLI reviewed sparse geometry configuration.
pub fn spreadsheet_geometry(
    project: &mut ProjectSession,
    args: &Value,
    apply: bool,
) -> Result<Value, Value> {
    use eska_project_core::project::metadata_workspace::GeometryRequest;
    let id = params::decode(&args["objectId"])?;
    let snapshot = args["snapshot"].as_str().ok_or_else(|| error(-32602))?;
    let geometry: GeometryRequest = params::decode(&args["geometry"])?;
    let output = if apply {
        Some(
            args["outputSnapshot"]
                .as_str()
                .ok_or_else(|| error(-32602))?,
        )
    } else {
        if args.get("outputSnapshot").is_some() {
            return Err(error(-32602));
        }
        None
    };
    let result = project
        .configure_spreadsheet_geometry(&id, snapshot, &geometry, output)
        .map_err(super::authoring::object_failure)?;
    let mut value = json!(result);
    value["paths"] = json!(
        result
            .paths
            .iter()
            .map(|path| dto::path(path))
            .collect::<Vec<_>>()
    );
    Ok(value)
}

/// Shared RPC and CLI reviewed named areas and lossless merges.
pub fn spreadsheet_regions(
    project: &mut ProjectSession,
    args: &Value,
    apply: bool,
) -> Result<Value, Value> {
    use eska_project_core::project::metadata_workspace::RegionsRequest;
    let id = params::decode(&args["objectId"])?;
    let snapshot = args["snapshot"].as_str().ok_or_else(|| error(-32602))?;
    let regions: RegionsRequest = params::decode(&args["regions"])?;
    let output = if apply {
        Some(
            args["outputSnapshot"]
                .as_str()
                .ok_or_else(|| error(-32602))?,
        )
    } else {
        if args.get("outputSnapshot").is_some() {
            return Err(error(-32602));
        }
        None
    };
    let result = project
        .edit_spreadsheet_regions(&id, snapshot, &regions, output)
        .map_err(super::authoring::object_failure)?;
    let mut value = json!(result);
    value["paths"] = json!(
        result
            .paths
            .iter()
            .map(|path| dto::path(path))
            .collect::<Vec<_>>()
    );
    Ok(value)
}

/// Shared RPC and CLI reviewed native picture and parameter drawing authoring.
fn spreadsheet_inspection_page(
    project: &ProjectSession,
    args: &Value,
    references: bool,
) -> Result<Value, Value> {
    use eska_project_core::project::{
        ProjectType,
        metadata_workspace::{InspectionView, SpreadsheetInspectionQuery},
    };
    let id = params::decode(&args["objectId"])?;
    let snapshot = args["snapshot"].as_str().ok_or_else(|| error(-32602))?;
    let query = if references {
        Some(params::decode(&args["query"])?)
    } else {
        if args.get("query").is_some() {
            return Err(error(-32602));
        }
        None
    };
    let offset = args.get("offset").map(params::decode).transpose()?;
    let limit = args.get("limit").map(params::decode).transpose()?;
    let request = SpreadsheetInspectionQuery {
        view: if references {
            InspectionView::References
        } else {
            InspectionView::Diagnostics
        },
        snapshot: Some(snapshot.to_owned()),
        offset,
        limit,
        range: None,
        query,
    };
    let external = matches!(
        project.project().configuration().project_type(),
        ProjectType::Report | ProjectType::Processing
    );
    let result = project
        .spreadsheet_inspection(&id, external, &request)
        .map_err(super::authoring::object_failure)?;
    let mut value = json!(result);
    value["paths"] = json!(
        result
            .paths
            .iter()
            .map(|path| dto::path(path))
            .collect::<Vec<_>>()
    );
    Ok(value)
}

pub fn spreadsheet_drawings(
    project: &mut ProjectSession,
    args: &Value,
    apply: bool,
) -> Result<Value, Value> {
    use eska_project_core::project::metadata_workspace::DrawingBookRequest;
    let id = params::decode(&args["objectId"])?;
    let snapshot = args["snapshot"].as_str().ok_or_else(|| error(-32602))?;
    let drawings: DrawingBookRequest = params::decode(&args["drawings"])?;
    let output = if apply {
        Some(
            args["outputSnapshot"]
                .as_str()
                .ok_or_else(|| error(-32602))?,
        )
    } else {
        if args.get("outputSnapshot").is_some() {
            return Err(error(-32602));
        }
        None
    };
    let result = project
        .define_spreadsheet_drawings(&id, snapshot, &drawings, output)
        .map_err(super::authoring::object_failure)?;
    let mut value = json!(result);
    value["paths"] = json!(
        result
            .paths
            .iter()
            .map(|path| dto::path(path))
            .collect::<Vec<_>>()
    );
    Ok(value)
}

pub fn spreadsheet_replace_text(
    project: &mut ProjectSession,
    args: &Value,
    apply: bool,
) -> Result<Value, Value> {
    use eska_project_core::project::metadata_workspace::ReplaceTextRequest;
    let id = params::decode(&args["objectId"])?;
    let snapshot = args["snapshot"].as_str().ok_or_else(|| error(-32602))?;
    let request: ReplaceTextRequest = params::decode(&args["replace"])?;
    let output = if apply {
        Some(
            args["outputSnapshot"]
                .as_str()
                .ok_or_else(|| error(-32602))?,
        )
    } else {
        if args.get("outputSnapshot").is_some() {
            return Err(error(-32602));
        }
        None
    };
    let result = project
        .replace_spreadsheet_text(&id, snapshot, &request, output)
        .map_err(super::authoring::object_failure)?;
    let mut value = json!(result);
    value["paths"] = json!(
        result
            .paths
            .iter()
            .map(|path| dto::path(path))
            .collect::<Vec<_>>()
    );
    Ok(value)
}

pub fn spreadsheet_paint_format(
    project: &mut ProjectSession,
    args: &Value,
    apply: bool,
) -> Result<Value, Value> {
    use eska_project_core::project::metadata_workspace::PaintFormatRequest;
    let id = params::decode(&args["objectId"])?;
    let snapshot = args["snapshot"].as_str().ok_or_else(|| error(-32602))?;
    let request: PaintFormatRequest = params::decode(&args["paint"])?;
    let output = if apply {
        Some(
            args["outputSnapshot"]
                .as_str()
                .ok_or_else(|| error(-32602))?,
        )
    } else {
        if args.get("outputSnapshot").is_some() {
            return Err(error(-32602));
        }
        None
    };
    let result = project
        .paint_spreadsheet_format(&id, snapshot, &request, output)
        .map_err(super::authoring::object_failure)?;
    let mut value = json!(result);
    value["paths"] = json!(
        result
            .paths
            .iter()
            .map(|path| dto::path(path))
            .collect::<Vec<_>>()
    );
    Ok(value)
}

fn spreadsheet_history(
    project: &mut ProjectSession,
    args: &Value,
    apply: bool,
) -> Result<Value, Value> {
    let id = params::decode(&args["objectId"])?;
    let snapshot = args["snapshot"].as_str().ok_or_else(|| error(-32602))?;
    let undo = match args["direction"].as_str() {
        Some("undo") => true,
        Some("redo") => false,
        _ => return Err(error(-32602)),
    };
    let output = if apply {
        Some(
            args["outputSnapshot"]
                .as_str()
                .ok_or_else(|| error(-32602))?,
        )
    } else {
        if args.get("outputSnapshot").is_some() {
            return Err(error(-32602));
        }
        None
    };
    let result = project
        .replay_spreadsheet_edit(&id, snapshot, undo, output)
        .map_err(super::authoring::object_failure)?;
    let mut value = json!(result);
    value["paths"] = json!(
        result
            .paths
            .iter()
            .map(|path| dto::path(path))
            .collect::<Vec<_>>()
    );
    Ok(value)
}

pub fn spreadsheet_rename_layout(
    project: &mut ProjectSession,
    args: &Value,
    apply: bool,
) -> Result<Value, Value> {
    use eska_project_core::project::metadata_workspace::LayoutRenameRequest;
    let id = params::decode(&args["objectId"])?;
    let snapshot = args["snapshot"].as_str().ok_or_else(|| error(-32602))?;
    let request: LayoutRenameRequest = params::decode(&args["rename"])?;
    let output = if apply {
        Some(
            args["outputSnapshot"]
                .as_str()
                .ok_or_else(|| error(-32602))?,
        )
    } else {
        if args.get("outputSnapshot").is_some() {
            return Err(error(-32602));
        }
        None
    };
    let result = project
        .rename_spreadsheet_layout(&id, snapshot, &request, output)
        .map_err(super::authoring::object_failure)?;
    let mut value = json!(result);
    value["paths"] = json!(
        result
            .paths
            .iter()
            .map(|path| dto::path(path))
            .collect::<Vec<_>>()
    );
    Ok(value)
}

pub fn spreadsheet_copy_range(
    project: &mut ProjectSession,
    args: &Value,
    apply: bool,
) -> Result<Value, Value> {
    use eska_project_core::project::metadata_workspace::CopyRangeRequest;
    let id = params::decode(&args["objectId"])?;
    let snapshot = args["snapshot"].as_str().ok_or_else(|| error(-32602))?;
    let request: CopyRangeRequest = params::decode(&args["copy"])?;
    let output = if apply {
        Some(
            args["outputSnapshot"]
                .as_str()
                .ok_or_else(|| error(-32602))?,
        )
    } else {
        if args.get("outputSnapshot").is_some() {
            return Err(error(-32602));
        }
        None
    };
    let result = project
        .copy_spreadsheet_range(&id, snapshot, &request, output)
        .map_err(super::authoring::object_failure)?;
    let mut value = json!(result);
    value["paths"] = json!(
        result
            .paths
            .iter()
            .map(|path| dto::path(path))
            .collect::<Vec<_>>()
    );
    Ok(value)
}
