//! Structural metadata operations preserve owned resources and distinguish identity from references.

pub mod bootstrap;

pub(crate) mod inventory;
pub(crate) mod templates;
pub(crate) mod xml;

use std::{collections::BTreeMap, ops::Range, path::PathBuf};

use serde::{Deserialize, Serialize};

use super::{
    metadata_edit::{EditError, ScalarSchema},
    metadata_model::{MetadataKind, ModuleRole, ObjectId, PropertyKey},
    metadata_rename::NameError,
    metadata_workspace::{RefreshReport, WorkspaceError},
    metadata_write::{DirectoryChange, FileChange},
};

/// Semantic input contains metadata identities; callers never select arbitrary destination paths.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "operation",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum ObjectRequest {
    CreateDocumentForm {
        owner: ObjectId,
        name: String,
        preset: DocumentFormPreset,
        fields: Vec<String>,
        make_default: bool,
        expected_default: Option<String>,
    },
    CreateModule {
        owner: ObjectId,
        role: ModuleRole,
    },
    Copy {
        source: ObjectId,
        name: String,
        #[serde(default)]
        parent: Option<ObjectId>,
        #[serde(default)]
        property_values: BTreeMap<String, String>,
        #[serde(default)]
        property_references: BTreeMap<String, Vec<String>>,
        #[serde(default)]
        property_types: BTreeMap<String, Vec<PropertyKey>>,
    },
    Create {
        kind: MetadataKind,
        name: String,
        #[serde(default)]
        parent: Option<ObjectId>,
        #[serde(default)]
        template: Option<ObjectId>,
        #[serde(default)]
        property_values: BTreeMap<String, String>,
        #[serde(default)]
        property_references: BTreeMap<String, Vec<String>>,
        #[serde(default)]
        property_types: BTreeMap<String, Vec<PropertyKey>>,
    },
    Delete {
        object: ObjectId,
        #[serde(default)]
        force: bool,
    },
}

/// The two native-evidenced document form layouts supported by the wizard.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DocumentFormPreset {
    List,
    Card,
}

/// A semantic field identity with localized labels independent of script variant.
#[derive(Debug, Serialize)]
pub struct DocumentFormField {
    pub key: String,
    pub caption: BTreeMap<&'static str, String>,
    pub selected: bool,
}

/// Discovery does not allocate identities or write descriptors.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentFormWizard {
    pub supported: bool,
    pub default_name: String,
    pub default_form: Option<String>,
    pub fields: Vec<DocumentFormField>,
}

/// Presets read from the same two descriptors. These observations are not a prepared plan.
#[derive(Debug)]
pub struct DocumentFormDiscovery {
    pub owner_snapshot: String,
    pub configuration_snapshot: String,
    pub presets: Vec<(DocumentFormPreset, DocumentFormWizard)>,
}

/// A portable plan can be replayed only against the exact discovery inputs and reviewed result.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PreparedObject {
    pub request: ObjectRequest,
    pub source_snapshot: String,
    pub identities: BTreeMap<String, String>,
    pub expected_output_snapshot: String,
}

/// Proven semantic references are separate from source text that cannot safely be resolved.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ObjectReference {
    pub path: PathBuf,
    pub range: Range<usize>,
    pub reason: &'static str,
    pub confirmed: bool,
}

/// Actual file contents stay backend-owned; deserializing replacement bytes cannot authorize writes.
#[derive(Debug)]
pub struct ObjectPlan {
    pub prepared: PreparedObject,
    pub object_id: Option<ObjectId>,
    pub files: Vec<FileChange>,
    pub directories: Vec<DirectoryChange>,
    pub references: Vec<ObjectReference>,
    pub inputs: Vec<PathBuf>,
    pub(crate) input_checks: inventory::InputChecks,
}

/// Publication succeeded even if later client refresh needs a new session.
#[derive(Debug)]
pub struct ObjectResult {
    pub object_id: Option<ObjectId>,
    pub snapshot: String,
    pub refresh: RefreshReport,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ObjectSchema {
    pub schema_version: u32,
    pub kinds: Vec<MetadataKind>,
    pub parent: Option<ObjectId>,
    pub module_roles: Vec<ModuleRole>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name_prefix: Option<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub optional_properties: BTreeMap<String, Vec<String>>,
    pub operations: Vec<&'static str>,
    pub prepared_plans: bool,
    pub required_properties: BTreeMap<String, Vec<String>>,
    pub reference_properties: BTreeMap<String, Vec<String>>,
    pub type_properties: BTreeMap<String, Vec<String>>,
    pub unique_properties: BTreeMap<String, Vec<String>>,
}

/// A direct override for a fresh descriptor. A missing default is unknown or name-dependent.
#[derive(Debug)]
pub struct ObjectCreationProperty {
    pub schema: ScalarSchema,
    pub required: bool,
    pub default: Option<String>,
}

/// One creation-only discriminator and the required input for each alternative.
pub struct ObjectCreationVariant {
    pub property: &'static str,
    pub domain: &'static str,
    pub alternatives: &'static [(&'static str, &'static str)],
}

/// Existing clients may continue sending only `NameInDataSource`.
#[must_use]
pub fn object_creation_variant(kind: MetadataKind) -> Option<ObjectCreationVariant> {
    (kind == MetadataKind::ExternalDataTable).then_some(ObjectCreationVariant {
        property: "TableType",
        domain: "ExternalDataSourceTableType",
        alternatives: EXTERNAL_TABLE_BINDINGS,
    })
}

pub(crate) const EXTERNAL_TABLE_BINDINGS: &[(&str, &str)] = &[
    ("Table", "NameInDataSource"),
    ("Expression", "ExpressionInDataSource"),
];

/// Physical tables have a choice of data modes; expression tables have a fixed mode.
#[must_use]
pub fn creation_choice_after(
    property: &str,
    value: &str,
) -> Option<(&'static str, &'static str, &'static [&'static str])> {
    (property == "TableType" && value == "Table").then_some((
        "TableDataType",
        "ExternalDataSourceTableDataType",
        &["ObjectData", "NonobjectData"][..],
    ))
}

/// The binding must be a single, plain element. Omission uses the legacy Table default.
pub(crate) fn external_table_binding(properties: roxmltree::Node<'_, '_>) -> Option<&'static str> {
    if !properties.has_tag_name((xml::MD, "Properties")) {
        return None;
    }
    let mut modes = properties
        .children()
        .filter(|n| n.has_tag_name((xml::MD, "TableType")));
    let mode = if let Some(node) = modes.next() {
        if modes.next().is_some()
            || node.attributes().len() != 0
            || node.children().any(|child| child.is_element())
        {
            return None;
        }
        node.text()?
    } else {
        EXTERNAL_TABLE_BINDINGS[0].0
    };
    EXTERNAL_TABLE_BINDINGS
        .iter()
        .find_map(|(key, binding)| (*key == mode).then_some(*binding))
}

/// Initial selectors reuse the same domains and object choices as existing property editors.
pub struct ObjectInitialField {
    pub property: String,
    pub choices: ObjectInitialChoices,
}

pub enum ObjectInitialChoices {
    Types(Vec<super::metadata_workspace::PropertyTypeChoice>),
    References {
        multiple: bool,
        choices: Vec<super::metadata_workspace::PropertyReferenceChoice>,
    },
    Values {
        domain: String,
        values: Vec<String>,
    },
}

/// Structured failures preserve domain boundaries and never contain localized presentation text.
#[derive(Debug)]
pub enum ObjectError {
    Workspace(Box<WorkspaceError>),
    Edit(EditError),
    Name(NameError),
    Collision(ObjectId),
    Unsupported(MetadataKind),
    Invalid {
        field: &'static str,
        reason: &'static str,
    },
    RoleRightsReviewRequired,
    RoleRightDependencies {
        right: &'static str,
        missing: Vec<&'static str>,
    },
    ReviewRequired(Vec<ObjectReference>),
    Committed(Box<WorkspaceError>),
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    Identity(getrandom::Error),
    PropertyConflict {
        property: String,
        value: String,
        object: ObjectId,
    },
}

impl From<WorkspaceError> for ObjectError {
    fn from(value: WorkspaceError) -> Self {
        Self::Workspace(Box::new(value))
    }
}

impl From<EditError> for ObjectError {
    fn from(value: EditError) -> Self {
        Self::Edit(value)
    }
}

pub(crate) const fn invalid(field: &'static str, reason: &'static str) -> ObjectError {
    ObjectError::Invalid { field, reason }
}
