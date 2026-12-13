//! One transient, workspace-scoped upload imports a checked local resource without client paths.

use base64::{Engine as _, engine::general_purpose::STANDARD};
use eska_project_core::project::{
    metadata_edit::snapshot_bytes,
    metadata_model::ObjectId,
    metadata_objects::ObjectError,
    metadata_workspace::{
        MAX_COMMON_PNG_BYTES, MAX_WSDL_BYTES, ProjectSession, PropertyEditError, WsReferenceError,
    },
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
    kind: Kind,
    reviewed: Option<String>,
}

impl Upload {
    fn append(&mut self, args: &Value) -> Result<Value, Value> {
        let offset: usize = params::decode(&args["offset"])?;
        let data = string(args, "data")?;
        if self.reviewed.is_some()
            || offset != self.data.len()
            || data.len() > CHUNK_BYTES.div_ceil(3) * 4
        {
            return Err(self.kind.invalid());
        }
        let bytes = STANDARD.decode(data).map_err(|_| error(-32602))?;
        if bytes.is_empty()
            || bytes.len() > CHUNK_BYTES
            || self.data.len() + bytes.len() > self.bytes
        {
            return Err(self.kind.invalid());
        }
        self.data.extend(bytes);
        Ok(json!({"received":self.data.len()}))
    }

    fn content(&self) -> Result<&[u8], Value> {
        if self.data.len() != self.bytes || snapshot_bytes(&self.data) != self.digest {
            return Err(self.kind.invalid());
        }
        Ok(&self.data)
    }

    fn edit(
        &self,
        project: &mut ProjectSession,
        output: Option<&str>,
    ) -> Result<Value, (Value, bool)> {
        let data = self.content().map_err(|error| (error, false))?;
        match self.kind {
            Kind::Wsdl => {
                let content = std::str::from_utf8(data)
                    .map_err(|_| (domain("wsdl_invalid_contract", json!({})), false))?;
                project
                    .ws_replace(&self.object, &self.previous, content, output)
                    .map(|value| json!(value))
                    .map_err(|error| {
                        let committed = matches!(
                            &error,
                            WsReferenceError::Source(PropertyEditError::Committed(_))
                        );
                        (failure(error), committed)
                    })
            }
            Kind::Picture => project
                .common_picture_png(&self.object, &self.previous, data, output)
                .map(|value| json!(value))
                .map_err(|error| {
                    let committed = matches!(&error, ObjectError::Committed(_));
                    (super::authoring::object_failure(error), committed)
                }),
        }
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum Kind {
    Wsdl,
    Picture,
}
#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum Action {
    Info,
    Begin,
    Chunk,
    Preview,
    Apply,
    Close,
}

impl Kind {
    const fn max_bytes(self) -> usize {
        match self {
            Self::Wsdl => MAX_WSDL_BYTES,
            Self::Picture => MAX_COMMON_PNG_BYTES,
        }
    }
    fn invalid(self) -> Value {
        let code = match self {
            Self::Wsdl => "wsdl_upload_invalid",
            Self::Picture => "picture_upload_invalid",
        };
        domain(code, json!({}))
    }
    fn stale(self) -> Value {
        let code = match self {
            Self::Wsdl => "wsdl_upload_stale",
            Self::Picture => "picture_upload_stale",
        };
        domain(code, json!({}))
    }
}

pub(super) fn capabilities(kind: Kind) -> Value {
    json!({"maxBytes":kind.max_bytes(),"chunkBytes":CHUNK_BYTES})
}

pub(super) fn method(name: &str) -> Option<(Kind, Action)> {
    use Action::{Apply, Begin, Chunk, Close, Info, Preview};
    use Kind::{Picture, Wsdl};
    Some(match name {
        "metadata/wsReference" => (Wsdl, Info),
        "metadata/wsImportBegin" => (Wsdl, Begin),
        "metadata/wsImportChunk" => (Wsdl, Chunk),
        "metadata/wsImportPreview" => (Wsdl, Preview),
        "metadata/wsImportApply" => (Wsdl, Apply),
        "metadata/wsImportClose" => (Wsdl, Close),
        "metadata/commonPicture" => (Picture, Info),
        "metadata/pictureImportBegin" => (Picture, Begin),
        "metadata/pictureImportChunk" => (Picture, Chunk),
        "metadata/pictureImportPreview" => (Picture, Preview),
        "metadata/pictureImportApply" => (Picture, Apply),
        "metadata/pictureImportClose" => (Picture, Close),
        _ => return None,
    })
}

impl State {
    pub(super) fn request(
        &mut self,
        (kind, action): (Kind, Action),
        args: &Value,
        session: &str,
        state: &mut ProjectState,
        project: &mut ProjectSession,
        events: &mut Vec<Value>,
    ) -> Result<Value, Value> {
        match action {
            Action::Info => info(kind, project, args),
            Action::Begin => self.begin(kind, project, &state.id, args),
            Action::Close => {
                let token = string(args, "uploadId")?;
                if self.upload.as_ref().is_some_and(|upload| {
                    upload.kind == kind && upload.project == state.id && upload.token == token
                }) {
                    self.upload = None;
                }
                Ok(json!({}))
            }
            Action::Apply => self.apply(kind, project, state, session, args, events),
            Action::Chunk | Action::Preview => {
                let upload = self.current(kind, &state.id, project.generation(), args)?;
                if action == Action::Chunk {
                    upload.append(args)
                } else {
                    let result = upload.edit(project, None).map_err(|(error, _)| error)?;
                    upload.reviewed = result["changed"]
                        .as_bool()
                        .unwrap_or_default()
                        .then(|| result["outputSnapshot"].as_str().map(str::to_owned))
                        .flatten();
                    Ok(result)
                }
            }
        }
    }

    fn begin(
        &mut self,
        kind: Kind,
        project: &ProjectSession,
        project_id: &str,
        args: &Value,
    ) -> Result<Value, Value> {
        let object: ObjectId = params::decode(&args["objectId"])?;
        let digest = string(args, "digest")?;
        let expected = string(args, "snapshot")?;
        let bytes: usize = params::decode(&args["bytes"])?;
        if bytes == 0 || bytes > kind.max_bytes() || !hash(digest) {
            return Err(kind.invalid());
        }
        let (snapshot, writable) = match kind {
            Kind::Wsdl => {
                let owner = project.ws_reference(&object).map_err(failure)?;
                (owner.snapshot, owner.writable)
            }
            Kind::Picture => {
                let owner = project
                    .common_picture_state(&object)
                    .map_err(super::authoring::object_failure)?;
                (owner.snapshot, owner.writable)
            }
        };
        if !writable {
            return Err(domain("property_read_only", json!({})));
        }
        if snapshot != expected {
            return Err(kind.stale());
        }
        self.serial = self.serial.checked_add(1).ok_or_else(|| error(-32603))?;
        let token = self.serial.to_string();
        self.upload = Some(Upload {
            token: token.clone(),
            project: project_id.into(),
            generation: project.generation(),
            object,
            previous: snapshot,
            digest: digest.into(),
            bytes,
            data: Vec::with_capacity(bytes),
            kind,
            reviewed: None,
        });
        Ok(json!({"uploadId":token}))
    }

    fn current(
        &mut self,
        kind: Kind,
        project: &str,
        generation: u64,
        args: &Value,
    ) -> Result<&mut Upload, Value> {
        let token = string(args, "uploadId")?;
        let upload = self
            .upload
            .as_mut()
            .filter(|u| u.kind == kind && u.project == project && u.token == token)
            .ok_or_else(|| kind.invalid())?;
        if upload.generation != generation {
            return Err(kind.stale());
        }
        Ok(upload)
    }

    fn apply(
        &mut self,
        kind: Kind,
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
        let found = self.current(kind, &state.id, generation, args)?;
        let output = string(args, "outputSnapshot")?;
        if found.reviewed.as_deref() != Some(output) {
            return Err(kind.invalid());
        }
        // Consume once before entering the write boundary, including ambiguous errors.
        let upload = self.upload.take().ok_or_else(|| error(-32603))?;
        let result = upload.edit(project, Some(output));
        if project.generation() != generation || matches!(&result, Err((_, true))) {
            state.refresh = result.is_err();
            metadata::changed(session, state, project, Value::Null, events)?;
            Server::progress_event(session, state, project, events);
        }
        result.map_err(|(error, _)| error)
    }
}

fn info(kind: Kind, project: &ProjectSession, args: &Value) -> Result<Value, Value> {
    let object = params::decode(&args["objectId"])?;
    match kind {
        Kind::Wsdl => {
            let owner = project.ws_reference(&object).map_err(failure)?;
            let mut result = json!(owner);
            result["paths"] = json!(owner.source_paths.each_ref().map(|path| dto::path(path)));
            Ok(result)
        }
        Kind::Picture => {
            let owner = project
                .common_picture_state(&object)
                .map_err(super::authoring::object_failure)?;
            let mut result = json!(owner);
            result["paths"] = json!(owner.source_paths.each_ref().map(|path| dto::path(path)));
            result["png"] = json!(owner.original_png.map(|bytes| STANDARD.encode(bytes)));
            Ok(result)
        }
    }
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
