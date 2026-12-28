//! Global options, argument parsing and localized top-level help.

use std::ffi::OsString;
use std::path::PathBuf;

use clap::{ArgAction, CommandFactory, FromArgMatches, Parser};

use super::{
    commands::{self, Commands},
    localization::Localizer,
};

/// Command-line interface for eska.
#[derive(Parser, Debug)]
#[command(
    name = "eska",
    disable_help_flag = true,
    disable_version_flag = true,
    disable_help_subcommand = true
)]
pub struct Cli {
    #[arg(skip)]
    pub(super) process_args: Vec<OsString>,

    /// Selected UI locale.
    #[arg(long, global = true)]
    pub lang: Option<String>,

    #[arg(long, global = true, default_value = ".")]
    pub(super) project_dir: PathBuf,

    #[command(subcommand)]
    pub(super) command: Option<Commands>,

    #[arg(short, long, action = ArgAction::Help)]
    help: Option<bool>,

    #[arg(short = 'V', long, action = ArgAction::Version)]
    version: Option<bool>,
}

impl Cli {
    /// Parses command-line arguments using localized help metadata.
    pub fn parse_localized<I, T>(args: I, localizer: &Localizer) -> Self
    where
        I: IntoIterator<Item = T>,
        T: Into<OsString> + Clone,
    {
        let args: Vec<OsString> = args.into_iter().map(Into::into).collect();
        let matches = Self::localized_command(localizer).get_matches_from(&args);
        let mut cli = Self::from_arg_matches(&matches).unwrap_or_else(|error| error.exit());
        cli.process_args = args.into_iter().skip(1).collect();
        cli
    }

    /// Recognize successful machine calls without preparing the localized help registry.
    pub(super) fn parse_machine(args: &[OsString]) -> Option<Self> {
        let matches = Self::command()
            .version(env!("CARGO_PKG_VERSION"))
            .try_get_matches_from(args)
            .ok()?;
        Self::from_arg_matches(&matches).ok()
    }

    fn localized_command(localizer: &Localizer) -> clap::Command {
        let help_template = format!(
            "{{before-help}}{{name}} {{version}}\n{{about-with-newline}}\n{}: {{usage}}\n\n{}:\n{{subcommands}}\n{}:\n{{options}}{{after-help}}",
            localizer.text("cli-usage"),
            localizer.text("cli-commands"),
            localizer.text("cli-options"),
        );

        let command = Self::command()
            .about(localizer.text("app-about"))
            .version(env!("CARGO_PKG_VERSION"))
            .override_usage(localizer.text("cli-usage-syntax"))
            .help_template(help_template)
            .mut_arg("lang", |arg| {
                arg.help(localizer.text("cli-lang-help"))
                    .value_name(localizer.text("cli-lang-value"))
            })
            .mut_arg("project_dir", |arg| {
                arg.help(localizer.text("cli-project-dir-help"))
                    .value_name(localizer.text("cli-project-dir-value"))
                    .hide_default_value(true)
            })
            .mut_arg("help", |arg| arg.help(localizer.text("cli-help")))
            .mut_arg("version", |arg| arg.help(localizer.text("cli-version")));
        commands::localize(command, localizer)
    }
}

pub(super) use eska_presentation::arguments::bootstrap_lang;

#[cfg(test)]
mod tests {
    use super::{Cli, bootstrap_lang};
    use crate::cli::localization::{Locale, Localizer};

    const REFERENCE: &str = include_str!("../../docs/cli-reference.md");

    #[test]
    fn public_commands_have_localized_descriptions_and_reference_entries() {
        fn walk(command: &clap::Command, path: &str, index: &str) {
            for child in command.get_subcommands().filter(|cmd| !cmd.is_hide_set()) {
                let name = child.get_name();
                let full = format!("{path} {name}");
                let about = child
                    .get_about()
                    .unwrap_or_else(|| panic!("{full}"))
                    .to_string();
                assert!(
                    !about.trim().is_empty() && !about.ends_with("-about"),
                    "{full}"
                );
                if path == "eska metadata" {
                    assert!(index.contains(&format!("`{name}`")), "{full}");
                } else {
                    assert!(REFERENCE.contains(&format!("`{full}`")), "{full}");
                }
                if full.starts_with("eska metadata") || full.starts_with("eska tools") {
                    for arg in child.get_arguments().filter(|arg| !arg.is_hide_set()) {
                        let help = arg.get_help().map_or_default(ToString::to_string);
                        assert!(
                            !help.trim().is_empty() && !help.ends_with("-help"),
                            "{full} argument {}",
                            arg.get_id()
                        );
                    }
                }
                walk(child, &full, index);
            }
        }

        let index = REFERENCE
            .split_once("id=\"command-eska-metadata\"")
            .expect("metadata index")
            .1
            .split_once("id=\"command-eska-metadata-create\"")
            .expect("end of metadata index")
            .0;
        for locale in [Locale::RuRu, Locale::EnUs] {
            let localizer = Localizer::try_new(locale).expect("valid locale");
            let mut command = Cli::localized_command(&localizer);
            command.build();
            walk(&command, "eska", index);
        }
    }

    #[test]
    fn each_plan_names_its_own_json_preview() {
        for locale in [Locale::RuRu, Locale::EnUs] {
            let localizer = Localizer::try_new(locale).expect("valid locale");
            let command = Cli::localized_command(&localizer);
            let metadata = command.find_subcommand("metadata").expect("metadata");
            let mut producers = Vec::new();
            for child in metadata.get_subcommands() {
                let Some(plan) = child
                    .get_arguments()
                    .find(|arg| arg.get_long() == Some("plan"))
                else {
                    continue;
                };
                let name = child.get_name();
                producers.push(name);
                assert!(
                    child
                        .get_arguments()
                        .any(|arg| arg.get_long() == Some("dry-run")),
                    "{name}"
                );
                let producer = format!("metadata {name} --dry-run --format json");
                let help = plan.get_help().expect("plan help").to_string();
                assert!(help.contains(&producer), "{name}: {help}");
                assert_eq!(help.matches("--dry-run").count(), 1, "{name}: {help}");
                for binary in ["eska", "eska-project"] {
                    let heading = format!("id=\"command-{binary}-metadata-{name}\"");
                    let section = REFERENCE
                        .split_once(&heading)
                        .expect("command reference")
                        .1
                        .split_once("</details>")
                        .expect("end of command reference")
                        .0;
                    assert!(section.contains(&producer), "{binary} {producer}");
                }
            }
            producers.sort_unstable();
            assert_eq!(
                producers,
                [
                    "add",
                    "copy",
                    "create",
                    "create-module",
                    "delete",
                    "form-edit"
                ]
            );
        }
    }

    #[test]
    fn template_creation_takes_a_saved_preview_but_replacement_takes_a_snapshot() {
        for locale in [Locale::RuRu, Locale::EnUs] {
            let localizer = Localizer::try_new(locale).expect("valid locale");
            let command = Cli::localized_command(&localizer);
            let metadata = command.find_subcommand("metadata").expect("metadata");
            for child in metadata.get_subcommands() {
                let name = child.get_name();
                if !name.ends_with("-template-create-apply") && !name.ends_with("-template-apply") {
                    continue;
                }
                let help = child
                    .get_positionals()
                    .find(|arg| arg.get_id() == "input")
                    .and_then(clap::Arg::get_help)
                    .expect("template input")
                    .to_string();
                if let Some(prefix) = name.strip_suffix("-create-apply") {
                    let preview = format!("{prefix}-create-preview");
                    assert!(metadata.find_subcommand(&preview).is_some(), "{preview}");
                    assert!(help.contains(&preview), "{name}: {help}");
                } else {
                    assert!(help.contains("outputSnapshot"), "{name}: {help}");
                }
            }
        }
    }

    #[test]
    fn localized_command_registry_contains_only_supported_subcommands() {
        for locale in [Locale::RuRu, Locale::EnUs] {
            let localizer = Localizer::try_new(locale).expect("valid locale");
            let command = Cli::localized_command(&localizer);
            let names: Vec<_> = command
                .get_subcommands()
                .map(clap::Command::get_name)
                .collect();
            assert_eq!(
                names,
                [
                    "add",
                    "metadata",
                    "tools",
                    "update",
                    "ide",
                    "build",
                    "run",
                    "apply",
                    "extension",
                    "check",
                    "fmt",
                    "clean",
                    "clone",
                    "config",
                    "new",
                    "init",
                    "import",
                    "platform",
                    "patch",
                    "diff",
                    "doctor",
                    "finish",
                    "history",
                    "monitor",
                    "save",
                    "start",
                    "status",
                    "switch",
                    "shelve",
                    "unshelve",
                    "shelves",
                    "version"
                ]
            );
            command.debug_assert();
        }
    }

    #[test]
    fn extracts_both_bootstrap_argument_forms() {
        assert_eq!(
            bootstrap_lang(&["eska", "--help", "--lang", "ru"]),
            Some("ru".to_owned())
        );
        assert_eq!(
            bootstrap_lang(&["eska", "--lang=en", "--help"]),
            Some("en".to_owned())
        );
        assert_eq!(bootstrap_lang(&["eska", "--", "--lang", "ru"]), None);
    }
}
