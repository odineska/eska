//! Constructor ownership and text transformations live in ESKA; a native adapter displays only these DTOs.

mod presentation;
mod text_view;
use eska_project_core::project::metadata_edit::snapshot;
use presentation::model;

use std::path::PathBuf;

use eska_project_core::project::query::constructor::{Action, ClauseKind, MAX_ITEM_SET_ITEMS};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{State, dto, failure, params::Key, recovery, session_error, sessions};
use crate::ide::{envelope::error, params};

const MAX_EXPRESSION: usize = 16_384;
const MAX_MODEL_BYTES: usize = 32 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Id {
    query_session_id: String,
    constructor_id: String,
}

/// Older negotiated clients cannot acquire an exclusive draft lock they do not understand.
pub(super) fn is_method(method: &str) -> bool {
    matches!(
        method,
        "query/sessionComments"
            | "query/constructorOpen"
            | "query/constructorPlan"
            | "query/constructorModel"
            | "query/constructorAction"
            | "query/constructorPreview"
            | "query/constructorText"
            | "query/constructorLocate"
            | "query/constructorFinish"
            | "query/constructorCancel"
            | "query/constructorCatalog"
    )
}

/// Read-only inspection and explicit release remain available after a metadata generation changes.
pub(super) fn is_cleanup(method: &str) -> bool {
    matches!(
        method,
        "query/constructorText"
            | "query/constructorLocate"
            | "query/constructorModel"
            | "query/constructorPlan"
            | "query/constructorCancel"
            | "query/sessionComments"
    )
}

/// Visual editing is explicit, lossless, bounded and fenced at the same canonical draft used by XML/BSL sessions.
pub(super) fn capability(minor: u32) -> Value {
    let mut result = json!({"schemaVersion":1,"writesOwner":false,"writesDraft":true,"explicitFinish":true,"exclusiveDraft":true,
        "maxTokens":65536,"maxStatements":256,"maxStatementClauses":128,"maxStatementSeparators":2048,"lossless":true,"nativeDraftPlan":true,"sourceCommentPositions":true,"maxExpressionBytes":MAX_EXPRESSION,"maxModelBytes":MAX_MODEL_BYTES,"sharedQueryBudget":true,
        "clauses":["fields","sources","joins","conditions","group","order"]});
    if minor >= 22 {
        result["visualExpressions"] = json!(true);
        result["metadataCatalog"] = json!(true);
    }
    if minor >= 23 {
        result["virtualTables"] = json!(true);
        result["nestedQueries"] = json!(true);
        result["unions"] = json!(true);
        result["maxScopes"] = json!(256);
        result["maxNesting"] = json!(32);
        result["totals"] = json!(true);
        result["clauses"] = json!(ClauseKind::all(true));
    }
    if minor >= 26 {
        result["packages"] = json!(true);
        result["temporaryTables"] = json!(true);
        let mut clauses = ClauseKind::all(true).to_vec();
        clauses.extend([ClauseKind::Into, ClauseKind::Destroy, ClauseKind::Index]);
        if minor >= 27 {
            clauses.push(ClauseKind::Having);
            result["having"] = json!(true);
        }
        result["clauses"] = json!(clauses);
    }
    if minor >= 30 {
        result["totalSections"] = json!(true);
        result["maxTotalSections"] = json!(1);
    } else if minor >= 28 {
        // Keep the negotiated legacy DTO; native grammar guards apply to every client.
        result["multipleTotals"] = json!(true);
        result["maxTotalSections"] = json!(32);
    }
    if minor >= 29 {
        result["dcs"] = json!(true);
        result["maxDcsValues"] = json!(128);
    }
    if minor >= 31 {
        result["bulkItems"] = json!(true);
        result["maxBulkItems"] = json!(MAX_ITEM_SET_ITEMS);
        result["addSourceFields"] = json!(true);
    }
    if minor >= 32 {
        result["predicates"] = json!(true);
        result["unionMatrix"] = json!(true);
        result["actionPreview"] = json!(true);
        result["packageTree"] = json!(true);
        result["copyStatement"] = json!(true);
        result["modifiers"] = json!(true);
        result["maxTop"] = json!(u32::MAX);
        result["maxLockSources"] = json!(64);
        result["linkedText"] = json!(true);
        result["textBuffer"] = json!(true);
        result["maxTextBytes"] = json!(8_388_608);
        result["textValidation"] = json!("structural");
    }
    if minor >= 161 {
        result["parameterNavigation"] = json!(true);
    }
    if minor >= 160 {
        result["fieldSynonyms"] = json!(true);
    }
    result
}

impl State {
    /// Choices are bound to this exact constructor, application and metadata generation; inspection never changes a checkpoint.
    pub(super) fn constructor_catalog(
        &self,
        project: &eska_project_core::project::metadata_workspace::ProjectSession,
        key: &Key,
        args: &Value,
    ) -> Result<Value, Value> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Input {
            query_session_id: String,
            constructor_id: String,
            constructor_revision: String,
            query: eska_project_core::project::metadata_workspace::QueryCatalogRequest,
        }
        let input: Input = params::decode(args)?;
        let entry = self
            .sessions
            .get(&input.query_session_id)
            .filter(|entry| entry.key.same_owner(key))
            .ok_or_else(|| failure("unknown_query_session"))?;
        let constructor = entry
            .core
            .constructor(params::counter(&input.constructor_id)?)
            .map_err(session_error)?;
        if constructor.revision() != params::counter(&input.constructor_revision)? {
            return Err(failure("stale_draft"));
        }
        let catalog = project
            .query_constructor_catalog(constructor, entry.core.application(), &input.query)
            .map_err(session_error)?;
        if catalog.context_fingerprint != entry.core.context_fingerprint() {
            return Err(failure("context_changed"));
        }
        let mut output = sessions::header(&input.query_session_id, entry)?;
        output["catalog"] = json!(catalog);
        Ok(output)
    }

    /// Stage every visual transition on a cheap immutable-text clone; failed quota or disk CAS never advances live state.
    pub(super) fn constructor_request(
        &mut self,
        key: &Key,
        method: &str,
        args: &Value,
        recovery: &mut recovery::State,
        forbidden: &[PathBuf],
        minor: u32,
    ) -> Result<Value, Value> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct SessionId {
            query_session_id: String,
        }
        let hydrated = self.constructor_text_args(key, method, args)?;
        let args = hydrated.as_ref().unwrap_or(args);
        let input: SessionId = params::decode(args)?;
        let entry = self
            .sessions
            .get(&input.query_session_id)
            .filter(|entry| entry.key.same_owner(key))
            .ok_or_else(|| failure("unknown_query_session"))?;
        if !is_cleanup(method) {
            recovery.checked_record(
                &entry.store_id,
                entry.stored.record.id(),
                Some(&entry.stored.revision),
                true,
            )?;
        }
        if let Some(output) = Self::constructor_text_read(entry, method, args)? {
            return Ok(output);
        }
        if method == "query/constructorPreview" {
            return self.constructor_preview(entry, args, minor);
        }
        if method == "query/sessionComments" {
            return source_comments(&entry.core, args);
        }
        if method == "query/constructorPlan" {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Plan {
                query_session_id: String,
                constructor_id: String,
                constructor_revision: String,
                native_snapshot: String,
            }
            let input: Plan = params::decode(args)?;
            let plan = entry
                .core
                .plan_constructor(
                    params::counter(&input.constructor_id)?,
                    params::counter(&input.constructor_revision)?,
                    &input.native_snapshot,
                )
                .map_err(session_error)?;
            let mut output = sessions::header(&input.query_session_id, entry)?;
            output["draftPlan"] = dto::text_plan(&plan);
            return Ok(output);
        }
        if method == "query/constructorModel" {
            return read_model(entry, args, minor);
        }
        let mut core = entry.core.clone();
        let (id, plan, released) = transition(&mut core, method, args, minor)?;
        self.admit_change(entry.core.retained_bytes(), core.retained_bytes())?;
        let view = id
            .as_deref()
            .map(|id| bound_model(&core, id, minor))
            .transpose()?;
        let stored = if method == "query/constructorFinish" {
            let project_key = entry.stored.record.metadata()["projectKey"]
                .as_str()
                .ok_or_else(|| failure("recovery_invalid"))?;
            recovery.publish(
                &entry.store_id,
                sessions::record(&core, entry.stored.record.id(), project_key)?,
                Some(&entry.stored.revision),
                forbidden,
            )?
        } else {
            entry.stored.clone()
        };
        let entry = self
            .sessions
            .get_mut(&input.query_session_id)
            .ok_or_else(|| failure("unknown_query_session"))?;
        entry.core = core;
        entry.stored = stored;
        let mut output = sessions::header(&input.query_session_id, entry)?;
        output["constructor"] = view.unwrap_or(Value::Null);
        if let Some(plan) = plan {
            output["draftPlan"] = dto::text_plan(&plan);
        }
        if let Some(released) = released {
            output["released"] = json!(released);
        }
        Ok(output)
    }

    /// Preview uses the same permissions, resource admission and action code, then discards the staged session.
    fn constructor_preview(
        &self,
        entry: &sessions::Entry,
        args: &Value,
        minor: u32,
    ) -> Result<Value, Value> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Preview {
            query_session_id: String,
            constructor_id: String,
            constructor_revision: String,
        }
        let input: Preview = params::decode(args)?;
        let mut staged = entry.core.clone();
        transition(&mut staged, "query/constructorAction", args, minor)?;
        self.admit_change(entry.core.retained_bytes(), staged.retained_bytes())?;
        let mut output = sessions::header(&input.query_session_id, entry)?;
        output["preview"] = bound_model(&staged, &input.constructor_id, minor)?;
        output["baseRevision"] = json!(input.constructor_revision);
        Ok(output)
    }

    /// Generic checkpoint removal cannot destroy a draft that a visual constructor currently owns.
    pub(super) fn constructor_record_guard(&self, id: &str) -> Result<(), Value> {
        if self
            .sessions
            .values()
            .any(|entry| entry.stored.record.id() == id && entry.core.constructor_active())
        {
            Err(failure("constructor_busy"))
        } else {
            Ok(())
        }
    }
}

type Transition = (
    Option<String>,
    Option<eska_project_core::project::metadata_edit::EditPlan>,
    Option<bool>,
);

/// Return the same source header and bounded model without entering the mutation pipeline.
fn read_model(entry: &sessions::Entry, args: &Value, minor: u32) -> Result<Value, Value> {
    let input: Id = params::decode(args)?;
    let mut output = sessions::header(&input.query_session_id, entry)?;
    output["constructor"] = bound_model(&entry.core, &input.constructor_id, minor)?;
    Ok(output)
}

/// Resolve an owned constructor before producing any transport model.
fn bound_model(
    core: &eska_project_core::project::metadata_workspace::QuerySession,
    id: &str,
    minor: u32,
) -> Result<Value, Value> {
    model(
        core.constructor(params::counter(id)?)
            .map_err(session_error)?,
        id,
        core.constructor_writable(),
        minor,
    )
}

/// Tokens identify only this source session; native snapshot guards protect the final canonical-draft handoff.
fn transition(
    core: &mut eska_project_core::project::metadata_workspace::QuerySession,
    method: &str,
    args: &Value,
    minor: u32,
) -> Result<Transition, Value> {
    #[derive(Deserialize)]
    struct Revision {
        revision: String,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Operation {
        constructor_revision: String,
        action: Action,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Finish {
        constructor_revision: String,
        native_snapshot: String,
        result_snapshot: Option<String>,
    }
    if method == "query/constructorOpen" {
        let input: Revision = params::decode(args)?;
        let id = core
            .open_constructor(params::counter(&input.revision)?)
            .map_err(session_error)?;
        return Ok((Some(id.to_string()), None, None));
    }
    let input: Id = params::decode(args)?;
    let id = params::counter(&input.constructor_id)?;
    match method {
        "query/constructorAction" => {
            let input: Operation = params::decode(args)?;
            check_compatibility(core, id, &input.action, minor)?;
            let text = match &input.action {
                Action::Append { text, .. }
                | Action::Replace { text, .. }
                | Action::AppendTotal { text, .. } => Some(text),
                _ => None,
            };
            if text.is_some_and(|text| text.len() > MAX_EXPRESSION) {
                return Err(failure("constructor_limit"));
            }
            core.constructor_action(
                id,
                params::counter(&input.constructor_revision)?,
                &input.action,
            )
            .map_err(session_error)?;
            Ok((Some(id.to_string()), None, None))
        }
        "query/constructorFinish" => {
            let input: Finish = params::decode(args)?;
            if input.result_snapshot.as_ref().is_some_and(|snapshot| {
                core.constructor(id)
                    .is_ok_and(|value| *snapshot != value.snapshot())
            }) {
                return Err(failure("stale_draft"));
            }
            let plan = core
                .finish_constructor(
                    id,
                    params::counter(&input.constructor_revision)?,
                    &input.native_snapshot,
                    true,
                )
                .map_err(session_error)?;
            Ok((None, plan, None))
        }
        "query/constructorCancel" => {
            let released = core.constructor_active();
            if released {
                core.cancel_constructor(id).map_err(session_error)?;
            }
            Ok((None, None, Some(released)))
        }
        _ => Err(error(-32601)),
    }
}

/// Older clients cannot mutate a statement whose required vocabulary is absent from their negotiated model.
fn check_compatibility(
    core: &eska_project_core::project::metadata_workspace::QuerySession,
    id: u64,
    action: &Action,
    minor: u32,
) -> Result<(), Value> {
    let model = core.constructor(id).map_err(session_error)?.model();
    let statement = action.statement();
    if (minor < 32
        && (matches!(
            action,
            Action::SetText { .. }
                | Action::SetModifiers { .. }
                | Action::CopyStatement { .. }
                | Action::AlignUnion { .. }
                | Action::SetJoinKind { .. }
                | Action::SetPredicate { .. }
                | Action::MovePredicate { .. }
        ) || (core
            .constructor(id)
            .map_err(session_error)?
            .requires_predicates(statement)
            || core
                .constructor(id)
                .map_err(session_error)?
                .requires_modifiers(statement))))
        || (minor < 31
            && matches!(
                action,
                Action::EditItems { .. } | Action::AddSourceFields { .. }
            ))
        || (minor < 23 && model.requires_scopes(statement))
        || (minor < 26 && model.requires_packages(statement))
        || (minor < 27 && model.requires_having(statement))
        || (minor < 28 && model.requires_multiple_totals(statement))
    {
        return Err(failure("constructor_unsupported"));
    }
    Ok(())
}

/// Native UTF-16 destinations become core byte anchors, so another IDE need not implement query/source coordinate rules.
fn source_comments(
    core: &eska_project_core::project::metadata_workspace::QuerySession,
    args: &Value,
) -> Result<Value, Value> {
    #[derive(Deserialize)]
    struct Comments {
        revision: String,
        positions: Vec<super::params::Point>,
    }
    let input: Comments = params::decode(args)?;
    if input.positions.len() > 64 {
        return Err(error(-32602));
    }
    let (source, needs_decision) = core
        .source_comment_state(params::counter(&input.revision)?)
        .map_err(session_error)?;
    let comments: Vec<_> = source.comments.iter().enumerate().map(|(index, comment)| json!({"comment":index,"text":comment.text,
        "originalQueryOffset":comment.query_offset,"originalQueryPosition":dto::point(&source.text,comment.query_offset)})).collect();
    let line_starts_only = matches!(
        core.identity(),
        eska_project_core::project::query::QueryIdentity::BslLiteral(_)
    );
    let positions: Vec<_> = input
        .positions
        .into_iter()
        .map(|point| {
            let offset =
                eska_project_core::project::query::position_byte(core.draft(), point.core())
                    .filter(|offset| {
                        !line_starts_only
                            || (*offset > 0 && core.draft()[..*offset].ends_with('\n'))
                    });
            json!({"position":{"line":point.line,"character":point.character},"queryOffset":offset})
        })
        .collect();
    Ok(
        json!({"revision":core.revision().to_string(),"snapshot":snapshot(core.draft()),"needsDecision":needs_decision,
        "lineStartsOnly":line_starts_only,
        "comments":comments,"positions":positions}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Older clients retain their exact capability vocabulary, while item sets require an explicit bound.
    #[test]
    fn bulk_capabilities_require_minor_31() {
        let old = capability(30);
        assert!(old.get("bulkItems").is_none());
        assert!(old.get("addSourceFields").is_none());
        let current = capability(31);
        assert_eq!(current["bulkItems"], true);
        assert_eq!(current["addSourceFields"], true);
        assert_eq!(current["maxBulkItems"], MAX_ITEM_SET_ITEMS);
    }
}
