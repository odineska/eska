//! CLI startup, command dispatch and human-facing presentation.

use std::{env, process::ExitCode};

mod args;
mod commands;

pub use args::Cli;
pub use eska_presentation::localization;

use localization::{Localizer, resolve_locale_from_environment};

/// Starts the CLI with the process arguments and selected UI locale.
pub fn run() -> ExitCode {
    let args: Vec<_> = env::args_os().collect();
    if let Some(code) =
        eska_presentation::components::tool_contract(&args, "eska", env!("CARGO_PKG_VERSION"), None)
    {
        return code;
    }
    // Tools returns locale-independent JSON. Avoid loading all localization and help text
    // on every successful machine invocation, retaining ordinary localized help and errors.
    if args.iter().skip(1).any(|arg| arg == "tools")
        && let Some(cli) = Cli::parse_machine(&args)
        && let Some(commands::Commands::Tools(tools)) = cli.command.as_ref()
    {
        return tools.run(&cli.project_dir);
    }
    let cli_locale = args::bootstrap_lang(&args);
    let locale = resolve_locale_from_environment(cli_locale.as_deref());
    let localizer = match Localizer::try_new(locale) {
        Ok(localizer) => localizer,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };

    Cli::parse_localized(args, &localizer).run(&localizer)
}

impl Cli {
    /// Runs the selected command, or validates a project, in the UI locale.
    pub fn run(&self, localizer: &Localizer) -> ExitCode {
        commands::run(
            self.command.as_ref(),
            localizer,
            &self.process_args,
            &self.project_dir,
        )
    }
}
