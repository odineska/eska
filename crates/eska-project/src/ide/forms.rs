//! Read-only view sessions share source ownership and uploads with the existing IDE protocol.

mod dto;
mod handlers;
mod navigation;
mod palette;
mod requests;

use super::{
    envelope::{domain, error},
    errors, params, query,
    server::Server,
};
use eska_project_core::{
    application::ContextError,
    project::{
        forms::{FormContextError, FormPreview},
        metadata_model::NodeId,
        metadata_workspace::FormPreviewError,
    },
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

const MAX_SESSIONS: usize = 16;
const MAX_RETAINED_BYTES: usize = 64 * 1024 * 1024;
const MAX_MODEL_BYTES: usize = 24 * 1024 * 1024;

#[derive(Default)]
pub(super) struct State {
    entries: BTreeMap<String, Entry>,
    serial: u64,
}
struct Entry {
    key: query::Key,
    node: NodeId,
    application: Option<String>,
    pictures: bool,
    profiles: bool,
    platform_854: bool,
    revision: u64,
    preview: FormPreview,
    model: Value,
    bytes: usize,
    last_error: Option<Value>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Open {
    node: Value,
    application: Option<String>,
    #[serde(default)]
    inputs: Vec<PathOverlay>,
    #[serde(default)]
    expanded_data: Vec<Vec<String>>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Id {
    form_session_id: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Update {
    revision: String,
    overlays: Vec<Overlay>,
    #[serde(default)]
    inputs: Vec<PathOverlay>,
    expanded_data: Option<Vec<Vec<String>>>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PathOverlay {
    root: params::Path,
    path: params::Path,
    version: String,
    text: Option<String>,
    buffer_id: Option<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Overlay {
    source: String,
    version: String,
    text: Option<String>,
    buffer_id: Option<String>,
}

pub(super) fn capability(minor: u32) -> Value {
    let mut result = json!({"pictures":minor >= 37,"inputPreparation":minor >= 38,"handlerNavigation":minor >= 39,"schemaVersion":1,"profile":"taxi-8.3.27","readOnly":true,"executesBsl":false,"maxSessions":MAX_SESSIONS,"maxRetainedBytes":MAX_RETAINED_BYTES,
        "maxFormBytes":eska_project_core::project::forms::MAX_FORM_BYTES,"maxOverlayBytes":8*1024*1024,"maxInlineBytes":128*1024,"uploads":"queryBuffers"});
    if minor >= 56 {
        result["profiles"] = json!(["taxi-8.3.27", "version-8.5"]);
    }
    if minor >= 41 {
        result["propertyPalette"] = json!(true);
    }
    if minor >= 47 {
        result["referenceData"] = json!(true);
    }
    if minor >= 53 {
        result["propertySearch"] = json!(true);
    }
    if minor >= 54 {
        result["handlerAuthoring"] = json!(true);
    }
    result
}
pub(super) fn is_method(method: &str) -> bool {
    matches!(
        method,
        "form/prepare"
            | "form/open"
            | "form/get"
            | "form/update"
            | "form/close"
            | "form/locate"
            | "form/inspect"
            | "form/searchProperties"
            | "form/handlerSource"
            | "form/handlerLocate"
            | "form/handlerEditSource"
            | "form/handlerEditPlan"
    )
}
impl State {
    pub(super) fn clear(&mut self) {
        self.entries.clear();
    }
    pub(super) fn retain_projects(&mut self, projects: &[super::server::ProjectState]) {
        self.entries.retain(|_, entry| {
            projects
                .iter()
                .any(|project| project.id == entry.key.project && project.inactive.is_none())
        });
    }
    fn admit(&self, old: usize, bytes: usize) -> Result<(), Value> {
        let total: usize = self.entries.values().map(|entry| entry.bytes).sum();
        if total.saturating_sub(old).saturating_add(bytes) > MAX_RETAINED_BYTES {
            return Err(limit());
        }
        Ok(())
    }
}
impl Server {
    pub(super) fn forms(&mut self, method: &str, args: &Value) -> Result<Value, Value> {
        self.check_session(args)?;
        let key = query::Key::decode(args)?;
        if method == "form/close" {
            let input: Id = params::decode(args)?;
            if self
                .forms
                .entries
                .get(&input.form_session_id)
                .is_some_and(|entry| !entry.key.same_owner(&key))
            {
                return Err(failure("unknown_form_session"));
            }
            let released = self.forms.entries.remove(&input.form_session_id).is_some();
            return self.form_envelope(&key.project, json!({"released":released}));
        }
        let session = self.session.as_mut().ok_or_else(|| error(-32603))?;
        let state = session
            .projects
            .iter()
            .find(|project| project.id == key.project)
            .ok_or_else(|| domain("unknown_project", json!({"projectId":key.project})))?;
        if state.inactive.is_some() {
            return Err(domain("project_inactive", json!({"projectId":key.project})));
        }
        let project = session
            .workspace
            .project_mut(&state.scope)
            .map_err(|error| errors::workspace(&error))?;
        if project.generation().to_string() != key.generation {
            return Err(domain(
                "stale_generation",
                json!({"generation":project.generation().to_string()}),
            ));
        }
        let context = requests::Context {
            labels: &self.labels,
            project,
            api_minor: self.client_minor,
            activity: session
                .activity
                .as_ref()
                .map(|activity| &activity.snapshot.state),
        };
        let value = if method == "form/prepare" {
            if self.client_minor < 38 {
                return Err(error(-32601));
            }
            requests::prepare(&context, args)?
        } else if method == "form/open" {
            self.forms.open(&context, &self.queries, &key, args)?
        } else {
            let input: Id = params::decode(args)?;
            let entry = self.forms.entry(&key, &input.form_session_id)?;
            match method {
                "form/get" => header(&input.form_session_id, entry),
                "form/update" => self.forms.update(
                    &context,
                    &self.queries,
                    &key,
                    &input.form_session_id,
                    args,
                )?,
                "form/locate" => navigation::locate(entry, args, self.client_minor)?,
                "form/inspect" if self.client_minor >= 41 => {
                    palette::inspect(&self.labels, entry, &input.form_session_id, args)?
                }
                "form/searchProperties" if self.client_minor >= 53 => {
                    palette::search(&self.labels, entry, &input.form_session_id, args)?
                }
                "form/handlerEditSource" | "form/handlerEditPlan" => {
                    if self.client_minor < 54 {
                        return Err(error(-32601));
                    }
                    handlers::edit(
                        &context,
                        entry,
                        &self.queries,
                        method == "form/handlerEditPlan",
                        args,
                    )?
                }
                "form/handlerSource" | "form/handlerLocate" => {
                    if self.client_minor < 39 {
                        return Err(error(-32601));
                    }
                    handlers::navigate(
                        &context,
                        entry,
                        &self.queries,
                        method == "form/handlerLocate",
                        args,
                    )?
                }
                _ => return Err(error(-32601)),
            }
        };
        self.form_envelope(&key.project, value)
    }
    fn form_envelope(&self, project: &str, mut value: Value) -> Result<Value, Value> {
        let session = self.session.as_ref().ok_or_else(|| error(-32603))?;
        let state = session
            .projects
            .iter()
            .find(|state| state.id == project)
            .ok_or_else(|| error(-32603))?;
        value["sessionId"] = json!(session.id);
        value["projectId"] = json!(project);
        let generation = if let Some(inactive) = state.inactive.as_ref() {
            inactive.generation()
        } else {
            session
                .workspace
                .project(&state.scope)
                .map_err(|error| errors::workspace(&error))?
                .generation()
        };
        value["generation"] = json!(generation.to_string());
        value["eventSequence"] = json!(state.event.to_string());
        Ok(value)
    }
}
fn header(id: &str, entry: &Entry) -> Value {
    let mut result = json!({"formSessionId":id,"revision":entry.revision.to_string(),"contextFingerprint":entry.preview.context_fingerprint,"application":entry.preview.application,
        "limitedContext":entry.preview.limited_context,"status":if entry.last_error.is_some(){"stale"}else{"ready"},"lastError":entry.last_error,"modelComplete":entry.preview.form.diagnostics.is_empty() && entry.preview.presentation.diagnostics.is_empty(),
        "profile":"taxi-8.3.27","dependencies":entry.preview.dependencies.iter().filter(|dependency| entry.pictures || dependency.role != eska_project_core::project::forms::FormDependencyRole::Picture).map(dto::dependency).collect::<Vec<_>>()});
    result["model"] = entry.model.clone();
    if entry.profiles {
        let compatibility = configuration_value(&entry.preview, "CompatibilityMode");
        let interface = configuration_value(&entry.preview, "InterfaceCompatibilityMode");
        result["profile"] = json!(resolved_profile(&entry.preview, entry.platform_854));
        result["compatibilityMode"] = json!(compatibility);
        result["interfaceCompatibilityMode"] = json!(interface);
    }
    result
}
fn configuration_value<'a>(preview: &'a FormPreview, name: &str) -> Option<&'a str> {
    use eska_project_core::project::metadata_model::{MetadataKind, MetadataValue};
    preview
        .resources
        .iter()
        .rev()
        .flat_map(|resource| &resource.descriptor.objects)
        .filter(|object| object.metadata.kind() == MetadataKind::Configuration)
        .filter_map(|object| object.properties.as_ref())
        .flat_map(|properties| properties.iter())
        .find_map(|field| match &field.property.value {
            MetadataValue::Text(value)
                if field.property.key.name == name
                    && field.property.key.namespace.as_deref()
                        == Some("http://v8.1c.ru/8.3/MDClasses") =>
            {
                Some(value.as_str())
            }
            _ => None,
        })
}
fn limit() -> Value {
    domain(
        "resource_limit",
        json!({"resource":"form_preview","maxSessions":MAX_SESSIONS,"maxRetainedBytes":MAX_RETAINED_BYTES}),
    )
}
fn failure(reason: &str) -> Value {
    domain("form_preview_failed", json!({"reason":reason}))
}
pub(super) fn preview_error(error: FormPreviewError) -> Value {
    match error {
        FormPreviewError::Workspace(error) => errors::workspace(&error),
        FormPreviewError::Context(context) => match *context {
            ContextError::AmbiguousApplication { available }
            | ContextError::UnknownApplication { available, .. } => domain(
                "form_preview_failed",
                json!({"reason":"application_required","available":available.iter().map(eska_project_core::project::ProjectName::as_str).collect::<Vec<_>>()}),
            ),
            _ => failure("context_unavailable"),
        },
        FormPreviewError::Form(context_error) => match context_error {
            FormContextError::Parse { source, error } => domain(
                "form_preview_failed",
                json!({"reason":"invalid_xml","source":source,"parse":error}),
            ),
            FormContextError::InvalidMetadata { source } => domain(
                "form_preview_failed",
                json!({"reason":"invalid_metadata","source":source}),
            ),
            FormContextError::MemberMismatch => failure("context_member_mismatch"),
            FormContextError::InvalidOverlay => failure("foreign_form_input"),
            FormContextError::InvalidDataPath => super::envelope::error(-32602),
            FormContextError::TooManyResources | FormContextError::InputTooLarge => limit(),
            FormContextError::Source(_) | FormContextError::MissingForm => {
                failure("source_unavailable")
            }
        },
        FormPreviewError::NotManagedForm => failure("not_managed_form"),
    }
}

/// Private Explorer transport. Input is one JSON string, including for deleted forms.
pub fn form_snapshot() -> std::process::ExitCode {
    use eska_project_core::project::forms::{MAX_FORM_BYTES, parse};
    use std::io::{Read, Write};
    let mut reader = std::io::stdin()
        .lock()
        .take((MAX_FORM_BYTES * 6 + 3) as u64);
    let result = serde_json::from_reader::<_, String>(&mut reader)
        .ok()
        .filter(|_| reader.limit() > 0)
        .and_then(|xml| parse("scm", xml).ok())
        .and_then(|document| {
            // A duplicate XML identity cannot be matched unambiguously across versions.
            use eska_project_core::project::forms::FormIssue;
            if document.diagnostics.iter().any(|d| {
                matches!(
                    d.issue,
                    FormIssue::DuplicateIdentity | FormIssue::InvalidIdentity
                )
            }) {
                return None;
            }
            let residual = document.scm_unmapped_fingerprint();
            let preview = FormPreview::from_document(document);
            let labels = super::dto::Labels::new().ok()?;
            let mut model = dto::model_value(&labels, &preview, super::API_MINOR).ok()?;
            model["unmapped"] = json!(residual);
            serde_json::to_vec(&model).ok()
        });
    if let Some(bytes) = result
        && bytes.len() <= MAX_MODEL_BYTES
        && std::io::stdout().lock().write_all(&bytes).is_ok()
    {
        std::process::ExitCode::SUCCESS
    } else {
        std::process::ExitCode::FAILURE
    }
}

/// Private, sequential transport: the caller answers point reads from one Git side.
pub fn form_snapshot_context() -> std::process::ExitCode {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use eska_project_core::project::forms::{FormIssue, scm_snapshot};
    use std::{
        io::{self, BufRead, Read, Write},
        path::Path,
    };

    const MAX_REPLY: usize = 45 * 1024 * 1024;
    fn line(reader: &mut impl BufRead, limit: usize) -> io::Result<String> {
        let mut data = String::new();
        let size = reader.take((limit + 1) as u64).read_line(&mut data)?;
        if size == 0 || size > limit || !data.ends_with('\n') {
            return Err(io::Error::other("invalid snapshot transport"));
        }
        Ok(data)
    }
    fn capture() -> Option<Vec<u8>> {
        let mut reader = io::BufReader::new(io::stdin());
        let path: String = serde_json::from_str(&line(&mut reader, 32 * 1024).ok()?).ok()?;
        let result = scm_snapshot(Path::new(&path), move |path| {
            let path = path
                .components()
                .map(|component| component.as_os_str().to_str())
                .collect::<Option<Vec<_>>>()
                .ok_or_else(|| io::Error::other("invalid snapshot path"))?
                .join("/");
            {
                let mut output = io::stdout().lock();
                serde_json::to_writer(&mut output, &json!({"type":"read","path":path}))?;
                writeln!(output)?;
                output.flush()?;
            }
            let response: Option<String> = serde_json::from_str(&line(&mut reader, MAX_REPLY)?)?;
            response
                .map(|value| STANDARD.decode(value).map_err(io::Error::other))
                .transpose()
        })
        .ok()?;
        let preview = result.preview;
        if preview
            .documents
            .iter()
            .flat_map(|document| &document.diagnostics)
            .any(|d| {
                matches!(
                    d.issue,
                    FormIssue::DuplicateIdentity | FormIssue::InvalidIdentity
                )
            })
        {
            return None;
        }
        let residual = preview
            .documents
            .iter()
            .map(eska_project_core::project::forms::FormDocument::scm_unmapped_fingerprint)
            .collect::<Vec<_>>();
        let labels = super::dto::Labels::new().ok()?;
        let mut model = dto::model_value(&labels, &preview, super::API_MINOR).ok()?;
        model["unmapped"] = json!(residual);
        let profile = resolved_profile(&preview, result.platform_854);
        serde_json::to_vec(&json!({"type":"result","model":model,"profile":profile,
            "limited":preview.limited_context || result.automatic_commands_omitted,
            "automaticCommandsOmitted":result.automatic_commands_omitted}))
        .ok()
    }
    if let Some(bytes) = capture()
        && bytes.len() <= MAX_MODEL_BYTES
        && std::io::stdout().lock().write_all(&bytes).is_ok()
    {
        std::process::ExitCode::SUCCESS
    } else {
        std::process::ExitCode::FAILURE
    }
}

fn resolved_profile(preview: &FormPreview, platform_854: bool) -> &'static str {
    if platform_854
        && configuration_value(preview, "InterfaceCompatibilityMode") == Some("Version8_5")
    {
        "version-8.5"
    } else {
        "taxi-8.3.27"
    }
}

#[cfg(test)]
mod profile_tests {
    use super::*;
    #[test]
    fn new_profiles_are_advertised_only_to_negotiated_clients() {
        assert!(capability(55).get("profiles").is_none());
        assert_eq!(capability(55)["profile"], "taxi-8.3.27");
        assert_eq!(
            capability(56)["profiles"],
            json!(["taxi-8.3.27", "version-8.5"])
        );
    }
}
