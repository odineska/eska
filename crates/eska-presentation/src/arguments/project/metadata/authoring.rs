//! Structural authoring accepts semantic inputs and replayable plans for both people and agents.

use std::path::PathBuf;

use clap::{Args, ValueEnum};

#[derive(Clone, Debug, Args)]
pub struct AuthoringInput {
    #[arg(long, conflicts_with = "plan")]
    pub input: Option<PathBuf>,
    #[arg(long)]
    pub plan: Option<PathBuf>,
    #[arg(long)]
    pub dry_run: bool,
    #[arg(long)]
    pub no_input: bool,
    #[arg(short, long, action = clap::ArgAction::Help)]
    pub help: Option<bool>,
}

#[derive(Clone, Debug, Args)]
pub struct ModuleCreateArgs {
    #[arg(long, conflicts_with_all = ["input", "plan"])]
    pub owner: Option<String>,
    #[arg(long, conflicts_with_all = ["input", "plan"])]
    pub role: Option<String>,
    #[command(flatten)]
    pub source: AuthoringInput,
}

#[derive(Clone, Debug, Args)]
pub struct ObjectCreateArgs {
    #[arg(long, conflicts_with_all = ["input", "plan"])]
    pub kind: Option<String>,
    #[arg(long, conflicts_with_all = ["input", "plan"])]
    pub name: Option<String>,
    #[arg(long, conflicts_with_all = ["input", "plan"])]
    pub parent: Option<String>,
    #[arg(long, conflicts_with_all = ["input", "plan"])]
    pub template: Option<String>,
    #[arg(long = "set", value_name = "PROPERTY=VALUE", conflicts_with_all = ["input", "plan"])]
    pub property_values: Vec<String>,
    #[arg(long = "reference", value_name = "PROPERTY=VALUE", conflicts_with_all = ["input", "plan"])]
    pub property_references: Vec<String>,
    #[arg(long = "type", value_name = "PROPERTY=TYPE", conflicts_with_all = ["input", "plan"])]
    pub property_types: Vec<String>,
    #[command(flatten)]
    pub source: AuthoringInput,
}

#[derive(Clone, Debug, Args)]
pub struct ObjectCopyArgs {
    #[arg(long, conflicts_with_all = ["input", "plan"])]
    pub source: Option<String>,
    #[arg(long, conflicts_with_all = ["input", "plan"])]
    pub name: Option<String>,
    #[arg(long, conflicts_with_all = ["input", "plan"])]
    pub parent: Option<String>,
    #[arg(long = "set", value_name = "PROPERTY=VALUE", conflicts_with_all = ["input", "plan"])]
    pub property_values: Vec<String>,
    #[arg(long = "reference", value_name = "PROPERTY=VALUE", conflicts_with_all = ["input", "plan"])]
    pub property_references: Vec<String>,
    #[arg(long = "type", value_name = "PROPERTY=TYPE", conflicts_with_all = ["input", "plan"])]
    pub property_types: Vec<String>,
    #[command(flatten)]
    pub input: AuthoringInput,
}

#[derive(Clone, Debug, Args)]
pub struct ObjectDeleteArgs {
    #[arg(long, conflicts_with_all = ["input", "plan"])]
    pub object: Option<String>,
    #[arg(long, conflicts_with_all = ["input", "plan"])]
    pub force: bool,
    #[arg(long)]
    pub yes: bool,
    #[command(flatten)]
    pub source: AuthoringInput,
}

#[derive(Debug, Args)]
pub struct ObjectSchemaArgs {
    #[arg(long)]
    pub kind: Option<String>,
    #[arg(long)]
    pub parent: Option<String>,
    #[arg(short, long, action = clap::ArgAction::Help)]
    pub help: Option<bool>,
}

#[derive(Debug, Args)]
pub struct FormSchemaArgs {
    #[arg(long)]
    pub form: String,
    #[arg(long, value_enum)]
    pub section: Option<FormSchemaSection>,
    #[arg(
        long,
        value_name = "ID",
        conflicts_with = "section",
        value_parser = clap::builder::NonEmptyStringValueParser::new()
    )]
    pub type_owner: Option<String>,
    #[arg(short, long, action = clap::ArgAction::Help)]
    pub help: Option<bool>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
pub enum FormSchemaSection {
    Nodes,
}

impl FormSchemaSection {
    pub const PROJECTION_VERSION: u32 = 1;

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Nodes => "nodes",
        }
    }

    /// Shared by the component response and the public Tools contract.
    #[must_use]
    pub fn projection(self) -> serde_json::Value {
        serde_json::json!({"version":Self::PROJECTION_VERSION,"sections":[self.as_str()]})
    }

    /// A type projection always names exactly one owner. There is no unscoped section.
    #[must_use]
    pub fn type_projection(owner: &str) -> serde_json::Value {
        serde_json::json!({
            "version":Self::PROJECTION_VERSION,"sections":["typeOptions"],"typeOwnerId":owner
        })
    }

    /// Bind the complete returned key sequence to the selected logical ID.
    #[must_use]
    pub fn matches_type_owner(choices: &[serde_json::Value], owner: &str) -> bool {
        use eska_project_core::project::{
            metadata_form_edit::FormTypesSchema, metadata_model::PropertyKey,
        };
        use serde::Deserialize;

        choices
            .iter()
            .map(|choice| PropertyKey::deserialize(&choice["key"]))
            .collect::<Result<Vec<_>, _>>()
            .is_ok_and(|keys| FormTypesSchema::matches_keys(owner, &keys))
    }
}

#[derive(Debug, Args)]
pub struct MetadataListArgs {
    #[arg(long)]
    pub parent: Option<String>,
    #[arg(long)]
    pub kind: Option<String>,
    #[arg(long)]
    pub search: Option<String>,
    #[arg(long, default_value_t = 100, value_parser = clap::value_parser!(u32).range(1..=500))]
    pub limit: u32,
    #[arg(long)]
    pub after: Option<String>,
    #[arg(short, long, action = clap::ArgAction::Help)]
    pub help: Option<bool>,
}
