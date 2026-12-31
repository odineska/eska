use super::*;
use crate::project::metadata_create::CreateType;

fn descriptor(mode: &str, period: &str, [main, first, last]: [bool; 3]) -> String {
    format!(
        r#"<InformationRegister xmlns="{MD}"><Properties>
        <WriteMode>{mode}</WriteMode>
        <InformationRegisterPeriodicity>{period}</InformationRegisterPeriodicity>
        <MainFilterOnPeriod>{main}</MainFilterOnPeriod>
        <EnableTotalsSliceFirst>{first}</EnableTotalsSliceFirst>
        <EnableTotalsSliceLast>{last}</EnableTotalsSliceLast>
        </Properties></InformationRegister>"#
    )
}

#[test]
fn periodic_attribute_profiles_have_only_the_reviewed_targets_and_dates() {
    use DateFractions::{Date, DateTime};
    use MetadataKind::{Catalog, ChartOfCharacteristicTypes, Document, Enum};

    // Native attribute controls in docs/metadata-coverage.md. Boolean and Number
    // combinations have separate checks in defined_type.rs.
    let independent = "Independent";
    let recorder = "RecorderSubordinate";
    let off = [false; 3];
    let filter = [true, false, false];
    let cases = [
        (independent, "Day", off, &[Enum][..], &[Date][..]),
        (
            independent,
            "Day",
            filter,
            &[Catalog, Enum],
            &[Date, DateTime],
        ),
        (independent, "Day", [true, false, true], &[], &[]),
        (independent, "Month", off, &[Document], &[]),
        (independent, "Month", filter, &[Enum], &[Date]),
        (independent, "Quarter", filter, &[], &[Date]),
        (independent, "Second", off, &[Enum], &[DateTime]),
        (independent, "Second", filter, &[], &[]),
        (recorder, "Day", off, &[Catalog], &[]),
        (recorder, "Month", off, &[Catalog], &[]),
        (recorder, "Second", off, &[Catalog], &[]),
        (
            recorder,
            "RecorderPosition",
            off,
            &[Catalog, ChartOfCharacteristicTypes],
            &[Date, DateTime],
        ),
        (
            recorder,
            "RecorderPosition",
            [false, true, false],
            &[Catalog],
            &[],
        ),
        (
            recorder,
            "RecorderPosition",
            [false, false, true],
            &[Catalog],
            &[],
        ),
    ];
    for mode in [independent, recorder] {
        for period in [
            "Day",
            "Month",
            "Quarter",
            "Year",
            "Second",
            "RecorderPosition",
        ] {
            for flags in 0..8 {
                let values = [flags & 4 != 0, flags & 2 != 0, flags & 1 != 0];
                let xml = descriptor(mode, period, values);
                let doc = roxmltree::Document::parse(&xml).unwrap();
                let owner = RegisterOwner::parse(doc.root_element()).unwrap();
                let profile = owner.profile("2.20", CreationKind::Attribute, |_| true);
                let expected = cases
                    .iter()
                    .find(|&&(m, p, f, ..)| (m, p, f) == (mode, period, values));
                assert_eq!(profile.is_some(), expected.is_some(), "{xml}");
                if let Some(&(_, _, _, targets, dates)) = expected {
                    let profile = profile.unwrap();
                    assert_eq!(profile.direct_reference_kinds(), targets, "{xml}");
                    assert_eq!(profile.date_choices(), dates, "{xml}");
                    for fractions in [Date, DateTime, DateFractions::Time] {
                        assert_eq!(
                            profile.supports_register_primitive(&CreateType::Date { fractions }),
                            dates.contains(&fractions),
                            "{xml}"
                        );
                    }
                }
                let named_only = owner.profile("2.20", CreationKind::Attribute, |own| !own);
                assert_eq!(
                    named_only.is_some(),
                    (mode, period, values) == (independent, "Second", off),
                    "{xml}"
                );
                let profile_222 = owner.profile("2.22", CreationKind::Attribute, |_| true);
                let expected = native_calendar_attribute_profile(mode, period, values);
                assert!(profile_222 == expected);
            }
        }
    }
}

fn native_calendar_attribute_profile(
    mode: &str,
    period: &str,
    values: [bool; 3],
) -> Option<DefinedTypeProfile> {
    let types = match (mode, period, values) {
        ("RecorderSubordinate", "Nonperiodical" | "RecorderPosition", [false, false, false])
        | ("Independent", "Day" | "Month" | "Quarter" | "Second" | "Year", [_, false, false]) => {
            DirectRegisterTypes222::ScalarAttribute {
                characteristic_types: mode == "RecorderSubordinate" && period == "RecorderPosition",
            }
        }
        ("RecorderSubordinate", "Day" | "Month" | "Second", [false, false, false])
        | ("RecorderSubordinate", "RecorderPosition", [false, false, true]) => {
            DirectRegisterTypes222::ReferenceOnly
        }
        _ => return None,
    };
    Some(DefinedTypeProfile::RegisterDirect222(types))
}

#[test]
fn periodic_roles_keep_independent_direct_and_named_choices() {
    use DefinedTypeProfile as Profile;

    let independent = "Independent";
    let recorder = "RecorderSubordinate";
    let off = [false; 3];
    for (mode, period, flags, resource, dimension) in [
        (
            independent,
            "Day",
            [true, false, true],
            Some(Profile::DayIndependentResource220(true, false)),
            None,
        ),
        (
            independent,
            "Second",
            [true, false, false],
            Some(Profile::IndependentPeriodicReferenceResource220(
                super::super::IndependentResourceReferences220::Second(true),
            )),
            Some(Profile::SecondIndependentDimension220(true, true, true)),
        ),
        (
            independent,
            "Month",
            off,
            Some(Profile::IndependentPeriodicReferenceResource220(
                super::super::IndependentResourceReferences220::MonthDate,
            )),
            Some(Profile::DirectIndependentPeriodicDimension220),
        ),
        (
            recorder,
            "Month",
            off,
            Some(Profile::RecorderResource220(
                RecorderPeriod::Month,
                true,
                false,
            )),
            Some(Profile::DirectRecorderMonthDimension220),
        ),
        (
            recorder,
            "Second",
            off,
            Some(Profile::SecondRecorderResource220(true, true)),
            Some(Profile::DirectRecorderSecondDimension220),
        ),
        (recorder, "Second", [true, false, false], None, None),
        (recorder, "Year", off, None, None),
    ] {
        let xml = descriptor(mode, period, flags);
        let doc = roxmltree::Document::parse(&xml).unwrap();
        let owner = RegisterOwner::parse(doc.root_element()).unwrap();
        let profile = |kind| owner.profile("2.20", kind, |_| true);
        assert!(profile(CreationKind::Resource) == resource, "{xml}");
        assert!(profile(CreationKind::Dimension) == dimension, "{xml}");
    }
}

#[test]
fn malformed_flags_never_grant_direct_access_or_erase_named_recorder_exceptions() {
    let original = descriptor("RecorderSubordinate", "Day", [false; 3]);
    for (index, key) in [
        "MainFilterOnPeriod",
        "EnableTotalsSliceFirst",
        "EnableTotalsSliceLast",
    ]
    .into_iter()
    .enumerate()
    {
        let field = format!("<{key}>false</{key}>");
        for (replacement, expected) in [
            (String::new(), Flag::Missing),
            (field.repeat(2), Flag::Duplicate),
            (format!("<{key}>0</{key}>"), Flag::Invalid),
            (format!("<{key} x='1'>false</{key}>"), Flag::Invalid),
            (format!("<{key}>false<x/></{key}>"), Flag::Invalid),
            (
                format!("<{key} xmlns='urn:other'>false</{key}>"),
                Flag::Missing,
            ),
        ] {
            let xml = original.replace(&field, &replacement);
            let doc = roxmltree::Document::parse(&xml).unwrap();
            let owner = RegisterOwner::parse(doc.root_element()).unwrap();
            assert_eq!(owner.flags[index], expected, "{xml}");
            let profile = |kind| owner.profile("2.20", kind, |_| true);
            assert!(profile(CreationKind::Attribute).is_none());
            assert!(profile(CreationKind::Dimension).is_none());
            assert!(matches!(
                profile(CreationKind::Resource),
                Some(DefinedTypeProfile::RecorderResource220(
                    RecorderPeriod::Day,
                    false,
                    false
                ))
            ));
            assert!(matches!(
                owner.profile("2.22", CreationKind::Resource, |_| false),
                Some(DefinedTypeProfile::DayRecorderResource222)
            ));
            let xml = xml.replace(">Day<", ">Nonperiodical<");
            let doc = roxmltree::Document::parse(&xml).unwrap();
            let owner = RegisterOwner::parse(doc.root_element()).unwrap();
            assert!(matches!(
                owner.profile("2.20", CreationKind::Dimension, |_| true),
                Some(DefinedTypeProfile::RecorderDimension220(
                    RecorderPeriod::Nonperiodical,
                    false,
                    false
                ))
            ));
        }
    }
}

#[test]
fn independent_222_direct_dimension_attribute_require_explicit_own_flags() {
    use DefinedTypeProfile as Profile;
    for kind in [CreationKind::Dimension, CreationKind::Attribute] {
        for flags in 0..8 {
            let values = [flags & 4 != 0, flags & 2 != 0, flags & 1 != 0];
            let xml = descriptor("Independent", "Nonperiodical", values);
            let doc = roxmltree::Document::parse(&xml).unwrap();
            let owner = RegisterOwner::parse(doc.root_element()).unwrap();
            for own_root in [false, true] {
                let profile = owner.profile("2.22", kind, |own| !own || own_root).unwrap();
                assert_eq!(
                    profile.direct_reference_kinds(),
                    if own_root && flags == 0 {
                        &[
                            MetadataKind::Catalog,
                            MetadataKind::Document,
                            MetadataKind::Enum,
                            MetadataKind::ChartOfAccounts,
                            MetadataKind::ChartOfCharacteristicTypes,
                        ][..]
                    } else {
                        &[][..]
                    },
                );
                assert!(profile.has_named_types());
                assert_eq!(
                    profile.supports_register_primitive(&CreateType::Boolean {}),
                    own_root && flags == 0
                );
                assert_eq!(
                    profile.same_family_reference_limit(MetadataKind::Catalog),
                    (own_root && flags == 0).then_some(4)
                );
                assert_eq!(
                    profile.same_family_reference_limit(MetadataKind::Document),
                    (own_root && flags == 0).then_some(4)
                );
                assert_eq!(
                    profile.same_family_reference_limit(MetadataKind::Enum),
                    (own_root && flags == 0).then_some(4)
                );
                assert_eq!(
                    profile.same_family_reference_limit(MetadataKind::ChartOfAccounts),
                    None
                );
                assert_eq!(
                    profile.same_family_reference_limit(MetadataKind::ChartOfCharacteristicTypes),
                    None
                );
            }
        }
        let xml = descriptor("Independent", "Nonperiodical", [false; 3]);
        for invalid in [
            xml.replace("<MainFilterOnPeriod>false</MainFilterOnPeriod>", ""),
            xml.replace("<EnableTotalsSliceLast>false</EnableTotalsSliceLast>",
                "<EnableTotalsSliceLast>false</EnableTotalsSliceLast><EnableTotalsSliceLast>false</EnableTotalsSliceLast>"),
            xml.replace("</InformationRegister>", "<ObjectBelonging>Adopted</ObjectBelonging></InformationRegister>"),
        ] {
            let doc = roxmltree::Document::parse(&invalid).unwrap();
            let owner = RegisterOwner::parse(doc.root_element()).unwrap();
            assert!(owner.profile("2.22", kind, |_| true) == Some(Profile::IndependentRegisterReference222));
        }
    }
}

#[test]
fn independent_222_enum_resource_requires_explicit_own_flags() {
    use DefinedTypeProfile as Profile;
    for flags in 0..8 {
        let xml = descriptor(
            "Independent",
            "Nonperiodical",
            [flags & 4 != 0, flags & 2 != 0, flags & 1 != 0],
        );
        let doc = roxmltree::Document::parse(&xml).unwrap();
        let owner = RegisterOwner::parse(doc.root_element()).unwrap();
        for own in [false, true] {
            let profile = owner
                .profile("2.22", CreationKind::Resource, |required| !required || own)
                .unwrap();
            assert!(profile == Profile::IndependentRegisterResource222(own && flags == 0));
            assert!(profile.supports_direct_field_reference(MetadataKind::Catalog));
            assert_eq!(
                profile.supports_direct_field_reference(MetadataKind::ChartOfAccounts),
                own && flags == 0
            );
            assert_eq!(
                profile.supports_direct_field_reference(MetadataKind::ChartOfCharacteristicTypes),
                own && flags == 0
            );
            assert_eq!(
                profile.same_family_reference_limit(MetadataKind::ChartOfCharacteristicTypes),
                None
            );
            assert_eq!(
                profile.same_family_reference_limit(MetadataKind::ChartOfAccounts),
                None
            );
            assert_eq!(
                profile.same_family_reference_limit(MetadataKind::Catalog),
                (own && flags == 0).then_some(4)
            );
            assert_eq!(
                profile.same_family_reference_limit(MetadataKind::Document),
                (own && flags == 0).then_some(4)
            );
            assert_eq!(
                profile.same_family_reference_limit(MetadataKind::Enum),
                (own && flags == 0).then_some(4)
            );
            assert_eq!(
                profile.supports_direct_field_reference(MetadataKind::Enum),
                own && flags == 0
            );
            for value in [CreateType::Uuid {}, CreateType::ValueStorage {}] {
                assert_eq!(
                    profile.supports_register_primitive(&value),
                    own && flags == 0
                );
            }
        }
    }
}

#[test]
fn independent_222_direct_primitives_match_native_boundaries() {
    use DefinedTypeProfile as Profile;
    for kind in [CreationKind::Dimension, CreationKind::Attribute] {
        let profile = Profile::IndependentRegisterDirectField222(kind);
        for length in 0..=1025 {
            for fixed in [false, true] {
                let supported = match kind {
                    CreationKind::Dimension if !fixed => (1..=255).contains(&length),
                    CreationKind::Attribute if !fixed => length <= 1024,
                    CreationKind::Dimension | CreationKind::Attribute => {
                        (1..=100).contains(&length)
                    }
                    _ => unreachable!(),
                };
                assert_eq!(
                    profile.supports_register_primitive(&CreateType::String { length, fixed }),
                    supported
                );
            }
        }
        for digits in 0..=39 {
            for scale in 0..=39 {
                for nonnegative in [false, true] {
                    assert_eq!(
                        profile.supports_register_primitive(&CreateType::from(number(
                            digits,
                            scale,
                            nonnegative
                        ))),
                        (1..=38).contains(&digits) && scale <= digits
                    );
                }
            }
        }
        for fractions in [
            DateFractions::Date,
            DateFractions::DateTime,
            DateFractions::Time,
        ] {
            assert!(profile.supports_register_primitive(&CreateType::Date { fractions }));
        }
        assert!(profile.supports_register_primitive(&CreateType::Boolean {}));
        assert!(profile.supports_register_primitive(&CreateType::Uuid {}));
        assert_eq!(
            profile.supports_register_primitive(&CreateType::ValueStorage {}),
            kind == CreationKind::Attribute
        );
    }
}

#[test]
fn register_222_direct_reference_profile_is_exact() {
    for (mode, period) in [
        ("Independent", "Day"),
        ("Independent", "Month"),
        ("Independent", "Second"),
        ("Independent", "Year"),
        ("Independent", "Quarter"),
        ("RecorderSubordinate", "Day"),
        ("RecorderSubordinate", "Month"),
        ("RecorderSubordinate", "Second"),
        ("RecorderSubordinate", "RecorderPosition"),
        ("RecorderSubordinate", "Nonperiodical"),
        ("Independent", "RecorderPosition"),
        ("Independent", "Nonperiodical"),
    ] {
        for flags in 0..8 {
            let xml = descriptor(
                mode,
                period,
                [flags & 4 != 0, flags & 2 != 0, flags & 1 != 0],
            );
            let doc = roxmltree::Document::parse(&xml).unwrap();
            let owner = RegisterOwner::parse(doc.root_element()).unwrap();
            for own in [false, true] {
                for kind in [
                    CreationKind::Dimension,
                    CreationKind::Attribute,
                    CreationKind::Resource,
                ] {
                    let profile = owner.profile("2.22", kind, |required| !required || own);
                    let supported = own
                        && ((mode == "Independent"
                            && matches!(period, "Day" | "Month" | "Quarter" | "Second" | "Year")
                            && matches!(flags, 0 | 4))
                            || (mode == "RecorderSubordinate"
                                && matches!(
                                    period,
                                    "RecorderPosition"
                                        | "Nonperiodical"
                                        | "Day"
                                        | "Month"
                                        | "Second"
                                )
                                && (flags == 0 || (period == "RecorderPosition" && flags == 1))));
                    let scalar_fields = (flags == 0
                        && matches!(
                            (mode, period),
                            ("RecorderSubordinate", "Nonperiodical" | "RecorderPosition")
                        ))
                        || (matches!(flags, 0 | 4)
                            && matches!(
                                (mode, period),
                                (
                                    "Independent",
                                    "Day" | "Month" | "Quarter" | "Second" | "Year"
                                )
                            ));
                    assert_eq!(
                        profile
                            == Some(expected_native_direct_222_profile(
                                mode,
                                period,
                                flags,
                                kind,
                                scalar_fields
                            )),
                        supported
                    );
                    if supported {
                        assert_native_calendar_choices(
                            profile.unwrap(),
                            kind,
                            scalar_fields,
                            mode == "RecorderSubordinate"
                                && period == "Day"
                                && kind == CreationKind::Resource,
                        );
                    }
                }
            }
        }
    }
}

fn expected_native_direct_222_profile(
    mode: &str,
    period: &str,
    flags: u8,
    kind: CreationKind,
    scalar_fields: bool,
) -> DefinedTypeProfile {
    DefinedTypeProfile::RegisterDirect222(match kind {
        CreationKind::Resource => DirectRegisterTypes222::Resource {
            default_string_length: if period == "Month" { 20 } else { 50 },
            legacy_day_named: mode == "RecorderSubordinate" && period == "Day",
            mixed_catalog_number: mode == "RecorderSubordinate"
                && period == "RecorderPosition"
                && flags == 0,
            chart_of_accounts: (mode == "RecorderSubordinate"
                && period == "RecorderPosition"
                && flags == 0)
                || (mode == "Independent" && period == "Month" && flags == 4),
        },
        CreationKind::Dimension if scalar_fields => DirectRegisterTypes222::ScalarDimension {
            chart_of_accounts: mode == "RecorderSubordinate"
                && matches!(period, "Nonperiodical" | "RecorderPosition"),
        },
        CreationKind::Attribute if scalar_fields => DirectRegisterTypes222::ScalarAttribute {
            characteristic_types: mode == "RecorderSubordinate" && period == "RecorderPosition",
        },
        _ => DirectRegisterTypes222::ReferenceOnly,
    })
}

fn assert_native_calendar_reference_kinds(profile: DefinedTypeProfile) {
    let expected: &[MetadataKind] = match profile {
        DefinedTypeProfile::RegisterDirect222(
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
        DefinedTypeProfile::RegisterDirect222(DirectRegisterTypes222::ScalarAttribute {
            characteristic_types: true,
        }) => &[
            MetadataKind::Catalog,
            MetadataKind::Document,
            MetadataKind::Enum,
            MetadataKind::ChartOfCharacteristicTypes,
        ],
        _ => &[
            MetadataKind::Catalog,
            MetadataKind::Document,
            MetadataKind::Enum,
        ],
    };
    assert_eq!(profile.direct_reference_kinds(), expected);
}

fn assert_native_calendar_choices(
    profile: DefinedTypeProfile,
    kind: CreationKind,
    scalar_fields: bool,
    keep_day_named: bool,
) {
    assert_native_calendar_reference_kinds(profile);
    assert_eq!(profile.has_named_types(), keep_day_named);
    if keep_day_named {
        assert!(profile.named_profile() == DefinedTypeProfile::DayRecorderResource222);
    }
    let resource = kind == CreationKind::Resource;
    assert_eq!(
        profile.supports_register_primitive(&CreateType::Boolean {}),
        resource || scalar_fields
    );
    for fractions in [
        DateFractions::Date,
        DateFractions::DateTime,
        DateFractions::Time,
    ] {
        assert_eq!(
            profile.supports_register_primitive(&CreateType::Date { fractions }),
            resource || scalar_fields
        );
    }
    for (length, fixed) in [
        (19, false),
        (20, false),
        (21, false),
        (20, true),
        (49, false),
        (50, false),
        (51, false),
        (50, true),
        (0, false),
        (1, false),
        (255, false),
        (256, false),
        (1024, false),
        (1025, false),
        (0, true),
        (1, true),
        (100, true),
        (101, true),
    ] {
        assert_eq!(
            profile.supports_register_primitive(&CreateType::String { length, fixed }),
            (resource || scalar_fields)
                && if fixed {
                    (1..=100).contains(&length)
                } else if kind == CreationKind::Dimension {
                    (1..=255).contains(&length)
                } else {
                    length <= 1024
                }
        );
    }
    for (digits, scale, nonnegative) in [
        (10, 0, true),
        (10, 0, false),
        (15, 2, false),
        (15, 2, true),
        (15, 1, false),
        (2, 0, true),
        (2, 0, false),
        (0, 0, true),
        (1, 0, false),
        (1, 1, true),
        (1, 2, false),
        (38, 0, true),
        (38, 38, false),
        (39, 0, true),
        (38, 39, false),
    ] {
        assert_eq!(
            profile.supports_register_primitive(&CreateType::from(number(
                digits,
                scale,
                nonnegative
            ))),
            (resource || scalar_fields) && (1..=38).contains(&digits) && scale <= digits
        );
    }
    assert!(!profile.supports_register_primitive(&CreateType::Uuid {}));
    assert_eq!(
        profile.same_family_reference_limit(MetadataKind::Catalog),
        None
    );
}

#[test]
fn xml_220_mixed_catalog_number_requires_own_exact_resource_profile() {
    for mode in ["Independent", "RecorderSubordinate"] {
        for period in [
            "Nonperiodical",
            "Day",
            "Month",
            "RecorderPosition",
            "Second",
        ] {
            for flags in 0..8 {
                let xml = descriptor(
                    mode,
                    period,
                    [flags & 4 != 0, flags & 2 != 0, flags & 1 != 0],
                );
                for borrowed in [false, true] {
                    let input = if borrowed {
                        xml.replace(
                            "</InformationRegister>",
                            "<ObjectBelonging>Adopted</ObjectBelonging></InformationRegister>",
                        )
                    } else {
                        xml.clone()
                    };
                    let doc = roxmltree::Document::parse(&input).unwrap();
                    let owner = RegisterOwner::parse(doc.root_element()).unwrap();
                    for own_root in [false, true] {
                        for kind in [
                            CreationKind::Resource,
                            CreationKind::Attribute,
                            CreationKind::Dimension,
                        ] {
                            let profile = owner.profile("2.20", kind, |own| !own || own_root);
                            let expected = own_root
                                && !borrowed
                                && mode == "RecorderSubordinate"
                                && period == "RecorderPosition"
                                && flags == 0
                                && kind == CreationKind::Resource;
                            assert_eq!(
                                profile
                                    .and_then(DefinedTypeProfile::reference_number_combination)
                                    .is_some(),
                                expected,
                                "{input}"
                            );
                        }
                    }
                }
            }
        }
    }
}
