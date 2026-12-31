//! Manifest-backed metadata sessions with checked edits; no CLI, platform or watcher.

mod activity;
mod cache;
mod common_picture;
mod common_text_template;
mod creation;
mod editing;
mod editing_calculation_links;
mod editing_characteristic;
mod editing_choice_fields;
mod editing_dimensions;
mod editing_history;
mod editing_linked;
mod editing_references;
mod editing_values;
mod form_authoring;
mod form_references;
mod forms;
mod list_members;
mod object_structure;
mod property_reference;
mod query;
mod query_catalog;
mod refresh;
mod renaming;
pub mod search;
mod session;
mod source_navigation;
mod source_protection;
mod source_view;
mod standard_attributes;
mod support;
mod ws_reference;
mod xdto;
mod xml_context;
pub use super::metadata_disk_cache::DiskCacheStats;
pub use super::metadata_rename::transaction::RecoveryStatus as RenameRecovery;
pub use activity::{
    ActivityProject, ActivityWorkspace, PreparedResume, ResumeFailure, SuspendedProject,
};
pub use cache::{CacheLimits, CacheStats};
pub use common_picture::{CommonPictureEdit, CommonPictureState, CommonPng, MAX_COMMON_PNG_BYTES};
pub use common_text_template::{
    CommonBinaryTemplateEdit, CommonBinaryTemplateState, CommonHtmlTemplateState,
    CommonTextTemplateEdit, CommonTextTemplateState, CopiedCell, CopyRangeReceipt,
    CopyRangeRequest, DirectRelations, DrawingBookRequest, GeometryRequest, HtmlPageAddEdit,
    HtmlPageAddState, InsertedCellAddress, InspectionRange, InspectionView, LayoutRenameKind,
    LayoutRenameReceipt, LayoutRenameRequest, MAX_COMMON_SPREADSHEET_BYTES,
    MAX_COMMON_TEMPLATE_BINARY_BYTES, MAX_COMMON_TEMPLATE_TEXT_BYTES, NewCellContent,
    NewSpreadsheetCell, PaintFormatReceipt, PaintFormatRequest, PaintedCell, RegionsRequest,
    RenameLocation, RenamedOccurrence, ReplaceRange, ReplaceTextReceipt, ReplaceTextRequest,
    ReplacedCell, RestrictionConditionChange, RestrictionConditionEdit, RoleChange,
    RoleRightDependencyDetails, RoleRights, RoleRightsDiscovery, RoleRightsDiscoveryError,
    SpreadsheetCellAddress, SpreadsheetCellChange, SpreadsheetCellCursor, SpreadsheetCellEdit,
    SpreadsheetCellPage, SpreadsheetCellState, SpreadsheetChangeKind, SpreadsheetColumnSetChange,
    SpreadsheetComparison, SpreadsheetComparisonPage, SpreadsheetComparisonQuery,
    SpreadsheetComparisonView, SpreadsheetCopyRangeEdit, SpreadsheetDrawingChange,
    SpreadsheetDrawingEdit, SpreadsheetFormatEdit, SpreadsheetFormatPatch, SpreadsheetGeometryEdit,
    SpreadsheetHistory, SpreadsheetHistoryEdit, SpreadsheetInsertEdit, SpreadsheetInspection,
    SpreadsheetInspectionQuery, SpreadsheetLayout, SpreadsheetPaintFormatEdit, SpreadsheetPictures,
    SpreadsheetRegionsEdit, SpreadsheetRenameLayoutEdit, SpreadsheetReplaceTextEdit,
    SpreadsheetRowChange, SpreadsheetStyleBookEdit, StyleBookRequest, StyleColorEdit,
    StyleColorOverride, StyleOverrideKind, StyleOverrideRow, TemplateBinary, TemplateFinalEol,
    TemplateLineEndings, TemplateText, captured_spreadsheet_pictures, compare_spreadsheets,
    role_rights_request_schemas, spreadsheet_authoring_schema, spreadsheet_edit_schema,
    spreadsheet_full_schema, spreadsheet_read_schema, spreadsheet_static_schema,
    visual_compare_spreadsheets,
};
pub use editing::{
    EditingSnapshot, PropertyEditError, PropertyFailure, PropertyTypeChoice,
    property_requires_context,
};
pub use editing_history::{HistoryOperation, PropertyReplay};
pub use editing_linked::PropertyEditPlan;
pub use editing_references::PropertyReferenceChoice;
pub use editing_values::PropertyValueChoice;
pub use form_references::{FormReference, FormSelectors};
pub use forms::FormPreviewError;
pub use list_members::{
    CharacteristicField, ChoiceValueLocation, ConfigurationSelector, EventSourceMember,
    FieldLinkList, FieldLinkMember, FieldPropertyMember, FieldTypeSelections, ListMember,
    MemberIssue, ModuleMethodMember, OwnFieldList, OwnFieldMember, SavedSelector,
    StandardFieldLink, StandardFieldMember, accounting_flag_properties,
    configuration_scalar_properties, direct_reference_type_profile, is_characteristic_field,
    is_choice_array_candidate, is_choice_array_value_candidate, is_choice_value_candidate,
    is_direct_reference_type_candidate, is_empty_fill_candidate, is_empty_fill_reference,
    is_enum_fill_candidate, is_predefined_fill_candidate, is_root_type_members_candidate,
    is_standard_empty_candidate, root_scalar_properties, root_scalar_target,
    root_type_members_profile, standard_empty_profile, standard_link_list,
    supports_characteristic_fields, supports_command_group, supports_field_links,
    supports_picture_reference,
};
pub use object_structure::{BlankSpreadsheetSpec, HtmlCreationLanguage};
pub use query::{
    QueryApplyPlan, QueryDocument, QueryDocumentError, QueryDocumentKind, QueryEditorState,
    QueryOwnerFormat, QueryOwnerRestrictions, QueryProjection, QueryProjectionTarget,
    QueryRevision, QuerySession, QuerySessionError, QuerySessionRestore,
};
pub use refresh::RefreshReport;
pub use renaming::{PredefinedMovePlan, PredefinedMoveTarget, RenameError};
pub use source_navigation::SourceNavigation;
pub use source_protection::SourceRestrictionInfo;
pub use source_view::{
    MAX_SOURCE_SNAPSHOT_BYTES, NativeSourceSnapshot, SourceAccessRequest, SourceFileState,
    SourceProtection, SourceSnapshot, SourceSnapshotError, SourceSnapshotOrigin,
};
pub use support::{FileReason, FileSupport, ObjectSupport, ObjectSupportSnapshot, SupportSnapshot};
pub use ws_reference::{
    MAX_WSDL_BYTES, WsContract, WsPort, WsReference, WsReferenceError, WsReplacement,
};
pub use xdto::{XdtoElementEdit, XdtoProperty, XdtoType, XdtoTypeOperation, XdtoTypes};
pub use xml_context::XmlContext;
pub(crate) use xml_context::XmlVersion;

use std::path::Path;

use super::{
    configurator::TreeError,
    designer_source::{SourceError, open_projects},
    metadata_model::{NodeId, ObjectId, ProjectScope},
    metadata_parser::LoadError,
};

pub use query_catalog::{
    QueryCatalogPage, QueryCatalogRequest, QueryFieldChoice, QueryTableChoice,
};
pub use session::{ObjectSummary, ProjectSession};

/// One discovery context; identical object IDs in different members remain isolated.
#[derive(Debug)]
pub struct MetadataWorkspace {
    projects: Vec<ProjectSession>,
}

/// Failures preserve machine-readable categories and the underlying source/parse context.
#[derive(Debug)]
pub enum WorkspaceError {
    Source(SourceError),
    Load(LoadError),
    Tree(TreeError),
    UnknownProject(ProjectScope),
    UnknownNode(NodeId),
    UnknownObject(ObjectId),
    MissingSource(NodeId),
    BrokenAncestry(NodeId),
    InvalidChangedPath(std::path::PathBuf),
    StaleGeneration { expected: u64, actual: u64 },
    SourceChanged(std::path::PathBuf),
    GenerationExhausted,
}

impl MetadataWorkspace {
    /// Read one form property catalog from a single fresh, revalidated project session.
    /// Returns `None` when read-only selection does not resolve to exactly one project.
    ///
    /// # Errors
    /// Returns discovery, selection, ownership, source or form inspection errors.
    pub fn form_properties(
        start: &Path,
        names: &[String],
        form: &ObjectId,
        selector: &super::metadata_form_edit::FormPropertiesSelector,
    ) -> Result<
        Option<(super::metadata_form_edit::FormPropertiesSchema, XmlContext)>,
        super::metadata_form_edit::FormEditError,
    > {
        let Some(mut session) = Self::open_form_read_session(start, names)? else {
            return Ok(None);
        };
        session
            .form_properties_with_context(form, selector)
            .map(Some)
    }

    /// Read type choices for one exact declared top-level catalog or document.
    /// Returns `None` when selection does not resolve to exactly one project.
    ///
    /// # Errors
    /// Returns discovery, selection, form validation or unknown/unsupported owner errors.
    pub fn form_types(
        start: &Path,
        names: &[String],
        form: &ObjectId,
        type_owner_id: &ObjectId,
    ) -> Result<
        Option<(super::metadata_form_edit::FormTypesSchema, XmlContext)>,
        super::metadata_form_edit::FormEditError,
    > {
        let Some(mut session) = Self::open_form_read_session(start, names)? else {
            return Ok(None);
        };
        session
            .form_types_with_context(form, type_owner_id)
            .map(Some)
    }

    fn open_form_read_session(
        start: &Path,
        names: &[String],
    ) -> Result<Option<ProjectSession>, super::metadata_form_edit::FormEditError> {
        let Some((source, parsed, input)) =
            super::designer_source::open_form_properties_project(start, names)
                .map_err(WorkspaceError::Source)?
        else {
            return Ok(None);
        };
        ProjectSession::open_with_root(source, parsed, input)
            .map(Some)
            .map_err(Into::into)
    }

    /// Discover selected manifest-backed projects and read only their root structure.
    ///
    /// # Errors
    /// Returns discovery, selection, source, root parsing or projection failures.
    pub fn open(
        start: &Path,
        names: &[String],
        entire_workspace: bool,
    ) -> Result<Self, WorkspaceError> {
        let projects = open_projects(start, names, entire_workspace)
            .map_err(WorkspaceError::Source)?
            .into_iter()
            .map(ProjectSession::open)
            .collect::<Result<_, _>>()?;
        Ok(Self { projects })
    }

    /// Open with a disposable project-local disk cache; XML/BSL and manifests stay unchanged.
    ///
    /// # Errors
    /// Returns the same source/discovery errors as `open`; cache errors fall back to XML.
    pub fn open_cached(
        start: &Path,
        names: &[String],
        entire_workspace: bool,
    ) -> Result<Self, WorkspaceError> {
        let projects =
            super::designer_source::open_projects_cached(start, names, entire_workspace, true)
                .map_err(WorkspaceError::Source)?
                .into_iter()
                .map(ProjectSession::open)
                .collect::<Result<_, _>>()?;
        Ok(Self { projects })
    }

    /// Inspect the selected sessions in discovery order.
    #[must_use]
    pub fn projects(&self) -> &[ProjectSession] {
        &self.projects
    }

    /// Locate a selected project without performing IO.
    ///
    /// # Errors
    /// Returns an unknown scope, never another project's matching object ID.
    pub fn project(&self, scope: &ProjectScope) -> Result<&ProjectSession, WorkspaceError> {
        self.projects
            .iter()
            .find(|project| project.scope() == scope)
            .ok_or_else(|| WorkspaceError::UnknownProject(scope.clone()))
    }

    /// Borrow one session for lazy branch expansion.
    ///
    /// # Errors
    /// Returns an unknown scope.
    pub fn project_mut(
        &mut self,
        scope: &ProjectScope,
    ) -> Result<&mut ProjectSession, WorkspaceError> {
        self.projects
            .iter_mut()
            .find(|project| project.scope() == scope)
            .ok_or_else(|| WorkspaceError::UnknownProject(scope.clone()))
    }

    /// Release all session data; ordinary drop has the same effect and writes nothing.
    pub fn close(self) {}
}
