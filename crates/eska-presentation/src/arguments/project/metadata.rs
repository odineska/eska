//! Shared project command options and help; metadata and transactions stay with their owner.

use crate::localization::{LocalizationValue, Localizer};
use clap::{Args, Subcommand, ValueEnum, builder::TypedValueParser};
use std::path::PathBuf;

mod authoring;
mod creation;
pub mod form_properties;
pub mod qualified_attribute;
mod role_rights_discovery;
pub use authoring::{
    AuthoringInput, FormSchemaArgs, FormSchemaSection, MetadataListArgs, ModuleCreateArgs,
    ObjectCopyArgs, ObjectCreateArgs, ObjectDeleteArgs, ObjectSchemaArgs,
};
pub use creation::{AddArgs, CreationKind, CreationSchemaArgs, CreationTypeArgs, DateFractions};
pub use eska_project_core::project::metadata_workspace::{
    role_rights_request_schemas, spreadsheet_authoring_schema, spreadsheet_edit_schema,
    spreadsheet_full_schema, spreadsheet_read_schema, spreadsheet_static_schema,
};
pub use role_rights_discovery::{valid_role_rights_pair, valid_role_rights_request};

/// Bounds for the JSON body read by the metadata CLI, after Tools removes its arguments.
pub const REQUEST_LIMIT_BYTES: u64 = 1024 * 1024;
/// Saved authoring plans include display data for all affected files.
pub const AUTHORING_PLAN_LIMIT_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug, Args)]
pub struct MetadataArgs {
    #[command(subcommand)]
    pub command: MetadataCommand,
    #[arg(short = 'p', long, global = true)]
    pub project: Option<String>,
    #[arg(long, global = true, value_enum)]
    pub format: Option<OutputFormat>,
    #[arg(short, long, action = clap::ArgAction::Help)]
    pub help: Option<bool>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
pub enum OutputFormat {
    Human,
    Json,
}

#[derive(Debug, Subcommand)]
pub enum MetadataCommand {
    #[command(disable_help_flag = true)]
    Create(ObjectCreateArgs),
    #[command(disable_help_flag = true)]
    CreateModule(ModuleCreateArgs),
    #[command(disable_help_flag = true)]
    Copy(ObjectCopyArgs),
    #[command(disable_help_flag = true)]
    Delete(ObjectDeleteArgs),
    #[command(disable_help_flag = true)]
    ObjectSchema(ObjectSchemaArgs),
    #[command(disable_help_flag = true)]
    FormSchema(FormSchemaArgs),
    #[command(disable_help_flag = true)]
    FormProperties(form_properties::Args),
    #[command(disable_help_flag = true)]
    FormEdit(AuthoringInput),
    #[command(disable_help_flag = true)]
    Recover(InputArgs),
    #[command(disable_help_flag = true)]
    List(MetadataListArgs),
    #[command(disable_help_flag = true)]
    Add(Box<AddArgs>),
    #[command(disable_help_flag = true)]
    CreateSchema(CreationSchemaArgs),
    #[command(disable_help_flag = true)]
    Inspect(PropertyInspectArgs),
    #[command(disable_help_flag = true)]
    XdtoTypes(InspectArgs),
    #[command(disable_help_flag = true)]
    WsReference(InspectArgs),
    #[command(disable_help_flag = true)]
    RoleRights(RoleRightsArgs),
    #[command(disable_help_flag = true)]
    RoleDirectRelations(RoleDirectRelationsArgs),
    #[command(disable_help_flag = true)]
    RoleRightsPreview(RoleRightsInputArgs),
    #[command(disable_help_flag = true)]
    RoleRightsApply(RoleRightsInputArgs),
    #[command(disable_help_flag = true)]
    RoleRestrictionPreview(InputArgs),
    #[command(disable_help_flag = true)]
    RoleRestrictionApply(InputArgs),
    #[command(disable_help_flag = true)]
    StyleColorOverride(StyleColorOverrideArgs),
    #[command(disable_help_flag = true)]
    StyleColorOverridePreview(InputArgs),
    #[command(disable_help_flag = true)]
    StyleColorOverrideApply(InputArgs),
    #[command(disable_help_flag = true)]
    StyleFontHeightOverride(StyleColorOverrideArgs),
    #[command(disable_help_flag = true)]
    StyleFontHeightOverridePreview(InputArgs),
    #[command(disable_help_flag = true)]
    StyleFontHeightOverrideApply(InputArgs),
    #[command(disable_help_flag = true)]
    CommonPicture(InspectArgs),
    #[command(disable_help_flag = true)]
    CommonPicturePreview(CommonPictureInput),
    #[command(disable_help_flag = true)]
    CommonPictureApply(CommonPictureInput),
    #[command(disable_help_flag = true)]
    CommonBinaryTemplate(InspectArgs),
    #[command(disable_help_flag = true)]
    SpreadsheetRead(InputArgs),
    #[command(disable_help_flag = true)]
    SpreadsheetCompare(InputArgs),
    #[command(disable_help_flag = true)]
    SpreadsheetPreview(InputArgs),
    #[command(disable_help_flag = true)]
    SpreadsheetApply(InputArgs),
    #[command(disable_help_flag = true)]
    SpreadsheetCreatePreview(InputArgs),
    #[command(disable_help_flag = true)]
    SpreadsheetCreateApply(InputArgs),
    #[command(disable_help_flag = true)]
    CommonSpreadsheetCells(InputArgs),
    #[command(disable_help_flag = true)]
    CommonSpreadsheetCell(InputArgs),
    #[command(disable_help_flag = true)]
    CommonSpreadsheetCellPreview(InputArgs),
    #[command(disable_help_flag = true)]
    CommonSpreadsheetCellApply(InputArgs),
    #[command(disable_help_flag = true)]
    DocumentSpreadsheetCells(InputArgs),
    #[command(disable_help_flag = true)]
    DocumentSpreadsheetCell(InputArgs),
    #[command(disable_help_flag = true)]
    DocumentSpreadsheetCellPreview(InputArgs),
    #[command(disable_help_flag = true)]
    DocumentSpreadsheetCellApply(InputArgs),
    #[command(disable_help_flag = true)]
    ReportSpreadsheetCells(InputArgs),
    #[command(disable_help_flag = true)]
    ReportSpreadsheetCell(InputArgs),
    #[command(disable_help_flag = true)]
    ReportSpreadsheetCellPreview(InputArgs),
    #[command(disable_help_flag = true)]
    ReportSpreadsheetCellApply(InputArgs),
    #[command(disable_help_flag = true)]
    DataProcessorSpreadsheetCells(InputArgs),
    #[command(disable_help_flag = true)]
    DataProcessorSpreadsheetCell(InputArgs),
    #[command(disable_help_flag = true)]
    DataProcessorSpreadsheetCellPreview(InputArgs),
    #[command(disable_help_flag = true)]
    DataProcessorSpreadsheetCellApply(InputArgs),
    #[command(disable_help_flag = true)]
    ExternalSpreadsheetCells(InputArgs),
    #[command(disable_help_flag = true)]
    ExternalSpreadsheetCell(InputArgs),
    #[command(disable_help_flag = true)]
    ExternalSpreadsheetCellPreview(InputArgs),
    #[command(disable_help_flag = true)]
    ExternalSpreadsheetCellApply(InputArgs),
    #[command(disable_help_flag = true)]
    CommonSpreadsheetTemplate(InspectArgs),
    #[command(disable_help_flag = true)]
    DocumentSpreadsheetTemplate(InspectArgs),
    #[command(disable_help_flag = true)]
    DocumentSpreadsheetTemplatePreview(CommonTemplateFileInput),
    #[command(disable_help_flag = true)]
    DocumentSpreadsheetTemplateApply(CommonTemplateFileInput),
    #[command(disable_help_flag = true)]
    DocumentSpreadsheetTemplateCreatePreview(CommonTemplateFileInput),
    #[command(disable_help_flag = true)]
    DocumentSpreadsheetTemplateCreateApply(CommonTemplateFileInput),
    #[command(disable_help_flag = true)]
    ReportSpreadsheetTemplate(InspectArgs),
    #[command(disable_help_flag = true)]
    ReportSpreadsheetTemplatePreview(CommonTemplateFileInput),
    #[command(disable_help_flag = true)]
    ReportSpreadsheetTemplateApply(CommonTemplateFileInput),
    #[command(disable_help_flag = true)]
    ReportSpreadsheetTemplateCreatePreview(CommonTemplateFileInput),
    #[command(disable_help_flag = true)]
    ReportSpreadsheetTemplateCreateApply(CommonTemplateFileInput),
    #[command(disable_help_flag = true)]
    DataProcessorSpreadsheetTemplate(InspectArgs),
    #[command(disable_help_flag = true)]
    DataProcessorSpreadsheetTemplatePreview(CommonTemplateFileInput),
    #[command(disable_help_flag = true)]
    DataProcessorSpreadsheetTemplateApply(CommonTemplateFileInput),
    #[command(disable_help_flag = true)]
    ExternalSpreadsheetTemplate(InspectArgs),
    #[command(disable_help_flag = true)]
    ExternalSpreadsheetTemplatePreview(CommonTemplateFileInput),
    #[command(disable_help_flag = true)]
    ExternalSpreadsheetTemplateApply(CommonTemplateFileInput),
    #[command(disable_help_flag = true)]
    DataProcessorSpreadsheetTemplateCreatePreview(CommonTemplateFileInput),
    #[command(disable_help_flag = true)]
    DataProcessorSpreadsheetTemplateCreateApply(CommonTemplateFileInput),
    #[command(disable_help_flag = true)]
    ExternalSpreadsheetTemplateCreatePreview(CommonTemplateFileInput),
    #[command(disable_help_flag = true)]
    ExternalSpreadsheetTemplateCreateApply(CommonTemplateFileInput),
    #[command(disable_help_flag = true)]
    CommonSpreadsheetTemplatePreview(CommonTemplateFileInput),
    #[command(disable_help_flag = true)]
    CommonSpreadsheetTemplateApply(CommonTemplateFileInput),
    #[command(disable_help_flag = true)]
    CommonSpreadsheetTemplateCreatePreview(CommonTemplateFileInput),
    #[command(disable_help_flag = true)]
    CommonSpreadsheetTemplateCreateApply(CommonTemplateFileInput),
    #[command(disable_help_flag = true)]
    CommonBinaryTemplatePreview(CommonTemplateFileInput),
    #[command(disable_help_flag = true)]
    CommonBinaryTemplateApply(CommonTemplateFileInput),
    #[command(disable_help_flag = true)]
    CommonBinaryTemplateCreatePreview(CommonTemplateFileInput),
    #[command(disable_help_flag = true)]
    CommonBinaryTemplateCreateApply(CommonTemplateFileInput),
    #[command(disable_help_flag = true)]
    DocumentBinaryTemplate(InspectArgs),
    #[command(disable_help_flag = true)]
    DocumentBinaryTemplatePreview(CommonTemplateFileInput),
    #[command(disable_help_flag = true)]
    DocumentBinaryTemplateApply(CommonTemplateFileInput),
    #[command(disable_help_flag = true)]
    DocumentBinaryTemplateCreatePreview(CommonTemplateFileInput),
    #[command(disable_help_flag = true)]
    DocumentBinaryTemplateCreateApply(CommonTemplateFileInput),
    #[command(disable_help_flag = true)]
    DataProcessorBinaryTemplate(InspectArgs),
    #[command(disable_help_flag = true)]
    ReportBinaryTemplate(InspectArgs),
    #[command(disable_help_flag = true)]
    DataProcessorBinaryTemplatePreview(CommonTemplateFileInput),
    #[command(disable_help_flag = true)]
    ReportBinaryTemplatePreview(CommonTemplateFileInput),
    #[command(disable_help_flag = true)]
    DataProcessorBinaryTemplateApply(CommonTemplateFileInput),
    #[command(disable_help_flag = true)]
    ReportBinaryTemplateApply(CommonTemplateFileInput),
    #[command(disable_help_flag = true)]
    DataProcessorBinaryTemplateCreatePreview(CommonTemplateFileInput),
    #[command(disable_help_flag = true)]
    ReportBinaryTemplateCreatePreview(CommonTemplateFileInput),
    #[command(disable_help_flag = true)]
    DataProcessorBinaryTemplateCreateApply(CommonTemplateFileInput),
    #[command(disable_help_flag = true)]
    ReportBinaryTemplateCreateApply(CommonTemplateFileInput),
    #[command(disable_help_flag = true)]
    ExternalBinaryTemplate(InspectArgs),
    #[command(disable_help_flag = true)]
    ExternalBinaryTemplatePreview(CommonTemplateFileInput),
    #[command(disable_help_flag = true)]
    ExternalBinaryTemplateApply(CommonTemplateFileInput),
    #[command(disable_help_flag = true)]
    ExternalBinaryTemplateCreatePreview(CommonTemplateFileInput),
    #[command(disable_help_flag = true)]
    ExternalBinaryTemplateCreateApply(CommonTemplateFileInput),
    #[command(disable_help_flag = true)]
    CommonTextTemplate(InspectArgs),
    #[command(disable_help_flag = true)]
    CommonTextTemplateCreatePreview(CommonTextTemplateInput),
    #[command(disable_help_flag = true)]
    CommonTextTemplateCreateApply(CommonTextTemplateInput),
    #[command(disable_help_flag = true)]
    CommonTextTemplatePreview(CommonTextTemplateInput),
    #[command(disable_help_flag = true)]
    CommonTextTemplateApply(CommonTextTemplateInput),
    #[command(disable_help_flag = true)]
    DocumentTextTemplate(InspectArgs),
    #[command(disable_help_flag = true)]
    DocumentTextTemplatePreview(CommonTextTemplateInput),
    #[command(disable_help_flag = true)]
    DocumentTextTemplateApply(CommonTextTemplateInput),
    #[command(disable_help_flag = true)]
    DataProcessorTextTemplate(InspectArgs),
    #[command(disable_help_flag = true)]
    ReportTextTemplate(InspectArgs),
    #[command(disable_help_flag = true)]
    DataProcessorTextTemplatePreview(CommonTextTemplateInput),
    #[command(disable_help_flag = true)]
    ReportTextTemplatePreview(CommonTextTemplateInput),
    #[command(disable_help_flag = true)]
    DataProcessorTextTemplateApply(CommonTextTemplateInput),
    #[command(disable_help_flag = true)]
    ReportTextTemplateApply(CommonTextTemplateInput),
    #[command(disable_help_flag = true)]
    DocumentTextTemplateCreatePreview(CommonTextTemplateInput),
    #[command(disable_help_flag = true)]
    DocumentTextTemplateCreateApply(CommonTextTemplateInput),
    #[command(disable_help_flag = true)]
    DataProcessorTextTemplateCreatePreview(CommonTextTemplateInput),
    #[command(disable_help_flag = true)]
    ReportTextTemplateCreatePreview(CommonTextTemplateInput),
    #[command(disable_help_flag = true)]
    DataProcessorTextTemplateCreateApply(CommonTextTemplateInput),
    #[command(disable_help_flag = true)]
    ReportTextTemplateCreateApply(CommonTextTemplateInput),
    #[command(disable_help_flag = true)]
    ExternalTextTemplate(InspectArgs),
    #[command(disable_help_flag = true)]
    ExternalTextTemplatePreview(CommonTextTemplateInput),
    #[command(disable_help_flag = true)]
    ExternalTextTemplateApply(CommonTextTemplateInput),
    #[command(disable_help_flag = true)]
    ExternalTextTemplateCreatePreview(CommonTextTemplateInput),
    #[command(disable_help_flag = true)]
    ExternalTextTemplateCreateApply(CommonTextTemplateInput),
    #[command(disable_help_flag = true)]
    CommonHtmlTemplate(CommonHtmlTemplateArgs),
    #[command(disable_help_flag = true)]
    CommonHtmlTemplateCreatePreview(CommonHtmlTemplateInput),
    #[command(disable_help_flag = true)]
    CommonHtmlTemplateCreateApply(CommonHtmlTemplateInput),
    #[command(disable_help_flag = true)]
    CommonHtmlPageAdd(InspectArgs),
    #[command(disable_help_flag = true)]
    CommonHtmlPageAddPreview(CommonHtmlTemplateInput),
    #[command(disable_help_flag = true)]
    CommonHtmlPageAddApply(CommonHtmlTemplateInput),
    #[command(disable_help_flag = true)]
    CommonHtmlTemplatePreview(CommonHtmlTemplateInput),
    #[command(disable_help_flag = true)]
    CommonHtmlTemplateApply(CommonHtmlTemplateInput),
    #[command(disable_help_flag = true)]
    DataProcessorHtmlTemplate(CommonHtmlTemplateArgs),
    #[command(disable_help_flag = true)]
    DataProcessorHtmlTemplatePreview(CommonHtmlTemplateInput),
    #[command(disable_help_flag = true)]
    DataProcessorHtmlTemplateApply(CommonHtmlTemplateInput),
    #[command(disable_help_flag = true)]
    DataProcessorHtmlTemplateCreatePreview(CommonHtmlTemplateInput),
    #[command(disable_help_flag = true)]
    DataProcessorHtmlTemplateCreateApply(CommonHtmlTemplateInput),
    #[command(disable_help_flag = true)]
    ExternalHtmlTemplate(CommonHtmlTemplateArgs),
    #[command(disable_help_flag = true)]
    ExternalHtmlTemplatePreview(CommonHtmlTemplateInput),
    #[command(disable_help_flag = true)]
    ExternalHtmlTemplateApply(CommonHtmlTemplateInput),
    #[command(disable_help_flag = true)]
    ExternalHtmlTemplateCreatePreview(CommonHtmlTemplateInput),
    #[command(disable_help_flag = true)]
    ExternalHtmlTemplateCreateApply(CommonHtmlTemplateInput),
    #[command(disable_help_flag = true)]
    WsReferencePreview(WsReferenceInput),
    #[command(disable_help_flag = true)]
    WsReferenceApply(WsReferenceInput),
    #[command(disable_help_flag = true)]
    XdtoTypePreview(InputArgs),
    #[command(disable_help_flag = true)]
    XdtoTypeApply(InputArgs),
    #[command(disable_help_flag = true)]
    Types(InputArgs),
    #[command(disable_help_flag = true)]
    Choices(InputArgs),
    #[command(disable_help_flag = true)]
    Check(InputArgs),
    #[command(disable_help_flag = true)]
    Apply(InputArgs),
    #[command(disable_help_flag = true)]
    RenamePreview(InputArgs),
    #[command(disable_help_flag = true)]
    RenameApply(InputArgs),
    #[command(disable_help_flag = true)]
    RenameRecovery(InputArgs),
    #[command(disable_help_flag = true)]
    PredefinedMoveTargets(InputArgs),
    #[command(disable_help_flag = true)]
    PredefinedMovePreview(InputArgs),
    #[command(disable_help_flag = true)]
    PredefinedMoveApply(InputArgs),
}

/// The general property sheet can omit child enumeration independently of editing discovery.
#[derive(Debug, Args)]
pub struct PropertyInspectArgs {
    #[command(flatten)]
    pub base: InspectArgs,
    #[arg(long)]
    pub omit_children: bool,
}

#[derive(Debug, Args)]
pub struct InspectArgs {
    #[arg(long)]
    pub object: Option<String>,
    #[arg(short, long, action = clap::ArgAction::Help)]
    pub help: Option<bool>,
}

#[derive(Debug, Args)]
pub struct RoleDirectRelationsArgs {
    #[arg(long, required_unless_present = "role", conflicts_with = "role")]
    pub object: Option<String>,
    #[arg(long, required_unless_present = "object", conflicts_with = "object")]
    pub role: Option<String>,
    #[arg(short, long, action = clap::ArgAction::Help)]
    pub help: Option<bool>,
}

#[derive(Debug, Args)]
pub struct RoleRightsArgs {
    #[arg(long)]
    pub object: Option<String>,
    #[arg(long)]
    pub role: Option<String>,
    #[arg(long, requires_all = ["object", "role"])]
    pub restrictions: bool,
    #[arg(
        long,
        value_parser = clap::builder::PossibleValuesParser::new(["1"]).map(|_| 1_u8),
        requires_all = ["object", "role"],
        conflicts_with = "restrictions"
    )]
    pub discovery_version: Option<u8>,
    #[arg(short, long, action = clap::ArgAction::Help)]
    pub help: Option<bool>,
}

/// The new response contract is negotiated only for ordinary role rights.
#[derive(Debug, Args)]
pub struct RoleRightsInputArgs {
    pub input: PathBuf,
    #[arg(long, value_parser = clap::builder::PossibleValuesParser::new(["1"]).map(|_| 1_u8))]
    pub discovery_version: Option<u8>,
    #[arg(short, long, action = clap::ArgAction::Help)]
    pub help: Option<bool>,
}

#[derive(Debug, Args)]
pub struct StyleColorOverrideArgs {
    #[arg(long)]
    pub style: String,
    #[arg(long)]
    pub item: String,
    #[arg(short, long, action = clap::ArgAction::Help)]
    pub help: Option<bool>,
}

#[derive(Debug, Args)]
pub struct InputArgs {
    pub input: PathBuf,
    #[arg(short, long, action = clap::ArgAction::Help)]
    pub help: Option<bool>,
}

#[derive(Debug, Args)]
pub struct WsReferenceInput {
    pub input: PathBuf,
    #[arg(long)]
    pub wsdl: PathBuf,
    #[arg(short, long, action = clap::ArgAction::Help)]
    pub help: Option<bool>,
}

#[derive(Debug, Args)]
pub struct CommonPictureInput {
    pub input: PathBuf,
    #[arg(long)]
    pub png: PathBuf,
    #[arg(short, long, action = clap::ArgAction::Help)]
    pub help: Option<bool>,
}

#[derive(Debug, Args)]
pub struct CommonTemplateFileInput {
    pub input: PathBuf,
    #[arg(long)]
    pub file: PathBuf,
    #[arg(short, long, action = clap::ArgAction::Help)]
    pub help: Option<bool>,
}

#[derive(Debug, Args)]
pub struct CommonTextTemplateInput {
    pub input: PathBuf,
    #[arg(long)]
    pub text: PathBuf,
    #[arg(short, long, action = clap::ArgAction::Help)]
    pub help: Option<bool>,
}

#[derive(Debug, Args)]
pub struct CommonHtmlTemplateArgs {
    #[arg(long)]
    pub object: String,
    #[arg(long)]
    pub language: String,
    #[arg(short, long, action = clap::ArgAction::Help)]
    pub help: Option<bool>,
}

#[derive(Debug, Args)]
pub struct CommonHtmlTemplateInput {
    pub input: PathBuf,
    #[arg(long)]
    pub html: PathBuf,
    #[arg(short, long, action = clap::ArgAction::Help)]
    pub help: Option<bool>,
}

/// Localize help while keeping every machine response independent of --lang.
#[must_use]
pub fn localize(command: clap::Command, locale: &Localizer) -> clap::Command {
    command
        .about(locale.text("metadata-about"))
        .long_about(locale.text("metadata-discovery"))
        .mut_arg("project", |arg| {
            arg.help(locale.text("metadata-project-help"))
        })
        .mut_arg("format", |arg| {
            arg.help(locale.text("metadata-format-help"))
        })
        .mut_arg("help", |arg| arg.help(locale.text("cli-help")))
        .mut_subcommands(|command| {
            let name = command.get_name().to_owned();
            command
                .about(locale.text(&format!("metadata-{name}-about")))
                .mut_args(|arg| {
                    let help = argument_help(locale, &name, &arg);
                    arg.help(help)
                })
        })
}

// Walk the actual Clap arguments. The same ID can refer to a different input
// contract depending on the command (notably --plan, <INPUT> and --file).
fn argument_help(locale: &Localizer, name: &str, arg: &clap::Arg) -> String {
    let field = arg.get_id().as_str();
    let key = match field {
        "help" => "cli-help",
        "plan" => return locale.text(&format!("metadata-{name}-plan-help")),
        "input" if name == "form-properties" => "metadata-form-properties-input-help",
        "input" if name == "form-edit" => "metadata-form-edit-input-help",
        "input" if arg.get_long().is_some() => "metadata-request-help",
        "input" if name.ends_with("-template-create-apply") => {
            let preview = format!("{}-preview", name.trim_end_matches("-apply"));
            return locale.format(
                "metadata-template-plan-help",
                &[("preview", LocalizationValue::Text(&preview))],
            );
        }
        "input" if name.ends_with("-template-apply") => "metadata-template-apply-help",
        "input" => match name {
            "types" => "metadata-types-input-help",
            "choices" => "metadata-choices-input-help",
            "check" | "apply" => "metadata-change-input-help",
            _ => "metadata-input-help",
        },
        "dry_run" => "metadata-dry-run-help",
        "no_input" => "metadata-create-no-input-help",
        "name" => "metadata-create-name-help",
        "value_type" => "metadata-create-type-help",
        "kind" if name == "create-schema" => "metadata-create-schema-kind-help",
        _ if matches!(name, "add" | "create-schema") => {
            return locale.text(&format!("metadata-create-{}-help", field.replace('_', "-")));
        }
        "object" if name.starts_with("role-") => "metadata-role-object-help",
        "object" if name == "inspect" => "metadata-inspect-object-help",
        "omit_children" if name == "inspect" => "metadata-inspect-omit-children-help",
        "object" => "metadata-object-help",
        "role" if name.starts_with("role-") => "metadata-role-help",
        "restrictions" => "metadata-role-restrictions-help",
        "discovery_version" => "metadata-role-discovery-version-help",
        "style" => "metadata-style-id-help",
        "item" => "metadata-style-item-id-help",
        "language" => "metadata-template-language-help",
        "html" => "metadata-template-html-help",
        "text" => "metadata-template-text-help",
        "file" if name.contains("-binary-template-") => "metadata-template-binary-file-help",
        "file" => "metadata-spreadsheet-template-file-help",
        "png" => "metadata-picture-png-help",
        "wsdl" => "metadata-wsdl-help",
        _ => {
            return locale.text(&format!(
                "metadata-authoring-{}-help",
                field.replace('_', "-")
            ));
        }
    };
    locale.text(key)
}
