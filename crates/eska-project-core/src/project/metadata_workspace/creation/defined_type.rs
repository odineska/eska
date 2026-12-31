//! Named-type creation for supported own attribute profiles backed by verified type members.

mod accumulation;
mod characteristic;
mod information;

use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    path::PathBuf,
    sync::mpsc,
};

use roxmltree::Node;

use super::{ProjectSession, TargetSnapshot, WorkspaceError, reference_descriptor};
use crate::project::{
    ProjectType,
    metadata_create::{
        CORE, CreateRequest, CreateType, CreationCapabilities, CreationError, CreationKind,
        CreationReference, CreationTypeChoice, DateFractions, MD, MixedReferenceCombination,
        NumberQualifiers, ReferenceNumberCombination, ReferenceStringCombination,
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
    pub(super) fn definition_snapshot(&self) -> Option<String> {
        (!self.reference.characteristic_value()).then(|| self.snapshot.clone())
    }

    pub(super) fn single_target_snapshot(&self) -> Option<String> {
        if self.targets.len() == 1 && !self.reference.characteristic_value() {
            self.targets.values().next().map(|(_, hash)| hash.clone())
        } else {
            None
        }
    }

    pub(super) fn composite_target_snapshots(&self) -> BTreeMap<ObjectId, String> {
        let domain = self.reference.characteristic_value();
        let mut snapshots = if domain || self.targets.len() > 1 {
            self.targets
                .iter()
                .map(|(id, (_, hash))| (id.clone(), hash.clone()))
                .collect()
        } else {
            BTreeMap::new()
        };
        if domain {
            snapshots.insert(self.reference.object.clone(), self.snapshot.clone());
        }
        snapshots
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum DefinedTypeProfile {
    Attribute220,
    AccumulationResource220,
    AccumulationDimension220,
    AccumulationAttribute220,
    AccumulationPriorDateAttribute220,
    RegisterResource220,
    DirectRegisterResource220(bool), // exact own larger EnumRef group
    RecorderResource220(RecorderPeriod, bool, bool), // direct primitives, verified own references
    RecorderDimension220(RecorderPeriod, bool, bool), // direct references, native composite
    DirectRecorderDimension220,
    DirectRecorderMonthDimension220,
    DirectRecorderSecondDimension220,
    RegisterAttribute220,
    DirectRegisterAttribute220,
    RegisterDimension220,
    DirectRegisterDimension220(bool), // native large direct DocumentRef in exact own main profile
    DayIndependentDimension220(bool),
    DayIndependentReferenceDimension220(bool), // own exact main filter
    CalendarIndependentReferenceDimension220(CalendarDimension220),
    MonthIndependentDimension220(bool),
    DirectIndependentPeriodicDimension220,
    MonthIndependentResource220(bool),
    DirectIndependentPeriodicResource220,
    IndependentPeriodicReferenceResource220(IndependentResourceReferences220),
    DayIndependentResource220(bool, bool),
    SecondIndependentDimension220(bool, bool, bool), // period filter, direct Catalog, own Document
    SecondIndependentResource220(bool),
    SecondRecorderResource220(bool, bool), // direct primitives, own DocumentRef
    PeriodicAttribute220(PeriodicAttributeTypes),
    AttributeCatalogReference222,
    IndependentRegisterReference222,
    IndependentRegisterDirectField222(CreationKind),
    IndependentRegisterResource222(bool), // true: own profile with all three flags Off
    DayRecorderResource222,
    RegisterDirect222(DirectRegisterTypes222),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CalendarDimension220 {
    Month,
    Quarter(bool),
    Year,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum IndependentResourceReferences220 {
    Day(bool),
    Second(bool),
    MonthAccount,
    QuarterAccount,
    MonthDate,
    YearDate,
}

// Primitive capabilities are role-specific; only the native Day resource
// retains the independently verified legacy named reference pair.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum DirectRegisterTypes222 {
    ReferenceOnly,
    ScalarDimension {
        chart_of_accounts: bool,
    },
    ScalarAttribute {
        characteristic_types: bool,
    },
    Resource {
        default_string_length: u32,
        legacy_day_named: bool,
        chart_of_accounts: bool,
        mixed_catalog_number: bool,
    },
}

// Exact constrains the declared maximum length. Values remain variable-length.
#[derive(Clone, Copy, PartialEq, Eq)]
enum VariableString {
    Unsupported,
    Standard,
    Exact(u32),
}

// Permissions belong to the Attribute profile. A matching resource or dimension
// profile does not qualify a register for any of these choices.
#[derive(Clone, Copy, PartialEq, Eq)]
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
            Self::AccumulationPriorDateAttribute220
            | Self::RecorderDimension220(
                RecorderPeriod::Nonperiodical
                | RecorderPeriod::RecorderPosition
                | RecorderPeriod::Day,
                true,
                true,
            )
            | Self::DirectRecorderMonthDimension220
            | Self::IndependentPeriodicReferenceResource220(
                IndependentResourceReferences220::Day(false)
                | IndependentResourceReferences220::MonthAccount
                | IndependentResourceReferences220::MonthDate
                | IndependentResourceReferences220::YearDate,
            ) => &[DateFractions::Date],
            Self::DirectRecorderSecondDimension220
            | Self::SecondIndependentDimension220(true, true, true) => &[DateFractions::DateTime],
            Self::SecondIndependentDimension220(false, true, true)
            | Self::IndependentPeriodicReferenceResource220(
                IndependentResourceReferences220::Day(true)
                | IndependentResourceReferences220::Second(_),
            ) => &[DateFractions::Date, DateFractions::DateTime],
            Self::IndependentRegisterDirectField222(_)
            | Self::RegisterDirect222(
                DirectRegisterTypes222::ScalarDimension { .. }
                | DirectRegisterTypes222::ScalarAttribute { .. }
                | DirectRegisterTypes222::Resource { .. },
            ) => &[
                DateFractions::Date,
                DateFractions::DateTime,
                DateFractions::Time,
            ],
            Self::PeriodicAttribute220(types) => types.dates,
            _ => &[],
        }
    }

    const fn number_choices(self) -> &'static [NumberQualifiers] {
        match self {
            Self::AccumulationResource220 | Self::AccumulationPriorDateAttribute220 => {
                const { &[number(15, 2, false)] }
            }
            Self::RecorderDimension220(RecorderPeriod::Nonperiodical, true, true) => {
                const {
                    &[
                        number(10, 0, true),
                        number(3, 0, false),
                        number(5, 2, true),
                        number(17, 2, true),
                        number(3, 2, true),
                        number(10, 0, false),
                        number(6, 0, true),
                    ]
                }
            }
            Self::RecorderDimension220(RecorderPeriod::RecorderPosition, true, true) => {
                const {
                    &[
                        number(10, 0, false),
                        number(10, 0, true),
                        number(15, 2, false),
                        number(5, 0, true),
                        number(1, 0, true),
                        number(1, 0, false),
                        number(5, 0, false),
                    ]
                }
            }
            Self::DirectRecorderSecondDimension220 => const { &[number(10, 0, false)] },
            Self::PeriodicAttribute220(types) => types.numbers,
            _ => &[],
        }
    }

    // Native direct scalars are verified for these own nonperiodical field profiles.
    pub(super) const fn has_full_primitive_set(self) -> bool {
        matches!(
            self,
            Self::RegisterResource220
                | Self::DirectRegisterResource220(_)
                | Self::IndependentRegisterResource222(_)
                | Self::DirectRegisterDimension220(_)
                | Self::DirectRegisterAttribute220
        )
    }

    const fn direct_recorder_resource(self) -> bool {
        matches!(
            self,
            Self::RecorderResource220(_, true, _) | Self::SecondRecorderResource220(true, _)
        )
    }

    // These resources share Boolean, Number, variable String and Catalog/Enum targets.
    // Dates remain specific to recorder resources.
    const fn direct_periodic_resource(self) -> bool {
        self.direct_recorder_resource()
            || matches!(
                self,
                Self::MonthIndependentResource220(true)
                    | Self::DayIndependentResource220(false, true)
                    | Self::SecondIndependentResource220(true)
                    | Self::DirectIndependentPeriodicResource220
                    | Self::IndependentPeriodicReferenceResource220(_)
            )
    }

    // Discovery and plan validation use the same owner and root version checks.
    pub(super) fn supports_register_primitive(self, value: &CreateType) -> bool {
        if value.special_core_name().is_some() {
            return self.supports_special_primitive(value);
        }
        if let CreateType::Date { fractions } = value
            && !self.date_choices().is_empty()
        {
            return self.date_choices().contains(fractions);
        }
        if matches!(value, CreateType::Number { .. }) && !self.number_choices().is_empty() {
            return self
                .number_choices()
                .iter()
                .any(|&q| CreateType::from(q) == *value);
        }
        // Native 2.22 string boundaries are specific to the field kind.
        // Date fractions are checked above; both numeric signs and the
        // bounded precision/scale relation are independently native-verified.
        if matches!(
            self,
            Self::IndependentRegisterDirectField222(_)
                | Self::RegisterDirect222(
                    DirectRegisterTypes222::ScalarDimension { .. }
                        | DirectRegisterTypes222::ScalarAttribute { .. }
                        | DirectRegisterTypes222::Resource { .. }
                )
        ) {
            return match value {
                CreateType::Boolean {} => true,
                CreateType::Number {
                    digits,
                    fraction_digits,
                    ..
                } => self.direct_222_number_range().is_some_and(|(min, max)| {
                    (min..=max).contains(digits) && fraction_digits <= digits
                }),
                CreateType::String { fixed, length } => self
                    .direct_222_string_range(*fixed)
                    .is_some_and(|(min, max)| (min..=max).contains(length)),
                _ => false,
            };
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
                _ => false,
            };
        }
        let full = self.has_full_primitive_set();
        let resource = self.direct_periodic_resource();
        match value {
            CreateType::Boolean {} => {
                full || resource
                    || matches!(
                        self,
                        Self::AccumulationPriorDateAttribute220
                            | Self::RecorderDimension220(
                                RecorderPeriod::Nonperiodical | RecorderPeriod::RecorderPosition,
                                true,
                                true
                            )
                            | Self::DirectRecorderMonthDimension220
                            | Self::DirectRecorderSecondDimension220
                            | Self::DayIndependentReferenceDimension220(true)
                            | Self::CalendarIndependentReferenceDimension220(
                                CalendarDimension220::Quarter(false)
                            )
                    )
            }
            CreateType::Number { .. } => full || resource,
            CreateType::String { fixed, length } => {
                full || (!*fixed
                    && (resource
                        || self
                            .recorder_dimension_string_max()
                            .is_some_and(|max| (1..=max).contains(length))))
            }
            CreateType::Date { .. } => full || self.direct_recorder_resource(),
            _ => false,
        }
    }

    const fn recorder_dimension_string_max(self) -> Option<u32> {
        match self {
            Self::RecorderDimension220(RecorderPeriod::Nonperiodical, true, true) => Some(50),
            Self::RecorderDimension220(RecorderPeriod::RecorderPosition, true, true) => Some(100),
            _ => None,
        }
    }

    fn configure_register_reference_choices(self, capabilities: &mut CreationCapabilities) {
        capabilities.reference_number_combination = self.reference_number_combination();
        if matches!(
            self,
            Self::IndependentRegisterDirectField222(_)
                | Self::SecondIndependentDimension220(_, true, true)
        ) {
            self.configure_special_primitives(capabilities);
        }
        if matches!(
            self,
            Self::IndependentRegisterDirectField222(_)
                | Self::RecorderDimension220(
                    RecorderPeriod::Nonperiodical
                        | RecorderPeriod::RecorderPosition
                        | RecorderPeriod::Day,
                    true,
                    true
                )
                | Self::DirectRecorderMonthDimension220
                | Self::IndependentPeriodicReferenceResource220(_)
                | Self::SecondIndependentDimension220(_, true, true)
                | Self::DayIndependentReferenceDimension220(_)
                | Self::CalendarIndependentReferenceDimension220(_)
                | Self::RecorderResource220(
                    RecorderPeriod::Nonperiodical | RecorderPeriod::RecorderPosition,
                    true,
                    true
                )
        ) {
            self.configure_reference_combinations(capabilities);
        }
    }

    fn configure_register_string_qualifiers(self, capabilities: &mut CreationCapabilities) {
        let required_string = match self {
            Self::PeriodicAttribute220(PeriodicAttributeTypes {
                variable_string: VariableString::Exact(required),
                ..
            }) => Some(required),
            _ => None,
        };
        if let Some(required) = required_string {
            capabilities.limits.string_length_min = required;
            capabilities.limits.string_length_max = required;
            for choice in &mut capabilities.primitive_types {
                if let CreateType::String { length, .. } = &mut choice.default {
                    *length = required;
                }
            }
        }
        if let Some((min, max)) = self
            .direct_222_string_range(false)
            .or_else(|| self.recorder_dimension_string_max().map(|max| (1, max)))
        {
            capabilities.limits.string_length_min = min;
            capabilities.limits.string_length_max = max;
            let default_length = match self {
                Self::IndependentRegisterDirectField222(CreationKind::Dimension)
                | Self::RegisterDirect222(DirectRegisterTypes222::ScalarDimension { .. })
                | Self::RecorderDimension220(
                    RecorderPeriod::Nonperiodical | RecorderPeriod::RecorderPosition,
                    true,
                    true,
                ) => Some(50),
                Self::RegisterDirect222(DirectRegisterTypes222::Resource {
                    default_string_length: length,
                    ..
                }) => Some(length),
                _ => None,
            };
            if let Some(default_length) = default_length {
                for choice in &mut capabilities.primitive_types {
                    if let CreateType::String { length, .. } = &mut choice.default {
                        *length = default_length;
                    }
                }
            }
        }
        if let Some((min, max)) = self.direct_222_string_range(true) {
            capabilities.limits.string_fixed_length_min = min;
            capabilities.limits.string_fixed_length_max = max;
        }
    }

    pub(super) fn configure_register_qualifiers(self, capabilities: &mut CreationCapabilities) {
        self.configure_register_reference_choices(capabilities);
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
        if let Some((min, max)) = self.direct_222_number_range() {
            capabilities.limits.number_digits_min = min;
            capabilities.limits.number_digits_max = max;
            for choice in &mut capabilities.primitive_types {
                if matches!(choice.default, CreateType::Number { .. }) {
                    // Preserve the previous verified default, but do not emit
                    // an indivisible numberQualifiers list for a ranged profile.
                    choice.default = number(10, 0, true).into();
                }
            }
        }
        self.configure_register_string_qualifiers(capabilities);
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

    const fn direct_222_number_range(self) -> Option<(u8, u8)> {
        match self {
            Self::IndependentRegisterDirectField222(
                CreationKind::Dimension | CreationKind::Attribute,
            )
            | Self::RegisterDirect222(
                DirectRegisterTypes222::ScalarDimension { .. }
                | DirectRegisterTypes222::ScalarAttribute { .. }
                | DirectRegisterTypes222::Resource { .. },
            ) => Some((1, 38)),
            _ => None,
        }
    }

    const fn direct_222_string_range(self, fixed: bool) -> Option<(u32, u32)> {
        match (self, fixed) {
            (
                Self::IndependentRegisterDirectField222(CreationKind::Dimension)
                | Self::RegisterDirect222(DirectRegisterTypes222::ScalarDimension { .. }),
                false,
            ) => Some((DIRECT_DIMENSION_STRING_MIN, DIRECT_DIMENSION_STRING_MAX)),
            (
                Self::IndependentRegisterDirectField222(CreationKind::Attribute)
                | Self::RegisterDirect222(
                    DirectRegisterTypes222::ScalarAttribute { .. }
                    | DirectRegisterTypes222::Resource { .. },
                ),
                false,
            ) => Some((0, 1024)),
            (
                Self::IndependentRegisterDirectField222(
                    CreationKind::Dimension | CreationKind::Attribute,
                )
                | Self::RegisterDirect222(
                    DirectRegisterTypes222::ScalarDimension { .. }
                    | DirectRegisterTypes222::ScalarAttribute { .. }
                    | DirectRegisterTypes222::Resource { .. },
                ),
                true,
            ) => Some((1, 100)),
            _ => None,
        }
    }

    pub(super) const fn supports_fixed_register_string(self) -> bool {
        self.direct_222_string_range(true).is_some()
    }

    // The direct Day recorder resource keeps the exact existing named-pair profile.
    const fn named_profile(self) -> Self {
        match self {
            Self::RegisterDirect222(DirectRegisterTypes222::Resource {
                legacy_day_named: true,
                ..
            }) => Self::DayRecorderResource222,
            Self::IndependentPeriodicReferenceResource220(
                IndependentResourceReferences220::Day(true),
            ) => Self::DayIndependentResource220(false, true),
            Self::IndependentPeriodicReferenceResource220(
                IndependentResourceReferences220::Second(false),
            ) => Self::SecondIndependentResource220(true),
            Self::IndependentPeriodicReferenceResource220(
                IndependentResourceReferences220::MonthAccount,
            ) => Self::MonthIndependentResource220(true),
            Self::IndependentPeriodicReferenceResource220(_) => {
                Self::DirectIndependentPeriodicResource220
            }
            Self::DayIndependentReferenceDimension220(_) => Self::DayIndependentDimension220(true),
            Self::CalendarIndependentReferenceDimension220(CalendarDimension220::Month) => {
                Self::MonthIndependentDimension220(true)
            }
            Self::CalendarIndependentReferenceDimension220(_) => {
                Self::DirectIndependentPeriodicDimension220
            }
            _ => self,
        }
    }

    const fn has_named_types(self) -> bool {
        !matches!(
            self.named_profile(),
            Self::AccumulationResource220
                | Self::AccumulationDimension220
                | Self::AccumulationAttribute220
                | Self::AccumulationPriorDateAttribute220
                | Self::DirectRecorderDimension220
                | Self::DirectRecorderMonthDimension220
                | Self::DirectRecorderSecondDimension220
                | Self::PeriodicAttribute220(PeriodicAttributeTypes {
                    named_catalog_pair: false,
                    ..
                })
                | Self::DirectIndependentPeriodicResource220
                | Self::DirectIndependentPeriodicDimension220
                | Self::RegisterDirect222(_)
        )
    }

    const fn independent_dimension_reference_limit(self, kind: MetadataKind) -> Option<usize> {
        match (self, kind) {
            (Self::DayIndependentReferenceDimension220(false), MetadataKind::Document) => Some(3),
            (
                Self::CalendarIndependentReferenceDimension220(CalendarDimension220::Quarter(true)),
                MetadataKind::Document,
            ) => Some(6),
            (
                Self::CalendarIndependentReferenceDimension220(CalendarDimension220::Month)
                | Self::DayIndependentReferenceDimension220(true)
                | Self::SecondIndependentDimension220(true, true, true),
                MetadataKind::Catalog,
            ) => Some(2),
            (Self::SecondIndependentDimension220(false, true, true), MetadataKind::Document) => {
                Some(5)
            }
            _ => None,
        }
    }

    const fn same_family_reference_limit(self, kind: MetadataKind) -> Option<usize> {
        if let Self::IndependentPeriodicReferenceResource220(profile) = self {
            return match (profile, kind) {
                (IndependentResourceReferences220::Day(false), MetadataKind::Document) => Some(5),
                (IndependentResourceReferences220::Second(_), MetadataKind::Document) => Some(3),
                (IndependentResourceReferences220::Second(false), MetadataKind::Enum) => Some(2),
                _ => None,
            };
        }
        if matches!(self, Self::DirectRegisterResource220(true))
            && matches!(kind, MetadataKind::Enum)
        {
            return Some(21);
        }
        if matches!(
            self,
            Self::RecorderDimension220(RecorderPeriod::Nonperiodical, true, true)
        ) {
            return match kind {
                MetadataKind::Catalog => Some(4),
                MetadataKind::Document => Some(32),
                _ => None,
            };
        }
        if matches!(
            self,
            Self::RecorderDimension220(RecorderPeriod::RecorderPosition, true, true)
        ) {
            return match kind {
                MetadataKind::Catalog | MetadataKind::Enum => Some(2),
                MetadataKind::Document => Some(11),
                _ => None,
            };
        }
        if matches!(
            self,
            Self::RecorderDimension220(RecorderPeriod::Day, true, true)
        ) {
            return match kind {
                MetadataKind::Catalog | MetadataKind::Document => Some(3),
                _ => None,
            };
        }
        if matches!(
            self,
            Self::RecorderResource220(RecorderPeriod::RecorderPosition, true, true)
        ) && matches!(kind, MetadataKind::Document)
        {
            return Some(35);
        }
        if matches!(self, Self::DirectRecorderMonthDimension220)
            && matches!(kind, MetadataKind::Catalog | MetadataKind::Document)
        {
            return Some(2);
        }
        if let Some(limit) = self.independent_dimension_reference_limit(kind) {
            return Some(limit);
        }
        if matches!(self, Self::DirectRegisterDimension220(true)) {
            return match kind {
                MetadataKind::Catalog => Some(6),
                MetadataKind::Document => Some(143),
                MetadataKind::Enum => Some(4),
                _ => None,
            };
        }
        if matches!(
            self,
            Self::IndependentRegisterDirectField222(_) | Self::IndependentRegisterResource222(true)
        ) && matches!(
            kind,
            MetadataKind::Catalog | MetadataKind::Document | MetadataKind::Enum
        ) {
            return Some(4);
        }
        if matches!(
            self,
            Self::DirectRegisterDimension220(_)
                | Self::DirectRegisterResource220(_)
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

    const fn mixed_reference_limits(self) -> &'static [([MetadataKind; 2], usize)] {
        use MetadataKind::{Catalog, ChartOfAccounts, Document, Enum};
        match self {
            Self::DirectRegisterDimension220(true)
            | Self::DirectRegisterResource220(true)
            | Self::IndependentRegisterDirectField222(_)
            | Self::IndependentRegisterResource222(true) => &[([Catalog, Document], 5)],
            Self::RecorderResource220(RecorderPeriod::Nonperiodical, true, true) => {
                &[([Catalog, Enum], 3)]
            }
            Self::RecorderResource220(RecorderPeriod::RecorderPosition, true, true) => {
                &[([Catalog, Enum], 3), ([Catalog, ChartOfAccounts], 2)]
            }
            Self::RecorderDimension220(RecorderPeriod::RecorderPosition, true, true) => {
                &[([Catalog, ChartOfAccounts], 2)]
            }
            _ => &[],
        }
    }

    const fn reference_string_combination(self) -> Option<ReferenceStringCombination> {
        let (max_length, default_length) = match self {
            Self::IndependentRegisterDirectField222(CreationKind::Dimension) => (255, 50),
            Self::IndependentRegisterDirectField222(CreationKind::Attribute)
            | Self::IndependentRegisterResource222(true) => (1024, 100),
            _ => return None,
        };
        Some(ReferenceStringCombination {
            kinds: [MetadataKind::Catalog, MetadataKind::Enum],
            min_length: 1,
            max_length,
            default_length,
        })
    }

    const fn reference_number_combination(self) -> Option<ReferenceNumberCombination> {
        match self {
            Self::RecorderResource220(RecorderPeriod::RecorderPosition, true, true)
            | Self::RegisterDirect222(DirectRegisterTypes222::Resource {
                mixed_catalog_number: true,
                ..
            }) => Some(ReferenceNumberCombination {
                kinds: [MetadataKind::Catalog],
                min_digits: 1,
                max_digits: 38,
                allowed_signs: [false, true],
                default: NumberQualifiers {
                    digits: 15,
                    fraction_digits: 5,
                    non_negative: false,
                },
            }),
            _ => None,
        }
    }

    fn supports_reference_combination(
        self,
        mut kinds: impl Iterator<Item = Option<MetadataKind>>,
        count: usize,
    ) -> bool {
        let Some(Some(first)) = kinds.next() else {
            return false;
        };
        if count == 1 {
            return true;
        }
        // Track at most two distinct families in one pass. Both homogeneous
        // and mixed checks are bounded by the same native profile limits.
        let mut second = None;
        for kind in kinds {
            let Some(kind) = kind else {
                return false;
            };
            if kind != first {
                match second {
                    None => second = Some(kind),
                    Some(other) if other == kind => (),
                    Some(_) => return false,
                }
            }
        }
        second.map_or_else(
            || {
                self.same_family_reference_limit(first)
                    .is_some_and(|limit| count <= limit)
            },
            |second| {
                self.mixed_reference_limits()
                    .iter()
                    .any(|(families, limit)| {
                        count <= *limit
                            && (families == &[first, second] || families == &[second, first])
                    })
            },
        )
    }

    const fn supports_special_primitive(self, value: &CreateType) -> bool {
        match value {
            CreateType::Uuid {} => matches!(
                self,
                Self::Attribute220
                    | Self::DirectRegisterDimension220(_)
                    | Self::DirectRegisterResource220(_)
                    | Self::DirectRegisterAttribute220
                    | Self::IndependentRegisterDirectField222(
                        CreationKind::Dimension | CreationKind::Attribute
                    )
                    | Self::IndependentRegisterResource222(true)
                    | Self::SecondIndependentDimension220(_, true, true)
            ),
            CreateType::ValueStorage {} => matches!(
                self,
                Self::Attribute220
                    | Self::DirectRegisterResource220(_)
                    | Self::DirectRegisterAttribute220
                    | Self::IndependentRegisterDirectField222(CreationKind::Attribute)
                    | Self::IndependentRegisterResource222(true)
            ),
            _ => false,
        }
    }

    fn configure_special_primitives(self, capabilities: &mut CreationCapabilities) {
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

    fn configure_reference_combinations(self, capabilities: &mut CreationCapabilities) {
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
        capabilities.reference_string_combination = self.reference_string_combination();
        capabilities.reference_number_combination = self.reference_number_combination();
        capabilities
            .mixed_reference_combinations
            .extend(
                self.mixed_reference_limits()
                    .iter()
                    .map(|&(kinds, max_members)| MixedReferenceCombination {
                        kinds,
                        min_members: 2,
                        max_members,
                    }),
            );
    }

    pub(super) fn configure_direct_primitives(self, capabilities: &mut CreationCapabilities) {
        self.configure_special_primitives(capabilities);
        capabilities.limits.number_digits_min = 1;
        self.configure_reference_combinations(capabilities);
        if matches!(self, Self::DirectRegisterDimension220(_)) {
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
            | Self::DirectRegisterResource220(_)
            | Self::DirectRegisterDimension220(_)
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
            Self::RecorderDimension220(RecorderPeriod::Nonperiodical, true, true)
            | Self::DirectRecorderSecondDimension220
            | Self::CalendarIndependentReferenceDimension220(CalendarDimension220::Quarter(true)) => {
                &[MetadataKind::Catalog, MetadataKind::Document]
            }
            Self::RecorderDimension220(RecorderPeriod::RecorderPosition, true, true)
            | Self::RecorderResource220(RecorderPeriod::RecorderPosition, true, true)
            | Self::DirectRecorderMonthDimension220 => &[
                MetadataKind::Catalog,
                MetadataKind::Document,
                MetadataKind::Enum,
                MetadataKind::ChartOfAccounts,
            ],
            Self::RecorderDimension220(RecorderPeriod::Day, true, true)
            | Self::DayIndependentReferenceDimension220(_)
            | Self::SecondIndependentDimension220(_, true, true)
            | Self::RecorderResource220(RecorderPeriod::Nonperiodical, true, true)
            | Self::SecondRecorderResource220(true, true)
            | Self::IndependentPeriodicReferenceResource220(
                IndependentResourceReferences220::Day(_)
                | IndependentResourceReferences220::Second(_),
            ) => &[
                MetadataKind::Catalog,
                MetadataKind::Document,
                MetadataKind::Enum,
            ],
            Self::CalendarIndependentReferenceDimension220(
                CalendarDimension220::Quarter(false) | CalendarDimension220::Year,
            ) => &[MetadataKind::Catalog, MetadataKind::Enum],
            Self::RecorderDimension220(_, true, _)
            | Self::DirectRecorderDimension220
            | Self::DayIndependentDimension220(true)
            | Self::MonthIndependentDimension220(true)
            | Self::SecondIndependentDimension220(_, true, _)
            | Self::DirectIndependentPeriodicDimension220 => &[MetadataKind::Catalog],

            Self::CalendarIndependentReferenceDimension220(CalendarDimension220::Month)
            | Self::IndependentPeriodicReferenceResource220(
                IndependentResourceReferences220::MonthAccount
                | IndependentResourceReferences220::QuarterAccount,
            ) => &[
                MetadataKind::Catalog,
                MetadataKind::Enum,
                MetadataKind::ChartOfAccounts,
            ],
            _ if self.direct_periodic_resource() => &[MetadataKind::Catalog, MetadataKind::Enum],
            Self::IndependentRegisterDirectField222(_)
            | Self::IndependentRegisterResource222(true) => &[
                MetadataKind::Catalog,
                MetadataKind::Document,
                MetadataKind::Enum,
                MetadataKind::ChartOfAccounts,
                MetadataKind::ChartOfCharacteristicTypes,
            ],
            Self::RegisterDirect222(
                DirectRegisterTypes222::ScalarDimension {
                    chart_of_accounts: true,
                }
                | DirectRegisterTypes222::Resource {
                    chart_of_accounts: true,
                    ..
                },
            ) => &[
                MetadataKind::Catalog,
                MetadataKind::Document,
                MetadataKind::Enum,
                MetadataKind::ChartOfAccounts,
            ],
            Self::RegisterDirect222(DirectRegisterTypes222::ScalarAttribute {
                characteristic_types: true,
            }) => &[
                MetadataKind::Catalog,
                MetadataKind::Document,
                MetadataKind::Enum,
                MetadataKind::ChartOfCharacteristicTypes,
            ],
            Self::RegisterDirect222(_) => &[
                MetadataKind::Catalog,
                MetadataKind::Document,
                MetadataKind::Enum,
            ],
            Self::IndependentRegisterResource222(false) => {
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
                | Self::AccumulationPriorDateAttribute220
        )
    }

    const fn xml_version(self) -> &'static str {
        match self {
            Self::Attribute220
            | Self::AccumulationResource220
            | Self::AccumulationDimension220
            | Self::AccumulationAttribute220
            | Self::AccumulationPriorDateAttribute220
            | Self::RegisterResource220
            | Self::DirectRegisterResource220(_)
            | Self::RecorderResource220(..)
            | Self::RecorderDimension220(..)
            | Self::DirectRecorderDimension220
            | Self::DirectRecorderMonthDimension220
            | Self::DirectRecorderSecondDimension220
            | Self::RegisterDimension220
            | Self::DirectRegisterDimension220(_)
            | Self::DayIndependentDimension220(_)
            | Self::DayIndependentReferenceDimension220(_)
            | Self::CalendarIndependentReferenceDimension220(_)
            | Self::MonthIndependentDimension220(_)
            | Self::DirectIndependentPeriodicDimension220
            | Self::MonthIndependentResource220(_)
            | Self::DirectIndependentPeriodicResource220
            | Self::IndependentPeriodicReferenceResource220(_)
            | Self::DayIndependentResource220(..)
            | Self::SecondIndependentDimension220(..)
            | Self::SecondIndependentResource220(_)
            | Self::SecondRecorderResource220(..)
            | Self::PeriodicAttribute220(_)
            | Self::DirectRegisterAttribute220
            | Self::RegisterAttribute220 => "2.20",
            Self::AttributeCatalogReference222
            | Self::IndependentRegisterReference222
            | Self::IndependentRegisterDirectField222(_)
            | Self::IndependentRegisterResource222(_)
            | Self::DayRecorderResource222
            | Self::RegisterDirect222(_) => "2.22",
        }
    }
}

/// Use the root ownership evidence from the same full descriptor revision
/// as the declarations, including direct markers outside Properties.
fn own_configuration(configuration: &metadata_parser::ParsedDescriptor) -> bool {
    configuration.configuration_is_own == Some(true)
}

pub(super) fn register_profiles(
    configuration: &metadata_parser::ParsedDescriptor,
    root: Node<'_, '_>,
    kinds: &[CreationKind],
) -> Vec<(CreationKind, Option<DefinedTypeProfile>)> {
    let own = own_configuration(configuration);
    let version = root.attribute("version");
    let owner = one(root, MD, "InformationRegister").and_then(information::RegisterOwner::parse);
    let profile = |kind| {
        let version = version?;
        owner.as_ref()?.profile(version, kind, |require_own| {
            configuration.version.as_deref() == Some(version) && (!require_own || own)
        })
    };
    kinds.iter().map(|&kind| (kind, profile(kind))).collect()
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

    fn matches_root(&self, version: &str, require_own_configuration: bool) -> bool {
        self.inspect_root(version, |root, _| {
            !require_own_configuration
                || one(root, MD, "Configuration")
                    .filter(|config| !has_borrowed_identity(*config))
                    .and_then(|config| one(config, MD, "Properties"))
                    .is_some_and(|properties| !has_borrowed_identity(properties))
        }) == Some(true)
    }

    fn inspect_root<T>(
        &self,
        version: &str,
        inspect: impl FnOnce(Node<'_, '_>, &str) -> T,
    ) -> Option<T> {
        let input = self.source.read_xml(self.source.descriptor()).ok()??;
        let doc = metadata_parser::parse_xml(&input, metadata_parser::MAX_DESCRIPTOR_NODES).ok()?;
        let root = doc.root_element();
        (root.has_tag_name((MD, "MetaDataObject")) && root.attribute("version") == Some(version))
            .then(|| inspect(root, &input))
    }

    // The existing CLI choices only require the root version. The narrower
    // Tools route also checks ownership of the root that supplied the declarations.
    pub(super) fn configure_attribute_profile(
        &self,
        capabilities: &mut CreationCapabilities,
        qualified: bool,
    ) -> Option<TargetSnapshot> {
        self.inspect_root("2.20", |root, input| {
            DefinedTypeProfile::Attribute220.configure_special_primitives(capabilities);
            if !qualified {
                return None;
            }
            let config = one(root, MD, "Configuration")?;
            let properties = one(config, MD, "Properties")?;
            if has_borrowed_identity(config) || has_borrowed_identity(properties) {
                return None;
            }
            let path = self.source.descriptor();
            let expected = snapshot_digest(self.fingerprints.get(path)?);
            (snapshot(input) == expected).then(|| (path.to_owned(), expected))
        })?
    }

    pub(super) fn defined_type_profile(
        &self,
        owner: &ObjectId,
        input: &str,
        kind: CreationKind,
    ) -> Option<DefinedTypeProfile> {
        self.creation_profiles(owner, input, kind)
            .map(|(profile, _)| profile)
    }

    // Resolve both choices from the same parsed owner. Direct ownership markers
    // narrow Tools writes without changing the named-type selection.
    pub(super) fn creation_profiles(
        &self,
        owner: &ObjectId,
        input: &str,
        kind: CreationKind,
    ) -> Option<(DefinedTypeProfile, bool)> {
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
                Some((accumulation::profile(item, &descriptor.name, kind)?, false))
            }
            (version, MetadataKind::InformationRegister, None) => {
                let profile =
                    information::RegisterOwner::parse(item)?.profile(version, kind, |own| {
                        // New exact XML 2.20 resource/dimension combinations
                        // were verified in a main configuration; legacy
                        // root-only profiles retain their previous behavior.
                        (!own
                            || version != "2.20"
                            || !matches!(kind, CreationKind::Resource | CreationKind::Dimension)
                            || self.project().configuration().project_type()
                                == ProjectType::Configuration)
                            && self.matches_root(version, own)
                    })?;
                Some((profile, false))
            }
            (version, MetadataKind::Catalog | MetadataKind::Document, column) => {
                let profile = match version {
                    "2.20" => DefinedTypeProfile::Attribute220,
                    "2.22" => DefinedTypeProfile::AttributeCatalogReference222,
                    _ => return None,
                };
                if has_borrowed_identity(one(item, MD, "Properties")?) {
                    return None;
                }
                let own_section = match column {
                    Some(name) => !has_borrowed_identity(declared_tabular_section(item, name)?),
                    None => true,
                };
                Some((profile, own_section && !has_borrowed_identity(item)))
            }
            _ => None,
        }
    }

    pub(super) fn selected_definition(
        &self,
        request: &CreateRequest,
        input: &str,
    ) -> Result<Option<DefinedChoice>, CreationError> {
        if request
            .types
            .iter()
            .any(|value| matches!(value, CreateType::CharacteristicValue { .. }))
        {
            if let [CreateType::CharacteristicValue { object }] = request.types.as_slice()
                && matches!(
                    request.kind,
                    CreationKind::Resource | CreationKind::Dimension
                )
                && let Some(profile) =
                    self.defined_type_profile(&request.owner, input, request.kind)
            {
                return self.characteristic_choice(object, profile).map(Some).ok_or(
                    CreationError::Invalid {
                        field: "types",
                        reason: "unknown_reference",
                    },
                );
            }
            return Err(CreationError::Invalid {
                field: "types",
                reason: "unsupported_type",
            });
        }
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
                                || self.matches_root("2.20", false))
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

    fn supports_reference_string(
        &self,
        request: &CreateRequest,
        profile: DefinedTypeProfile,
    ) -> bool {
        let Some(combination) = profile.reference_string_combination() else {
            return false;
        };
        let ([
            CreateType::Reference { object },
            CreateType::String {
                length,
                fixed: false,
            },
        ]
        | [
            CreateType::String {
                length,
                fixed: false,
            },
            CreateType::Reference { object },
        ]) = request.types.as_slice()
        else {
            return false;
        };
        (combination.min_length..=combination.max_length).contains(length)
            && self
                .objects
                .get(object)
                .is_some_and(|item| item.parent.is_none() && combination.kinds.contains(&item.kind))
    }

    fn supports_reference_number(
        &self,
        request: &CreateRequest,
        profile: DefinedTypeProfile,
    ) -> bool {
        let Some(combination) = profile.reference_number_combination() else {
            return false;
        };
        let ([
            CreateType::Reference { object },
            CreateType::Number {
                digits,
                fraction_digits,
                non_negative,
            },
        ]
        | [
            CreateType::Number {
                digits,
                fraction_digits,
                non_negative,
            },
            CreateType::Reference { object },
        ]) = request.types.as_slice()
        else {
            return false;
        };
        (combination.min_digits..=combination.max_digits).contains(digits)
            && fraction_digits <= digits
            && combination.allowed_signs.contains(non_negative)
            && self
                .objects
                .get(object)
                .is_some_and(|item| item.parent.is_none() && combination.kinds.contains(&item.kind))
    }

    fn validate_direct_register_creation(
        &self,
        request: &CreateRequest,
        input: &str,
    ) -> Result<(), CreationError> {
        let profile = self.defined_type_profile(&request.owner, input, request.kind);
        let direct_reference = profile.is_some_and(|profile| {
            let kinds = request.types.iter().map(|value| {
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
            profile.supports_reference_combination(kinds, request.types.len())
        });
        let direct_primitive = matches!(
            request.types.as_slice(),
            [value] if profile.is_some_and(|profile| profile.supports_register_primitive(value))
        );
        if !direct_reference
            && !direct_primitive
            && !profile.is_some_and(|profile| {
                self.supports_reference_string(request, profile)
                    || self.supports_reference_number(request, profile)
            })
        {
            let reason = match (profile, request.types.as_slice()) {
                (Some(profile), [CreateType::Number { .. }])
                    if !profile.number_choices().is_empty()
                        || profile.direct_222_number_range().is_some() =>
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
                (Some(profile), [CreateType::String { .. }])
                    if profile.direct_222_string_range(false).is_some()
                        || profile.recorder_dimension_string_max().is_some() =>
                {
                    "string_length"
                }
                (Some(DefinedTypeProfile::AccumulationAttribute220), _) => {
                    "accumulation_attribute_reference"
                }
                (
                    Some(
                        DefinedTypeProfile::AccumulationResource220
                        | DefinedTypeProfile::AccumulationPriorDateAttribute220,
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
        if matches!(
            profile,
            Some(DefinedTypeProfile::DirectRegisterDimension220(_))
        ) && let [CreateType::String { length, .. }] = request.types.as_slice()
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
        let profile = profile.named_profile();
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

    /// Parse each definition and referenced descriptor once. Every destination
    /// still has its own ownership/identity validation rules.
    pub(super) fn extend_defined_choices(
        &self,
        mut destinations: Vec<(DefinedTypeProfile, &mut Vec<CreationReference>)>,
    ) {
        for (profile, _) in &mut destinations {
            *profile = profile.named_profile();
        }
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
        let valid = self.resolve_reference_targets(members, first, |target, _| {
            target.checked_profiles(&profiles)
        });
        for (index, spec) in specs {
            let bit = 1_u8 << index;
            if spec
                .members
                .iter()
                .all(|member| valid.get(member).is_some_and(|mask| mask & bit != 0))
            {
                destinations[index].1.push(spec.reference);
            }
        }
    }

    /// Discovery and planning use the same bounded validation window.
    /// Discovery deduplicates members and plans reject duplicates, so completion
    /// order cannot affect the map. Only a plan retains content snapshots.
    fn resolve_reference_targets<'a, T: Send>(
        &self,
        members: impl IntoIterator<Item = &'a ReferenceMember>,
        profile: DefinedTypeProfile,
        verify: impl Fn(&TargetInput, DefinedTypeProfile) -> Option<T> + Sync,
    ) -> BTreeMap<ReferenceMember, T> {
        let max_workers = std::thread::available_parallelism()
            .map_or(1, |count| count.get().min(DISCOVERY_MAX_WORKERS));
        let targets = members
            .into_iter()
            .filter_map(|(kind, name)| self.read_reference_target(*kind, name, Some(profile)));
        validate_targets(targets, max_workers, profile, &verify)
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
    let profile = profile.named_profile();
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

    // Discovery destinations are one Attribute, Resource or Dimension (at
    // most three); a byte retains those per-profile decisions without an
    // allocation or a second parse of the same target.
    fn checked_profiles(&self, profiles: &[DefinedTypeProfile]) -> Option<u8> {
        debug_assert!(profiles.len() <= u8::BITS as usize);
        let (kind, name) = &self.member;
        let doc = reference_descriptor(&self.input, &self.path, &self.id).ok()?;
        let root = doc.root_element();
        let attribute_ids = BTreeSet::new();
        let mut mask = 0_u8;
        for (index, &profile) in profiles.iter().enumerate() {
            if checked_target(root, *kind, name, profile, &attribute_ids).is_some() {
                mask |= 1_u8 << index;
            }
        }
        (mask != 0).then_some(mask)
    }
}

/// Direct register field targets obey the same identity/version/ownership checks as named members.
pub(super) fn direct_field_target_valid(
    root: Node<'_, '_>,
    reference: &CreationReference,
    profile: Option<DefinedTypeProfile>,
    attribute_ids: &BTreeSet<String>,
    member_count: usize,
) -> bool {
    profile.is_some_and(|profile| {
        let target_profile = if member_count == 1
            && ((matches!(
                profile,
                DefinedTypeProfile::IndependentPeriodicReferenceResource220(_)
            ) && matches!(reference.kind, MetadataKind::Catalog | MetadataKind::Enum))
                || (matches!(
                    profile,
                    DefinedTypeProfile::DayIndependentReferenceDimension220(_)
                        | DefinedTypeProfile::CalendarIndependentReferenceDimension220(_)
                ) && reference.kind == MetadataKind::Catalog))
        {
            profile.named_profile()
        } else {
            profile
        };
        profile.supports_direct_field_reference(reference.kind)
            && checked_target(
                root,
                reference.kind,
                &reference.name,
                target_profile,
                attribute_ids,
            )
            .is_some()
    })
}

fn checked_special_reference(
    item: Node<'_, '_>,
    name: &str,
    kind: MetadataKind,
    profile: DefinedTypeProfile,
) -> Option<()> {
    // The native EnumRef controls used an own enumeration with
    // canonical Ref identity and valid, distinct declared values. Validate
    // those properties when resolving the selected target, not the entire
    // enumeration catalog during discovery.
    if kind == MetadataKind::Enum
        && matches!(
            profile,
            DefinedTypeProfile::IndependentRegisterDirectField222(_)
                | DefinedTypeProfile::IndependentRegisterResource222(true)
                | DefinedTypeProfile::DirectRecorderMonthDimension220
                | DefinedTypeProfile::DayIndependentReferenceDimension220(_)
                | DefinedTypeProfile::CalendarIndependentReferenceDimension220(_)
                | DefinedTypeProfile::SecondIndependentDimension220(_, true, true)
                | DefinedTypeProfile::IndependentPeriodicReferenceResource220(
                    IndependentResourceReferences220::Second(false)
                )
                | DefinedTypeProfile::RecorderDimension220(
                    RecorderPeriod::Day | RecorderPeriod::RecorderPosition,
                    true,
                    true
                )
                | DefinedTypeProfile::RegisterDirect222(_)
        )
    {
        accumulation::enumeration(item, name)?;
    }
    if matches!(
        kind,
        MetadataKind::ChartOfAccounts | MetadataKind::ChartOfCharacteristicTypes
    ) && matches!(
        profile,
        DefinedTypeProfile::IndependentRegisterDirectField222(_)
            | DefinedTypeProfile::IndependentRegisterResource222(true)
            | DefinedTypeProfile::DirectRecorderMonthDimension220
            | DefinedTypeProfile::CalendarIndependentReferenceDimension220(
                CalendarDimension220::Month
            )
            | DefinedTypeProfile::IndependentPeriodicReferenceResource220(
                IndependentResourceReferences220::MonthAccount
                    | IndependentResourceReferences220::QuarterAccount
            )
            | DefinedTypeProfile::RecorderResource220(RecorderPeriod::RecorderPosition, true, true)
            | DefinedTypeProfile::RecorderDimension220(
                RecorderPeriod::RecorderPosition,
                true,
                true
            )
            | DefinedTypeProfile::RegisterDirect222(
                DirectRegisterTypes222::ScalarDimension {
                    chart_of_accounts: true
                } | DirectRegisterTypes222::Resource {
                    chart_of_accounts: true,
                    ..
                } | DirectRegisterTypes222::ScalarAttribute {
                    characteristic_types: true
                }
            )
    ) {
        accumulation::chart_reference(item, name, kind)?;
    }
    Some(())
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
    if scalar(one(properties, MD, "Name")?)? != name
        || has_borrowed_identity(properties)
        || (kind == MetadataKind::Document
            && matches!(
                profile,
                DefinedTypeProfile::SecondRecorderResource220(true, true)
            )
            && has_borrowed_identity(item))
        || (matches!(
            profile,
            DefinedTypeProfile::IndependentRegisterDirectField222(_)
                | DefinedTypeProfile::IndependentRegisterResource222(true)
                | DefinedTypeProfile::RegisterDirect222(_)
                | DefinedTypeProfile::DirectRegisterDimension220(true)
                | DefinedTypeProfile::DirectRegisterResource220(true)
                | DefinedTypeProfile::SecondIndependentDimension220(_, true, true)
                | DefinedTypeProfile::DayIndependentReferenceDimension220(_)
                | DefinedTypeProfile::CalendarIndependentReferenceDimension220(_)
                | DefinedTypeProfile::DirectRecorderMonthDimension220
                | DefinedTypeProfile::IndependentPeriodicReferenceResource220(_)
                | DefinedTypeProfile::DirectRecorderSecondDimension220
                | DefinedTypeProfile::RecorderDimension220(
                    RecorderPeriod::Nonperiodical
                        | RecorderPeriod::RecorderPosition
                        | RecorderPeriod::Day,
                    true,
                    true
                )
                | DefinedTypeProfile::RecorderResource220(
                    RecorderPeriod::Nonperiodical | RecorderPeriod::RecorderPosition,
                    true,
                    true
                )
        ) && has_borrowed_identity(item))
    {
        return None;
    }
    checked_special_reference(item, name, kind, profile)?;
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

// A worker owns at most one descriptor at a time. Its reply releases both
// the slot and its share of the input budget, even for an invalid target.
struct TargetWorker<T> {
    send: mpsc::SyncSender<TargetInput>,
    reply: mpsc::Receiver<Option<(ReferenceMember, T)>>,
}

fn validate_targets<T: Send>(
    mut targets: impl Iterator<Item = TargetInput>,
    max_workers: usize,
    profile: DefinedTypeProfile,
    verify: &(impl Fn(&TargetInput, DefinedTypeProfile) -> Option<T> + Sync),
) -> BTreeMap<ReferenceMember, T> {
    let check = |target: TargetInput| verify(&target, profile).map(|value| (target.member, value));
    let mut valid = BTreeMap::new();
    if max_workers <= 1 {
        return targets.filter_map(check).collect();
    }
    // Delay thread startup until there is enough input to share.
    let mut first = Vec::new();
    let mut bytes = 0;
    for target in targets.by_ref() {
        if target.input.len() >= DISCOVERY_BATCH_BYTES {
            valid.extend(std::mem::take(&mut first).into_iter().filter_map(&check));
            valid.extend(check(target));
            bytes = 0;
            continue;
        }
        bytes += target.input.len();
        first.push(target);
        if first.len() >= 2 && bytes >= 32 * 1024 {
            let rest = first.into_iter().chain(targets);
            let limit = rest
                .size_hint()
                .1
                .map_or(max_workers, |n| n.min(max_workers));
            validate_parallel(rest, limit, check, &mut valid);
            return valid;
        }
        if first.len() == max_workers {
            valid.extend(std::mem::take(&mut first).into_iter().filter_map(&check));
            bytes = 0;
        }
    }
    valid.extend(first.into_iter().filter_map(check));
    valid
}

fn validate_parallel<T: Send>(
    targets: impl Iterator<Item = TargetInput>,
    limit: usize,
    check: impl Fn(TargetInput) -> Option<(ReferenceMember, T)> + Sync,
    valid: &mut BTreeMap<ReferenceMember, T>,
) {
    let check = &check;
    std::thread::scope(|scope| {
        let mut idle = Vec::new();
        let mut workers = Vec::new();
        for _ in 0..limit {
            let (send, work) = mpsc::sync_channel(1);
            let (done, reply) = mpsc::sync_channel(1);
            let Ok(worker) = std::thread::Builder::new().spawn_scoped(scope, move || {
                for target in work {
                    if done.send(check(target)).is_err() {
                        break;
                    }
                }
            }) else {
                break;
            };
            workers.push(worker);
            idle.push(TargetWorker { send, reply });
        }

        let mut pending = VecDeque::<(usize, TargetWorker<T>)>::new();
        let mut active_bytes = 0;
        for target in targets {
            let len = target.input.len();
            // Reuse finished workers first. Only wait for the oldest job
            // when no other result is ready and the next input cannot fit.
            while !pending.is_empty()
                && (idle.is_empty()
                    || len >= DISCOVERY_BATCH_BYTES
                    || active_bytes + len > DISCOVERY_BATCH_BYTES)
            {
                let ready = pending.iter().enumerate().find_map(|(i, (_, worker))| {
                    worker.reply.try_recv().ok().map(|result| (i, result))
                });
                let index = ready.as_ref().map_or(0, |(i, _)| *i);
                let Some((size, worker)) = pending.remove(index) else {
                    break;
                };
                active_bytes -= size;
                if let Some((_, result)) = ready {
                    valid.extend(result);
                } else {
                    valid.extend(worker.reply.recv().ok().flatten());
                }
                idle.push(worker);
            }
            if len < DISCOVERY_BATCH_BYTES
                && let Some(worker) = idle.pop()
            {
                match worker.send.send(target) {
                    Ok(()) => {
                        active_bytes += len;
                        pending.push_back((len, worker));
                    }
                    Err(error) => valid.extend(check(error.0)),
                }
            } else {
                valid.extend(check(target));
            }
        }
        for (_, worker) in pending {
            valid.extend(worker.reply.recv().ok().flatten());
        }
        drop(idle);
        // A failed worker contributes no result, just like an invalid target.
        for worker in workers {
            let _ = worker.join();
        }
    });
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
        | DefinedTypeProfile::DirectRegisterDimension220(_) => {
            dimension_reference_members(description)
        }
        DefinedTypeProfile::RegisterResource220
        | DefinedTypeProfile::DirectRegisterResource220(_) => {
            resource_reference_members(description)
        }
        DefinedTypeProfile::RecorderResource220(period, ..) => {
            recorder_resource_reference_members(description, period)
        }
        DefinedTypeProfile::RecorderDimension220(period, ..) => {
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
        | DefinedTypeProfile::AccumulationPriorDateAttribute220
        | DefinedTypeProfile::DirectRecorderDimension220
        | DefinedTypeProfile::DirectRecorderMonthDimension220
        | DefinedTypeProfile::DirectRecorderSecondDimension220
        | DefinedTypeProfile::PeriodicAttribute220(PeriodicAttributeTypes {
            named_catalog_pair: false,
            ..
        })
        | DefinedTypeProfile::DirectIndependentPeriodicResource220
        | DefinedTypeProfile::IndependentPeriodicReferenceResource220(_)
        | DefinedTypeProfile::DirectIndependentPeriodicDimension220
        | DefinedTypeProfile::DayIndependentReferenceDimension220(_)
        | DefinedTypeProfile::CalendarIndependentReferenceDimension220(_)
        | DefinedTypeProfile::DayIndependentResource220(..)
        | DefinedTypeProfile::RegisterDirect222(_) => None,
        DefinedTypeProfile::SecondIndependentDimension220(main_filter, ..) => {
            second_dimension_members(description, main_filter)
        }
        DefinedTypeProfile::SecondIndependentResource220(_) => second_resource_members(description),
        DefinedTypeProfile::SecondRecorderResource220(..) => {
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
        | DefinedTypeProfile::IndependentRegisterDirectField222(_)
        | DefinedTypeProfile::IndependentRegisterResource222(_) => {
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
    // Common owner invariant only. The Managed root and each role's peers are checked separately.
    const PAIRS: &[(&str, &str)] = &[
        ("Balance", "Automatic"),
        ("Balance", "Managed"),
        ("Turnovers", "Managed"),
        ("Turnovers", "Automatic"),
    ];
    let Some(properties) = one(item, MD, "Properties") else {
        return false;
    };
    let value = |key| one(properties, MD, key).and_then(scalar);
    !has_borrowed_identity(item)
        && !has_borrowed_identity(properties)
        && value("Name") == Some(name)
        && value("RegisterType")
            .zip(value("DataLockControlMode"))
            .is_some_and(|pair| PAIRS.contains(&pair))
        && value("EnableTotalsSplitting") == Some("true")
        && value("FullTextSearch") == Some("DontUse")
}

const fn number(digits: u8, fraction_digits: u8, non_negative: bool) -> NumberQualifiers {
    NumberQualifiers {
        digits,
        fraction_digits,
        non_negative,
    }
}

fn declared_tabular_section<'a, 'i>(document: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    let mut sections = one(document, MD, "ChildObjects")?
        .children()
        .filter(|child| child.has_tag_name((MD, "TabularSection")))
        .filter(|child| {
            one(*child, MD, "Properties").is_some_and(|properties| {
                !has_borrowed_identity(properties)
                    && one(properties, MD, "Name").and_then(scalar) == Some(name)
            })
        });
    let section = sections.next()?;
    sections.next().is_none().then_some(section)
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

fn has_borrowed_identity(node: Node<'_, '_>) -> bool {
    node.children().any(|child| {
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
        | DefinedTypeProfile::AccumulationPriorDateAttribute220
        | DefinedTypeProfile::AttributeCatalogReference222
        | DefinedTypeProfile::IndependentRegisterReference222
        | DefinedTypeProfile::IndependentRegisterDirectField222(_)
        | DefinedTypeProfile::IndependentRegisterResource222(_)
        | DefinedTypeProfile::DayRecorderResource222
        | DefinedTypeProfile::RegisterDirect222(_)
        | DefinedTypeProfile::MonthIndependentDimension220(_)
        | DefinedTypeProfile::SecondIndependentDimension220(..)
        | DefinedTypeProfile::SecondIndependentResource220(_)
        | DefinedTypeProfile::SecondRecorderResource220(..)
        | DefinedTypeProfile::PeriodicAttribute220(_)
        | DefinedTypeProfile::DirectRecorderDimension220
        | DefinedTypeProfile::DirectRecorderMonthDimension220
        | DefinedTypeProfile::DirectRecorderSecondDimension220
        | DefinedTypeProfile::DirectIndependentPeriodicResource220
        | DefinedTypeProfile::IndependentPeriodicReferenceResource220(_)
        | DefinedTypeProfile::DirectIndependentPeriodicDimension220
        | DefinedTypeProfile::DayIndependentReferenceDimension220(_)
        | DefinedTypeProfile::CalendarIndependentReferenceDimension220(_)
        | DefinedTypeProfile::RecorderDimension220(
            RecorderPeriod::Day | RecorderPeriod::Month | RecorderPeriod::RecorderPosition,
            ..,
        ) => false,
        DefinedTypeProfile::RegisterDimension220
        | DefinedTypeProfile::DirectRegisterDimension220(_) => {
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
        DefinedTypeProfile::RecorderDimension220(RecorderPeriod::Nonperiodical, ..) => {
            plain_children(description, 2)
                && one(description, CORE, "Type")
                    .is_some_and(|member| is_xs_member(member, "decimal"))
                && one(description, CORE, "NumberQualifiers")
                    .is_some_and(|q| decimal_qualifiers(q, "1", "0", &["Nonnegative"]))
        }
        DefinedTypeProfile::RecorderResource220(period, ..) => {
            recorder_resource_primitive(description, period)
        }
        DefinedTypeProfile::RegisterResource220
        | DefinedTypeProfile::DirectRegisterResource220(_) => {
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
    fn accumulation_resource_and_prior_date_attribute_number_matrix_is_closed() {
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
        let attribute = DefinedTypeProfile::AccumulationPriorDateAttribute220;
        for digits in 0..=38 {
            for fraction in 0..=digits {
                for sign in [false, true] {
                    let value = CreateType::from(number(digits, fraction, sign));
                    for owner in [profile, attribute] {
                        assert_eq!(
                            owner.supports_register_primitive(&value),
                            (digits, fraction, sign) == (15, 2, false)
                        );
                    }
                }
            }
        }
    }

    fn periodic_attribute_profile(
        item: Node<'_, '_>,
        root_220: bool,
    ) -> Option<DefinedTypeProfile> {
        information::RegisterOwner::parse(item)?
            .profile("2.20", CreationKind::Attribute, |_| root_220)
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
            for in_properties in [false, true] {
                let (property, direct) = if in_properties {
                    (marker, "")
                } else {
                    ("", marker)
                };
                let xml = format!(
                    r#"<MetaDataObject xmlns="{MD}" version="2.20">
                    <Configuration uuid="11111111-1111-4111-8111-111111111111">
                    <Properties><Name>Demo</Name>{property}</Properties>{direct}
                    </Configuration></MetaDataObject>"#
                );
                let configuration =
                    metadata_parser::parse(&xml, None, metadata_parser::PropertiesMode::All)
                        .unwrap();
                let profiles = register_profiles(
                    &configuration,
                    doc.root_element(),
                    &[CreationKind::Resource, CreationKind::Attribute],
                );
                assert!(profiles[0].1.is_some());
                assert_eq!(
                    profiles[1].1.is_some(),
                    expected,
                    "{marker}, in_properties={in_properties}"
                );
            }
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
    fn discovery_checks_each_target_once_within_the_worker_and_byte_limits() {
        use std::sync::Mutex;

        let limit = DISCOVERY_BATCH_BYTES;
        let sizes = [limit + 1, 32_768, 1, limit / 2, limit / 2, 0, limit];
        for workers in [1, 2, 4] {
            let targets = sizes
                .into_iter()
                .cycle()
                .take(35)
                .enumerate()
                .map(|(i, size)| {
                    let name = format!("Item{i}");
                    TargetInput {
                        member: (MetadataKind::Catalog, name.clone()),
                        id: ObjectId::from_parts(None, "catalog", &name),
                        path: PathBuf::from(name),
                        input: "x".repeat(size),
                    }
                });
            let state = Mutex::new((0_usize, 0_usize, BTreeSet::new()));
            let valid = validate_targets(
                targets,
                workers,
                DefinedTypeProfile::Attribute220,
                &|target, _| {
                    let size = target.input.len();
                    let mut active = state.lock().unwrap();
                    active.0 += 1;
                    active.1 += size;
                    assert!(active.0 <= workers && (active.0 == 1 || active.1 <= limit));
                    assert!(active.2.insert(target.member.clone()));
                    drop(active);
                    std::thread::yield_now();
                    let mut active = state.lock().unwrap();
                    active.0 -= 1;
                    active.1 -= size;
                    drop(active);
                    (size != 0).then_some(size)
                },
            );
            assert_eq!(state.into_inner().unwrap().2.len(), 35);
            assert_eq!(valid.len(), 30);
        }
    }

    #[test]
    fn combined_discovery_preserves_each_destinations_target_rules() {
        use DefinedTypeProfile as P;
        for marker in [
            "",
            "<ObjectBelonging>Adopted</ObjectBelonging>",
            "<ExtendedConfigurationObject/>",
        ] {
            let name = "Goods";
            let target = TargetInput {
                member: (MetadataKind::Catalog, name.to_owned()),
                id: ObjectId::from_parts(None, "catalog", name),
                path: PathBuf::from("Catalogs/Goods.xml"),
                input: format!(
                    "<MetaDataObject xmlns=\"{MD}\" version=\"2.20\"><Catalog uuid=\"test\"><Properties><Name>{name}</Name></Properties>{marker}</Catalog></MetaDataObject>"
                ),
            };
            let mut profiles = [
                P::DirectRegisterAttribute220,
                P::DirectRegisterDimension220(true),
                P::DirectRegisterResource220(true),
            ];
            for _ in 0..profiles.len() {
                let expected = profiles
                    .iter()
                    .enumerate()
                    .fold(0, |mask, (index, &profile)| {
                        mask | if target.valid(profile) { 1 << index } else { 0 }
                    });
                assert_eq!(
                    target.checked_profiles(&profiles),
                    (expected != 0).then_some(expected),
                    "{marker}"
                );
                assert_eq!(
                    expected.count_ones(),
                    if marker.is_empty() { 3 } else { 1 },
                    "{marker}"
                );
                profiles.rotate_left(1);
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
            validate_targets(
                batch.into_iter(),
                4,
                DefinedTypeProfile::Attribute220,
                &TargetInput::checked
            )
            .into_keys()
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
        let actual: BTreeMap<_, _> = validate_targets(
            batch.into_iter(),
            4,
            DefinedTypeProfile::Attribute220,
            &|target, profile| {
                target
                    .valid(profile)
                    .then(|| (target.path.clone(), snapshot(&target.input)))
            },
        );
        assert_eq!(actual, expected);
    }
}
