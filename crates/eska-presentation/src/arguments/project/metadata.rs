//! Shared project command options and help; metadata and transactions stay with their owner.

use crate::localization::Localizer;
use clap::{Args, Subcommand, ValueEnum};
use std::path::PathBuf;

mod authoring;
mod creation;
pub use authoring::{
    AuthoringInput, FormSchemaArgs, MetadataListArgs, ModuleCreateArgs, ObjectCopyArgs,
    ObjectCreateArgs, ObjectDeleteArgs, ObjectSchemaArgs,
};
pub use creation::{AddArgs, CreationKind, CreationSchemaArgs, CreationTypeArgs, DateFractions};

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
    Inspect(InspectArgs),
    #[command(disable_help_flag = true)]
    XdtoTypes(InspectArgs),
    #[command(disable_help_flag = true)]
    WsReference(InspectArgs),
    #[command(disable_help_flag = true)]
    RoleRights(RoleRightsArgs),
    #[command(disable_help_flag = true)]
    RoleDirectRelations(RoleDirectRelationsArgs),
    #[command(disable_help_flag = true)]
    RoleRightsPreview(InputArgs),
    #[command(disable_help_flag = true)]
    RoleRightsApply(InputArgs),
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
pub fn localize(mut command: clap::Command, locale: &Localizer) -> clap::Command {
    command = command
        .about(locale.text("metadata-about"))
        .mut_arg("project", |arg| {
            arg.help(locale.text("metadata-project-help"))
        })
        .mut_arg("format", |arg| {
            arg.help(locale.text("metadata-format-help"))
        })
        .mut_arg("help", |arg| arg.help(locale.text("cli-help")));
    for name in [
        "inspect",
        "xdto-types",
        "ws-reference",
        "common-picture",
        "role-rights",
        "role-direct-relations",
        "role-rights-preview",
        "role-rights-apply",
        "role-restriction-preview",
        "role-restriction-apply",
        "common-picture-preview",
        "common-picture-apply",
        "common-binary-template",
        "common-spreadsheet-cells",
        "common-spreadsheet-cell",
        "common-spreadsheet-cell-preview",
        "common-spreadsheet-cell-apply",
        "common-spreadsheet-template",
        "document-spreadsheet-template",
        "document-spreadsheet-template-preview",
        "document-spreadsheet-template-apply",
        "document-spreadsheet-template-create-preview",
        "document-spreadsheet-template-create-apply",
        "common-spreadsheet-template-preview",
        "common-spreadsheet-template-apply",
        "common-spreadsheet-template-create-preview",
        "common-spreadsheet-template-create-apply",
        "common-binary-template-preview",
        "common-binary-template-apply",
        "common-binary-template-create-preview",
        "common-binary-template-create-apply",
        "common-text-template",
        "common-text-template-create-preview",
        "common-text-template-create-apply",
        "common-text-template-preview",
        "common-text-template-apply",
        "common-html-template",
        "common-html-template-create-preview",
        "common-html-template-create-apply",
        "common-html-template-preview",
        "common-html-template-apply",
        "ws-reference-preview",
        "ws-reference-apply",
        "xdto-type-preview",
        "xdto-type-apply",
        "types",
        "choices",
        "check",
        "apply",
        "rename-preview",
        "rename-apply",
        "rename-recovery",
        "predefined-move-targets",
        "predefined-move-preview",
        "predefined-move-apply",
        "recover",
    ] {
        command =
            command.mut_subcommand(name, |command| localize_subcommand(command, name, locale));
    }
    for name in [
        "style-color-override",
        "style-color-override-preview",
        "style-color-override-apply",
        "style-font-height-override",
        "style-font-height-override-preview",
        "style-font-height-override-apply",
    ] {
        command = command.mut_subcommand(name, |part| localize_style_color(part, name, locale));
    }
    authoring::localize(creation::localize(command, locale), locale)
}

fn localize_style_color(command: clap::Command, name: &str, locale: &Localizer) -> clap::Command {
    let command = command
        .about(locale.text(&format!("metadata-{name}-about")))
        .mut_arg("help", |arg| arg.help(locale.text("cli-help")));
    if matches!(name, "style-color-override" | "style-font-height-override") {
        command
            .mut_arg("style", |arg| {
                arg.help(locale.text("metadata-style-id-help"))
            })
            .mut_arg("item", |arg| {
                arg.help(locale.text("metadata-style-item-id-help"))
            })
    } else {
        command.mut_arg("input", |arg| arg.help(locale.text("metadata-input-help")))
    }
}

fn is_role_command(name: &str) -> bool {
    matches!(
        name,
        "role-rights"
            | "role-direct-relations"
            | "role-rights-preview"
            | "role-rights-apply"
            | "role-restriction-preview"
            | "role-restriction-apply"
    )
}

fn localize_role_command(command: clap::Command, name: &str, locale: &Localizer) -> clap::Command {
    if matches!(name, "role-rights" | "role-direct-relations") {
        let command = command
            .mut_arg("object", |arg| {
                arg.help(locale.text("metadata-role-object-help"))
            })
            .mut_arg("role", |arg| arg.help(locale.text("metadata-role-help")));
        if name == "role-direct-relations" {
            return command;
        }
        command.mut_arg("restrictions", |arg| {
            arg.help(locale.text("metadata-role-restrictions-help"))
        })
    } else {
        command.mut_arg("input", |arg| arg.help(locale.text("metadata-input-help")))
    }
}

fn localize_subcommand(command: clap::Command, name: &str, locale: &Localizer) -> clap::Command {
    let command = command
        .about(locale.text(&format!("metadata-{name}-about")))
        .mut_arg("help", |arg| arg.help(locale.text("cli-help")));
    if matches!(
        name,
        "inspect"
            | "xdto-types"
            | "ws-reference"
            | "common-picture"
            | "common-text-template"
            | "common-binary-template"
            | "common-spreadsheet-template"
            | "document-spreadsheet-template"
    ) {
        command.mut_arg("object", |arg| {
            arg.help(locale.text("metadata-object-help"))
        })
    } else if is_role_command(name) {
        localize_role_command(command, name, locale)
    } else if name == "common-html-template" {
        command
            .mut_arg("object", |arg| {
                arg.help(locale.text("metadata-object-help"))
            })
            .mut_arg("language", |arg| {
                arg.help(locale.text("metadata-template-language-help"))
            })
    } else if matches!(
        name,
        "common-html-template-preview"
            | "common-html-template-apply"
            | "common-html-template-create-preview"
            | "common-html-template-create-apply"
    ) {
        command
            .mut_arg("input", |arg| arg.help(locale.text("metadata-input-help")))
            .mut_arg("html", |arg| {
                arg.help(locale.text("metadata-template-html-help"))
            })
    } else if matches!(
        name,
        "common-spreadsheet-template-preview"
            | "common-spreadsheet-template-apply"
            | "common-spreadsheet-template-create-preview"
            | "common-spreadsheet-template-create-apply"
            | "document-spreadsheet-template-preview"
            | "document-spreadsheet-template-apply"
            | "document-spreadsheet-template-create-preview"
            | "document-spreadsheet-template-create-apply"
    ) {
        localize_template_file(command, locale)
    } else if matches!(
        name,
        "common-binary-template-preview"
            | "common-binary-template-apply"
            | "common-binary-template-create-preview"
            | "common-binary-template-create-apply"
    ) {
        command
            .mut_arg("input", |arg| arg.help(locale.text("metadata-input-help")))
            .mut_arg("file", |arg| {
                arg.help(locale.text("metadata-template-binary-file-help"))
            })
    } else if matches!(name, "common-picture-preview" | "common-picture-apply") {
        command
            .mut_arg("input", |arg| arg.help(locale.text("metadata-input-help")))
            .mut_arg("png", |arg| {
                arg.help(locale.text("metadata-picture-png-help"))
            })
    } else if matches!(
        name,
        "common-text-template-preview"
            | "common-text-template-apply"
            | "common-text-template-create-preview"
            | "common-text-template-create-apply"
    ) {
        command
            .mut_arg("input", |arg| arg.help(locale.text("metadata-input-help")))
            .mut_arg("text", |arg| {
                arg.help(locale.text("metadata-template-text-help"))
            })
    } else if matches!(name, "ws-reference-preview" | "ws-reference-apply") {
        command
            .mut_arg("input", |arg| arg.help(locale.text("metadata-input-help")))
            .mut_arg("wsdl", |arg| arg.help(locale.text("metadata-wsdl-help")))
    } else {
        command.mut_arg("input", |arg| arg.help(locale.text("metadata-input-help")))
    }
}

fn localize_template_file(command: clap::Command, locale: &Localizer) -> clap::Command {
    command
        .mut_arg("input", |arg| arg.help(locale.text("metadata-input-help")))
        .mut_arg("file", |arg| {
            arg.help(locale.text("metadata-spreadsheet-template-file-help"))
        })
}
