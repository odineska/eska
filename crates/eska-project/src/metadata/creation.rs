//! Human and machine entry points for semantic creation share one backend transaction.

mod arguments;
pub(super) mod presentation;
pub(super) mod prompt;

use std::{io::IsTerminal, path::Path, process::ExitCode};

use eska_presentation::{
    arguments::project::metadata::{
        AddArgs, CreationKind, MetadataArgs, MetadataCommand, OutputFormat,
    },
    localization::Localizer,
};
use eska_project_core::project::{
    metadata_create::{CreateRequest, PreparedCreate, capabilities},
    metadata_workspace::{MetadataWorkspace, ProjectSession, XmlContext},
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::ide::{creation as shared, dto, editing};

use super::{failure, read_input, read_json};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct InputRequest {
    schema_version: u32,
    request: CreateRequest,
}

/// Output selection changes only new add commands; the existing JSON contract stays intact.
pub(super) fn run(args: &MetadataArgs, directory: &Path, locale: &Localizer) -> ExitCode {
    let is_add = matches!(args.command, MetadataCommand::Add(_));
    let format = args.format.unwrap_or(if is_add {
        OutputFormat::Human
    } else {
        OutputFormat::Json
    });
    if !is_add && format == OutputFormat::Human {
        eprintln!("{}", locale.text("metadata-create-human-only-add"));
        return ExitCode::from(2);
    }
    let result = execute(args, directory, locale);
    if format == OutputFormat::Json {
        return super::json_result(result);
    }
    match result {
        Ok(value) => {
            presentation::success(&value, locale);
            ExitCode::SUCCESS
        }
        Err(error) => {
            presentation::error(&error, locale);
            ExitCode::FAILURE
        }
    }
}

fn execute(args: &MetadataArgs, directory: &Path, locale: &Localizer) -> Result<Value, Value> {
    let labels = dto::Labels::new().map_err(|_| failure("localization_failed"))?;
    if matches!(&args.command, MetadataCommand::CreateSchema(args) if args.owner.is_none()) {
        let mut available = capabilities();
        available
            .kinds
            .push(eska_project_core::project::metadata_create::CreationKind::Dimension);
        return Ok(json!({
            "schemaVersion":1,"capabilities":shared::capabilities(&labels, &available),
            "xmlContext":XmlContext::default()
        }));
    }
    let selected: Vec<_> = args.project.iter().cloned().collect();
    let mut workspace = MetadataWorkspace::open(directory, &selected, false)
        .map_err(|error| editing::failure(error.into()))?;
    if workspace.projects().len() != 1 {
        return Err(failure("selection_invalid"));
    }
    let scope = workspace.projects()[0].scope().clone();
    let project = workspace
        .project_mut(&scope)
        .map_err(|error| editing::failure(error.into()))?;
    match &args.command {
        MetadataCommand::CreateSchema(args) => {
            let id = arguments::object_id(
                args.owner
                    .as_deref()
                    .ok_or_else(|| arguments::required(&["owner"]))?,
            )?;
            if args.all_kinds {
                return shared::register_schema(&labels, project, &id);
            }
            shared::schema_for(
                &labels,
                project,
                &id,
                args.kind.map(arguments::kind),
                crate::ide::API_MINOR,
            )
        }
        MetadataCommand::Add(add_args) => add(project, add_args, args.project.as_deref(), locale),
        _ => Err(failure("invalid_request")),
    }
}

fn saved_plan(project: &mut ProjectSession, path: &Path, dry_run: bool) -> Result<Value, Value> {
    let (prepared, reviewed) = read_plan(path)?;
    let root_dependency = prepared.project_snapshot.is_none()
        && prepared
            .reference_snapshots
            .keys()
            .any(|id| id.as_str().starts_with("configuration:"));
    let owner = prepared.request.owner.as_str();
    if !dry_run
        && root_dependency
        && (owner.starts_with("document:") || owner.starts_with("catalog:"))
    {
        // Compare the complete result against the single reconstruction under the write guard.
        return project
            .apply_create_checked(&prepared, |plan| shared::plan(plan) == reviewed)
            .map(|result| shared::result(&result))
            .map_err(shared::failure);
    }
    let exact_plan = root_dependency
        || prepared.project_snapshot.is_some()
        || reviewed["objectId"].as_str().is_some_and(|id| {
            id.starts_with("accumulation-register:")
                && (id.contains("/dimension:") || id.contains("/attribute:"))
        });
    if exact_plan || dry_run {
        let rebuilt = project
            .preview_prepared_create(&prepared)
            .map(|plan| shared::plan(&plan))
            .map_err(shared::failure)?;
        if exact_plan && rebuilt != reviewed {
            return Err(input_error("plan", "invalid_result"));
        }
        if dry_run {
            return Ok(rebuilt);
        }
    }
    project
        .apply_create(&prepared)
        .map(|result| shared::result(&result))
        .map_err(shared::failure)
}

fn add(
    project: &mut ProjectSession,
    args: &AddArgs,
    selected: Option<&str>,
    locale: &Localizer,
) -> Result<Value, Value> {
    if let Some(path) = &args.plan {
        return saved_plan(project, path, args.dry_run);
    }
    let missing = arguments::missing(args);
    let interactive = args.interactive
        || args.input.is_none()
            && !args.no_input
            && !missing.is_empty()
            && std::io::stdin().is_terminal()
            && std::io::stderr().is_terminal();
    if interactive && (!std::io::stdin().is_terminal() || !std::io::stderr().is_terminal()) {
        return Err(failure("creation_terminal_required"));
    }
    let request = if let Some(path) = &args.input {
        let value = read_input(path, &["schemaVersion", "request"])?;
        let input: InputRequest =
            serde_json::from_value(value).map_err(|_| input_error("input", "invalid_request"))?;
        if input.schema_version != 1 {
            return Err(input_error("schemaVersion", "unsupported_version"));
        }
        input.request
    } else if interactive {
        prompt::request(project, args, locale)?
    } else {
        if !missing.is_empty() {
            return Err(arguments::required(&missing));
        }
        let owner = arguments::object_id(
            args.owner
                .as_deref()
                .ok_or_else(|| arguments::required(&["owner"]))?,
        )?;
        // A register's attribute and resource can have different choices and defaults.
        // Preview still validates selected definitions without enumerating all targets.
        let attribute = args.kind == Some(CreationKind::Attribute)
            && owner.as_str().starts_with("accumulation-register:");
        let typed = matches!(
            (args.kind, args.type_args.value_type.as_deref()),
            (Some(CreationKind::Dimension), Some("reference"))
                | (_, Some("uuid" | "value-storage"))
                | (
                    Some(CreationKind::Attribute),
                    Some("string" | "date" | "boolean" | "number")
                )
        );
        let schema = if attribute || typed {
            let kind = args
                .kind
                .map(arguments::kind)
                .ok_or_else(|| arguments::required(&["kind"]))?;
            project.creation_request_schema_for_kind(&owner, kind)
        } else {
            project.creation_request_schema(&owner)
        }
        .map_err(shared::failure)?;
        arguments::request(args, &schema)?
    };
    let plan = project.preview_create(&request).map_err(shared::failure)?;
    if interactive {
        if !args.dry_run {
            presentation::review(&plan, locale);
        }
        presentation::equivalent(&request, selected, locale);
    }
    if args.dry_run {
        return Ok(shared::plan(&plan));
    }
    if !interactive && plan.prepared.project_snapshot.is_some() {
        let mut error = failure("creation_plan_required");
        if request.kind == eska_project_core::project::metadata_create::CreationKind::Attribute {
            error["details"]["kind"] = json!(request.kind);
        }
        return Err(error);
    }
    if interactive && !prompt::confirm(locale)? {
        return Err(failure("creation_cancelled"));
    }
    project
        .apply_create(&plan.prepared)
        .map(|result| shared::result(&result))
        .map_err(shared::failure)
}

/// Read only the typed prepared member; display-only diff/path fields are never executed.
fn read_plan(path: &Path) -> Result<(PreparedCreate, Value), Value> {
    let mut value = read_json(path)?;
    let outer = value
        .as_object()
        .ok_or_else(|| input_error("plan", "invalid_envelope"))?;
    if value["schema_version"] != 1
        || outer
            .keys()
            .any(|key| !["schema_version", "result"].contains(&key.as_str()))
    {
        return Err(input_error("plan", "invalid_envelope"));
    }
    let result = value["result"]
        .as_object()
        .ok_or_else(|| input_error("plan", "invalid_result"))?;
    if value["result"]["schemaVersion"] != 1
        || value["result"]["valid"] != true
        || result.keys().any(|key| {
            ![
                "schemaVersion",
                "valid",
                "changed",
                "objectId",
                "source",
                "snapshot",
                "prepared",
                "changes",
            ]
            .contains(&key.as_str())
        })
    {
        return Err(input_error("plan", "invalid_result"));
    }
    let prepared: PreparedCreate = serde_json::from_value(value["result"]["prepared"].clone())
        .map_err(|_| input_error("plan", "invalid_prepared_request"))?;
    if prepared
        .request
        .owner
        .as_str()
        .starts_with("accumulation-register:")
        && value["result"]["snapshot"] != prepared.request.snapshot
    {
        return Err(input_error("plan", "invalid_result"));
    }
    Ok((prepared, value["result"].take()))
}

fn input_error(field: &str, reason: &str) -> Value {
    json!({"kind":"creation_input_invalid","details":{"field":field,"reason":reason}})
}
