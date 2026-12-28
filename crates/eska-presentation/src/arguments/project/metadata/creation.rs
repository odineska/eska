//! Semantic creation arguments; validation and XML ownership belong to the project core.

use std::path::PathBuf;

use clap::{Args, ValueEnum};

#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
pub enum CreationKind {
    Attribute,
    Resource,
    Dimension,
    TablePart,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
pub enum DateFractions {
    Date,
    Time,
    DateTime,
}

#[derive(Debug, Args)]
pub struct CreationSchemaArgs {
    #[arg(long, value_enum, requires = "owner")]
    pub kind: Option<CreationKind>,
    #[arg(long, requires = "owner", conflicts_with = "kind")]
    pub all_kinds: bool,
    #[arg(long)]
    pub owner: Option<String>,
    #[arg(short, long, action = clap::ArgAction::Help)]
    pub help: Option<bool>,
}

#[derive(Clone, Debug, Args)]
pub struct AddArgs {
    #[arg(value_enum)]
    pub kind: Option<CreationKind>,
    #[arg(long)]
    pub owner: Option<String>,
    #[arg(long)]
    pub name: Option<String>,
    #[command(flatten)]
    pub type_args: CreationTypeArgs,
    #[arg(long, value_name = "LANGUAGE=TEXT")]
    pub synonym: Vec<String>,
    #[arg(long)]
    pub comment: Option<String>,
    #[arg(long)]
    pub snapshot: Option<String>,
    #[arg(long, conflicts_with_all = ["kind", "owner", "name", "value_type", "reference", "length", "digits", "fraction_digits", "nonnegative", "fixed_length", "date_fractions", "synonym", "comment", "snapshot", "interactive", "plan"])]
    pub input: Option<PathBuf>,
    #[arg(long, conflicts_with_all = ["kind", "owner", "name", "value_type", "reference", "length", "digits", "fraction_digits", "nonnegative", "fixed_length", "date_fractions", "synonym", "comment", "snapshot", "interactive", "input"])]
    pub plan: Option<PathBuf>,
    #[arg(long, conflicts_with = "no_input")]
    pub interactive: bool,
    #[arg(long)]
    pub no_input: bool,
    #[arg(long)]
    pub dry_run: bool,
    #[arg(short, long, action = clap::ArgAction::Help)]
    pub help: Option<bool>,
}

/// Type flags are flattened for users but grouped by their common semantic purpose.
#[derive(Clone, Debug, Args)]
pub struct CreationTypeArgs {
    #[arg(long = "type")]
    pub value_type: Option<String>,
    #[arg(long)]
    pub reference: Option<String>,
    #[arg(long)]
    pub length: Option<u32>,
    #[arg(long)]
    pub digits: Option<u32>,
    #[arg(long)]
    pub fraction_digits: Option<u32>,
    #[arg(long)]
    pub nonnegative: bool,
    #[arg(long)]
    pub fixed_length: bool,
    #[arg(long, value_enum)]
    pub date_fractions: Option<DateFractions>,
}
