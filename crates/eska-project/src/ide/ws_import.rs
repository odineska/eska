//! One transient, workspace-scoped upload transports a local WSDL without accepting client paths.

use base64::{Engine as _, engine::general_purpose::STANDARD};
use eska_project_core::project::{
    metadata_edit::snapshot_bytes,
    metadata_model::ObjectId,
    metadata_workspace::{MAX_WSDL_BYTES, ProjectSession, PropertyEditError, WsReferenceError},
};
use serde_json::{Value, json};

use super::{
    dto, editing,
    envelope::{domain, error},
    metadata, params,
    server::{ProjectState, Server},
};

const CHUNK_BYTES: usize = 131_072;

#[derive(Default)]
pub(super) struct State {
    serial: u64,
    upload: Option<Upload>,
}

struct Upload {
    token: String,
    project: String,
    generation: u64,
    object: ObjectId,
    previous: String,
    digest: String,
    bytes: usize,
    data: Vec<u8>,
    reviewed: bool,
}

impl Upload {
    fn append(&mut self, args: &Value) -> Result<Value, Value> {
        let offset: usize = params::decode(&args["offset"])?;
        let data = string(args, "data")?;
        if self.reviewed || offset != self.data.len() || data.len() > CHUNK_BYTES.div_ceil(3) * 4 {
            return Err(domain("wsdl_upload_invalid", json!({})));
        }
        let bytes = STANDARD.decode(data).map_err(|_| error(-32602))?;
        if bytes.is_empty()
            || bytes.len() > CHUNK_BYTES
            || self.data.len() + bytes.len() > self.bytes
        {
            return Err(domain("wsdl_upload_invalid", json!({})));
        }
        self.data.extend(bytes);
        Ok(json!({"received":self.data.len()}))
    }

    fn content(&self) -> Result<&str, Value> {
        if self.data.len() != self.bytes || snapshot_bytes(&self.data) != self.digest {
            return Err(domain("wsdl_upload_invalid", json!({})));
        }
        std::str::from_utf8(&self.data).map_err(|_| domain("wsdl_invalid_contract", json!({})))
    }
}

pub(super) fn capabilities() -> Value {
    json!({"maxBytes":MAX_WSDL_BYTES,"chunkBytes":CHUNK_BYTES})
}

pub(super) fn method(name: &str) -> bool {
    matches!(
        name,
        "metadata/wsReference"
            | "metadata/wsImportBegin"
            | "metadata/wsImportChunk"
            | "metadata/wsImportPreview"
            | "metadata/wsImportApply"
            | "metadata/wsImportClose"
    )
}

impl State {
    pub(super) fn request(
        &mut self,
        method: &str,
        args: &Value,
        session: &str,
        state: &mut ProjectState,
        project: &mut ProjectSession,
        events: &mut Vec<Value>,
    ) -> Result<Value, Value> {
        match method {
            "metadata/wsReference" => info(project, args),
            "metadata/wsImportBegin" => self.begin(project, &state.id, args),
            "metadata/wsImportClose" => {
                let token = string(args, "uploadId")?;
                if self
                    .upload
                    .as_ref()
                    .is_some_and(|upload| upload.project == state.id && upload.token == token)
                {
                    self.upload = None;
                }
                Ok(json!({}))
            }
            "metadata/wsImportApply" => self.apply(project, state, session, args, events),
            "metadata/wsImportChunk" | "metadata/wsImportPreview" => {
                let upload = self.current(&state.id, project.generation(), args)?;
                if method == "metadata/wsImportChunk" {
                    upload.append(args)
                } else {
                    let result = project
                        .ws_replace(&upload.object, &upload.previous, upload.content()?, None)
                        .map_err(failure)?;
                    upload.reviewed = result.changed;
                    Ok(json!(result))
                }
            }
            _ => Err(error(-32601)),
        }
    }

    fn begin(
        &mut self,
        project: &ProjectSession,
        project_id: &str,
        args: &Value,
    ) -> Result<Value, Value> {
        let object: ObjectId = params::decode(&args["objectId"])?;
        let digest = string(args, "digest")?;
        let expected = string(args, "snapshot")?;
        let bytes: usize = params::decode(&args["bytes"])?;
        if bytes == 0 || bytes > MAX_WSDL_BYTES || !hash(digest) {
            return Err(domain("wsdl_upload_invalid", json!({})));
        }
        let owner = project.ws_reference(&object).map_err(failure)?;
        if !owner.writable {
            return Err(domain("property_read_only", json!({})));
        }
        if owner.snapshot != expected {
            return Err(domain("wsdl_upload_stale", json!({})));
        }
        self.serial = self.serial.checked_add(1).ok_or_else(|| error(-32603))?;
        let token = self.serial.to_string();
        self.upload = Some(Upload {
            token: token.clone(),
            project: project_id.into(),
            generation: project.generation(),
            object,
            previous: owner.snapshot,
            digest: digest.into(),
            bytes,
            data: Vec::with_capacity(bytes),
            reviewed: false,
        });
        Ok(json!({"uploadId":token}))
    }

    fn current(
        &mut self,
        project: &str,
        generation: u64,
        args: &Value,
    ) -> Result<&mut Upload, Value> {
        let token = string(args, "uploadId")?;
        let upload = self
            .upload
            .as_mut()
            .filter(|u| u.project == project && u.token == token)
            .ok_or_else(|| domain("wsdl_upload_invalid", json!({})))?;
        if upload.generation != generation {
            return Err(domain("wsdl_upload_stale", json!({})));
        }
        Ok(upload)
    }

    fn apply(
        &mut self,
        project: &mut ProjectSession,
        state: &mut ProjectState,
        session: &str,
        args: &Value,
        events: &mut Vec<Value>,
    ) -> Result<Value, Value> {
        if state.event == u64::MAX {
            return Err(domain("generation_exhausted", json!({})));
        }
        let generation = project.generation();
        let found = self.current(&state.id, generation, args)?;
        let output = string(args, "outputSnapshot")?;
        if !found.reviewed || found.digest != output {
            return Err(domain("wsdl_upload_invalid", json!({})));
        }
        // Consume once before entering the write boundary, including ambiguous errors.
        let upload = self.upload.take().ok_or_else(|| error(-32603))?;
        let result = project.ws_replace(
            &upload.object,
            &upload.previous,
            upload.content()?,
            Some(output),
        );
        if project.generation() != generation
            || matches!(
                &result,
                Err(WsReferenceError::Source(PropertyEditError::Committed(_)))
            )
        {
            state.refresh = result.is_err();
            metadata::changed(session, state, project, Value::Null, events)?;
            Server::progress_event(session, state, project, events);
        }
        result.map(|value| json!(value)).map_err(failure)
    }
}

fn info(project: &ProjectSession, args: &Value) -> Result<Value, Value> {
    let object = params::decode(&args["objectId"])?;
    let owner = project.ws_reference(&object).map_err(failure)?;
    let mut result = json!(owner);
    result["paths"] = json!(owner.source_paths.each_ref().map(|path| dto::path(path)));
    Ok(result)
}

fn string<'a>(input: &'a Value, key: &str) -> Result<&'a str, Value> {
    input[key].as_str().ok_or_else(|| error(-32602))
}

fn hash(input: &str) -> bool {
    input.len() == 64
        && input
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn failure(error: WsReferenceError) -> Value {
    match error {
        WsReferenceError::Source(error) => editing::failure(error),
        WsReferenceError::InvalidContract => domain("wsdl_invalid_contract", json!({})),
        WsReferenceError::Dependencies => domain("wsdl_dependencies_unsupported", json!({})),
    }
}
