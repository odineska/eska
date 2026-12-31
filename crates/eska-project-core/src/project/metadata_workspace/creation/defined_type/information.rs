//! Information register owner facts shared by single-kind and all-kinds discovery.

use super::{
    CalendarDimension220, CreationKind, DateFractions, DefinedTypeProfile, DirectRegisterTypes222,
    MD, MetadataKind, Node, PeriodicAttributeTypes, RecorderPeriod, VariableString,
    has_borrowed_identity, number, one, ownership_marker, scalar,
};
use Flag::{Off, On};

// Some named-type profiles do not require flags. Keep malformed input distinct
// from an explicit false even when the same owner qualifies for another role.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Flag {
    Missing,
    Duplicate,
    Invalid,
    Off,
    On,
}

impl Flag {
    fn read(&mut self, node: Node<'_, '_>) {
        *self = if *self == Self::Missing {
            match scalar(node) {
                Some("false") => Off,
                Some("true") => On,
                _ => Self::Invalid,
            }
        } else {
            Self::Duplicate
        };
    }
}

pub(super) struct RegisterOwner<'a> {
    mode: &'a str,
    period: &'a str,
    // Tuple order: MainFilterOnPeriod, EnableTotalsSliceFirst, EnableTotalsSliceLast.
    flags: [Flag; 3],
    own_item: bool,
}

impl<'a> RegisterOwner<'a> {
    pub(super) fn parse(item: Node<'a, '_>) -> Option<Self> {
        let properties = one(item, MD, "Properties")?;
        let mut mode = None;
        let mut period = None;
        let mut flags = [Flag::Missing; 3];
        let [main, first, last] = &mut flags;
        for child in properties.children().filter(Node::is_element) {
            let tag = child.tag_name();
            if ownership_marker(tag.namespace(), tag.name()) {
                return None;
            }
            if tag.namespace() != Some(MD) {
                continue;
            }
            match tag.name() {
                "WriteMode" if mode.is_none() => mode = Some(scalar(child)?),
                "InformationRegisterPeriodicity" if period.is_none() => {
                    period = Some(scalar(child)?);
                }
                "WriteMode" | "InformationRegisterPeriodicity" => return None,
                "MainFilterOnPeriod" => main.read(child),
                "EnableTotalsSliceFirst" => first.read(child),
                "EnableTotalsSliceLast" => last.read(child),
                _ => (),
            }
        }
        Some(Self {
            mode: mode?,
            period: period?,
            flags,
            own_item: !has_borrowed_identity(item),
        })
    }

    pub(super) fn profile(
        &self,
        version: &str,
        kind: CreationKind,
        matches: impl Fn(bool) -> bool,
    ) -> Option<DefinedTypeProfile> {
        match version {
            "2.20" if self.nonperiodical_independent() => match kind {
                CreationKind::Dimension => {
                    let large_references = self.own_item && self.flags == [Off; 3] && matches(true);
                    if large_references || matches(false) {
                        Some(DefinedTypeProfile::DirectRegisterDimension220(
                            large_references,
                        ))
                    } else {
                        Some(DefinedTypeProfile::RegisterDimension220)
                    }
                }
                CreationKind::Resource => {
                    let large_enum = self.own_item && self.flags == [Off; 3] && matches(true);
                    if large_enum || matches(false) {
                        Some(DefinedTypeProfile::DirectRegisterResource220(large_enum))
                    } else {
                        Some(DefinedTypeProfile::RegisterResource220)
                    }
                }
                CreationKind::Attribute if matches(false) => {
                    Some(DefinedTypeProfile::DirectRegisterAttribute220)
                }
                CreationKind::Attribute => Some(DefinedTypeProfile::RegisterAttribute220),
                CreationKind::TablePart => None,
            },
            "2.20" => match kind {
                CreationKind::Attribute => self.attribute_profile(matches(true)),
                CreationKind::Resource => {
                    // Only separately verified own recorder profiles add reference choices.
                    // A successful own-root check already implies the ordinary root version.
                    let recorder_own = self.flags == [Off; 3]
                        && (matches!(
                            self.recorder_period(),
                            Some(RecorderPeriod::Nonperiodical | RecorderPeriod::RecorderPosition)
                        ) || (self.mode == "RecorderSubordinate" && self.period == "Second"));
                    let independent_own = self.periodic_reference_resource().is_some();
                    let verified_own =
                        self.own_item && (recorder_own || independent_own) && matches(true);
                    self.resource_profile(verified_own || matches(false), verified_own)
                }
                CreationKind::Dimension => self.dimension_profile_220(matches),
                CreationKind::TablePart => None,
            },
            "2.22" if self.nonperiodical_independent() => match kind {
                CreationKind::Resource
                    if self.own_item && self.flags == [Off; 3] && matches(true) =>
                {
                    Some(DefinedTypeProfile::IndependentRegisterResource222(true))
                }
                CreationKind::Resource if matches(false) => {
                    Some(DefinedTypeProfile::IndependentRegisterResource222(false))
                }
                // Native XML 2.22: single direct Catalog/Document/Enum references in
                // own nonperiodical independent keys/attributes; other flags or
                // ownership profiles keep the existing named-type rules.
                CreationKind::Dimension | CreationKind::Attribute
                    if self.own_item && self.flags == [Off; 3] && matches(true) =>
                {
                    Some(DefinedTypeProfile::IndependentRegisterDirectField222(kind))
                }
                CreationKind::Dimension | CreationKind::Resource | CreationKind::Attribute => {
                    Some(DefinedTypeProfile::IndependentRegisterReference222)
                }
                CreationKind::TablePart => None,
            },
            "2.22"
                if matches!(
                    kind,
                    CreationKind::Dimension | CreationKind::Attribute | CreationKind::Resource
                ) && self.own_item
                    && matches!(
                        (self.mode, self.period, self.flags),
                        (
                            "Independent",
                            "Day" | "Month" | "Quarter" | "Second" | "Year",
                            [On | Off, Off, Off]
                        ) | (
                            "RecorderSubordinate",
                            "RecorderPosition" | "Nonperiodical" | "Day" | "Month" | "Second",
                            [Off, Off, Off]
                        ) | ("RecorderSubordinate", "RecorderPosition", [Off, Off, On])
                    )
                    && matches(true) =>
            {
                Some(DefinedTypeProfile::RegisterDirect222(
                    self.native_direct_222_types(kind),
                ))
            }
            "2.22"
                if kind == CreationKind::Resource
                    && self.recorder_period() == Some(RecorderPeriod::Day) =>
            {
                Some(DefinedTypeProfile::DayRecorderResource222)
            }
            _ => None,
        }
    }

    fn native_direct_222_types(&self, kind: CreationKind) -> DirectRegisterTypes222 {
        let scalar_fields = matches!(
            (self.mode, self.period, self.flags),
            (
                "RecorderSubordinate",
                "Nonperiodical" | "RecorderPosition",
                [Off, Off, Off]
            ) | (
                "Independent",
                "Day" | "Month" | "Quarter" | "Second" | "Year",
                [On | Off, Off, Off]
            )
        );
        match kind {
            CreationKind::Resource => DirectRegisterTypes222::Resource {
                default_string_length: if self.period == "Month" { 20 } else { 50 },
                legacy_day_named: self.mode == "RecorderSubordinate" && self.period == "Day",
                mixed_catalog_number: matches!(
                    (self.mode, self.period, self.flags),
                    ("RecorderSubordinate", "RecorderPosition", [Off, Off, Off])
                ),
                chart_of_accounts: matches!(
                    (self.mode, self.period, self.flags),
                    ("RecorderSubordinate", "RecorderPosition", [Off, Off, Off])
                        | ("Independent", "Month", [On, Off, Off])
                ),
            },
            CreationKind::Dimension if scalar_fields => DirectRegisterTypes222::ScalarDimension {
                chart_of_accounts: self.mode == "RecorderSubordinate"
                    && matches!(self.period, "Nonperiodical" | "RecorderPosition"),
            },
            CreationKind::Attribute if scalar_fields => DirectRegisterTypes222::ScalarAttribute {
                characteristic_types: self.mode == "RecorderSubordinate"
                    && self.period == "RecorderPosition",
            },
            _ => DirectRegisterTypes222::ReferenceOnly,
        }
    }

    fn nonperiodical_independent(&self) -> bool {
        self.mode == "Independent" && self.period == "Nonperiodical"
    }

    fn recorder_period(&self) -> Option<RecorderPeriod> {
        if self.mode != "RecorderSubordinate" {
            return None;
        }
        match self.period {
            "Nonperiodical" => Some(RecorderPeriod::Nonperiodical),
            "Day" => Some(RecorderPeriod::Day),
            "Month" => Some(RecorderPeriod::Month),
            "RecorderPosition" => Some(RecorderPeriod::RecorderPosition),
            _ => None,
        }
    }

    fn independent_filter_without_totals(&self) -> Option<bool> {
        match (self.mode, self.flags) {
            ("Independent", [main @ (Off | On), Off, Off]) => Some(main == On),
            _ => None,
        }
    }

    fn periodic_reference_resource(&self) -> Option<super::IndependentResourceReferences220> {
        use super::IndependentResourceReferences220 as Profile;
        match (self.period, self.independent_filter_without_totals()?) {
            ("Day", main) => Some(Profile::Day(main)),
            ("Second", main) => Some(Profile::Second(main)),
            ("Month", true) => Some(Profile::MonthAccount),
            ("Month", false) => Some(Profile::MonthDate),
            ("Year", true) => Some(Profile::YearDate),
            ("Quarter", false) => Some(Profile::QuarterAccount),
            _ => None,
        }
    }

    fn resource_profile(&self, root_220: bool, verified_own: bool) -> Option<DefinedTypeProfile> {
        if let Some(period) = self.recorder_period() {
            return Some(DefinedTypeProfile::RecorderResource220(
                period,
                root_220 && self.flags == [Off; 3],
                verified_own,
            ));
        }
        match (self.mode, self.period, self.flags) {
            ("RecorderSubordinate", "Second", [Off, Off, Off]) => {
                return Some(DefinedTypeProfile::SecondRecorderResource220(
                    root_220,
                    verified_own,
                ));
            }
            ("Independent", "Day", [On, Off, On]) => {
                return Some(DefinedTypeProfile::DayIndependentResource220(true, false));
            }
            _ => (),
        }
        if verified_own && let Some(profile) = self.periodic_reference_resource() {
            return Some(DefinedTypeProfile::IndependentPeriodicReferenceResource220(
                profile,
            ));
        }
        match (self.period, self.independent_filter_without_totals()?) {
            ("Second", false) => Some(DefinedTypeProfile::SecondIndependentResource220(root_220)),
            ("Month", true) => Some(DefinedTypeProfile::MonthIndependentResource220(root_220)),
            ("Day", true) => Some(DefinedTypeProfile::DayIndependentResource220(
                false, root_220,
            )),
            ("Day" | "Month" | "Year" | "Quarter" | "Second", _) if root_220 => {
                Some(DefinedTypeProfile::DirectIndependentPeriodicResource220)
            }
            _ => None,
        }
    }

    fn dimension_profile_220(&self, matches: impl Fn(bool) -> bool) -> Option<DefinedTypeProfile> {
        let own_direct = self.own_item
            && ((matches!(
                self.recorder_period(),
                Some(
                    RecorderPeriod::Nonperiodical
                        | RecorderPeriod::RecorderPosition
                        | RecorderPeriod::Day
                        | RecorderPeriod::Month
                )
            ) && self.flags == [Off; 3])
                || (matches!(self.period, "Day" | "Second" | "Month" | "Quarter" | "Year")
                    && self.independent_filter_without_totals().is_some())
                || (self.period == "Second"
                    && self.mode == "RecorderSubordinate"
                    && self.flags == [Off; 3]))
            && matches(true);
        self.dimension_profile(own_direct || matches(false), own_direct)
    }

    fn dimension_profile(&self, root_220: bool, composite: bool) -> Option<DefinedTypeProfile> {
        if self.mode == "RecorderSubordinate" {
            let disabled = self.flags == [Off; 3];
            // Named nonperiodical keys do not require the three flags.
            if let Some(period) = self.recorder_period() {
                let named = match period {
                    RecorderPeriod::Nonperiodical => true,
                    RecorderPeriod::Day | RecorderPeriod::RecorderPosition => disabled,
                    RecorderPeriod::Month => false,
                };
                if named {
                    return Some(DefinedTypeProfile::RecorderDimension220(
                        period,
                        root_220 && disabled,
                        composite,
                    ));
                }
            }
            if composite && root_220 && disabled {
                match self.period {
                    "Month" => return Some(DefinedTypeProfile::DirectRecorderMonthDimension220),
                    "Second" => return Some(DefinedTypeProfile::DirectRecorderSecondDimension220),
                    _ => (),
                }
            }
            return (root_220 && disabled && matches!(self.period, "Month" | "Second"))
                .then_some(DefinedTypeProfile::DirectRecorderDimension220);
        }
        let main = self.independent_filter_without_totals()?;
        match self.period {
            "Day" if root_220 && composite => Some(
                DefinedTypeProfile::DayIndependentReferenceDimension220(main),
            ),
            "Day" => Some(DefinedTypeProfile::DayIndependentDimension220(root_220)),
            "Second" => Some(DefinedTypeProfile::SecondIndependentDimension220(
                main, root_220, composite,
            )),
            "Month" if main && root_220 && composite => Some(
                DefinedTypeProfile::CalendarIndependentReferenceDimension220(
                    CalendarDimension220::Month,
                ),
            ),
            "Quarter" if root_220 && composite => Some(
                DefinedTypeProfile::CalendarIndependentReferenceDimension220(
                    CalendarDimension220::Quarter(main),
                ),
            ),
            "Year" if main && root_220 && composite => Some(
                DefinedTypeProfile::CalendarIndependentReferenceDimension220(
                    CalendarDimension220::Year,
                ),
            ),
            "Month" if main => Some(DefinedTypeProfile::MonthIndependentDimension220(root_220)),
            "Month" | "Year" | "Quarter" if root_220 => {
                Some(DefinedTypeProfile::DirectIndependentPeriodicDimension220)
            }
            _ => None,
        }
    }

    fn attribute_profile(&self, own_root_220: bool) -> Option<DefinedTypeProfile> {
        let key = (self.mode, self.period, self.flags);
        let mut rows = ATTRIBUTE_PROFILES.iter().filter(|(flags, _)| *flags == key);
        let &(_, types) = rows.next()?;
        if rows.next().is_some() {
            return None;
        }
        // Only the existing named catalog pair has independent root checks.
        if own_root_220 {
            Some(DefinedTypeProfile::PeriodicAttribute220(types))
        } else if types.named_catalog_pair {
            Some(DefinedTypeProfile::PeriodicAttribute220(NAMED_PAIR))
        } else {
            None
        }
    }
}

const EMPTY: PeriodicAttributeTypes = PeriodicAttributeTypes {
    variable_string: VariableString::Unsupported,
    boolean: false,
    named_catalog_pair: false,
    direct_references: &[],
    dates: &[],
    numbers: &[],
};
const NAMED_PAIR: PeriodicAttributeTypes = PeriodicAttributeTypes {
    named_catalog_pair: true,
    ..EMPTY
};
const STRING: PeriodicAttributeTypes = PeriodicAttributeTypes {
    variable_string: VariableString::Standard,
    ..EMPTY
};
const CATALOG: PeriodicAttributeTypes = PeriodicAttributeTypes {
    direct_references: &[MetadataKind::Catalog],
    ..EMPTY
};
const STRING_AND_CATALOG: PeriodicAttributeTypes = PeriodicAttributeTypes {
    variable_string: VariableString::Standard,
    ..CATALOG
};

// Exact owner tuples only. In particular, number qualifiers are alternatives,
// and their order determines the default advertised to clients.
type AttributeKey = (&'static str, &'static str, [Flag; 3]);
const ATTRIBUTE_PROFILES: &[(AttributeKey, PeriodicAttributeTypes)] = &[
    (
        ("Independent", "Second", [Off; 3]),
        PeriodicAttributeTypes {
            variable_string: VariableString::Standard,
            boolean: true,
            direct_references: &[MetadataKind::Enum],
            numbers: &[
                number(10, 0, false),
                number(15, 0, false),
                number(25, 0, false),
            ],
            dates: &[DateFractions::DateTime],
            ..NAMED_PAIR
        },
    ),
    (("Independent", "Second", [On, Off, Off]), STRING),
    (
        ("Independent", "Month", [Off; 3]),
        PeriodicAttributeTypes {
            direct_references: &[MetadataKind::Document],
            ..EMPTY
        },
    ),
    (
        ("Independent", "Month", [On, Off, Off]),
        PeriodicAttributeTypes {
            boolean: true,
            direct_references: &[MetadataKind::Enum],
            dates: &[DateFractions::Date],
            numbers: &[number(5, 2, true)],
            ..STRING
        },
    ),
    (
        ("Independent", "Day", [Off; 3]),
        PeriodicAttributeTypes {
            boolean: true,
            direct_references: &[MetadataKind::Enum],
            dates: &[DateFractions::Date],
            ..STRING
        },
    ),
    (
        ("Independent", "Day", [On, Off, Off]),
        PeriodicAttributeTypes {
            boolean: true,
            direct_references: &[MetadataKind::Catalog, MetadataKind::Enum],
            dates: &[DateFractions::Date, DateFractions::DateTime],
            numbers: &[number(10, 0, false)],
            ..STRING
        },
    ),
    (
        ("Independent", "Day", [On, Off, On]),
        PeriodicAttributeTypes {
            variable_string: VariableString::Exact(120),
            ..EMPTY
        },
    ),
    (
        ("Independent", "Quarter", [On, Off, Off]),
        PeriodicAttributeTypes {
            dates: &[DateFractions::Date],
            ..EMPTY
        },
    ),
    (
        ("RecorderSubordinate", "RecorderPosition", [Off; 3]),
        PeriodicAttributeTypes {
            boolean: true,
            dates: &[DateFractions::Date, DateFractions::DateTime],
            numbers: &[number(15, 2, false), number(10, 4, true)],
            direct_references: &[
                MetadataKind::Catalog,
                MetadataKind::ChartOfCharacteristicTypes,
            ],
            ..STRING
        },
    ),
    (
        ("RecorderSubordinate", "Day", [Off; 3]),
        PeriodicAttributeTypes {
            boolean: true,
            ..STRING_AND_CATALOG
        },
    ),
    (
        ("RecorderSubordinate", "Month", [Off; 3]),
        STRING_AND_CATALOG,
    ),
    (("RecorderSubordinate", "Second", [Off; 3]), CATALOG),
    (
        ("RecorderSubordinate", "RecorderPosition", [Off, On, Off]),
        CATALOG,
    ),
    (
        ("RecorderSubordinate", "RecorderPosition", [Off, Off, On]),
        CATALOG,
    ),
];

#[cfg(test)]
mod tests;
