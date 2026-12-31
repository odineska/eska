//! Machine-oriented property inspection and mutation using the same backend as the IDE.

pub use eska_presentation::arguments::project::metadata::{MetadataArgs, localize};
use eska_presentation::arguments::project::metadata::{
    MetadataCommand, OutputFormat, REQUEST_LIMIT_BYTES,
};

use std::{io::Read, path::Path, process::ExitCode};

mod authoring;
mod creation;
mod renaming;
mod role_rights_discovery;
mod spreadsheet;

use serde_json::{Value, json};

use crate::ide::{dto, editing};
use eska_presentation::localization::Localizer;
use eska_project_core::project::{
    configurator::TreeOptions,
    metadata_model::{NodeId, ObjectId},
    metadata_objects::PreparedObject,
    metadata_workspace::{
        MAX_COMMON_PNG_BYTES, MAX_COMMON_SPREADSHEET_BYTES, MAX_COMMON_TEMPLATE_BINARY_BYTES,
        MAX_COMMON_TEMPLATE_TEXT_BYTES, MAX_WSDL_BYTES, MetadataWorkspace, ProjectSession,
        WsReferenceError,
    },
};

struct MetadataHandler<'a> {
    args: &'a MetadataArgs,
}

impl MetadataHandler<'_> {
    /// Emit exactly one stable JSON envelope; source inspection never starts disk caching.
    pub fn run(&self, project_dir: &Path, localizer: &Localizer) -> ExitCode {
        if authoring::handles(&self.args.command) {
            return authoring::run(self.args, project_dir, localizer);
        }
        if matches!(
            self.args.command,
            MetadataCommand::Add(_) | MetadataCommand::CreateSchema(_)
        ) {
            return creation::run(self.args, project_dir, localizer);
        }
        if self.args.format == Some(OutputFormat::Human) {
            eprintln!("{}", localizer.text("metadata-create-human-only-add"));
            return ExitCode::from(2);
        }
        let result = self.execute(project_dir);
        json_result(result)
    }

    /// Each process selects exactly one manifest-backed project, including workspace members.
    fn execute(&self, project_dir: &Path) -> Result<Value, Value> {
        let selected: Vec<_> = self.args.project.iter().cloned().collect();
        match &self.args.command {
            MetadataCommand::RoleRights(args) if args.discovery_version.is_some() => {
                return role_rights_discovery::read(project_dir, &selected, args);
            }
            MetadataCommand::RoleRightsPreview(args) | MetadataCommand::RoleRightsApply(args)
                if args.discovery_version.is_some() =>
            {
                if args.discovery_version != Some(1) {
                    return Err(failure("invalid_request"));
                }
                return role_rights_discovery::edit(
                    project_dir,
                    &selected,
                    &args.input,
                    matches!(self.args.command, MetadataCommand::RoleRightsApply(_)),
                );
            }
            _ => {}
        }
        let mut workspace = MetadataWorkspace::open(project_dir, &selected, false)
            .map_err(|error| editing::failure(error.into()))?;
        if workspace.projects().len() != 1 {
            return Err(failure("selection_invalid"));
        }
        let scope = workspace.projects()[0].scope().clone();
        let project = workspace
            .project_mut(&scope)
            .map_err(|error| editing::failure(error.into()))?;
        self.execute_scoped(project)
    }

    fn execute_scoped(&self, project: &mut ProjectSession) -> Result<Value, Value> {
        match &self.args.command {
            MetadataCommand::SpreadsheetRead(args) => spreadsheet::read(project, &args.input),
            MetadataCommand::SpreadsheetCompare(args) => spreadsheet::compare(project, &args.input),
            MetadataCommand::SpreadsheetCreatePreview(args) => {
                spreadsheet::create(project, &args.input, false)
            }
            MetadataCommand::SpreadsheetCreateApply(args) => {
                spreadsheet::create(project, &args.input, true)
            }
            MetadataCommand::SpreadsheetPreview(args) => {
                spreadsheet::edit(project, &args.input, false)
            }
            MetadataCommand::SpreadsheetApply(args) => {
                spreadsheet::edit(project, &args.input, true)
            }
            MetadataCommand::PredefinedMoveTargets(args) => {
                renaming::move_input(project, &args.input, "targets")
            }
            MetadataCommand::PredefinedMovePreview(args) => {
                renaming::move_input(project, &args.input, "preview")
            }
            MetadataCommand::PredefinedMoveApply(args) => {
                renaming::move_input(project, &args.input, "apply")
            }
            MetadataCommand::RenamePreview(args) => {
                let request = read_input(&args.input, &["schemaVersion", "objectId", "newName"])?;
                renaming::preview(project, &request)
            }
            MetadataCommand::RenameApply(args) => renaming::apply_input(project, &args.input),
            MetadataCommand::RenameRecovery(args) => {
                let request = read_input(&args.input, &["schemaVersion", "action", "snapshot"])?;
                renaming::recovery(project, &request)
            }
            MetadataCommand::XdtoTypes(_)
            | MetadataCommand::XdtoTypePreview(_)
            | MetadataCommand::XdtoTypeApply(_) => xdto_command(project, &self.args.command),
            MetadataCommand::RoleDirectRelations(args) => {
                let id = |value: &Option<String>| {
                    serde_json::from_value::<Option<ObjectId>>(json!(value))
                        .map_err(|_| failure("invalid_request"))
                };
                project
                    .role_direct_relations(id(&args.object)?.as_ref(), id(&args.role)?.as_ref())
                    .map(|links| json!(links))
                    .map_err(crate::ide::authoring::object_failure)
            }
            command => {
                resource_command(project, command).unwrap_or_else(|| self.execute_property(project))
            }
        }
    }

    fn execute_property(&self, project: &mut ProjectSession) -> Result<Value, Value> {
        let labels = dto::Labels::new().map_err(|_| failure("localization_failed"))?;
        match &self.args.command {
            MetadataCommand::Inspect(args) => {
                let id = args.base.object.as_ref().map_or_else(
                    || match project.root() {
                        NodeId::Object(id) => Ok(id.clone()),
                        _ => Err(failure("unknown_object")),
                    },
                    |id| serde_json::from_value(json!(id)).map_err(|_| failure("invalid_request")),
                )?;
                inspect(&labels, project, &id, args.omit_children)
            }
            MetadataCommand::Types(args) | MetadataCommand::Choices(args) => {
                let input = read_input(
                    &args.input,
                    if matches!(self.args.command, MetadataCommand::Choices(_)) {
                        &["schemaVersion", "objectId", "path", "key"]
                    } else {
                        &["schemaVersion", "objectId", "path"]
                    },
                )?;
                let id: ObjectId = serde_json::from_value(input["objectId"].clone())
                    .map_err(|_| failure("invalid_request"))?;
                let path: Vec<eska_project_core::project::metadata_edit::FieldStep> =
                    serde_json::from_value(input["path"].clone())
                        .map_err(|_| failure("invalid_request"))?;
                reveal(project, &id)?;
                if matches!(self.args.command, MetadataCommand::Choices(_)) {
                    if let Some(key) = input.get("key") {
                        let key = serde_json::from_value(key.clone())
                            .map_err(|_| failure("invalid_request"))?;
                        editing::value_choices(&labels, project, &id, &path, &key)
                    } else {
                        editing::reference_choices(&labels, project, &id, &path)
                    }
                } else {
                    editing::choices(&labels, project, &id, &path)
                }
            }
            MetadataCommand::Check(args) | MetadataCommand::Apply(args) => {
                let input = read_input(
                    &args.input,
                    &[
                        "schemaVersion",
                        "objectId",
                        "snapshot",
                        "contextSnapshot",
                        "path",
                        "change",
                    ],
                )?;
                let request: editing::ChangeRequest =
                    serde_json::from_value(input).map_err(|_| failure("invalid_request"))?;
                reveal(project, &request.object_id)?;
                if matches!(self.args.command, MetadataCommand::Check(_)) {
                    return editing::preview(project, &request, crate::ide::API_MINOR);
                }
                apply(&labels, project, &request)
            }
            _ => Err(failure("invalid_request")),
        }
    }
}

fn common_binary_template_command(
    project: &mut ProjectSession,
    command: &MetadataCommand,
) -> Result<Value, Value> {
    let bad = || failure("invalid_request");
    let parse_id = |id: &Value| serde_json::from_value(id.clone()).map_err(|_| bad());
    let object_failure = crate::ide::authoring::object_failure;
    match command {
        MetadataCommand::CommonBinaryTemplateCreatePreview(_)
        | MetadataCommand::CommonBinaryTemplateCreateApply(_)
        | MetadataCommand::ExternalBinaryTemplateCreatePreview(_)
        | MetadataCommand::DocumentBinaryTemplateCreatePreview(_)
        | MetadataCommand::DataProcessorBinaryTemplateCreatePreview(_)
        | MetadataCommand::ReportBinaryTemplateCreatePreview(_)
        | MetadataCommand::DocumentBinaryTemplateCreateApply(_)
        | MetadataCommand::DataProcessorBinaryTemplateCreateApply(_)
        | MetadataCommand::ReportBinaryTemplateCreateApply(_)
        | MetadataCommand::ExternalBinaryTemplateCreateApply(_) => {
            create_binary_template_command(project, command)
        }
        MetadataCommand::CommonBinaryTemplate(args)
        | MetadataCommand::DocumentBinaryTemplate(args)
        | MetadataCommand::DataProcessorBinaryTemplate(args)
        | MetadataCommand::ReportBinaryTemplate(args)
        | MetadataCommand::ExternalBinaryTemplate(args) => {
            let id = args.object.as_ref().ok_or_else(bad)?;
            let id = parse_id(&json!(id))?;
            match command {
                MetadataCommand::DataProcessorBinaryTemplate(_) => {
                    project.data_processor_binary_template(&id)
                }
                MetadataCommand::ReportBinaryTemplate(_) => project.report_binary_template(&id),
                MetadataCommand::DocumentBinaryTemplate(_) => project.document_binary_template(&id),
                MetadataCommand::ExternalBinaryTemplate(_) => project.external_binary_template(&id),
                _ => project.common_binary_template(&id),
            }
            .map(|state| json!(state))
            .map_err(object_failure)
        }
        MetadataCommand::CommonBinaryTemplatePreview(args)
        | MetadataCommand::CommonBinaryTemplateApply(args)
        | MetadataCommand::DocumentBinaryTemplatePreview(args)
        | MetadataCommand::DataProcessorBinaryTemplatePreview(args)
        | MetadataCommand::ReportBinaryTemplatePreview(args)
        | MetadataCommand::DocumentBinaryTemplateApply(args)
        | MetadataCommand::DataProcessorBinaryTemplateApply(args)
        | MetadataCommand::ReportBinaryTemplateApply(args)
        | MetadataCommand::ExternalBinaryTemplatePreview(args)
        | MetadataCommand::ExternalBinaryTemplateApply(args) => {
            let (id, expected, output) = read_template_request(
                &args.input,
                matches!(
                    command,
                    MetadataCommand::CommonBinaryTemplateApply(_)
                        | MetadataCommand::DocumentBinaryTemplateApply(_)
                        | MetadataCommand::DataProcessorBinaryTemplateApply(_)
                        | MetadataCommand::ReportBinaryTemplateApply(_)
                        | MetadataCommand::ExternalBinaryTemplateApply(_)
                ),
            )?;
            let bytes = local_resource_bytes(&args.file, MAX_COMMON_TEMPLATE_BINARY_BYTES)?;
            match command {
                MetadataCommand::DataProcessorBinaryTemplatePreview(_)
                | MetadataCommand::DataProcessorBinaryTemplateApply(_) => project
                    .replace_data_processor_binary_template(
                        &id,
                        &expected,
                        &bytes,
                        output.as_deref(),
                    ),
                MetadataCommand::ReportBinaryTemplatePreview(_)
                | MetadataCommand::ReportBinaryTemplateApply(_) => project
                    .replace_report_binary_template(&id, &expected, &bytes, output.as_deref()),
                MetadataCommand::DocumentBinaryTemplatePreview(_)
                | MetadataCommand::DocumentBinaryTemplateApply(_) => project
                    .replace_document_binary_template(&id, &expected, &bytes, output.as_deref()),
                MetadataCommand::ExternalBinaryTemplatePreview(_)
                | MetadataCommand::ExternalBinaryTemplateApply(_) => project
                    .replace_external_binary_template(&id, &expected, &bytes, output.as_deref()),
                _ => project.replace_common_binary_template(
                    &id,
                    &expected,
                    &bytes,
                    output.as_deref(),
                ),
            }
            .map(|edit| json!(edit))
            .map_err(object_failure)
        }
        _ => Err(bad()),
    }
}

fn create_binary_template_command(
    project: &mut ProjectSession,
    command: &MetadataCommand,
) -> Result<Value, Value> {
    let bad = || failure("invalid_request");
    let parse_id = |id: &Value| serde_json::from_value(id.clone()).map_err(|_| bad());
    let object_failure = crate::ide::authoring::object_failure;
    match command {
        MetadataCommand::DocumentBinaryTemplateCreatePreview(args)
        | MetadataCommand::DataProcessorBinaryTemplateCreatePreview(args)
        | MetadataCommand::ReportBinaryTemplateCreatePreview(args) => {
            let field = match command {
                MetadataCommand::ReportBinaryTemplateCreatePreview(_) => "report",
                MetadataCommand::DataProcessorBinaryTemplateCreatePreview(_) => "dataProcessor",
                _ => "document",
            };
            let input = read_input(&args.input, &["schemaVersion", "name", field])?;
            let parent = parse_id(&input[field])?;
            let name = input["name"].as_str().ok_or_else(bad)?;
            let bytes = local_resource_bytes(&args.file, MAX_COMMON_TEMPLATE_BINARY_BYTES)?;
            match field {
                "report" => project.preview_create_report_binary_template(&parent, name, &bytes),
                "dataProcessor" => {
                    project.preview_create_data_processor_binary_template(&parent, name, &bytes)
                }
                _ => project.preview_create_document_binary_template(&parent, name, &bytes),
            }
            .map(|plan| crate::ide::authoring::object_plan(&plan))
            .map_err(object_failure)
        }
        MetadataCommand::DocumentBinaryTemplateCreateApply(args)
        | MetadataCommand::DataProcessorBinaryTemplateCreateApply(args)
        | MetadataCommand::ReportBinaryTemplateCreateApply(args) => {
            let prepared = read_template_creation_plan(&args.input)?;
            let bytes = local_resource_bytes(&args.file, MAX_COMMON_TEMPLATE_BINARY_BYTES)?;
            match command {
                MetadataCommand::ReportBinaryTemplateCreateApply(_) => {
                    project.apply_create_report_binary_template(&prepared, &bytes)
                }
                MetadataCommand::DataProcessorBinaryTemplateCreateApply(_) => {
                    project.apply_create_data_processor_binary_template(&prepared, &bytes)
                }
                _ => project.apply_create_document_binary_template(&prepared, &bytes),
            }
            .map(|result| crate::ide::authoring::object_result(&result))
            .map_err(object_failure)
        }
        MetadataCommand::CommonBinaryTemplateCreatePreview(args)
        | MetadataCommand::ExternalBinaryTemplateCreatePreview(args) => {
            let external = matches!(
                command,
                MetadataCommand::ExternalBinaryTemplateCreatePreview(_)
            );
            let fields: &[&str] = if external {
                &["schemaVersion", "name", "externalObject"]
            } else {
                &["schemaVersion", "name"]
            };
            let input = read_input(&args.input, fields)?;
            let name = input["name"].as_str().ok_or_else(bad)?;
            let bytes = local_resource_bytes(&args.file, MAX_COMMON_TEMPLATE_BINARY_BYTES)?;
            if external {
                project.preview_create_external_binary_template(
                    &parse_id(&input["externalObject"])?,
                    name,
                    &bytes,
                )
            } else {
                project.preview_create_common_binary_template(name, &bytes)
            }
            .map(|plan| crate::ide::authoring::object_plan(&plan))
            .map_err(object_failure)
        }
        MetadataCommand::CommonBinaryTemplateCreateApply(args)
        | MetadataCommand::ExternalBinaryTemplateCreateApply(args) => {
            let prepared = read_template_creation_plan(&args.input)?;
            let bytes = local_resource_bytes(&args.file, MAX_COMMON_TEMPLATE_BINARY_BYTES)?;
            if matches!(
                command,
                MetadataCommand::ExternalBinaryTemplateCreateApply(_)
            ) {
                project.apply_create_external_binary_template(&prepared, &bytes)
            } else {
                project.apply_create_common_binary_template(&prepared, &bytes)
            }
            .map(|result| crate::ide::authoring::object_result(&result))
            .map_err(object_failure)
        }
        _ => Err(bad()),
    }
}

fn resource_command(
    project: &mut ProjectSession,
    command: &MetadataCommand,
) -> Option<Result<Value, Value>> {
    Some(match command {
        MetadataCommand::CommonBinaryTemplate(_)
        | MetadataCommand::CommonBinaryTemplatePreview(_)
        | MetadataCommand::CommonBinaryTemplateApply(_)
        | MetadataCommand::CommonBinaryTemplateCreatePreview(_)
        | MetadataCommand::CommonBinaryTemplateCreateApply(_)
        | MetadataCommand::DocumentBinaryTemplate(_)
        | MetadataCommand::DataProcessorBinaryTemplate(_)
        | MetadataCommand::ReportBinaryTemplate(_)
        | MetadataCommand::DocumentBinaryTemplatePreview(_)
        | MetadataCommand::DataProcessorBinaryTemplatePreview(_)
        | MetadataCommand::ReportBinaryTemplatePreview(_)
        | MetadataCommand::DocumentBinaryTemplateApply(_)
        | MetadataCommand::DataProcessorBinaryTemplateApply(_)
        | MetadataCommand::ReportBinaryTemplateApply(_)
        | MetadataCommand::DocumentBinaryTemplateCreatePreview(_)
        | MetadataCommand::DataProcessorBinaryTemplateCreatePreview(_)
        | MetadataCommand::ReportBinaryTemplateCreatePreview(_)
        | MetadataCommand::DocumentBinaryTemplateCreateApply(_)
        | MetadataCommand::DataProcessorBinaryTemplateCreateApply(_)
        | MetadataCommand::ReportBinaryTemplateCreateApply(_)
        | MetadataCommand::ExternalBinaryTemplate(_)
        | MetadataCommand::ExternalBinaryTemplatePreview(_)
        | MetadataCommand::ExternalBinaryTemplateApply(_)
        | MetadataCommand::ExternalBinaryTemplateCreatePreview(_)
        | MetadataCommand::ExternalBinaryTemplateCreateApply(_) => {
            common_binary_template_command(project, command)
        }
        MetadataCommand::CommonSpreadsheetCells(_)
        | MetadataCommand::DocumentSpreadsheetCells(_)
        | MetadataCommand::ReportSpreadsheetCells(_)
        | MetadataCommand::DataProcessorSpreadsheetCells(_)
        | MetadataCommand::ExternalSpreadsheetCells(_) => {
            spreadsheet_cell_list_command(project, command)
        }
        MetadataCommand::CommonSpreadsheetCell(_)
        | MetadataCommand::CommonSpreadsheetCellPreview(_)
        | MetadataCommand::CommonSpreadsheetCellApply(_)
        | MetadataCommand::DocumentSpreadsheetCell(_)
        | MetadataCommand::DocumentSpreadsheetCellPreview(_)
        | MetadataCommand::DocumentSpreadsheetCellApply(_)
        | MetadataCommand::ReportSpreadsheetCell(_)
        | MetadataCommand::ReportSpreadsheetCellPreview(_)
        | MetadataCommand::ReportSpreadsheetCellApply(_)
        | MetadataCommand::DataProcessorSpreadsheetCell(_)
        | MetadataCommand::DataProcessorSpreadsheetCellPreview(_)
        | MetadataCommand::DataProcessorSpreadsheetCellApply(_)
        | MetadataCommand::ExternalSpreadsheetCell(_)
        | MetadataCommand::ExternalSpreadsheetCellPreview(_)
        | MetadataCommand::ExternalSpreadsheetCellApply(_) => {
            spreadsheet_cell_command(project, command)
        }
        MetadataCommand::DocumentSpreadsheetTemplateCreatePreview(_)
        | MetadataCommand::DocumentSpreadsheetTemplateCreateApply(_)
        | MetadataCommand::ReportSpreadsheetTemplateCreatePreview(_)
        | MetadataCommand::ReportSpreadsheetTemplateCreateApply(_)
        | MetadataCommand::DataProcessorSpreadsheetTemplateCreatePreview(_)
        | MetadataCommand::ExternalSpreadsheetTemplateCreatePreview(_)
        | MetadataCommand::DataProcessorSpreadsheetTemplateCreateApply(_)
        | MetadataCommand::ExternalSpreadsheetTemplateCreateApply(_) => {
            nested_spreadsheet_creation(project, command)
        }
        MetadataCommand::DocumentSpreadsheetTemplate(_)
        | MetadataCommand::DocumentSpreadsheetTemplatePreview(_)
        | MetadataCommand::DocumentSpreadsheetTemplateApply(_)
        | MetadataCommand::ReportSpreadsheetTemplate(_)
        | MetadataCommand::ReportSpreadsheetTemplatePreview(_)
        | MetadataCommand::ReportSpreadsheetTemplateApply(_)
        | MetadataCommand::DataProcessorSpreadsheetTemplate(_)
        | MetadataCommand::DataProcessorSpreadsheetTemplatePreview(_)
        | MetadataCommand::DataProcessorSpreadsheetTemplateApply(_)
        | MetadataCommand::ExternalSpreadsheetTemplate(_)
        | MetadataCommand::ExternalSpreadsheetTemplatePreview(_)
        | MetadataCommand::ExternalSpreadsheetTemplateApply(_)
        | MetadataCommand::CommonSpreadsheetTemplate(_)
        | MetadataCommand::CommonSpreadsheetTemplatePreview(_)
        | MetadataCommand::CommonSpreadsheetTemplateApply(_)
        | MetadataCommand::CommonSpreadsheetTemplateCreatePreview(_)
        | MetadataCommand::CommonSpreadsheetTemplateCreateApply(_) => {
            spreadsheet_template_command(project, command)
        }
        _ => return non_template_resource_command(project, command),
    })
}

fn non_template_resource_command(
    project: &mut ProjectSession,
    command: &MetadataCommand,
) -> Option<Result<Value, Value>> {
    Some(match command {
        MetadataCommand::RoleRights(_)
        | MetadataCommand::RoleRightsPreview(_)
        | MetadataCommand::RoleRightsApply(_)
        | MetadataCommand::RoleRestrictionPreview(_)
        | MetadataCommand::RoleRestrictionApply(_) => role_rights_command(project, command),
        MetadataCommand::StyleColorOverride(_)
        | MetadataCommand::StyleColorOverridePreview(_)
        | MetadataCommand::StyleColorOverrideApply(_)
        | MetadataCommand::StyleFontHeightOverride(_)
        | MetadataCommand::StyleFontHeightOverridePreview(_)
        | MetadataCommand::StyleFontHeightOverrideApply(_) => {
            style_color_override_command(project, command)
        }
        MetadataCommand::CommonPicture(_)
        | MetadataCommand::CommonPicturePreview(_)
        | MetadataCommand::CommonPictureApply(_) => common_picture_command(project, command),
        MetadataCommand::WsReference(_)
        | MetadataCommand::WsReferencePreview(_)
        | MetadataCommand::WsReferenceApply(_) => ws_reference_command(project, command),
        _ => return text_resource_command(project, command),
    })
}

fn text_resource_command(
    project: &mut ProjectSession,
    command: &MetadataCommand,
) -> Option<Result<Value, Value>> {
    Some(match command {
        MetadataCommand::CommonTextTemplate(_)
        | MetadataCommand::CommonTextTemplateCreatePreview(_)
        | MetadataCommand::CommonTextTemplateCreateApply(_)
        | MetadataCommand::CommonTextTemplatePreview(_)
        | MetadataCommand::CommonTextTemplateApply(_)
        | MetadataCommand::DocumentTextTemplate(_)
        | MetadataCommand::DataProcessorTextTemplate(_)
        | MetadataCommand::ReportTextTemplate(_)
        | MetadataCommand::DocumentTextTemplatePreview(_)
        | MetadataCommand::DataProcessorTextTemplatePreview(_)
        | MetadataCommand::ReportTextTemplatePreview(_)
        | MetadataCommand::DocumentTextTemplateApply(_)
        | MetadataCommand::DataProcessorTextTemplateApply(_)
        | MetadataCommand::ReportTextTemplateApply(_)
        | MetadataCommand::DocumentTextTemplateCreatePreview(_)
        | MetadataCommand::DocumentTextTemplateCreateApply(_)
        | MetadataCommand::DataProcessorTextTemplateCreatePreview(_)
        | MetadataCommand::ReportTextTemplateCreatePreview(_)
        | MetadataCommand::DataProcessorTextTemplateCreateApply(_)
        | MetadataCommand::ReportTextTemplateCreateApply(_)
        | MetadataCommand::ExternalTextTemplate(_)
        | MetadataCommand::ExternalTextTemplatePreview(_)
        | MetadataCommand::ExternalTextTemplateApply(_)
        | MetadataCommand::ExternalTextTemplateCreatePreview(_)
        | MetadataCommand::ExternalTextTemplateCreateApply(_) => {
            common_text_template_command(project, command)
        }
        _ => return html_resource_command(project, command),
    })
}

fn html_resource_command(
    project: &mut ProjectSession,
    command: &MetadataCommand,
) -> Option<Result<Value, Value>> {
    Some(match command {
        MetadataCommand::CommonHtmlPageAdd(_)
        | MetadataCommand::CommonHtmlPageAddPreview(_)
        | MetadataCommand::CommonHtmlPageAddApply(_) => common_html_page_add(project, command),
        MetadataCommand::CommonHtmlTemplateCreatePreview(_)
        | MetadataCommand::CommonHtmlTemplateCreateApply(_)
        | MetadataCommand::DataProcessorHtmlTemplateCreatePreview(_)
        | MetadataCommand::DataProcessorHtmlTemplateCreateApply(_) => {
            common_html_template_creation(project, command)
        }
        MetadataCommand::CommonHtmlTemplate(_)
        | MetadataCommand::CommonHtmlTemplatePreview(_)
        | MetadataCommand::CommonHtmlTemplateApply(_)
        | MetadataCommand::ExternalHtmlTemplate(_)
        | MetadataCommand::DataProcessorHtmlTemplate(_)
        | MetadataCommand::DataProcessorHtmlTemplatePreview(_)
        | MetadataCommand::DataProcessorHtmlTemplateApply(_)
        | MetadataCommand::ExternalHtmlTemplatePreview(_)
        | MetadataCommand::ExternalHtmlTemplateApply(_) => {
            common_html_template_command(project, command)
        }
        MetadataCommand::ExternalHtmlTemplateCreatePreview(_)
        | MetadataCommand::ExternalHtmlTemplateCreateApply(_) => {
            external_html_template_creation(project, command)
        }
        _ => return None,
    })
}

fn require_cell_scope(args: &Value, owner: Option<&str>) -> Result<(), Value> {
    let Some(id) = args["objectId"].as_str() else {
        return Err(failure("invalid_request"));
    };
    let matches = owner.map_or_else(
        || id.starts_with("common-template:") && !id.contains('/'),
        |owner| {
            id.strip_prefix(owner)
                .and_then(|nested| nested.split_once("/template:"))
                .is_some_and(|(name, template)| {
                    !name.is_empty()
                        && !template.is_empty()
                        && !name.contains('/')
                        && !template.contains('/')
                })
        },
    );
    if matches {
        Ok(())
    } else {
        Err(failure("invalid_request"))
    }
}

fn spreadsheet_cell_list_command(
    project: &ProjectSession,
    command: &MetadataCommand,
) -> Result<Value, Value> {
    let (args, owner, external) = match command {
        MetadataCommand::CommonSpreadsheetCells(args) => (args, None, false),
        MetadataCommand::DocumentSpreadsheetCells(args) => (args, Some("document:"), false),
        MetadataCommand::ReportSpreadsheetCells(args) => (args, Some("report:"), false),
        MetadataCommand::DataProcessorSpreadsheetCells(args) => {
            (args, Some("data-processor:"), false)
        }
        MetadataCommand::ExternalSpreadsheetCells(args) => (args, None, true),
        _ => return Err(failure("invalid_request")),
    };
    let args = read_input(&args.input, &["schemaVersion", "objectId", "cursor"])?;
    if !external {
        require_cell_scope(&args, owner)?;
    }
    crate::ide::spreadsheet_cells(project, &args, external)
}

fn spreadsheet_cell_command(
    project: &mut ProjectSession,
    command: &MetadataCommand,
) -> Result<Value, Value> {
    let bad = || failure("invalid_request");
    let (path, read_only, apply, owner, external) = match command {
        MetadataCommand::CommonSpreadsheetCell(args) => (&args.input, true, false, None, false),
        MetadataCommand::CommonSpreadsheetCellPreview(args) => {
            (&args.input, false, false, None, false)
        }
        MetadataCommand::CommonSpreadsheetCellApply(args) => {
            (&args.input, false, true, None, false)
        }
        MetadataCommand::DocumentSpreadsheetCell(args) => {
            (&args.input, true, false, Some("document:"), false)
        }
        MetadataCommand::DocumentSpreadsheetCellPreview(args) => {
            (&args.input, false, false, Some("document:"), false)
        }
        MetadataCommand::DocumentSpreadsheetCellApply(args) => {
            (&args.input, false, true, Some("document:"), false)
        }
        MetadataCommand::ReportSpreadsheetCell(args) => {
            (&args.input, true, false, Some("report:"), false)
        }
        MetadataCommand::ReportSpreadsheetCellPreview(args) => {
            (&args.input, false, false, Some("report:"), false)
        }
        MetadataCommand::ReportSpreadsheetCellApply(args) => {
            (&args.input, false, true, Some("report:"), false)
        }
        MetadataCommand::DataProcessorSpreadsheetCell(args) => {
            (&args.input, true, false, Some("data-processor:"), false)
        }
        MetadataCommand::DataProcessorSpreadsheetCellPreview(args) => {
            (&args.input, false, false, Some("data-processor:"), false)
        }
        MetadataCommand::DataProcessorSpreadsheetCellApply(args) => {
            (&args.input, false, true, Some("data-processor:"), false)
        }
        MetadataCommand::ExternalSpreadsheetCell(args) => (&args.input, true, false, None, true),
        MetadataCommand::ExternalSpreadsheetCellPreview(args) => {
            (&args.input, false, false, None, true)
        }
        MetadataCommand::ExternalSpreadsheetCellApply(args) => {
            (&args.input, false, true, None, true)
        }
        _ => return Err(bad()),
    };
    let allowed = [
        "schemaVersion",
        "objectId",
        "cell",
        "snapshot",
        "text",
        "outputSnapshot",
    ];
    let args = read_input(
        path,
        &allowed[..if read_only {
            3
        } else if apply {
            6
        } else {
            5
        }],
    )?;
    if !external {
        require_cell_scope(&args, owner)?;
    }
    crate::ide::spreadsheet_cell(project, &args, read_only, apply, external)
}

fn nested_spreadsheet_creation(
    project: &mut ProjectSession,
    command: &MetadataCommand,
) -> Result<Value, Value> {
    match command {
        MetadataCommand::DocumentSpreadsheetTemplateCreatePreview(args)
        | MetadataCommand::ReportSpreadsheetTemplateCreatePreview(args)
        | MetadataCommand::DataProcessorSpreadsheetTemplateCreatePreview(args)
        | MetadataCommand::ExternalSpreadsheetTemplateCreatePreview(args) => {
            let report = matches!(
                command,
                MetadataCommand::ReportSpreadsheetTemplateCreatePreview(_)
            );
            let processor = matches!(
                command,
                MetadataCommand::DataProcessorSpreadsheetTemplateCreatePreview(_)
            );
            let external = matches!(
                command,
                MetadataCommand::ExternalSpreadsheetTemplateCreatePreview(_)
            );
            let field = if external {
                "externalObject"
            } else if processor {
                "dataProcessor"
            } else if report {
                "report"
            } else {
                "document"
            };
            let input = read_input(&args.input, &["schemaVersion", "name", field])?;
            let bad = || failure("invalid_request");
            let owner = serde_json::from_value(input[field].clone()).map_err(|_| bad())?;
            let name = input["name"].as_str().ok_or_else(bad)?;
            let bytes = local_resource_bytes(&args.file, MAX_COMMON_SPREADSHEET_BYTES)?;
            if external {
                project.preview_create_external_spreadsheet_template(&owner, name, &bytes)
            } else if processor {
                project.preview_create_data_processor_spreadsheet_template(&owner, name, &bytes)
            } else if report {
                project.preview_create_report_spreadsheet_template(&owner, name, &bytes)
            } else {
                project.preview_create_document_spreadsheet_template(&owner, name, &bytes)
            }
            .map(|plan| crate::ide::authoring::object_plan(&plan))
            .map_err(crate::ide::authoring::object_failure)
        }
        MetadataCommand::DocumentSpreadsheetTemplateCreateApply(args)
        | MetadataCommand::ReportSpreadsheetTemplateCreateApply(args)
        | MetadataCommand::DataProcessorSpreadsheetTemplateCreateApply(args)
        | MetadataCommand::ExternalSpreadsheetTemplateCreateApply(args) => {
            let prepared = read_template_creation_plan(&args.input)?;
            let bytes = local_resource_bytes(&args.file, MAX_COMMON_SPREADSHEET_BYTES)?;
            if matches!(
                command,
                MetadataCommand::ExternalSpreadsheetTemplateCreateApply(_)
            ) {
                project.apply_create_external_spreadsheet_template(&prepared, &bytes)
            } else if matches!(
                command,
                MetadataCommand::DataProcessorSpreadsheetTemplateCreateApply(_)
            ) {
                project.apply_create_data_processor_spreadsheet_template(&prepared, &bytes)
            } else if matches!(
                command,
                MetadataCommand::ReportSpreadsheetTemplateCreateApply(_)
            ) {
                project.apply_create_report_spreadsheet_template(&prepared, &bytes)
            } else {
                project.apply_create_document_spreadsheet_template(&prepared, &bytes)
            }
            .map(|result| crate::ide::authoring::object_result(&result))
            .map_err(crate::ide::authoring::object_failure)
        }
        _ => Err(failure("invalid_request")),
    }
}

fn spreadsheet_template_command(
    project: &mut ProjectSession,
    command: &MetadataCommand,
) -> Result<Value, Value> {
    let bad = || failure("invalid_request");
    let object_failure = crate::ide::authoring::object_failure;
    match command {
        MetadataCommand::CommonSpreadsheetTemplate(args)
        | MetadataCommand::DocumentSpreadsheetTemplate(args)
        | MetadataCommand::ReportSpreadsheetTemplate(args)
        | MetadataCommand::DataProcessorSpreadsheetTemplate(args)
        | MetadataCommand::ExternalSpreadsheetTemplate(args) => {
            let id = args.object.as_ref().ok_or_else(bad)?;
            let id = serde_json::from_value(json!(id)).map_err(|_| bad())?;
            let state = match command {
                MetadataCommand::DocumentSpreadsheetTemplate(_) => {
                    project.document_spreadsheet_template(&id)
                }
                MetadataCommand::ReportSpreadsheetTemplate(_) => {
                    project.report_spreadsheet_template(&id)
                }
                MetadataCommand::DataProcessorSpreadsheetTemplate(_) => {
                    project.data_processor_spreadsheet_template(&id)
                }
                MetadataCommand::ExternalSpreadsheetTemplate(_) => {
                    project.external_spreadsheet_template(&id)
                }
                _ => project.common_spreadsheet_template(&id),
            };
            state.map(|state| json!(state)).map_err(object_failure)
        }
        MetadataCommand::CommonSpreadsheetTemplateCreatePreview(args) => {
            let input = read_input(&args.input, &["schemaVersion", "name"])?;
            let name = input["name"].as_str().ok_or_else(bad)?;
            let bytes = local_resource_bytes(&args.file, MAX_COMMON_SPREADSHEET_BYTES)?;
            project
                .preview_create_common_spreadsheet_template(name, &bytes)
                .map(|plan| crate::ide::authoring::object_plan(&plan))
                .map_err(object_failure)
        }
        MetadataCommand::CommonSpreadsheetTemplateCreateApply(args) => {
            let input = read_json(&args.input)?;
            let plan = &input["result"];
            if input["schema_version"] != 1 || plan["schemaVersion"] != 1 || plan["valid"] != true {
                return Err(bad());
            }
            let prepared: PreparedObject =
                serde_json::from_value(plan["prepared"].clone()).map_err(|_| bad())?;
            let bytes = local_resource_bytes(&args.file, MAX_COMMON_SPREADSHEET_BYTES)?;
            project
                .apply_create_common_spreadsheet_template(&prepared, &bytes)
                .map(|result| crate::ide::authoring::object_result(&result))
                .map_err(object_failure)
        }
        MetadataCommand::CommonSpreadsheetTemplatePreview(args)
        | MetadataCommand::CommonSpreadsheetTemplateApply(args)
        | MetadataCommand::DocumentSpreadsheetTemplatePreview(args)
        | MetadataCommand::DocumentSpreadsheetTemplateApply(args)
        | MetadataCommand::ReportSpreadsheetTemplatePreview(args)
        | MetadataCommand::ReportSpreadsheetTemplateApply(args)
        | MetadataCommand::DataProcessorSpreadsheetTemplatePreview(args)
        | MetadataCommand::DataProcessorSpreadsheetTemplateApply(args)
        | MetadataCommand::ExternalSpreadsheetTemplatePreview(args)
        | MetadataCommand::ExternalSpreadsheetTemplateApply(args) => {
            let (id, expected, output) = read_template_request(
                &args.input,
                matches!(
                    command,
                    MetadataCommand::CommonSpreadsheetTemplateApply(_)
                        | MetadataCommand::DocumentSpreadsheetTemplateApply(_)
                        | MetadataCommand::ReportSpreadsheetTemplateApply(_)
                        | MetadataCommand::DataProcessorSpreadsheetTemplateApply(_)
                        | MetadataCommand::ExternalSpreadsheetTemplateApply(_)
                ),
            )?;
            let bytes = local_resource_bytes(&args.file, MAX_COMMON_SPREADSHEET_BYTES)?;
            let replace = match command {
                MetadataCommand::DataProcessorSpreadsheetTemplatePreview(_)
                | MetadataCommand::DataProcessorSpreadsheetTemplateApply(_) => {
                    ProjectSession::replace_data_processor_spreadsheet_template
                }
                MetadataCommand::ReportSpreadsheetTemplatePreview(_)
                | MetadataCommand::ReportSpreadsheetTemplateApply(_) => {
                    ProjectSession::replace_report_spreadsheet_template
                }
                MetadataCommand::DocumentSpreadsheetTemplatePreview(_)
                | MetadataCommand::DocumentSpreadsheetTemplateApply(_) => {
                    ProjectSession::replace_document_spreadsheet_template
                }
                MetadataCommand::ExternalSpreadsheetTemplatePreview(_)
                | MetadataCommand::ExternalSpreadsheetTemplateApply(_) => {
                    ProjectSession::replace_external_spreadsheet_template
                }
                _ => ProjectSession::replace_common_spreadsheet_template,
            };
            let edit = replace(project, &id, &expected, &bytes, output.as_deref());
            edit.map(|edit| json!(edit)).map_err(object_failure)
        }
        _ => Err(bad()),
    }
}

fn read_template_request(
    path: &Path,
    apply: bool,
) -> Result<(ObjectId, String, Option<String>), Value> {
    let bad = || failure("invalid_request");
    let allowed = ["schemaVersion", "objectId", "snapshot", "outputSnapshot"];
    let input = read_input(path, if apply { &allowed } else { &allowed[..3] })?;
    let id = serde_json::from_value(input["objectId"].clone()).map_err(|_| bad())?;
    let expected = input["snapshot"].as_str().ok_or_else(bad)?.into();
    let output = if apply {
        Some(input["outputSnapshot"].as_str().ok_or_else(bad)?.into())
    } else {
        None
    };
    Ok((id, expected, output))
}

fn read_template_creation_plan(path: &std::path::Path) -> Result<PreparedObject, Value> {
    template_creation_plan(&read_json(path)?)
}

fn template_creation_plan(input: &Value) -> Result<PreparedObject, Value> {
    let plan = &input["result"];
    if input["schema_version"] != 1 || plan["schemaVersion"] != 1 || plan["valid"] != true {
        return Err(failure("invalid_request"));
    }
    serde_json::from_value(plan["prepared"].clone()).map_err(|_| failure("invalid_request"))
}

fn common_text_template_command(
    project: &mut ProjectSession,
    command: &MetadataCommand,
) -> Result<Value, Value> {
    let object_failure = crate::ide::authoring::object_failure;
    let parse_id =
        |id: &Value| serde_json::from_value(id.clone()).map_err(|_| failure("invalid_request"));
    match command {
        MetadataCommand::CommonTextTemplateCreatePreview(_)
        | MetadataCommand::CommonTextTemplateCreateApply(_)
        | MetadataCommand::ExternalTextTemplateCreatePreview(_)
        | MetadataCommand::DocumentTextTemplateCreatePreview(_)
        | MetadataCommand::DocumentTextTemplateCreateApply(_)
        | MetadataCommand::DataProcessorTextTemplateCreatePreview(_)
        | MetadataCommand::ReportTextTemplateCreatePreview(_)
        | MetadataCommand::DataProcessorTextTemplateCreateApply(_)
        | MetadataCommand::ReportTextTemplateCreateApply(_)
        | MetadataCommand::ExternalTextTemplateCreateApply(_) => {
            create_text_template_command(project, command)
        }
        MetadataCommand::CommonTextTemplate(args)
        | MetadataCommand::DocumentTextTemplate(args)
        | MetadataCommand::DataProcessorTextTemplate(args)
        | MetadataCommand::ReportTextTemplate(args)
        | MetadataCommand::ExternalTextTemplate(args) => {
            let id = args
                .object
                .as_ref()
                .ok_or_else(|| failure("invalid_request"))?;
            let id = parse_id(&json!(id))?;
            match command {
                MetadataCommand::DocumentTextTemplate(_) => project.document_text_template(&id),
                MetadataCommand::DataProcessorTextTemplate(_) => {
                    project.data_processor_text_template(&id)
                }
                MetadataCommand::ReportTextTemplate(_) => project.report_text_template(&id),
                MetadataCommand::ExternalTextTemplate(_) => project.external_text_template(&id),
                _ => project.common_text_template(&id),
            }
            .map(|state| json!(state))
            .map_err(object_failure)
        }
        MetadataCommand::CommonTextTemplatePreview(args)
        | MetadataCommand::CommonTextTemplateApply(args)
        | MetadataCommand::DocumentTextTemplatePreview(args)
        | MetadataCommand::DataProcessorTextTemplatePreview(args)
        | MetadataCommand::ReportTextTemplatePreview(args)
        | MetadataCommand::DocumentTextTemplateApply(args)
        | MetadataCommand::DataProcessorTextTemplateApply(args)
        | MetadataCommand::ReportTextTemplateApply(args)
        | MetadataCommand::ExternalTextTemplatePreview(args)
        | MetadataCommand::ExternalTextTemplateApply(args) => {
            let input = read_input(
                &args.input,
                &["schemaVersion", "objectId", "snapshot", "outputSnapshot"],
            )?;
            let id = parse_id(&input["objectId"])?;
            let snapshot = input["snapshot"]
                .as_str()
                .ok_or_else(|| failure("invalid_request"))?;
            let output = if matches!(
                command,
                MetadataCommand::CommonTextTemplateApply(_)
                    | MetadataCommand::DocumentTextTemplateApply(_)
                    | MetadataCommand::DataProcessorTextTemplateApply(_)
                    | MetadataCommand::ReportTextTemplateApply(_)
                    | MetadataCommand::ExternalTextTemplateApply(_)
            ) {
                Some(
                    input["outputSnapshot"]
                        .as_str()
                        .ok_or_else(|| failure("invalid_request"))?,
                )
            } else {
                None
            };
            let text = local_resource_bytes(&args.text, MAX_COMMON_TEMPLATE_TEXT_BYTES)?;
            match command {
                MetadataCommand::DocumentTextTemplatePreview(_)
                | MetadataCommand::DocumentTextTemplateApply(_) => {
                    project.replace_document_text_template(&id, snapshot, &text, output)
                }
                MetadataCommand::DataProcessorTextTemplatePreview(_)
                | MetadataCommand::DataProcessorTextTemplateApply(_) => {
                    project.replace_data_processor_text_template(&id, snapshot, &text, output)
                }
                MetadataCommand::ReportTextTemplatePreview(_)
                | MetadataCommand::ReportTextTemplateApply(_) => {
                    project.replace_report_text_template(&id, snapshot, &text, output)
                }
                MetadataCommand::ExternalTextTemplatePreview(_)
                | MetadataCommand::ExternalTextTemplateApply(_) => {
                    project.replace_external_text_template(&id, snapshot, &text, output)
                }
                _ => project.replace_common_text_template(&id, snapshot, &text, output),
            }
            .map(|edit| json!(edit))
            .map_err(object_failure)
        }
        _ => Err(failure("invalid_request")),
    }
}

fn create_text_template_command(
    project: &mut ProjectSession,
    command: &MetadataCommand,
) -> Result<Value, Value> {
    let parse_id =
        |id: &Value| serde_json::from_value(id.clone()).map_err(|_| failure("invalid_request"));
    match command {
        MetadataCommand::DocumentTextTemplateCreatePreview(args)
        | MetadataCommand::DataProcessorTextTemplateCreatePreview(args)
        | MetadataCommand::ReportTextTemplateCreatePreview(args) => {
            let field = match command {
                MetadataCommand::ReportTextTemplateCreatePreview(_) => "report",
                MetadataCommand::DataProcessorTextTemplateCreatePreview(_) => "dataProcessor",
                _ => "document",
            };
            let input = read_input(&args.input, &["schemaVersion", "name", field])?;
            let name = input["name"]
                .as_str()
                .ok_or_else(|| failure("invalid_request"))?;
            let bytes = local_resource_bytes(&args.text, MAX_COMMON_TEMPLATE_TEXT_BYTES)?;
            let parent = parse_id(&input[field])?;
            match field {
                "report" => project.preview_create_report_text_template(&parent, name, &bytes),
                "dataProcessor" => {
                    project.preview_create_data_processor_text_template(&parent, name, &bytes)
                }
                _ => project.preview_create_document_text_template(&parent, name, &bytes),
            }
            .map(|plan| crate::ide::authoring::object_plan(&plan))
            .map_err(crate::ide::authoring::object_failure)
        }
        MetadataCommand::DocumentTextTemplateCreateApply(args)
        | MetadataCommand::DataProcessorTextTemplateCreateApply(args)
        | MetadataCommand::ReportTextTemplateCreateApply(args) => {
            let prepared = read_template_creation_plan(&args.input)?;
            let bytes = local_resource_bytes(&args.text, MAX_COMMON_TEMPLATE_TEXT_BYTES)?;
            match command {
                MetadataCommand::ReportTextTemplateCreateApply(_) => {
                    project.apply_create_report_text_template(&prepared, &bytes)
                }
                MetadataCommand::DataProcessorTextTemplateCreateApply(_) => {
                    project.apply_create_data_processor_text_template(&prepared, &bytes)
                }
                _ => project.apply_create_document_text_template(&prepared, &bytes),
            }
            .map(|result| crate::ide::authoring::object_result(&result))
            .map_err(crate::ide::authoring::object_failure)
        }
        MetadataCommand::CommonTextTemplateCreatePreview(args)
        | MetadataCommand::ExternalTextTemplateCreatePreview(args) => {
            let external = matches!(
                command,
                MetadataCommand::ExternalTextTemplateCreatePreview(_)
            );
            let fields: &[&str] = if external {
                &["schemaVersion", "name", "externalObject"]
            } else {
                &["schemaVersion", "name"]
            };
            let input = read_input(&args.input, fields)?;
            let name = input["name"]
                .as_str()
                .ok_or_else(|| failure("invalid_request"))?;
            let text = local_resource_bytes(&args.text, MAX_COMMON_TEMPLATE_TEXT_BYTES)?;
            if external {
                project.preview_create_external_text_template(
                    &parse_id(&input["externalObject"])?,
                    name,
                    &text,
                )
            } else {
                project.preview_create_common_text_template(name, &text)
            }
            .map(|plan| crate::ide::authoring::object_plan(&plan))
            .map_err(crate::ide::authoring::object_failure)
        }
        MetadataCommand::CommonTextTemplateCreateApply(args)
        | MetadataCommand::ExternalTextTemplateCreateApply(args) => {
            let prepared = read_template_creation_plan(&args.input)?;
            let text = local_resource_bytes(&args.text, MAX_COMMON_TEMPLATE_TEXT_BYTES)?;
            if matches!(command, MetadataCommand::ExternalTextTemplateCreateApply(_)) {
                project.apply_create_external_text_template(&prepared, &text)
            } else {
                project.apply_create_common_text_template(&prepared, &text)
            }
            .map(|result| crate::ide::authoring::object_result(&result))
            .map_err(crate::ide::authoring::object_failure)
        }
        _ => Err(failure("invalid_request")),
    }
}

fn common_html_page_add(
    project: &mut ProjectSession,
    command: &MetadataCommand,
) -> Result<Value, Value> {
    let parse_id = |value: &Value| {
        serde_json::from_value(value.clone()).map_err(|_| failure("invalid_request"))
    };
    let object_failure = crate::ide::authoring::object_failure;
    match command {
        MetadataCommand::CommonHtmlPageAdd(args) => {
            let id = parse_id(&json!(
                args.object
                    .as_ref()
                    .ok_or_else(|| failure("invalid_request"))?
            ))?;
            project
                .common_html_page_add_state(&id)
                .map(|state| json!(state))
                .map_err(object_failure)
        }
        MetadataCommand::CommonHtmlPageAddPreview(args)
        | MetadataCommand::CommonHtmlPageAddApply(args) => {
            let input = read_input(
                &args.input,
                &[
                    "schemaVersion",
                    "objectId",
                    "languageObject",
                    "snapshot",
                    "outputSnapshot",
                ],
            )?;
            let id = parse_id(&input["objectId"])?;
            let language = parse_id(&input["languageObject"])?;
            let snapshot = input["snapshot"]
                .as_str()
                .ok_or_else(|| failure("invalid_request"))?;
            let output = if matches!(command, MetadataCommand::CommonHtmlPageAddApply(_)) {
                Some(
                    input["outputSnapshot"]
                        .as_str()
                        .ok_or_else(|| failure("invalid_request"))?,
                )
            } else {
                None
            };
            let html = local_resource_bytes(&args.html, MAX_COMMON_TEMPLATE_TEXT_BYTES)?;
            project
                .add_common_html_page(&id, &language, snapshot, &html, output)
                .map(|edit| json!(edit))
                .map_err(object_failure)
        }
        _ => Err(failure("invalid_request")),
    }
}

fn external_html_template_creation(
    project: &mut ProjectSession,
    command: &MetadataCommand,
) -> Result<Value, Value> {
    let object_failure = crate::ide::authoring::object_failure;
    let parse_id =
        |id: &Value| serde_json::from_value(id.clone()).map_err(|_| failure("invalid_request"));
    match command {
        MetadataCommand::ExternalHtmlTemplateCreatePreview(args) => {
            let input = read_input(
                &args.input,
                &["schemaVersion", "name", "externalObject", "language"],
            )?;
            let name = input["name"]
                .as_str()
                .ok_or_else(|| failure("invalid_request"))?;
            let language = input["language"]
                .as_str()
                .ok_or_else(|| failure("invalid_request"))?;
            let owner = parse_id(&input["externalObject"])?;
            let html = local_resource_bytes(&args.html, MAX_COMMON_TEMPLATE_TEXT_BYTES)?;
            let plan = project
                .preview_create_external_html_template(&owner, name, language, &html)
                .map_err(object_failure)?;
            let mut result = crate::ide::authoring::object_plan(&plan);
            result["language"] = json!(language);
            Ok(result)
        }
        MetadataCommand::ExternalHtmlTemplateCreateApply(args) => {
            let input = read_json(&args.input)?;
            let prepared = template_creation_plan(&input)?;
            let language = input["result"]["language"]
                .as_str()
                .ok_or_else(|| failure("invalid_request"))?;
            let html = local_resource_bytes(&args.html, MAX_COMMON_TEMPLATE_TEXT_BYTES)?;
            project
                .apply_create_external_html_template(&prepared, language, &html)
                .map(|result| crate::ide::authoring::object_result(&result))
                .map_err(object_failure)
        }
        _ => Err(failure("invalid_request")),
    }
}

fn common_html_template_creation(
    project: &mut ProjectSession,
    command: &MetadataCommand,
) -> Result<Value, Value> {
    let object_failure = crate::ide::authoring::object_failure;
    let parse_id =
        |id: &Value| serde_json::from_value(id.clone()).map_err(|_| failure("invalid_request"));
    match command {
        MetadataCommand::CommonHtmlTemplateCreatePreview(args)
        | MetadataCommand::DataProcessorHtmlTemplateCreatePreview(args) => {
            let owned = matches!(
                command,
                MetadataCommand::DataProcessorHtmlTemplateCreatePreview(_)
            );
            let fields: &[&str] = if owned {
                &["schemaVersion", "name", "languageObject", "dataProcessor"]
            } else {
                &["schemaVersion", "name", "languageObject"]
            };
            let input = read_input(&args.input, fields)?;
            let name = input["name"]
                .as_str()
                .ok_or_else(|| failure("invalid_request"))?;
            let language = parse_id(&input["languageObject"])?;
            let html = local_resource_bytes(&args.html, MAX_COMMON_TEMPLATE_TEXT_BYTES)?;
            let plan = if owned {
                project.preview_create_data_processor_html_template(
                    &parse_id(&input["dataProcessor"])?,
                    name,
                    &language,
                    &html,
                )
            } else {
                project.preview_create_common_html_template(name, &language, &html)
            }
            .map_err(object_failure)?;
            let mut result = crate::ide::authoring::object_plan(&plan);
            result["languageObject"] = json!(language);
            Ok(result)
        }
        MetadataCommand::CommonHtmlTemplateCreateApply(args)
        | MetadataCommand::DataProcessorHtmlTemplateCreateApply(args) => {
            let input = read_json(&args.input)?;
            let prepared = template_creation_plan(&input)?;
            let language = parse_id(&input["result"]["languageObject"])?;
            let html = local_resource_bytes(&args.html, MAX_COMMON_TEMPLATE_TEXT_BYTES)?;
            let result = if matches!(
                command,
                MetadataCommand::DataProcessorHtmlTemplateCreateApply(_)
            ) {
                project.apply_create_data_processor_html_template(&prepared, &language, &html)
            } else {
                project.apply_create_common_html_template(&prepared, &language, &html)
            };
            result
                .map(|result| crate::ide::authoring::object_result(&result))
                .map_err(object_failure)
        }
        _ => Err(failure("invalid_request")),
    }
}

fn common_html_template_command(
    project: &mut ProjectSession,
    command: &MetadataCommand,
) -> Result<Value, Value> {
    let object_failure = crate::ide::authoring::object_failure;
    let parse_id =
        |id: &Value| serde_json::from_value(id.clone()).map_err(|_| failure("invalid_request"));
    match command {
        MetadataCommand::CommonHtmlTemplate(args)
        | MetadataCommand::ExternalHtmlTemplate(args)
        | MetadataCommand::DataProcessorHtmlTemplate(args) => {
            let id = parse_id(&json!(args.object))?;
            if matches!(command, MetadataCommand::ExternalHtmlTemplate(_)) {
                project.external_html_template(&id, &args.language)
            } else if matches!(command, MetadataCommand::DataProcessorHtmlTemplate(_)) {
                project.data_processor_html_template(&id, &args.language)
            } else {
                project.common_html_template(&id, &args.language)
            }
            .map(|state| json!(state))
            .map_err(object_failure)
        }
        MetadataCommand::CommonHtmlTemplatePreview(args)
        | MetadataCommand::CommonHtmlTemplateApply(args)
        | MetadataCommand::DataProcessorHtmlTemplatePreview(args)
        | MetadataCommand::DataProcessorHtmlTemplateApply(args)
        | MetadataCommand::ExternalHtmlTemplatePreview(args)
        | MetadataCommand::ExternalHtmlTemplateApply(args) => {
            let input = read_input(
                &args.input,
                &[
                    "schemaVersion",
                    "objectId",
                    "language",
                    "snapshot",
                    "outputSnapshot",
                ],
            )?;
            let id = parse_id(&input["objectId"])?;
            let required = |key| {
                input[key]
                    .as_str()
                    .ok_or_else(|| failure("invalid_request"))
            };
            let language = required("language")?;
            let output = if matches!(
                command,
                MetadataCommand::CommonHtmlTemplateApply(_)
                    | MetadataCommand::DataProcessorHtmlTemplateApply(_)
                    | MetadataCommand::ExternalHtmlTemplateApply(_)
            ) {
                Some(required("outputSnapshot")?)
            } else {
                None
            };
            let html = local_resource_bytes(&args.html, MAX_COMMON_TEMPLATE_TEXT_BYTES)?;
            let replace = match command {
                MetadataCommand::ExternalHtmlTemplatePreview(_)
                | MetadataCommand::ExternalHtmlTemplateApply(_) => {
                    ProjectSession::replace_external_html_template
                }
                MetadataCommand::DataProcessorHtmlTemplatePreview(_)
                | MetadataCommand::DataProcessorHtmlTemplateApply(_) => {
                    ProjectSession::replace_data_processor_html_template
                }
                _ => ProjectSession::replace_common_html_template,
            };
            let edit = replace(project, &id, language, required("snapshot")?, &html, output)
                .map_err(object_failure)?;
            let mut result = json!(edit);
            result["language"] = json!(language);
            Ok(result)
        }
        _ => Err(failure("invalid_request")),
    }
}

fn local_resource_bytes(path: &Path, limit: usize) -> Result<Vec<u8>, Value> {
    let info = std::fs::metadata(path).map_err(|_| failure("input_unavailable"))?;
    if !info.is_file() {
        return Err(failure("input_unavailable"));
    }
    if info.len() > limit as u64 {
        return Err(failure("input_too_large"));
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .map_err(|_| failure("input_unavailable"))?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| failure("input_unavailable"))?;
    if bytes.len() > limit {
        return Err(failure("input_too_large"));
    }
    Ok(bytes)
}

fn style_color_override_command(
    project: &mut ProjectSession,
    command: &MetadataCommand,
) -> Result<Value, Value> {
    let parse_id =
        |id: &Value| serde_json::from_value(id.clone()).map_err(|_| failure("invalid_request"));
    let fail = crate::ide::authoring::object_failure;
    let font = matches!(
        command,
        MetadataCommand::StyleFontHeightOverride(_)
            | MetadataCommand::StyleFontHeightOverridePreview(_)
            | MetadataCommand::StyleFontHeightOverrideApply(_)
    );
    match command {
        MetadataCommand::StyleColorOverride(args)
        | MetadataCommand::StyleFontHeightOverride(args) => {
            let style = parse_id(&json!(args.style))?;
            let item = parse_id(&json!(args.item))?;
            if font {
                project.style_font_height_override(&style, &item)
            } else {
                project.style_color_override(&style, &item)
            }
            .map(|state| json!(state))
            .map_err(fail)
        }
        MetadataCommand::StyleColorOverridePreview(args)
        | MetadataCommand::StyleColorOverrideApply(args)
        | MetadataCommand::StyleFontHeightOverridePreview(args)
        | MetadataCommand::StyleFontHeightOverrideApply(args) => {
            let input = read_input(
                &args.input,
                &[
                    "schemaVersion",
                    "styleId",
                    "itemId",
                    "snapshot",
                    "value",
                    "outputSnapshot",
                ],
            )?;
            let text = |key| {
                input[key]
                    .as_str()
                    .ok_or_else(|| failure("invalid_request"))
            };
            let output = if matches!(
                command,
                MetadataCommand::StyleColorOverrideApply(_)
                    | MetadataCommand::StyleFontHeightOverrideApply(_)
            ) {
                Some(text("outputSnapshot")?)
            } else {
                None
            };
            let style = parse_id(&input["styleId"])?;
            let item = parse_id(&input["itemId"])?;
            let edit = if font {
                ProjectSession::edit_style_font_height_override
            } else {
                ProjectSession::edit_style_color_override
            };
            edit(
                project,
                &style,
                &item,
                text("snapshot")?,
                text("value")?,
                output,
            )
            .map(|edit| json!(edit))
            .map_err(fail)
        }
        _ => Err(failure("invalid_request")),
    }
}

fn role_rights_command(
    project: &mut ProjectSession,
    command: &MetadataCommand,
) -> Result<Value, Value> {
    let parse_id =
        |id: &Value| serde_json::from_value(id.clone()).map_err(|_| failure("invalid_request"));
    let object_failure = crate::ide::authoring::object_failure;
    match command {
        MetadataCommand::RoleRights(args) => {
            let object = args
                .object
                .as_ref()
                .map(|value| parse_id(&json!(value)))
                .transpose()?;
            let role = args
                .role
                .as_ref()
                .map(|value| parse_id(&json!(value)))
                .transpose()?;
            let labels = crate::ide::dto::Labels::new().map_err(|_| failure("localization"))?;
            if args.restrictions {
                project.role_rights_with_restrictions(object.as_ref(), role.as_ref())
            } else {
                project.role_rights(object.as_ref(), role.as_ref())
            }
            .map(|state| crate::ide::authoring::role_rights_result(&labels, &state))
            .map_err(object_failure)
        }
        MetadataCommand::RoleRightsPreview(args) | MetadataCommand::RoleRightsApply(args) => {
            let input = read_input(
                &args.input,
                &[
                    "schemaVersion",
                    "objectId",
                    "roleId",
                    "snapshot",
                    "changes",
                    "outputSnapshot",
                ],
            )?;
            let object = parse_id(&input["objectId"])?;
            let role = parse_id(&input["roleId"])?;
            let snapshot = input["snapshot"]
                .as_str()
                .ok_or_else(|| failure("invalid_request"))?;
            let changes: Vec<eska_project_core::project::metadata_workspace::RoleChange> =
                serde_json::from_value(input["changes"].clone())
                    .map_err(|_| failure("invalid_request"))?;
            let output = if matches!(command, MetadataCommand::RoleRightsApply(_)) {
                Some(
                    input["outputSnapshot"]
                        .as_str()
                        .ok_or_else(|| failure("invalid_request"))?,
                )
            } else {
                None
            };
            project
                .edit_role_rights(&object, &role, snapshot, &changes, output)
                .map(|result| json!(result))
                .map_err(object_failure)
        }
        MetadataCommand::RoleRestrictionPreview(args)
        | MetadataCommand::RoleRestrictionApply(args) => role_restriction_command(
            project,
            &args.input,
            matches!(command, MetadataCommand::RoleRestrictionApply(_)),
        ),
        _ => Err(failure("invalid_request")),
    }
}

fn role_restriction_command(
    project: &mut ProjectSession,
    path: &std::path::Path,
    apply: bool,
) -> Result<Value, Value> {
    let input = read_input(
        path,
        &[
            "schemaVersion",
            "objectId",
            "roleId",
            "snapshot",
            "change",
            "outputSnapshot",
        ],
    )?;
    let parse_id =
        |name| serde_json::from_value(input[name].clone()).map_err(|_| failure("invalid_request"));
    let text = |name| {
        input[name]
            .as_str()
            .ok_or_else(|| failure("invalid_request"))
    };
    let change =
        serde_json::from_value(input["change"].clone()).map_err(|_| failure("invalid_request"))?;
    let output = apply.then(|| text("outputSnapshot")).transpose()?;
    project
        .edit_role_restriction_condition(
            &parse_id("objectId")?,
            &parse_id("roleId")?,
            text("snapshot")?,
            &change,
            output,
        )
        .map(|output| json!(output))
        .map_err(crate::ide::authoring::object_failure)
}

fn common_picture_command(
    project: &mut ProjectSession,
    command: &MetadataCommand,
) -> Result<Value, Value> {
    let parse_id =
        |id: &Value| serde_json::from_value(id.clone()).map_err(|_| failure("invalid_request"));
    let object_failure = crate::ide::authoring::object_failure;
    match command {
        MetadataCommand::CommonPicture(args) => {
            let id = args
                .object
                .as_ref()
                .ok_or_else(|| failure("invalid_request"))?;
            project
                .common_picture_state(&parse_id(&json!(id))?)
                .map(|state| json!(state))
                .map_err(object_failure)
        }
        MetadataCommand::CommonPicturePreview(args) | MetadataCommand::CommonPictureApply(args) => {
            let apply = matches!(command, MetadataCommand::CommonPictureApply(_));
            let input = read_input(
                &args.input,
                &["schemaVersion", "objectId", "snapshot", "outputSnapshot"],
            )?;
            let id = parse_id(&input["objectId"])?;
            let snapshot = input["snapshot"]
                .as_str()
                .ok_or_else(|| failure("invalid_request"))?;
            let output = if apply {
                Some(
                    input["outputSnapshot"]
                        .as_str()
                        .ok_or_else(|| failure("invalid_request"))?,
                )
            } else {
                None
            };
            let png = local_resource_bytes(&args.png, MAX_COMMON_PNG_BYTES)?;
            project
                .common_picture_png(&id, snapshot, &png, output)
                .map(|result| json!(result))
                .map_err(object_failure)
        }
        _ => Err(failure("invalid_request")),
    }
}

fn ws_reference_command(
    project: &mut ProjectSession,
    command: &MetadataCommand,
) -> Result<Value, Value> {
    let parse_id =
        |id: &Value| serde_json::from_value(id.clone()).map_err(|_| failure("invalid_request"));
    let ws_error = |error| match error {
        WsReferenceError::Source(error) => editing::failure(error),
        WsReferenceError::InvalidContract => failure("wsdl_invalid_contract"),
        WsReferenceError::Dependencies => failure("wsdl_dependencies_unsupported"),
    };
    match command {
        MetadataCommand::WsReference(args) => {
            let id = args
                .object
                .as_ref()
                .ok_or_else(|| failure("invalid_request"))?;
            project
                .ws_reference(&parse_id(&json!(id))?)
                .map(|reference| json!(reference))
                .map_err(ws_error)
        }
        MetadataCommand::WsReferencePreview(args) | MetadataCommand::WsReferenceApply(args) => {
            let apply = matches!(command, MetadataCommand::WsReferenceApply(_));
            let input = read_input(
                &args.input,
                &["schemaVersion", "objectId", "snapshot", "outputSnapshot"],
            )?;
            let id = parse_id(&input["objectId"])?;
            let snapshot = input["snapshot"]
                .as_str()
                .ok_or_else(|| failure("invalid_request"))?;
            let output = if apply {
                Some(
                    input["outputSnapshot"]
                        .as_str()
                        .ok_or_else(|| failure("invalid_request"))?,
                )
            } else {
                None
            };
            let metadata =
                std::fs::metadata(&args.wsdl).map_err(|_| failure("input_unavailable"))?;
            if !metadata.is_file() {
                return Err(failure("input_unavailable"));
            }
            if metadata.len() > MAX_WSDL_BYTES as u64 {
                return Err(failure("input_too_large"));
            }
            let mut wsdl = String::new();
            std::fs::File::open(&args.wsdl)
                .map_err(|_| failure("input_unavailable"))?
                .take(MAX_WSDL_BYTES as u64 + 1)
                .read_to_string(&mut wsdl)
                .map_err(|_| failure("wsdl_invalid_contract"))?;
            if wsdl.len() > MAX_WSDL_BYTES {
                return Err(failure("input_too_large"));
            }
            project
                .ws_replace(&id, snapshot, &wsdl, output)
                .map(|replacement| json!(replacement))
                .map_err(ws_error)
        }
        _ => Err(failure("invalid_request")),
    }
}

fn xdto_command(project: &mut ProjectSession, command: &MetadataCommand) -> Result<Value, Value> {
    match command {
        MetadataCommand::XdtoTypes(args) => {
            let name = args
                .object
                .as_ref()
                .ok_or_else(|| failure("invalid_request"))?;
            let id = serde_json::from_value(json!(name)).map_err(|_| failure("invalid_request"))?;
            project
                .xdto_types(&id)
                .map(|state| json!(state))
                .map_err(editing::failure)
        }
        MetadataCommand::XdtoTypePreview(args) | MetadataCommand::XdtoTypeApply(args) => xdto_edit(
            project,
            &args.input,
            matches!(command, MetadataCommand::XdtoTypeApply(_)),
        ),
        _ => Err(failure("invalid_request")),
    }
}

fn xdto_edit(project: &mut ProjectSession, file: &Path, apply: bool) -> Result<Value, Value> {
    let value = read_input(
        file,
        &[
            "schemaVersion",
            "objectId",
            "snapshot",
            "operation",
            "outputSnapshot",
        ],
    )?;
    let id = serde_json::from_value(value["objectId"].clone())
        .map_err(|_| failure("invalid_request"))?;
    let operation = serde_json::from_value(value["operation"].clone())
        .map_err(|_| failure("invalid_request"))?;
    let expected = value["snapshot"]
        .as_str()
        .ok_or_else(|| failure("invalid_request"))?;
    let output = if apply {
        Some(
            value["outputSnapshot"]
                .as_str()
                .ok_or_else(|| failure("invalid_request"))?,
        )
    } else {
        None
    };
    let plan = project
        .xdto_edit(&id, expected, &operation, output)
        .map_err(editing::failure)?;
    Ok(json!({
        "changed": !plan.is_empty(),
        "outputSnapshot": eska_project_core::project::metadata_edit::reviewed_resource_output("xdto", expected, plan.output()),
        "replacements": plan.replacements().iter().map(|edit| json!({"start":edit.range.start,"end":edit.range.end,"text":edit.text})).collect::<Vec<_>>(),
    }))
}

/// Every metadata JSON operation emits one locale-independent result envelope.
fn json_result(result: Result<Value, Value>) -> ExitCode {
    let mut envelope = json!({"schema_version":1});
    let status = match result {
        Ok(value) => {
            envelope["result"] = value;
            ExitCode::SUCCESS
        }
        Err(mut error) => {
            envelope["error"] = error.get_mut("data").map(Value::take).unwrap_or(error);
            ExitCode::FAILURE
        }
    };
    println!("{envelope}");
    status
}

/// Apply the same verified plan exposed by check, returning a fresh editing schema.
fn apply(
    labels: &dto::Labels,
    project: &mut ProjectSession,
    request: &editing::ChangeRequest,
) -> Result<Value, Value> {
    editing::update(project, request, crate::ide::API_MINOR)?;
    let state = editing::describe(labels, project, &request.object_id, false)
        .map_err(|_| failure("property_committed_refresh_required"))?;
    Ok(json!({"applied":true,"objectId":request.object_id,"editing":state}))
}

/// Resolve only declared ancestors of the supplied ID, including inline attributes and commands.
fn reveal(project: &mut ProjectSession, id: &ObjectId) -> Result<(), Value> {
    project
        .reveal_declared_object(id)
        .map(|_| ())
        .map_err(|error| editing::failure(error.into()))
}

/// Return current values, immutable identities, editable schema and immediate child IDs together.
fn inspect(
    labels: &dto::Labels,
    project: &mut ProjectSession,
    id: &ObjectId,
    omit_children: bool,
) -> Result<Value, Value> {
    reveal(project, id)?;
    let summary = project
        .object(id)
        .map_err(|error| editing::failure(error.into()))?
        .clone();
    let properties = project
        .properties(id)
        .map_err(|error| editing::failure(error.into()))?;
    let children = if omit_children {
        None
    } else {
        let mut children = Vec::new();
        let mut collections = vec![NodeId::Object(id.clone())];
        while let Some(collection) = collections.pop() {
            let nodes = project
                .children(&collection, TreeOptions::default())
                .map_err(|error| editing::failure(error.into()))?;
            for node in nodes {
                if matches!(node.id, NodeId::Collection { .. }) {
                    collections.push(node.id.clone());
                } else {
                    children.push(labels.node(node));
                }
            }
        }
        Some(children)
    };
    // Move the sheet and editor into the response without copying every list row.
    let mut result = json!({});
    result["object"] = dto::object(&summary);
    result["properties"] = Value::Array(dto::properties(
        labels,
        project,
        id,
        summary.kind,
        &properties,
        dto::PropertyView::Inspect,
    ));
    result["editing"] = editing::describe(labels, project, id, true)?;
    if let Some(children) = children {
        result["children"] = Value::Array(children);
    }
    Ok(result)
}

/// Bound input files and stdin identically, rejecting unknown operation envelope members.
fn read_input(path: &Path, allowed: &[&str]) -> Result<Value, Value> {
    let value = read_json(path)?;
    if value["schemaVersion"] != 1
        || value
            .as_object()
            .is_none_or(|object| object.keys().any(|key| !allowed.contains(&key.as_str())))
    {
        return Err(failure("invalid_request"));
    }
    Ok(value)
}

/// Requests and saved plans have the same bounded file/stdin input path.
fn read_json(path: &Path) -> Result<Value, Value> {
    read_json_limited(path, REQUEST_LIMIT_BYTES)
}

/// Semantic requests stay small; multi-file display plans may use a separate documented bound.
fn read_json_limited(path: &Path, limit: u64) -> Result<Value, Value> {
    serde_json::from_slice(&read_bytes(path, limit)?).map_err(|_| failure("invalid_request"))
}

fn read_bytes(path: &Path, limit: u64) -> Result<Vec<u8>, Value> {
    let mut bytes = Vec::new();
    let input: Box<dyn Read> = if path == Path::new("-") {
        Box::new(std::io::stdin())
    } else {
        Box::new(std::fs::File::open(path).map_err(|_| failure("input_unavailable"))?)
    };
    input
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| failure("input_unavailable"))?;
    if bytes.len() as u64 > limit {
        return Err(failure("input_too_large"));
    }
    Ok(bytes)
}

/// CLI-only input failures share the stable code/details shape of domain errors.
fn failure(code: &str) -> Value {
    json!({"kind":code,"details":{}})
}

/// Execute parsed metadata requests through the existing project session.
pub fn run(args: &MetadataArgs, directory: &Path, localizer: &Localizer) -> ExitCode {
    MetadataHandler { args }.run(directory, localizer)
}
