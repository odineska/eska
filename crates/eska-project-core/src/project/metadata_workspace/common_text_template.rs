//! Byte-preserving replacement of declared Designer template payloads.

mod html_page_add;
pub use html_page_add::{HtmlPageAddEdit, HtmlPageAddState};
mod role_rights;
pub use role_rights::{
    DirectRelations, RestrictionConditionChange, RestrictionConditionEdit, RoleChange,
    RoleRightDependencyDetails, RoleRights, RoleRightsDiscovery, RoleRightsDiscoveryError,
    role_rights_request_schemas,
};
mod style_color;
pub use style_color::{StyleColorEdit, StyleColorOverride, StyleOverrideKind, StyleOverrideRow};
mod spreadsheet_cell;
pub(super) use spreadsheet_cell::SavedSpreadsheetEdit;
pub use spreadsheet_cell::{
    CopiedCell, CopyRangeReceipt, CopyRangeRequest, DrawingBookRequest, GeometryRequest,
    InsertedCellAddress, InspectionRange, InspectionView, LayoutRenameKind, LayoutRenameReceipt,
    LayoutRenameRequest, NewCellContent, NewSpreadsheetCell, PaintFormatReceipt,
    PaintFormatRequest, PaintedCell, RegionsRequest, RenameLocation, RenamedOccurrence,
    ReplaceRange, ReplaceTextReceipt, ReplaceTextRequest, ReplacedCell, SpreadsheetCellAddress,
    SpreadsheetCellChange, SpreadsheetCellCursor, SpreadsheetCellEdit, SpreadsheetCellPage,
    SpreadsheetCellState, SpreadsheetChangeKind, SpreadsheetColumnSetChange, SpreadsheetComparison,
    SpreadsheetComparisonPage, SpreadsheetComparisonQuery, SpreadsheetComparisonView,
    SpreadsheetCopyRangeEdit, SpreadsheetDrawingChange, SpreadsheetDrawingEdit,
    SpreadsheetFormatEdit, SpreadsheetFormatPatch, SpreadsheetGeometryEdit, SpreadsheetHistory,
    SpreadsheetHistoryEdit, SpreadsheetInsertEdit, SpreadsheetInspection,
    SpreadsheetInspectionQuery, SpreadsheetLayout, SpreadsheetPaintFormatEdit, SpreadsheetPictures,
    SpreadsheetRegionsEdit, SpreadsheetRenameLayoutEdit, SpreadsheetReplaceTextEdit,
    SpreadsheetRowChange, SpreadsheetStyleBookEdit, StyleBookRequest,
    captured_spreadsheet_pictures, compare_spreadsheets, spreadsheet_authoring_schema,
    spreadsheet_edit_schema, spreadsheet_full_schema, spreadsheet_read_schema,
    spreadsheet_static_schema, visual_compare_spreadsheets,
};

use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

use serde::Serialize;

use super::{ProjectSession, WorkspaceError};
use crate::project::{
    ProjectType,
    metadata_edit::{EditError, snapshot_bytes},
    metadata_model::{MetadataKind, ObjectId},
    metadata_objects::{
        ObjectError, invalid,
        inventory::{InputChecks, Inputs},
        xml::{self, MD},
    },
    metadata_rename::{inventory::Inventory, transaction::Guard},
    metadata_write::FileChange,
    source_lock::SourceLease,
};

pub const MAX_COMMON_TEMPLATE_TEXT_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_COMMON_SPREADSHEET_BYTES: usize = 8 * 1024 * 1024;
pub(super) const BINARY_PAYLOAD: &str = "Ext/Template.bin";
pub const MAX_COMMON_TEMPLATE_BINARY_BYTES: usize = 4 * 1024 * 1024;
pub(super) const PAYLOAD: &str = "Ext/Template.txt";
pub(super) const HTML_MANIFEST: &str = "Ext/Template.xml";
pub(super) const XML_PAYLOAD: &str = "Ext/Template.xml";
const MAX_HTML_PAGES: usize = 32;
const HTML_PAGES: &str = "Ext/Template";
pub(super) const EXTRNPROPS: &str = "http://v8.1c.ru/8.3/xcf/extrnprops";

#[derive(Clone, Copy)]
enum Target<'a> {
    Text,
    DocumentText,
    ReportText,
    DataProcessorText,
    Binary,
    DocumentBinary,
    DataProcessorBinary,
    ReportBinary,
    Spreadsheet,
    DocumentSpreadsheet,
    ReportSpreadsheet,
    DataProcessorSpreadsheet,
    ExternalSpreadsheet,
    ExternalText,
    ExternalBinary,
    Html(&'a str),
    DataProcessorHtml(&'a str),
    ExternalHtml(&'a str),
}

impl Target<'_> {
    const fn kind(self) -> &'static str {
        match self {
            Self::Spreadsheet
            | Self::DocumentSpreadsheet
            | Self::ReportSpreadsheet
            | Self::DataProcessorSpreadsheet
            | Self::ExternalSpreadsheet => "SpreadsheetDocument",
            Self::Text
            | Self::ReportText
            | Self::DocumentText
            | Self::DataProcessorText
            | Self::ExternalText => "TextDocument",
            Self::Binary
            | Self::DocumentBinary
            | Self::ReportBinary
            | Self::DataProcessorBinary
            | Self::ExternalBinary => "BinaryData",
            Self::Html(_) | Self::DataProcessorHtml(_) | Self::ExternalHtml(_) => "HTMLDocument",
        }
    }

    const fn single_payload(self) -> Option<&'static str> {
        match self {
            Self::Text
            | Self::ReportText
            | Self::DocumentText
            | Self::DataProcessorText
            | Self::ExternalText => Some(PAYLOAD),
            Self::Binary
            | Self::DocumentBinary
            | Self::ReportBinary
            | Self::DataProcessorBinary
            | Self::ExternalBinary => Some(BINARY_PAYLOAD),
            Self::Spreadsheet
            | Self::DocumentSpreadsheet
            | Self::ReportSpreadsheet
            | Self::DataProcessorSpreadsheet
            | Self::ExternalSpreadsheet => Some(XML_PAYLOAD),
            Self::Html(_) | Self::DataProcessorHtml(_) | Self::ExternalHtml(_) => None,
        }
    }

    const fn key(self) -> &'static str {
        match self {
            Self::Spreadsheet => "common-spreadsheet-template",
            Self::DocumentSpreadsheet => "document-spreadsheet-template",
            Self::ReportSpreadsheet => "report-spreadsheet-template",
            Self::DataProcessorSpreadsheet => "data-processor-spreadsheet-template",
            Self::ExternalSpreadsheet => "external-spreadsheet-template",
            Self::Text => "common-text-template",
            Self::DocumentText => "document-text-template",
            Self::ReportText => "report-text-template",
            Self::DataProcessorText => "data-processor-text-template",
            Self::ExternalText => "external-text-template",
            Self::Binary => "common-binary-template",
            Self::DocumentBinary => "document-binary-template",
            Self::DataProcessorBinary => "data-processor-binary-template",
            Self::ReportBinary => "report-binary-template",
            Self::ExternalBinary => "external-binary-template",
            Self::Html(_) => "common-html-template",
            Self::DataProcessorHtml(_) => "data-processor-html-template",
            Self::ExternalHtml(_) => "external-html-template",
        }
    }

    const fn is_external(self) -> bool {
        matches!(
            self,
            Self::ExternalSpreadsheet
                | Self::ExternalText
                | Self::ExternalBinary
                | Self::ExternalHtml(_)
        )
    }

    const fn parent(self) -> Option<(MetadataKind, &'static str)> {
        match self {
            Self::DocumentSpreadsheet | Self::DocumentText | Self::DocumentBinary => {
                Some((MetadataKind::Document, "Document"))
            }
            Self::ReportSpreadsheet | Self::ReportText | Self::ReportBinary => {
                Some((MetadataKind::Report, "Report"))
            }
            Self::DataProcessorSpreadsheet
            | Self::DataProcessorText
            | Self::DataProcessorBinary
            | Self::DataProcessorHtml(_) => Some((MetadataKind::DataProcessor, "DataProcessor")),
            _ => None,
        }
    }

    const fn field(self) -> &'static str {
        match self {
            Self::Spreadsheet
            | Self::DocumentSpreadsheet
            | Self::ReportSpreadsheet
            | Self::DataProcessorSpreadsheet
            | Self::ExternalSpreadsheet => "spreadsheet",
            Self::Text
            | Self::ReportText
            | Self::DocumentText
            | Self::DataProcessorText
            | Self::ExternalText => "text",
            Self::Binary
            | Self::DocumentBinary
            | Self::ReportBinary
            | Self::DataProcessorBinary
            | Self::ExternalBinary => "payload",
            Self::Html(_) | Self::DataProcessorHtml(_) | Self::ExternalHtml(_) => "html",
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TemplateFinalEol {
    None,
    Lf,
    CrLf,
    Cr,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TemplateLineEndings {
    pub lf: usize,
    pub cr_lf: usize,
    pub cr: usize,
    pub final_eol: TemplateFinalEol,
}

impl TemplateLineEndings {
    fn from_bytes(bytes: &[u8]) -> Self {
        let mut lines = Self {
            lf: 0,
            cr_lf: 0,
            cr: 0,
            final_eol: TemplateFinalEol::None,
        };
        let mut previous_cr = false;
        for &byte in bytes {
            match byte {
                b'\r' => lines.cr += 1,
                b'\n' if previous_cr => {
                    lines.cr -= 1;
                    lines.cr_lf += 1;
                }
                b'\n' => lines.lf += 1,
                _ => {}
            }
            previous_cr = byte == b'\r';
        }
        lines.final_eol = if bytes.ends_with(b"\r\n") {
            TemplateFinalEol::CrLf
        } else if bytes.ends_with(b"\n") {
            TemplateFinalEol::Lf
        } else if previous_cr {
            TemplateFinalEol::Cr
        } else {
            TemplateFinalEol::None
        };
        lines
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TemplateText {
    pub byte_length: usize,
    pub snapshot: String,
    pub bom: bool,
    pub line_endings: TemplateLineEndings,
}

impl TemplateText {
    /// Summarize the exact UTF-8 bytes accepted as a text template.
    ///
    /// # Errors
    /// Rejects empty, oversized, invalid UTF-8 and NUL-containing files.
    pub fn validate(bytes: &[u8]) -> Result<Self, ObjectError> {
        Self::summarize(bytes, MAX_COMMON_TEMPLATE_TEXT_BYTES)
    }

    /// Describe spreadsheet XML bytes for a bounded review without reparsing the document.
    /// # Errors
    /// Rejects input over the spreadsheet limit, non-UTF-8 data and empty text.
    pub fn spreadsheet_bytes(bytes: &[u8]) -> Result<Self, ObjectError> {
        Self::summarize(bytes, MAX_COMMON_SPREADSHEET_BYTES)
    }

    fn summarize(bytes: &[u8], limit: usize) -> Result<Self, ObjectError> {
        if bytes.len() > limit {
            return Err(invalid("text", "too_large"));
        }
        let bom = bytes.starts_with(b"\xef\xbb\xbf");
        let body = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
        if body.is_empty() || body.contains(&0) || std::str::from_utf8(body).is_err() {
            return Err(invalid("text", "invalid_text"));
        }
        Ok(Self {
            byte_length: bytes.len(),
            snapshot: snapshot_bytes(bytes),
            bom,
            line_endings: TemplateLineEndings::from_bytes(body),
        })
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommonTemplateState<T> {
    pub snapshot: String,
    pub writable: bool,
    pub text: T,
    pub path: PathBuf,
    #[serde(skip)]
    pub source_paths: [PathBuf; 3],
    #[serde(skip)]
    pub parent_descriptor: Option<PathBuf>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommonTemplateEdit<T> {
    pub snapshot: String,
    pub output_snapshot: String,
    pub result_snapshot: String,
    pub changed: bool,
    pub before: T,
    pub after: T,
    pub paths: Vec<PathBuf>,
}

pub type CommonTextTemplateState = CommonTemplateState<TemplateText>;
pub type CommonTextTemplateEdit = CommonTemplateEdit<TemplateText>;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TemplateBinary {
    pub byte_length: usize,
    pub sha256: String,
}

impl TemplateBinary {
    pub(super) fn summarize(bytes: &[u8]) -> Result<Self, ObjectError> {
        if bytes.is_empty() || bytes.len() > MAX_COMMON_TEMPLATE_BINARY_BYTES {
            return Err(invalid("payload", "invalid_binary_size"));
        }
        Ok(Self {
            byte_length: bytes.len(),
            sha256: snapshot_bytes(bytes),
        })
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommonBinaryTemplateState {
    pub snapshot: String,
    pub writable: bool,
    pub payload: TemplateBinary,
    pub path: PathBuf,
    #[serde(skip)]
    pub source_paths: [PathBuf; 3],
    #[serde(skip)]
    pub parent_descriptor: Option<PathBuf>,
}

pub type CommonBinaryTemplateEdit = CommonTemplateEdit<TemplateBinary>;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommonHtmlTemplateState {
    #[serde(flatten)]
    pub page: CommonTextTemplateState,
    pub manifest: PathBuf,
    pub language: String,
    pub languages: Vec<String>,
}

struct TemplateLayout {
    current: ProjectSession,
    root: PathBuf,
    owner: PathBuf,
    root_descriptor: PathBuf,
    parent_descriptor: Option<(ObjectId, PathBuf)>,
    descriptor: PathBuf,
    inputs: Inputs,
    manifest: Option<(PathBuf, Vec<String>)>,
}

struct Source<T> {
    state: CommonTemplateState<T>,
    inputs: Inputs,
    bytes: Vec<u8>,
    manifest: Option<(PathBuf, Vec<String>)>,
}

impl ProjectSession {
    /// Inspect an existing declared text template in the main configuration.
    ///
    /// # Errors
    /// Rejects unknown templates and unsupported layouts, versions and encodings.
    pub fn common_text_template(
        &self,
        id: &ObjectId,
    ) -> Result<CommonTextTemplateState, ObjectError> {
        Ok(self
            .template_source(id, Target::Text, TemplateText::validate)?
            .state)
    }

    /// Preview or apply an exact replacement of the existing text payload.
    ///
    /// # Errors
    /// Rejects invalid text, protected sources and any mismatch with the reviewed byte digests.
    pub fn replace_common_text_template(
        &mut self,
        id: &ObjectId,
        expected: &str,
        bytes: &[u8],
        output: Option<&str>,
    ) -> Result<CommonTextTemplateEdit, ObjectError> {
        self.replace_template_page(
            id,
            Target::Text,
            expected,
            bytes,
            output,
            TemplateText::validate,
        )
    }

    /// Inspect an owned text template of a registered document in XML 2.20 or 2.21.
    ///
    /// # Errors
    /// Rejects unregistered templates, mixed XML profiles and unverified layouts.
    pub fn document_text_template(
        &self,
        id: &ObjectId,
    ) -> Result<CommonTextTemplateState, ObjectError> {
        Ok(self
            .template_source(id, Target::DocumentText, TemplateText::validate)?
            .state)
    }

    /// Preview or apply an exact replacement of a document's existing text payload.
    ///
    /// # Errors
    /// Rejects protected or stale sources and candidates changed after review.
    pub fn replace_document_text_template(
        &mut self,
        id: &ObjectId,
        expected: &str,
        bytes: &[u8],
        output: Option<&str>,
    ) -> Result<CommonTextTemplateEdit, ObjectError> {
        self.replace_template_page(
            id,
            Target::DocumentText,
            expected,
            bytes,
            output,
            TemplateText::validate,
        )
    }

    /// Inspect an owned text template of a registered report in XML 2.20 or 2.21.
    ///
    /// # Errors
    /// Rejects unregistered templates, mixed XML profiles and unverified layouts.
    pub fn report_text_template(
        &self,
        id: &ObjectId,
    ) -> Result<CommonTextTemplateState, ObjectError> {
        Ok(self
            .template_source(id, Target::ReportText, TemplateText::validate)?
            .state)
    }

    /// Preview or apply an exact replacement of a report's existing text payload.
    ///
    /// # Errors
    /// Rejects protected or stale sources and candidates changed after review.
    pub fn replace_report_text_template(
        &mut self,
        id: &ObjectId,
        expected: &str,
        bytes: &[u8],
        output: Option<&str>,
    ) -> Result<CommonTextTemplateEdit, ObjectError> {
        self.replace_template_page(
            id,
            Target::ReportText,
            expected,
            bytes,
            output,
            TemplateText::validate,
        )
    }

    /// Inspect an owned text template of a registered data processor in XML 2.20–2.22.
    ///
    /// # Errors
    /// Rejects unregistered templates, mixed XML profiles and unverified layouts.
    pub fn data_processor_text_template(
        &self,
        id: &ObjectId,
    ) -> Result<CommonTextTemplateState, ObjectError> {
        Ok(self
            .template_source(id, Target::DataProcessorText, TemplateText::validate)?
            .state)
    }

    /// Preview or apply an exact replacement of a data processor's existing text payload.
    ///
    /// # Errors
    /// Rejects protected or stale sources and candidates changed after review.
    pub fn replace_data_processor_text_template(
        &mut self,
        id: &ObjectId,
        expected: &str,
        bytes: &[u8],
        output: Option<&str>,
    ) -> Result<CommonTextTemplateEdit, ObjectError> {
        self.replace_template_page(
            id,
            Target::DataProcessorText,
            expected,
            bytes,
            output,
            TemplateText::validate,
        )
    }

    /// Inspect an existing declared text template in the standalone external report or processor.
    ///
    /// # Errors
    /// Rejects unknown templates and unsupported layouts, versions and encodings.
    pub fn external_text_template(
        &self,
        id: &ObjectId,
    ) -> Result<CommonTextTemplateState, ObjectError> {
        Ok(self
            .template_source(id, Target::ExternalText, TemplateText::validate)?
            .state)
    }

    /// Preview or apply an exact replacement of the existing text payload.
    ///
    /// # Errors
    /// Rejects invalid text, protected sources and any mismatch with the reviewed byte digests.
    pub fn replace_external_text_template(
        &mut self,
        id: &ObjectId,
        expected: &str,
        bytes: &[u8],
        output: Option<&str>,
    ) -> Result<CommonTextTemplateEdit, ObjectError> {
        self.replace_template_page(
            id,
            Target::ExternalText,
            expected,
            bytes,
            output,
            TemplateText::validate,
        )
    }

    /// Inspect one existing language page declared by a common HTML template.
    ///
    /// # Errors
    /// Rejects missing or ambiguous languages and unsupported descriptor or manifest layout.
    pub fn common_html_template(
        &self,
        id: &ObjectId,
        language: &str,
    ) -> Result<CommonHtmlTemplateState, ObjectError> {
        self.html_template_page(id, Target::Html(language), language)
    }

    /// Inspect one existing language page declared by an owned data processor HTML template.
    ///
    /// # Errors
    /// Rejects missing or ambiguous languages and unsupported descriptor or manifest layout.
    pub fn data_processor_html_template(
        &self,
        id: &ObjectId,
        language: &str,
    ) -> Result<CommonHtmlTemplateState, ObjectError> {
        self.html_template_page(id, Target::DataProcessorHtml(language), language)
    }

    /// Inspect a declared HTML page of a standalone external processor.
    /// # Errors
    /// Rejects unverified profiles, ownership and inconsistent page inventories.
    pub fn external_html_template(
        &self,
        id: &ObjectId,
        language: &str,
    ) -> Result<CommonHtmlTemplateState, ObjectError> {
        self.html_template_page(id, Target::ExternalHtml(language), language)
    }

    fn html_template_page(
        &self,
        id: &ObjectId,
        target: Target<'_>,
        language: &str,
    ) -> Result<CommonHtmlTemplateState, ObjectError> {
        let source = self.template_source(id, target, TemplateText::validate)?;
        let (manifest, languages) = source.manifest.ok_or(EditError::Conflict)?;
        Ok(CommonHtmlTemplateState {
            page: source.state,
            manifest,
            language: language.into(),
            languages,
        })
    }

    /// Preview or apply an exact UTF-8 byte replacement for one declared page.
    ///
    /// # Errors
    /// Rejects unsupported layouts, stale previews, invalid encodings and protected sources.
    pub fn replace_common_html_template(
        &mut self,
        id: &ObjectId,
        language: &str,
        expected: &str,
        bytes: &[u8],
        output: Option<&str>,
    ) -> Result<CommonTextTemplateEdit, ObjectError> {
        self.replace_template_page(
            id,
            Target::Html(language),
            expected,
            bytes,
            output,
            TemplateText::validate,
        )
    }

    /// Preview or apply an exact UTF-8 byte replacement for one declared page.
    ///
    /// # Errors
    /// Rejects unsupported layouts, stale previews, invalid encodings and protected sources.
    pub fn replace_external_html_template(
        &mut self,
        id: &ObjectId,
        language: &str,
        expected: &str,
        bytes: &[u8],
        output: Option<&str>,
    ) -> Result<CommonTextTemplateEdit, ObjectError> {
        self.replace_template_page(
            id,
            Target::ExternalHtml(language),
            expected,
            bytes,
            output,
            TemplateText::validate,
        )
    }

    /// Preview or apply an exact UTF-8 byte replacement for one declared page.
    ///
    /// # Errors
    /// Rejects unsupported layouts, stale previews, invalid encodings and protected sources.
    pub fn replace_data_processor_html_template(
        &mut self,
        id: &ObjectId,
        language: &str,
        expected: &str,
        bytes: &[u8],
        output: Option<&str>,
    ) -> Result<CommonTextTemplateEdit, ObjectError> {
        self.replace_template_page(
            id,
            Target::DataProcessorHtml(language),
            expected,
            bytes,
            output,
            TemplateText::validate,
        )
    }

    /// Inspect an existing `BinaryData` template without interpreting its contents.
    ///
    /// # Errors
    /// Rejects missing or unsupported layouts, descriptors and payload sizes.
    pub fn common_binary_template(
        &self,
        id: &ObjectId,
    ) -> Result<CommonBinaryTemplateState, ObjectError> {
        self.binary_template_state(id, Target::Binary)
    }

    /// Inspect an existing `BinaryData` template of an owned document in XML 2.20–2.22.
    ///
    /// # Errors
    /// Rejects unregistered templates, mixed XML profiles and unverified layouts.
    pub fn document_binary_template(
        &self,
        id: &ObjectId,
    ) -> Result<CommonBinaryTemplateState, ObjectError> {
        self.binary_template_state(id, Target::DocumentBinary)
    }

    /// Preview or apply an exact opaque payload replacement in a document template.
    ///
    /// # Errors
    /// Rejects stale snapshots, protected files and candidates changed after review.
    pub fn replace_document_binary_template(
        &mut self,
        id: &ObjectId,
        expected: &str,
        bytes: &[u8],
        output: Option<&str>,
    ) -> Result<CommonBinaryTemplateEdit, ObjectError> {
        self.replace_template_page(
            id,
            Target::DocumentBinary,
            expected,
            bytes,
            output,
            TemplateBinary::summarize,
        )
    }

    /// Inspect an existing `BinaryData` template of an owned data processor in XML 2.20–2.21.
    ///
    /// # Errors
    /// Rejects unregistered templates, mixed XML profiles and unverified layouts.
    pub fn data_processor_binary_template(
        &self,
        id: &ObjectId,
    ) -> Result<CommonBinaryTemplateState, ObjectError> {
        self.binary_template_state(id, Target::DataProcessorBinary)
    }

    /// Preview or apply an exact opaque payload replacement in a data processor template.
    ///
    /// # Errors
    /// Rejects stale snapshots, protected files and candidates changed after review.
    pub fn replace_data_processor_binary_template(
        &mut self,
        id: &ObjectId,
        expected: &str,
        bytes: &[u8],
        output: Option<&str>,
    ) -> Result<CommonBinaryTemplateEdit, ObjectError> {
        self.replace_template_page(
            id,
            Target::DataProcessorBinary,
            expected,
            bytes,
            output,
            TemplateBinary::summarize,
        )
    }

    /// Inspect an existing `BinaryData` template of an owned report in XML 2.20–2.21.
    ///
    /// # Errors
    /// Rejects unregistered templates, mixed XML profiles and unverified layouts.
    pub fn report_binary_template(
        &self,
        id: &ObjectId,
    ) -> Result<CommonBinaryTemplateState, ObjectError> {
        self.binary_template_state(id, Target::ReportBinary)
    }

    /// Preview or apply an exact opaque payload replacement in a report template.
    ///
    /// # Errors
    /// Rejects stale snapshots, protected files and candidates changed after review.
    pub fn replace_report_binary_template(
        &mut self,
        id: &ObjectId,
        expected: &str,
        bytes: &[u8],
        output: Option<&str>,
    ) -> Result<CommonBinaryTemplateEdit, ObjectError> {
        self.replace_template_page(
            id,
            Target::ReportBinary,
            expected,
            bytes,
            output,
            TemplateBinary::summarize,
        )
    }

    /// Inspect a registered external `BinaryData` template without opening its payload.
    /// # Errors
    /// Rejects unsupported ownership, XML profiles, type, layout and size.
    pub fn external_binary_template(
        &self,
        id: &ObjectId,
    ) -> Result<CommonBinaryTemplateState, ObjectError> {
        self.binary_template_state(id, Target::ExternalBinary)
    }

    fn binary_template_state(
        &self,
        id: &ObjectId,
        target: Target<'_>,
    ) -> Result<CommonBinaryTemplateState, ObjectError> {
        let state = self
            .template_source(id, target, TemplateBinary::summarize)?
            .state;
        Ok(CommonBinaryTemplateState {
            snapshot: state.snapshot,
            writable: state.writable,
            payload: state.text,
            path: state.path,
            source_paths: state.source_paths,
            parent_descriptor: state.parent_descriptor,
        })
    }

    /// Preview or apply an exact replacement after verifying the source and reviewed bytes.
    ///
    /// # Errors
    /// Rejects unreviewed output, stale plans, protected files and unsupported layouts.
    pub fn replace_common_binary_template(
        &mut self,
        id: &ObjectId,
        expected: &str,
        bytes: &[u8],
        output: Option<&str>,
    ) -> Result<CommonBinaryTemplateEdit, ObjectError> {
        self.replace_template_page(
            id,
            Target::Binary,
            expected,
            bytes,
            output,
            TemplateBinary::summarize,
        )
    }

    /// Preview or apply an exact replacement after verifying the source and reviewed bytes.
    ///
    /// # Errors
    /// Rejects unreviewed output, stale plans, protected files and unsupported layouts.
    pub fn replace_external_binary_template(
        &mut self,
        id: &ObjectId,
        expected: &str,
        bytes: &[u8],
        output: Option<&str>,
    ) -> Result<CommonBinaryTemplateEdit, ObjectError> {
        self.replace_template_page(
            id,
            Target::ExternalBinary,
            expected,
            bytes,
            output,
            TemplateBinary::summarize,
        )
    }

    /// Inspect a registered nested spreadsheet of a top-level document.
    /// # Errors
    /// Rejects unsupported ownership, formats, XML profiles and paths.
    pub fn document_spreadsheet_template(
        &self,
        id: &ObjectId,
    ) -> Result<CommonTextTemplateState, ObjectError> {
        Ok(self
            .template_source(id, Target::DocumentSpreadsheet, validate_spreadsheet)?
            .state)
    }

    /// Preview or replace a document spreadsheet's existing XML body.
    /// # Errors
    /// Rejects unsupported layouts, stale registrations, invalid XML and protected sources.
    pub fn replace_document_spreadsheet_template(
        &mut self,
        id: &ObjectId,
        expected: &str,
        bytes: &[u8],
        output: Option<&str>,
    ) -> Result<CommonTextTemplateEdit, ObjectError> {
        self.replace_template_page(
            id,
            Target::DocumentSpreadsheet,
            expected,
            bytes,
            output,
            validate_spreadsheet,
        )
    }

    /// Inspect a registered nested spreadsheet of a top-level report.
    /// # Errors
    /// Rejects unsupported ownership, formats, XML profiles and paths.
    pub fn report_spreadsheet_template(
        &self,
        id: &ObjectId,
    ) -> Result<CommonTextTemplateState, ObjectError> {
        Ok(self
            .template_source(id, Target::ReportSpreadsheet, validate_spreadsheet)?
            .state)
    }

    /// Preview or replace a report spreadsheet's existing XML body.
    /// # Errors
    /// Rejects unsupported layouts, stale registrations, invalid XML and protected sources.
    pub fn replace_report_spreadsheet_template(
        &mut self,
        id: &ObjectId,
        expected: &str,
        bytes: &[u8],
        output: Option<&str>,
    ) -> Result<CommonTextTemplateEdit, ObjectError> {
        self.replace_template_page(
            id,
            Target::ReportSpreadsheet,
            expected,
            bytes,
            output,
            validate_spreadsheet,
        )
    }

    /// Inspect a registered nested spreadsheet of a top-level data processor.
    /// # Errors
    /// Rejects unsupported ownership, formats, XML profiles and paths.
    pub fn data_processor_spreadsheet_template(
        &self,
        id: &ObjectId,
    ) -> Result<CommonTextTemplateState, ObjectError> {
        Ok(self
            .template_source(id, Target::DataProcessorSpreadsheet, validate_spreadsheet)?
            .state)
    }

    /// Preview or replace a data processor spreadsheet's existing XML body.
    /// # Errors
    /// Rejects unsupported layouts, stale registrations, invalid XML and protected sources.
    pub fn replace_data_processor_spreadsheet_template(
        &mut self,
        id: &ObjectId,
        expected: &str,
        bytes: &[u8],
        output: Option<&str>,
    ) -> Result<CommonTextTemplateEdit, ObjectError> {
        self.replace_template_page(
            id,
            Target::DataProcessorSpreadsheet,
            expected,
            bytes,
            output,
            validate_spreadsheet,
        )
    }

    /// Inspect a registered nested spreadsheet of a standalone external processor or report.
    /// # Errors
    /// Rejects unsupported ownership, formats, XML profiles and paths.
    pub fn external_spreadsheet_template(
        &self,
        id: &ObjectId,
    ) -> Result<CommonTextTemplateState, ObjectError> {
        Ok(self
            .template_source(id, Target::ExternalSpreadsheet, validate_spreadsheet)?
            .state)
    }

    /// Preview or replace an external spreadsheet's existing XML body.
    /// # Errors
    /// Rejects unsupported layouts, stale registrations, invalid XML and protected sources.
    pub fn replace_external_spreadsheet_template(
        &mut self,
        id: &ObjectId,
        expected: &str,
        bytes: &[u8],
        output: Option<&str>,
    ) -> Result<CommonTextTemplateEdit, ObjectError> {
        self.replace_template_page(
            id,
            Target::ExternalSpreadsheet,
            expected,
            bytes,
            output,
            validate_spreadsheet,
        )
    }

    /// Inspect a common `SpreadsheetDocument` in a supported Designer XML export.
    /// # Errors
    /// Rejects invalid XML, unsupported ownership, type, profile and file layout.
    pub fn common_spreadsheet_template(
        &self,
        id: &ObjectId,
    ) -> Result<CommonTextTemplateState, ObjectError> {
        Ok(self
            .template_source(id, Target::Spreadsheet, validate_spreadsheet)?
            .state)
    }

    /// Preview or apply an exact replacement of the spreadsheet's XML body.
    /// # Errors
    /// Rejects unsupported input, stale previews and protected files.
    pub fn replace_common_spreadsheet_template(
        &mut self,
        id: &ObjectId,
        expected: &str,
        bytes: &[u8],
        output: Option<&str>,
    ) -> Result<CommonTextTemplateEdit, ObjectError> {
        self.replace_template_page(
            id,
            Target::Spreadsheet,
            expected,
            bytes,
            output,
            validate_spreadsheet,
        )
    }

    fn replace_template_page<T>(
        &mut self,
        id: &ObjectId,
        target: Target<'_>,
        expected: &str,
        bytes: &[u8],
        output: Option<&str>,
        summarize: fn(&[u8]) -> Result<T, ObjectError>,
    ) -> Result<CommonTemplateEdit<T>, ObjectError> {
        let after = summarize(bytes)?;
        // Acquire the transaction guard before reopening the source for publication.
        let guard = output
            .map(|_| Guard::acquire(self.project().root()))
            .transpose()?;
        if let Some(guard) = &guard {
            guard.check_clear(self.project().source())?;
        }
        let Source {
            state,
            inputs,
            bytes: previous,
            ..
        } = self.template_source(id, target, summarize)?;
        if expected != state.snapshot {
            return Err(EditError::Conflict.into());
        }
        if !state.writable {
            return Err(EditError::ReadOnly.into());
        }
        let changed = previous != bytes;
        let reviewed = snapshot_bytes(
            &serde_json::to_vec(&(target.key(), expected, &state.path, snapshot_bytes(bytes)))
                .map_err(|_| EditError::InvalidValue)?,
        );
        if let Some(output) = output
            && output != reviewed
        {
            return Err(EditError::Conflict.into());
        }
        let result_snapshot = if changed {
            inputs.snapshot_replacing(&(target.key(), id), &state.path, bytes)?
        } else {
            state.snapshot.clone()
        };
        let paths = if changed {
            vec![state.path.clone()]
        } else {
            Vec::new()
        };
        if let Some(guard) = guard
            && changed
        {
            self.publish_template_body(
                &guard,
                &inputs,
                FileChange {
                    path: state.path,
                    before: Some(previous),
                    after: Some(bytes.to_vec()),
                },
            )?;
        }
        Ok(CommonTemplateEdit {
            snapshot: state.snapshot,
            output_snapshot: reviewed,
            result_snapshot,
            changed,
            before: state.text,
            after,
            paths,
        })
    }

    fn publish_template_body(
        &mut self,
        guard: &Guard,
        inputs: &Inputs,
        change: FileChange,
    ) -> Result<(), ObjectError> {
        self.publish_template_files(guard, inputs, &[change])
    }

    fn publish_template_files(
        &mut self,
        guard: &Guard,
        inputs: &Inputs,
        changes: &[FileChange],
    ) -> Result<(), ObjectError> {
        let root = self.project().source();
        let dependencies: Vec<_> = inputs
            .files
            .iter()
            .filter_map(|(path, bytes)| bytes.as_ref().map(|_| root.join(path)))
            .collect();
        let _lease =
            SourceLease::acquire_batch(self.project().root(), &dependencies).map_err(|error| {
                if error.kind() == std::io::ErrorKind::WouldBlock {
                    EditError::Busy
                } else {
                    EditError::Io(error)
                }
            })?;
        InputChecks::capture(inputs)?.verify(root)?;
        self.generation
            .checked_add(1)
            .ok_or(WorkspaceError::GenerationExhausted)?;
        let paths: Vec<_> = changes.iter().map(|change| change.path.clone()).collect();
        guard.publish_files(root, changes, &[])?;
        self.changed_paths(&paths)
            .map_err(|error| ObjectError::Committed(Box::new(error)))?;
        Ok(())
    }

    /// Discover language codes from the existing verified manifest without loading a page.
    ///
    /// # Errors
    /// Rejects unsupported versions, template types, manifests and inventories.
    pub fn common_html_template_languages(
        &self,
        id: &ObjectId,
    ) -> Result<Vec<String>, ObjectError> {
        self.template_layout(id, Target::Html(""))?
            .manifest
            .map(|(_, languages)| languages)
            .ok_or_else(|| EditError::Conflict.into())
    }

    /// Discover language codes from the existing verified manifest without loading a page.
    ///
    /// # Errors
    /// Rejects unsupported versions, template types, manifests and inventories.
    pub fn data_processor_html_template_languages(
        &self,
        id: &ObjectId,
    ) -> Result<Vec<String>, ObjectError> {
        self.template_layout(id, Target::DataProcessorHtml(""))?
            .manifest
            .map(|(_, languages)| languages)
            .ok_or_else(|| EditError::Conflict.into())
    }

    /// Discover declared pages of a standalone external processor HTML template.
    /// # Errors
    /// Rejects unverified profiles, ownership and inconsistent page inventories.
    pub fn external_html_template_languages(
        &self,
        id: &ObjectId,
    ) -> Result<Vec<String>, ObjectError> {
        self.template_layout(id, Target::ExternalHtml(""))?
            .manifest
            .map(|(_, languages)| languages)
            .ok_or_else(|| EditError::Conflict.into())
    }

    fn template_layout(
        &self,
        id: &ObjectId,
        target: Target<'_>,
    ) -> Result<TemplateLayout, ObjectError> {
        let mut current = Self::open(self.source.reopen().map_err(WorkspaceError::Source)?)?;
        current.source_protections = self.source_protections.clone();
        let entry = current.reveal_declared_object(id)?;
        let external = target.is_external();
        let kind = if external || target.parent().is_some() {
            MetadataKind::Template
        } else {
            MetadataKind::CommonTemplate
        };
        let project_type = current.project().configuration().project_type();
        let correct_scope = if matches!(target, Target::ExternalHtml(_)) {
            project_type == ProjectType::Processing
        } else if external {
            matches!(project_type, ProjectType::Processing | ProjectType::Report)
        } else {
            project_type == ProjectType::Configuration
        };
        if entry.kind != kind || !correct_scope {
            return Err(ObjectError::Unsupported(entry.kind));
        }
        let descriptor = current
            .source
            .object_descriptor(id)
            .map_err(WorkspaceError::Source)?
            .ok_or(EditError::Conflict)?
            .path;
        let root_descriptor = current.source.descriptor().to_owned();
        let owner = descriptor.with_extension("");
        let root = current.project().source().to_owned();
        let mut inputs = Inputs::default();
        let root_xml = inputs.required(&root, &root_descriptor)?;
        let descriptor_xml = inputs.required(&root, &descriptor)?;
        let (parent_descriptor, html_version) = if external {
            let parent = current.source.root().id();
            if entry.parent.as_ref() != Some(parent) {
                return Err(EditError::Conflict.into());
            }
            verify_external_template(
                project_type,
                parent,
                &root_xml,
                &descriptor_xml,
                &entry.name,
                target,
            )?;
            (
                Some((parent.clone(), root_descriptor.clone())),
                Some("2.20"),
            )
        } else if let Some((parent_kind, parent_tag)) = target.parent() {
            let parent = entry.parent.as_ref().ok_or(EditError::Conflict)?;
            let record = current.reveal_declared_object(parent)?;
            if record.kind != parent_kind || record.parent.is_some() {
                return Err(ObjectError::Unsupported(record.kind));
            }
            let path = current
                .source
                .object_descriptor(parent)
                .map_err(WorkspaceError::Source)?
                .ok_or(EditError::Conflict)?
                .path;
            let parent_xml = inputs.required(&root, &path)?;
            let version = verify_descriptor(
                &root_xml,
                &descriptor_xml,
                &entry.name,
                target,
                Some((parent_tag, &record.name, &parent_xml)),
            )?;
            (Some((parent.clone(), path)), version)
        } else {
            let version = verify_descriptor(&root_xml, &descriptor_xml, &entry.name, target, None)?;
            (None, version)
        };
        let manifest = template_payload_layout(&root, &owner, target, html_version, &mut inputs)?;
        Ok(TemplateLayout {
            current,
            root,
            owner,
            root_descriptor,
            parent_descriptor,
            descriptor,
            inputs,
            manifest,
        })
    }

    fn template_source<T>(
        &self,
        id: &ObjectId,
        target: Target<'_>,
        summarize: fn(&[u8]) -> Result<T, ObjectError>,
    ) -> Result<Source<T>, ObjectError> {
        let TemplateLayout {
            mut current,
            root,
            owner,
            root_descriptor,
            parent_descriptor,
            descriptor,
            mut inputs,
            manifest,
        } = self.template_layout(id, target)?;
        let path = if let Target::Html(language)
        | Target::DataProcessorHtml(language)
        | Target::ExternalHtml(language) = target
        {
            if !manifest
                .as_ref()
                .is_some_and(|(_, languages)| languages.iter().any(|entry| entry == language))
            {
                return Err(invalid("language", "undeclared_language"));
            }
            owner.join(html_path(language))
        } else {
            owner.join(target.single_payload().ok_or(EditError::InvalidValue)?)
        };
        let bytes = inputs
            .read_with_limit(
                &root,
                &path,
                match target {
                    Target::Binary
                    | Target::DocumentBinary
                    | Target::ReportBinary
                    | Target::DataProcessorBinary
                    | Target::ExternalBinary => MAX_COMMON_TEMPLATE_BINARY_BYTES,
                    Target::Spreadsheet
                    | Target::DocumentSpreadsheet
                    | Target::ReportSpreadsheet
                    | Target::DataProcessorSpreadsheet
                    | Target::ExternalSpreadsheet => MAX_COMMON_SPREADSHEET_BYTES,
                    _ => MAX_COMMON_TEMPLATE_TEXT_BYTES,
                } as u64,
            )?
            .ok_or(EditError::Conflict)?;
        let text = summarize(&bytes)?;
        let writable = [&descriptor, &path]
            .into_iter()
            .try_fold(true, |writable, relative| {
                Ok::<_, ObjectError>(
                    writable
                        && current.can_edit(id, relative)?
                        && !fs::metadata(root.join(relative))
                            .map_err(EditError::Io)?
                            .permissions()
                            .readonly(),
                )
            })?;
        let writable = writable
            && if let Some((parent, descriptor)) = &parent_descriptor {
                current.can_edit(parent, descriptor)?
            } else {
                true
            };
        let snapshot = inputs.snapshot(&(target.key(), id))?;
        let state = CommonTemplateState {
            snapshot,
            writable,
            text,
            parent_descriptor: parent_descriptor
                .map(|(_, path)| path)
                .filter(|path| path != &root_descriptor),
            source_paths: [root_descriptor, descriptor, path.clone()],
            path,
        };
        Ok(Source {
            state,
            inputs,
            bytes,
            manifest,
        })
    }
}

pub(super) fn validate_spreadsheet(bytes: &[u8]) -> Result<TemplateText, ObjectError> {
    let summary = TemplateText::spreadsheet_bytes(bytes)?;
    spreadsheet_xml(std::str::from_utf8(bytes).map_err(|_| EditError::InvalidXml)?)?;
    Ok(summary)
}

const SPREADSHEET: &str = "http://v8.1c.ru/8.2/data/spreadsheet";

fn spreadsheet_xml(source: &str) -> Result<roxmltree::Document<'_>, ObjectError> {
    let bad = || invalid("spreadsheet", "invalid_spreadsheet_xml");
    let document = roxmltree::Document::parse_with_options(
        source,
        roxmltree::ParsingOptions {
            nodes_limit: 250_000,
            ..Default::default()
        },
    )
    .map_err(|_| bad())?;
    if !document
        .root_element()
        .has_tag_name((SPREADSHEET, "document"))
    {
        return Err(bad());
    }
    Ok(document)
}

fn template_payload_layout(
    root: &Path,
    owner: &Path,
    target: Target<'_>,
    html_version: Option<&str>,
    inputs: &mut Inputs,
) -> Result<Option<(PathBuf, Vec<String>)>, ObjectError> {
    if !inputs.directory(root, owner)? {
        return Err(invalid(target.field(), "unsupported_layout"));
    }
    let inventory = Inventory::read(&root.join(owner), &[]).map_err(EditError::Io)?;
    let manifest = if let Some(file) = target.single_payload() {
        if inventory.files != [PathBuf::from(file)]
            || inventory.directories.len() != 1
            || !inventory.directories.contains(Path::new("Ext"))
        {
            return Err(invalid(target.field(), "unsupported_layout"));
        }
        None
    } else {
        let manifest = owner.join(HTML_MANIFEST);
        let bytes = inputs
            .read_with_limit(root, &manifest, 64 * 1024)?
            .ok_or_else(|| invalid("html", "unsupported_layout"))?;
        let languages = html_languages(&bytes, html_version)?;
        let mut expected = Vec::with_capacity(languages.len() + 1);
        expected.push(PathBuf::from(HTML_MANIFEST));
        expected.extend(languages.iter().map(|lang| html_path(lang)));
        expected.sort();
        if inventory.files != expected
            || inventory.directories.len() != 2
            || !inventory.directories.contains(Path::new("Ext"))
            || !inventory.directories.contains(Path::new(HTML_PAGES))
        {
            return Err(invalid("html", "unsupported_layout"));
        }
        Some((manifest, languages))
    };
    inputs.observe_inventory(owner, &[], &inventory);
    Ok(manifest)
}

fn verify_descriptor(
    root: &[u8],
    descriptor: &[u8],
    name: &str,
    target: Target<'_>,
    parent: Option<(&str, &str, &[u8])>,
) -> Result<Option<&'static str>, ObjectError> {
    let root = xml::document(std::str::from_utf8(root).map_err(|_| EditError::InvalidXml)?)?;
    let descriptor =
        xml::document(std::str::from_utf8(descriptor).map_err(|_| EditError::InvalidXml)?)?;
    let version = root.root_element().attribute("version");
    let body = descriptor.root_element();
    let html_version = matches!(target, Target::Html(_) | Target::DataProcessorHtml(_))
        .then(|| common_html_version(version))
        .flatten();
    let supported = match target {
        Target::ExternalSpreadsheet
        | Target::ExternalText
        | Target::ExternalBinary
        | Target::ExternalHtml(_) => false, // Checked against the standalone root separately.
        Target::Html(_) | Target::DataProcessorHtml(_) => html_version.is_some(),
        Target::ReportText => version.is_some_and(|v| REPORT_TEXT_VERSIONS.contains(&v)),
        Target::DocumentText => version.is_some_and(|v| DOCUMENT_TEXT_VERSIONS.contains(&v)),
        Target::DataProcessorText => {
            version.is_some_and(|v| DATA_PROCESSOR_TEXT_VERSIONS.contains(&v))
        }
        Target::DocumentBinary => version.is_some_and(|v| DOCUMENT_BINARY_VERSIONS.contains(&v)),
        Target::DataProcessorBinary => {
            version.is_some_and(|v| DATA_PROCESSOR_BINARY_VERSIONS.contains(&v))
        }
        Target::ReportBinary => version.is_some_and(|v| REPORT_BINARY_VERSIONS.contains(&v)),
        Target::Text
        | Target::Binary
        | Target::Spreadsheet
        | Target::DocumentSpreadsheet
        | Target::ReportSpreadsheet
        | Target::DataProcessorSpreadsheet => {
            matches!(version, Some("2.20" | "2.21" | "2.22"))
        }
    };
    if !supported || body.attribute("version") != version {
        return Err(invalid(target.field(), "unsupported_version"));
    }
    let object_kind = if let Some((parent_tag, parent_name, parent_bytes)) = parent {
        verify_registration(
            root.root_element(),
            "Configuration",
            parent_tag,
            parent_name,
        )?;
        let parent =
            xml::document(std::str::from_utf8(parent_bytes).map_err(|_| EditError::InvalidXml)?)?;
        let parent_root = parent.root_element();
        if parent_root.attribute("version") != version {
            return Err(invalid(target.field(), "unsupported_version"));
        }
        let parent_object = sole_object(parent_root, parent_tag)?;
        if !exact_property(parent_object, "Name", parent_name)? {
            return Err(EditError::Conflict.into());
        }
        reject_adopted(parent_object)?;
        verify_registration(parent_root, parent_tag, "Template", name)?;
        "Template"
    } else {
        verify_registration(root.root_element(), "Configuration", "CommonTemplate", name)?;
        "CommonTemplate"
    };
    verify_template_type(body, object_kind, target, name)?;
    Ok(html_version)
}

fn verify_external_template(
    project_type: ProjectType,
    owner: &ObjectId,
    root: &[u8],
    descriptor: &[u8],
    name: &str,
    target: Target<'_>,
) -> Result<(), ObjectError> {
    let root = xml::document(std::str::from_utf8(root).map_err(|_| EditError::InvalidXml)?)?;
    let descriptor =
        xml::document(std::str::from_utf8(descriptor).map_err(|_| EditError::InvalidXml)?)?;
    let root = root.root_element();
    let descriptor = descriptor.root_element();
    let tag = verify_external_template_owner(project_type, owner, root, target.field())?;
    if descriptor.attribute("version") != root.attribute("version")
        || matches!(target, Target::ExternalHtml(_)) && root.attribute("version") != Some("2.20")
    {
        return Err(invalid(target.field(), "unsupported_version"));
    }
    verify_registration(root, tag, "Template", name)?;
    verify_template_type(descriptor, "Template", target, name)
}

pub(super) fn verify_external_template_owner(
    project_type: ProjectType,
    owner: &ObjectId,
    root: roxmltree::Node<'_, '_>,
    field: &'static str,
) -> Result<&'static str, ObjectError> {
    let (tag, kind) = match project_type {
        ProjectType::Processing => ("ExternalDataProcessor", MetadataKind::DataProcessor),
        ProjectType::Report => ("ExternalReport", MetadataKind::Report),
        _ => return Err(EditError::UnsupportedValue.into()),
    };
    if !matches!(root.attribute("version"), Some("2.20" | "2.21" | "2.22")) {
        return Err(invalid(field, "unsupported_version"));
    }
    let object = sole_object(root, tag)?;
    let owner_name = xml::properties(object)?
        .children()
        .find(|field| field.has_tag_name((MD, "Name")))
        .and_then(|field| field.text())
        .map(str::trim)
        .ok_or(EditError::Conflict)?;
    if !exact_property(object, "Name", owner_name)?
        || ObjectId::from_parts(None, kind.as_str(), owner_name) != *owner
    {
        return Err(EditError::Conflict.into());
    }
    reject_adopted(object)?;
    Ok(tag)
}

fn verify_template_type(
    descriptor: roxmltree::Node<'_, '_>,
    kind: &str,
    target: Target<'_>,
    name: &str,
) -> Result<(), ObjectError> {
    let object = sole_object(descriptor, kind)?;
    if !exact_property(object, "TemplateType", target.kind())?
        || !exact_property(object, "Name", name)?
    {
        return Err(invalid(target.field(), "unsupported_type"));
    }
    reject_adopted(object)
}

pub(super) fn sole_object<'a>(
    root: roxmltree::Node<'a, 'a>,
    kind: &str,
) -> Result<roxmltree::Node<'a, 'a>, ObjectError> {
    let mut objects = root.children().filter(roxmltree::Node::is_element);
    let result = objects
        .next()
        .filter(|node| node.has_tag_name((MD, kind)))
        .ok_or(EditError::InvalidXml)?;
    if objects.next().is_some() {
        return Err(EditError::InvalidXml.into());
    }
    Ok(result)
}

pub(super) fn verify_registration(
    root: roxmltree::Node<'_, '_>,
    owner: &str,
    kind: &str,
    name: &str,
) -> Result<(), ObjectError> {
    let owner = sole_object(root, owner)?;
    let mut collections = owner
        .children()
        .filter(|node| node.has_tag_name((MD, "ChildObjects")));
    let collection = collections.next().ok_or(EditError::Conflict)?;
    if collections.next().is_some() {
        return Err(EditError::Conflict.into());
    }
    let mut declared = collection
        .children()
        .filter(|node| node.has_tag_name((MD, kind)) && node.text().map(str::trim) == Some(name));
    if declared.next().is_none_or(|node| !is_scalar_xml(node)) || declared.next().is_some() {
        return Err(EditError::Conflict.into());
    }
    Ok(())
}

pub(super) fn exact_property(
    object: roxmltree::Node<'_, '_>,
    key: &str,
    value: &str,
) -> Result<bool, ObjectError> {
    let mut properties = object
        .children()
        .filter(|node| node.has_tag_name((MD, "Properties")));
    let props = properties.next().ok_or(EditError::InvalidXml)?;
    if properties.next().is_some() {
        return Err(EditError::InvalidXml.into());
    }
    let mut fields = props.children().filter(|node| node.has_tag_name((MD, key)));
    Ok(fields
        .next()
        .filter(|node| is_scalar_xml(*node))
        .and_then(|node| node.text())
        .map(str::trim)
        == Some(value)
        && fields.next().is_none())
}

fn is_scalar_xml(node: roxmltree::Node<'_, '_>) -> bool {
    let mut content = node.children().filter(|child| !child.is_comment());
    content.next().is_some_and(|child| child.is_text()) && content.next().is_none()
}

pub(super) fn reject_adopted(object: roxmltree::Node<'_, '_>) -> Result<(), ObjectError> {
    if object.descendants().any(|node| {
        node.has_tag_name((MD, "ObjectBelonging")) && node.text().map(str::trim) == Some("Adopted")
    }) {
        return Err(EditError::ReadOnly.into());
    }
    Ok(())
}

pub(super) fn html_path(language: &str) -> PathBuf {
    Path::new(HTML_PAGES).join(format!("{language}.html"))
}

pub(super) const REPORT_BINARY_VERSIONS: &[&str] = &["2.20", "2.21"];
pub(super) const DATA_PROCESSOR_BINARY_VERSIONS: &[&str] = &["2.20", "2.21"];
pub(super) const DATA_PROCESSOR_TEXT_VERSIONS: &[&str] = &["2.20", "2.21", "2.22"];
pub(super) const REPORT_TEXT_VERSIONS: &[&str] = &["2.20", "2.21"];
pub(super) const DOCUMENT_TEXT_VERSIONS: &[&str] = &["2.20", "2.21"];
pub(super) const DOCUMENT_BINARY_VERSIONS: &[&str] = &["2.20", "2.21", "2.22"];

pub(super) fn common_html_version(version: Option<&str>) -> Option<&'static str> {
    match version {
        Some("2.20") => Some("2.20"),
        Some("2.21") => Some("2.21"),
        _ => None,
    }
}

fn html_languages(bytes: &[u8], version: Option<&str>) -> Result<Vec<String>, ObjectError> {
    let bad = || invalid("html", "unsupported_layout");
    let source = std::str::from_utf8(bytes).map_err(|_| bad())?;
    let document = xml::document(source).map_err(|_| bad())?;
    let root = document.root_element();
    if !root.has_tag_name((EXTRNPROPS, "Help"))
        || version.is_none()
        || root.attribute("version") != version
        || root.attributes().len() != 1
    {
        return Err(bad());
    }
    let mut languages = Vec::new();
    let mut normalized = BTreeSet::new();
    for entry in root.children() {
        if entry.is_comment()
            || entry.is_text() && entry.text().is_some_and(|text| text.trim().is_empty())
        {
            continue;
        }
        if !entry.has_tag_name((EXTRNPROPS, "Page"))
            || entry.attributes().len() != 0
            || entry.children().count() != 1
            || languages.len() == MAX_HTML_PAGES
        {
            return Err(bad());
        }
        let language = entry.text().ok_or_else(bad)?;
        if !portable_language(language) || !normalized.insert(language.to_ascii_lowercase()) {
            return Err(bad());
        }
        languages.push(language.to_owned());
    }
    if languages.is_empty() {
        return Err(bad());
    }
    Ok(languages)
}

// The first slice accepts portable stems only, not a path and not a locale
// inferred from the host UI. Preserve the exact case of accepted codes.
pub(super) fn portable_language(language: &str) -> bool {
    if language.len() > 32 {
        return false;
    }
    let mut parts = language.split(['-', '_']);
    let Some(primary) = parts.next() else {
        return false;
    };
    (2..=3).contains(&primary.len())
        && primary.bytes().all(|byte| byte.is_ascii_alphabetic())
        && !matches!(
            language.to_ascii_lowercase().as_str(),
            "con" | "prn" | "aux" | "nul"
        )
        && parts.all(|part| {
            (1..=8).contains(&part.len()) && part.bytes().all(|byte| byte.is_ascii_alphanumeric())
        })
}

#[cfg(test)]
mod scalar_tests {
    use super::*;

    #[test]
    fn common_binary_requires_matching_profiles_and_owned_binary_data() {
        let config = |version| {
            format!(
                "<MetaDataObject xmlns='{MD}' version='{version}'><Configuration><ChildObjects><CommonTemplate>Probe</CommonTemplate></ChildObjects></Configuration></MetaDataObject>"
            )
        };
        let descriptor = |version, kind, extra| {
            format!(
                "<MetaDataObject xmlns='{MD}' version='{version}'><CommonTemplate uuid='22222222-2222-4222-8222-222222222222'><Properties><Name>Probe</Name><TemplateType>{kind}</TemplateType>{extra}</Properties></CommonTemplate></MetaDataObject>"
            )
        };
        for profile in ["2.20", "2.21", "2.22"] {
            let root = config(profile);
            let verify = |desc: String| {
                verify_descriptor(
                    root.as_bytes(),
                    desc.as_bytes(),
                    "Probe",
                    Target::Binary,
                    None,
                )
            };
            assert!(verify(descriptor(profile, "BinaryData", "")).is_ok());
            assert!(verify(descriptor(profile, "AddIn", "")).is_err());
            for other in ["2.19", "2.20", "2.21", "2.22", "2.23"] {
                if other != profile {
                    assert!(verify(descriptor(other, "BinaryData", "")).is_err());
                }
            }
        }
        let root = config("2.23");
        assert!(
            verify_descriptor(
                root.as_bytes(),
                descriptor("2.23", "BinaryData", "").as_bytes(),
                "Probe",
                Target::Binary,
                None,
            )
            .is_err()
        );
    }

    #[test]
    fn metadata_registration_and_template_type_must_be_scalar() {
        let source = format!(
            "<MetaDataObject xmlns='{MD}'><Configuration><ChildObjects><CommonTemplate>Example<Unexpected/></CommonTemplate></ChildObjects></Configuration></MetaDataObject>",
        );
        let doc = xml::document(&source).unwrap();
        assert!(
            verify_registration(
                doc.root_element(),
                "Configuration",
                "CommonTemplate",
                "Example"
            )
            .is_err()
        );
        let source = format!(
            "<MetaDataObject xmlns='{MD}'><CommonTemplate><Properties><TemplateType>HTMLDocument<Unexpected/></TemplateType></Properties></CommonTemplate></MetaDataObject>",
        );
        let doc = xml::document(&source).unwrap();
        let object = sole_object(doc.root_element(), "CommonTemplate").unwrap();
        assert!(!exact_property(object, "TemplateType", "HTMLDocument").unwrap());
    }
}
