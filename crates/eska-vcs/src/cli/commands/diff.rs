//! Argument parsing, project selection and presentation dispatch for `eska diff`.

use eska_presentation::arguments::vcs::diff::OutputFormat;
pub use eska_presentation::arguments::vcs::diff::{DiffArgs, localize};

mod analysis;
mod human;
mod json;
mod order;
use order::TreeOrder;
mod raw;

use crate::vcs::repository::Repository;
use crate::{
    cli::{
        diagnostics,
        localization::{LocalizationValue, Localizer},
    },
    project::{
        Project, RepositoryContextError, Workspace, WorkspaceMember,
        diff::{self, DiffError, ProjectDiff, RevisionProjectDiff, WorkspaceDiff},
        discovery::DiscoveryContext,
        repository_context, selected_repository,
        selection::{SelectionIntent, select_projects},
        semantic::{SemanticDiff, SemanticDiffError},
    },
};
use analysis::{
    NamedSemanticDiff, analyze_revision_semantics, analyze_workspace_group,
    analyze_workspace_revision_group, analyze_workspace_semantics,
};
use human::{
    render_human, render_revision_human, render_semantic_human, render_workspace_human,
    render_workspace_revision_human, render_workspace_semantic_human, styling_enabled,
};
use json::{
    DiffDocument, RevisionDiffDocument, SemanticDiffDocument, SemanticErrorDetailDocument,
    SemanticErrorDocument, WorkspaceDiffDocument, WorkspaceRevisionDiffDocument,
    WorkspaceSemanticDiffDocument, semantic_error_code, serialize_json,
};
use raw::{
    render_raw, render_revision_raw, render_semantic_raw, render_workspace_raw,
    render_workspace_revision_raw, render_workspace_semantic_raw,
};
use std::{path::Path, process::ExitCode};

struct DiffHandler<'a> {
    args: &'a DiffArgs,
}

impl DiffHandler<'_> {
    /// Discover the project, inspect its file changes and select one presentation.
    pub fn run(&self, project_dir: &Path, localizer: &Localizer) -> ExitCode {
        let (repository, context) = match repository_context(project_dir) {
            Ok(context) => context,
            Err(RepositoryContextError::Project(error)) => {
                eprintln!("{}", diagnostics::present_context_error(&error, localizer));
                return ExitCode::FAILURE;
            }
            Err(RepositoryContextError::Repository(error)) => {
                return report_error(&DiffError::Repository(error), localizer);
            }
        };
        match context {
            Some(context) => self.run_context(&context, repository, localizer),
            None => self.run_repository(&repository, localizer),
        }
    }

    fn for_human(&self, order: impl FnOnce() -> TreeOrder) -> TreeOrder {
        if !self.args.raw && matches!(self.args.format, OutputFormat::Human) {
            order()
        } else {
            TreeOrder::default()
        }
    }

    fn run_repository(&self, repository: &Repository, localizer: &Localizer) -> ExitCode {
        if self.args.semantic
            || !self.args.selectors.project.is_empty()
            || self.args.selectors.workspace
        {
            eprintln!("{}", localizer.text("vcs-project-required"));
            return ExitCode::FAILURE;
        }
        if self.args.revisions.is_empty() {
            return match diff::inspect_repository(repository) {
                Ok(changes) => self.render_workspace(&changes, &TreeOrder::default(), localizer),
                Err(error) => report_error(&error, localizer),
            };
        }
        let from = &self.args.revisions[0];
        let to = self.args.revisions.get(1).map_or("HEAD", String::as_str);
        match diff::compare_repository(repository, from, to, self.args.since_branch_point) {
            Ok(changes) => self.render_revisions(&changes, &TreeOrder::default(), localizer),
            Err(error) => report_error(&error, localizer),
        }
    }

    fn run_context(
        &self,
        context: &DiscoveryContext,
        repository: Repository,
        localizer: &Localizer,
    ) -> ExitCode {
        let selection = match select_projects(
            context,
            &self.args.selectors.project,
            self.args.selectors.workspace,
            SelectionIntent::ReadOnly,
        ) {
            Ok(selection) => selection,
            Err(error) => {
                eprintln!(
                    "{}",
                    diagnostics::present_selection_error(&error, localizer)
                );
                return ExitCode::FAILURE;
            }
        };
        if !selection.is_aggregate() {
            let Some(selected) = selection.projects().first() else {
                eprintln!("{}", localizer.text("project-selector-single-required"));
                return ExitCode::FAILURE;
            };
            return match selected_repository(repository, context, *selected) {
                Ok(repository) => self.run_project(selected.project(), &repository, localizer),
                Err(error) => report_error(&DiffError::Repository(error), localizer),
            };
        }
        let DiscoveryContext::Workspace {
            workspace,
            current_member,
        } = context
        else {
            eprintln!("{}", localizer.text("project-selector-single-required"));
            return ExitCode::FAILURE;
        };
        let selected = selection
            .projects()
            .iter()
            .filter_map(|project| project.name().and_then(|name| workspace.member(name)))
            .collect::<Vec<_>>();
        if selected.len() != selection.projects().len() {
            eprintln!("{}", localizer.text("project-selector-single-required"));
            return ExitCode::FAILURE;
        }
        let include_workspace_files = self.args.selectors.workspace
            || (self.args.selectors.project.is_empty() && current_member.is_none());
        if self.args.revisions.is_empty() {
            let changes = match diff::inspect_workspace_in_repository(
                workspace,
                &selected,
                include_workspace_files,
                &repository,
            ) {
                Ok(changes) => changes,
                Err(error) => return report_error(&error, localizer),
            };
            self.render_workspace_group(&changes, &selected, &repository, localizer)
        } else {
            let from = &self.args.revisions[0];
            let to = self.args.revisions.get(1).map_or("HEAD", String::as_str);
            let snapshot = match diff::revision_snapshot(
                workspace.root(),
                &repository,
                from,
                to,
                self.args.since_branch_point,
            ) {
                Ok(changes) => changes,
                Err(error) => return report_error(&error, localizer),
            };
            self.render_workspace_revisions(
                snapshot,
                workspace,
                &selected,
                include_workspace_files,
                localizer,
            )
        }
    }

    /// Keep single-project comparison and output selection together.
    fn run_project(
        &self,
        project: &Project,
        repository: &Repository,
        localizer: &Localizer,
    ) -> ExitCode {
        if self.args.revisions.is_empty() {
            let changes = match diff::inspect_in_repository(project, repository) {
                Ok(changes) => changes,
                Err(error) => return report_error(&error, localizer),
            };
            if self.args.semantic {
                let changes = match analyze_workspace_semantics(project, &changes, localizer) {
                    Ok(changes) => changes,
                    Err(error) => return self.report_semantic_error(&error, "semantic", localizer),
                };
                let order =
                    self.for_human(|| TreeOrder::semantic(project, repository, None, &changes));
                return self.render_semantic(&changes, None, &order, localizer);
            }
            let order = self.for_human(|| TreeOrder::workspace(project, repository, &changes));
            self.render_workspace(&changes, &order, localizer)
        } else {
            let from = &self.args.revisions[0];
            let to = self.args.revisions.get(1).map_or("HEAD", String::as_str);
            let snapshot = match diff::revision_snapshot(
                project.root(),
                repository,
                from,
                to,
                self.args.since_branch_point,
            ) {
                Ok(changes) => changes,
                Err(error) => return report_error(&error, localizer),
            };
            if self.args.semantic {
                let semantic = match analyze_revision_semantics(project, &snapshot, localizer) {
                    Ok(changes) => changes,
                    Err(error) => return self.report_semantic_error(&error, "semantic", localizer),
                };
                drop(snapshot.entries);
                let order = self.for_human(|| {
                    TreeOrder::semantic(project, repository, Some(&snapshot.comparison), &semantic)
                });
                return self.render_semantic(
                    &semantic,
                    Some(&snapshot.comparison),
                    &order,
                    localizer,
                );
            }
            let changes = snapshot.project_diff(project);
            drop(snapshot);
            let order = self.for_human(|| TreeOrder::revisions(project, repository, &changes));
            self.render_revisions(&changes, &order, localizer)
        }
    }

    /// Render the unchanged workspace comparison contract.
    fn render_workspace(
        &self,
        changes: &ProjectDiff,
        order: &TreeOrder,
        localizer: &Localizer,
    ) -> ExitCode {
        if self.args.raw {
            print!("{}", render_raw(changes));
            return ExitCode::SUCCESS;
        }
        match self.args.format {
            OutputFormat::Human => {
                println!(
                    "{}",
                    render_human(changes, order, localizer, styling_enabled())
                );
                ExitCode::SUCCESS
            }
            OutputFormat::Json => serialize_json(&DiffDocument::from(changes), localizer),
        }
    }

    /// Render a committed revision comparison without workspace-stage terminology.
    fn render_revisions(
        &self,
        changes: &RevisionProjectDiff,
        order: &TreeOrder,
        localizer: &Localizer,
    ) -> ExitCode {
        if self.args.raw {
            print!("{}", render_revision_raw(changes));
            return ExitCode::SUCCESS;
        }
        match self.args.format {
            OutputFormat::Human => {
                println!(
                    "{}",
                    render_revision_human(changes, order, localizer, styling_enabled())
                );
                ExitCode::SUCCESS
            }
            OutputFormat::Json => serialize_json(&RevisionDiffDocument::from(changes), localizer),
        }
    }

    /// Render semantic events through the selected human, raw or JSON contract.
    fn render_semantic(
        &self,
        changes: &SemanticDiff,
        revisions: Option<&diff::RevisionComparison>,
        order: &TreeOrder,
        localizer: &Localizer,
    ) -> ExitCode {
        if self.args.raw {
            print!("{}", render_semantic_raw(changes));
            return ExitCode::SUCCESS;
        }
        match self.args.format {
            OutputFormat::Human => {
                println!(
                    "{}",
                    render_semantic_human(changes, order, localizer, styling_enabled())
                );
                ExitCode::SUCCESS
            }
            OutputFormat::Json => {
                serialize_json(&SemanticDiffDocument::new(changes, revisions), localizer)
            }
        }
    }

    /// Present current changes while preserving the selected member order.
    fn render_workspace_group(
        &self,
        changes: &WorkspaceDiff,
        selected: &[&WorkspaceMember],
        repository: &Repository,
        localizer: &Localizer,
    ) -> ExitCode {
        if self.args.semantic {
            let semantic = match analyze_workspace_group(changes, selected, localizer) {
                Ok(changes) => changes,
                Err(error) => {
                    return self.report_semantic_error(&error, "semantic_workspace", localizer);
                }
            };
            let orders: Vec<_> = selected
                .iter()
                .zip(&semantic)
                .map(|(member, group)| {
                    self.for_human(|| {
                        TreeOrder::semantic(member.project(), repository, None, &group.diff)
                    })
                })
                .collect();
            return render_workspace_semantic(
                self.args,
                &semantic,
                &orders,
                changes
                    .workspace_files
                    .as_ref()
                    .map(WorkspaceFileDiff::Current),
                None,
                localizer,
            );
        }
        if self.args.raw {
            print!("{}", render_workspace_raw(changes));
            return ExitCode::SUCCESS;
        }
        match self.args.format {
            OutputFormat::Human => {
                let orders: Vec<_> = selected
                    .iter()
                    .zip(&changes.projects)
                    .map(|(member, changes)| {
                        self.for_human(|| {
                            TreeOrder::workspace(member.project(), repository, &changes.diff)
                        })
                    })
                    .collect();
                println!(
                    "{}",
                    render_workspace_human(changes, &orders, localizer, styling_enabled())
                );
                ExitCode::SUCCESS
            }
            OutputFormat::Json => serialize_json(&WorkspaceDiffDocument::from(changes), localizer),
        }
    }

    /// Present committed changes for the selected workspace members.
    fn render_workspace_revisions(
        &self,
        snapshot: diff::RevisionSnapshot<'_>,
        workspace: &Workspace,
        selected: &[&WorkspaceMember],
        include_workspace_files: bool,
        localizer: &Localizer,
    ) -> ExitCode {
        let repository = snapshot.repository;
        if self.args.semantic {
            let semantic = match analyze_workspace_revision_group(&snapshot, selected, localizer) {
                Ok(changes) => changes,
                Err(error) => {
                    return self.report_semantic_error(&error, "semantic_workspace", localizer);
                }
            };
            let workspace_files =
                include_workspace_files.then(|| snapshot.workspace_files(workspace));
            drop(snapshot.entries);
            let orders: Vec<_> = selected
                .iter()
                .zip(&semantic)
                .map(|(member, group)| {
                    self.for_human(|| {
                        TreeOrder::semantic(
                            member.project(),
                            repository,
                            Some(&snapshot.comparison),
                            &group.diff,
                        )
                    })
                })
                .collect();
            return render_workspace_semantic(
                self.args,
                &semantic,
                &orders,
                workspace_files.as_ref().map(WorkspaceFileDiff::Revisions),
                Some(&snapshot.comparison),
                localizer,
            );
        }
        let changes = &snapshot.workspace_diff(workspace, selected, include_workspace_files);
        drop(snapshot);
        if self.args.raw {
            print!("{}", render_workspace_revision_raw(changes));
            return ExitCode::SUCCESS;
        }
        match self.args.format {
            OutputFormat::Human => {
                let orders: Vec<_> = selected
                    .iter()
                    .zip(&changes.projects)
                    .map(|(member, changes)| {
                        self.for_human(|| {
                            TreeOrder::revisions(member.project(), repository, &changes.diff)
                        })
                    })
                    .collect();
                println!(
                    "{}",
                    render_workspace_revision_human(changes, &orders, localizer, styling_enabled())
                );
                ExitCode::SUCCESS
            }
            OutputFormat::Json => {
                serialize_json(&WorkspaceRevisionDiffDocument::from(changes), localizer)
            }
        }
    }

    /// Report a failed semantic operation while preserving a stable JSON error envelope.
    fn report_semantic_error(
        &self,
        error: &SemanticDiffError,
        kind: &'static str,
        localizer: &Localizer,
    ) -> ExitCode {
        eprintln!("{}", localizer.text("diff-semantic-error"));
        if !self.args.raw && matches!(self.args.format, OutputFormat::Json) {
            let document = SemanticErrorDocument {
                schema_version: 4,
                kind,
                status: "error",
                error: SemanticErrorDetailDocument {
                    code: semantic_error_code(error),
                },
            };
            if serialize_json(&document, localizer) == ExitCode::FAILURE {
                return ExitCode::FAILURE;
            }
        }
        ExitCode::FAILURE
    }
}

#[derive(Clone, Copy)]
enum WorkspaceFileDiff<'a> {
    Current(&'a ProjectDiff),
    Revisions(&'a RevisionProjectDiff),
}

/// Select one aggregate semantic representation without repeating analysis.
fn render_workspace_semantic(
    arguments: &DiffArgs,
    semantic: &[NamedSemanticDiff],
    orders: &[TreeOrder],
    workspace_files: Option<WorkspaceFileDiff<'_>>,
    comparison: Option<&diff::RevisionComparison>,
    localizer: &Localizer,
) -> ExitCode {
    if arguments.raw {
        print!(
            "{}",
            render_workspace_semantic_raw(semantic, workspace_files)
        );
        return ExitCode::SUCCESS;
    }
    match arguments.format {
        OutputFormat::Human => println!(
            "{}",
            render_workspace_semantic_human(
                semantic,
                orders,
                workspace_files,
                localizer,
                styling_enabled(),
            )
        ),
        OutputFormat::Json => {
            return serialize_json(
                &WorkspaceSemanticDiffDocument::new(semantic, workspace_files, comparison),
                localizer,
            );
        }
    }
    ExitCode::SUCCESS
}

/// Localize a structured diff error without leaking dependency diagnostics.
fn present_error(error: &DiffError, localizer: &Localizer) -> String {
    match error {
        DiffError::Repository(_) => localizer.text("diff-repository-error"),
        DiffError::Revision { revision, .. } => localizer.format(
            "diff-revision-error",
            &[("revision", LocalizationValue::Text(revision))],
        ),
        DiffError::MergeBase { from, to, .. } => localizer.format(
            "diff-merge-base-error",
            &[
                ("from", LocalizationValue::Text(from)),
                ("to", LocalizationValue::Text(to)),
            ],
        ),
        DiffError::ProjectOutsideRepository { .. } => {
            localizer.text("diff-project-outside-repository")
        }
    }
}

/// Print one localized diff error and return the standard runtime failure code.
fn report_error(error: &DiffError, localizer: &Localizer) -> ExitCode {
    eprintln!("{}", present_error(error, localizer));
    ExitCode::FAILURE
}

/// Execute parsed VCS options in the repository owner.
pub fn run(args: &DiffArgs, directory: &Path, localizer: &Localizer) -> ExitCode {
    DiffHandler { args }.run(directory, localizer)
}
