use super::{
    EditError, FileChange, Guard, Inputs, MD, MetadataKind, ObjectError, ObjectId, ProjectSession,
    ProjectType, WorkspaceError, exact_property, invalid, reject_adopted, snapshot_bytes,
    sole_object, verify_registration, xml,
};
use crate::project::metadata_model::{NodeId, ProjectScope};
use crate::project::metadata_objects::xml::{
    ignorable_profile_node, profile_scalar, variable_string_type,
};
use crate::project::metadata_workspace::XmlVersion;
use roxmltree::Node;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    path::PathBuf,
};

mod discovery;
pub use discovery::{
    RoleRightDependencyDetails, RoleRightsDiscovery, RoleRightsDiscoveryError,
    role_rights_request_schemas,
};

mod direct_relations;
pub use direct_relations::DirectRelations;
mod condition_edit;
pub use condition_edit::{RestrictionConditionChange, RestrictionConditionEdit};

const NS: &str = "http://v8.1c.ru/8.2/roles";
const ALLOWED: &[(&str, &[&str])] = &[
    ("Read", &[]),
    ("View", &["Read"]),
    ("Insert", &["Read"]),
    ("Update", &["Read"]),
    ("Edit", &["Read", "View", "Update"]),
    ("InteractiveInsert", &["Read", "View", "Insert"]),
];
// Verified for Catalog and Document on XML 2.20 (8.3.27.2342) and XML 2.22 (8.5.4.2072).
const DELETE_RIGHTS: &[(&str, &[&str])] = &[
    ("Delete", &["Read"]),
    (
        "InteractiveDelete",
        &["Read", "Update", "Delete", "View", "Edit"],
    ),
    (
        "InteractiveSetDeletionMark",
        &["Read", "Update", "View", "Edit"],
    ),
    (
        "InteractiveClearDeletionMark",
        &["Read", "Update", "View", "Edit"],
    ),
    (
        "InteractiveDeleteMarked",
        &["Read", "Update", "Delete", "View", "Edit"],
    ),
];
// Independently verified Catalog and Document profiles, with canonical same-owner input fields.
const INPUT_BY_STRING_RIGHTS: &[Rule] = &[("InputByString", &["Read", "View"])];
// Native XML 2.20 and 2.22 Document: Posting=Allow, RealTimePosting=Allow or Deny.
const POSTING_RIGHTS: &[Rule] = &[
    ("Posting", &["Read", "Update"]),
    ("UndoPosting", &["Read", "Update"]),
    (
        "InteractivePosting",
        &["Read", "Update", "View", "Edit", "Posting"],
    ),
    (
        "InteractivePostingRegular",
        &[
            "Read",
            "Update",
            "View",
            "Edit",
            "Posting",
            "InteractivePosting",
        ],
    ),
    (
        "InteractiveUndoPosting",
        &["Read", "Update", "View", "Edit", "UndoPosting"],
    ),
    (
        "InteractiveChangeOfPosted",
        &["Read", "Update", "View", "Edit"],
    ),
];
// Same four separately tested rights for daily or nonperiodical independent information registers
// and the verified accumulation, accounting, and calculation profiles in native XML 2.20.
const TOTALS_CONTROL_RIGHTS: &[Rule] = &[("TotalsControl", &[])];
const VERIFIED_REGISTER_RIGHTS: &[Rule] = &[
    ("Read", &[]),
    ("Update", &["Read"]),
    ("View", &["Read"]),
    ("Edit", &["Read", "Update", "View"]),
];
// Native own Report and DataProcessor, not external processors or reports.
const EXTERNAL_SOURCE_RIGHTS: &[Rule] = &[("Use", &[])];
const USE_RIGHTS: &[Rule] = &[("Use", &[]), ("View", &["Use"])];
// Subsystem visibility never implies member access; a common form only has View.
const VISIBILITY_RIGHTS: &[Rule] = &[("View", &[])];
// Own simple charts and independently verified exchange plans have stricter InteractiveInsert.
const STRICT_INSERT_RIGHTS: &[Rule] = &[
    ("Read", &[]),
    ("Update", &["Read"]),
    ("View", &["Read"]),
    ("Insert", &["Read"]),
    ("Edit", &["Read", "Update", "View"]),
    (
        "InteractiveInsert",
        &["Read", "Insert", "Update", "View", "Edit"],
    ),
];
const PROCESS_RIGHTS: &[Rule] = &[
    ("Start", &["Read", "Update"]),
    ("InteractiveStart", &["Read", "Update", "Start"]),
];
const TASK_RIGHTS: &[Rule] = &[
    ("Execute", &["Read", "Update"]),
    ("InteractiveExecute", &["Read", "Update", "Execute"]),
];
const JOURNAL_RIGHTS: &[Rule] = &[("Read", &[]), ("View", &["Read"])];
const EXCHANGE_PLAN_RIGHTS: &[Rule] = &[
    ("Read", &[]),
    ("View", &["Read"]),
    ("Update", &["Read"]),
    ("Insert", &["Read"]),
    ("Delete", &["Read"]),
    ("Edit", &["Read", "Update", "View"]),
];
// A separately verified Configuration scope; these names are not valid object grants.
const CONFIGURATION_RIGHTS: &[(&str, &[&str])] = &[
    ("ActiveUsers", &[]),
    ("AnalyticsSystemClient", &[]),
    ("Administration", &["DataAdministration"]),
    ("Automation", &[]),
    ("ConfigurationExtensionsAdministration", &[]),
    ("DataAdministration", &[]),
    ("EventLog", &[]),
    ("ExclusiveMode", &[]),
    ("ExternalConnection", &[]),
    ("InteractiveOpenExtDataProcessors", &[]),
    ("InteractiveOpenExtReports", &[]),
    ("MainWindowModeEmbeddedWorkplace", &[]),
    ("MainWindowModeFullscreenWorkplace", &[]),
    ("MainWindowModeKiosk", &[]),
    ("MainWindowModeNormal", &[]),
    ("MainWindowModeWorkplace", &[]),
    ("MobileClient", &[]),
    ("Output", &[]),
    ("SaveUserData", &[]),
    ("TechnicalSpecialistMode", &[]),
    ("ThickClient", &[]),
    ("ThinClient", &[]),
    ("UpdateDataBaseConfiguration", &[]),
    ("WebClient", &[]),
];
#[derive(Clone, Copy)]
enum Scope {
    Object,
    Deletion,
    PostingDocument,
    InputByStringDocument,
    CatalogInputByString,
    Register,
    VerifiedRegister,
    RegisterTotals,
    UseObject,
    VerifiedUseObject,
    ExternalSource,
    VerifiedExternalSource,
    Subsystem,
    VerifiedSubsystem,
    Chart,
    VerifiedChart,
    BusinessProcess,
    VerifiedBusinessProcess,
    Task,
    VerifiedTask,
    Constant,
    VerifiedConstant,
    CommonForm,
    VerifiedCommonForm,
    CommonCommand,
    VerifiedCommonCommand,
    Journal,
    VerifiedJournal,
    ExchangePlan,
    VerifiedExchangePlan { interactive: bool },
    Configuration,
    VerifiedConfiguration,
}
#[derive(Clone, Copy)]
enum ExtraRules {
    None,
    ExchangeInteractive,
    DocumentInput,
    RegisterTotals,
}
impl Scope {
    fn new(
        tag: &str,
        verified: bool,
        verified_descriptor_profile: bool,
        extra: ExtraRules,
    ) -> Self {
        match (tag, verified, verified_descriptor_profile) {
            ("Configuration", true, _) => Self::VerifiedConfiguration,
            ("Configuration", false, _) => Self::Configuration,
            ("AccumulationRegister" | "InformationRegister" | "AccountingRegister", true, true)
                if matches!(extra, ExtraRules::RegisterTotals) =>
            {
                Self::RegisterTotals
            }
            (
                "InformationRegister"
                | "AccumulationRegister"
                | "AccountingRegister"
                | "CalculationRegister",
                true,
                true,
            ) => Self::VerifiedRegister,
            (
                "InformationRegister"
                | "AccumulationRegister"
                | "AccountingRegister"
                | "CalculationRegister",
                _,
                _,
            ) => Self::Register,
            ("ExternalDataSource", true, true) => Self::VerifiedExternalSource,
            ("ExternalDataSource", _, _) => Self::ExternalSource,
            ("Report" | "DataProcessor", true, _) => Self::VerifiedUseObject,
            ("Report" | "DataProcessor", false, _) => Self::UseObject,
            ("Subsystem", true, _) => Self::VerifiedSubsystem,
            ("Subsystem", false, _) => Self::Subsystem,
            (
                "ChartOfAccounts" | "ChartOfCalculationTypes" | "ChartOfCharacteristicTypes",
                true,
                true,
            ) => Self::VerifiedChart,
            (
                "ChartOfAccounts" | "ChartOfCalculationTypes" | "ChartOfCharacteristicTypes",
                _,
                _,
            ) => Self::Chart,
            ("BusinessProcess", true, true) => Self::VerifiedBusinessProcess,
            ("BusinessProcess", _, _) => Self::BusinessProcess,
            ("Task", true, true) => Self::VerifiedTask,
            ("Task", _, _) => Self::Task,
            ("Constant", true, true) => Self::VerifiedConstant,
            ("Constant", _, _) => Self::Constant,
            ("CommonForm", true, true) => Self::VerifiedCommonForm,
            ("CommonForm", _, _) => Self::CommonForm,
            ("CommonCommand", true, true) => Self::VerifiedCommonCommand,
            ("CommonCommand", _, _) => Self::CommonCommand,
            ("DocumentJournal", true, true) => Self::VerifiedJournal,
            ("DocumentJournal", _, _) => Self::Journal,
            ("ExchangePlan", true, true) => Self::VerifiedExchangePlan {
                interactive: matches!(extra, ExtraRules::ExchangeInteractive),
            },
            ("ExchangePlan", _, _) => Self::ExchangePlan,
            ("Document", true, true) if matches!(extra, ExtraRules::DocumentInput) => {
                Self::InputByStringDocument
            }
            ("Document", true, true) => Self::PostingDocument,
            ("Catalog", true, true) => Self::CatalogInputByString,
            (_, true, _) => Self::Deletion,
            (_, false, _) => Self::Object,
        }
    }

    const fn explicit_defaults(self, enabled: bool) -> Self {
        match (self, enabled) {
            (
                Self::Deletion
                | Self::PostingDocument
                | Self::InputByStringDocument
                | Self::CatalogInputByString,
                false,
            ) => Self::Object,
            (Self::VerifiedRegister | Self::RegisterTotals, false) => Self::Register,
            (Self::VerifiedUseObject, false) => Self::UseObject,
            (Self::VerifiedExternalSource, false) => Self::ExternalSource,
            (Self::VerifiedSubsystem, false) => Self::Subsystem,
            (Self::VerifiedChart, false) => Self::Chart,
            (Self::VerifiedBusinessProcess, false) => Self::BusinessProcess,
            (Self::VerifiedTask, false) => Self::Task,
            (Self::VerifiedConstant, false) => Self::Constant,
            (Self::VerifiedCommonForm, false) => Self::CommonForm,
            (Self::VerifiedCommonCommand, false) => Self::CommonCommand,
            (Self::VerifiedJournal, false) => Self::Journal,
            (Self::VerifiedExchangePlan { .. }, false) => Self::ExchangePlan,
            (Self::VerifiedConfiguration, false) => Self::Configuration,
            _ => self,
        }
    }

    const fn is_configuration(self) -> bool {
        matches!(self, Self::Configuration | Self::VerifiedConfiguration)
    }
}
type Rule = (&'static str, &'static [&'static str]);
const LIMIT: u64 = 8 * 1024 * 1024;
type Pair<'a> = (&'a ObjectId, &'a ObjectId);

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "lowercase")]
enum TargetScope {
    Object,
    Configuration,
}
impl TargetScope {
    const fn from_kind(kind: MetadataKind) -> Self {
        match kind {
            MetadataKind::Configuration => Self::Configuration,
            _ => Self::Object,
        }
    }
}

#[derive(Clone, Serialize)]
pub struct Choice {
    id: ObjectId,
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    scope: Option<TargetScope>,
    #[serde(skip_serializing_if = "Option::is_none")]
    kind: Option<&'static str>,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Right {
    object_id: ObjectId,
    role_id: ObjectId,
    name: String,
    #[serde(flatten)]
    declaration: Declaration,
    restricted: bool,
    editable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    category: Option<&'static str>,
}
#[derive(Serialize)]
struct Declaration {
    enabled: bool,
    declared: bool,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RoleRights {
    pub snapshot: String,
    pub writable: bool,
    pub paths: Vec<PathBuf>,
    objects: Vec<Choice>,
    roles: Vec<Choice>,
    rights: Vec<Right>,
    #[serde(skip_serializing_if = "Option::is_none")]
    restrictions: Option<Restrictions>,
    #[serde(skip_serializing_if = "Option::is_none")]
    scope: Option<TargetScope>,
}
#[derive(Serialize)]
struct Restrictions {
    writable: bool,
    rights: Vec<RestrictedRight>,
    templates: Vec<RestrictionTemplate>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RestrictedRight {
    name: String,
    blocks: Vec<RestrictionBlock>,
    unmodeled_xml: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RestrictionBlock {
    fields: Vec<String>,
    condition: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    template_reference: Option<LocalTemplateReference>,
    unmodeled_xml: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RestrictionTemplate {
    name: Option<String>,
    condition: Option<String>,
    unmodeled_xml: bool,
}

#[derive(Serialize)]
struct LocalTemplateReference {
    name: String,
    provenance: LocalTemplateProvenance,
}

#[derive(Serialize)]
enum LocalTemplateProvenance {
    #[serde(rename = "localDefinition")]
    Defined,
    #[serde(rename = "noLocalDefinition")]
    NotDefined,
    #[serde(rename = "ambiguousLocalDefinition")]
    Ambiguous,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RoleChange {
    name: String,
    enabled: bool,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RightDelta {
    name: String,
    before: Option<bool>,
    after: bool,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RoleEdit {
    snapshot: String,
    output_snapshot: String,
    changed: bool,
    changes: Vec<RightDelta>,
    pub paths: Vec<PathBuf>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum RestrictionProfile {
    Xml220,
    Xml222,
}

fn restriction_read_profile(
    requested: bool,
    root: Node<'_, '_>,
    version: &str,
) -> Option<RestrictionProfile> {
    if !requested || !native_taxi_modes(root, version) {
        return None;
    }
    match version {
        "2.20" => Some(RestrictionProfile::Xml220),
        "2.22" => Some(RestrictionProfile::Xml222),
        _ => None,
    }
}

struct Source {
    inputs: Inputs,
    paths: Vec<PathBuf>,
    bytes: Vec<u8>,
    snapshot: String,
    object_name: String,
    version: String,
    diagnostics: SourceDiagnostics,
    writable: bool,
    explicit_only: bool,
    restrictions_profile: Option<RestrictionProfile>,
    scope: Scope,
}
const fn bad() -> ObjectError {
    invalid("rights", "unsupported_role_rights")
}

// Only the opt-in configuration workflow distinguishes source failures.
// Legacy CLI, RPC and extension profiles keep the original short error.
#[derive(Clone, Copy)]
enum SourceDiagnostics {
    Legacy,
    Discovery,
}

impl SourceDiagnostics {
    const fn failure(self, reason: &'static str) -> ObjectError {
        match self {
            Self::Legacy => bad(),
            Self::Discovery => invalid("rights", reason),
        }
    }

    fn check_version(
        self,
        root: Node<'_, '_>,
        expected: &str,
        mismatch: &'static str,
    ) -> Result<(), ObjectError> {
        match root.attribute("version") {
            Some(actual) if actual == expected => Ok(()),
            Some(actual) if XmlVersion::is_well_formed(actual) => Err(self.failure(mismatch)),
            _ => Err(bad()),
        }
    }
}

const fn kind_tag(kind: MetadataKind) -> Option<&'static str> {
    match kind {
        MetadataKind::Configuration => Some("Configuration"),
        MetadataKind::Catalog => Some("Catalog"),
        MetadataKind::Document => Some("Document"),
        MetadataKind::DocumentJournal => Some("DocumentJournal"),
        MetadataKind::ExchangePlan => Some("ExchangePlan"),
        MetadataKind::InformationRegister => Some("InformationRegister"),
        MetadataKind::AccumulationRegister => Some("AccumulationRegister"),
        MetadataKind::AccountingRegister => Some("AccountingRegister"),
        MetadataKind::CalculationRegister => Some("CalculationRegister"),
        MetadataKind::ChartOfAccounts => Some("ChartOfAccounts"),
        MetadataKind::ChartOfCalculationTypes => Some("ChartOfCalculationTypes"),
        MetadataKind::ChartOfCharacteristicTypes => Some("ChartOfCharacteristicTypes"),
        MetadataKind::BusinessProcess => Some("BusinessProcess"),
        MetadataKind::Task => Some("Task"),
        MetadataKind::Constant => Some("Constant"),
        MetadataKind::CommonForm => Some("CommonForm"),
        MetadataKind::CommonCommand => Some("CommonCommand"),
        MetadataKind::Report => Some("Report"),
        MetadataKind::DataProcessor => Some("DataProcessor"),
        MetadataKind::ExternalDataSource => Some("ExternalDataSource"),
        MetadataKind::Subsystem => Some("Subsystem"),
        _ => None,
    }
}
fn children<'a, 'i>(node: Node<'a, 'i>, name: &'static str) -> impl Iterator<Item = Node<'a, 'i>> {
    node.children().filter(move |n| n.has_tag_name((NS, name)))
}
fn unique<'a, 'i>(
    node: Node<'a, 'i>,
    name: &'static str,
) -> Result<Option<Node<'a, 'i>>, ObjectError> {
    let mut list = children(node, name);
    let first = list.next();
    if list.next().is_some() {
        return Err(bad());
    }
    Ok(first)
}
fn scalar<'a>(node: Node<'a, '_>) -> Result<&'a str, ObjectError> {
    if node.children().any(|n| !n.is_text()) {
        return Err(bad());
    }
    node.text().ok_or_else(bad)
}
fn bool_value(value: &str) -> Result<bool, ObjectError> {
    match value {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(bad()),
    }
}
struct Fact<'a, 'i> {
    value: Node<'a, 'i>,
    enabled: bool,
    restricted: bool,
}
struct Parsed<'a, 'i> {
    object: Option<Node<'a, 'i>>,
    facts: BTreeMap<&'a str, Fact<'a, 'i>>,
    explicit_defaults: bool,
    scope: Scope,
}
// Only the canonical explicit default-off declaration admits new grants and
// verified rule families. Already declared legacy base rows remain separate.
fn canonical_default_off(root: Node<'_, '_>) -> Result<bool, ObjectError> {
    let mut default = None;
    let mut foreign = false;
    for node in root
        .children()
        .filter(|node| node.is_element() && node.tag_name().name() == "setForNewObjects")
    {
        if node.has_tag_name((NS, "setForNewObjects")) {
            if default.replace(node).is_some() {
                return Err(bad());
            }
        } else {
            foreign = true;
        }
    }
    let Some(default) = default else {
        return Ok(false);
    };
    Ok(scalar(default)? == "false" && !foreign && default.attributes().len() == 0)
}
fn parse<'a, 'i>(root: Node<'a, 'i>, source: &Source) -> Result<Parsed<'a, 'i>, ObjectError> {
    if !root.has_tag_name((NS, "Rights")) {
        return Err(bad());
    }
    source.diagnostics.check_version(
        root,
        &source.version,
        "role_rights_source_version_mismatch",
    )?;
    let explicit_defaults = canonical_default_off(root)? && !source.explicit_only;
    let mut object = None;
    for node in children(root, "object") {
        let name = scalar(unique(node, "name")?.ok_or_else(bad)?)?;
        if name == source.object_name && object.replace(node).is_some() {
            return Err(bad());
        }
    }
    let mut facts = BTreeMap::new();
    if let Some(object) = object {
        for node in children(object, "right") {
            let name = scalar(unique(node, "name")?.ok_or_else(bad)?)?;
            let value = unique(node, "value")?.ok_or_else(bad)?;
            let enabled = bool_value(scalar(value)?)?;
            let restricted = node.children().any(|n| {
                n.is_element() && !n.has_tag_name((NS, "name")) && !n.has_tag_name((NS, "value"))
            });
            if facts
                .insert(
                    name,
                    Fact {
                        value,
                        enabled,
                        restricted,
                    },
                )
                .is_some()
            {
                return Err(bad());
            }
        }
    }
    Ok(Parsed {
        object,
        facts,
        explicit_defaults,
        scope: source.scope.explicit_defaults(explicit_defaults),
    })
}
fn restriction_scalar<'a>(node: Node<'a, '_>) -> Option<&'a str> {
    (node.attributes().len() == 0)
        .then(|| scalar(node).ok())
        .flatten()
}

fn restriction_payload(node: Node<'_, '_>, fields: &[&str], repeated: Option<&str>) -> bool {
    node.attributes().len() != 0
        || node.children().any(|child| {
            if child.is_text() {
                return !child.text().unwrap_or_default().trim().is_empty();
            }
            if !child.is_element() {
                return true;
            }
            let name = child.tag_name();
            name.namespace() != Some(NS)
                || !(fields.contains(&name.name()) || repeated == Some(name.name()))
                || (repeated != Some(name.name()) && restriction_scalar(child).is_none())
        })
}

fn local_template_name(condition: &str) -> Option<&str> {
    let token = condition.trim().strip_prefix('#')?;
    let name = token.strip_suffix("()").unwrap_or(token);
    let mut chars = name.chars();
    // Only the standalone spellings in the native fixtures. Other 1C text is opaque.
    (chars.next().is_some_and(|c| c == '_' || c.is_alphabetic())
        && chars.all(|c| c == '_' || c.is_alphanumeric()))
    .then_some(name)
}

fn restriction_read(
    root: Node<'_, '_>,
    parsed: &Parsed<'_, '_>,
) -> Result<Restrictions, ObjectError> {
    let value = |node, name| {
        unique(node, name)
            .ok()
            .flatten()
            .and_then(restriction_scalar)
            .map(str::to_owned)
    };
    let templates: Vec<_> = children(root, "restrictionTemplate")
        .map(|node| {
            let name = value(node, "name");
            let condition = value(node, "condition");
            RestrictionTemplate {
                unmodeled_xml: name.is_none()
                    || condition.is_none()
                    || restriction_payload(node, &["name", "condition"], None),
                name,
                condition,
            }
        })
        .collect();
    let mut index = BTreeMap::<&str, (usize, bool)>::new();
    for template in &templates {
        if let Some(name) = template.name.as_deref() {
            let entry = index.entry(name).or_default();
            entry.0 += 1;
            entry.1 |= template.unmodeled_xml;
        }
    }
    let template_reference = |condition: &str| {
        let name = local_template_name(condition)?;
        let provenance = match index.get(name) {
            None => LocalTemplateProvenance::NotDefined,
            Some((1, false)) => LocalTemplateProvenance::Defined,
            Some(_) => LocalTemplateProvenance::Ambiguous,
        };
        Some(LocalTemplateReference {
            name: name.to_owned(),
            provenance,
        })
    };
    let mut rights = Vec::new();
    if let Some(object) = parsed.object {
        for node in children(object, "right") {
            let name = scalar(unique(node, "name")?.ok_or_else(bad)?)?;
            let fact = parsed.facts.get(name).ok_or_else(bad)?;
            if !fact.restricted {
                continue;
            }
            let blocks = children(node, "restrictionByCondition")
                .map(|block| {
                    let condition = value(block, "condition");
                    let mut unmodeled_xml = condition.is_none()
                        || restriction_payload(block, &["field", "condition"], None);
                    let fields = children(block, "field")
                        .filter_map(|field| {
                            let text = restriction_scalar(field);
                            unmodeled_xml |= text.is_none();
                            text.map(str::to_owned)
                        })
                        .collect();
                    RestrictionBlock {
                        fields,
                        template_reference: condition.as_deref().and_then(template_reference),
                        condition,
                        unmodeled_xml,
                    }
                })
                .collect();
            rights.push(RestrictedRight {
                name: name.to_owned(),
                blocks,
                unmodeled_xml: restriction_payload(
                    node,
                    &["name", "value"],
                    Some("restrictionByCondition"),
                ),
            });
        }
    }
    Ok(Restrictions {
        writable: false,
        rights,
        templates,
    })
}

fn rules(p: &Parsed<'_, '_>) -> impl Iterator<Item = (&'static str, &'static [&'static str])> {
    let sections: [&[Rule]; 3] = match p.scope {
        Scope::Object => [ALLOWED, &[], &[]],
        Scope::Deletion => [ALLOWED, DELETE_RIGHTS, &[]],
        Scope::PostingDocument | Scope::InputByStringDocument => {
            [ALLOWED, DELETE_RIGHTS, POSTING_RIGHTS]
        }
        Scope::CatalogInputByString => [ALLOWED, DELETE_RIGHTS, INPUT_BY_STRING_RIGHTS],
        Scope::Configuration
        | Scope::Register
        | Scope::UseObject
        | Scope::ExternalSource
        | Scope::Subsystem
        | Scope::Chart
        | Scope::BusinessProcess
        | Scope::Task
        | Scope::Constant
        | Scope::CommonForm
        | Scope::CommonCommand
        | Scope::Journal
        | Scope::ExchangePlan => [&[], &[], &[]],
        Scope::VerifiedSubsystem | Scope::VerifiedCommonForm | Scope::VerifiedCommonCommand => {
            [VISIBILITY_RIGHTS, &[], &[]]
        }
        Scope::VerifiedChart | Scope::VerifiedExchangePlan { interactive: true } => {
            [STRICT_INSERT_RIGHTS, DELETE_RIGHTS, &[]]
        }
        Scope::VerifiedBusinessProcess => [STRICT_INSERT_RIGHTS, DELETE_RIGHTS, PROCESS_RIGHTS],
        Scope::VerifiedTask => [STRICT_INSERT_RIGHTS, DELETE_RIGHTS, TASK_RIGHTS],
        Scope::VerifiedJournal => [JOURNAL_RIGHTS, &[], &[]],
        Scope::VerifiedExchangePlan { interactive: false } => [EXCHANGE_PLAN_RIGHTS, &[], &[]],
        Scope::VerifiedUseObject => [USE_RIGHTS, &[], &[]],
        Scope::VerifiedExternalSource => [EXTERNAL_SOURCE_RIGHTS, &[], &[]],
        Scope::VerifiedRegister | Scope::VerifiedConstant => [VERIFIED_REGISTER_RIGHTS, &[], &[]],
        Scope::RegisterTotals => [VERIFIED_REGISTER_RIGHTS, TOTALS_CONTROL_RIGHTS, &[]],
        Scope::VerifiedConfiguration => [CONFIGURATION_RIGHTS, &[], &[]],
    };
    let document_input = matches!(p.scope, Scope::InputByStringDocument)
        .then_some(INPUT_BY_STRING_RIGHTS)
        .into_iter()
        .flatten();
    sections
        .into_iter()
        .flatten()
        .chain(document_input)
        .copied()
}

fn editable(name: &str, p: &Parsed<'_, '_>) -> bool {
    rules(p).any(|(right, _)| right == name)
        // Do not write a second representation alongside the legacy alias.
        && !(p.scope.is_configuration() && name == "TechnicalSpecialistMode" && p.facts.contains_key("AllFunctionsMode"))
        && p.facts
            .get(name)
            .map_or(p.explicit_defaults, |f| !f.restricted)
}
fn configuration_category(name: &str) -> Option<&'static str> {
    if !CONFIGURATION_RIGHTS.iter().any(|(right, _)| *right == name) {
        return None;
    }
    Some(match name {
        "AnalyticsSystemClient"
        | "Automation"
        | "ExternalConnection"
        | "MobileClient"
        | "ThickClient"
        | "ThinClient"
        | "WebClient" => "clients",
        "InteractiveOpenExtDataProcessors"
        | "InteractiveOpenExtReports"
        | "MainWindowModeEmbeddedWorkplace"
        | "MainWindowModeFullscreenWorkplace"
        | "MainWindowModeKiosk"
        | "MainWindowModeNormal"
        | "MainWindowModeWorkplace"
        | "Output"
        | "SaveUserData" => "interaction",
        _ => "administration",
    })
}
fn display(p: &Parsed<'_, '_>, (object, role): Pair<'_>) -> Vec<Right> {
    let names: std::collections::BTreeSet<_> = p
        .facts
        .keys()
        .copied()
        .chain(
            rules(p)
                .map(|(name, _)| name)
                .filter(|name| p.explicit_defaults || p.facts.contains_key(name)),
        )
        .collect();
    names
        .into_iter()
        .filter(|name| {
            !p.scope.is_configuration()
                || match *name {
                    "AllFunctionsMode" => !p.facts.contains_key("TechnicalSpecialistMode"),
                    "TechnicalSpecialistMode" => {
                        !p.facts.contains_key("AllFunctionsMode")
                            || p.facts.contains_key("TechnicalSpecialistMode")
                    }
                    _ => true,
                }
        })
        .map(|name| Right {
            object_id: object.clone(),
            role_id: role.clone(),
            name: name.to_owned(),
            declaration: Declaration {
                enabled: p.facts.get(name).is_some_and(|f| f.enabled),
                declared: p.facts.contains_key(name),
            },
            restricted: p.facts.get(name).is_some_and(|f| f.restricted),
            editable: editable(name, p),
            category: p
                .scope
                .is_configuration()
                .then(|| configuration_category(name))
                .flatten(),
        })
        .collect()
}

fn unmodeled_enabled(p: &Parsed<'_, '_>) -> bool {
    p.facts
        .iter()
        .any(|(name, fact)| fact.enabled && !rules(p).any(|(known, _)| known == *name))
}

fn validate_dependencies(
    p: &Parsed<'_, '_>,
    overrides: &BTreeMap<&str, bool>,
) -> Result<(), RoleRightsDiscoveryError> {
    let enabled = |name: &str| discovery::effective_enabled(p, overrides, name);
    for (name, deps) in rules(p) {
        if !enabled(name) {
            continue;
        }
        let verified = matches!(
            p.scope,
            Scope::VerifiedRegister
                | Scope::RegisterTotals
                | Scope::VerifiedUseObject
                | Scope::VerifiedSubsystem
                | Scope::VerifiedChart
                | Scope::VerifiedBusinessProcess
                | Scope::VerifiedTask
                | Scope::VerifiedConstant
                | Scope::VerifiedCommonForm
                | Scope::VerifiedJournal
                | Scope::VerifiedExchangePlan { .. }
        ) || !ALLOWED.iter().any(|(right, _)| *right == name);
        let granting =
            overrides.get(name) == Some(&true) && !p.facts.get(name).is_some_and(|f| f.enabled);
        let details = discovery::dependency_details(p, overrides, name, deps, granting);
        if !verified && details.has_disabled() {
            return Err(details.failure(true));
        }
        let affected =
            overrides.contains_key(name) || deps.iter().any(|dep| overrides.contains_key(dep));
        if (granting || (verified && affected)) && !details.is_empty() {
            return Err(details.failure(false));
        }
    }
    // Do not remove base grants while native dependencies outside our known set are enabled.
    if overrides.iter().any(|(name, enabled)| {
        !enabled
            && p.facts.get(name).is_some_and(|fact| fact.enabled)
            && (p.scope.is_configuration()
                || ["Read", "Update", "Insert", "View", "Delete", "Edit"].contains(name)
                || (matches!(
                    p.scope,
                    Scope::VerifiedUseObject | Scope::VerifiedExternalSource
                ) && *name == "Use")
                || (matches!(
                    p.scope,
                    Scope::PostingDocument | Scope::InputByStringDocument
                ) && ["Posting", "UndoPosting", "InteractivePosting"].contains(name)))
    }) && unmodeled_enabled(p)
    {
        return Err(invalid("rights", "role_right_dependencies_unknown").into());
    }
    Ok(())
}

fn update(
    text: &str,
    root: Node<'_, '_>,
    p: &Parsed<'_, '_>,
    source: &Source,
    changes: &[RoleChange],
) -> Result<(String, Vec<RightDelta>), RoleRightsDiscoveryError> {
    if changes.is_empty() || changes.len() > rules(p).count() {
        return Err(bad().into());
    }
    let mut overrides = BTreeMap::new();
    for change in changes {
        if !editable(&change.name, p)
            || overrides
                .insert(change.name.as_str(), change.enabled)
                .is_some()
        {
            return Err(bad().into());
        }
    }
    validate_dependencies(p, &overrides)?;
    let mut edits = Vec::new();
    let mut delta = Vec::new();
    let mut added = String::new();
    for (name, enabled) in overrides {
        if let Some(f) = p.facts.get(name) {
            if f.enabled == enabled {
                continue;
            }
            let span = f.value.range();
            let start = span.start + text[span.clone()].find('>').ok_or_else(bad)? + 1;
            let end = span.start + text[span].rfind('<').ok_or_else(bad)?;
            if text.get(start..end) != Some(if f.enabled { "true" } else { "false" }) {
                return Err(bad().into());
            }
            edits.push((start, end, enabled.to_string()));
            delta.push(RightDelta {
                name: name.to_owned(),
                before: Some(f.enabled),
                after: enabled,
            });
        } else if enabled {
            delta.push(RightDelta {
                name: name.to_owned(),
                before: None,
                after: true,
            });
            write!(
                added,
                "<right><name>{name}</name><value>true</value></right>"
            )
            .map_err(|_| bad())?;
        }
    }
    if !added.is_empty() {
        let owner = p.object.unwrap_or(root);
        // Insert only into explicit unprefixed 1C blocks; do not normalize other layouts.
        if owner.lookup_namespace_uri(None) != Some(NS) {
            return Err(bad().into());
        }
        let span = owner.range();
        let tag = if p.object.is_some() {
            "</object>"
        } else {
            "</Rights>"
        };
        let at = span.end.checked_sub(tag.len()).ok_or_else(bad)?;
        if text.get(at..span.end) != Some(tag) {
            return Err(bad().into());
        }
        if p.object.is_none() {
            if source
                .object_name
                .chars()
                .any(|c| matches!(c, '&' | '<' | '>'))
            {
                return Err(bad().into());
            }
            added = format!(
                "<object><name>{}</name>{added}</object>",
                source.object_name
            );
        }
        edits.push((at, at, added));
    }
    edits.sort_unstable_by_key(|(start, ..)| std::cmp::Reverse(*start));
    let mut out = text.to_owned();
    for (start, end, new) in edits {
        out.replace_range(start..end, &new);
    }
    if out.len() as u64 > LIMIT {
        return Err(bad().into());
    }
    Ok((out, delta))
}

impl ProjectSession {
    /// List role/object choices or inspect a specific declared pair.
    /// # Errors
    /// Invalid objects, role declarations or unsupported XML.
    pub fn role_rights(
        &mut self,
        object: Option<&ObjectId>,
        role: Option<&ObjectId>,
    ) -> Result<RoleRights, ObjectError> {
        self.read_role_rights(object, role, false)
    }

    /// Inspect stored restrictions for one declared pair. Never evaluates or writes them.
    /// # Errors
    /// Invalid objects, role declarations or an unverified profile.
    pub fn role_rights_with_restrictions(
        &mut self,
        object: Option<&ObjectId>,
        role: Option<&ObjectId>,
    ) -> Result<RoleRights, ObjectError> {
        if object.zip(role).is_none() {
            return Err(invalid("rights", "role_restrictions_require_pair"));
        }
        self.read_role_rights(object, role, true)
    }

    fn read_role_rights(
        &mut self,
        object: Option<&ObjectId>,
        role: Option<&ObjectId>,
        include_restrictions: bool,
    ) -> Result<RoleRights, ObjectError> {
        let prefix = match self.project().configuration().project_type() {
            ProjectType::Configuration => None,
            ProjectType::Extension => Some(
                self.extension_authoring_prefix_220(&mut Inputs::default())?
                    .ok_or_else(bad)?,
            ),
            _ => return Err(bad()),
        };
        let matching_prefix = |entry: &super::super::ObjectSummary| {
            prefix
                .as_deref()
                .is_none_or(|prefix| own_name(&entry.name, prefix))
        };
        let choice = |entry: &super::super::ObjectSummary| Choice {
            id: entry.id.clone(),
            name: entry.name.clone(),
            scope: (entry.kind != MetadataKind::Role).then(|| TargetScope::from_kind(entry.kind)),
            kind: kind_tag(entry.kind),
        };
        let objects = self
            .objects
            .values()
            .filter(|o| {
                o.parent.is_none()
                    && kind_tag(o.kind).is_some()
                    && (o.kind != MetadataKind::Configuration
                        || self.root() == &NodeId::Object(o.id.clone()))
                    && (prefix.is_none() || o.kind == MetadataKind::Catalog)
                    && matching_prefix(o)
                    && object.is_none_or(|id| id == &o.id)
            })
            .map(choice)
            .collect();
        let roles = self
            .objects
            .values()
            .filter(|o| {
                o.parent.is_none()
                    && o.kind == MetadataKind::Role
                    && matching_prefix(o)
                    && role.is_none_or(|id| id == &o.id)
            })
            .map(choice)
            .collect();
        let mut state = RoleRights {
            snapshot: String::new(),
            writable: false,
            paths: Vec::new(),
            objects,
            roles,
            rights: Vec::new(),
            restrictions: None,
            scope: None,
        };
        if let (Some(object), Some(role)) = (object, role) {
            let source = self.role_source((object, role), include_restrictions)?;
            let text = std::str::from_utf8(&source.bytes).map_err(|_| bad())?;
            let doc = xml::document(text)?;
            let parsed = parse(doc.root_element(), &source)?;
            if include_restrictions {
                if source.restrictions_profile.is_none() || !parsed.explicit_defaults {
                    return Err(invalid("rights", "unsupported_role_restrictions_profile"));
                }
                state.restrictions = Some(restriction_read(doc.root_element(), &parsed)?);
            }
            state.rights = display(&parsed, (object, role));
            state.scope = Some(if source.scope.is_configuration() {
                TargetScope::Configuration
            } else {
                TargetScope::Object
            });
            state.snapshot = source.snapshot;
            state.writable = source.writable && rules(&parsed).next().is_some();
            state.paths = source.paths;
        }
        Ok(state)
    }

    /// Preview or publish exact role source edits against reviewed snapshots.
    /// # Errors
    /// Rejects stale snapshots, invalid declarations and protected source.
    pub fn edit_role_rights(
        &mut self,
        object: &ObjectId,
        role: &ObjectId,
        snapshot: &str,
        requested: &[RoleChange],
        output: Option<&str>,
    ) -> Result<RoleEdit, ObjectError> {
        let guard = edit_guard(self.project(), output.is_some())?;
        let source = self.role_source((object, role), false)?;
        self.finish_role_edit(
            (object, role),
            source,
            Review {
                snapshot,
                requested,
                output,
                reject_noop: false,
            },
            guard.as_ref(),
        )
        .map_err(RoleRightsDiscoveryError::into_object_error)
    }

    fn finish_role_edit(
        &mut self,
        (object, role): Pair<'_>,
        source: Source,
        review: Review<'_>,
        guard: Option<&Guard>,
    ) -> Result<RoleEdit, RoleRightsDiscoveryError> {
        let Review {
            snapshot,
            requested,
            output,
            reject_noop,
        } = review;
        if snapshot != source.snapshot {
            return Err(ObjectError::RoleRightsReviewRequired.into());
        }
        if !source.writable {
            return Err(EditError::ReadOnly.into());
        }
        let text = std::str::from_utf8(&source.bytes).map_err(|_| bad())?;
        let doc = xml::document(text)?;
        let root = doc.root_element();
        let parsed = parse(root, &source)?;
        if rules(&parsed).next().is_none() {
            return Err(EditError::ReadOnly.into());
        }
        let (next, delta) = update(text, root, &parsed, &source, requested)?;
        let out = snapshot_bytes(
            &serde_json::to_vec(&(
                "role-rights:review:v2",
                object,
                role,
                snapshot,
                snapshot_bytes(next.as_bytes()),
            ))
            .map_err(|_| EditError::InvalidValue)?,
        );
        if output.is_some_and(|output| output != out) {
            return Err(ObjectError::RoleRightsReviewRequired.into());
        }
        let changed = next != text;
        if reject_noop && output.is_some() && !changed {
            return Err(invalid("rights", "role_rights_no_changes").into());
        }
        if let Some(guard) = guard
            && changed
        {
            self.publish_template_body(
                guard,
                &source.inputs,
                FileChange {
                    path: source.paths.last().ok_or_else(bad)?.clone(),
                    before: Some(source.bytes),
                    after: Some(next.into_bytes()),
                },
            )?;
        }
        Ok(RoleEdit {
            snapshot: source.snapshot,
            output_snapshot: out,
            changed,
            changes: delta,
            paths: if changed {
                vec![source.paths.last().ok_or_else(bad)?.clone()]
            } else {
                Vec::new()
            },
        })
    }

    fn role_source(
        &self,
        (object, role): Pair<'_>,
        include_restrictions: bool,
    ) -> Result<Source, ObjectError> {
        let mut current = Self::open(self.source.reopen().map_err(WorkspaceError::Source)?)?;
        current.source_protections = self.source_protections.clone();
        Self::role_source_in(&mut current, (object, role), include_restrictions, None)
    }

    fn role_source_in(
        current: &mut Self,
        (object, role): Pair<'_>,
        include_restrictions: bool,
        discovery_inputs: Option<(Inputs, &discovery::Documents<'_>)>,
    ) -> Result<Source, ObjectError> {
        let scoped = discovery_inputs.is_some();
        let (mut inputs, documents) = match discovery_inputs {
            Some((inputs, documents)) => (inputs, Some(documents)),
            None => (Inputs::default(), None),
        };
        let (extension, diagnostics) = match current.project().configuration().project_type() {
            ProjectType::Configuration if scoped => (false, SourceDiagnostics::Discovery),
            ProjectType::Configuration => (false, SourceDiagnostics::Legacy),
            ProjectType::Extension => (true, SourceDiagnostics::Legacy),
            _ => return Err(bad()),
        };
        let configuration = current.root() == &NodeId::Object(object.clone());
        if extension && configuration {
            return Err(EditError::ReadOnly.into());
        }
        let object_entry = if configuration {
            current.object(object)?.clone()
        } else {
            current.reveal_declared_object(object)?
        };
        let role_entry = current.reveal_declared_object(role)?;
        let tag = kind_tag(object_entry.kind).ok_or_else(bad)?;
        if configuration != (object_entry.kind == MetadataKind::Configuration)
            || role_entry.kind != MetadataKind::Role
            || role_entry.parent.is_some()
            || object_entry.parent.is_some()
        {
            return Err(bad());
        }
        let object_desc = declared_descriptor(current, object)?;
        let role_desc = declared_descriptor(current, role)?;
        let root_desc = current.source.descriptor().to_owned();
        let path = role_desc.with_extension("").join("Ext/Rights.xml");
        let root_path = current.project().source().to_owned();
        let root = root_path.as_path();
        if extension {
            verify_extension(current, &mut inputs, documents, &object_entry, &role_entry)?;
        }
        let root_xml = inputs.required(root, &root_desc)?;
        let root_document;
        let root_node = if let Some(documents) = documents {
            documents.get(&root_desc).ok_or_else(bad)?.root_element()
        } else {
            root_document = xml::document(std::str::from_utf8(&root_xml).map_err(|_| bad())?)?;
            root_document.root_element()
        };
        let version = root_node
            .attribute("version")
            .filter(|version| matches!(*version, "2.20" | "2.22"))
            .ok_or_else(bad)?;
        let evidence = verify_targets(
            &mut inputs,
            documents,
            root,
            root_node,
            (version, diagnostics),
            (&role_desc, &role_entry.name),
            (&object_desc, tag, &object_entry.name),
        )?;
        let verified = !extension && verified_platform(current, root_node, (version, tag))?;
        let want_restrictions = include_restrictions && verified && tag == "Document";
        let (scope, profile_path) = select_scope(
            evidence,
            verified,
            root_node,
            current,
            &mut inputs,
            (root, tag, version, &object_desc),
        )?;
        let bytes = inputs
            .read_with_limit(root, &path, LIMIT)?
            .ok_or_else(|| diagnostics.failure("role_rights_source_missing"))?;
        let writable = rights_writable(current, root, role, (&role_desc, &path), scoped)?;
        let snapshot = role_revision(current, &inputs, (object, role))?;
        Ok(Source {
            inputs,
            paths: source_paths(
                root_desc,
                (!configuration).then_some(object_desc),
                role_desc,
                profile_path,
                path,
            ),
            bytes,
            snapshot,
            object_name: format!("{tag}.{}", object_entry.name),
            version: version.to_owned(),
            diagnostics,
            writable,
            explicit_only: extension,
            restrictions_profile: restriction_read_profile(want_restrictions, root_node, version),
            scope,
        })
    }
}

#[derive(Clone, Copy)]
struct Review<'a> {
    snapshot: &'a str,
    requested: &'a [RoleChange],
    output: Option<&'a str>,
    reject_noop: bool,
}

fn edit_guard(
    project: &crate::project::Project,
    apply: bool,
) -> Result<Option<Guard>, ObjectError> {
    let guard = apply.then(|| Guard::acquire(project.root())).transpose()?;
    if let Some(guard) = &guard {
        guard.check_clear(project.source())?;
    }
    Ok(guard)
}

// This local proof is intentionally checkout-bound but shared by CLI and RPC.
fn role_revision(
    current: &ProjectSession,
    inputs: &Inputs,
    (object, role): Pair<'_>,
) -> Result<String, ObjectError> {
    let identity = |path| {
        std::fs::canonicalize(path)
            .map_err(|_| invalid("snapshot", "role_rights_project_identity_unavailable"))
    };
    let root = identity(current.project().root())?;
    let source = identity(current.project().source())?;
    let member = match current.scope() {
        ProjectScope::Standalone => None,
        ProjectScope::Member(name) => Some(name.as_str()),
    };
    inputs.snapshot(&(
        "role-rights:revision:v2",
        root.as_os_str().as_encoded_bytes(),
        source.as_os_str().as_encoded_bytes(),
        member,
        object,
        role,
    ))
}

fn declared_descriptor(current: &ProjectSession, id: &ObjectId) -> Result<PathBuf, ObjectError> {
    current
        .source
        .object_descriptor(id)
        .map_err(WorkspaceError::Source)?
        .map(|location| location.path)
        .ok_or_else(bad)
}

fn verify_extension(
    current: &mut ProjectSession,
    inputs: &mut Inputs,
    documents: Option<&discovery::Documents<'_>>,
    object: &crate::project::metadata_workspace::ObjectSummary,
    role: &crate::project::metadata_workspace::ObjectSummary,
) -> Result<(), ObjectError> {
    let prefix = if let Some(documents) = documents {
        let document = |id| {
            documents
                .get(&declared_descriptor(current, id)?)
                .ok_or_else(bad)
        };
        current.scoped_role_extension_prefix(
            documents.get(current.source.descriptor()).ok_or_else(bad)?,
            [
                (&object.id, document(&object.id)?),
                (&role.id, document(&role.id)?),
            ],
        )?
    } else {
        current.extension_authoring_prefix_220(inputs)?
    }
    .ok_or_else(bad)?;
    if object.kind != MetadataKind::Catalog
        || !own_name(&object.name, &prefix)
        || !own_name(&role.name, &prefix)
        || (documents.is_none()
            && (!current.extension_owns_role_target_220(&object.id, inputs)?
                || !current.extension_owns_role_target_220(&role.id, inputs)?))
    {
        return Err(EditError::ReadOnly.into());
    }
    Ok(())
}

fn rights_writable(
    current: &mut ProjectSession,
    root: &std::path::Path,
    role: &ObjectId,
    (role_desc, path): (&std::path::Path, &std::path::Path),
    scoped: bool,
) -> Result<bool, ObjectError> {
    let editable = if scoped {
        current.can_edit_paths(role, &[role_desc.to_owned(), path.to_owned()])?
    } else {
        current.can_edit(role, role_desc)? && current.can_edit(role, path)?
    };
    Ok(editable
        && !std::fs::metadata(root.join(path))
            .map_err(EditError::Io)?
            .permissions()
            .readonly())
}

fn source_paths(
    root: PathBuf,
    object: Option<PathBuf>,
    role: PathBuf,
    profile: Option<PathBuf>,
    rights: PathBuf,
) -> Vec<PathBuf> {
    [Some(root), object, Some(role), profile, Some(rights)]
        .into_iter()
        .flatten()
        .collect()
}

fn verify_targets(
    inputs: &mut Inputs,
    documents: Option<&discovery::Documents<'_>>,
    root: &std::path::Path,
    root_node: Node<'_, '_>,
    (version, diagnostics): (&str, SourceDiagnostics),
    (role, role_name): (&std::path::Path, &str),
    (object, tag, name): (&std::path::Path, &str, &str),
) -> Result<DescriptorProfile, ObjectError> {
    let mut verify = |path: &std::path::Path, tag: &str, name: &str| {
        if let Some(documents) = documents {
            let bytes = read_rights_descriptor(inputs, root, path, tag)?;
            let document = documents.get(path).ok_or_else(bad)?;
            verify_descriptor_xml(document, tag, name, version, bytes.len(), diagnostics)
        } else {
            verify_descriptor(inputs, root, path, tag, name, version)
        }
    };
    verify_registration(root_node, "Configuration", "Role", role_name)?;
    verify(role, "Role", role_name)?;
    if tag == "Configuration" {
        let node = sole_object(root_node, "Configuration")?;
        if !exact_property(node, "Name", name)? {
            return Err(EditError::Conflict.into());
        }
        reject_adopted(node)?;
        Ok(DescriptorProfile::Simple(false))
    } else {
        verify_registration(root_node, "Configuration", tag, name)?;
        verify(object, tag, name)
    }
}

enum DescriptorProfile {
    Simple(bool),
    PostingDocument,
    InputByStringDocument,
    CatalogInputByString,
    IndependentInformationRegister,
    RecorderSubordinateInformationRegister,
    VerifiedAccumulationRegister,
    RegisterTotals,
    VerifiedSimpleChart,
    SimpleCharacteristicChart,
    Chart {
        reference: TypedReference,
        accounting_totals: bool,
    },
    BusinessProcess(TypedReference),
    WorkflowTask,
    SimpleConstant,
    ManagedCommonForm,
    SimpleCommonCommand,
    EmptyExternalSource,
    JournalMembers(BTreeSet<String>),
    ExchangeContent,
}

impl DescriptorProfile {
    fn check(
        self,
        verified_platform: bool,
        root_node: Node<'_, '_>,
        current: &ProjectSession,
        inputs: &mut Inputs,
        (root, version, object_desc): (&std::path::Path, &str, &std::path::Path),
    ) -> (bool, Option<PathBuf>) {
        match self {
            // These have separate native matrices for the applicable platforms.
            Self::PostingDocument
            | Self::InputByStringDocument
            | Self::IndependentInformationRegister
            | Self::VerifiedAccumulationRegister
            | Self::RegisterTotals
            | Self::VerifiedSimpleChart => (verified_platform, None),
            Self::SimpleCharacteristicChart
            | Self::CatalogInputByString
            | Self::WorkflowTask
            | Self::SimpleConstant
            | Self::SimpleCommonCommand
            | Self::RecorderSubordinateInformationRegister => (
                verified_platform && native_taxi_modes(root_node, version),
                None,
            ),
            Self::EmptyExternalSource => {
                // Capture absence without listing or reading potential connection files.
                let supported = verified_platform
                    && native_taxi_modes(root_node, version)
                    && inputs
                        .directory(root, &object_desc.with_extension(""))
                        .is_ok_and(|exists| !exists);
                (supported, None)
            }
            Self::ManagedCommonForm
                if verified_platform && native_taxi_modes(root_node, version) =>
            {
                let path = verified_common_form_body(inputs, root, object_desc, version);
                (path.is_some(), path)
            }
            // The platform allowlist applies to the register. Referencing a chart
            // captures its identity and does not enable its own rights editor.
            Self::Chart {
                reference: chart, ..
            } if verified_platform => {
                let path = verified_reference(root_node, current, inputs, root, &chart, version)
                    .map(|(path, _)| path);
                (path.is_some(), path)
            }
            Self::BusinessProcess(task)
                if verified_platform && native_taxi_modes(root_node, version) =>
            {
                let path = verified_reference(root_node, current, inputs, root, &task, version)
                    .filter(|(_, profile)| matches!(profile, Self::WorkflowTask))
                    .map(|(path, _)| path);
                (path.is_some(), path)
            }
            Self::JournalMembers(members) => (
                verified_platform && journal_registration(root_node, &members).is_ok(),
                None,
            ),
            Self::ExchangeContent if verified_platform => {
                let path = verified_exchange_content(root_node, inputs, root, object_desc, version);
                (path.is_some(), path)
            }
            // A verified 2.22 platform does not qualify other 2.20 descriptor profiles.
            _ if version != "2.20" => (false, None),
            Self::Simple(profile) => (profile, None),
            Self::Chart { .. }
            | Self::BusinessProcess(_)
            | Self::ExchangeContent
            | Self::ManagedCommonForm => (false, None),
        }
    }
}

fn select_scope(
    evidence: DescriptorProfile,
    verified: bool,
    root_node: Node<'_, '_>,
    current: &ProjectSession,
    inputs: &mut Inputs,
    (root, tag, version, object_desc): (&std::path::Path, &str, &str, &std::path::Path),
) -> Result<(Scope, Option<PathBuf>), ObjectError> {
    let document_input = matches!(evidence, DescriptorProfile::InputByStringDocument)
        && native_taxi_modes(root_node, version);
    let register_totals = matches!(
        evidence,
        DescriptorProfile::RegisterTotals
            | DescriptorProfile::Chart {
                accounting_totals: true,
                ..
            }
    ) && native_taxi_modes(root_node, version);
    let (descriptor_profile, profile_path) = evidence.check(
        verified,
        root_node,
        current,
        inputs,
        (root, version, object_desc),
    );
    // Preserve the six ordinary rights on previously admitted XML 2.20 modes.
    let extra = if tag == "ExchangePlan"
        && verified
        && descriptor_profile
        && (version == "2.22" || exact_platform_modes(root_node, "Version8_3_27")?)
    {
        ExtraRules::ExchangeInteractive
    } else if document_input {
        ExtraRules::DocumentInput
    } else if register_totals {
        ExtraRules::RegisterTotals
    } else {
        ExtraRules::None
    };
    Ok((
        Scope::new(tag, verified, descriptor_profile, extra),
        profile_path,
    ))
}

struct TypedReference {
    kind: MetadataKind,
    tag: &'static str,
    name: String,
}

fn profile_field<'a, 'i>(node: Node<'a, 'i>, key: &str) -> Option<Node<'a, 'i>> {
    let properties = node
        .children()
        .find(|child| child.has_tag_name((MD, "Properties")))?;
    field_in_properties(properties, key)
}

fn field_in_properties<'a, 'i>(properties: Node<'a, 'i>, key: &str) -> Option<Node<'a, 'i>> {
    let mut fields = properties
        .children()
        .filter(|child| child.is_element() && child.tag_name().name() == key);
    let field = fields.next()?;
    (fields.next().is_none() && field.has_tag_name((MD, key)) && field.attributes().len() == 0)
        .then_some(field)
}

fn exact_profile_value<'a>(node: Node<'a, '_>, key: &str) -> Result<Option<&'a str>, ObjectError> {
    let mut properties = node
        .children()
        .filter(|child| child.has_tag_name((MD, "Properties")));
    let Some(field) = properties
        .next()
        .and_then(|props| field_in_properties(props, key))
    else {
        return Ok(None);
    };
    if properties.next().is_some() {
        return Err(EditError::InvalidXml.into());
    }
    Ok(profile_scalar(field, (MD, key)).and_then(|_| field.text().map(str::trim)))
}

fn exact_profile_property(node: Node<'_, '_>, key: &str, value: &str) -> Result<bool, ObjectError> {
    Ok(exact_profile_value(node, key)? == Some(value))
}

fn empty_profile_fields(node: Node<'_, '_>, keys: &[&str]) -> bool {
    keys.iter().all(|key| {
        profile_field(node, key).is_some_and(|field| field.children().all(ignorable_profile_node))
    })
}

// Match only requested declarations in one pass over the already captured root.
fn journal_registration(root: Node<'_, '_>, members: &BTreeSet<String>) -> Result<(), ObjectError> {
    let owner = sole_object(root, "Configuration")?;
    let mut collections = owner
        .children()
        .filter(|node| node.has_tag_name((MD, "ChildObjects")));
    let collection = collections.next().ok_or(EditError::Conflict)?;
    if collections.next().is_some() {
        return Err(EditError::Conflict.into());
    }
    let mut confirmed = BTreeSet::new();
    for declaration in collection
        .children()
        .filter(|node| node.has_tag_name((MD, "Document")))
    {
        if let Some(name) = declaration
            .text()
            .map(str::trim)
            .filter(|name| members.contains(*name))
            && (!super::is_scalar_xml(declaration) || !confirmed.insert(name))
        {
            return Err(EditError::Conflict.into());
        }
    }
    if confirmed.len() != members.len() {
        return Err(EditError::Conflict.into());
    }
    Ok(())
}

// Native cases cover journals with one and two registered documents.
fn journal_members(node: Node<'_, '_>) -> Option<BTreeSet<String>> {
    let membership = profile_field(node, "RegisteredDocuments")?;
    let mut members = BTreeSet::new();
    for item in membership
        .children()
        .filter(|child| !ignorable_profile_node(*child))
    {
        if !members.insert(journal_member(item)?) {
            return None;
        }
    }
    (!members.is_empty()).then_some(members)
}

fn journal_member(item: Node<'_, '_>) -> Option<String> {
    const XR: &str = "http://v8.1c.ru/8.3/xcf/readable";
    const XSI: &str = "http://www.w3.org/2001/XMLSchema-instance";
    if !item.has_tag_name((XR, "Item")) || item.attributes().len() != 1 {
        return None;
    }
    let (prefix, local) = item.attribute((XSI, "type"))?.split_once(':')?;
    if local != "MDObjectRef" || item.lookup_namespace_uri(Some(prefix)) != Some(XR) {
        return None;
    }
    let mut text = item.children().filter(|child| !child.is_comment());
    let value = text.next().filter(Node::is_text)?.text()?.trim();
    let name = value.strip_prefix("Document.")?;
    (text.next().is_none() && !name.is_empty() && !name.contains('.')).then(|| name.to_owned())
}

fn verified_exchange_content(
    configuration: Node<'_, '_>,
    inputs: &mut Inputs,
    root: &std::path::Path,
    descriptor: &std::path::Path,
    version: &str,
) -> Option<PathBuf> {
    let path = descriptor.with_extension("").join("Ext/Content.xml");
    let bytes = inputs.read_with_limit(root, &path, 64 * 1024).ok()??;
    let doc = xml::document(std::str::from_utf8(&bytes).ok()?).ok()?;
    let xml::SimpleExchangeContent::Document(member) =
        xml::simple_exchange_content(doc.root_element(), version)?
    else {
        return None;
    };
    verify_registration(configuration, "Configuration", "Document", member).ok()?;
    Some(path)
}

fn typed_reference(
    node: Node<'_, '_>,
    kind: MetadataKind,
    key: &'static str,
) -> Result<Option<TypedReference>, ObjectError> {
    let Some(value) = profile_field(node, key)
        .and_then(|field| field.text())
        .map(str::trim)
    else {
        return Ok(None);
    };
    let Some((prefix, name)) = value.split_once('.') else {
        return Ok(None);
    };
    Ok((prefix == key
        && !name.is_empty()
        && !name.contains('.')
        && exact_property(node, key, value)?)
    .then(|| TypedReference {
        kind,
        tag: key,
        name: name.to_owned(),
    }))
}

fn verified_reference(
    root_node: Node<'_, '_>,
    current: &ProjectSession,
    inputs: &mut Inputs,
    root: &std::path::Path,
    reference: &TypedReference,
    version: &str,
) -> Option<(PathBuf, DescriptorProfile)> {
    verify_registration(root_node, "Configuration", reference.tag, &reference.name).ok()?;
    let id = ObjectId::from_parts(None, reference.kind.as_str(), &reference.name);
    let descriptor = current.source.object_descriptor(&id).ok()??;
    if !descriptor.inline.is_empty() {
        return None;
    }
    let profile = verify_descriptor(
        inputs,
        root,
        &descriptor.path,
        reference.tag,
        &reference.name,
        version,
    )
    .ok()?;
    Some((descriptor.path, profile))
}

fn read_rights_descriptor(
    inputs: &mut Inputs,
    root: &std::path::Path,
    path: &std::path::Path,
    tag: &str,
) -> Result<Vec<u8>, ObjectError> {
    if tag == "CommonCommand" {
        return Ok(inputs
            .read_with_limit(root, path, 64 * 1024)?
            .ok_or(EditError::Conflict)?);
    }
    inputs.required(root, path)
}

fn verify_descriptor(
    inputs: &mut Inputs,
    root: &std::path::Path,
    path: &std::path::Path,
    tag: &str,
    name: &str,
    version: &str,
) -> Result<DescriptorProfile, ObjectError> {
    let bytes = read_rights_descriptor(inputs, root, path, tag)?;
    let doc = xml::document(std::str::from_utf8(&bytes).map_err(|_| bad())?)?;
    verify_descriptor_xml(
        &doc,
        tag,
        name,
        version,
        bytes.len(),
        SourceDiagnostics::Legacy,
    )
}

fn verify_descriptor_xml(
    doc: &roxmltree::Document<'_>,
    tag: &str,
    name: &str,
    version: &str,
    size: usize,
    diagnostics: SourceDiagnostics,
) -> Result<DescriptorProfile, ObjectError> {
    diagnostics.check_version(
        doc.root_element(),
        version,
        "role_rights_descriptor_version_mismatch",
    )?;
    let node = sole_object(doc.root_element(), tag)?;
    if !exact_property(node, "Name", name)? {
        return Err(EditError::Conflict.into());
    }
    reject_adopted(node)?;
    if tag == "DocumentJournal"
        && exact_profile_property(node, "UseStandardCommands", "true")?
        && let Some(members) = journal_members(node)
    {
        return Ok(DescriptorProfile::JournalMembers(members));
    }
    if tag == "ExchangePlan"
        && exact_profile_property(node, "DistributedInfoBase", "false")?
        && exact_profile_property(node, "IncludeConfigurationExtensions", "false")?
        && exact_profile_property(node, "UseStandardCommands", "false")?
    {
        return Ok(DescriptorProfile::ExchangeContent);
    }
    if let Some(profile) = ordinary_document_or_catalog_profile(node, tag, name, (version, size))? {
        return Ok(profile);
    }
    if tag == "InformationRegister"
        && let Some(profile) = explicit_information_register_profile(node, version, size)?
    {
        return Ok(profile);
    }
    if tag == "AccumulationRegister"
        && let Some(profile) = accumulation_register_profile(node, version, size)?
    {
        return Ok(profile);
    }
    if matches!(tag, "BusinessProcess" | "Task") {
        return workflow_descriptor(node, tag, version);
    }
    if tag == "ChartOfCharacteristicTypes" {
        return Ok(
            if matches!(version, "2.20" | "2.22") && simple_characteristic_chart(node)? {
                DescriptorProfile::SimpleCharacteristicChart
            } else {
                DescriptorProfile::Simple(false)
            },
        );
    }
    if matches!(tag, "ChartOfAccounts" | "ChartOfCalculationTypes") {
        return simple_account_or_calculation_chart(node, tag, version);
    }
    if tag == "ExternalDataSource" {
        return Ok(
            if matches!(version, "2.20" | "2.22") && empty_external_source(node, name) {
                DescriptorProfile::EmptyExternalSource
            } else {
                DescriptorProfile::Simple(false)
            },
        );
    }
    if matches!(tag, "Constant" | "CommonForm" | "CommonCommand") {
        return constant_or_common_item_profile(node, tag, version);
    }
    linked_or_legacy_profile(node, tag, (version, size))
}

fn accumulation_register_profile(
    node: Node<'_, '_>,
    version: &str,
    descriptor_size: usize,
) -> Result<Option<DescriptorProfile>, ObjectError> {
    if !matches!(version, "2.20" | "2.22") || (version == "2.20" && descriptor_size > 64 * 1024) {
        return Ok(None);
    }
    if !matches!(
        exact_profile_value(node, "RegisterType")?,
        Some("Balance" | "Turnovers")
    ) {
        return Ok(None);
    }
    if descriptor_size <= 64 * 1024
        && exact_profile_property(node, "EnableTotalsSplitting", "true")?
        && exact_profile_property(node, "DataLockControlMode", "Managed")?
        && exact_profile_property(node, "UseStandardCommands", "true")?
    {
        return Ok(Some(DescriptorProfile::RegisterTotals));
    }
    Ok((version == "2.22").then_some(DescriptorProfile::VerifiedAccumulationRegister))
}

fn linked_or_legacy_profile(
    node: Node<'_, '_>,
    tag: &str,
    (version, descriptor_size): (&str, usize),
) -> Result<DescriptorProfile, ObjectError> {
    let chart = match tag {
        "AccountingRegister" if exact_profile_property(node, "Correspondence", "false")? => {
            Some((MetadataKind::ChartOfAccounts, "ChartOfAccounts"))
        }
        "CalculationRegister"
            if exact_profile_property(node, "Periodicity", "Month")?
                && exact_profile_property(node, "ActionPeriod", "false")?
                && exact_profile_property(node, "BasePeriod", "false")?
                && empty_profile_fields(node, &["Schedule", "ScheduleValue", "ScheduleDate"]) =>
        {
            Some((
                MetadataKind::ChartOfCalculationTypes,
                "ChartOfCalculationTypes",
            ))
        }
        _ => None,
    };
    if let Some((kind, key)) = chart
        && let Some(chart) = typed_reference(node, kind, key)?
    {
        let accounting_totals = tag == "AccountingRegister"
            && matches!(version, "2.20" | "2.22")
            && descriptor_size <= 64 * 1024
            && exact_profile_property(node, "Correspondence", "false")?
            && exact_profile_property(node, "UseStandardCommands", "true")?
            && exact_profile_property(node, "DataLockControlMode", "Managed")?
            && exact_profile_property(node, "EnableTotalsSplitting", "false")?;
        return Ok(DescriptorProfile::Chart {
            reference: chart,
            accounting_totals,
        });
    }
    Ok(DescriptorProfile::Simple(match tag {
        "InformationRegister" => {
            exact_property(node, "WriteMode", "Independent")?
                && (exact_property(node, "InformationRegisterPeriodicity", "Day")?
                    || exact_property(node, "InformationRegisterPeriodicity", "Nonperiodical")?)
        }
        "AccumulationRegister" => {
            exact_property(node, "RegisterType", "Balance")?
                || exact_property(node, "RegisterType", "Turnovers")?
        }
        _ => false,
    }))
}

fn ordinary_document_or_catalog_profile(
    node: Node<'_, '_>,
    tag: &str,
    name: &str,
    (version, descriptor_size): (&str, usize),
) -> Result<Option<DescriptorProfile>, ObjectError> {
    // Reuse the descriptor projection already loaded and parsed by role_rights.
    // Large objects remain eligible for all previous rights.
    let bounded = descriptor_size <= 64 * 1024;
    if tag == "Document" && posting_profile(node, version)? {
        let input = matches!(version, "2.20" | "2.22")
            && bounded
            && exact_profile_property(node, "Posting", "Allow")?
            && exact_profile_property(node, "RealTimePosting", "Deny")?
            && exact_profile_property(node, "CreateOnInput", "Use")?
            && input_by_string_fields(node, tag, name, &["Number"])?;
        return Ok(Some(if input {
            DescriptorProfile::InputByStringDocument
        } else {
            DescriptorProfile::PostingDocument
        }));
    }
    Ok((tag == "Catalog"
        && matches!(version, "2.20" | "2.22")
        && bounded
        && input_by_string_fields(node, tag, name, &["Description", "Code"])?)
    .then_some(DescriptorProfile::CatalogInputByString))
}

fn input_by_string_fields(
    node: Node<'_, '_>,
    tag: &str,
    name: &str,
    expected_fields: &[&str],
) -> Result<bool, ObjectError> {
    const XR: &str = "http://v8.1c.ru/8.3/xcf/readable";
    let Some(input) = profile_field(node, "InputByString") else {
        return Ok(false);
    };
    let mut fields = input
        .children()
        .filter(|child| !ignorable_profile_node(*child));
    for field in expected_fields {
        let expected = format!("{tag}.{name}.StandardAttribute.{field}");
        if fields
            .next()
            .and_then(|item| profile_scalar(item, (XR, "Field")))
            != Some(expected.as_str())
        {
            return Ok(false);
        }
    }
    if fields.next().is_some() {
        return Ok(false);
    }
    for (field, value) in [
        ("SearchStringModeOnInputByString", "Begin"),
        ("FullTextSearchOnInputByString", "DontUse"),
        ("ChoiceDataGetModeOnInputByString", "Directly"),
    ] {
        if !exact_profile_property(node, field, value)? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn empty_external_source(node: Node<'_, '_>, name: &str) -> bool {
    const XR: &str = "http://v8.1c.ru/8.3/xcf/readable";
    fn children<'a, 'i>(node: Node<'a, 'i>) -> impl Iterator<Item = Node<'a, 'i>> {
        node.children()
            .filter(|child| !ignorable_profile_node(*child))
    }
    let mut parts = children(node);
    let (Some(info), Some(props), Some(contents), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    if !info.has_tag_name((MD, "InternalInfo"))
        || !props.has_tag_name((MD, "Properties"))
        || !contents.has_tag_name((MD, "ChildObjects"))
        || [info, props, contents]
            .iter()
            .any(|part| part.attributes().len() != 0)
        || children(contents).next().is_some()
    {
        return false;
    }

    let mut generated = children(info);
    for category in ["Manager", "TablesManager", "CubesManager"] {
        let Some(entry) = generated.next() else {
            return false;
        };
        if !entry.has_tag_name((XR, "GeneratedType"))
            || entry.attributes().len() != 2
            || entry.attribute("category") != Some(category)
            || entry.attribute("name") != Some(&format!("ExternalDataSource{category}.{name}"))
        {
            return false;
        }
        let mut ids = children(entry);
        for id in ["TypeId", "ValueId"] {
            if ids
                .next()
                .and_then(|field| profile_scalar(field, (XR, id)))
                .is_none_or(|value| !xml::valid_uuid(value))
            {
                return false;
            }
        }
        if ids.next().is_some() {
            return false;
        }
    }
    generated.next().is_none()
        && children(props).count() == 4
        && profile_field(node, "Name").and_then(|field| profile_scalar(field, (MD, "Name")))
            == Some(name)
        && empty_profile_fields(node, &["Synonym", "Comment"])
        && profile_field(node, "DataLockControlMode")
            .and_then(|field| profile_scalar(field, (MD, "DataLockControlMode")))
            == Some("Automatic")
}

fn simple_account_or_calculation_chart(
    node: Node<'_, '_>,
    tag: &str,
    version: &str,
) -> Result<DescriptorProfile, ObjectError> {
    let eligible = exact_profile_property(node, "UseStandardCommands", "true")?
        && if tag == "ChartOfAccounts" {
            exact_profile_property(node, "MaxExtDimensionCount", "0")?
                && empty_profile_fields(node, &["ExtDimensionTypes"])
        } else {
            exact_profile_property(node, "DependenceOnCalculationTypes", "DontUse")?
                && exact_profile_property(node, "ActionPeriodUse", "false")?
                && empty_profile_fields(node, &["BaseCalculationTypes"])
        };
    Ok(if version == "2.22" && eligible {
        DescriptorProfile::VerifiedSimpleChart
    } else {
        DescriptorProfile::Simple(eligible)
    })
}

fn constant_or_common_item_profile(
    node: Node<'_, '_>,
    tag: &str,
    version: &str,
) -> Result<DescriptorProfile, ObjectError> {
    if tag == "CommonCommand" {
        return common_command_profile(node, version);
    }
    if !matches!(version, "2.20" | "2.22")
        || !exact_profile_property(node, "UseStandardCommands", "true")?
    {
        return Ok(DescriptorProfile::Simple(false));
    }
    if tag == "Constant"
        && profile_field(node, "Type").is_some_and(variable_string_type)
        && empty_profile_fields(node, &["DefaultForm"])
        && exact_profile_property(node, "PasswordMode", "false")?
        && exact_profile_property(node, "DataHistory", "DontUse")?
        && exact_profile_property(node, "UpdateDataHistoryImmediatelyAfterWrite", "false")?
        && exact_profile_property(
            node,
            "ExecuteAfterWriteDataHistoryVersionProcessing",
            "false",
        )?
    {
        return Ok(DescriptorProfile::SimpleConstant);
    }
    if tag == "CommonForm"
        && exact_profile_property(node, "FormType", "Managed")?
        && (version == "2.20"
            || exact_profile_property(node, "UseInInterfaceCompatibilityMode", "Any")?)
        && profile_field(node, "UsePurposes").is_some_and(managed_application_purposes)
    {
        return Ok(DescriptorProfile::ManagedCommonForm);
    }
    Ok(DescriptorProfile::Simple(false))
}

fn common_command_profile(
    node: Node<'_, '_>,
    version: &str,
) -> Result<DescriptorProfile, ObjectError> {
    let mut parts = node
        .children()
        .filter(|child| !ignorable_profile_node(*child));
    if !matches!(version, "2.20" | "2.22")
        || !empty_profile_fields(node, &["CommandParameterType"])
        || !parts.next().is_some_and(|child| {
            child.has_tag_name((MD, "Properties")) && child.attributes().len() == 0
        })
        || parts.next().is_some()
    {
        return Ok(DescriptorProfile::Simple(false));
    }
    for (field, value) in [
        ("Group", "FormCommandBarImportant"),
        ("Representation", "Auto"),
        ("IncludeHelpInContents", "false"),
        ("ParameterUseMode", "Single"),
        ("ModifiesData", "false"),
        ("OnMainServerUnavalableBehavior", "Auto"),
    ] {
        if !exact_profile_property(node, field, value)? {
            return Ok(DescriptorProfile::Simple(false));
        }
    }
    Ok(DescriptorProfile::SimpleCommonCommand)
}

fn managed_application_purposes(node: Node<'_, '_>) -> bool {
    const V8: &str = "http://v8.1c.ru/8.1/data/core";
    const APP: &str = "http://v8.1c.ru/8.2/managed-application/core";
    const XSI: &str = "http://www.w3.org/2001/XMLSchema-instance";
    let mut choices = node
        .children()
        .filter(|child| !ignorable_profile_node(*child));
    for label in ["PlatformApplication", "MobilePlatformApplication"] {
        let Some(choice) = choices.next() else {
            return false;
        };
        let Some((prefix, local)) = choice
            .attribute((XSI, "type"))
            .and_then(|value| value.split_once(':'))
        else {
            return false;
        };
        if !choice.has_tag_name((V8, "Value"))
            || choice.attributes().len() != 1
            || local != "ApplicationUsePurpose"
            || choice.lookup_namespace_uri(Some(prefix)) != Some(APP)
            || !super::is_scalar_xml(choice)
            || choice.text().map(str::trim) != Some(label)
        {
            return false;
        }
    }
    choices.next().is_none()
}

fn verified_common_form_body(
    inputs: &mut Inputs,
    root: &std::path::Path,
    descriptor: &std::path::Path,
    version: &str,
) -> Option<PathBuf> {
    const LOGFORM: &str = "http://v8.1c.ru/8.3/xcf/logform";
    let path = descriptor.with_extension("").join("Ext/Form.xml");
    let bytes = inputs.read_with_limit(root, &path, 64 * 1024).ok()??;
    let document = xml::document(std::str::from_utf8(&bytes).ok()?).ok()?;
    let form = document.root_element();
    (form.has_tag_name((LOGFORM, "Form")) && form.attribute("version") == Some(version))
        .then_some(path)
}

fn workflow_descriptor(
    node: Node<'_, '_>,
    tag: &str,
    version: &str,
) -> Result<DescriptorProfile, ObjectError> {
    if !matches!(version, "2.20" | "2.22")
        || !empty_child_objects(node)
        || !empty_profile_fields(node, &["Characteristics", "BasedOn"])
        || !exact_profile_property(node, "UseStandardCommands", "true")?
        || !exact_profile_property(node, "NumberType", "String")?
        || !exact_profile_property(node, "NumberAllowedLength", "Variable")?
        || !exact_profile_property(node, "DataHistory", "DontUse")?
        || !exact_profile_property(node, "UpdateDataHistoryImmediatelyAfterWrite", "false")?
        || !exact_profile_property(
            node,
            "ExecuteAfterWriteDataHistoryVersionProcessing",
            "false",
        )?
    {
        return Ok(DescriptorProfile::Simple(false));
    }
    if tag == "BusinessProcess"
        && exact_profile_property(node, "NumberPeriodicity", "Nonperiodical")?
        && exact_profile_property(node, "CreateTaskInPrivilegedMode", "true")?
        && let Some(task) = typed_reference(node, MetadataKind::Task, "Task")?
    {
        return Ok(DescriptorProfile::BusinessProcess(task));
    }
    if tag == "Task"
        && exact_profile_property(node, "TaskNumberAutoPrefix", "DontUse")?
        && empty_profile_fields(
            node,
            &["Addressing", "MainAddressingAttribute", "CurrentPerformer"],
        )
    {
        return Ok(DescriptorProfile::WorkflowTask);
    }
    Ok(DescriptorProfile::Simple(false))
}

fn empty_child_objects(node: Node<'_, '_>) -> bool {
    let mut children = node
        .children()
        .filter(|child| child.is_element() && child.tag_name().name() == "ChildObjects");
    children.next().is_some_and(|group| {
        group.has_tag_name((MD, "ChildObjects"))
            && group.attributes().len() == 0
            && group.children().all(ignorable_profile_node)
    }) && children.next().is_none()
}

fn simple_characteristic_chart(node: Node<'_, '_>) -> Result<bool, ObjectError> {
    Ok(empty_child_objects(node)
        && exact_profile_property(node, "UseStandardCommands", "true")?
        && exact_profile_property(node, "Hierarchical", "false")?
        && empty_profile_fields(node, &["CharacteristicExtValues", "Characteristics"])
        && profile_field(node, "Type").is_some_and(variable_string_type)
        && exact_profile_property(node, "DataHistory", "DontUse")?
        && exact_profile_property(node, "UpdateDataHistoryImmediatelyAfterWrite", "false")?
        && exact_profile_property(
            node,
            "ExecuteAfterWriteDataHistoryVersionProcessing",
            "false",
        )?)
}

fn explicit_information_register_profile(
    node: Node<'_, '_>,
    version: &str,
    descriptor_size: usize,
) -> Result<Option<DescriptorProfile>, ObjectError> {
    if matches!(version, "2.20" | "2.22")
        && descriptor_size <= 64 * 1024
        && independent_day_slice_totals_profile(node)?
    {
        return Ok(Some(DescriptorProfile::RegisterTotals));
    }
    if matches!(version, "2.20" | "2.22")
        && exact_profile_property(node, "WriteMode", "RecorderSubordinate")?
        && (exact_profile_property(node, "InformationRegisterPeriodicity", "Nonperiodical")?
            || (version == "2.22"
                && exact_profile_property(node, "InformationRegisterPeriodicity", "Day")?))
        && exact_profile_property(node, "MainFilterOnPeriod", "false")?
        && exact_profile_property(node, "DataHistory", "DontUse")?
        && exact_profile_property(node, "UpdateDataHistoryImmediatelyAfterWrite", "false")?
        && exact_profile_property(
            node,
            "ExecuteAfterWriteDataHistoryVersionProcessing",
            "false",
        )?
    {
        return Ok(Some(
            DescriptorProfile::RecorderSubordinateInformationRegister,
        ));
    }
    if version == "2.22"
        && exact_profile_property(node, "WriteMode", "Independent")?
        && (exact_profile_property(node, "InformationRegisterPeriodicity", "Day")?
            || (exact_profile_property(node, "InformationRegisterPeriodicity", "Nonperiodical")?
                && exact_profile_property(node, "MainFilterOnPeriod", "false")?)
            || (exact_profile_property(node, "InformationRegisterPeriodicity", "Month")?
                && exact_profile_property(node, "MainFilterOnPeriod", "true")?
                && exact_profile_property(node, "DataHistory", "DontUse")?
                && exact_profile_property(
                    node,
                    "UpdateDataHistoryImmediatelyAfterWrite",
                    "false",
                )?
                && exact_profile_property(
                    node,
                    "ExecuteAfterWriteDataHistoryVersionProcessing",
                    "false",
                )?))
    {
        return Ok(Some(DescriptorProfile::IndependentInformationRegister));
    }
    Ok(None)
}

fn independent_day_slice_totals_profile(node: Node<'_, '_>) -> Result<bool, ObjectError> {
    for (field, value) in [
        ("WriteMode", "Independent"),
        ("InformationRegisterPeriodicity", "Day"),
        ("UseStandardCommands", "true"),
        ("MainFilterOnPeriod", "true"),
        ("DataLockControlMode", "Managed"),
        ("DataHistory", "DontUse"),
        ("UpdateDataHistoryImmediatelyAfterWrite", "false"),
        ("ExecuteAfterWriteDataHistoryVersionProcessing", "false"),
    ] {
        if !exact_profile_property(node, field, value)? {
            return Ok(false);
        }
    }
    Ok(matches!(
        exact_profile_value(node, "EnableTotalsSliceFirst")?,
        Some("false" | "true")
    ) && matches!(
        exact_profile_value(node, "EnableTotalsSliceLast")?,
        Some("false" | "true")
    ))
}

fn posting_profile(node: Node<'_, '_>, version: &str) -> Result<bool, ObjectError> {
    let property = if version == "2.22" {
        exact_profile_property
    } else {
        exact_property
    };
    Ok(property(node, "Posting", "Allow")?
        && (property(node, "RealTimePosting", "Allow")?
            || property(node, "RealTimePosting", "Deny")?))
}

fn verified_platform(
    project: &ProjectSession,
    root: Node<'_, '_>,
    (version, tag): (&str, &str),
) -> Result<bool, ObjectError> {
    let Some(build) = project
        .project()
        .configuration()
        .build_settings()
        .platform_version()
    else {
        return Ok(false);
    };
    match (build.as_str(), version, tag) {
        ("8.3.27.2342", "2.20", _) => exact_property(
            sole_object(root, "Configuration")?,
            "CompatibilityMode",
            "Version8_3_27",
        ),
        (
            "8.5.4.2072",
            "2.22",
            "Configuration"
            | "Catalog"
            | "Document"
            | "Report"
            | "DataProcessor"
            | "ExternalDataSource"
            | "InformationRegister"
            | "AccumulationRegister"
            | "AccountingRegister"
            | "CalculationRegister"
            | "Subsystem"
            | "DocumentJournal"
            | "ChartOfAccounts"
            | "ChartOfCalculationTypes"
            | "ChartOfCharacteristicTypes"
            | "BusinessProcess"
            | "Task"
            | "Constant"
            | "CommonForm"
            | "CommonCommand"
            | "ExchangePlan",
        ) => exact_platform_modes(root, "Version8_5_4"),
        _ => Ok(false),
    }
}

// XML 2.22 already requires exact Taxi modes in verified_platform.
fn native_taxi_modes(root: Node<'_, '_>, version: &str) -> bool {
    match version {
        "2.20" => exact_platform_modes(root, "Version8_3_27").is_ok_and(|exact| exact),
        "2.22" => true,
        _ => false,
    }
}

fn exact_platform_modes(root: Node<'_, '_>, compatibility: &str) -> Result<bool, ObjectError> {
    let config = sole_object(root, "Configuration")?;
    Ok(
        exact_profile_property(config, "CompatibilityMode", compatibility)?
            && exact_profile_property(
                config,
                "ConfigurationExtensionCompatibilityMode",
                compatibility,
            )?
            && exact_profile_property(config, "InterfaceCompatibilityMode", "Taxi")?,
    )
}

fn own_name(name: &str, prefix: &str) -> bool {
    name.starts_with(prefix) && name != prefix
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_profile_value_preserves_scalar_and_duplicate_guards() {
        for (fields, extra, expected) in [
            ("<Mode> Turnovers </Mode>", "", Ok(Some("Turnovers"))),
            ("<Mode><!--vendor-->Balance</Mode>", "", Ok(None)),
            ("<Mode>Balance<!--vendor-->Turnovers</Mode>", "", Ok(None)),
            ("<Mode>Balance</Mode><Mode>Balance</Mode>", "", Ok(None)),
            (
                "<Mode>Balance</Mode><Mode xmlns='urn:other'>Balance</Mode>",
                "",
                Ok(None),
            ),
            ("<Mode x='1'>Balance</Mode>", "", Ok(None)),
            ("<Mode><Nested/>Balance</Mode>", "", Ok(None)),
            (
                "",
                "<Properties><Mode>Balance</Mode></Properties>",
                Ok(None),
            ),
            ("<Mode>Balance</Mode>", "<Properties/>", Err(())),
        ] {
            let text =
                format!("<Target xmlns='{MD}'><Properties>{fields}</Properties>{extra}</Target>");
            let doc = xml::document(&text).unwrap();
            let node = doc.root_element();
            assert_eq!(exact_profile_value(node, "Mode").map_err(|_| ()), expected);
            for value in ["Balance", "Turnovers"] {
                let prior = (|| {
                    Ok::<_, ObjectError>(
                        profile_field(node, "Mode").is_some()
                            && exact_property(node, "Mode", value)?,
                    )
                })();
                assert_eq!(
                    exact_profile_property(node, "Mode", value).map_err(|_| ()),
                    prior.map_err(|_| ())
                );
            }
        }
    }

    #[test]
    fn journal_registration_rechecks_exact_requested_declarations_without_early_exit() {
        let members = ["First".to_owned(), "Second".to_owned()]
            .into_iter()
            .collect();
        for (collections, valid) in [
            (
                "<ChildObjects><Document>Second</Document><Document>First</Document><Document>Other</Document><Document>Other</Document></ChildObjects>",
                true,
            ),
            (
                "<ChildObjects><Document>Second</Document><Document>First</Document><Document>First</Document></ChildObjects>",
                false,
            ),
            (
                "<ChildObjects><Document>Second</Document><Document xmlns='urn:other'>First</Document></ChildObjects>",
                false,
            ),
            (
                "<ChildObjects><Document>Second</Document><Document>First<Unexpected/></Document></ChildObjects>",
                false,
            ),
            (
                "<ChildObjects><Document>Second</Document><Document>First</Document></ChildObjects><ChildObjects/>",
                false,
            ),
        ] {
            let text = format!(
                "<MetaDataObject xmlns='{MD}'><Configuration>{collections}</Configuration></MetaDataObject>"
            );
            let doc = xml::document(&text).unwrap();
            assert_eq!(
                journal_registration(doc.root_element(), &members).is_ok(),
                valid
            );
        }
    }
}
