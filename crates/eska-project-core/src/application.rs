//! Explicit application composition and read-only analysis contexts for Designer XML.

mod activity;
mod context;
mod graph;
mod policy;
mod reference;
mod settings;
mod snapshot;

pub use activity::{ActivityProjection, Consumer, ProjectActivity};
pub use context::{
    AnalysisContext, ContextError, ContextSource, LibrarySelection, SourceRole, resolve,
    resolve_active, resolve_candidate,
};
pub(crate) use context::{repository_snapshot, standalone_snapshot};
pub(crate) use policy::RawTools;
pub use policy::{AnalyzerPolicy, CheckPolicy, ToolSettings};
pub use reference::{ReferenceError, project_application, resolve_project_reference};
pub use settings::{
    AnalysisOptions, AnalysisSettings, Application, ConfigurationReference, ExtensionScope,
    SettingsError, TargetPlatformVersion,
};
pub(crate) use settings::{RawAnalysis, RawApplication, RawConfiguration};
pub use snapshot::{ContextSnapshot, resolve_active_snapshot, resolve_snapshot};

#[cfg(test)]
mod tests;
