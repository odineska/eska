//! One transient, workspace-scoped upload imports a checked local resource without client paths.

use base64::{Engine as _, engine::general_purpose::STANDARD};
use eska_project_core::project::{
    metadata_edit::snapshot_bytes,
    metadata_model::ObjectId,
    metadata_objects::{ObjectError, ObjectPlan, PreparedObject},
    metadata_workspace::{
        CommonTextTemplateState, MAX_COMMON_PNG_BYTES, MAX_COMMON_SPREADSHEET_BYTES,
        MAX_COMMON_TEMPLATE_BINARY_BYTES, MAX_COMMON_TEMPLATE_TEXT_BYTES, MAX_WSDL_BYTES,
        ProjectSession, PropertyEditError, TemplateText, WsReferenceError,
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
    target: Target,
    digest: String,
    bytes: usize,
    data: Vec<u8>,
    kind: Kind,
    reviewed: Option<String>,
}

enum Target {
    NewHtmlPage {
        object: ObjectId,
        language: ObjectId,
        previous: String,
    },
    Existing {
        object: ObjectId,
        previous: String,
        language: Option<String>,
    },
    NewTemplate {
        name: String,
        parent: Option<ObjectId>,
        language: Option<HtmlTarget>,
        prepared: Option<Box<PreparedObject>>,
    },
}

struct HtmlTarget {
    object: ObjectId,
    code: String,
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
        &mut self,
        project: &mut ProjectSession,
        output: Option<&str>,
    ) -> Result<Value, (Value, bool)> {
        self.content().map_err(|error| (error, false))?;
        let data = self.data.as_slice();
        let (object, previous, language) = match &mut self.target {
            Target::NewHtmlPage {
                object,
                language,
                previous,
            } => {
                return edit_html_page(project, object, language, previous, data, output);
            }
            Target::Existing {
                object,
                previous,
                language,
            } => (object, previous, language),
            Target::NewTemplate {
                name,
                parent,
                language,
                prepared,
            } => {
                if output.is_some() {
                    let plan = prepared
                        .as_ref()
                        .ok_or_else(|| (self.kind.invalid(), false))?;
                    let result =
                        apply_template_creation(self.kind, project, plan, language.as_ref(), data)?;
                    let mut response = json!({"changed":true,"outputSnapshot":result.snapshot,"objectId":result.object_id});
                    if let Some(code) = creation_language(self.kind, language.as_ref()) {
                        response["language"] = json!(code);
                    }
                    return Ok(response);
                }
                let plan = match (self.kind, parent.as_ref(), language.as_ref()) {
                    (Kind::Html, None, Some(target)) => {
                        project.preview_create_common_html_template(name, &target.object, data)
                    }
                    (Kind::DataProcessorHtml, Some(parent), Some(target)) => project
                        .preview_create_data_processor_html_template(
                            parent,
                            name,
                            &target.object,
                            data,
                        ),
                    (kind, Some(parent), None) => {
                        preview_nested_creation(kind, project, parent, name, data)
                    }
                    (Kind::Spreadsheet, None, None) => {
                        project.preview_create_common_spreadsheet_template(name, data)
                    }
                    (Kind::Binary, None, None) => {
                        project.preview_create_common_binary_template(name, data)
                    }
                    (Kind::Text, None, None) => {
                        project.preview_create_common_text_template(name, data)
                    }
                    _ => return Err((self.kind.invalid(), false)),
                }
                .map_err(object_failure)?;
                if let Some(target) = language
                    && !plan.files.iter().any(|file| {
                        file.path.ends_with(
                            std::path::Path::new("Ext/Template")
                                .join(format!("{}.html", target.code)),
                        )
                    })
                {
                    return Err((self.kind.stale(), false));
                }
                let result = creation_plan(
                    self.kind,
                    data,
                    &self.digest,
                    &plan,
                    language.as_ref(),
                    parent.is_some(),
                )?;
                *prepared = Some(Box::new(plan.prepared));
                return Ok(result);
            }
        };
        edit_existing(
            self.kind,
            project,
            object,
            previous,
            language.as_deref(),
            data,
            output,
        )
    }
}

fn apply_template_creation(
    kind: Kind,
    project: &mut ProjectSession,
    plan: &PreparedObject,
    language: Option<&HtmlTarget>,
    data: &[u8],
) -> Result<eska_project_core::project::metadata_objects::ObjectResult, (Value, bool)> {
    let result = match (kind, language) {
        (Kind::Html, Some(target)) => {
            project.apply_create_common_html_template(plan, &target.object, data)
        }
        (Kind::DataProcessorHtml, Some(target)) => {
            project.apply_create_data_processor_html_template(plan, &target.object, data)
        }
        (Kind::ExternalHtmlCreate, None) => {
            project.apply_create_external_html_template(plan, "ru", data)
        }
        (_, None) => {
            let apply = match kind {
                Kind::ExternalBinaryCreate => ProjectSession::apply_create_external_binary_template,
                Kind::ExternalTextCreate => ProjectSession::apply_create_external_text_template,
                Kind::ExternalSpreadsheetCreate => {
                    ProjectSession::apply_create_external_spreadsheet_template
                }
                Kind::DataProcessorSpreadsheet => {
                    ProjectSession::apply_create_data_processor_spreadsheet_template
                }
                Kind::ReportSpreadsheet => ProjectSession::apply_create_report_spreadsheet_template,
                Kind::DocumentSpreadsheet => {
                    ProjectSession::apply_create_document_spreadsheet_template
                }
                Kind::DocumentText => ProjectSession::apply_create_document_text_template,
                Kind::DataProcessorText => {
                    ProjectSession::apply_create_data_processor_text_template
                }
                Kind::ReportText => ProjectSession::apply_create_report_text_template,
                Kind::DocumentBinary => ProjectSession::apply_create_document_binary_template,
                Kind::ReportBinary => ProjectSession::apply_create_report_binary_template,
                Kind::DataProcessorBinary => {
                    ProjectSession::apply_create_data_processor_binary_template
                }
                Kind::Spreadsheet => ProjectSession::apply_create_common_spreadsheet_template,
                Kind::Binary => ProjectSession::apply_create_common_binary_template,
                Kind::Text => ProjectSession::apply_create_common_text_template,
                _ => return Err((kind.invalid(), false)),
            };
            apply(project, plan, data)
        }
        _ => return Err((kind.invalid(), false)),
    }
    .map_err(object_failure)?;
    Ok(result)
}

fn edit_html_page(
    project: &mut ProjectSession,
    object: &ObjectId,
    language: &ObjectId,
    previous: &str,
    data: &[u8],
    output: Option<&str>,
) -> Result<Value, (Value, bool)> {
    let edit = project
        .add_common_html_page(object, language, previous, data, output)
        .map_err(object_failure)?;
    let mut result = json!(edit);
    result["changed"] = json!(true);
    result["paths"] = json!(edit.paths.each_ref().map(|path| dto::path(path)));
    result["inputs"] = json!(
        edit.inputs
            .iter()
            .map(|path| dto::path(path))
            .collect::<Vec<_>>()
    );
    Ok(result)
}

fn preview_nested_creation(
    kind: Kind,
    project: &ProjectSession,
    parent: &ObjectId,
    name: &str,
    data: &[u8],
) -> Result<ObjectPlan, ObjectError> {
    if kind == Kind::ExternalHtmlCreate {
        return project.preview_create_external_html_template(parent, name, "ru", data);
    }
    let preview = match kind {
        Kind::ExternalTextCreate => ProjectSession::preview_create_external_text_template,
        Kind::ExternalBinaryCreate => ProjectSession::preview_create_external_binary_template,
        Kind::ExternalSpreadsheetCreate => {
            ProjectSession::preview_create_external_spreadsheet_template
        }
        Kind::DataProcessorSpreadsheet => {
            ProjectSession::preview_create_data_processor_spreadsheet_template
        }
        Kind::ReportSpreadsheet => ProjectSession::preview_create_report_spreadsheet_template,
        Kind::DocumentSpreadsheet => ProjectSession::preview_create_document_spreadsheet_template,
        Kind::DocumentText => ProjectSession::preview_create_document_text_template,
        Kind::DataProcessorText => ProjectSession::preview_create_data_processor_text_template,
        Kind::ReportText => ProjectSession::preview_create_report_text_template,
        Kind::DocumentBinary => ProjectSession::preview_create_document_binary_template,
        Kind::DataProcessorBinary => ProjectSession::preview_create_data_processor_binary_template,
        Kind::ReportBinary => ProjectSession::preview_create_report_binary_template,
        _ => {
            return Err(
                eska_project_core::project::metadata_edit::EditError::UnsupportedValue.into(),
            );
        }
    };
    preview(project, parent, name, data)
}

fn creation_plan(
    kind: Kind,
    data: &[u8],
    digest: &str,
    plan: &ObjectPlan,
    language: Option<&HtmlTarget>,
    nested: bool,
) -> Result<Value, (Value, bool)> {
    let after = creation_summary(kind, data, digest)?;
    let mut result = json!({
        "changed":true, "objectId":plan.object_id,
        "after": after,
        "outputSnapshot":plan.prepared.expected_output_snapshot,
        "paths":plan.files.iter().map(|file| dto::path(&file.path)).collect::<Vec<_>>(),
    });
    if let Some(code) = creation_language(kind, language) {
        result["language"] = json!(code);
    }
    if language.is_some() || nested {
        result["inputs"] = json!(
            plan.inputs
                .iter()
                .map(|path| dto::path(path))
                .collect::<Vec<_>>()
        );
    }
    Ok(result)
}

fn creation_language(kind: Kind, target: Option<&HtmlTarget>) -> Option<&str> {
    if kind == Kind::ExternalHtmlCreate {
        Some("ru")
    } else {
        target.map(|target| target.code.as_str())
    }
}

fn creation_summary(kind: Kind, data: &[u8], digest: &str) -> Result<Value, (Value, bool)> {
    match kind {
        Kind::Binary
        | Kind::DocumentBinary
        | Kind::DataProcessorBinary
        | Kind::ReportBinary
        | Kind::ExternalBinaryCreate => {
            return Ok(json!({"byteLength":data.len(),"sha256":digest}));
        }
        Kind::Spreadsheet
        | Kind::DocumentSpreadsheet
        | Kind::ReportSpreadsheet
        | Kind::DataProcessorSpreadsheet
        | Kind::ExternalSpreadsheetCreate => TemplateText::spreadsheet_bytes(data),
        _ => TemplateText::validate(data),
    }
    .map(|summary| json!(summary))
    .map_err(object_failure)
}

fn edit_existing(
    kind: Kind,
    project: &mut ProjectSession,
    object: &ObjectId,
    previous: &str,
    language: Option<&str>,
    data: &[u8],
    output: Option<&str>,
) -> Result<Value, (Value, bool)> {
    match kind {
        Kind::Wsdl => {
            let content = std::str::from_utf8(data)
                .map_err(|_| (domain("wsdl_invalid_contract", json!({})), false))?;
            project
                .ws_replace(object, previous, content, output)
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
            .common_picture_png(object, previous, data, output)
            .map(|value| json!(value))
            .map_err(object_failure),
        Kind::Html | Kind::ExternalHtml | Kind::DataProcessorHtml => {
            let language = language.ok_or_else(|| (kind.invalid(), false))?;
            let replace = match kind {
                Kind::ExternalHtml => ProjectSession::replace_external_html_template,
                Kind::DataProcessorHtml => ProjectSession::replace_data_processor_html_template,
                _ => ProjectSession::replace_common_html_template,
            };
            let edit = replace(project, object, language, previous, data, output)
                .map_err(object_failure)?;
            let mut value = json!(edit);
            value["language"] = json!(language);
            Ok(value)
        }
        Kind::ExternalBinary => project
            .replace_external_binary_template(object, previous, data, output)
            .map(|value| json!(value))
            .map_err(object_failure),
        Kind::DocumentBinary => project
            .replace_document_binary_template(object, previous, data, output)
            .map(|value| json!(value))
            .map_err(object_failure),
        Kind::DataProcessorBinary => project
            .replace_data_processor_binary_template(object, previous, data, output)
            .map(|value| json!(value))
            .map_err(object_failure),
        Kind::ReportBinary => project
            .replace_report_binary_template(object, previous, data, output)
            .map(|value| json!(value))
            .map_err(object_failure),
        Kind::Binary => project
            .replace_common_binary_template(object, previous, data, output)
            .map(|value| json!(value))
            .map_err(object_failure),
        Kind::Spreadsheet => project
            .replace_common_spreadsheet_template(object, previous, data, output)
            .map(|value| json!(value))
            .map_err(object_failure),
        Kind::DataProcessorSpreadsheet => project
            .replace_data_processor_spreadsheet_template(object, previous, data, output)
            .map(|value| json!(value))
            .map_err(object_failure),
        Kind::ExternalSpreadsheetCreate
        | Kind::ExternalTextCreate
        | Kind::ExternalBinaryCreate
        | Kind::ExternalHtmlCreate
        | Kind::HtmlPageAdd => Err((kind.invalid(), false)),
        Kind::ExternalSpreadsheet => project
            .replace_external_spreadsheet_template(object, previous, data, output)
            .map(|value| json!(value))
            .map_err(object_failure),
        Kind::ReportSpreadsheet => project
            .replace_report_spreadsheet_template(object, previous, data, output)
            .map(|value| json!(value))
            .map_err(object_failure),
        Kind::DocumentSpreadsheet => project
            .replace_document_spreadsheet_template(object, previous, data, output)
            .map(|value| json!(value))
            .map_err(object_failure),
        Kind::ExternalText => project
            .replace_external_text_template(object, previous, data, output)
            .map(|value| json!(value))
            .map_err(object_failure),
        Kind::DocumentText => project
            .replace_document_text_template(object, previous, data, output)
            .map(|value| json!(value))
            .map_err(object_failure),
        Kind::ReportText => project
            .replace_report_text_template(object, previous, data, output)
            .map(|result| json!(result))
            .map_err(object_failure),
        Kind::DataProcessorText => project
            .replace_data_processor_text_template(object, previous, data, output)
            .map(|value| json!(value))
            .map_err(object_failure),
        Kind::Text => project
            .replace_common_text_template(object, previous, data, output)
            .map(|value| json!(value))
            .map_err(object_failure),
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum Kind {
    Wsdl,
    Picture,
    Text,
    DocumentText,
    DataProcessorText,
    ReportText,
    ReportBinary,
    Html,
    Binary,
    DocumentBinary,
    DataProcessorBinary,
    Spreadsheet,
    DocumentSpreadsheet,
    ReportSpreadsheet,
    DataProcessorSpreadsheet,
    ExternalSpreadsheet,
    ExternalSpreadsheetCreate,
    ExternalText,
    ExternalTextCreate,
    ExternalBinary,
    ExternalBinaryCreate,
    ExternalHtml,
    DataProcessorHtml,
    ExternalHtmlCreate,
    HtmlPageAdd,
}
#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum Action {
    Info,
    Languages,
    Begin,
    Chunk,
    Preview,
    Apply,
    Close,
}

impl Kind {
    pub(super) const fn api_minor(self) -> u32 {
        match self {
            Self::Wsdl => 69,
            Self::Picture => 70,
            Self::Text => 71,
            Self::Html => 72,
            Self::Binary => 74,
            Self::Spreadsheet => 80,
            Self::DocumentSpreadsheet => 84,
            Self::ReportSpreadsheet => 89,
            Self::DataProcessorSpreadsheet => 91,
            Self::ExternalSpreadsheet => 93,
            Self::ExternalSpreadsheetCreate => 94,
            Self::ExternalText => 95,
            Self::ExternalTextCreate => 96,
            Self::ExternalBinary => 97,
            Self::ExternalBinaryCreate => 98,
            Self::ExternalHtml => 99,
            Self::DataProcessorHtml => 108,
            Self::ExternalHtmlCreate => 100,
            Self::HtmlPageAdd => 101,
            Self::DocumentText => 102,
            Self::DataProcessorText => 105,
            Self::ReportText => 110,
            Self::ReportBinary => 111,
            Self::DocumentBinary => 103,
            Self::DataProcessorBinary => 107,
        }
    }

    const fn max_bytes(self) -> usize {
        match self {
            Self::Wsdl => MAX_WSDL_BYTES,
            Self::Picture => MAX_COMMON_PNG_BYTES,
            Self::Text
            | Self::DocumentText
            | Self::DataProcessorText
            | Self::ReportText
            | Self::Html
            | Self::ExternalHtml
            | Self::DataProcessorHtml
            | Self::ExternalHtmlCreate
            | Self::HtmlPageAdd
            | Self::ExternalText
            | Self::ExternalTextCreate => MAX_COMMON_TEMPLATE_TEXT_BYTES,
            Self::Binary
            | Self::DocumentBinary
            | Self::DataProcessorBinary
            | Self::ReportBinary
            | Self::ExternalBinary
            | Self::ExternalBinaryCreate => MAX_COMMON_TEMPLATE_BINARY_BYTES,
            Self::Spreadsheet
            | Self::DocumentSpreadsheet
            | Self::ReportSpreadsheet
            | Self::DataProcessorSpreadsheet
            | Self::ExternalSpreadsheet
            | Self::ExternalSpreadsheetCreate => MAX_COMMON_SPREADSHEET_BYTES,
        }
    }
    fn validate_destination(self, args: &Value) -> Result<bool, Value> {
        let creation = args.get("name").is_some();
        if (matches!(
            self,
            Self::ExternalSpreadsheet
                | Self::ExternalText
                | Self::ExternalBinary
                | Self::ExternalHtml
                | Self::HtmlPageAdd
        ) && creation)
            || (matches!(
                self,
                Self::ExternalSpreadsheetCreate
                    | Self::ExternalTextCreate
                    | Self::ExternalBinaryCreate
                    | Self::ExternalHtmlCreate
            ) && !creation)
            || (args.get("externalObject").is_some()
                && !matches!(
                    self,
                    Self::ExternalSpreadsheetCreate
                        | Self::ExternalTextCreate
                        | Self::ExternalBinaryCreate
                        | Self::ExternalHtmlCreate
                ))
            || (self == Self::ExternalHtmlCreate
                && (args.get("languageObject").is_some() || args["language"] != "ru"))
            || (args.get("document").is_some()
                && (!matches!(
                    self,
                    Self::DocumentSpreadsheet | Self::DocumentText | Self::DocumentBinary
                ) || !creation))
            || (args.get("report").is_some()
                && (!matches!(
                    self,
                    Self::ReportSpreadsheet | Self::ReportText | Self::ReportBinary
                ) || !creation))
            || (args.get("dataProcessor").is_some()
                && (!matches!(
                    self,
                    Self::DataProcessorSpreadsheet
                        | Self::DataProcessorText
                        | Self::DataProcessorBinary
                        | Self::DataProcessorHtml
                ) || !creation))
            || (matches!(
                self,
                Self::Binary
                    | Self::DocumentBinary
                    | Self::DataProcessorBinary
                    | Self::ReportBinary
                    | Self::Spreadsheet
                    | Self::DocumentSpreadsheet
                    | Self::ReportSpreadsheet
                    | Self::DataProcessorSpreadsheet
                    | Self::ExternalSpreadsheet
                    | Self::ExternalSpreadsheetCreate
                    | Self::DocumentText
                    | Self::DataProcessorText
                    | Self::ReportText
                    | Self::ExternalText
                    | Self::ExternalTextCreate
                    | Self::ExternalBinary
                    | Self::ExternalBinaryCreate
            ) && (args.get("language").is_some() || args.get("languageObject").is_some()))
        {
            return Err(self.invalid());
        }
        Ok(creation)
    }

    fn replacement_language(self, args: &Value) -> Result<Option<&str>, Value> {
        match self {
            Self::ExternalHtml | Self::DataProcessorHtml
                if args.get("languageObject").is_some() =>
            {
                Err(self.invalid())
            }
            Self::Html | Self::ExternalHtml | Self::DataProcessorHtml => {
                string(args, "language").map(Some)
            }
            _ => Ok(None),
        }
    }

    fn invalid(self) -> Value {
        let code = match self {
            Self::Wsdl => "wsdl_upload_invalid",
            Self::Picture => "picture_upload_invalid",
            Self::Text
            | Self::DocumentText
            | Self::DataProcessorText
            | Self::ReportText
            | Self::Html
            | Self::ExternalHtml
            | Self::DataProcessorHtml
            | Self::ExternalHtmlCreate
            | Self::HtmlPageAdd
            | Self::Binary
            | Self::DocumentBinary
            | Self::DataProcessorBinary
            | Self::ReportBinary
            | Self::Spreadsheet
            | Self::DocumentSpreadsheet
            | Self::ReportSpreadsheet
            | Self::DataProcessorSpreadsheet
            | Self::ExternalSpreadsheet
            | Self::ExternalSpreadsheetCreate
            | Self::ExternalText
            | Self::ExternalTextCreate
            | Self::ExternalBinary
            | Self::ExternalBinaryCreate => "template_upload_invalid",
        };
        domain(code, json!({}))
    }
    fn stale(self) -> Value {
        let code = match self {
            Self::Wsdl => "wsdl_upload_stale",
            Self::Picture => "picture_upload_stale",
            Self::Text
            | Self::DocumentText
            | Self::DataProcessorText
            | Self::ReportText
            | Self::Html
            | Self::ExternalHtml
            | Self::DataProcessorHtml
            | Self::ExternalHtmlCreate
            | Self::HtmlPageAdd
            | Self::Binary
            | Self::DocumentBinary
            | Self::DataProcessorBinary
            | Self::ReportBinary
            | Self::Spreadsheet
            | Self::DocumentSpreadsheet
            | Self::ReportSpreadsheet
            | Self::DataProcessorSpreadsheet
            | Self::ExternalSpreadsheet
            | Self::ExternalSpreadsheetCreate
            | Self::ExternalText
            | Self::ExternalTextCreate
            | Self::ExternalBinary
            | Self::ExternalBinaryCreate => "template_upload_stale",
        };
        domain(code, json!({}))
    }
}

pub(super) fn advertise(minor: u32, result: &mut Value) {
    if minor >= 111 {
        result["reportBinaryTemplateCreate"] = json!(true);
    }
    if minor >= 110 {
        result["reportTextTemplateCreate"] = json!(true);
    }
    if minor >= 109 {
        result["dataProcessorHtmlTemplateCreate"] = json!(true);
    }
    if minor >= 107 {
        result["dataProcessorBinaryTemplateCreate"] = json!(true);
    }
    if minor >= 106 {
        result["dataProcessorTextTemplateCreate"] = json!(true);
    }
    if minor >= 104 {
        result["documentTextTemplateCreate"] = json!(true);
        result["documentBinaryTemplateCreate"] = json!(true);
    }
    if minor >= 92 {
        result["externalSpreadsheetCellEditing"] = json!(true);
    }
    if minor >= 90 {
        result["dataProcessorSpreadsheetCellEditing"] = json!(true);
    }
    if minor >= 88 {
        result["reportSpreadsheetCellEditing"] = json!(true);
    }
    if minor >= 87 {
        result["documentSpreadsheetCellEditing"] = json!(true);
    }
    if minor >= 86 {
        result["roleRightsEditor"] = json!(true);
    }
    if minor >= 85 {
        result["documentSpreadsheetTemplateCreate"] = json!(true);
    }
    if minor >= 83 {
        result["spreadsheetCells"] = json!(true);
    }
    if minor >= 82 {
        result["spreadsheetCellEditing"] = json!(true);
    }
    if minor >= 81 {
        result["spreadsheetTemplateCreate"] = json!(true);
    }
    if minor >= 75 {
        result["binaryTemplateCreate"] = json!(true);
    }
    if minor >= 73 {
        result["htmlTemplateCreate"] = json!(true);
    }
    for (kind, key) in [
        (Kind::Wsdl, "wsImport"),
        (Kind::Picture, "pictureImport"),
        (Kind::Text, "textTemplateImport"),
        (Kind::DocumentText, "documentTextTemplateImport"),
        (Kind::DataProcessorText, "dataProcessorTextTemplateImport"),
        (Kind::ReportText, "reportTextTemplateImport"),
        (Kind::ReportBinary, "reportBinaryTemplateImport"),
        (Kind::Html, "htmlTemplateImport"),
        (Kind::Binary, "binaryTemplateImport"),
        (Kind::DocumentBinary, "documentBinaryTemplateImport"),
        (
            Kind::DataProcessorBinary,
            "dataProcessorBinaryTemplateImport",
        ),
        (Kind::Spreadsheet, "spreadsheetTemplateImport"),
        (
            Kind::DocumentSpreadsheet,
            "documentSpreadsheetTemplateImport",
        ),
        (Kind::ReportSpreadsheet, "reportSpreadsheetTemplateImport"),
        (
            Kind::DataProcessorSpreadsheet,
            "dataProcessorSpreadsheetTemplateImport",
        ),
        (
            Kind::ExternalSpreadsheet,
            "externalSpreadsheetTemplateImport",
        ),
        (
            Kind::ExternalSpreadsheetCreate,
            "externalSpreadsheetTemplateCreate",
        ),
        (Kind::ExternalText, "externalTextTemplateImport"),
        (Kind::ExternalTextCreate, "externalTextTemplateCreate"),
        (Kind::ExternalBinary, "externalBinaryTemplateImport"),
        (Kind::ExternalBinaryCreate, "externalBinaryTemplateCreate"),
        (Kind::ExternalHtml, "externalHtmlTemplateImport"),
        (Kind::DataProcessorHtml, "dataProcessorHtmlTemplateImport"),
        (Kind::ExternalHtmlCreate, "externalHtmlTemplateCreate"),
        (Kind::HtmlPageAdd, "htmlPageAdd"),
    ] {
        if minor >= kind.api_minor() {
            result[key] = json!({"maxBytes":kind.max_bytes(),"chunkBytes":CHUNK_BYTES});
        }
    }
}

pub(super) fn method(name: &str) -> Option<(Kind, Action)> {
    use Action::{Apply, Begin, Chunk, Close, Info, Preview};
    use Kind::{
        Binary, DataProcessorSpreadsheet, ExternalBinary, ExternalBinaryCreate,
        ExternalSpreadsheet, ExternalSpreadsheetCreate, ExternalText, ExternalTextCreate, Picture,
        ReportSpreadsheet, Spreadsheet, Text, Wsdl,
    };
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
        "metadata/reportSpreadsheetTemplate" => (ReportSpreadsheet, Info),
        "metadata/reportSpreadsheetTemplateImportBegin" => (ReportSpreadsheet, Begin),
        "metadata/reportSpreadsheetTemplateImportChunk" => (ReportSpreadsheet, Chunk),
        "metadata/reportSpreadsheetTemplateImportPreview" => (ReportSpreadsheet, Preview),
        "metadata/reportSpreadsheetTemplateImportApply" => (ReportSpreadsheet, Apply),
        "metadata/reportSpreadsheetTemplateImportClose" => (ReportSpreadsheet, Close),
        "metadata/dataProcessorSpreadsheetTemplate" => (DataProcessorSpreadsheet, Info),
        "metadata/dataProcessorSpreadsheetTemplateImportBegin" => (DataProcessorSpreadsheet, Begin),
        "metadata/dataProcessorSpreadsheetTemplateImportChunk" => (DataProcessorSpreadsheet, Chunk),
        "metadata/dataProcessorSpreadsheetTemplateImportPreview" => {
            (DataProcessorSpreadsheet, Preview)
        }
        "metadata/dataProcessorSpreadsheetTemplateImportApply" => (DataProcessorSpreadsheet, Apply),
        "metadata/dataProcessorSpreadsheetTemplateImportClose" => (DataProcessorSpreadsheet, Close),
        "metadata/externalSpreadsheetTemplate" => (ExternalSpreadsheet, Info),
        "metadata/externalSpreadsheetTemplateImportBegin" => (ExternalSpreadsheet, Begin),
        "metadata/externalSpreadsheetTemplateImportChunk" => (ExternalSpreadsheet, Chunk),
        "metadata/externalSpreadsheetTemplateImportPreview" => (ExternalSpreadsheet, Preview),
        "metadata/externalSpreadsheetTemplateImportApply" => (ExternalSpreadsheet, Apply),
        "metadata/externalSpreadsheetTemplateImportClose" => (ExternalSpreadsheet, Close),
        "metadata/externalSpreadsheetTemplateCreateBegin" => (ExternalSpreadsheetCreate, Begin),
        "metadata/externalSpreadsheetTemplateCreateChunk" => (ExternalSpreadsheetCreate, Chunk),
        "metadata/externalSpreadsheetTemplateCreatePreview" => (ExternalSpreadsheetCreate, Preview),
        "metadata/externalSpreadsheetTemplateCreateApply" => (ExternalSpreadsheetCreate, Apply),
        "metadata/externalSpreadsheetTemplateCreateClose" => (ExternalSpreadsheetCreate, Close),
        "metadata/commonSpreadsheetTemplate" => (Spreadsheet, Info),
        "metadata/spreadsheetTemplateImportBegin" => (Spreadsheet, Begin),
        "metadata/spreadsheetTemplateImportChunk" => (Spreadsheet, Chunk),
        "metadata/spreadsheetTemplateImportPreview" => (Spreadsheet, Preview),
        "metadata/spreadsheetTemplateImportApply" => (Spreadsheet, Apply),
        "metadata/spreadsheetTemplateImportClose" => (Spreadsheet, Close),
        "metadata/commonBinaryTemplate" => (Binary, Info),
        "metadata/externalBinaryTemplate" => (ExternalBinary, Info),
        "metadata/externalBinaryTemplateImportBegin" => (ExternalBinary, Begin),
        "metadata/externalBinaryTemplateImportChunk" => (ExternalBinary, Chunk),
        "metadata/externalBinaryTemplateImportPreview" => (ExternalBinary, Preview),
        "metadata/externalBinaryTemplateImportApply" => (ExternalBinary, Apply),
        "metadata/externalBinaryTemplateImportClose" => (ExternalBinary, Close),
        "metadata/externalBinaryTemplateCreateBegin" => (ExternalBinaryCreate, Begin),
        "metadata/externalBinaryTemplateCreateChunk" => (ExternalBinaryCreate, Chunk),
        "metadata/externalBinaryTemplateCreatePreview" => (ExternalBinaryCreate, Preview),
        "metadata/externalBinaryTemplateCreateApply" => (ExternalBinaryCreate, Apply),
        "metadata/externalBinaryTemplateCreateClose" => (ExternalBinaryCreate, Close),
        "metadata/binaryTemplateImportBegin" => (Binary, Begin),
        "metadata/binaryTemplateImportChunk" => (Binary, Chunk),
        "metadata/binaryTemplateImportPreview" => (Binary, Preview),
        "metadata/binaryTemplateImportApply" => (Binary, Apply),
        "metadata/binaryTemplateImportClose" => (Binary, Close),
        "metadata/commonTextTemplate" => (Text, Info),
        "metadata/externalTextTemplate" => (ExternalText, Info),
        "metadata/externalTextTemplateImportBegin" => (ExternalText, Begin),
        "metadata/externalTextTemplateImportChunk" => (ExternalText, Chunk),
        "metadata/externalTextTemplateImportPreview" => (ExternalText, Preview),
        "metadata/externalTextTemplateImportApply" => (ExternalText, Apply),
        "metadata/externalTextTemplateImportClose" => (ExternalText, Close),
        "metadata/externalTextTemplateCreateBegin" => (ExternalTextCreate, Begin),
        "metadata/externalTextTemplateCreateChunk" => (ExternalTextCreate, Chunk),
        "metadata/externalTextTemplateCreatePreview" => (ExternalTextCreate, Preview),
        "metadata/externalTextTemplateCreateApply" => (ExternalTextCreate, Apply),
        "metadata/externalTextTemplateCreateClose" => (ExternalTextCreate, Close),
        "metadata/textTemplateImportBegin" => (Text, Begin),
        "metadata/textTemplateImportChunk" => (Text, Chunk),
        "metadata/textTemplateImportPreview" => (Text, Preview),
        "metadata/textTemplateImportApply" => (Text, Apply),
        "metadata/textTemplateImportClose" => (Text, Close),
        _ => return nested_template_method(name).or_else(|| html_method(name)),
    })
}

fn nested_template_method(name: &str) -> Option<(Kind, Action)> {
    let (kind, suffix) = [
        ("metadata/documentBinaryTemplate", Kind::DocumentBinary),
        (
            "metadata/dataProcessorBinaryTemplate",
            Kind::DataProcessorBinary,
        ),
        ("metadata/documentTextTemplate", Kind::DocumentText),
        ("metadata/reportTextTemplate", Kind::ReportText),
        ("metadata/reportBinaryTemplate", Kind::ReportBinary),
        (
            "metadata/dataProcessorTextTemplate",
            Kind::DataProcessorText,
        ),
        (
            "metadata/documentSpreadsheetTemplate",
            Kind::DocumentSpreadsheet,
        ),
    ]
    .into_iter()
    .find_map(|(prefix, kind)| name.strip_prefix(prefix).map(|suffix| (kind, suffix)))?;
    let action = match suffix {
        "" => Action::Info,
        "ImportBegin" => Action::Begin,
        "ImportChunk" => Action::Chunk,
        "ImportPreview" => Action::Preview,
        "ImportApply" => Action::Apply,
        "ImportClose" => Action::Close,
        _ => return None,
    };
    Some((kind, action))
}

fn html_method(name: &str) -> Option<(Kind, Action)> {
    use Action::{Apply, Begin, Chunk, Close, Info, Languages, Preview};
    use Kind::{DataProcessorHtml, ExternalHtml, ExternalHtmlCreate, Html, HtmlPageAdd};
    Some(match name {
        "metadata/commonHtmlTemplate" => (Html, Info),
        "metadata/externalHtmlTemplate" => (ExternalHtml, Info),
        "metadata/dataProcessorHtmlTemplate" => (DataProcessorHtml, Info),
        "metadata/htmlPageAddInfo" => (HtmlPageAdd, Info),
        "metadata/htmlPageAddBegin" => (HtmlPageAdd, Begin),
        "metadata/htmlPageAddChunk" => (HtmlPageAdd, Chunk),
        "metadata/htmlPageAddPreview" => (HtmlPageAdd, Preview),
        "metadata/htmlPageAddApply" => (HtmlPageAdd, Apply),
        "metadata/htmlPageAddClose" => (HtmlPageAdd, Close),
        "metadata/externalHtmlTemplateCreateBegin" => (ExternalHtmlCreate, Begin),
        "metadata/externalHtmlTemplateCreateChunk" => (ExternalHtmlCreate, Chunk),
        "metadata/externalHtmlTemplateCreatePreview" => (ExternalHtmlCreate, Preview),
        "metadata/externalHtmlTemplateCreateApply" => (ExternalHtmlCreate, Apply),
        "metadata/externalHtmlTemplateCreateClose" => (ExternalHtmlCreate, Close),
        "metadata/externalHtmlTemplateImportBegin" => (ExternalHtml, Begin),
        "metadata/dataProcessorHtmlTemplateImportBegin" => (DataProcessorHtml, Begin),
        "metadata/externalHtmlTemplateImportChunk" => (ExternalHtml, Chunk),
        "metadata/dataProcessorHtmlTemplateImportChunk" => (DataProcessorHtml, Chunk),
        "metadata/externalHtmlTemplateImportPreview" => (ExternalHtml, Preview),
        "metadata/dataProcessorHtmlTemplateImportPreview" => (DataProcessorHtml, Preview),
        "metadata/externalHtmlTemplateImportApply" => (ExternalHtml, Apply),
        "metadata/dataProcessorHtmlTemplateImportApply" => (DataProcessorHtml, Apply),
        "metadata/externalHtmlTemplateImportClose" => (ExternalHtml, Close),
        "metadata/dataProcessorHtmlTemplateImportClose" => (DataProcessorHtml, Close),
        "metadata/htmlTemplateCreateLanguages" => (Html, Languages),
        "metadata/htmlTemplateImportBegin" => (Html, Begin),
        "metadata/htmlTemplateImportChunk" => (Html, Chunk),
        "metadata/htmlTemplateImportPreview" => (Html, Preview),
        "metadata/htmlTemplateImportApply" => (Html, Apply),
        "metadata/htmlTemplateImportClose" => (Html, Close),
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
            Action::Languages => project
                .html_creation_languages()
                .map(|languages| json!({"languages":languages}))
                .map_err(super::authoring::object_failure),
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
        let creation = kind.validate_destination(args)?;
        let digest = string(args, "digest")?;
        let bytes: usize = params::decode(&args["bytes"])?;
        if bytes == 0 || bytes > kind.max_bytes() || !hash(digest) {
            return Err(kind.invalid());
        }
        let target = if kind == Kind::HtmlPageAdd {
            begin_html_page_add(project, kind, args)?
        } else if matches!(
            kind,
            Kind::Text
                | Kind::Html
                | Kind::DataProcessorHtml
                | Kind::Binary
                | Kind::Spreadsheet
                | Kind::DocumentSpreadsheet
                | Kind::DocumentText
                | Kind::DocumentBinary
                | Kind::DataProcessorBinary
                | Kind::ReportBinary
                | Kind::ReportSpreadsheet
                | Kind::DataProcessorSpreadsheet
                | Kind::DataProcessorText
                | Kind::ReportText
                | Kind::ExternalSpreadsheetCreate
                | Kind::ExternalTextCreate
                | Kind::ExternalBinaryCreate
                | Kind::ExternalHtmlCreate
        ) && creation
        {
            if args.get("objectId").is_some() || args.get("snapshot").is_some() {
                return Err(kind.invalid());
            }
            let name = string(args, "name")?;
            if name.is_empty() || name.len() > 512 {
                return Err(kind.invalid());
            }
            let language = if matches!(kind, Kind::Html | Kind::DataProcessorHtml) {
                let object: ObjectId = params::decode(&args["languageObject"])?;
                let code = string(args, "language")?;
                let entries = project
                    .html_creation_languages()
                    .map_err(super::authoring::object_failure)?;
                if !entries
                    .iter()
                    .any(|entry| entry.object == object && entry.code == code)
                {
                    return Err(kind.stale());
                }
                Some(HtmlTarget {
                    object,
                    code: code.into(),
                })
            } else {
                None
            };
            Target::NewTemplate {
                name: name.into(),
                parent: creation_parent(kind, args)?,
                language,
                prepared: None,
            }
        } else {
            let object: ObjectId = params::decode(&args["objectId"])?;
            let expected = string(args, "snapshot")?;
            let language = kind.replacement_language(args)?;
            let (snapshot, writable) = existing_state(kind, project, &object, language)?;
            if !writable {
                return Err(domain("property_read_only", json!({})));
            }
            if snapshot != expected {
                return Err(kind.stale());
            }
            Target::Existing {
                object,
                previous: snapshot,
                language: language.map(str::to_owned),
            }
        };
        self.serial = self.serial.checked_add(1).ok_or_else(|| error(-32603))?;
        let token = self.serial.to_string();
        self.upload = Some(Upload {
            token: token.clone(),
            project: project_id.into(),
            generation: project.generation(),
            target,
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
        let mut upload = self.upload.take().ok_or_else(|| error(-32603))?;
        let result = upload.edit(project, Some(output));
        if project.generation() != generation || matches!(&result, Err((_, true))) {
            state.refresh = result.is_err();
            metadata::changed(session, state, project, Value::Null, events)?;
            Server::progress_event(session, state, project, events);
        }
        result.map_err(|(error, _)| error)
    }
}

fn begin_html_page_add(
    project: &ProjectSession,
    kind: Kind,
    args: &Value,
) -> Result<Target, Value> {
    let object = params::decode(&args["objectId"])?;
    let language = params::decode(&args["languageObject"])?;
    let code = string(args, "language")?;
    let expected = string(args, "snapshot")?;
    let state = project
        .common_html_page_add_state(&object)
        .map_err(super::authoring::object_failure)?;
    if !state.writable {
        return Err(domain("property_read_only", json!({})));
    }
    if expected != state.snapshot
        || !state
            .languages
            .iter()
            .any(|entry| entry.object == language && entry.code == code)
    {
        return Err(kind.stale());
    }
    Ok(Target::NewHtmlPage {
        object,
        language,
        previous: state.snapshot,
    })
}

fn creation_parent(kind: Kind, args: &Value) -> Result<Option<ObjectId>, Value> {
    let field = match kind {
        Kind::DocumentSpreadsheet | Kind::DocumentText | Kind::DocumentBinary => "document",
        Kind::ReportSpreadsheet | Kind::ReportText | Kind::ReportBinary => "report",
        Kind::DataProcessorSpreadsheet
        | Kind::DataProcessorText
        | Kind::DataProcessorBinary
        | Kind::DataProcessorHtml => "dataProcessor",
        Kind::ExternalSpreadsheetCreate
        | Kind::ExternalTextCreate
        | Kind::ExternalBinaryCreate
        | Kind::ExternalHtmlCreate => "externalObject",
        _ => return Ok(None),
    };
    params::decode(&args[field]).map(Some)
}

fn existing_state(
    kind: Kind,
    project: &ProjectSession,
    object: &ObjectId,
    language: Option<&str>,
) -> Result<(String, bool), Value> {
    Ok(match kind {
        Kind::HtmlPageAdd => return Err(kind.invalid()),
        Kind::ExternalSpreadsheetCreate
        | Kind::ExternalTextCreate
        | Kind::ExternalBinaryCreate
        | Kind::ExternalHtmlCreate => {
            return Err(kind.invalid());
        }
        Kind::Wsdl => {
            let owner = project.ws_reference(object).map_err(failure)?;
            (owner.snapshot, owner.writable)
        }
        Kind::Picture => {
            let owner = project
                .common_picture_state(object)
                .map_err(super::authoring::object_failure)?;
            (owner.snapshot, owner.writable)
        }
        Kind::Html | Kind::ExternalHtml | Kind::DataProcessorHtml => {
            let owner = html_template_page(
                kind,
                project,
                object,
                language.ok_or_else(|| kind.invalid())?,
            )?;
            (owner.page.snapshot, owner.page.writable)
        }
        Kind::Binary
        | Kind::DocumentBinary
        | Kind::DataProcessorBinary
        | Kind::ReportBinary
        | Kind::ExternalBinary => {
            let owner = binary_template_state(kind, project, object)?;
            (owner.snapshot, owner.writable)
        }
        Kind::Text
        | Kind::DocumentText
        | Kind::DataProcessorText
        | Kind::ReportText
        | Kind::ExternalText
        | Kind::Spreadsheet
        | Kind::DocumentSpreadsheet
        | Kind::ReportSpreadsheet
        | Kind::DataProcessorSpreadsheet
        | Kind::ExternalSpreadsheet => {
            let owner = text_template_state(kind, project, object)?;
            (owner.snapshot, owner.writable)
        }
    })
}

fn html_template_page(
    kind: Kind,
    project: &ProjectSession,
    object: &ObjectId,
    language: &str,
) -> Result<eska_project_core::project::metadata_workspace::CommonHtmlTemplateState, Value> {
    match kind {
        Kind::ExternalHtml => project.external_html_template(object, language),
        Kind::DataProcessorHtml => project.data_processor_html_template(object, language),
        _ => project.common_html_template(object, language),
    }
    .map_err(super::authoring::object_failure)
}

fn binary_template_state(
    kind: Kind,
    project: &ProjectSession,
    object: &ObjectId,
) -> Result<eska_project_core::project::metadata_workspace::CommonBinaryTemplateState, Value> {
    match kind {
        Kind::DocumentBinary => project.document_binary_template(object),
        Kind::DataProcessorBinary => project.data_processor_binary_template(object),
        Kind::ReportBinary => project.report_binary_template(object),
        Kind::ExternalBinary => project.external_binary_template(object),
        _ => project.common_binary_template(object),
    }
    .map_err(super::authoring::object_failure)
}

fn text_template_state(
    kind: Kind,
    project: &ProjectSession,
    object: &ObjectId,
) -> Result<CommonTextTemplateState, Value> {
    match kind {
        Kind::Text => project.common_text_template(object),
        Kind::DocumentText => project.document_text_template(object),
        Kind::DataProcessorText => project.data_processor_text_template(object),
        Kind::ReportText => project.report_text_template(object),
        Kind::ExternalText => project.external_text_template(object),
        Kind::Spreadsheet => project.common_spreadsheet_template(object),
        Kind::DocumentSpreadsheet => project.document_spreadsheet_template(object),
        Kind::ReportSpreadsheet => project.report_spreadsheet_template(object),
        Kind::DataProcessorSpreadsheet => project.data_processor_spreadsheet_template(object),
        Kind::ExternalSpreadsheet => project.external_spreadsheet_template(object),
        _ => return Err(kind.invalid()),
    }
    .map_err(super::authoring::object_failure)
}

fn object_failure(error: ObjectError) -> (Value, bool) {
    let committed = matches!(&error, ObjectError::Committed(_));
    (super::authoring::object_failure(error), committed)
}

fn info(kind: Kind, project: &ProjectSession, args: &Value) -> Result<Value, Value> {
    let object = params::decode(&args["objectId"])?;
    match kind {
        Kind::HtmlPageAdd => project
            .common_html_page_add_state(&object)
            .map(|state| json!(state))
            .map_err(super::authoring::object_failure),
        Kind::ExternalSpreadsheetCreate
        | Kind::ExternalTextCreate
        | Kind::ExternalBinaryCreate
        | Kind::ExternalHtmlCreate => Err(kind.invalid()),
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
        Kind::Html | Kind::ExternalHtml | Kind::DataProcessorHtml => {
            if args.get("language").is_none() {
                let languages = match kind {
                    Kind::ExternalHtml => project.external_html_template_languages(&object),
                    Kind::DataProcessorHtml => {
                        project.data_processor_html_template_languages(&object)
                    }
                    _ => project.common_html_template_languages(&object),
                }
                .map_err(super::authoring::object_failure)?;
                return Ok(json!({"languages": languages}));
            }
            let owner = html_template_page(kind, project, &object, string(args, "language")?)?;
            let mut result = json!(owner);
            result["paths"] = json!(
                owner
                    .page
                    .source_paths
                    .iter()
                    .chain(std::iter::once(&owner.manifest))
                    .chain(owner.page.parent_descriptor.iter())
                    .map(|path| dto::path(path))
                    .collect::<Vec<_>>()
            );
            Ok(result)
        }
        Kind::Binary
        | Kind::DocumentBinary
        | Kind::DataProcessorBinary
        | Kind::ReportBinary
        | Kind::ExternalBinary => {
            let owner = binary_template_state(kind, project, &object)?;
            let mut result = json!(owner);
            let paths: Vec<_> = owner
                .source_paths
                .iter()
                .chain(owner.parent_descriptor.iter())
                .map(|path| dto::path(path))
                .collect();
            result["paths"] = json!(paths);
            Ok(result)
        }
        Kind::Text
        | Kind::DocumentText
        | Kind::DataProcessorText
        | Kind::ReportText
        | Kind::ExternalText
        | Kind::Spreadsheet
        | Kind::DocumentSpreadsheet
        | Kind::ReportSpreadsheet
        | Kind::DataProcessorSpreadsheet
        | Kind::ExternalSpreadsheet => {
            let owner = text_template_state(kind, project, &object)?;
            let paths: Vec<_> = owner
                .source_paths
                .iter()
                .chain(owner.parent_descriptor.iter())
                .map(|path| dto::path(path))
                .collect();
            let mut result = json!(owner);
            result["paths"] = json!(paths);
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
