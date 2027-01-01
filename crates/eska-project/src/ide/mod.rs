//! Versioned Metadata API presentation, separate from CLI JSON and the project core.

mod activity;
mod analyzer;
pub(crate) mod authoring;
pub(crate) mod creation;
pub(crate) mod dto;
pub(crate) mod editing;
mod envelope;
pub(crate) mod errors;
mod events;
mod formatting;
mod forms;
mod spreadsheet_compare;
pub(crate) use forms::{form_snapshot, form_snapshot_context};
pub(crate) use spreadsheet_compare::{spreadsheet_captured_pictures, spreadsheet_compare};
mod framing;
mod metadata;
pub(crate) use metadata::{
    spreadsheet_cell, spreadsheet_cells, spreadsheet_copy_range, spreadsheet_create,
    spreadsheet_drawings, spreadsheet_format, spreadsheet_geometry, spreadsheet_insert,
    spreadsheet_paint_format, spreadsheet_regions, spreadsheet_rename_layout,
    spreadsheet_replace_text, spreadsheet_styles,
};
mod params;
mod property_presentation;
mod property_types;
mod query;
pub(crate) mod renaming;
mod resource_import;
mod runtime;
mod server;
mod source_labels;

pub(crate) const API_MINOR: u32 = 160;
const CHARACTERISTIC_VALUE_MINOR: u32 = 143;
const LARGE_DOCUMENT_DIMENSION_MINOR: u32 = 142;
const REFERENCE_NUMBER_MINOR: u32 = 141;
const REFERENCE_STRING_MINOR: u32 = 140;
const MIXED_REFERENCE_MINOR: u32 = 139;
const ACCUMULATION_NUMBER_MINOR: u32 = 138;
const ACCUMULATION_BOOLEAN_MINOR: u32 = 137;
const PROPERTY_DIAGNOSTICS_MINOR: u32 = 136;
const REGISTER_FIELD_DISCOVERY_MINOR: u32 = 135;
const XML_CONTEXT_MINOR: u32 = 134;
const OBJECT_PROPERTIES_MINOR: u32 = 134;
const PROPERTY_DISCOVERY_MINOR: u32 = 134;
const DOCUMENT_FORM_DISCOVERY_MINOR: u32 = 134;

/// Run a persistent framed protocol session without human output on stdout.
pub fn run() -> std::process::ExitCode {
    std::process::ExitCode::from(runtime::run(server::Identity::Legacy))
}

/// Run the standalone project component with its own identity and no monolithic updater capability.
pub fn serve() -> std::process::ExitCode {
    std::process::ExitCode::from(runtime::run(server::Identity::Project))
}

#[cfg(test)]
mod tests;
