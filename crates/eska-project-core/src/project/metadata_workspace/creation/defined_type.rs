//! Named-type creation for supported own attribute profiles backed by verified type members.

mod accumulation;

use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

use roxmltree::Node;

use super::{ProjectSession, TargetSnapshot, WorkspaceError, reference_descriptor};
use crate::project::{
    ProjectType,
    metadata_create::{
        CORE, CreateRequest, CreateType, CreationCapabilities, CreationError, CreationKind,
        CreationReference, CreationTypeChoice, DateFractions, MD, NumberQualifiers,
        SameFamilyReferenceCombination, XS,
    },
    metadata_edit::{snapshot, snapshot_digest, types::CFG},
    metadata_model::{MetadataKind, ObjectId, PropertyKey},
    metadata_parser,
};

const MAX_NAMED_REFERENCE_MEMBERS: usize = 64;
// BuhMFO contains 330-member catalog and 366-member workflow-link definitions.
// Only the independently verified pure Catalog/Document/Task/BusinessProcess
// family may exceed 64.
const MAX_LARGE_REFERENCE_MEMBERS: usize = 512;
const MAX_SPECIAL_DIMENSION_REFERENCE_MEMBERS: usize = 164;
const MAX_WORKFLOW_DIMENSION_REFERENCE_MEMBERS: usize = 366;
const MAX_CHART_WORKFLOW_DIMENSION_REFERENCE_MEMBERS: usize = 803;
// Bounded string keys only: the native dimension matrix covers lengths 1..=255.
const DIRECT_DIMENSION_STRING_MIN: u32 = 1;
const DIRECT_DIMENSION_STRING_MAX: u32 = 255;
const DISCOVERY_MAX_WORKERS: usize = 8;
const DISCOVERY_BATCH_BYTES: usize = 1024 * 1024;

type ReferenceMember = (MetadataKind, String);

struct DefinedSpec {
    reference: CreationReference,
    path: PathBuf,
    snapshot: String,
    members: Vec<ReferenceMember>,
}

struct TargetInput {
    member: ReferenceMember,
    id: ObjectId,
    path: PathBuf,
    input: String,
}

pub(super) struct DefinedChoice {
    pub reference: CreationReference,
    pub path: PathBuf,
    pub snapshot: String,
    pub targets: BTreeMap<ObjectId, TargetSnapshot>,
}

impl DefinedChoice {
    // Keep legacy one-member previews compatible; compound types explicitly retain
    // every reviewed logical identity without adding another plan field.
    pub(super) fn single_target_snapshot(&self) -> Option<String> {
        if self.targets.len() == 1 {
            self.targets.values().next().map(|(_, hash)| hash.clone())
        } else {
            None
        }
    }

    pub(super) fn composite_target_snapshots(&self) -> BTreeMap<ObjectId, String> {
        if self.targets.len() > 1 {
            self.targets
                .iter()
                .map(|(id, (_, hash))| (id.clone(), hash.clone()))
                .collect()
        } else {
            BTreeMap::new()
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum DefinedTypeProfile {
    Attribute220,
    AccumulationResource220,
    AccumulationDimension220,
    AccumulationAttribute220,
    AccumulationDateAttribute220,
    RegisterResource220,
    DirectRegisterResource220,
    RecorderResource220(RecorderPeriod, bool),
    RecorderDimension220(RecorderPeriod, bool),
    DirectRecorderDimension220,
    RegisterAttribute220,
    DirectRegisterAttribute220,
    RegisterDimension220,
    DirectRegisterDimension220,
    DayIndependentDimension220(bool),
    MonthIndependentDimension220(bool),
    DirectIndependentPeriodicDimension220,
    MonthIndependentResource220(bool),
    DirectIndependentPeriodicResource220,
    DayIndependentResource220(bool, bool),
    SecondIndependentDimension220(bool, bool),
    SecondIndependentResource220(bool),
    SecondRecorderResource220(bool),
    PeriodicAttribute220(PeriodicAttributeTypes),
    AttributeCatalogReference222,
    IndependentRegisterReference222,
    IndependentRegisterResource222,
    DayRecorderResource222,
}

// Exact constrains the declared maximum length. Values remain variable-length.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum VariableString {
    #[default]
    Unsupported,
    Standard,
    Exact(u32),
}

// Permissions belong to the Attribute profile. A matching resource or dimension
// profile does not qualify a register for any of these choices.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct PeriodicAttributeTypes {
    variable_string: VariableString,
    boolean: bool,
    named_catalog_pair: bool,
    direct_references: &'static [MetadataKind],
    dates: &'static [DateFractions],
    numbers: &'static [NumberQualifiers],
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum RecorderPeriod {
    Nonperiodical,
    Day,
    Month,
    RecorderPosition,
}

impl DefinedTypeProfile {
    const fn date_choices(self) -> &'static [DateFractions] {
        match self {
            Self::AccumulationDateAttribute220 => &[DateFractions::Date],
            Self::PeriodicAttribute220(types) => types.dates,
            _ => &[],
        }
    }

    const fn number_choices(self) -> &'static [NumberQualifiers] {
        match self {
            Self::AccumulationResource220 => const { &[number(15, 2, false)] },
            Self::PeriodicAttribute220(types) => types.numbers,
            _ => &[],
        }
    }

    // Native direct scalars are verified for these own nonperiodical field profiles.
    pub(super) const fn has_full_primitive_set(self) -> bool {
        matches!(
            self,
            Self::RegisterResource220
                | Self::DirectRegisterResource220
                | Self::IndependentRegisterResource222
                | Self::DirectRegisterDimension220
                | Self::DirectRegisterAttribute220
        )
    }

    // Discovery and plan validation use the same owner and root version checks.
    pub(super) fn supports_register_primitive(self, value: &CreateType) -> bool {
        if let CreateType::Date { fractions } = value
            && !self.date_choices().is_empty()
        {
            return self.date_choices().contains(fractions);
        }
        if self == Self::AccumulationResource220 {
            return self
                .number_choices()
                .iter()
                .any(|&q| CreateType::from(q) == *value);
        }
        if let Self::PeriodicAttribute220(types) = self {
            return match value {
                CreateType::String {
                    fixed: false,
                    length,
                } => match types.variable_string {
                    VariableString::Unsupported => false,
                    VariableString::Standard => true,
                    VariableString::Exact(expected) => *length == expected,
                },
                CreateType::Boolean {} => types.boolean,
                CreateType::Number { .. } => {
                    types.numbers.iter().any(|&q| CreateType::from(q) == *value)
                }
                _ => false,
            };
        }
        let full = self.has_full_primitive_set();
        let recorder = matches!(
            self,
            Self::RecorderResource220(_, true) | Self::SecondRecorderResource220(true)
        );
        let resource = recorder
            || matches!(
                self,
                Self::MonthIndependentResource220(true)
                    | Self::DayIndependentResource220(false, true)
                    | Self::SecondIndependentResource220(true)
                    | Self::DirectIndependentPeriodicResource220
            );
        match value {
            CreateType::Boolean {} | CreateType::Number { .. } => full || resource,
            CreateType::String { fixed, .. } => full || (!*fixed && resource),
            CreateType::Date { .. } => full || recorder,
            _ => false,
        }
    }

    pub(super) fn configure_register_qualifiers(self, capabilities: &mut CreationCapabilities) {
        let numbers = self.number_choices();
        if let Some(&default) = numbers.first() {
            capabilities.number_qualifiers.extend_from_slice(numbers);
            let limits = &mut capabilities.limits;
            limits.number_digits_min = default.digits;
            limits.number_digits_max = default.digits;
            for q in numbers {
                limits.number_digits_min = limits.number_digits_min.min(q.digits);
                limits.number_digits_max = limits.number_digits_max.max(q.digits);
            }
            for choice in &mut capabilities.primitive_types {
                if matches!(choice.default, CreateType::Number { .. }) {
                    choice.default = default.into();
                }
            }
        }
        if let Self::PeriodicAttribute220(types) = self
            && let VariableString::Exact(required) = types.variable_string
        {
            capabilities.limits.string_length_min = required;
            capabilities.limits.string_length_max = required;
            for choice in &mut capabilities.primitive_types {
                if let CreateType::String { length, .. } = &mut choice.default {
                    *length = required;
                }
            }
        }
        let dates = self.date_choices();
        if let Some(first) = dates.first() {
            capabilities.date_fractions = dates;
            // Keep the general DateTime default whenever the owner allows it.
            for choice in &mut capabilities.primitive_types {
                if let CreateType::Date { fractions } = &mut choice.default
                    && !dates.contains(fractions)
                {
                    *fractions = *first;
                }
            }
        }
    }

    const fn has_named_types(self) -> bool {
        !matches!(
            self,
            Self::AccumulationResource220
                | Self::AccumulationDimension220
                | Self::AccumulationAttribute220
                | Self::AccumulationDateAttribute220
                | Self::DirectRecorderDimension220
                | Self::PeriodicAttribute220(PeriodicAttributeTypes {
                    named_catalog_pair: false,
                    ..
                })
                | Self::DirectIndependentPeriodicResource220
                | Self::DirectIndependentPeriodicDimension220
        )
    }

    const fn same_family_reference_limit(self, kind: MetadataKind) -> Option<usize> {
        if matches!(
            self,
            Self::DirectRegisterDimension220
                | Self::DirectRegisterResource220
                | Self::DirectRegisterAttribute220
        ) && matches!(
            kind,
            MetadataKind::Catalog | MetadataKind::Document | MetadataKind::Enum
        ) {
            Some(4)
        } else {
            None
        }
    }

    const fn supports_special_primitive(self, value: &CreateType) -> bool {
        match value {
            CreateType::Uuid {} => matches!(
                self,
                Self::Attribute220
                    | Self::DirectRegisterDimension220
                    | Self::DirectRegisterResource220
                    | Self::DirectRegisterAttribute220
            ),
            CreateType::ValueStorage {} => matches!(
                self,
                Self::Attribute220
                    | Self::DirectRegisterResource220
                    | Self::DirectRegisterAttribute220
            ),
            _ => false,
        }
    }

    pub(super) fn configure_special_primitives(self, capabilities: &mut CreationCapabilities) {
        for default in [CreateType::Uuid {}, CreateType::ValueStorage {}] {
            if self.supports_special_primitive(&default)
                && let Some(name) = default.special_core_name()
            {
                capabilities.primitive_types.push(CreationTypeChoice {
                    key: PropertyKey {
                        namespace: Some(CORE.to_owned()),
                        name: name.to_owned(),
                    },
                    default,
                });
            }
        }
    }

    pub(super) fn configure_direct_primitives(self, capabilities: &mut CreationCapabilities) {
        self.configure_special_primitives(capabilities);
        capabilities.limits.number_digits_min = 1;
        capabilities.same_family_reference_combinations = self
            .direct_reference_kinds()
            .iter()
            .filter_map(|kind| {
                self.same_family_reference_limit(*kind).map(|max_members| {
                    SameFamilyReferenceCombination {
                        kind: *kind,
                        min_members: 2,
                        max_members,
                    }
                })
            })
            .collect();
        if self == Self::DirectRegisterDimension220 {
            capabilities.limits.string_length_min = DIRECT_DIMENSION_STRING_MIN;
            capabilities.limits.string_length_max = DIRECT_DIMENSION_STRING_MAX;
            for choice in &mut capabilities.primitive_types {
                if let CreateType::String { length, .. } = &mut choice.default {
                    *length = 50;
                }
            }
        }
    }

    pub(super) const fn direct_reference_kinds(self) -> &'static [MetadataKind] {
        match self {
            Self::RegisterResource220
            | Self::DirectRegisterResource220
            | Self::DirectRegisterDimension220
            | Self::DirectRegisterAttribute220 => &[
                MetadataKind::Catalog,
                MetadataKind::Document,
                MetadataKind::Enum,
                MetadataKind::ChartOfAccounts,
                MetadataKind::ExchangePlan,
            ],
            Self::PeriodicAttribute220(types) => types.direct_references,
            Self::AccumulationDimension220 => accumulation::DIMENSION_TARGETS,
            Self::AccumulationAttribute220 => &[MetadataKind::Enum],
            Self::RecorderDimension220(_, true)
            | Self::DirectRecorderDimension220
            | Self::DayIndependentDimension220(true)
            | Self::MonthIndependentDimension220(true)
            | Self::SecondIndependentDimension220(_, true)
            | Self::DirectIndependentPeriodicDimension220 => &[MetadataKind::Catalog],
            Self::RecorderResource220(_, true)
            | Self::SecondRecorderResource220(true)
            | Self::MonthIndependentResource220(true)
            | Self::DayIndependentResource220(false, true)
            | Self::SecondIndependentResource220(true)
            | Self::DirectIndependentPeriodicResource220 => {
                &[MetadataKind::Catalog, MetadataKind::Enum]
            }
            Self::IndependentRegisterResource222 => {
                &[MetadataKind::Catalog, MetadataKind::Document]
            }
            _ => &[],
        }
    }

    pub(super) fn supports_direct_field_reference(self, kind: MetadataKind) -> bool {
        self.direct_reference_kinds().contains(&kind)
    }

    pub(super) const fn exact_reference(self) -> bool {
        matches!(
            self,
            Self::AccumulationDimension220
                | Self::AccumulationAttribute220
                | Self::AccumulationDateAttribute220
        )
    }

    const fn xml_version(self) -> &'static str {
        match self {
            Self::Attribute220
            | Self::AccumulationResource220
            | Self::AccumulationDimension220
            | Self::AccumulationAttribute220
            | Self::AccumulationDateAttribute220
            | Self::RegisterResource220
            | Self::DirectRegisterResource220
            | Self::RecorderResource220(..)
            | Self::RecorderDimension220(..)
            | Self::DirectRecorderDimension220
            | Self::RegisterDimension220
            | Self::DirectRegisterDimension220
            | Self::DayIndependentDimension220(_)
            | Self::MonthIndependentDimension220(_)
            | Self::DirectIndependentPeriodicDimension220
            | Self::MonthIndependentResource220(_)
            | Self::DirectIndependentPeriodicResource220
            | Self::DayIndependentResource220(..)
            | Self::SecondIndependentDimension220(..)
            | Self::SecondIndependentResource220(_)
            | Self::SecondRecorderResource220(_)
            | Self::PeriodicAttribute220(_)
            | Self::DirectRegisterAttribute220
            | Self::RegisterAttribute220 => "2.20",
            Self::AttributeCatalogReference222
            | Self::IndependentRegisterReference222
            | Self::IndependentRegisterResource222
            | Self::DayRecorderResource222 => "2.22",
        }
    }
}

/// The expanded configuration already contains every qualified property key,
/// including unsupported values. Use it without re-parsing the root per field.
fn own_configuration(configuration: &metadata_parser::ParsedDescriptor) -> bool {
    configuration
        .objects
        .first()
        .filter(|item| item.metadata.kind() == MetadataKind::Configuration)
        .and_then(|item| item.properties.as_ref())
        .is_some_and(|properties| {
            !properties.iter().any(|property| {
                let key = &property.property.key;
                ownership_marker(key.namespace.as_deref(), &key.name)
            })
        })
}

pub(super) fn register_profiles(
    configuration: &metadata_parser::ParsedDescriptor,
    root: Node<'_, '_>,
    kinds: &[CreationKind],
) -> Vec<(CreationKind, Option<DefinedTypeProfile>)> {
    let own = own_configuration(configuration);
    let item = one(root, MD, "InformationRegister");
    let profile = |kind| {
        let version = root.attribute("version")?;
        register_profile(version, item?, kind, |require_own| {
            configuration.version.as_deref() == Some(version) && (!require_own || own)
        })
    };
    kinds.iter().map(|&kind| (kind, profile(kind))).collect()
}

fn register_profile(
    version: &str,
    item: Node<'_, '_>,
    kind: CreationKind,
    matches: impl Fn(bool) -> bool,
) -> Option<DefinedTypeProfile> {
    match version {
        "2.20" if independent_register(item) => match kind {
            CreationKind::Dimension if matches(false) => {
                Some(DefinedTypeProfile::DirectRegisterDimension220)
            }
            CreationKind::Dimension => Some(DefinedTypeProfile::RegisterDimension220),
            CreationKind::Resource if matches(false) => {
                Some(DefinedTypeProfile::DirectRegisterResource220)
            }
            CreationKind::Resource => Some(DefinedTypeProfile::RegisterResource220),
            CreationKind::Attribute if matches(false) => {
                Some(DefinedTypeProfile::DirectRegisterAttribute220)
            }
            CreationKind::Attribute => Some(DefinedTypeProfile::RegisterAttribute220),
            CreationKind::TablePart => None,
        },
        "2.20" => match kind {
            CreationKind::Attribute => periodic_attribute_profile(item, matches(true)),
            CreationKind::Resource => periodic_resource_profile(item, matches(false)),
            CreationKind::Dimension => periodic_dimension_profile(item, matches(false)),
            CreationKind::TablePart => None,
        },
        "2.22" if independent_register(item) => match kind {
            CreationKind::Resource if matches(false) => {
                Some(DefinedTypeProfile::IndependentRegisterResource222)
            }
            CreationKind::Dimension | CreationKind::Resource | CreationKind::Attribute => {
                Some(DefinedTypeProfile::IndependentRegisterReference222)
            }
            CreationKind::TablePart => None,
        },
        "2.22"
            if kind == CreationKind::Resource
                && recorder_period(item) == Some(RecorderPeriod::Day) =>
        {
            Some(DefinedTypeProfile::DayRecorderResource222)
        }
        _ => None,
    }
}

impl ProjectSession {
    /// Use the same target bytes as the reference snapshot and the same configuration
    /// revision that supplied the declarations. Only the explicit default adds a root lease.
    pub(super) fn indexing_root(
        &mut self,
        reference: &CreationReference,
        target: Node<'_, '_>,
    ) -> Result<Option<TargetSnapshot>, WorkspaceError> {
        if checked_target(
            target,
            reference.kind,
            &reference.name,
            DefinedTypeProfile::Attribute220,
            &BTreeSet::new(),
        )
        .is_none()
        {
            return Ok(None);
        }
        let id = self.source.root().id().clone();
        let configuration = self.load(&id, metadata_parser::PropertiesMode::All)?;
        if configuration.version.as_deref() != Some("2.20") || !own_configuration(&configuration) {
            return Ok(None);
        }
        let path = self.source.descriptor();
        let digest = self
            .fingerprints
            .get(path)
            .ok_or_else(|| WorkspaceError::SourceChanged(path.to_owned()))?;
        Ok(Some((path.to_owned(), snapshot_digest(digest))))
    }

    pub(super) fn root_version_is(&self, version: &str) -> bool {
        self.matches_root(version, false)
    }

    fn matches_root(&self, version: &str, require_own_configuration: bool) -> bool {
        self.source
            .read_xml(self.source.descriptor())
            .ok()
            .flatten()
            .is_some_and(|input| {
                metadata_parser::parse_xml(&input, metadata_parser::MAX_DESCRIPTOR_NODES).is_ok_and(
                    |doc| {
                        let root = doc.root_element();
                        root.has_tag_name((MD, "MetaDataObject"))
                            && root.attribute("version") == Some(version)
                            && (!require_own_configuration
                                || one(root, MD, "Configuration")
                                    .and_then(|config| one(config, MD, "Properties"))
                                    .is_some_and(|properties| !has_borrowed_identity(properties)))
                    },
                )
            })
    }

    pub(super) fn defined_type_profile(
        &self,
        owner: &ObjectId,
        input: &str,
        kind: CreationKind,
    ) -> Option<DefinedTypeProfile> {
        if self.project().configuration().project_type() != ProjectType::Configuration {
            return None;
        }
        let object = self.objects.get(owner)?;
        let (descriptor, column_owner) = match (object.kind, &object.parent) {
            (
                MetadataKind::Catalog
                | MetadataKind::Document
                | MetadataKind::InformationRegister
                | MetadataKind::AccumulationRegister,
                None,
            ) => (object, None),
            (MetadataKind::TabularSection, Some(parent)) => {
                let parent = self.objects.get(parent).filter(|parent| {
                    matches!(parent.kind, MetadataKind::Catalog | MetadataKind::Document)
                        && parent.parent.is_none()
                })?;
                (parent, Some(object.name.as_str()))
            }
            _ => return None,
        };
        let tag = descriptor.kind.designer_tag();
        let doc = metadata_parser::parse_xml(input, metadata_parser::MAX_DESCRIPTOR_NODES).ok()?;
        let root = doc.root_element();
        if !root.has_tag_name((MD, "MetaDataObject")) {
            return None;
        }
        let item = one(root, MD, tag)?;
        match (root.attribute("version")?, descriptor.kind, column_owner) {
            ("2.20", MetadataKind::AccumulationRegister, None) => {
                accumulation::profile(item, &descriptor.name, kind)
            }
            (version, MetadataKind::InformationRegister, None) => {
                register_profile(version, item, kind, |own| self.matches_root(version, own))
            }
            ("2.20", MetadataKind::Catalog | MetadataKind::Document, column)
                if one(item, MD, "Properties")
                    .is_some_and(|properties| !has_borrowed_identity(properties))
                    && column.is_none_or(|name| declared_tabular_section(item, name)) =>
            {
                Some(DefinedTypeProfile::Attribute220)
            }
            ("2.22", MetadataKind::Catalog | MetadataKind::Document, column)
                if one(item, MD, "Properties")
                    .is_some_and(|properties| !has_borrowed_identity(properties))
                    && column.is_none_or(|name| declared_tabular_section(item, name)) =>
            {
                Some(DefinedTypeProfile::AttributeCatalogReference222)
            }
            _ => None,
        }
    }

    pub(super) fn selected_definition(
        &self,
        request: &CreateRequest,
        input: &str,
    ) -> Result<Option<DefinedChoice>, CreationError> {
        let register_field = self.is_register_field_creation(request);
        if request
            .types
            .iter()
            .any(|value| value.special_core_name().is_some())
        {
            return if (register_field || request.kind == CreationKind::Attribute)
                && let [value] = request.types.as_slice()
                && self
                    .defined_type_profile(&request.owner, input, request.kind)
                    .is_some_and(|profile| {
                        profile.supports_special_primitive(value)
                            && (profile != DefinedTypeProfile::Attribute220
                                || self.root_version_is("2.20"))
                    })
            {
                Ok(None)
            } else {
                Err(CreationError::Invalid {
                    field: "types",
                    reason: "unsupported_type",
                })
            };
        }
        let choice = if (request.kind == CreationKind::Attribute || register_field)
            && let [CreateType::Reference { object }] = request.types.as_slice()
            && self
                .objects
                .get(object)
                .is_some_and(|item| item.kind == MetadataKind::DefinedType)
            && let Some(profile) = self.defined_type_profile(&request.owner, input, request.kind)
        {
            self.defined_choice(object, profile)
        } else {
            None
        };
        if register_field && choice.is_none() {
            self.validate_direct_register_creation(request, input)?;
        }
        Ok(choice)
    }

    fn validate_direct_register_creation(
        &self,
        request: &CreateRequest,
        input: &str,
    ) -> Result<(), CreationError> {
        let profile = self.defined_type_profile(&request.owner, input, request.kind);
        let direct_reference = profile.is_some_and(|profile| {
            let mut kinds = request.types.iter().map(|value| {
                let CreateType::Reference { object } = value else {
                    return None;
                };
                self.objects
                    .get(object)
                    .filter(|item| {
                        item.parent.is_none() && profile.supports_direct_field_reference(item.kind)
                    })
                    .map(|item| item.kind)
            });
            let Some(Some(first)) = kinds.next() else {
                return false;
            };
            if request.types.len() == 1 {
                return true;
            }
            profile
                .same_family_reference_limit(first)
                .is_some_and(|limit| request.types.len() <= limit)
                && kinds.all(|kind| kind == Some(first))
        });
        let direct_primitive = matches!(
            request.types.as_slice(),
            [value] if profile.is_some_and(|profile| profile.supports_register_primitive(value))
        );
        if !direct_reference && !direct_primitive {
            let reason = match (profile, request.types.as_slice()) {
                (Some(profile), [CreateType::Number { .. }])
                    if !profile.number_choices().is_empty() =>
                {
                    "number_qualifiers"
                }
                (
                    Some(DefinedTypeProfile::PeriodicAttribute220(types)),
                    [CreateType::String { fixed, .. }],
                ) if matches!(types.variable_string, VariableString::Exact(_)) => {
                    if *fixed {
                        "unsupported_type"
                    } else {
                        "string_length"
                    }
                }
                (Some(DefinedTypeProfile::AccumulationAttribute220), _) => {
                    "accumulation_attribute_reference"
                }
                (
                    Some(
                        DefinedTypeProfile::AccumulationResource220
                        | DefinedTypeProfile::AccumulationDateAttribute220,
                    ),
                    _,
                )
                | (
                    Some(DefinedTypeProfile::PeriodicAttribute220(_)),
                    [
                        CreateType::Date { .. }
                        | CreateType::Boolean {}
                        | CreateType::Number { .. },
                    ],
                ) => "unsupported_type",
                _ => "unknown_reference",
            };
            return Err(CreationError::Invalid {
                field: "types",
                reason,
            });
        }
        if profile == Some(DefinedTypeProfile::DirectRegisterDimension220)
            && let [CreateType::String { length, .. }] = request.types.as_slice()
            && !(DIRECT_DIMENSION_STRING_MIN..=DIRECT_DIMENSION_STRING_MAX).contains(length)
        {
            return Err(CreationError::Invalid {
                field: "types",
                reason: "string_length",
            });
        }
        if matches!(
            request.types.as_slice(),
            [CreateType::Number { digits: 0, .. }]
        ) {
            return Err(CreationError::Invalid {
                field: "types",
                reason: "number_qualifiers",
            });
        }
        Ok(())
    }

    pub(super) fn defined_choice(
        &self,
        id: &ObjectId,
        profile: DefinedTypeProfile,
    ) -> Option<DefinedChoice> {
        let (_, spec) = self.defined_specs(id, &[profile])?.pop()?;
        let resolved = self.resolve_reference_targets(&spec.members, profile, |target, profile| {
            target
                .valid(profile)
                .then(|| (target.path.clone(), snapshot(&target.input)))
        });
        if resolved.len() != spec.members.len() {
            return None;
        }
        let resolved = resolved
            .into_iter()
            .map(|((kind, name), target)| {
                (ObjectId::from_parts(None, kind.as_str(), &name), target)
            })
            .collect();
        Some(DefinedChoice {
            reference: spec.reference,
            path: spec.path,
            snapshot: spec.snapshot,
            targets: resolved,
        })
    }

    /// Parse each definition once. Member eligibility is profile-specific, but
    /// validating each referenced descriptor only depends on the owner XML version.
    pub(super) fn extend_defined_choices(
        &self,
        mut destinations: Vec<(DefinedTypeProfile, &mut Vec<CreationReference>)>,
    ) {
        destinations.retain(|(profile, _)| profile.has_named_types());
        let Some(&(first, _)) = destinations.first() else {
            return;
        };
        let profiles: Vec<_> = destinations.iter().map(|&(profile, _)| profile).collect();
        let specs: Vec<_> = self
            .objects
            .values()
            .filter(|object| object.kind == MetadataKind::DefinedType)
            .filter_map(|object| self.defined_specs(&object.id, &profiles))
            .flatten()
            .collect();
        let members: BTreeSet<_> = specs.iter().flat_map(|(_, spec)| &spec.members).collect();
        let valid = self.resolve_reference_targets(members, first, TargetInput::checked);
        for (index, spec) in specs {
            if spec.members.iter().all(|member| valid.contains_key(member)) {
                destinations[index].1.push(spec.reference);
            }
        }
    }

    /// Both discovery and the actual plan validate the same target bytes in
    /// bounded independent batches. Only a plan retains content snapshots.
    fn resolve_reference_targets<'a, T: Send>(
        &self,
        members: impl IntoIterator<Item = &'a ReferenceMember>,
        profile: DefinedTypeProfile,
        verify: impl Fn(&TargetInput, DefinedTypeProfile) -> Option<T> + Sync,
    ) -> BTreeMap<ReferenceMember, T> {
        let mut valid = BTreeMap::new();
        let max_workers = std::thread::available_parallelism()
            .map_or(1, |count| count.get().min(DISCOVERY_MAX_WORKERS));
        let mut batch = Vec::new();
        let mut bytes = 0;
        for (kind, name) in members {
            let Some(target) = self.read_reference_target(*kind, name, Some(profile)) else {
                continue;
            };
            if !batch.is_empty()
                && (batch.len() == max_workers
                    || bytes + target.input.len() > DISCOVERY_BATCH_BYTES)
            {
                valid.extend(validate_batch(std::mem::take(&mut batch), profile, &verify));
                bytes = 0;
            }
            if target.input.len() >= DISCOVERY_BATCH_BYTES {
                if let Some(value) = verify(&target, profile) {
                    valid.insert(target.member, value);
                }
            } else {
                bytes += target.input.len();
                batch.push(target);
            }
        }
        valid.extend(validate_batch(batch, profile, &verify));
        valid
    }

    fn defined_specs(
        &self,
        id: &ObjectId,
        profiles: &[DefinedTypeProfile],
    ) -> Option<Vec<(usize, DefinedSpec)>> {
        let first = profiles.first()?;
        if !first.has_named_types() {
            return None;
        }
        let object = self.objects.get(id)?;
        if object.kind != MetadataKind::DefinedType || object.parent.is_some() {
            return None;
        }
        let (location, input) = metadata_parser::descriptor_source(&self.source, id).ok()?;
        let doc = reference_descriptor(&input, &location.path, id).ok()?;
        let root = doc.root_element();
        if root.attribute("version") != Some(first.xml_version()) {
            return None;
        }
        let description = type_description(root, &object.name)?;
        let mut specs = Vec::new();
        let mut hash = None;
        for (index, &profile) in profiles.iter().enumerate() {
            if profile.xml_version() != first.xml_version() {
                continue;
            }
            let Some(members) = definition_members(description, profile) else {
                continue;
            };
            specs.push((
                index,
                DefinedSpec {
                    reference: CreationReference {
                        object: id.clone(),
                        kind: object.kind,
                        name: object.name.clone(),
                        key: PropertyKey {
                            namespace: Some(CFG.to_owned()),
                            name: format!("DefinedType.{}", object.name),
                        },
                    },
                    path: location.path.clone(),
                    snapshot: hash.get_or_insert_with(|| snapshot(&input)).clone(),
                    members,
                },
            ));
        }
        Some(specs)
    }

    fn read_reference_target(
        &self,
        kind: MetadataKind,
        name: &str,
        profile: Option<DefinedTypeProfile>,
    ) -> Option<TargetInput> {
        let id = ObjectId::from_parts(None, kind.as_str(), name);
        let target = self.objects.get(&id)?;
        if target.kind != kind || target.parent.is_some() || target.name != name {
            return None;
        }
        let (path, input) = self.creation_target_source(&id, profile).ok()?;
        Some(TargetInput {
            member: (kind, name.to_owned()),
            id,
            path,
            input,
        })
    }
}

fn definition_members(
    description: Node<'_, '_>,
    profile: DefinedTypeProfile,
) -> Option<Vec<ReferenceMember>> {
    if primitive_for_profile(description, profile) {
        return Some(Vec::new());
    }
    let members = reference_members(description, profile).or_else(|| {
        (profile == DefinedTypeProfile::Attribute220)
            .then(|| {
                mixed_primitive_reference_members(description)
                    .or_else(|| small_special_reference_members(description))
            })
            .flatten()
    })?;
    Some(
        members
            .into_iter()
            .map(|(kind, name)| (kind, name.to_owned()))
            .collect(),
    )
}

impl TargetInput {
    fn valid(&self, profile: DefinedTypeProfile) -> bool {
        self.checked(profile).is_some()
    }

    fn checked(&self, profile: DefinedTypeProfile) -> Option<()> {
        let (kind, name) = &self.member;
        let doc = reference_descriptor(&self.input, &self.path, &self.id).ok()?;
        checked_target(doc.root_element(), *kind, name, profile, &BTreeSet::new())
    }
}

/// Direct register field targets obey the same identity/version/ownership checks as named members.
pub(super) fn direct_field_target_valid(
    root: Node<'_, '_>,
    reference: &CreationReference,
    profile: Option<DefinedTypeProfile>,
    attribute_ids: &BTreeSet<String>,
) -> bool {
    profile.is_some_and(|profile| {
        profile.supports_direct_field_reference(reference.kind)
            && checked_target(
                root,
                reference.kind,
                &reference.name,
                profile,
                attribute_ids,
            )
            .is_some()
    })
}

fn checked_target(
    root: Node<'_, '_>,
    kind: MetadataKind,
    name: &str,
    profile: DefinedTypeProfile,
    attribute_ids: &BTreeSet<String>,
) -> Option<()> {
    if root.attribute("version") != Some(profile.xml_version()) {
        return None;
    }
    let item = one(root, MD, kind.designer_tag())?;
    let properties = one(item, MD, "Properties")?;
    if scalar(one(properties, MD, "Name")?)? != name || has_borrowed_identity(properties) {
        return None;
    }
    if profile.exact_reference() {
        match kind {
            MetadataKind::Catalog if profile == DefinedTypeProfile::AccumulationDimension220 => {
                accumulation::catalog(item, properties, name, true)?;
            }
            MetadataKind::Enum if profile.supports_direct_field_reference(kind) => {
                accumulation::enumeration(item, name)?;
                if profile == DefinedTypeProfile::AccumulationAttribute220 {
                    accumulation::attribute::enum_shape(item, attribute_ids)?;
                }
            }
            _ => return None,
        }
    }
    Some(())
}

fn validate_batch<T: Send>(
    batch: Vec<TargetInput>,
    profile: DefinedTypeProfile,
    verify: &(impl Fn(&TargetInput, DefinedTypeProfile) -> Option<T> + Sync),
) -> Vec<(ReferenceMember, T)> {
    // A single very large descriptor is always validated alone; small batches
    // avoid launching workers for tiny projects or tiny XML payloads.
    if batch.len() < 2 || batch.iter().map(|target| target.input.len()).sum::<usize>() < 32 * 1024 {
        return batch
            .into_iter()
            .filter_map(|target| verify(&target, profile).map(|value| (target.member, value)))
            .collect();
    }
    std::thread::scope(|scope| {
        // Start the entire batch before joining; joining directly in a lazy
        // iterator would serialize the supposedly parallel validations.
        let mut workers = Vec::with_capacity(batch.len());
        let mut valid = Vec::new();
        for target in &batch {
            match std::thread::Builder::new().spawn_scoped(scope, move || {
                verify(target, profile).map(|value| (target.member.clone(), value))
            }) {
                Ok(worker) => workers.push(worker),
                Err(_) => {
                    if let Some(value) = verify(target, profile) {
                        valid.push((target.member.clone(), value));
                    }
                }
            }
        }
        valid.extend(
            workers
                .into_iter()
                .filter_map(|worker| worker.join().ok().flatten()),
        );
        valid
    })
}

// A named composite preserves its TypeSet, but every member still needs a
// complete descriptor snapshot. Keep work bounded before resolving descriptors.
// Native independent-register key profiles: pure catalog/document links up
// to 512, and pure links including enumeration, characteristic-definition
// and exchange-node references up to 164; task/business process links up to
// 366 separately. The mixed chart/workflow family has its own 803-member
// bound, without enum/exchange. String/reference keys have their own profile.
fn dimension_reference_members<'a>(
    description: Node<'a, '_>,
) -> Option<Vec<(MetadataKind, &'a str)>> {
    if description.children().any(is_string_member) {
        return dimension_string_reference_members(description);
    }
    let count = description
        .children()
        .filter(Node::is_element)
        .take(MAX_CHART_WORKFLOW_DIMENSION_REFERENCE_MEMBERS + 1)
        .count();
    if !(1..=MAX_CHART_WORKFLOW_DIMENSION_REFERENCE_MEMBERS).contains(&count)
        || !plain_children(description, count)
    {
        return None;
    }
    let mut members = Vec::with_capacity(count);
    let mut distinct = BTreeSet::new();
    for node in description.children().filter(Node::is_element) {
        let member = reference_identity(node)?;
        if !matches!(
            member.0,
            MetadataKind::Catalog
                | MetadataKind::Document
                | MetadataKind::Enum
                | MetadataKind::ChartOfCharacteristicTypes
                | MetadataKind::ExchangePlan
                | MetadataKind::Task
                | MetadataKind::BusinessProcess
        ) || !distinct.insert(member)
        {
            return None;
        }
        members.push(member);
    }
    let special = members.iter().any(|(kind, _)| {
        matches!(
            kind,
            MetadataKind::Enum
                | MetadataKind::ChartOfCharacteristicTypes
                | MetadataKind::ExchangePlan
        )
    });
    let workflow = members
        .iter()
        .any(|(kind, _)| matches!(kind, MetadataKind::Task | MetadataKind::BusinessProcess));
    let limit = match (special, workflow) {
        (true, true)
            if members.iter().all(|(kind, _)| {
                !matches!(kind, MetadataKind::Enum | MetadataKind::ExchangePlan)
            }) =>
        {
            MAX_CHART_WORKFLOW_DIMENSION_REFERENCE_MEMBERS
        }
        (true, true) => return None,
        (true, false) => MAX_SPECIAL_DIMENSION_REFERENCE_MEMBERS,
        (false, true) => MAX_WORKFLOW_DIMENSION_REFERENCE_MEMBERS,
        (false, false) => MAX_LARGE_REFERENCE_MEMBERS,
    };
    (count <= limit).then_some(members)
}

// 1C's mixed key stores a type discriminator, string and reference
// fields. Unlike a new pure string dimension, its old rows use Undefined.
fn dimension_string_reference_members<'a>(
    description: Node<'a, '_>,
) -> Option<Vec<(MetadataKind, &'a str)>> {
    const MAX_STRING_LINKS: usize = 18;
    const MAX_STRING_LENGTH: u32 = 100;
    let count = description
        .children()
        .filter(Node::is_element)
        .take(MAX_STRING_LINKS + 3)
        .count();
    if !(3..=MAX_STRING_LINKS + 2).contains(&count)
        || !plain_children(description, count)
        || !has_exact_xs_members(description, &["string"])
        || !(1..=MAX_STRING_LENGTH).contains(&variable_string_length(one(
            description,
            CORE,
            "StringQualifiers",
        )?)?)
    {
        return None;
    }
    let mut members = Vec::with_capacity(count - 2);
    let mut distinct = BTreeSet::new();
    for node in description.children().filter(Node::is_element) {
        if is_string_member(node) || node.has_tag_name((CORE, "StringQualifiers")) {
            continue;
        }
        let member = reference_identity(node)?;
        if !matches!(
            member.0,
            MetadataKind::Catalog | MetadataKind::Document | MetadataKind::BusinessProcess
        ) || !distinct.insert(member)
        {
            return None;
        }
        members.push(member);
    }
    (members.len() == count - 2).then_some(members)
}

// Resources are not part of a register's key. Keep the native-tested
// resource profiles independent from dimensions and ordinary attributes.
fn resource_reference_members<'a>(
    description: Node<'a, '_>,
) -> Option<Vec<(MetadataKind, &'a str)>> {
    const MAX_WORKFLOW_RESOURCE_LINKS: usize = 366;
    let count = description
        .children()
        .filter(Node::is_element)
        .take(MAX_WORKFLOW_RESOURCE_LINKS + 1)
        .count();
    if !(1..=MAX_WORKFLOW_RESOURCE_LINKS).contains(&count) || !plain_children(description, count) {
        return None;
    }
    if count == 36
        && let Some(members) = mixed_primitive_reference_members(description)
    {
        return Some(members);
    }
    if count == 9
        && has_exact_xs_members(description, &["boolean", "decimal", "dateTime", "string"])
        && one(description, CORE, "NumberQualifiers")
            .is_some_and(|q| decimal_qualifiers(q, "9", "3", &["Nonnegative"]))
        && one(description, CORE, "DateQualifiers").is_some_and(|q| {
            plain_children(q, 1)
                && one(q, CORE, "DateFractions").and_then(scalar) == Some("DateTime")
        })
        && one(description, CORE, "StringQualifiers").and_then(variable_string_length) == Some(200)
    {
        let members: Vec<_> = description
            .children()
            .filter(Node::is_element)
            .filter_map(reference_identity)
            .collect();
        return (members.len() == 2
            && members[0] != members[1]
            && members
                .iter()
                .all(|(kind, _)| *kind == MetadataKind::Catalog))
        .then_some(members);
    }
    if count == 8
        && has_exact_xs_members(description, &["string"])
        && one(description, CORE, "StringQualifiers").and_then(variable_string_length) == Some(50)
    {
        // Exactly five catalogs, one document, and the verified string.
        let members: Vec<_> = description
            .children()
            .filter(Node::is_element)
            .filter_map(reference_identity)
            .collect();
        let distinct: BTreeSet<_> = members.iter().copied().collect();
        return (members.len() == 6
            && distinct.len() == 6
            && members
                .iter()
                .filter(|(kind, _)| *kind == MetadataKind::Catalog)
                .count()
                == 5
            && members
                .iter()
                .filter(|(kind, _)| *kind == MetadataKind::Document)
                .count()
                == 1)
            .then_some(members);
    }
    let members: Vec<_> = description
        .children()
        .filter(Node::is_element)
        .map(reference_identity)
        .collect::<Option<_>>()?;
    let distinct: BTreeSet<_> = members.iter().copied().collect();
    let workflow = count > 1
        && members
            .iter()
            .any(|(kind, _)| matches!(kind, MetadataKind::Task | MetadataKind::BusinessProcess))
        && members.iter().all(|(kind, _)| {
            matches!(
                kind,
                MetadataKind::Catalog
                    | MetadataKind::Document
                    | MetadataKind::Task
                    | MetadataKind::BusinessProcess
            )
        });
    let valid = workflow
        || (count <= 16
            && members
                .iter()
                .all(|(kind, _)| matches!(kind, MetadataKind::Catalog | MetadataKind::Document)))
        || (count <= 14 && members.iter().all(|(kind, _)| *kind == MetadataKind::Enum))
        || (count == 1 && members[0].0 == MetadataKind::ExchangePlan);
    (valid && distinct.len() == count).then_some(members)
}

// Own independent non-periodic register attributes have a separately
// verified reference bound and a smaller set of families than resources.
fn register_attribute_reference_members<'a>(
    description: Node<'a, '_>,
) -> Option<Vec<(MetadataKind, &'a str)>> {
    let count = description
        .children()
        .filter(Node::is_element)
        .take(52)
        .count();
    if !(1..=51).contains(&count) || !plain_children(description, count) {
        return None;
    }
    let members: Vec<_> = description
        .children()
        .filter(Node::is_element)
        .map(reference_identity)
        .collect::<Option<_>>()?;
    let distinct: BTreeSet<_> = members.iter().copied().collect();
    let family_count = |family| members.iter().filter(|(kind, _)| *kind == family).count();
    let catalog_document_enum = count == 16
        && family_count(MetadataKind::Catalog) == 7
        && family_count(MetadataKind::Document) == 8
        && family_count(MetadataKind::Enum) == 1;
    let valid = catalog_document_enum
        || members
            .iter()
            .all(|(kind, _)| matches!(kind, MetadataKind::Catalog | MetadataKind::Document))
        || (count == 1 && members[0].0 == MetadataKind::ExchangePlan);
    (valid && distinct.len() == count).then_some(members)
}

fn recorder_resource_reference_members<'a>(
    description: Node<'a, '_>,
    period: RecorderPeriod,
) -> Option<Vec<(MetadataKind, &'a str)>> {
    let family = match period {
        RecorderPeriod::Nonperiodical => MetadataKind::Catalog,
        RecorderPeriod::Day => MetadataKind::Document,
        _ => return None,
    };
    exact_reference_family_members(description, family, &[2])
}

// Bound the scan before reading member targets. Each caller provides
// independently proven counts; no duplicate type identities are accepted.
fn exact_reference_members<'a>(
    description: Node<'a, '_>,
    counts: &[usize],
) -> Option<Vec<(MetadataKind, &'a str)>> {
    let limit = counts.iter().copied().max()?;
    let count = description
        .children()
        .filter(Node::is_element)
        .take(limit + 1)
        .count();
    if !counts.contains(&count) || !plain_children(description, count) {
        return None;
    }
    let members: Vec<_> = description
        .children()
        .filter(Node::is_element)
        .map(reference_identity)
        .collect::<Option<_>>()?;
    (members.iter().copied().collect::<BTreeSet<_>>().len() == count).then_some(members)
}

fn exact_reference_family_members<'a>(
    description: Node<'a, '_>,
    family: MetadataKind,
    counts: &[usize],
) -> Option<Vec<(MetadataKind, &'a str)>> {
    let members = exact_reference_members(description, counts)?;
    members
        .iter()
        .all(|(kind, _)| *kind == family)
        .then_some(members)
}

// Native second-period controls verified only the observed shapes with
// each MainFilterOnPeriod mode, including the 330-catalog real-world type.
fn second_dimension_members<'a>(
    description: Node<'a, '_>,
    main_filter: bool,
) -> Option<Vec<(MetadataKind, &'a str)>> {
    if !main_filter {
        return exact_reference_family_members(description, MetadataKind::Catalog, &[5]);
    }
    let members = exact_reference_members(description, &[1, 2, 4, 47, 330])?;
    matches!(
        catalog_document_shape(&members)?,
        (0, 1 | 4) | (2 | 330, 0) | (4, 43)
    )
    .then_some(members)
}

fn catalog_document_shape(members: &[(MetadataKind, &str)]) -> Option<(usize, usize)> {
    let mut catalogs = 0;
    let mut documents = 0;
    for (kind, _) in members {
        match kind {
            MetadataKind::Catalog => catalogs += 1,
            MetadataKind::Document => documents += 1,
            _ => return None,
        }
    }
    Some((catalogs, documents))
}

fn second_resource_members<'a>(description: Node<'a, '_>) -> Option<Vec<(MetadataKind, &'a str)>> {
    let members = exact_reference_members(description, &[1, 51])?;
    matches!(catalog_document_shape(&members)?, (1, 0) | (7, 44)).then_some(members)
}

// Day and recorder-position keys differ in native 1C. The owner mode
// was checked independently; only these observed compositions are proven.
fn recorder_dimension_members<'a>(
    description: Node<'a, '_>,
    period: RecorderPeriod,
) -> Option<Vec<(MetadataKind, &'a str)>> {
    match period {
        RecorderPeriod::Nonperiodical => {
            exact_reference_family_members(description, MetadataKind::Document, &[1, 2, 3, 13, 19])
        }
        RecorderPeriod::Day => {
            let members = exact_reference_members(description, &[1, 3])?;
            matches!(catalog_document_shape(&members)?, (1, 0) | (0, 3)).then_some(members)
        }
        RecorderPeriod::RecorderPosition => {
            let members = exact_reference_members(description, &[1, 2, 25])?;
            matches!(
                catalog_document_shape(&members)?,
                (1 | 2, 0) | (0, 25) | (1, 1)
            )
            .then_some(members)
        }
        RecorderPeriod::Month => None,
    }
}

// Native 8.5.4 controls confirm only one catalog reference or a single
// catalog/document pair in an independent register, and only the pair
// for a resource in a Day recorder. Do not inherit XML 2.20 families.
fn register_reference_members_222<'a>(
    description: Node<'a, '_>,
    allow_single: bool,
) -> Option<Vec<(MetadataKind, &'a str)>> {
    let count = description
        .children()
        .filter(Node::is_element)
        .take(3)
        .count();
    if !(1..=2).contains(&count) || !plain_children(description, count) {
        return None;
    }
    let members: Vec<_> = description
        .children()
        .filter(Node::is_element)
        .map(reference_identity)
        .collect::<Option<_>>()?;
    let valid = match members.as_slice() {
        [(MetadataKind::Catalog, _)] => allow_single,
        [(MetadataKind::Catalog, _), (MetadataKind::Document, _)]
        | [(MetadataKind::Document, _), (MetadataKind::Catalog, _)] => true,
        _ => false,
    };
    valid.then_some(members)
}

fn reference_members<'a>(
    description: Node<'a, '_>,
    profile: DefinedTypeProfile,
) -> Option<Vec<(MetadataKind, &'a str)>> {
    match profile {
        DefinedTypeProfile::RegisterDimension220
        | DefinedTypeProfile::DirectRegisterDimension220 => {
            dimension_reference_members(description)
        }
        DefinedTypeProfile::RegisterResource220 | DefinedTypeProfile::DirectRegisterResource220 => {
            resource_reference_members(description)
        }
        DefinedTypeProfile::RecorderResource220(period, _) => {
            recorder_resource_reference_members(description, period)
        }
        DefinedTypeProfile::RecorderDimension220(period, _) => {
            recorder_dimension_members(description, period)
        }
        DefinedTypeProfile::DayIndependentDimension220(_) => {
            exact_reference_family_members(description, MetadataKind::Catalog, &[1, 2])
        }
        DefinedTypeProfile::MonthIndependentResource220(_) => {
            exact_reference_family_members(description, MetadataKind::Catalog, &[5])
        }
        DefinedTypeProfile::AccumulationResource220
        | DefinedTypeProfile::AccumulationDimension220
        | DefinedTypeProfile::AccumulationAttribute220
        | DefinedTypeProfile::AccumulationDateAttribute220
        | DefinedTypeProfile::DirectRecorderDimension220
        | DefinedTypeProfile::PeriodicAttribute220(PeriodicAttributeTypes {
            named_catalog_pair: false,
            ..
        })
        | DefinedTypeProfile::DirectIndependentPeriodicResource220
        | DefinedTypeProfile::DirectIndependentPeriodicDimension220
        | DefinedTypeProfile::DayIndependentResource220(..) => None,
        DefinedTypeProfile::SecondIndependentDimension220(main_filter, _) => {
            second_dimension_members(description, main_filter)
        }
        DefinedTypeProfile::SecondIndependentResource220(_) => second_resource_members(description),
        DefinedTypeProfile::SecondRecorderResource220(_) => {
            exact_reference_family_members(description, MetadataKind::Catalog, &[1])
        }
        DefinedTypeProfile::MonthIndependentDimension220(_)
        | DefinedTypeProfile::PeriodicAttribute220(PeriodicAttributeTypes {
            named_catalog_pair: true,
            ..
        }) => exact_reference_family_members(description, MetadataKind::Catalog, &[2]),
        DefinedTypeProfile::RegisterAttribute220
        | DefinedTypeProfile::DirectRegisterAttribute220 => {
            register_attribute_reference_members(description)
        }
        DefinedTypeProfile::IndependentRegisterReference222
        | DefinedTypeProfile::IndependentRegisterResource222 => {
            register_reference_members_222(description, true)
        }
        DefinedTypeProfile::DayRecorderResource222 => {
            register_reference_members_222(description, false)
        }
        DefinedTypeProfile::Attribute220 | DefinedTypeProfile::AttributeCatalogReference222 => {
            attribute_reference_members(description, profile)
        }
    }
}

fn attribute_reference_members<'a>(
    description: Node<'a, '_>,
    profile: DefinedTypeProfile,
) -> Option<Vec<(MetadataKind, &'a str)>> {
    // One optional StringQualifiers node is not a type member. Reject surplus
    // nodes before reading any target descriptor.
    let count = description
        .children()
        .filter(Node::is_element)
        .take(MAX_LARGE_REFERENCE_MEMBERS + 2)
        .count();
    if !(1..=MAX_LARGE_REFERENCE_MEMBERS + 1).contains(&count)
        || !plain_children(description, count)
    {
        return None;
    }
    let mut members = Vec::new();
    let mut has_string = false;
    let mut qualifiers = None;
    for node in description.children().filter(Node::is_element) {
        if node.has_tag_name((CORE, "StringQualifiers")) {
            if qualifiers.replace(node).is_some() {
                return None;
            }
        } else if is_string_member(node) {
            if has_string {
                return None;
            }
            has_string = true;
        } else {
            let member = reference_identity(node)?;
            // These families have narrower independently verified profiles.
            if matches!(
                member.0,
                MetadataKind::ChartOfAccounts | MetadataKind::ExchangePlan
            ) {
                return None;
            }
            members.push(member);
        }
    }
    let kind = members.first()?.0;
    let type_count = members.len() + usize::from(has_string);
    let workflow_refs = members
        .iter()
        .any(|(kind, _)| matches!(kind, MetadataKind::Task | MetadataKind::BusinessProcess));
    // Workflow objects are reference identities only, not route points or
    // value domains. Keep the native-proven pure-link family separate.
    let pure_large_family = !has_string
        && members.iter().all(|(kind, _)| {
            matches!(
                kind,
                MetadataKind::Catalog
                    | MetadataKind::Document
                    | MetadataKind::Task
                    | MetadataKind::BusinessProcess
            )
        });
    if workflow_refs && (profile != DefinedTypeProfile::Attribute220 || !pure_large_family) {
        return None;
    }
    if type_count > MAX_LARGE_REFERENCE_MEMBERS
        || (type_count > MAX_NAMED_REFERENCE_MEMBERS && !pure_large_family)
        || (type_count > 1 && profile != DefinedTypeProfile::Attribute220)
    {
        return None;
    }
    match (has_string, qualifiers) {
        (false, None) => {}
        (true, Some(qualifiers))
            if variable_string_length(qualifiers).is_some_and(|length| length > 0) => {}
        _ => return None,
    }
    if type_count > 1 {
        let mut distinct = BTreeSet::new();
        if members.iter().any(|&(kind, name)| {
            (has_string && !matches!(kind, MetadataKind::Catalog | MetadataKind::Document))
                || !distinct.insert((kind, name))
        }) {
            return None;
        }
    }
    // Resources and XML 2.22 require separate proof.
    if (profile == DefinedTypeProfile::AttributeCatalogReference222
        && kind != MetadataKind::Catalog)
        || (matches!(
            kind,
            MetadataKind::Enum | MetadataKind::ChartOfCharacteristicTypes
        ) && profile != DefinedTypeProfile::Attribute220)
    {
        return None;
    }
    Some(members)
}

// The two observed mixed primitive profiles have exact bounded qualifier
// shapes and reference families. Resolve every reference under the same
// snapshot/lease mechanism as the pure reference composites.
fn mixed_primitive_reference_members<'a>(
    description: Node<'a, '_>,
) -> Option<Vec<(MetadataKind, &'a str)>> {
    let wide = if plain_children(description, 15) {
        false
    } else if plain_children(description, 36) {
        true
    } else {
        return None;
    };
    let primitives: &[&str] = if wide {
        &["boolean", "decimal", "dateTime", "string"]
    } else {
        &["boolean", "decimal", "dateTime"]
    };
    if !has_exact_xs_members(description, primitives)
        || !one(description, CORE, "NumberQualifiers").is_some_and(|q| {
            let (digits, fraction) = if wide { ("17", "5") } else { ("15", "3") };
            decimal_qualifiers(q, digits, fraction, &["Any"])
        })
        || !one(description, CORE, "DateQualifiers").is_some_and(|q| {
            plain_children(q, 1)
                && one(q, CORE, "DateFractions").and_then(scalar) == Some("DateTime")
        })
        || (wide
            && one(description, CORE, "StringQualifiers").and_then(variable_string_length)
                != Some(1024))
    {
        return None;
    }
    let mut members = Vec::new();
    let mut distinct = BTreeSet::new();
    for node in description.children().filter(Node::is_element) {
        if node.has_tag_name((CORE, "NumberQualifiers"))
            || node.has_tag_name((CORE, "DateQualifiers"))
            || (wide && node.has_tag_name((CORE, "StringQualifiers")))
            || primitives.iter().any(|name| is_xs_member(node, name))
        {
            continue;
        }
        let member = reference_identity(node)?;
        if !distinct.insert(member) {
            return None;
        }
        members.push(member);
    }
    let count = |kind| members.iter().filter(|(k, _)| *k == kind).count();
    let valid = if wide {
        members.len() == 29
            && count(MetadataKind::Catalog) == 23
            && count(MetadataKind::Document) == 2
            && count(MetadataKind::Enum) == 3
            && count(MetadataKind::ChartOfAccounts) == 1
    } else {
        members.len() == 10 && count(MetadataKind::Catalog) == 9 && count(MetadataKind::Enum) == 1
    };
    valid.then_some(members)
}

// Other observed exact profiles: five catalogs plus Boolean, ten
// exchange plans, or one catalog plus one chart of accounts.
fn small_special_reference_members<'a>(
    description: Node<'a, '_>,
) -> Option<Vec<(MetadataKind, &'a str)>> {
    let count = description
        .children()
        .filter(Node::is_element)
        .take(11)
        .count();
    if !matches!(count, 2 | 6 | 10) || !plain_children(description, count) {
        return None;
    }
    let mut members = Vec::new();
    let mut distinct = BTreeSet::new();
    let mut has_boolean = false;
    for node in description.children().filter(Node::is_element) {
        if is_xs_member(node, "boolean") {
            if has_boolean {
                return None;
            }
            has_boolean = true;
            continue;
        }
        let member = reference_identity(node)?;
        if !distinct.insert(member) {
            return None;
        }
        members.push(member);
    }
    let kind_count = |kind| members.iter().filter(|(k, _)| *k == kind).count();
    let valid = match count {
        2 => {
            !has_boolean
                && kind_count(MetadataKind::Catalog) == 1
                && kind_count(MetadataKind::ChartOfAccounts) == 1
        }
        6 => has_boolean && kind_count(MetadataKind::Catalog) == 5,
        10 => !has_boolean && kind_count(MetadataKind::ExchangePlan) == 10,
        _ => false,
    };
    valid.then_some(members)
}

fn reference_identity<'a>(member: Node<'a, '_>) -> Option<(MetadataKind, &'a str)> {
    if !member.has_tag_name((CORE, "Type")) {
        return None;
    }
    let (prefix, local) = scalar(member)?.split_once(':')?;
    if member.lookup_namespace_uri(Some(prefix)) != Some(CFG) {
        return None;
    }
    let (family, name) = local.split_once('.')?;
    let kind = match family {
        "CatalogRef" => MetadataKind::Catalog,
        "DocumentRef" => MetadataKind::Document,
        "EnumRef" => MetadataKind::Enum,
        "ChartOfAccountsRef" => MetadataKind::ChartOfAccounts,
        "ExchangePlanRef" => MetadataKind::ExchangePlan,
        "TaskRef" => MetadataKind::Task,
        "BusinessProcessRef" => MetadataKind::BusinessProcess,
        // Characteristic.<name> is the plan's value domain, not a reference
        // to a characteristic definition. Deliberately do not alias it.
        "ChartOfCharacteristicTypesRef" => MetadataKind::ChartOfCharacteristicTypes,
        _ => return None,
    };
    Some((kind, name))
}

fn accumulation_owner(item: Node<'_, '_>, name: &str) -> bool {
    let Some(properties) = one(item, MD, "Properties") else {
        return false;
    };
    let value = |key| one(properties, MD, key).and_then(scalar);
    !has_borrowed_identity(properties)
        && value("Name") == Some(name)
        // All four owner combinations were verified with a Managed root only.
        // accumulation_sources checks the root independently at discovery and apply.
        && matches!(
            (value("RegisterType"), value("DataLockControlMode")),
            (Some("Balance" | "Turnovers"), Some("Managed" | "Automatic"))
        )
        && value("EnableTotalsSplitting") == Some("true")
        && value("FullTextSearch") == Some("DontUse")
}

fn independent_register(item: Node<'_, '_>) -> bool {
    one(item, MD, "Properties").is_some_and(|properties| {
        !has_borrowed_identity(properties)
            && one(properties, MD, "InformationRegisterPeriodicity").and_then(scalar)
                == Some("Nonperiodical")
            && one(properties, MD, "WriteMode").and_then(scalar) == Some("Independent")
    })
}

// Periodicity and totals are checked independently of the named type.
fn independent_period_without_totals(item: Node<'_, '_>, period: &str) -> Option<bool> {
    independent_period_with_last_total(item, period, "false")
}

fn independent_period_with_last_total(
    item: Node<'_, '_>,
    period: &str,
    last_total: &str,
) -> Option<bool> {
    register_period_filter(item, period, "Independent", last_total)
}

fn register_period_filter(
    item: Node<'_, '_>,
    period: &str,
    write_mode: &str,
    last_total: &str,
) -> Option<bool> {
    let properties = one(item, MD, "Properties")?;
    if has_borrowed_identity(properties)
        || one(properties, MD, "InformationRegisterPeriodicity").and_then(scalar) != Some(period)
        || one(properties, MD, "WriteMode").and_then(scalar) != Some(write_mode)
        || one(properties, MD, "EnableTotalsSliceFirst").and_then(scalar) != Some("false")
        || one(properties, MD, "EnableTotalsSliceLast").and_then(scalar) != Some(last_total)
    {
        return None;
    }
    match one(properties, MD, "MainFilterOnPeriod").and_then(scalar)? {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

const fn number(digits: u8, fraction_digits: u8, non_negative: bool) -> NumberQualifiers {
    NumberQualifiers {
        digits,
        fraction_digits,
        non_negative,
    }
}

fn periodic_attribute_flags<'a>(
    item: Node<'a, '_>,
) -> Option<(&'a str, &'a str, &'a str, &'a str, &'a str)> {
    let properties = one(item, MD, "Properties").filter(|p| !has_borrowed_identity(*p))?;
    let value = |key| scalar(one(properties, MD, key)?);
    Some((
        value("WriteMode")?,
        value("InformationRegisterPeriodicity")?,
        value("MainFilterOnPeriod")?,
        value("EnableTotalsSliceFirst")?,
        value("EnableTotalsSliceLast")?,
    ))
}

fn periodic_attribute_profile(item: Node<'_, '_>, root_220: bool) -> Option<DefinedTypeProfile> {
    const DAY: &[NumberQualifiers] = &[number(10, 0, false)];
    const MONTH: &[NumberQualifiers] = &[number(5, 2, true)];
    const SECOND: &[NumberQualifiers] = &[
        number(10, 0, false),
        number(15, 0, false),
        number(25, 0, false),
    ];
    const POSITION: &[NumberQualifiers] = &[number(15, 2, false), number(10, 4, true)];
    let string = PeriodicAttributeTypes {
        variable_string: VariableString::Standard,
        ..PeriodicAttributeTypes::default()
    };
    let string_and_catalog = PeriodicAttributeTypes {
        direct_references: &[MetadataKind::Catalog],
        ..string
    };
    let types = match periodic_attribute_flags(item)? {
        // The pre-existing named catalog pair has its own version checks.
        ("Independent", "Second", "false", "false", "false") if !root_220 => {
            PeriodicAttributeTypes {
                named_catalog_pair: true,
                ..PeriodicAttributeTypes::default()
            }
        }
        _ if !root_220 => return None,
        ("Independent", "Second", "false", "false", "false") => PeriodicAttributeTypes {
            named_catalog_pair: true,
            boolean: true,
            direct_references: &[MetadataKind::Enum],
            numbers: SECOND,
            dates: &[DateFractions::DateTime],
            ..string
        },
        ("Independent", "Second", "true", "false", "false") => string,
        ("Independent", "Month", "false", "false", "false") => PeriodicAttributeTypes {
            direct_references: &[MetadataKind::Document],
            ..PeriodicAttributeTypes::default()
        },
        ("Independent", "Month", "true", "false", "false") => PeriodicAttributeTypes {
            boolean: true,
            direct_references: &[MetadataKind::Enum],
            dates: &[DateFractions::Date],
            numbers: MONTH,
            ..string
        },
        ("Independent", "Day", "false", "false", "false") => PeriodicAttributeTypes {
            boolean: true,
            direct_references: &[MetadataKind::Enum],
            dates: &[DateFractions::Date],
            ..string
        },
        ("Independent", "Quarter", "true", "false", "false") => PeriodicAttributeTypes {
            dates: &[DateFractions::Date],
            ..PeriodicAttributeTypes::default()
        },
        ("Independent", "Day", "true", "false", "false") => PeriodicAttributeTypes {
            boolean: true,
            direct_references: &[MetadataKind::Catalog, MetadataKind::Enum],
            dates: &[DateFractions::Date, DateFractions::DateTime],
            numbers: DAY,
            ..string
        },
        ("Independent", "Day", "true", "false", "true") => PeriodicAttributeTypes {
            variable_string: VariableString::Exact(120),
            ..PeriodicAttributeTypes::default()
        },
        ("RecorderSubordinate", "RecorderPosition", "false", "false", "false") => {
            PeriodicAttributeTypes {
                boolean: true,
                dates: &[DateFractions::Date, DateFractions::DateTime],
                numbers: POSITION,
                direct_references: &[
                    MetadataKind::Catalog,
                    MetadataKind::ChartOfCharacteristicTypes,
                ],
                ..string
            }
        }
        ("RecorderSubordinate", "Day", "false", "false", "false") => PeriodicAttributeTypes {
            boolean: true,
            ..string_and_catalog
        },
        ("RecorderSubordinate", "Month", "false", "false", "false") => string_and_catalog,
        ("RecorderSubordinate", "Second", "false", "false", "false")
        | ("RecorderSubordinate", "RecorderPosition", "false", "true", "false")
        | ("RecorderSubordinate", "RecorderPosition", "false", "false", "true") => {
            PeriodicAttributeTypes {
                direct_references: &[MetadataKind::Catalog],
                ..PeriodicAttributeTypes::default()
            }
        }
        _ => return None,
    };
    Some(DefinedTypeProfile::PeriodicAttribute220(types))
}

fn periodic_resource_profile(item: Node<'_, '_>, root_220: bool) -> Option<DefinedTypeProfile> {
    if independent_period_without_totals(item, "Second") == Some(false) {
        return Some(DefinedTypeProfile::SecondIndependentResource220(root_220));
    }
    if let Some(period) = recorder_period(item) {
        let direct_primitives = one(item, MD, "Properties").is_some_and(|properties| {
            [
                "MainFilterOnPeriod",
                "EnableTotalsSliceFirst",
                "EnableTotalsSliceLast",
            ]
            .iter()
            .all(|name| one(properties, MD, name).and_then(scalar) == Some("false"))
        });
        return Some(DefinedTypeProfile::RecorderResource220(
            period,
            root_220 && direct_primitives,
        ));
    }
    if register_period_filter(item, "Second", "RecorderSubordinate", "false") == Some(false) {
        Some(DefinedTypeProfile::SecondRecorderResource220(root_220))
    } else if independent_period_without_totals(item, "Month") == Some(true) {
        Some(DefinedTypeProfile::MonthIndependentResource220(root_220))
    } else if independent_period_without_totals(item, "Day") == Some(true) {
        Some(DefinedTypeProfile::DayIndependentResource220(
            false, root_220,
        ))
    } else if independent_period_with_last_total(item, "Day", "true") == Some(true) {
        Some(DefinedTypeProfile::DayIndependentResource220(true, false))
    } else if root_220
        && ["Day", "Month", "Year", "Quarter", "Second"]
            .iter()
            .any(|period| independent_period_without_totals(item, period).is_some())
    {
        Some(DefinedTypeProfile::DirectIndependentPeriodicResource220)
    } else {
        None
    }
}

fn periodic_dimension_profile(item: Node<'_, '_>, root_220: bool) -> Option<DefinedTypeProfile> {
    // Native key checks confirm a single CatalogRef in all five recorder periods
    // only with the standard disabled period filter and totals.
    let direct_catalog = root_220
        && [
            "Nonperiodical",
            "Day",
            "Month",
            "RecorderPosition",
            "Second",
        ]
        .iter()
        .any(|period| {
            register_period_filter(item, period, "RecorderSubordinate", "false") == Some(false)
        });
    recorder_dimension_period(item)
        .map(|period| DefinedTypeProfile::RecorderDimension220(period, direct_catalog))
        .or_else(|| direct_catalog.then_some(DefinedTypeProfile::DirectRecorderDimension220))
        .or_else(|| {
            independent_period_without_totals(item, "Day")
                .map(|_| DefinedTypeProfile::DayIndependentDimension220(root_220))
        })
        .or_else(|| {
            independent_period_without_totals(item, "Second").map(|main_filter| {
                DefinedTypeProfile::SecondIndependentDimension220(main_filter, root_220)
            })
        })
        .or_else(|| {
            (independent_period_without_totals(item, "Month") == Some(true))
                .then_some(DefinedTypeProfile::MonthIndependentDimension220(root_220))
        })
        .or_else(|| {
            (root_220
                && ["Month", "Year", "Quarter"]
                    .iter()
                    .any(|period| independent_period_without_totals(item, period).is_some()))
            .then_some(DefinedTypeProfile::DirectIndependentPeriodicDimension220)
        })
}

fn recorder_period(item: Node<'_, '_>) -> Option<RecorderPeriod> {
    let properties = one(item, MD, "Properties")?;
    if has_borrowed_identity(properties)
        || one(properties, MD, "WriteMode").and_then(scalar) != Some("RecorderSubordinate")
    {
        return None;
    }
    match one(properties, MD, "InformationRegisterPeriodicity").and_then(scalar)? {
        "Nonperiodical" => Some(RecorderPeriod::Nonperiodical),
        "Day" => Some(RecorderPeriod::Day),
        "Month" => Some(RecorderPeriod::Month),
        "RecorderPosition" => Some(RecorderPeriod::RecorderPosition),
        _ => None,
    }
}

fn recorder_dimension_period(item: Node<'_, '_>) -> Option<RecorderPeriod> {
    let period = recorder_period(item)?;
    if period == RecorderPeriod::Nonperiodical {
        return Some(period);
    }
    if !matches!(
        period,
        RecorderPeriod::Day | RecorderPeriod::RecorderPosition
    ) {
        return None;
    }
    let properties = one(item, MD, "Properties")?;
    (one(properties, MD, "MainFilterOnPeriod").and_then(scalar) == Some("false")
        && one(properties, MD, "EnableTotalsSliceFirst").and_then(scalar) == Some("false")
        && one(properties, MD, "EnableTotalsSliceLast").and_then(scalar) == Some("false"))
    .then_some(period)
}

fn declared_tabular_section(document: Node<'_, '_>, name: &str) -> bool {
    one(document, MD, "ChildObjects").is_some_and(|children| {
        children
            .children()
            .filter(|child| child.has_tag_name((MD, "TabularSection")))
            .filter(|child| {
                one(*child, MD, "Properties").is_some_and(|properties| {
                    !has_borrowed_identity(properties)
                        && one(properties, MD, "Name").and_then(scalar) == Some(name)
                })
            })
            .count()
            == 1
    })
}

fn one<'a, 'i>(node: Node<'a, 'i>, ns: &str, name: &str) -> Option<Node<'a, 'i>> {
    let mut children = node
        .children()
        .filter(|child| child.has_tag_name((ns, name)));
    let first = children.next()?;
    children.next().is_none().then_some(first)
}

fn scalar<'a>(node: Node<'a, '_>) -> Option<&'a str> {
    if node.attributes().len() != 0 || node.children().any(|child| !child.is_text()) {
        return None;
    }
    node.text()
}

fn type_description<'a, 'i>(root: Node<'a, 'i>, expected: &str) -> Option<Node<'a, 'i>> {
    let object = one(root, MD, "DefinedType")?;
    let properties = one(object, MD, "Properties")?;
    if scalar(one(properties, MD, "Name")?)? != expected || has_borrowed_identity(properties) {
        return None;
    }
    one(properties, MD, "Type")
}

fn ownership_marker(namespace: Option<&str>, name: &str) -> bool {
    namespace == Some(MD) && matches!(name, "ObjectBelonging" | "ExtendedConfigurationObject")
}

fn has_borrowed_identity(properties: Node<'_, '_>) -> bool {
    properties.children().any(|child| {
        let tag = child.tag_name();
        ownership_marker(tag.namespace(), tag.name())
    })
}

fn is_xs_member(member: Node<'_, '_>, expected: &str) -> bool {
    member.has_tag_name((CORE, "Type"))
        && scalar(member)
            .and_then(|value| value.split_once(':'))
            .is_some_and(|(prefix, local)| {
                local == expected && member.lookup_namespace_uri(Some(prefix)) == Some(XS)
            })
}

fn is_string_member(member: Node<'_, '_>) -> bool {
    is_xs_member(member, "string")
}

// Actual XML 2.20 attribute profile: Boolean, signed 11.4 decimal and
// variable string of length 255. Preserve the named definition verbatim.
fn primitive_composite(description: Node<'_, '_>) -> bool {
    if !plain_children(description, 5) {
        return false;
    }
    has_exact_xs_members(description, &["boolean", "decimal", "string"])
        && one(description, CORE, "StringQualifiers").and_then(variable_string_length) == Some(255)
        && one(description, CORE, "NumberQualifiers")
            .is_some_and(|q| decimal_qualifiers(q, "11", "4", &["Any"]))
}

fn has_exact_xs_members(description: Node<'_, '_>, expected: &[&str]) -> bool {
    expected.iter().all(|name| {
        description
            .children()
            .filter(|node| is_xs_member(*node, name))
            .count()
            == 1
    })
}

fn primitive_for_profile(description: Node<'_, '_>, profile: DefinedTypeProfile) -> bool {
    match profile {
        DefinedTypeProfile::AccumulationResource220
        | DefinedTypeProfile::AccumulationDimension220
        | DefinedTypeProfile::AccumulationAttribute220
        | DefinedTypeProfile::AccumulationDateAttribute220
        | DefinedTypeProfile::AttributeCatalogReference222
        | DefinedTypeProfile::IndependentRegisterReference222
        | DefinedTypeProfile::IndependentRegisterResource222
        | DefinedTypeProfile::DayRecorderResource222
        | DefinedTypeProfile::MonthIndependentDimension220(_)
        | DefinedTypeProfile::SecondIndependentDimension220(..)
        | DefinedTypeProfile::SecondIndependentResource220(_)
        | DefinedTypeProfile::SecondRecorderResource220(_)
        | DefinedTypeProfile::PeriodicAttribute220(_)
        | DefinedTypeProfile::DirectRecorderDimension220
        | DefinedTypeProfile::DirectIndependentPeriodicResource220
        | DefinedTypeProfile::DirectIndependentPeriodicDimension220
        | DefinedTypeProfile::RecorderDimension220(
            RecorderPeriod::Day | RecorderPeriod::Month | RecorderPeriod::RecorderPosition,
            _,
        ) => false,
        DefinedTypeProfile::RegisterDimension220
        | DefinedTypeProfile::DirectRegisterDimension220 => {
            variable_string(description).is_some_and(|length| (1..=200).contains(&length))
                || native_dimension_decimal(description)
        }
        DefinedTypeProfile::DayIndependentDimension220(_) => {
            matches!(variable_string(description), Some(36 | 50 | 200))
        }
        DefinedTypeProfile::MonthIndependentResource220(_) => {
            exact_nonnegative_decimal(description, "15", "2")
        }
        DefinedTypeProfile::DayIndependentResource220(false, _) => {
            variable_string(description) == Some(150)
        }
        DefinedTypeProfile::DayIndependentResource220(true, _) => {
            exact_nonnegative_decimal(description, "10", "4")
        }
        DefinedTypeProfile::RegisterAttribute220
        | DefinedTypeProfile::DirectRegisterAttribute220 => {
            variable_string(description).is_some_and(|length| length > 0)
                || bounded_decimal(description).is_some()
                || (plain_children(description, 2)
                    && one(description, CORE, "Type")
                        .is_some_and(|member| is_xs_member(member, "decimal"))
                    && one(description, CORE, "NumberQualifiers")
                        .is_some_and(|q| decimal_qualifiers(q, "10", "0", &["Nonnegative"])))
        }
        DefinedTypeProfile::RecorderDimension220(RecorderPeriod::Nonperiodical, _) => {
            plain_children(description, 2)
                && one(description, CORE, "Type")
                    .is_some_and(|member| is_xs_member(member, "decimal"))
                && one(description, CORE, "NumberQualifiers")
                    .is_some_and(|q| decimal_qualifiers(q, "1", "0", &["Nonnegative"]))
        }
        DefinedTypeProfile::RecorderResource220(period, _) => {
            recorder_resource_primitive(description, period)
        }
        DefinedTypeProfile::RegisterResource220 | DefinedTypeProfile::DirectRegisterResource220 => {
            variable_string(description).is_some_and(|length| length > 0)
                || bounded_decimal(description).is_some()
                || resource_primitive_composite(description)
        }
        DefinedTypeProfile::Attribute220 => {
            variable_string(description).is_some()
                || bounded_decimal(description).is_some()
                || primitive_composite(description)
        }
    }
}

fn exact_nonnegative_decimal(description: Node<'_, '_>, digits: &str, fraction: &str) -> bool {
    plain_children(description, 2)
        && one(description, CORE, "Type").is_some_and(|member| is_xs_member(member, "decimal"))
        && one(description, CORE, "NumberQualifiers")
            .is_some_and(|q| decimal_qualifiers(q, digits, fraction, &["Nonnegative"]))
}

// Recorder/periodic resource profiles are proven separately from the
// independent register: do not inherit its broader reference or type rules.
fn recorder_resource_primitive(description: Node<'_, '_>, period: RecorderPeriod) -> bool {
    if period == RecorderPeriod::Nonperiodical && variable_string(description) == Some(150) {
        return true;
    }
    if !plain_children(description, 2)
        || !one(description, CORE, "Type").is_some_and(|member| is_xs_member(member, "decimal"))
    {
        return false;
    }
    let Some(q) = one(description, CORE, "NumberQualifiers") else {
        return false;
    };
    match period {
        RecorderPeriod::RecorderPosition => {
            decimal_qualifiers(q, "15", "2", &["Any", "Nonnegative"])
        }
        RecorderPeriod::Month => decimal_qualifiers(q, "15", "2", &["Any"]),
        RecorderPeriod::Nonperiodical => {
            decimal_qualifiers(q, "15", "2", &["Any", "Nonnegative"])
                || decimal_qualifiers(q, "16", "3", &["Nonnegative"])
                || decimal_qualifiers(q, "16", "5", &["Any"])
                || decimal_qualifiers(q, "18", "6", &["Any"])
        }
        RecorderPeriod::Day => false,
    }
}

fn resource_primitive_composite(description: Node<'_, '_>) -> bool {
    if plain_children(description, 3) {
        return has_exact_xs_members(description, &["boolean", "string"])
            && one(description, CORE, "StringQualifiers").and_then(variable_string_length)
                == Some(120);
    }
    plain_children(description, 2)
        && one(description, CORE, "Type").is_some_and(|member| is_xs_member(member, "decimal"))
        && one(description, CORE, "NumberQualifiers").is_some_and(|q| {
            decimal_qualifiers(q, "5", "0", &["Nonnegative"])
                || decimal_qualifiers(q, "18", "6", &["Any"])
        })
}

// Length/precision of key fields have separate native constraints from resources.
fn native_dimension_decimal(description: Node<'_, '_>) -> bool {
    let Some(member) = one(description, CORE, "Type") else {
        return false;
    };
    let Some(qualifiers) = one(description, CORE, "NumberQualifiers") else {
        return false;
    };
    plain_children(description, 2)
        && is_xs_member(member, "decimal")
        && ["10", "19"]
            .iter()
            .any(|digits| decimal_qualifiers(qualifiers, digits, "0", &["Nonnegative"]))
}

fn variable_string(description: Node<'_, '_>) -> Option<u32> {
    let member = one(description, CORE, "Type")?;
    if !plain_children(description, 2) || !is_string_member(member) {
        return None;
    }
    variable_string_length(one(description, CORE, "StringQualifiers")?)
}

fn variable_string_length(qualifiers: Node<'_, '_>) -> Option<u32> {
    let length = scalar(one(qualifiers, CORE, "Length")?)?
        .parse::<u32>()
        .ok()?;
    (plain_children(qualifiers, 2)
        && length <= 1024
        && scalar(one(qualifiers, CORE, "AllowedLength")?)? == "Variable")
        .then_some(length)
}

// Both signs are native-tested with the installed 15.2 profile; do not infer other formats.
fn bounded_decimal(description: Node<'_, '_>) -> Option<()> {
    let member = one(description, CORE, "Type")?;
    let qualifiers = one(description, CORE, "NumberQualifiers")?;
    (plain_children(description, 2)
        && is_xs_member(member, "decimal")
        && decimal_qualifiers(qualifiers, "15", "2", &["Any", "Nonnegative"]))
    .then_some(())
}

fn decimal_qualifiers(
    qualifiers: Node<'_, '_>,
    digits: &str,
    fraction: &str,
    signs: &[&str],
) -> bool {
    plain_children(qualifiers, 3)
        && one(qualifiers, CORE, "Digits").and_then(scalar) == Some(digits)
        && one(qualifiers, CORE, "FractionDigits").and_then(scalar) == Some(fraction)
        && one(qualifiers, CORE, "AllowedSign")
            .and_then(scalar)
            .is_some_and(|sign| signs.contains(&sign))
}

fn plain_children(node: Node<'_, '_>, count: usize) -> bool {
    node.attributes().len() == 0
        && node.children().filter(Node::is_element).count() == count
        && node.children().all(|child| {
            child.is_element()
                || (child.is_text() && child.text().is_some_and(|value| value.trim().is_empty()))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accumulation_resource_requires_unique_native_owner_properties() {
        let owner = format!(
            r#"<AccumulationRegister xmlns="{MD}"><Properties><Name>Sales</Name>
            <RegisterType>Turnovers</RegisterType><DataLockControlMode>Managed</DataLockControlMode>
            <EnableTotalsSplitting>true</EnableTotalsSplitting><FullTextSearch>DontUse</FullTextSearch>
            </Properties></AccumulationRegister>"#
        );
        let supports = |xml: &str| {
            let doc = roxmltree::Document::parse(xml).unwrap();
            accumulation_owner(doc.root_element(), "Sales")
        };
        assert!(supports(&owner));
        for (key, original, alternative) in [
            ("RegisterType", "Turnovers", "Balance"),
            ("DataLockControlMode", "Managed", "Automatic"),
        ] {
            let field = format!("<{key}>{original}</{key}>");
            let other = format!("<{key}>{alternative}</{key}>");
            assert!(supports(&owner.replace(&field, &other)));
            assert!(!supports(
                &owner.replace(&field, &format!("{field}{other}"))
            ));
        }
        for (name, expected, unsupported) in [
            ("RegisterType", "Turnovers", "BalanceAndTurnovers"),
            ("DataLockControlMode", "Managed", "ManagedAndAutomatic"),
            ("EnableTotalsSplitting", "true", "false"),
            ("FullTextSearch", "DontUse", "Use"),
        ] {
            let field = format!("<{name}>{expected}</{name}>");
            for change in [
                String::new(),
                field.repeat(2),
                field.replace(expected, unsupported),
                format!("<{name} xmlns='urn:other'>{expected}</{name}>"),
                format!("<{name}>{expected}<Extra/></{name}>"),
            ] {
                assert!(
                    !supports(&owner.replace(&field, &change)),
                    "{name}: {change}"
                );
            }
        }
        for marker in [
            "<ObjectBelonging>Adopted</ObjectBelonging>",
            "<ExtendedConfigurationObject/>",
        ] {
            assert!(!supports(
                &owner.replace("</Properties>", &format!("{marker}</Properties>"))
            ));
        }
    }

    #[test]
    fn accumulation_resource_number_matrix_is_closed() {
        let profile = DefinedTypeProfile::AccumulationResource220;
        assert!(!profile.has_named_types());
        assert_eq!(profile.direct_reference_kinds(), []);
        let mut caps = crate::project::metadata_create::capabilities();
        ProjectSession::configure_register_creation_types(&mut caps, Some(profile));
        assert_eq!(caps.primitive_types.len(), 1);
        assert_eq!(
            caps.primitive_types[0].default,
            CreateType::from(number(15, 2, false))
        );
        assert_eq!(caps.number_qualifiers, [number(15, 2, false)]);
        for digits in 0..=38 {
            for fraction in 0..=digits {
                for sign in [false, true] {
                    let value = CreateType::from(number(digits, fraction, sign));
                    assert_eq!(
                        profile.supports_register_primitive(&value),
                        (digits, fraction, sign) == (15, 2, false)
                    );
                }
            }
        }
    }

    #[test]
    fn last_slice_attribute_requires_the_exact_variable_string() {
        let xml = format!(
            r#"<InformationRegister xmlns="{MD}"><Properties>
                <WriteMode>Independent</WriteMode>
                <InformationRegisterPeriodicity>Day</InformationRegisterPeriodicity>
                <MainFilterOnPeriod>true</MainFilterOnPeriod>
                <EnableTotalsSliceFirst>false</EnableTotalsSliceFirst>
                <EnableTotalsSliceLast>true</EnableTotalsSliceLast>
            </Properties></InformationRegister>"#
        );
        let doc = roxmltree::Document::parse(&xml).unwrap();
        assert!(periodic_attribute_profile(doc.root_element(), false).is_none());
        let profile = periodic_attribute_profile(doc.root_element(), true).unwrap();
        assert!(!profile.has_named_types());
        assert_eq!(profile.direct_reference_kinds(), []);
        for length in 0..=1025 {
            for fixed in [false, true] {
                assert_eq!(
                    profile.supports_register_primitive(&CreateType::String { length, fixed }),
                    !fixed && length == 120
                );
            }
        }
        for fractions in [
            DateFractions::Date,
            DateFractions::DateTime,
            DateFractions::Time,
        ] {
            assert!(!profile.supports_register_primitive(&CreateType::Date { fractions }));
        }
    }

    #[test]
    fn register_discovery_uses_the_qualified_ownership_markers_of_the_expanded_root() {
        let owner = format!(
            r#"<MetaDataObject xmlns="{MD}" version="2.20">
            <InformationRegister><Properties>
                <WriteMode>Independent</WriteMode>
                <InformationRegisterPeriodicity>Month</InformationRegisterPeriodicity>
                <MainFilterOnPeriod>false</MainFilterOnPeriod>
                <EnableTotalsSliceFirst>false</EnableTotalsSliceFirst>
                <EnableTotalsSliceLast>false</EnableTotalsSliceLast>
            </Properties></InformationRegister></MetaDataObject>"#
        );
        let doc = roxmltree::Document::parse(&owner).unwrap();
        for (marker, expected) in [
            ("", true),
            ("<ObjectBelonging>Adopted</ObjectBelonging>", false),
            ("<ExtendedConfigurationObject/>", false),
            ("<ObjectBelonging xmlns='urn:vendor'/>", true),
        ] {
            let xml = format!(
                r#"<MetaDataObject xmlns="{MD}" version="2.20">
                <Configuration uuid="11111111-1111-4111-8111-111111111111">
                <Properties><Name>Demo</Name>{marker}</Properties>
                </Configuration></MetaDataObject>"#
            );
            let configuration =
                metadata_parser::parse(&xml, None, metadata_parser::PropertiesMode::All).unwrap();
            let profiles = register_profiles(
                &configuration,
                doc.root_element(),
                &[CreationKind::Resource, CreationKind::Attribute],
            );
            assert!(profiles[0].1.is_some());
            assert_eq!(profiles[1].1.is_some(), expected, "{marker}");
        }
    }

    #[test]
    fn periodic_attribute_numbers_require_the_whole_native_combination() {
        for (mode, period, main, allowed) in [
            ("Independent", "Day", true, &[(10, 0, false)][..]),
            ("Independent", "Day", false, &[]),
            ("Independent", "Month", true, &[(5, 2, true)]),
            ("Independent", "Month", false, &[]),
            (
                "Independent",
                "Second",
                false,
                &[(10, 0, false), (15, 0, false), (25, 0, false)],
            ),
            ("Independent", "Second", true, &[]),
            ("Independent", "Quarter", true, &[]),
            ("Independent", "Year", false, &[]),
            (
                "RecorderSubordinate",
                "RecorderPosition",
                false,
                &[(15, 2, false), (10, 4, true)],
            ),
            ("RecorderSubordinate", "RecorderPosition", true, &[]),
            ("RecorderSubordinate", "Day", false, &[]),
            ("RecorderSubordinate", "Month", false, &[]),
            ("RecorderSubordinate", "Second", false, &[]),
        ] {
            for (first, last) in [(false, false), (true, false), (false, true), (true, true)] {
                let xml = format!(
                    r#"<InformationRegister xmlns="{MD}"><Properties>
                        <WriteMode>{mode}</WriteMode>
                        <InformationRegisterPeriodicity>{period}</InformationRegisterPeriodicity>
                        <MainFilterOnPeriod>{main}</MainFilterOnPeriod>
                        <EnableTotalsSliceFirst>{first}</EnableTotalsSliceFirst>
                        <EnableTotalsSliceLast>{last}</EnableTotalsSliceLast>
                    </Properties></InformationRegister>"#
                );
                let doc = roxmltree::Document::parse(&xml).unwrap();
                for root_220 in [false, true] {
                    let profile = periodic_attribute_profile(doc.root_element(), root_220);
                    for digits in 0..=39 {
                        for fraction in 0..=digits + 1 {
                            for sign in [false, true] {
                                let value = CreateType::from(number(digits, fraction, sign));
                                let verified = root_220
                                    && !first
                                    && !last
                                    && allowed.contains(&(digits, fraction, sign));
                                assert_eq!(
                                    profile.is_some_and(|p| p.supports_register_primitive(&value)),
                                    verified,
                                    "{xml}, root_220={root_220}, {value:?}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn periodic_attribute_boolean_and_references_require_exact_profiles() {
        for (mode, period, main, allowed) in [
            ("Independent", "Day", false, true),
            ("Independent", "Day", true, true),
            ("Independent", "Month", true, true),
            ("Independent", "Month", false, false),
            ("Independent", "Second", false, true),
            ("Independent", "Second", true, false),
            ("Independent", "Quarter", true, false),
            ("Independent", "Year", false, false),
            ("Independent", "RecorderPosition", false, false),
            ("RecorderSubordinate", "RecorderPosition", false, true),
            ("RecorderSubordinate", "RecorderPosition", true, false),
            ("RecorderSubordinate", "Day", false, true),
            ("RecorderSubordinate", "Day", true, false),
            ("RecorderSubordinate", "Month", false, false),
            ("RecorderSubordinate", "Second", false, false),
        ] {
            for (first, last) in [(false, false), (true, false), (false, true), (true, true)] {
                let xml = format!(
                    r#"<InformationRegister xmlns="{MD}"><Properties>
                        <WriteMode>{mode}</WriteMode>
                        <InformationRegisterPeriodicity>{period}</InformationRegisterPeriodicity>
                        <MainFilterOnPeriod>{main}</MainFilterOnPeriod>
                        <EnableTotalsSliceFirst>{first}</EnableTotalsSliceFirst>
                        <EnableTotalsSliceLast>{last}</EnableTotalsSliceLast>
                    </Properties></InformationRegister>"#
                );
                let doc = roxmltree::Document::parse(&xml).unwrap();
                for root_220 in [false, true] {
                    let profile = periodic_attribute_profile(doc.root_element(), root_220);
                    assert_eq!(
                        profile.is_some_and(|p| p.supports_register_primitive(&CreateType::Boolean {})),
                        root_220 && allowed && !first && !last,
                        "{xml}, root_220={root_220}"
                    );
                    assert_eq!(
                        profile
                            .is_some_and(|p| p.supports_direct_field_reference(MetadataKind::Enum)),
                        root_220
                            && mode == "Independent"
                            && matches!(
                                (period, main),
                                ("Second", false) | ("Day", _) | ("Month", true)
                            )
                            && !first
                            && !last,
                        "{xml}, root_220={root_220}"
                    );
                    assert_eq!(
                        profile.is_some_and(
                            |p| p.supports_direct_field_reference(MetadataKind::Document)
                        ),
                        root_220
                            && mode == "Independent"
                            && period == "Month"
                            && !main
                            && !first
                            && !last,
                        "{xml}, root_220={root_220}"
                    );
                    assert_eq!(
                        profile.is_some_and(|p| p.supports_direct_field_reference(
                            MetadataKind::ChartOfCharacteristicTypes
                        )),
                        root_220
                            && mode == "RecorderSubordinate"
                            && period == "RecorderPosition"
                            && !main
                            && !first
                            && !last,
                        "{xml}, root_220={root_220}"
                    );
                }
            }
        }
    }

    #[test]
    fn periodic_attribute_scalars_keep_named_and_direct_permissions_separate() {
        let xml = format!(
            r#"<InformationRegister xmlns="{MD}"><Properties>
                <WriteMode>Independent</WriteMode>
                <InformationRegisterPeriodicity>Second</InformationRegisterPeriodicity>
                <MainFilterOnPeriod>false</MainFilterOnPeriod>
                <EnableTotalsSliceFirst>false</EnableTotalsSliceFirst>
                <EnableTotalsSliceLast>false</EnableTotalsSliceLast>
            </Properties></InformationRegister>"#
        );
        let doc = roxmltree::Document::parse(&xml).unwrap();
        for root_220 in [false, true] {
            let profile = periodic_attribute_profile(doc.root_element(), root_220).unwrap();
            assert!(profile.has_named_types());
            let direct: &[MetadataKind] = if root_220 { &[MetadataKind::Enum] } else { &[] };
            assert_eq!(profile.direct_reference_kinds(), direct);
            assert_eq!(
                profile.same_family_reference_limit(MetadataKind::Enum),
                None
            );
            assert_eq!(
                profile.supports_register_primitive(&CreateType::Boolean {}),
                root_220
            );
            for fractions in [
                DateFractions::Date,
                DateFractions::Time,
                DateFractions::DateTime,
            ] {
                assert_eq!(
                    profile.supports_register_primitive(&CreateType::Date { fractions }),
                    root_220 && fractions == DateFractions::DateTime
                );
            }
        }
    }

    #[test]
    fn discovery_batch_rejects_invalid_targets_and_keeps_valid_ones() {
        let make = |name: &str, version: &str, borrowed: bool| {
            let kind = MetadataKind::Catalog;
            let marker = if borrowed {
                "<ObjectBelonging>Adopted</ObjectBelonging>"
            } else {
                ""
            };
            let input = format!(
                "<MetaDataObject xmlns=\"{MD}\" version=\"{version}\"><Catalog uuid=\"test\"><Properties><Name>{name}</Name>{marker}<Comment>{}</Comment></Properties></Catalog></MetaDataObject>",
                "x".repeat(10 * 1024),
            );
            TargetInput {
                member: (kind, name.to_owned()),
                id: ObjectId::from_parts(None, kind.as_str(), name),
                path: PathBuf::from(format!("Catalogs/{name}.xml")),
                input,
            }
        };
        let make_batch = || {
            vec![
                make("First", "2.20", false),
                make("Old", "2.22", false),
                make("Borrowed", "2.20", true),
                make("Last", "2.20", false),
            ]
        };
        let batch = make_batch();
        let expected: Vec<_> = batch
            .iter()
            .filter(|target| target.valid(DefinedTypeProfile::Attribute220))
            .map(|target| target.member.clone())
            .collect();
        assert_eq!(expected.len(), 2);
        assert_eq!(
            validate_batch(
                batch,
                DefinedTypeProfile::Attribute220,
                &TargetInput::checked
            )
            .into_iter()
            .map(|(member, ())| member)
            .collect::<BTreeSet<_>>(),
            expected.into_iter().collect::<BTreeSet<_>>()
        );
        let batch = make_batch();
        let expected: BTreeMap<_, _> = batch
            .iter()
            .filter(|target| target.valid(DefinedTypeProfile::Attribute220))
            .map(|target| {
                (
                    target.member.clone(),
                    (target.path.clone(), snapshot(&target.input)),
                )
            })
            .collect();
        let actual: BTreeMap<_, _> = validate_batch(
            batch,
            DefinedTypeProfile::Attribute220,
            &|target, profile| {
                target
                    .valid(profile)
                    .then(|| (target.path.clone(), snapshot(&target.input)))
            },
        )
        .into_iter()
        .collect();
        assert_eq!(actual, expected);
    }
}
