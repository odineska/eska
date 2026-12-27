//! Validated edits of existing Designer properties, without serializing the document.

pub(super) mod catalog;
pub(crate) mod choice_fields;
pub(crate) mod choice_links;
pub(crate) mod choice_parameters;
mod document;
pub(crate) mod ext_dimensions;
pub(crate) mod external_hierarchy;
mod hierarchy;
pub(crate) mod lengths;
pub(crate) mod numbering;
mod patch;
pub(crate) mod predefined;
pub(crate) mod predefined_calculation_links;
pub(crate) mod predefined_characteristic;
pub(crate) mod predefined_dimensions;
pub(crate) use patch::{
    escape as escape_xml, escape_attribute, replacements_plan as xml_replacements, text_plan,
    text_replacement,
};
pub(crate) mod reference_lists;
pub(crate) mod references;
mod schema;
pub(in crate::project) use schema::style_rgb_schema;
mod standard;
pub(crate) mod style_font_height;
pub(crate) mod type_links;
pub(crate) mod type_sets;
pub(crate) mod types;
pub(crate) mod value_schema;
mod values;
mod write;
pub(crate) use write::publish_binary_in;
pub(crate) use write::publish_snapshot_in;

pub(crate) use document::EditingDocument;
pub(crate) use document::ReadOnlyProperty;
pub use document::{EditableField, FieldStep, PropertyChange, PropertyEditing};
pub use numbering::linked_field as linked_numbering_field;
pub use references::parts as reference_parts;
pub(crate) use schema::initial_field;
pub use schema::{ScalarSchema, TextDomain, ValueDomain};
pub use type_sets::TypeDomain;
pub use value_schema::reference_prefix;
pub use value_schema::{EditableValueType, ValueConstraints};

use std::{fmt::Write, io, ops::Range};

use sha2::{Digest, Sha256};

pub(crate) const MAX_SOURCE_HISTORY_STEPS: usize = 100;
pub(crate) const MAX_SOURCE_HISTORY_BYTES: usize = 8 * 1024 * 1024;

/// A replacement is always computed by the backend from a parsed property.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Replacement {
    pub range: Range<usize>,
    pub text: String,
}

/// A checked candidate retains both snapshots for conflict detection and exact undo.
#[derive(Debug)]
pub struct EditPlan {
    original: String,
    updated: String,
    replacements: Vec<Replacement>,
}

/// A related descriptor uses the same exact-byte plan as the property directly edited by the user.
#[derive(Debug)]
pub struct PropertyFileEdit {
    pub object_id: crate::project::metadata_model::ObjectId,
    pub path: std::path::PathBuf,
    pub plan: EditPlan,
}

/// Editing failures never imply that an unsuccessful write has changed the source.
#[derive(Debug)]
pub enum EditError {
    InvalidXml,
    UnsupportedValue,
    InvalidValue,
    IncompatibleProperty(crate::project::metadata_model::PropertyKey),
    Conflict,
    UnsafePath,
    ReadOnly,
    HistoryUnavailable,
    ContextRequired,
    Busy,
    RecoveryRequired,
    Io(io::Error),
}

/// Evidence available only at a specific rejection in the primary descriptor.
#[derive(Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum PropertyDiagnostic {
    UnsupportedTypeKey,
    DuplicateTypeKey,
    /// Digest of the exact buffer compared by the planner, possibly already stale.
    SourceSnapshotMismatch {
        actual: String,
    },
}

impl From<PropertyDiagnostic> for EditError {
    fn from(reason: PropertyDiagnostic) -> Self {
        match reason {
            PropertyDiagnostic::UnsupportedTypeKey | PropertyDiagnostic::DuplicateTypeKey => {
                Self::InvalidValue
            }
            PropertyDiagnostic::SourceSnapshotMismatch { .. } => Self::Conflict,
        }
    }
}

/// Structural callers keep the ordinary error, without attributing it to a property request.
#[derive(Debug)]
pub(crate) enum DocumentFailure {
    Other(EditError),
    Diagnosed(PropertyDiagnostic),
}

impl From<EditError> for DocumentFailure {
    fn from(error: EditError) -> Self {
        Self::Other(error)
    }
}

impl From<DocumentFailure> for EditError {
    fn from(failure: DocumentFailure) -> Self {
        match failure {
            DocumentFailure::Other(error) => error,
            DocumentFailure::Diagnosed(reason) => reason.into(),
        }
    }
}

/// Identify the exact source bytes, including BOM and line endings.
#[must_use]
pub fn snapshot(input: &str) -> String {
    snapshot_bytes(input.as_bytes())
}

/// Hash exact bytes, including binary resources and original line endings.
#[must_use]
pub fn snapshot_bytes(input: &[u8]) -> String {
    snapshot_digest(&Sha256::digest(input))
}

/// Hash the compact JSON display bytes without retaining the full serialized string.
///
/// # Errors
/// Returns a formatting error if JSON serialization fails.
pub fn json_snapshot(value: &serde_json::Value) -> Result<String, std::fmt::Error> {
    struct Writer(Sha256);
    impl Write for Writer {
        fn write_str(&mut self, text: &str) -> std::fmt::Result {
            self.0.update(text.as_bytes());
            Ok(())
        }
    }

    let mut writer = Writer(Sha256::new());
    write!(writer, "{value}")?;
    Ok(snapshot_digest(&writer.0.finalize()))
}

/// Bind a reviewed output to its operation family and observed source snapshot.
#[must_use]
pub fn reviewed_resource_output(family: &str, source: &str, content: &str) -> String {
    snapshot(&format!("{family}\n{source}\n{}", snapshot(content)))
}

pub(crate) fn snapshot_digest(digest: &[u8]) -> String {
    digest
        .iter()
        .fold(String::with_capacity(64), |mut output, byte| {
            let _ = write!(output, "{byte:02x}");
            output
        })
}

impl EditPlan {
    /// Validate byte boundaries once for both XML property edits and checked BSL query plans.
    pub(crate) fn from_replacements(
        input: &str,
        mut replacements: Vec<Replacement>,
    ) -> Result<Self, EditError> {
        replacements.retain(|replacement| {
            input.get(replacement.range.clone()) != Some(replacement.text.as_str())
        });
        replacements.sort_by_key(|replacement| (replacement.range.start, replacement.range.end));
        let mut end = 0;
        for replacement in &replacements {
            if replacement.range.start < end || input.get(replacement.range.clone()).is_none() {
                return Err(EditError::UnsupportedValue);
            }
            end = replacement.range.end;
        }
        let mut updated = input.to_owned();
        for replacement in replacements.iter().rev() {
            updated.replace_range(replacement.range.clone(), &replacement.text);
        }
        Ok(Self {
            original: input.to_owned(),
            updated,
            replacements,
        })
    }

    /// Dependency checks compare the planned source, including during history replay.
    #[must_use]
    pub fn original(&self) -> &str {
        &self.original
    }

    /// History replay must enforce the same extension policy as initial style scalar edits.
    pub(crate) fn changes_style_scalar(&self) -> bool {
        fn style_value(input: &str) -> Option<String> {
            let document = roxmltree::Document::parse(input).ok()?;
            document
                .descendants()
                .filter(|node| node.has_tag_name((schema::MD, "Value")))
                .find_map(|node| {
                    if schema::style_rgb_schema(node).is_some() {
                        return node.text().map(str::to_owned);
                    }
                    style_font_height::height(input, node).map(|height| height.value().to_owned())
                })
        }
        style_value(&self.original) != style_value(&self.updated)
    }

    /// Inspect the validated output without publishing it.
    #[must_use]
    pub fn output(&self) -> &str {
        &self.updated
    }

    /// Expose the minimal byte replacements for previews and regression checks.
    #[must_use]
    pub fn replacements(&self) -> &[Replacement] {
        &self.replacements
    }

    /// Whether publication can be skipped entirely, including metadata timestamps.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.replacements.is_empty()
    }

    /// Retain only changed bytes for exact undo; whole descriptors never accumulate in history.
    #[must_use]
    pub fn history(&self) -> SavedEdit {
        let mut removed = 0;
        let mut inserted = 0;
        let reverse = self
            .replacements
            .iter()
            .map(|replacement| {
                let start = replacement.range.start - removed + inserted;
                let old = self.original[replacement.range.clone()].to_owned();
                inserted += replacement.text.len();
                removed += replacement.range.len();
                Replacement {
                    range: start..start + replacement.text.len(),
                    text: old,
                }
            })
            .collect();
        SavedEdit {
            before: snapshot(&self.original),
            after: snapshot(&self.updated),
            forward: self.replacements.clone(),
            reverse,
        }
    }
}

/// Opaque replay data created exclusively from a successful backend plan.
#[derive(Clone, Debug)]
pub struct SavedEdit {
    before: String,
    after: String,
    forward: Vec<Replacement>,
    reverse: Vec<Replacement>,
}

impl SavedEdit {
    /// Check availability without reading or reconstructing the stored XML fragments.
    #[must_use]
    pub fn matches_snapshot(&self, snapshot: &str, undo: bool) -> bool {
        snapshot
            == if undo {
                self.after.as_str()
            } else {
                self.before.as_str()
            }
    }
    /// Construct an inverse plan only when the complete source still matches that history step.
    ///
    /// # Errors
    /// Returns a conflict when any part of the descriptor changed in another editor.
    pub fn replay(&self, input: &str, undo: bool) -> Result<EditPlan, EditError> {
        let (expected, replacements) = if undo {
            (&self.after, &self.reverse)
        } else {
            (&self.before, &self.forward)
        };
        if &snapshot(input) != expected {
            return Err(EditError::Conflict);
        }
        let mut updated = input.to_owned();
        for replacement in replacements.iter().rev() {
            updated.replace_range(replacement.range.clone(), &replacement.text);
        }
        Ok(EditPlan {
            original: input.to_owned(),
            updated,
            replacements: replacements.clone(),
        })
    }

    /// Bound session history by changed-byte storage as well as operation count.
    #[must_use]
    pub fn bytes(&self) -> usize {
        self.forward
            .iter()
            .chain(&self.reverse)
            .map(|edit| edit.text.len())
            .sum()
    }
}

/// Verified editing catalogs; compatibility mode and UI profile are independent.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum EditingProfile {
    Base,
    V851,
    V854,
}

#[derive(Clone, Copy, Debug, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum ProfileOrigin {
    #[default]
    Unavailable,
    Configured,
    FallbackMissing,
    FallbackUnknown,
}

impl EditingProfile {
    pub(crate) fn for_platform(version: Option<&crate::project::build::PlatformVersion>) -> Self {
        Self::selection(version).0
    }

    pub(crate) fn selection(
        version: Option<&crate::project::build::PlatformVersion>,
    ) -> (Self, ProfileOrigin) {
        match version.map(crate::project::build::PlatformVersion::series_components) {
            Some([8, 3, 27]) => (Self::Base, ProfileOrigin::Configured),
            Some([8, 5, 1]) => (Self::V851, ProfileOrigin::Configured),
            Some([8, 5, 4]) => (Self::V854, ProfileOrigin::Configured),
            None => (Self::Base, ProfileOrigin::FallbackMissing),
            Some(_) => (Self::Base, ProfileOrigin::FallbackUnknown),
        }
    }
    fn modern(self) -> bool {
        self != Self::Base
    }
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Base => "8.3.27",
            Self::V851 => "8.5.1",
            Self::V854 => "8.5.4",
        }
    }
}

pub(crate) use write::publish_binary_at;
