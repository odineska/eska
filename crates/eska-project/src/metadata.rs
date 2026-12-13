//! Machine-oriented property inspection and mutation using the same backend as the IDE.

pub use eska_presentation::arguments::project::metadata::{MetadataArgs, localize};
use eska_presentation::arguments::project::metadata::{MetadataCommand, OutputFormat};

use std::{io::Read, path::Path, process::ExitCode};

mod authoring;
mod creation;
mod renaming;

use serde_json::{Value, json};

use crate::ide::{dto, editing};
use eska_presentation::localization::Localizer;
use eska_project_core::project::{
    configurator::TreeOptions,
    metadata_model::{NodeId, ObjectId},
    metadata_objects::PreparedObject,
    metadata_workspace::{
        MAX_COMMON_PNG_BYTES, MAX_COMMON_TEMPLATE_TEXT_BYTES, MAX_WSDL_BYTES, MetadataWorkspace,
        ProjectSession, WsReferenceError,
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
            MetadataCommand::CommonTextTemplate(_)
            | MetadataCommand::CommonTextTemplateCreatePreview(_)
            | MetadataCommand::CommonTextTemplateCreateApply(_)
            | MetadataCommand::CommonTextTemplatePreview(_)
            | MetadataCommand::CommonTextTemplateApply(_) => {
                common_text_template_command(project, &self.args.command)
            }
            MetadataCommand::CommonHtmlTemplate(_)
            | MetadataCommand::CommonHtmlTemplateCreatePreview(_)
            | MetadataCommand::CommonHtmlTemplateCreateApply(_)
            | MetadataCommand::CommonHtmlTemplatePreview(_)
            | MetadataCommand::CommonHtmlTemplateApply(_) => {
                common_html_template_command(project, &self.args.command)
            }
            MetadataCommand::CommonPicture(_)
            | MetadataCommand::CommonPicturePreview(_)
            | MetadataCommand::CommonPictureApply(_) => {
                common_picture_command(project, &self.args.command)
            }
            MetadataCommand::WsReference(_)
            | MetadataCommand::WsReferencePreview(_)
            | MetadataCommand::WsReferenceApply(_) => {
                ws_reference_command(project, &self.args.command)
            }
            _ => self.execute_property(project),
        }
    }

    fn execute_property(&self, project: &mut ProjectSession) -> Result<Value, Value> {
        let labels = dto::Labels::new().map_err(|_| failure("localization_failed"))?;
        match &self.args.command {
            MetadataCommand::Inspect(args) => {
                let id = args.object.as_ref().map_or_else(
                    || match project.root() {
                        NodeId::Object(id) => Ok(id.clone()),
                        _ => Err(failure("unknown_object")),
                    },
                    |id| serde_json::from_value(json!(id)).map_err(|_| failure("invalid_request")),
                )?;
                inspect(&labels, project, &id)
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
                    return editing::preview(project, &request);
                }
                apply(&labels, project, &request)
            }
            _ => Err(failure("invalid_request")),
        }
    }
}

fn common_text_template_command(
    project: &mut ProjectSession,
    command: &MetadataCommand,
) -> Result<Value, Value> {
    let object_failure = crate::ide::authoring::object_failure;
    let parse_id =
        |id: &Value| serde_json::from_value(id.clone()).map_err(|_| failure("invalid_request"));
    match command {
        MetadataCommand::CommonTextTemplateCreatePreview(args) => {
            let input = read_input(&args.input, &["schemaVersion", "name"])?;
            let name = input["name"]
                .as_str()
                .ok_or_else(|| failure("invalid_request"))?;
            let text = local_resource_bytes(&args.text, MAX_COMMON_TEMPLATE_TEXT_BYTES)?;
            project
                .preview_create_common_text_template(name, &text)
                .map(|plan| crate::ide::authoring::object_plan(&plan))
                .map_err(crate::ide::authoring::object_failure)
        }
        MetadataCommand::CommonTextTemplateCreateApply(args) => {
            let input = read_json(&args.input)?;
            if input["schema_version"] != 1
                || input["result"]["schemaVersion"] != 1
                || input["result"]["valid"] != true
            {
                return Err(failure("invalid_request"));
            }
            let prepared: PreparedObject =
                serde_json::from_value(input["result"]["prepared"].clone())
                    .map_err(|_| failure("invalid_request"))?;
            let text = local_resource_bytes(&args.text, MAX_COMMON_TEMPLATE_TEXT_BYTES)?;
            project
                .apply_create_common_text_template(&prepared, &text)
                .map(|result| crate::ide::authoring::object_result(&result))
                .map_err(crate::ide::authoring::object_failure)
        }
        MetadataCommand::CommonTextTemplate(args) => {
            let id = args
                .object
                .as_ref()
                .ok_or_else(|| failure("invalid_request"))?;
            project
                .common_text_template(&parse_id(&json!(id))?)
                .map(|state| json!(state))
                .map_err(object_failure)
        }
        MetadataCommand::CommonTextTemplatePreview(args)
        | MetadataCommand::CommonTextTemplateApply(args) => {
            let input = read_input(
                &args.input,
                &["schemaVersion", "objectId", "snapshot", "outputSnapshot"],
            )?;
            let id = parse_id(&input["objectId"])?;
            let snapshot = input["snapshot"]
                .as_str()
                .ok_or_else(|| failure("invalid_request"))?;
            let output = if matches!(command, MetadataCommand::CommonTextTemplateApply(_)) {
                Some(
                    input["outputSnapshot"]
                        .as_str()
                        .ok_or_else(|| failure("invalid_request"))?,
                )
            } else {
                None
            };
            let text = local_resource_bytes(&args.text, MAX_COMMON_TEMPLATE_TEXT_BYTES)?;
            project
                .replace_common_text_template(&id, snapshot, &text, output)
                .map(|edit| json!(edit))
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
        MetadataCommand::CommonHtmlTemplateCreatePreview(args) => {
            let input = read_input(&args.input, &["schemaVersion", "name", "languageObject"])?;
            let name = input["name"]
                .as_str()
                .ok_or_else(|| failure("invalid_request"))?;
            let language = parse_id(&input["languageObject"])?;
            let html = local_resource_bytes(&args.html, MAX_COMMON_TEMPLATE_TEXT_BYTES)?;
            let plan = project
                .preview_create_common_html_template(name, &language, &html)
                .map_err(object_failure)?;
            let mut result = crate::ide::authoring::object_plan(&plan);
            result["languageObject"] = json!(language);
            Ok(result)
        }
        MetadataCommand::CommonHtmlTemplateCreateApply(args) => {
            let input = read_json(&args.input)?;
            let plan = &input["result"];
            if input["schema_version"] != 1 || plan["schemaVersion"] != 1 || plan["valid"] != true {
                return Err(failure("invalid_request"));
            }
            let prepared: PreparedObject = serde_json::from_value(plan["prepared"].clone())
                .map_err(|_| failure("invalid_request"))?;
            let language = parse_id(&plan["languageObject"])?;
            let html = local_resource_bytes(&args.html, MAX_COMMON_TEMPLATE_TEXT_BYTES)?;
            project
                .apply_create_common_html_template(&prepared, &language, &html)
                .map(|result| crate::ide::authoring::object_result(&result))
                .map_err(object_failure)
        }
        MetadataCommand::CommonHtmlTemplate(args) => project
            .common_html_template(&parse_id(&json!(args.object))?, &args.language)
            .map(|state| json!(state))
            .map_err(object_failure),
        MetadataCommand::CommonHtmlTemplatePreview(args)
        | MetadataCommand::CommonHtmlTemplateApply(args) => {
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
            let output = if matches!(command, MetadataCommand::CommonHtmlTemplateApply(_)) {
                Some(required("outputSnapshot")?)
            } else {
                None
            };
            let html = local_resource_bytes(&args.html, MAX_COMMON_TEMPLATE_TEXT_BYTES)?;
            let edit = project
                .replace_common_html_template(&id, language, required("snapshot")?, &html, output)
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
    match result {
        Ok(result) => {
            println!("{}", json!({"schema_version":1,"result":result}));
            ExitCode::SUCCESS
        }
        Err(error) => {
            println!(
                "{}",
                json!({"schema_version":1,"error":error.get("data").unwrap_or(&error)})
            );
            ExitCode::FAILURE
        }
    }
}

/// Apply the same verified plan exposed by check, returning a fresh editing schema.
fn apply(
    labels: &dto::Labels,
    project: &mut ProjectSession,
    request: &editing::ChangeRequest,
) -> Result<Value, Value> {
    project
        .update_property(
            &request.object_id,
            &request.snapshot,
            request.context_snapshot.as_deref(),
            &request.path,
            &request.change,
        )
        .map_err(editing::failure)?;
    let state = editing::describe(labels, project, &request.object_id)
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
) -> Result<Value, Value> {
    reveal(project, id)?;
    let summary = project
        .object(id)
        .map_err(|error| editing::failure(error.into()))?
        .clone();
    let properties = project
        .properties(id)
        .map_err(|error| editing::failure(error.into()))?;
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
    Ok(
        json!({"object":dto::object(&summary),"properties":properties.iter().map(|property| dto::property(labels, summary.kind, property)).collect::<Vec<_>>(),
        "editing":editing::describe(labels, project, id)?,"children":children}),
    )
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
    read_json_limited(path, 1_048_576)
}

/// Semantic requests stay small; multi-file display plans may use a separate documented bound.
fn read_json_limited(path: &Path, limit: u64) -> Result<Value, Value> {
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
    serde_json::from_slice(&bytes).map_err(|_| failure("invalid_request"))
}

/// CLI-only input failures share the stable code/details shape of domain errors.
fn failure(code: &str) -> Value {
    json!({"kind":code,"details":{}})
}

/// Execute parsed metadata requests through the existing project session.
pub fn run(args: &MetadataArgs, directory: &Path, localizer: &Localizer) -> ExitCode {
    MetadataHandler { args }.run(directory, localizer)
}
