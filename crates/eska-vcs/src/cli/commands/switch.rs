//! Localized CLI presentation for switching exact local branches or the workflow base.

pub use eska_presentation::arguments::vcs::switch::{SwitchArgs, localize};

use std::{path::Path, process::ExitCode};

use crate::{
    cli::{
        diagnostics,
        localization::LocalizationValue,
        localization::Localizer,
        shelves::{self, OutputFormat, ShelfDocument},
    },
    project::{RepositoryContextError, required_repository_context, switch},
};

struct SwitchHandler<'a> {
    args: &'a SwitchArgs,
}

impl SwitchHandler<'_> {
    /// Present a repository-wide switch or its read-only preview.
    pub fn run(&self, project_dir: &Path, localizer: &Localizer) -> ExitCode {
        let execution = if let Some(branch) = self.args.branch.as_deref() {
            switch::execute_branch(project_dir, branch, self.args.dry_run)
        } else {
            let project = match required_repository_context(project_dir) {
                Ok(project) => project,
                Err(RepositoryContextError::Repository(error)) => {
                    return shelves::fail(
                        self.args.format,
                        "repository",
                        &present_error(&switch::SwitchError::Repository(error), localizer),
                    );
                }
                Err(RepositoryContextError::Project(error)) => {
                    return shelves::fail(
                        self.args.format,
                        "project-discovery",
                        &diagnostics::present_repository_context_error(&error, localizer),
                    );
                }
            };
            switch::execute_context(&project, switch::SwitchTarget::Base, self.args.dry_run)
        };
        let result = match execution {
            Ok(result) => result,
            Err(error) => {
                return shelves::fail(
                    self.args.format,
                    error_code(&error),
                    &present_error(&error, localizer),
                );
            }
        };
        if matches!(self.args.format, OutputFormat::Json) {
            return shelves::write_json(
                &serde_json::json!({
                    "schema_version": 1, "operation": "switch", "dry_run": result.dry_run,
                    "task": null, "branch": result.branch,
                    "verified_commit": result.verified_commit.map(|id| id.to_string()),
                    "saved": result.saved.as_ref().map(ShelfDocument::from),
                    "restored": result.restored.as_ref().map(ShelfDocument::from),
                }),
                localizer,
            );
        }
        let key = if self.args.dry_run {
            "switch-preview"
        } else if self.args.base {
            "switch-base-activated"
        } else {
            "switch-branch-activated"
        };
        println!(
            "{}",
            localizer.format(key, &[("branch", LocalizationValue::Text(&result.branch))],)
        );
        ExitCode::SUCCESS
    }
}

/// Translate domain failures at the presentation boundary.
fn present_error(error: &switch::SwitchError, localizer: &Localizer) -> String {
    match error {
        switch::SwitchError::Dirty => localizer.text("switch-dirty"),
        switch::SwitchError::SourceChanged => localizer.text("switch-source-changed"),
        switch::SwitchError::NeedsReview => localizer.text("switch-needs-review"),
        switch::SwitchError::InvalidBranch => localizer.text("switch-branch-invalid"),
        switch::SwitchError::WorkflowNotConfigured => localizer.text("switch-workflow-missing"),
        switch::SwitchError::Policy(_) => localizer.text("switch-policy-error"),
        switch::SwitchError::Repository(_) => localizer.text("switch-repository-error"),
        switch::SwitchError::ProjectOutsideRepository { .. } => {
            localizer.text("switch-project-outside-repository")
        }
        switch::SwitchError::Shelf(crate::vcs::shelves::Error::UnsupportedIndex) => {
            localizer.text("switch-unsupported-index")
        }
        switch::SwitchError::Shelf(error) => {
            localizer.text(&format!("shelf-error-{}", shelves::error_code(error)))
        }
        switch::SwitchError::TargetCheckedOut { branch } => localizer.format(
            "switch-target-checked-out",
            &[("branch", LocalizationValue::Text(branch))],
        ),
        switch::SwitchError::BranchMissing { branch } => localizer.format(
            "switch-branch-missing",
            &[("branch", LocalizationValue::Text(branch))],
        ),
        switch::SwitchError::BaseBranchMissing { branch } => localizer.format(
            "switch-base-branch-missing",
            &[("branch", LocalizationValue::Text(branch))],
        ),
        switch::SwitchError::CommandAfterSwitch { head, error } => {
            use crate::vcs::repository::Head;
            let current = match head {
                Head::Attached { reference, .. } | Head::Unborn { reference } => {
                    String::from_utf8_lossy(
                        reference.strip_prefix(b"refs/heads/").unwrap_or(reference),
                    )
                    .into_owned()
                }
                Head::Detached { id } => id.to_string(),
            };
            let detail = error.to_string();
            localizer.format(
                "switch-command-after-switch",
                &[
                    ("head", LocalizationValue::Text(&current)),
                    ("detail", LocalizationValue::Text(&detail)),
                ],
            )
        }
        switch::SwitchError::Command(_) => localizer.text("switch-command-error"),
    }
}

/// Preserve locale-independent switch failure codes.
const fn error_code(error: &switch::SwitchError) -> &'static str {
    match error {
        switch::SwitchError::Dirty => "dirty",
        switch::SwitchError::SourceChanged => "source-changed",
        switch::SwitchError::NeedsReview => "switch-needs-review",
        switch::SwitchError::InvalidBranch => "branch-invalid",
        switch::SwitchError::WorkflowNotConfigured => "workflow-missing",
        switch::SwitchError::Policy(_) => "policy",
        switch::SwitchError::Repository(_) => "repository",
        switch::SwitchError::ProjectOutsideRepository { .. } => "project-outside-repository",
        switch::SwitchError::BranchMissing { .. } => "branch-missing",
        switch::SwitchError::BaseBranchMissing { .. } => "base-branch-missing",
        switch::SwitchError::TargetCheckedOut { .. } => "target-checked-out",
        switch::SwitchError::Shelf(error) => shelves::error_code(error),
        switch::SwitchError::Command(_) => "command",
        switch::SwitchError::CommandAfterSwitch { .. } => "command-after-switch",
    }
}

/// Execute parsed VCS options in the repository owner.
pub fn run(args: &SwitchArgs, directory: &Path, localizer: &Localizer) -> ExitCode {
    SwitchHandler { args }.run(directory, localizer)
}
