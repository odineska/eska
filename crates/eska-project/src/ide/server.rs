//! One serial domain worker owns the complete active discovery context.

use super::{
    dto,
    envelope::{domain, error},
    errors, params,
};
use eska_project_core::project::{
    metadata_model::ProjectScope,
    metadata_workspace::{
        MetadataWorkspace,
        search::{IndexProgress, IndexState},
    },
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

pub(super) struct ProjectState {
    pub id: String,
    pub scope: ProjectScope,
    pub event: u64,
    pub file: u64,
    pub refresh: bool,
    pub reopen: bool,
    pub last_progress: Option<(IndexProgress, Instant)>,
    pub inactive: Option<Box<eska_project_core::project::metadata_workspace::SuspendedProject>>,
}
pub(super) struct Session {
    pub id: String,
    pub workspace: MetadataWorkspace,
    pub activity: Option<super::activity::WorkspaceActivity>,
    pub projects: Vec<ProjectState>,
    pub resource_import: super::resource_import::State,
}
/// A compatibility entry and a standalone component expose different executable identities.
#[derive(Clone, Copy)]
pub(super) enum Identity {
    Legacy,
    Project,
}

impl Identity {
    /// Identity is selected by the entry point, never supplied by an untrusted protocol request.
    const fn name(self) -> &'static str {
        match self {
            Self::Legacy => "eska",
            Self::Project => "eska-project",
        }
    }
}

pub(super) struct Server {
    identity: Identity,
    pub analyzer_lease: Option<(
        String,
        eska_analyzer::configuration::Lease,
        eska_analyzer::configuration::Plan,
    )>,
    pub initialized: bool,
    pub closing: bool,
    pub session: Option<Session>,
    pub labels: dto::Labels,
    pub(super) client_minor: u32,
    pub(super) queries: super::query::State,
    pub(super) forms: super::forms::State,
    pub(super) recovery: super::query::RecoveryState,
    pub(super) recovery_root: Option<std::path::PathBuf>,
    pub(super) source_root: Option<std::path::PathBuf>,
    pub(super) property_editing: bool,
    serial: u64,
    round_robin: usize,
}

impl Server {
    /// Construct locale-independent protocol state without discovering a project.
    pub(super) fn new(
        identity: Identity,
    ) -> Result<Self, eska_presentation::localization::LocalizationError> {
        Ok(Self {
            identity,
            analyzer_lease: None,
            initialized: false,
            closing: false,
            session: None,
            labels: dto::Labels::new()?,
            client_minor: 0,
            queries: super::query::State::default(),
            forms: super::forms::State::default(),
            source_root: std::env::current_dir()
                .ok()
                .and_then(|path| std::fs::canonicalize(path).ok()),
            recovery: super::query::RecoveryState::default(),
            recovery_root: std::env::current_dir().ok().and_then(|start| {
                start
                    .ancestors()
                    .find(|path| path.join("eska.toml").is_file())
                    .map(std::path::Path::to_path_buf)
            }),
            property_editing: false,
            serial: 0,
            round_robin: 0,
        })
    }

    /// Dispatch lifecycle requests or delegate to the metadata adapter.
    pub(super) fn execute(
        &mut self,
        method: &str,
        args: &Value,
        events: &mut Vec<Value>,
        cancelled: &AtomicBool,
        connection_closed: &AtomicBool,
    ) -> Result<Value, Value> {
        if self.closing || (!self.initialized && method != "initialize") {
            return Err(domain(
                "invalid_state",
                json!({"state":if self.closing { "closing" } else { "uninitialized" }}),
            ));
        }
        if !args.is_object() {
            return Err(error(-32602));
        }
        let optional = match method {
            "initialize" => &["locale", "allowPropertyEdits"][..],
            "workspace/open" => &["diskCache"],
            "metadata/children" => &["hideEmptyRootSections"],
            "metadata/search" => &["limit", "synonymLanguage"],
            "metadata/refresh" => &["resetFileSequence"],
            "metadata/indexErrors" => &["offset", "limit"],
            "query/sessionPrepare" => &["saveCleanOwner"],
            _ => &[],
        };
        params::optional_fields(args, optional)?;
        if method == "query/sessionPrepare"
            && self.client_minor < 55
            && args.get("saveCleanOwner").is_some()
        {
            return Err(error(-32602));
        }
        if super::metadata::writes(method) && !self.property_editing {
            return Err(domain(
                "property_read_only",
                json!({"reason":"client_read_only"}),
            ));
        }
        match method {
            "initialize" => self.initialize(args),
            "workspace/open" => self.open(args),
            method if super::activity::is_method(method) && self.client_minor >= 35 => {
                self.activity(method, args, events)
            }
            "project/info" => {
                self.check_session(args)?;
                self.info()
            }
            "workspace/close" => {
                self.check_session(args)?;
                self.close_workspace();
                Ok(Value::Null)
            }
            "shutdown" => {
                self.close_workspace();
                self.recovery = super::query::RecoveryState::default();
                self.closing = true;
                Ok(Value::Null)
            }
            method if super::formatting::is_method(method) && self.client_minor >= 33 => {
                self.formatting(method, args, cancelled, connection_closed)
            }
            method if super::query::is_language_method(method) && self.client_minor >= 34 => {
                self.language(method, args, cancelled, connection_closed)
            }
            method if super::metadata::is_method(method) => self.metadata(method, args, events),
            method if super::forms::is_method(method) && self.client_minor >= 36 => {
                self.forms(method, args)
            }
            method if super::query::is_recovery_method(method) => {
                if self.client_minor < 14
                    || (method == "query/recoveryPreparedRead" && self.client_minor < 16)
                {
                    Err(error(-32601))
                } else {
                    self.query_recovery(method, args)
                }
            }
            method if super::query::is_source_preview_method(method) => {
                if self.client_minor < 18 {
                    Err(error(-32601))
                } else {
                    self.source_preview(method, args)
                }
            }
            method if super::query::is_source_method(method) && self.client_minor < 17 => {
                Err(error(-32601))
            }
            method if super::query::is_session_method(method) && self.client_minor < 15 => {
                Err(error(-32601))
            }
            method if self.client_minor < super::query::constructor_api_minor(method, args) => {
                Err(error(-32601))
            }
            method if super::query::is_projection_method(method) && self.client_minor < 20 => {
                Err(error(-32601))
            }
            method if super::query::is_method(method) && self.client_minor >= 13 => {
                self.query(method, args)
            }
            method if super::analyzer::is_method(method) && self.client_minor >= 12 => {
                self.analyzer(method, args, cancelled, connection_closed, events)
            }
            _ => Err(error(-32601)),
        }
    }

    fn spreadsheet_capabilities(&self, capabilities: &mut Value) {
        if self.client_minor >= 159 && self.property_editing {
            capabilities["spreadsheetCopyRange"] = json!(true);
        }
        if self.client_minor >= 158 && self.property_editing {
            capabilities["spreadsheetRenameLayout"] = json!(true);
        }
        if self.client_minor >= 157 && self.property_editing {
            capabilities["spreadsheetHistory"] = json!(true);
        }
        if self.client_minor >= 156 && self.property_editing {
            capabilities["spreadsheetPaintFormat"] = json!(true);
        }
        if self.client_minor >= 155 && self.property_editing {
            capabilities["spreadsheetReplaceText"] = json!(true);
        }
        if self.client_minor >= 154 {
            capabilities["spreadsheetDiagnostics"] = json!(true);
        }
        if self.client_minor >= 153 {
            capabilities["spreadsheetReferences"] = json!(true);
        }
        if self.client_minor >= 152 && self.property_editing {
            capabilities["spreadsheetDrawings"] = json!(true);
        }
        if self.client_minor >= 151 && self.property_editing {
            capabilities["spreadsheetRegions"] = json!(true);
        }
        if self.client_minor >= 150 && self.property_editing {
            capabilities["spreadsheetGeometry"] = json!(true);
        }
        if self.client_minor >= 149 && self.property_editing {
            capabilities["spreadsheetStyles"] = json!(true);
        }
        if self.client_minor >= 148 && self.property_editing {
            capabilities["spreadsheetInsert"] = json!(true);
        }
        if self.client_minor >= 147 && self.property_editing {
            capabilities["spreadsheetCreate"] = json!(true);
        }
        if self.client_minor >= 146 && self.property_editing {
            capabilities["spreadsheetFormat"] = json!(true);
        }
        if self.client_minor >= 145 {
            capabilities["spreadsheetPictures"] = json!(true);
        }
        if self.client_minor >= 144 {
            capabilities["spreadsheetLayout"] = json!(true);
        }
    }

    fn authoring_capabilities(&self, capabilities: &mut Value) {
        self.spreadsheet_capabilities(capabilities);
        if self.client_minor >= 130 {
            capabilities["formChoiceLinkAdd"] = json!(self.property_editing);
        }
        if self.client_minor >= 129 {
            capabilities["formChoiceLinkSource"] = json!(self.property_editing);
        }
        if self.client_minor >= 128 {
            capabilities["choiceLinkRows"] = json!(self.property_editing);
        }
        if self.client_minor >= 127 {
            capabilities["formUseAlways"] = json!(self.property_editing);
        }
        if self.client_minor >= 120 {
            capabilities["styleFontHeightOverride"] = json!(self.property_editing);
        }
        if self.client_minor >= 119 {
            capabilities["roleDirectRelations"] = json!(true);
        }
        if self.client_minor >= 118 {
            capabilities["roleRestrictionEditing"] = json!(self.property_editing);
        }
        if self.client_minor >= 117 {
            capabilities["roleRestrictionsRead"] = json!(true);
        }
        if self.client_minor >= 116 {
            capabilities["styleColorOverrides"] = json!(true);
        }
        if self.client_minor >= 115 {
            capabilities["styleColorOverride"] = json!(self.property_editing);
        }
        if self.client_minor >= super::REGISTER_FIELD_DISCOVERY_MINOR {
            capabilities["registerFieldDiscovery"] = json!(true);
        }
        if self.client_minor >= 131 {
            capabilities["definedDimensionCreation"] = json!(self.property_editing);
        }
        if self.client_minor >= 132 {
            capabilities["definedRegisterAttributeCreation"] = json!(self.property_editing);
        }
        if self.client_minor >= 48 {
            capabilities["definedStringCreation"] = json!(self.property_editing);
            capabilities["definedResourceCreation"] = json!(self.property_editing);
            capabilities["metadataCreation"] = json!({
                "schemaVersion":1,"enabled":self.property_editing,
                "preparedPlans":true,
            });
        }
        if self.client_minor >= 49 {
            capabilities["referenceListEditing"] = json!(self.property_editing);
            capabilities["typeListEditing"] = json!(self.property_editing);
            capabilities["metadataObjects"] =
                json!({"schemaVersion":1,"enabled":self.property_editing,"preparedPlans":true});
            capabilities["formAuthoring"] =
                json!({"schemaVersion":1,"enabled":self.property_editing,"preparedPlans":true});
            if self.client_minor >= 51 {
                capabilities["formAuthoring"]["interactive"] = json!(self.property_editing);
            }
            if self.client_minor >= 52 {
                capabilities["formAuthoring"]["listAppearance"] = json!(self.property_editing);
                capabilities["formAuthoring"]["history"] = json!(self.property_editing);
                if self.property_editing {
                    use eska_project_core::project::{
                        forms::ElementKind, metadata_form_edit::child_kinds,
                    };
                    capabilities["formAuthoring"]["layoutParents"] = Value::Object(
                        ElementKind::ALL
                            .iter()
                            .copied()
                            .map(|kind| (kind.xml_name().to_owned(), json!(child_kinds(kind))))
                            .collect(),
                    );
                }
            }
            if self.client_minor >= 53 {
                capabilities["formAuthoring"]["draft"] = json!(self.property_editing);
            }
            if self.client_minor >= 57 {
                capabilities["formAuthoring"]["renameAttribute"] = json!(self.property_editing);
            }
            if self.client_minor >= 58 {
                capabilities["formAuthoring"]["layout"] = json!(self.property_editing);
            }
        }
    }

    /// Negotiate API independently of the crate version and retain only the handshake state.
    fn initialize(&mut self, args: &Value) -> Result<Value, Value> {
        #[derive(Deserialize)]
        struct Version {
            major: u32,
            minor: u32,
        }
        #[derive(Deserialize)]
        struct Client {
            #[serde(rename = "name")]
            _name: String,
            #[serde(rename = "version")]
            _version: String,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Init {
            api_version: Version,
            #[serde(rename = "client")]
            _client: Client,
            locale: Option<String>,
            allow_property_edits: Option<bool>,
        }
        if self.initialized {
            return Err(domain("invalid_state", json!({"state":"initialized"})));
        }
        let input: Init = params::decode(args)?;
        if input
            .locale
            .as_deref()
            .is_some_and(|locale| !["ru-RU", "en-US"].contains(&locale))
        {
            return Err(error(-32602));
        }
        if input.api_version.major != 1 || input.api_version.minor > super::API_MINOR {
            return Err(domain(
                "unsupported_version",
                json!({"requested":args["apiVersion"],"supported":{"major":1,"minor":super::API_MINOR}}),
            ));
        }
        self.initialized = true;
        self.client_minor = input.api_version.minor;
        self.property_editing =
            input.api_version.minor >= 6 && input.allow_property_edits == Some(true);
        let mut result = json!({"apiVersion":{"major":1,"minor":super::API_MINOR},"server":{"name":self.identity.name(),"version":env!("CARGO_PKG_VERSION")},"capabilities":{"analyzerConfiguration":self.client_minor>=12,"propertyEditing":self.property_editing,"unsignedIntegerProperties":self.property_editing && self.client_minor >= 11,"linkedPropertyEdits":self.property_editing && self.client_minor >= 10,"metadataRename":self.property_editing && self.client_minor >= 9,"propertyPresentation":true,"picturePreview":true,"supportFiles":true,"supportPolicy":true,"selfUpdate":matches!(self.identity,Identity::Legacy),"designerXml":true,"readOnly":!self.property_editing,"diskCache":true,"search":true,"clientFileEvents":true,"batch":true,"multiContext":false,"supportedProjectTypes":["configuration","extension","processing","report"]},"limits":{"maxHeaderBytes":8192,"maxRequestBytes":1_048_576,"maxResponseBytes":67_108_864,"maxDepth":64,"maxBatchItems":16,"maxPendingRequests":128,"maxQueuedBytes":4_194_304}});
        if self.property_editing {
            super::resource_import::advertise(self.client_minor, &mut result["capabilities"]);
        }
        if self.client_minor >= 68 {
            result["capabilities"]["xdtoEditing"] = json!(self.property_editing);
        }
        if self.client_minor >= 24 {
            result["capabilities"]["sourceNavigation"] = json!(true);
        }
        if self.client_minor >= 54 {
            result["capabilities"]["standardAttributes"] = json!(true);
            result["capabilities"]["sourceLabels"] = json!(true);
        }
        result["capabilities"]["emptyModuleCollections"] = json!(true);
        self.authoring_capabilities(&mut result["capabilities"]);
        if self.client_minor >= 114 {
            result["capabilities"]["documentFormWizard"] = json!(self.property_editing);
        }
        if self.client_minor >= 25 {
            result["capabilities"]["supportObjects"] = json!(true);
        }
        if self.client_minor >= 13 {
            result["capabilities"]["queryEditing"] = super::query::capability();
        }
        if self.client_minor >= 14 {
            result["capabilities"]["queryRecovery"] = super::query::recovery_capability();
        }
        if self.client_minor >= 15 {
            result["capabilities"]["querySessions"] =
                super::query::session_capability(self.client_minor);
        }
        if self.client_minor >= 17 {
            result["capabilities"]["sourceProtection"] =
                super::query::source_capability(self.client_minor >= 18);
        }
        if self.client_minor >= 20 {
            result["capabilities"]["queryProjections"] = super::query::projection_capability();
        }
        if self.client_minor >= 33 {
            result["capabilities"]["formatting"] = super::formatting::capability(self.client_minor);
        }
        if self.client_minor >= 35 {
            result["capabilities"]["workspaceActivity"] =
                json!({"schemaVersion":1,"localPersistence":true});
        }
        if self.client_minor >= 36 {
            result["capabilities"]["formPreview"] = super::forms::capability(self.client_minor);
        }
        if self.client_minor >= 34 {
            result["capabilities"]["bslMultilineStrings"] = super::query::language_capability();
        }
        if self.client_minor >= 21 {
            result["capabilities"]["queryConstructor"] =
                super::query::constructor_capability(self.client_minor);
        }
        Ok(result)
    }

    /// Publish a session only after all selected projects have opened successfully.
    fn open(&mut self, args: &Value) -> Result<Value, Value> {
        #[derive(Deserialize)]
        #[serde(tag = "kind", rename_all = "lowercase")]
        enum Selection {
            Current,
            All,
            Named { names: Vec<String> },
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Open {
            start: params::Path,
            selection: Selection,
            disk_cache: Option<bool>,
        }
        if self.session.is_some() {
            return Err(domain("workspace_already_open", json!({"state":"open"})));
        }
        let input: Open = params::decode(args)?;
        let start = input.start.native()?;
        if !start.is_absolute() {
            return Err(error(-32602));
        }
        let (names, all) = match input.selection {
            Selection::Current => (Vec::new(), false),
            Selection::All => (Vec::new(), true),
            Selection::Named { names } => {
                if names.is_empty()
                    || names.iter().any(String::is_empty)
                    || names.iter().collect::<std::collections::HashSet<_>>().len() != names.len()
                {
                    return Err(domain(
                        "project_open_failed",
                        json!({"reason":"selection_invalid"}),
                    ));
                }
                (names, false)
            }
        };
        let (workspace, selections, activity) = if self.client_minor >= 35 {
            let (opened, activity) =
                super::activity::open(&start, &names, all, input.disk_cache.unwrap_or(true))?;
            (opened.workspace, opened.projects, activity)
        } else {
            let workspace = if input.disk_cache.unwrap_or(true) {
                MetadataWorkspace::open_cached(&start, &names, all)
            } else {
                MetadataWorkspace::open(&start, &names, all)
            }
            .map_err(|failure| errors::opening(&failure))?;
            let selections = workspace
                .projects()
                .iter()
                .map(|project| {
                    eska_project_core::project::metadata_workspace::ActivityProject::Active(
                        project.scope().clone(),
                    )
                })
                .collect();
            (workspace, selections, None)
        };
        self.serial = self
            .serial
            .checked_add(1)
            .ok_or_else(|| domain("generation_exhausted", json!({})))?;
        let projects = selections
            .into_iter()
            .enumerate()
            .map(|(index, project)| {
                use eska_project_core::project::metadata_workspace::ActivityProject;
                let (scope, inactive) = match project {
                    ActivityProject::Active(scope) => (scope, None),
                    ActivityProject::Inactive(project) => (project.scope().clone(), Some(project)),
                };
                ProjectState {
                    id: format!("p{index}"),
                    scope,
                    inactive,
                    event: 0,
                    file: 0,
                    refresh: false,
                    reopen: false,
                    last_progress: None,
                }
            })
            .collect();
        self.session = Some(Session {
            id: format!("s{}", self.serial),
            workspace,
            projects,
            activity,
            resource_import: super::resource_import::State::default(),
        });
        self.info()
    }

    fn close_workspace(&mut self) {
        self.analyzer_lease = None;
        self.queries.clear();
        self.forms.clear();
        self.session = None;
    }

    /// Validate session tokens before resolving any project-local identity.
    pub(super) fn check_session(&self, args: &Value) -> Result<(), Value> {
        let input: params::Session = params::decode(args)?;
        if self
            .session
            .as_ref()
            .is_none_or(|session| session.id != input.session_id)
        {
            return Err(domain(
                "unknown_session",
                json!({"sessionId":input.session_id}),
            ));
        }
        Ok(())
    }

    /// Report fresh counters and validated project paths without reading source files.
    pub(super) fn info(&self) -> Result<Value, Value> {
        let session = self.session.as_ref().ok_or_else(|| error(-32603))?;
        let projection = super::activity::projection(session.activity.as_ref())?;
        let projects = session
            .projects
            .iter()
            .map(|state| {
                let mut info = super::activity::project_info(session, state, projection.as_ref())?;
                if self.client_minor < 35
                    && let Some(object) = info.as_object_mut()
                {
                    object.remove("activity");
                    object.remove("displayName");
                }
                Ok(info)
            })
            .collect::<Result<Vec<_>, Value>>()?;
        let mut result = json!({"sessionId":session.id,"projects":projects});
        if let Some(activity) = &session.activity {
            result["activity"] = json!({"schemaVersion":1,"revision":activity.snapshot.revision,"hideDisabled":activity.snapshot.state.hide_disabled});
        }
        Ok(result)
    }

    /// Index at most one descriptor and rotate projects so no member monopolizes idle time.
    pub(super) fn index_step(&mut self, events: &mut Vec<Value>) -> bool {
        let Some(session) = &mut self.session else {
            return false;
        };
        for _ in 0..session.projects.len() {
            let index = self.round_robin % session.projects.len();
            self.round_robin = self.round_robin.wrapping_add(1);
            let state = &mut session.projects[index];
            if state.refresh || state.reopen {
                continue;
            }
            let Ok(project) = session.workspace.project_mut(&state.scope) else {
                continue;
            };
            if project.search_index_state() != IndexState::Building {
                continue;
            }
            let progress = project.index_search_step(1);
            Self::emit_progress(&session.id, state, progress, events);
            return true;
        }
        false
    }

    /// State changes are immediate; count-only updates are coalesced to ten per second.
    pub(super) fn progress_event(
        id: &str,
        state: &mut ProjectState,
        project: &eska_project_core::project::metadata_workspace::ProjectSession,
        events: &mut Vec<Value>,
    ) {
        Self::emit_progress(id, state, project.search_progress(), events);
    }

    fn emit_progress(
        id: &str,
        state: &mut ProjectState,
        progress: IndexProgress,
        events: &mut Vec<Value>,
    ) {
        let now = Instant::now();
        if let Some((previous, sent)) = &state.last_progress
            && !progress_due(previous, &progress, now.duration_since(*sent))
        {
            return;
        }
        events.push(json!({"jsonrpc":"2.0","method":"metadata/indexProgress","params":{"sessionId":id,"projectId":state.id,"generation":progress.generation.to_string(),"progress":dto::progress(&progress)}}));
        state.last_progress = Some((progress, now));
    }
}

/// Generation belongs to the envelope, not the coalesced progress fields.
fn progress_due(previous: &IndexProgress, current: &IndexProgress, elapsed: Duration) -> bool {
    previous.state != current.state
        || (elapsed >= Duration::from_millis(100)
            && (previous.indexed_objects != current.indexed_objects
                || previous.pending_descriptors != current.pending_descriptors
                || previous.failed_descriptors != current.failed_descriptors))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_coalesces_only_counts_and_emits_transitions_immediately() {
        let previous = IndexProgress {
            state: IndexState::Building,
            generation: 1,
            indexed_objects: 1,
            pending_descriptors: 2,
            failed_descriptors: 0,
        };
        let mut current = previous.clone();
        current.generation += 1;
        assert!(!progress_due(&previous, &current, Duration::from_secs(1)));
        current.failed_descriptors += 1;
        assert!(!progress_due(
            &previous,
            &current,
            Duration::from_millis(99)
        ));
        assert!(progress_due(
            &previous,
            &current,
            Duration::from_millis(100)
        ));
        for state in [
            IndexState::Cancelled,
            IndexState::Incomplete,
            IndexState::Ready,
        ] {
            current.state = state;
            assert!(progress_due(&previous, &current, Duration::ZERO));
        }
    }
}
