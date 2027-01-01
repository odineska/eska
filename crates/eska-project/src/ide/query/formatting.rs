//! Document and private-draft formatting share pure component calls while retaining their distinct source guards.

use super::{params::Key, session_error};
use crate::ide::{
    envelope::{domain, error},
    errors, formatting, params,
    server::Server,
};
use eska_project_core::formatting::{
    Error, Language, Patch,
    context::Context,
    protection,
    protocol::{MAX_TEXT_BYTES, Range, Request, Response, source_sha256},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{fs, io::Read, path::Path, sync::atomic::AtomicBool};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Input {
    version: String,
    text: Option<String>,
    buffer_id: Option<String>,
    range: Option<Range>,
    user_read_only: bool,
    formatter: Option<params::Path>,
}

impl Input {
    fn validate(&self, method: &str, minor: u32) -> Result<(), Value> {
        if method == "format/constructorQuery" {
            if minor < 162 {
                return Err(error(-32601));
            }
            if self.text.is_some() || self.buffer_id.is_some() || self.range.is_some() {
                return Err(error(-32602));
            }
        }
        if params::counter(&self.version)? == 0 {
            return Err(error(-32602));
        }
        if self.user_read_only {
            return Err(formatting::failure(Error::new(
                "source_read_only",
                "document",
            )));
        }
        Ok(())
    }
}

#[derive(Deserialize)]
struct Document {
    source: params::Path,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Draft {
    query_session_id: String,
    revision: String,
    constructor_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SettingsPreview {
    settings_root: params::Path,
    revision: Option<String>,
    edits: Vec<eska_project_core::project::settings::Edit>,
}

struct Formatted {
    request: Request,
    response: Response,
    effective: eska_project_core::formatting::Effective,
    version: Option<String>,
}

impl Server {
    /// No retained formatting plan mutates text or checkpoints; the IDE applies version-checked native edits.
    pub(in crate::ide) fn formatting(
        &mut self,
        method: &str,
        args: &Value,
        cancelled: &AtomicBool,
        closed: &AtomicBool,
    ) -> Result<Value, Value> {
        let key = buffer_key();
        match method {
            "format/bufferBegin" => {
                if args["bytes"]
                    .as_u64()
                    .is_some_and(|bytes| bytes > MAX_TEXT_BYTES as u64)
                {
                    return Err(formatting::failure(Error::new("text_too_large", "text")));
                }
                return self.queries.begin_buffer(&key, args);
            }
            "format/bufferAppend" => return self.queries.append_buffer(&key, args),
            "format/bufferClose" => return self.queries.close("query/bufferClose", &key, args),
            _ => {}
        }
        params::optional_fields(args, &["text", "bufferId", "range", "formatter"])?;
        let input: Input = params::decode(args)?;
        input.validate(method, self.client_minor)?;
        if method == "format/constructorQuery" {
            return self.format_query(args, &input, None, cancelled, closed);
        }
        let text = self
            .queries
            .input_text(&key, input.text.as_deref(), input.buffer_id.as_deref())?
            .ok_or_else(|| error(-32602))?
            .to_owned();
        if method == "format/query" {
            return self.format_query(args, &input, Some(text), cancelled, closed);
        }
        let document: Document = params::decode(args)?;
        let source = document.source.native()?;
        if !source.is_absolute() {
            return Err(error(-32602));
        }
        let path = fs::canonicalize(&source)
            .map_err(|_| formatting::failure(Error::new("source_io", "source")))?;
        let known = self.session.as_ref().is_some_and(|session| {
            session
                .workspace
                .projects()
                .iter()
                .any(|project| path.starts_with(project.project().root()))
        });
        if !known
            && !self
                .source_root
                .as_ref()
                .is_some_and(|root| path.starts_with(root))
        {
            return Err(formatting::failure(Error::new(
                "unsupported_source",
                "source",
            )));
        }
        if method == "format/settingsPreview" {
            let draft: SettingsPreview = params::decode(args)?;
            let root = draft.settings_root.native()?;
            if !root.is_absolute()
                || path.extension().and_then(|value| value.to_str()) != Some("bsl")
            {
                return Err(error(-32602));
            }
            let plan = eska_project_core::project::settings::preview(
                &root,
                eska_project_core::project::settings::SettingsFile::Manifest,
                draft.revision.as_deref(),
                eska_project_core::project::settings::Update::Manifest(draft.edits),
            )
            .map_err(|_| formatting::failure(Error::new("invalid_config", "draft")))?;
            let mut context = Context::open(&path, &[], false).map_err(formatting::failure)?;
            context
                .preview_manifest(plan.root(), plan.after())
                .map_err(formatting::failure)?;
            let pair = request(&context, &path, Language::Bsl, text, None)?;
            let result = execute(&context, pair, &input, cancelled, closed)?;
            context.check_current().map_err(formatting::failure)?;
            let current = eska_project_core::project::settings::show(
                plan.root(),
                eska_project_core::project::settings::SettingsFile::Manifest,
            )
            .map_err(|_| formatting::failure(Error::new("config_conflict", "draft")))?;
            if current.revision != draft.revision {
                return Err(formatting::failure(Error::new("config_conflict", "draft")));
            }
            return Ok(reply(
                &input,
                &result.response,
                &result.effective,
                result.version.as_deref(),
            ));
        }
        format_document(&path, &input, text, cancelled, closed)
    }

    /// A query owns its source lease and must acknowledge the native draft before formatting can begin.
    fn format_query(
        &mut self,
        args: &Value,
        input: &Input,
        text: Option<String>,
        cancelled: &AtomicBool,
        closed: &AtomicBool,
    ) -> Result<Value, Value> {
        self.check_session(args)?;
        let key = Key::decode(args)?;
        let draft: Draft = params::decode(args)?;
        let session = self.session.as_mut().ok_or_else(|| error(-32603))?;
        let state = session
            .projects
            .iter()
            .find(|state| state.id == key.project)
            .ok_or_else(|| domain("unknown_project", json!({"projectId":key.project})))?;
        if state.reopen {
            return Err(domain(
                "reopen_required",
                json!({"reason":"manifest_changed"}),
            ));
        }
        if state.refresh {
            return Err(domain("resync_required", json!({"reason":"file_events"})));
        }
        let project = session
            .workspace
            .project_mut(&state.scope)
            .map_err(|error| errors::workspace(&error))?;
        project
            .check_generation(params::counter(&key.generation)?)
            .map_err(|error| errors::workspace(&error))?;
        let entry = self
            .queries
            .sessions
            .get(&draft.query_session_id)
            .filter(|entry| entry.key.same_owner(&key))
            .ok_or_else(|| super::failure("unknown_query_session"))?;
        let revision = params::counter(&draft.revision)?;
        let token = draft
            .constructor_id
            .as_deref()
            .map(params::counter)
            .transpose()?;
        let text = match (text, token) {
            (Some(text), None) => {
                entry
                    .core
                    .check_draft_formatting(project, revision, &text, input.user_read_only)
                    .map_err(session_error)?;
                text
            }
            (None, Some(token)) => entry
                .core
                .check_constructor_formatting(project, token, revision, input.user_read_only)
                .map_err(session_error)?
                .to_owned(),
            _ => return Err(error(-32602)),
        };
        protection::check_query_owner(project, entry.core.document(), entry.core.identity())
            .map_err(formatting::failure)?;
        let path = project
            .project()
            .source()
            .join(entry.core.document().path());
        let context =
            Context::open(project.project().root(), &[], false).map_err(formatting::failure)?;
        let request = request(&context, &path, Language::Sdbl, text, input.range)?;
        let result = execute(&context, request, input, cancelled, closed)?;
        if let Some(token) = token {
            let current = entry
                .core
                .check_constructor_formatting(project, token, revision, input.user_read_only)
                .map_err(session_error)?;
            check_constructor_output(current, &result)?;
        } else {
            entry
                .core
                .check_draft_formatting(
                    project,
                    revision,
                    &result.request.text,
                    input.user_read_only,
                )
                .map_err(session_error)?;
        }
        protection::check_query_owner(project, entry.core.document(), entry.core.identity())
            .map_err(formatting::failure)?;
        context.check_current().map_err(formatting::failure)?;
        Ok(reply(
            input,
            &result.response,
            &result.effective,
            result.version.as_deref(),
        ))
    }
}

/// Revalidate the exact result and preserve all significant query tokens before returning a plan.
fn check_constructor_output(current: &str, result: &Formatted) -> Result<(), Value> {
    if current != result.request.text {
        return Err(super::failure("stale_draft"));
    }
    if !result.response.edits.is_empty() {
        let mut output = String::with_capacity(current.len());
        let mut start = 0;
        for edit in &result.response.edits {
            output.push_str(&current[start..edit.range.start]);
            output.push_str(&edit.text);
            start = edit.range.end;
        }
        output.push_str(&current[start..]);
        eska_project_core::project::query::check_format_tokens(current, &output).map_err(|_| {
            formatting::failure(Error::new("component_response_invalid", "query_tokens"))
        })?;
    }
    Ok(())
}

/// Native buffers may be dirty; the disk fingerprint detects independent external source replacement.
fn format_document(
    path: &Path,
    input: &Input,
    text: String,
    cancelled: &AtomicBool,
    closed: &AtomicBool,
) -> Result<Value, Value> {
    let language = match path.extension().and_then(|extension| extension.to_str()) {
        Some("bsl") => Language::Bsl,
        Some("sdbl") => Language::Sdbl,
        _ => {
            return Err(formatting::failure(Error::new(
                "unsupported_language",
                "source",
            )));
        }
    };
    let mut context = Context::open(path, &[], false).map_err(formatting::failure)?;
    let request = request(&context, path, language, text, input.range)?;
    if request.1.excluded {
        let result = execute(&context, request, input, cancelled, closed)?;
        context.check_current().map_err(formatting::failure)?;
        return Ok(reply(
            input,
            &result.response,
            &result.effective,
            result.version.as_deref(),
        ));
    }
    context
        .check_file(path)
        .and_then(|access| access.check_range(&request.0.text, request.0.range))
        .map_err(formatting::failure)?;
    let disk = fingerprint(path)?;
    let result = execute(&context, request, input, cancelled, closed)?;
    context.check_current().map_err(formatting::failure)?;
    if !result.effective.excluded {
        context
            .check_file(path)
            .and_then(|access| access.check_response(&result.request, &result.response))
            .map_err(formatting::failure)?;
    }
    if fingerprint(path)? != disk {
        return Err(formatting::failure(Error::new("source_conflict", "source")));
    }
    Ok(reply(
        input,
        &result.response,
        &result.effective,
        result.version.as_deref(),
    ))
}

/// Operation styles always come from core; native tab settings are presentation preferences only.
fn request(
    context: &Context,
    path: &Path,
    language: Language,
    text: String,
    range: Option<Range>,
) -> Result<(Request, eska_project_core::formatting::Effective), Value> {
    let effective = context
        .policy(path, language, &Patch::default())
        .map_err(formatting::failure)?;
    let request = Request {
        schema_version: 1,
        language,
        text,
        options: effective.options.clone(),
        range,
    };
    request.validate().map_err(formatting::failure)?;
    Ok((request, effective))
}

/// Excluded sources issue a deterministic no-op without starting a missing optional component.
fn execute(
    context: &Context,
    pair: (Request, eska_project_core::formatting::Effective),
    input: &Input,
    cancelled: &AtomicBool,
    closed: &AtomicBool,
) -> Result<Formatted, Value> {
    let (request, effective) = pair;
    let (response, version) = if effective.excluded {
        (
            Response {
                schema_version: 1,
                source_sha256: source_sha256(&request.text),
                edits: Vec::new(),
                formatted_range: request.range.unwrap_or(Range {
                    start: 0,
                    end: request.text.len(),
                }),
            },
            None,
        )
    } else {
        let (response, version) = formatting::invoke(
            &request,
            input.formatter.as_ref(),
            context.root(),
            cancelled,
            closed,
        )?;
        (response, Some(version))
    };
    Ok(Formatted {
        request,
        response,
        effective,
        version,
    })
}

/// Native adapters receive one policy and byte plan, bound to their exact document version.
fn reply(
    input: &Input,
    response: &Response,
    effective: &eska_project_core::formatting::Effective,
    version: Option<&str>,
) -> Value {
    json!({"schemaVersion":1,"version":input.version,"plan":response,"effective":effective,"formatterVersion":version})
}

/// Uploaded formatting text has a connection-local namespace independent of metadata generations.
fn buffer_key() -> Key {
    Key {
        session: "@format".into(),
        project: "@format".into(),
        generation: "1".into(),
    }
}

/// The format API never reads an unbounded external file solely to check for an intervening disk change.
fn fingerprint(path: &Path) -> Result<String, Value> {
    let mut bytes = Vec::new();
    fs::File::open(path)
        .and_then(|file| file.take(8 * 1024 * 1024 + 1).read_to_end(&mut bytes))
        .map_err(|_| formatting::failure(Error::new("source_io", "source")))?;
    if bytes.len() > 8 * 1024 * 1024 {
        return Err(formatting::failure(Error::new("text_too_large", "disk")));
    }
    // A BSL/SDBL owner must be UTF-8; the exact BOM and line endings participate in its fingerprint.
    let text = String::from_utf8(bytes)
        .map_err(|_| formatting::failure(Error::new("invalid_utf8", "source")))?;
    Ok(source_sha256(&text))
}
