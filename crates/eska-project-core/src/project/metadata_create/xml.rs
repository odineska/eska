//! Insert a native child declaration while preserving every byte outside its insertion boundary.

mod render;

use roxmltree::Node;
use std::collections::BTreeSet;

use super::{
    CreateRequest, CreateType, CreationError, CreationKind, CreationReference, DateFractions,
    PreparedCreate,
    schema::{MD, XS},
};
use crate::project::{
    metadata_edit::{
        EditError, EditPlan, Replacement, escape_xml, snapshot,
        types::{CFG, indentation},
        xml_replacements,
    },
    metadata_model::{MetadataKind, ObjectId, PropertyKey},
    metadata_parser::{self, PropertiesMode},
    metadata_rename::{is_owner_field, same_name, validate_name, validate_standard_child_name},
};

/// Descriptor ancestry is supplied by the checked source resolver, never inferred from filesystem paths.
pub fn plan(
    input: &str,
    descriptor_parent: Option<ObjectId>,
    prepared: &PreparedCreate,
    references: &[CreationReference],
    own_configuration: bool,
    max_types: usize,
    resolve_indexing: impl FnOnce(&CreationReference) -> Result<bool, CreationError>,
) -> Result<(ObjectId, EditPlan), CreationError> {
    let request = &prepared.request;
    if snapshot(input) != request.snapshot {
        return Err(EditError::Conflict.into());
    }
    validate_name(&request.name).map_err(CreationError::Name)?;
    validate_text(prepared)?;
    let document = metadata_parser::parse_xml(input, metadata_parser::MAX_DESCRIPTOR_NODES)
        .map_err(|_| EditError::InvalidXml)?;
    let parsed = metadata_parser::parse_descriptor(
        &document,
        descriptor_parent.clone(),
        PropertiesMode::Summary,
    )
    .map_err(|_| EditError::InvalidXml)?;
    let owner = parsed
        .objects
        .iter()
        .find(|object| object.metadata.id() == &request.owner)
        .ok_or(EditError::Conflict)?;
    let node = document
        .descendants()
        .find(|node| node.is_element() && node.range() == owner.range)
        .ok_or(EditError::Conflict)?;
    let object_id = ObjectId::from_parts(
        Some(&request.owner),
        request.kind.metadata_kind().as_str(),
        &request.name,
    );
    validate_owner(node, owner.metadata.kind(), prepared)?;
    validate_name_context(
        node,
        request.kind.metadata_kind(),
        &request.name,
        &object_id,
    )?;
    prepared.identity.validate(request.kind, &document)?;
    let types = super::types::validate(owner.metadata.kind(), request, references, max_types)?;
    let indexing_default = match types.indexing_reference {
        Some(reference) => resolve_indexing(reference)?,
        None => false,
    };
    let child = node
        .children()
        .find(|child| child.has_tag_name((MD, "ChildObjects")));
    let layout = render::Layout::for_owner(input, child.unwrap_or(node));
    let defaults = render_defaults(
        node,
        owner.metadata.kind(),
        document.root_element().attribute("version"),
        own_configuration,
        request,
        &types,
        indexing_default,
    );
    let fragment = render::declaration(
        node,
        child.unwrap_or(node),
        prepared,
        &types.keys,
        &layout,
        child.is_none(),
        defaults,
    )?;
    let insertion = insert(
        input,
        child.unwrap_or(node),
        &fragment,
        child.is_none(),
        request.kind,
    )?;
    let result = xml_replacements(input, vec![insertion])?;
    let updated =
        metadata_parser::parse(result.output(), descriptor_parent, PropertiesMode::Summary)
            .map_err(|_| EditError::InvalidXml)?;
    let created = updated
        .objects
        .iter()
        .find(|object| object.metadata.id() == &object_id)
        .ok_or(EditError::InvalidXml)?;
    if created.metadata.uuid() != prepared.identity.uuid {
        return Err(EditError::InvalidXml.into());
    }
    Ok((object_id, result))
}

fn render_defaults(
    node: Node<'_, '_>,
    owner: MetadataKind,
    version: Option<&str>,
    own_configuration: bool,
    request: &CreateRequest,
    types: &super::types::ValidatedTypes<'_>,
    indexing_default: bool,
) -> render::Defaults {
    let fill_check_default =
        native_fill_check_default(node, owner, request.kind, version, own_configuration, types)
            || (own_configuration
                && version == Some("2.20")
                && request.kind == CreationKind::Dimension
                && matches!(
                    request.types.as_slice(),
                    [CreateType::String { fixed: false, .. }]
                )
                && native_recorder_string_dimension_profile(node));
    // The verified own nonperiodical references use undefined FillValue and DontCheck.
    // Selected targets were validated by creation; this guard only affects rendering.
    let native_nonperiodical_reference = own_configuration
        && version == Some("2.22")
        && matches!(
            request.kind,
            CreationKind::Dimension | CreationKind::Attribute | CreationKind::Resource
        )
        && ((2..=4).contains(&types.keys.len())
            && ["CatalogRef.", "DocumentRef.", "EnumRef."]
                .iter()
                .any(|family| {
                    types.keys.iter().all(|key| {
                        key.namespace.as_deref() == Some(CFG) && key.name.starts_with(family)
                    })
                })
            || native_catalog_document_types(types)
            || types.keys.len() == 2
                && types
                    .keys
                    .iter()
                    .any(|key| key.namespace.as_deref() == Some(XS) && key.name == "string")
                && types.keys.iter().any(|key| {
                    key.namespace.as_deref() == Some(CFG)
                        && (key.name.starts_with("CatalogRef.") || key.name.starts_with("EnumRef."))
                })
            || matches!(types.keys.as_slice(), [key] if key.namespace.as_deref() == Some(CFG)
            && (key.name.starts_with("ChartOfAccountsRef.") || key.name.starts_with("ChartOfCharacteristicTypesRef."))))
        && native_register_defaults_profile(node, |profile| {
            matches!(
                profile,
                (Some("Independent"), Some("Nonperiodical"), Some("false"))
            )
        });
    let native_profile_chart = own_configuration
        && version == Some("2.22")
        && matches!(types.keys.as_slice(), [key] if key.namespace.as_deref() == Some(CFG)
            && ((matches!(request.kind, CreationKind::Dimension | CreationKind::Resource)
                && key.name.starts_with("ChartOfAccountsRef."))
                || (request.kind == CreationKind::Attribute
                    && key.name.starts_with("ChartOfCharacteristicTypesRef."))))
        && native_register_defaults_profile(node, |profile| {
            matches!(
                profile,
                (
                    Some("RecorderSubordinate"),
                    Some("RecorderPosition"),
                    Some("false")
                )
            ) || (request.kind == CreationKind::Dimension
                && matches!(
                    profile,
                    (
                        Some("RecorderSubordinate"),
                        Some("Nonperiodical"),
                        Some("false")
                    )
                ))
                || (request.kind == CreationKind::Resource
                    && matches!(profile, (Some("Independent"), Some("Month"), Some("true"))))
        });
    let native_recorder_mixed_resource = own_configuration
        && ((matches!(version, Some("2.20" | "2.22"))
            && native_position_number_profile(node, request, types))
            || (version == Some("2.20")
                && native_recorder_reference_resource_profile_220(node, request, types)));
    let native_dimension_220 = own_configuration
        && version == Some("2.20")
        && (native_independent_reference_defaults_220(node, request, types)
            || native_scalar_dimension_defaults_220(node, request)
            || native_independent_date_resource_defaults_220(node, request)
            || native_characteristic_field_defaults_220(node, request));
    let native_reference_defaults = native_nonperiodical_reference
        || native_profile_chart
        || native_recorder_mixed_resource
        || native_dimension_220;
    render::Defaults {
        fill_check: fill_check_default || native_reference_defaults,
        indexing: indexing_default,
        nil_fill_value: native_reference_defaults
            || (fill_check_default
                && version == Some("2.22")
                && matches!(
                    request.kind,
                    CreationKind::Dimension | CreationKind::Attribute
                )
                && matches!(request.types.as_slice(), [CreateType::String { .. }])
                && native_scalar_key_profile(node)),
    }
}

// Native Designer XML 2.20 exports these attributes with DontCheck.
// The verified 2.22 information register profile also uses DontCheck for
// new single direct Catalog/Document/Enum and admitted primitive keys/attributes. Admission of
// that profile is handled by creation discovery, not the XML renderer;
// the separately verified direct EnumRef resource also uses DontCheck.
fn native_fill_check_default(
    node: Node<'_, '_>,
    owner: MetadataKind,
    kind: CreationKind,
    version: Option<&str>,
    own_configuration: bool,
    types: &super::types::ValidatedTypes<'_>,
) -> bool {
    let direct_enum = types
        .indexing_reference
        .is_some_and(|reference| reference.kind == MetadataKind::Enum);
    let direct_special = matches!(types.keys.as_slice(), [key]
        if key.namespace.as_deref() == Some(super::CORE)
            && matches!(key.name.as_str(), "UUID" | "ValueStorage"));
    // The admitted direct periodic and recorder resource profiles use the same native default.
    // Avoid changing the compact XML of previously supported nonperiodical
    // Catalog/Document resources.
    let direct_register_resource = kind == CreationKind::Resource
        && (types.indexing_reference.is_some()
            || matches!(types.keys.as_slice(), [key] if key.namespace.as_deref() == Some(super::XS)))
        && node
            .children()
            .find(|child| child.has_tag_name((MD, "Properties")))
            .is_some_and(|properties| {
                let property = |name| {
                    properties
                        .children()
                        .find(|child| child.has_tag_name((MD, name)))
                        .and_then(|child| child.text())
                };
                matches!(
                    (
                        property("WriteMode"),
                        property("InformationRegisterPeriodicity")
                    ),
                    (
                        Some("Independent"),
                        Some("Day" | "Month" | "Quarter" | "Second" | "Year")
                    ) | (
                        Some("RecorderSubordinate"),
                        Some("RecorderPosition" | "Nonperiodical" | "Day" | "Month" | "Second")
                    )
                )
            });
    let direct_field_222 = owner == MetadataKind::InformationRegister
        && version == Some("2.22")
        && ((matches!(kind, CreationKind::Dimension | CreationKind::Attribute)
            && (types.indexing_reference.is_some_and(|reference| {
                matches!(
                    reference.kind,
                    MetadataKind::Catalog | MetadataKind::Document | MetadataKind::Enum
                )
            }) || matches!(types.keys.as_slice(), [key] if key.namespace.as_deref() == Some(super::XS))
                || direct_special))
            || (kind == CreationKind::Resource && (direct_enum || direct_special))
            || direct_register_resource);
    own_configuration
        && (direct_field_222
            || ((matches!(
                owner,
                MetadataKind::Catalog | MetadataKind::Document | MetadataKind::InformationRegister
            ) || (owner == MetadataKind::TabularSection
                && matches!(
                    tabular_owner_kind(node),
                    Some(MetadataKind::Catalog | MetadataKind::Document)
                )))
                && kind == CreationKind::Attribute
                && version == Some("2.20")
                && types.native_fill_check))
}

// Native 2.22 string keys/attributes in these verified own register profiles use
// an undefined filling value. Omitting it makes 1C export a typed empty
// string instead; do not alter previously verified profiles.
fn native_scalar_key_profile(node: Node<'_, '_>) -> bool {
    native_register_defaults_profile(node, |profile| {
        matches!(
            profile,
            (
                Some("RecorderSubordinate"),
                Some("Nonperiodical" | "RecorderPosition"),
                Some("false")
            ) | (
                Some("Independent"),
                Some("Day" | "Month" | "Quarter" | "Second" | "Year"),
                Some("true" | "false")
            )
        )
    })
}

// Unlike the date/Boolean/decimal keys, native 2.20 string keys export a
// typed empty filling value. Omit FillValue and leave DontCheck explicit.
fn native_recorder_string_dimension_profile(node: Node<'_, '_>) -> bool {
    native_register_defaults_profile(node, |profile| {
        matches!(
            profile,
            (
                Some("RecorderSubordinate"),
                Some("Nonperiodical" | "RecorderPosition"),
                Some("false")
            )
        )
    })
}

// The verified own 2.20 scalar keys use an undefined fill value
// even though existing rows observe a typed default.
fn native_scalar_dimension_defaults_220(node: Node<'_, '_>, request: &CreateRequest) -> bool {
    if request.kind != CreationKind::Dimension {
        return false;
    }
    native_register_defaults_profile(node, |profile| {
        matches!(
            (profile, request.types.as_slice()),
            (
                (
                    Some("RecorderSubordinate"),
                    Some("Nonperiodical" | "RecorderPosition" | "Day" | "Month"),
                    Some("false")
                ) | (Some("Independent"), Some("Second"), Some("false")),
                [CreateType::Date {
                    fractions: DateFractions::Date
                }],
            ) | (
                (Some("RecorderSubordinate"), Some("Second"), Some("false")),
                [CreateType::Date {
                    fractions: DateFractions::DateTime
                }],
            ) | (
                (Some("Independent"), Some("Second"), Some("false" | "true")),
                [CreateType::Date {
                    fractions: DateFractions::DateTime
                } | CreateType::Uuid {}],
            ) | (
                (Some("Independent"), Some("Day"), Some("true"))
                    | (Some("Independent"), Some("Quarter"), Some("false"))
                    | (
                        Some("RecorderSubordinate"),
                        Some("Nonperiodical" | "RecorderPosition" | "Month" | "Second"),
                        Some("false")
                    ),
                [CreateType::Boolean {}],
            ) | (
                (
                    Some("RecorderSubordinate"),
                    Some("Nonperiodical" | "RecorderPosition" | "Second"),
                    Some("false")
                ),
                [CreateType::Number { .. }],
            )
        )
    })
}

// These independent resource profiles export a nil filling value and
// DontCheck while old records retain a typed empty date.
fn native_independent_date_resource_defaults_220(
    node: Node<'_, '_>,
    request: &CreateRequest,
) -> bool {
    request.kind == CreationKind::Resource
        && native_register_defaults_profile(node, |profile| {
            matches!(
                (profile, request.types.as_slice()),
                (
                    (
                        Some("Independent"),
                        Some("Day" | "Month" | "Second"),
                        Some("false" | "true")
                    ) | (Some("Independent"), Some("Year"), Some("true")),
                    [CreateType::Date {
                        fractions: DateFractions::Date
                    }],
                ) | (
                    (Some("Independent"), Some("Day"), Some("true"))
                        | (Some("Independent"), Some("Second"), Some("false" | "true")),
                    [CreateType::Date {
                        fractions: DateFractions::DateTime
                    }],
                )
            )
        })
}

fn native_characteristic_field_defaults_220(node: Node<'_, '_>, request: &CreateRequest) -> bool {
    matches!(
        request.types.as_slice(),
        [CreateType::CharacteristicValue { .. }]
    ) && native_register_defaults_profile(node, |profile| match (request.kind, profile) {
        (
            CreationKind::Dimension | CreationKind::Resource,
            (Some("Independent"), Some("Nonperiodical"), Some("false")),
        )
        | (
            CreationKind::Dimension,
            (
                Some("RecorderSubordinate"),
                Some("Nonperiodical" | "RecorderPosition" | "Month"),
                Some("false"),
            ),
        ) => true,
        (CreationKind::Resource, profile) => matches!(
            profile,
            (Some("Independent"), Some("Month" | "Second"), Some("true"))
                | (Some("Independent"), Some("Quarter"), Some("false"))
                | (
                    Some("RecorderSubordinate"),
                    Some("Nonperiodical" | "RecorderPosition"),
                    Some("false")
                )
        ),
        _ => false,
    })
}

// Both native XML versions share this exact bounded composition. A single
// pass checks the two families and rejects other namespaces without allocation.
fn native_catalog_document_types(types: &super::types::ValidatedTypes<'_>) -> bool {
    if !(2..=5).contains(&types.keys.len()) {
        return false;
    }
    let mut catalog = false;
    let mut document = false;
    for key in &types.keys {
        if key.namespace.as_deref() != Some(CFG) {
            return false;
        }
        if key.name.starts_with("CatalogRef.") {
            catalog = true;
        } else if key.name.starts_with("DocumentRef.") {
            document = true;
        } else {
            return false;
        }
    }
    catalog && document
}

fn native_independent_reference_defaults_220(
    node: Node<'_, '_>,
    request: &CreateRequest,
    types: &super::types::ValidatedTypes<'_>,
) -> bool {
    (matches!(
        request.kind,
        CreationKind::Dimension | CreationKind::Resource
    ) && native_catalog_document_types(types)
        && native_register_defaults_profile(node, |profile| {
            matches!(
                profile,
                (Some("Independent"), Some("Nonperiodical"), Some("false"))
            )
        }))
        || native_composite_dimension_profile_220(node, request, types)
        || native_large_enum_resource_profile_220(node, request, types)
        || native_independent_periodic_reference_resource_profile_220(node, request, types)
}

fn native_independent_periodic_reference_resource_profile_220(
    node: Node<'_, '_>,
    request: &CreateRequest,
    types: &super::types::ValidatedTypes<'_>,
) -> bool {
    let count = types.keys.len();
    if request.kind != CreationKind::Resource || count == 0 {
        return false;
    }
    let homogeneous = |family: &str| {
        types
            .keys
            .iter()
            .all(|key| key.namespace.as_deref() == Some(CFG) && key.name.starts_with(family))
    };
    let document = homogeneous("DocumentRef.");
    let enumeration = count == 2 && homogeneous("EnumRef.");
    let account = count == 1 && homogeneous("ChartOfAccountsRef.");
    native_register_defaults_profile(node, |profile| match profile {
        (Some("Independent"), Some("Day"), Some("false")) => document && count <= 5,
        (Some("Independent"), Some("Day"), Some("true")) => document && count == 1,
        (Some("Independent"), Some("Second"), Some("false")) => {
            (document && count <= 3) || enumeration
        }
        (Some("Independent"), Some("Second"), Some("true")) => document && count <= 3,
        (Some("Independent"), Some("Month"), Some("true"))
        | (Some("Independent"), Some("Quarter"), Some("false")) => account,
        _ => false,
    })
}

fn native_composite_dimension_profile_220(
    node: Node<'_, '_>,
    request: &CreateRequest,
    types: &super::types::ValidatedTypes<'_>,
) -> bool {
    if request.kind != CreationKind::Dimension || types.keys.is_empty() {
        return false;
    }
    let homogeneous = |family: &str| {
        types
            .keys
            .iter()
            .all(|key| key.namespace.as_deref() == Some(CFG) && key.name.starts_with(family))
    };
    let document = homogeneous("DocumentRef.");
    let catalog_pair = types.keys.len() > 1 && homogeneous("CatalogRef.");
    let enumeration = homogeneous("EnumRef.");
    let account = native_position_account_types(types);
    if !document && !catalog_pair && !enumeration && !account {
        return false;
    }
    let count = types.keys.len();
    native_register_defaults_profile(node, |profile| match profile {
        (Some("Independent"), Some("Nonperiodical"), Some("false")) => {
            (document || catalog_pair) && count > 4
        }
        (Some("Independent"), Some("Day"), Some("false")) => {
            (document && count <= 3) || (enumeration && count == 1)
        }
        (Some("Independent"), Some("Day" | "Second"), Some("true")) => {
            (document && count == 1) || (catalog_pair && count == 2) || (enumeration && count == 1)
        }
        (Some("Independent"), Some("Second"), Some("false")) => {
            (document && count <= 5) || (enumeration && count == 1)
        }
        (Some("Independent"), Some("Quarter"), Some("true")) => document && count <= 6,
        (Some("Independent"), Some("Month"), Some("true")) => {
            (catalog_pair && count == 2) || ((enumeration || account) && count == 1)
        }
        (Some("Independent"), Some("Quarter"), Some("false"))
        | (Some("Independent"), Some("Year"), Some("true")) => enumeration && count == 1,
        (Some("RecorderSubordinate"), Some("Second"), Some("false")) => document && count == 1,
        (Some("RecorderSubordinate"), Some("Nonperiodical"), Some("false")) => {
            document || catalog_pair
        }
        (Some("RecorderSubordinate"), Some("Day"), Some("false")) => {
            ((document || catalog_pair) && count <= 3) || (enumeration && count == 1)
        }
        (Some("RecorderSubordinate"), Some("Month"), Some("false")) => {
            ((document || catalog_pair) && count <= 2) || ((enumeration || account) && count == 1)
        }
        (Some("RecorderSubordinate"), Some("RecorderPosition"), Some("false")) => {
            (catalog_pair && count == 2)
                || (document && count <= 11)
                || (enumeration && count <= 2)
                || account
        }
        _ => false,
    })
}

fn native_large_enum_resource_profile_220(
    node: Node<'_, '_>,
    request: &CreateRequest,
    types: &super::types::ValidatedTypes<'_>,
) -> bool {
    request.kind == CreationKind::Resource
        && types.keys.len() > 4
        && types
            .keys
            .iter()
            .all(|key| key.namespace.as_deref() == Some(CFG) && key.name.starts_with("EnumRef."))
        && native_register_defaults_profile(node, |profile| {
            matches!(
                profile,
                (Some("Independent"), Some("Nonperiodical"), Some("false"))
            )
        })
}

fn native_recorder_reference_resource_profile_220(
    node: Node<'_, '_>,
    request: &CreateRequest,
    types: &super::types::ValidatedTypes<'_>,
) -> bool {
    native_catalog_enum_resource_profile(node, request, types)
        || native_position_account_resource_profile(node, request, types)
        || native_recorder_document_resource_profile(node, request, types)
}

fn native_recorder_document_resource_profile(
    node: Node<'_, '_>,
    request: &CreateRequest,
    types: &super::types::ValidatedTypes<'_>,
) -> bool {
    let count = types.keys.len();
    request.kind == CreationKind::Resource
        && (1..=35).contains(&count)
        && types.keys.iter().all(|key| {
            key.namespace.as_deref() == Some(CFG) && key.name.starts_with("DocumentRef.")
        })
        && native_register_defaults_profile(node, |profile| match profile {
            (Some("RecorderSubordinate"), Some("RecorderPosition"), Some("false")) => true,
            (Some("RecorderSubordinate"), Some("Nonperiodical" | "Second"), Some("false")) => {
                count == 1
            }
            _ => false,
        })
}

fn native_catalog_enum_resource_profile(
    node: Node<'_, '_>,
    request: &CreateRequest,
    types: &super::types::ValidatedTypes<'_>,
) -> bool {
    if request.kind != CreationKind::Resource || !(2..=3).contains(&types.keys.len()) {
        return false;
    }
    let mut catalog = false;
    let mut enumeration = false;
    for key in &types.keys {
        if key.namespace.as_deref() != Some(CFG) {
            return false;
        }
        if key.name.starts_with("CatalogRef.") {
            catalog = true;
        } else if key.name.starts_with("EnumRef.") {
            enumeration = true;
        } else {
            return false;
        }
    }
    catalog
        && enumeration
        && native_register_defaults_profile(node, |profile| {
            matches!(
                profile,
                (
                    Some("RecorderSubordinate"),
                    Some("Nonperiodical" | "RecorderPosition"),
                    Some("false")
                )
            )
        })
}

fn native_position_account_types(types: &super::types::ValidatedTypes<'_>) -> bool {
    let chart = |key: &PropertyKey| {
        key.namespace.as_deref() == Some(CFG) && key.name.starts_with("ChartOfAccountsRef.")
    };
    let catalog = |key: &PropertyKey| {
        key.namespace.as_deref() == Some(CFG) && key.name.starts_with("CatalogRef.")
    };
    match types.keys.as_slice() {
        [key] => chart(key),
        [first, second] => (catalog(first) && chart(second)) || (chart(first) && catalog(second)),
        _ => false,
    }
}

fn native_position_account_resource_profile(
    node: Node<'_, '_>,
    request: &CreateRequest,
    types: &super::types::ValidatedTypes<'_>,
) -> bool {
    request.kind == CreationKind::Resource
        && native_position_account_types(types)
        && native_register_defaults_profile(node, |profile| {
            matches!(
                profile,
                (
                    Some("RecorderSubordinate"),
                    Some("RecorderPosition"),
                    Some("false")
                )
            )
        })
}

fn native_position_number_profile(
    node: Node<'_, '_>,
    request: &CreateRequest,
    types: &super::types::ValidatedTypes<'_>,
) -> bool {
    request.kind == CreationKind::Resource
        && types.keys.len() == 2
        && types
            .keys
            .iter()
            .any(|key| key.namespace.as_deref() == Some(XS) && key.name == "decimal")
        && types
            .keys
            .iter()
            .any(|key| key.namespace.as_deref() == Some(CFG) && key.name.starts_with("CatalogRef."))
        && native_register_defaults_profile(node, |profile| {
            matches!(
                profile,
                (
                    Some("RecorderSubordinate"),
                    Some("RecorderPosition"),
                    Some("false")
                )
            )
        })
}

fn native_register_defaults_profile(
    node: Node<'_, '_>,
    admitted: impl FnOnce((Option<&str>, Option<&str>, Option<&str>)) -> bool,
) -> bool {
    node.has_tag_name((MD, "InformationRegister"))
        && node
            .children()
            .find(|child| child.has_tag_name((MD, "Properties")))
            .is_some_and(|properties| {
                let property = |name| {
                    let mut matches = properties
                        .children()
                        .filter(|child| child.has_tag_name((MD, name)));
                    let value = matches.next()?.text()?;
                    matches.next().is_none().then_some(value)
                };
                admitted((
                    property("WriteMode"),
                    property("InformationRegisterPeriodicity"),
                    property("MainFilterOnPeriod"),
                )) && ["EnableTotalsSliceFirst", "EnableTotalsSliceLast"]
                    .iter()
                    .all(|name| property(*name) == Some("false"))
            })
}

fn tabular_owner_kind(node: Node<'_, '_>) -> Option<MetadataKind> {
    node.parent_element()
        .and_then(|parent| parent.parent_element())
        .and_then(|parent| MetadataKind::from_xml_tag(parent.tag_name().name()).ok())
}

fn validate_owner(
    node: Node<'_, '_>,
    kind: MetadataKind,
    prepared: &PreparedCreate,
) -> Result<(), CreationError> {
    if !super::kinds_for_owner(kind).contains(&prepared.request.kind) {
        return Err(CreationError::UnsupportedOwner(kind));
    }
    if kind == MetadataKind::TabularSection {
        let parent = tabular_owner_kind(node);
        if !parent
            .is_some_and(|kind| super::kinds_for_owner(kind).contains(&CreationKind::TablePart))
        {
            return Err(CreationError::UnsupportedOwner(kind));
        }
    }
    let properties: Vec<_> = node
        .children()
        .filter(|child| child.has_tag_name((MD, "Properties")))
        .collect();
    if properties.len() != 1
        || node
            .children()
            .filter(|child| child.has_tag_name((MD, "ChildObjects")))
            .count()
            > 1
        || properties[0].children().any(|child| {
            child.has_tag_name((MD, "ObjectBelonging")) && child.text() == Some("Adopted")
        })
    {
        return Err(EditError::UnsupportedValue.into());
    }
    Ok(())
}

fn validate_text(prepared: &PreparedCreate) -> Result<(), CreationError> {
    let request = &prepared.request;
    if request.comment.len() > 1_048_576 || request.synonyms.len() > 128 {
        return Err(CreationError::Invalid {
            field: "comment",
            reason: "too_large",
        });
    }
    escape_xml(&request.comment)?;
    let mut languages = BTreeSet::new();
    for synonym in &request.synonyms {
        if synonym.language.is_empty()
            || synonym.language.len() > 32
            || !synonym
                .language
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
            || !languages.insert(synonym.language.to_ascii_lowercase())
            || synonym.content.len() > 1_048_576
        {
            return Err(CreationError::Invalid {
                field: "synonyms",
                reason: "invalid_language_or_duplicate",
            });
        }
        escape_xml(&synonym.content)?;
    }
    Ok(())
}

fn validate_name_context(
    owner: Node<'_, '_>,
    kind: MetadataKind,
    name: &str,
    id: &ObjectId,
) -> Result<(), CreationError> {
    if owner
        .children()
        .filter(|child| child.has_tag_name((MD, "ChildObjects")))
        .flat_map(|children| children.children())
        .filter(|child| {
            child.tag_name().namespace() == Some(MD)
                && MetadataKind::from_xml_tag(child.tag_name().name()).is_ok_and(is_owner_field)
        })
        .map(|child| {
            // Reserve names for inline fields and for declarations by reference.
            child
                .children()
                .find(|node| node.has_tag_name((MD, "Properties")))
                .and_then(|properties| {
                    properties
                        .children()
                        .find(|node| node.has_tag_name((MD, "Name")))
                })
                .unwrap_or(child)
        })
        .filter_map(metadata_parser::simple_text)
        .any(|other| same_name(other.trim(), name))
    {
        return Err(CreationError::Collision(id.clone()));
    }
    validate_standard_child_name(owner.tag_name().name(), kind, name).map_err(CreationError::Name)
}

/// Insert adjacent to existing metadata peers; opaque nodes and whitespace retain their exact bytes.
fn insert(
    input: &str,
    container: Node<'_, '_>,
    fragment: &str,
    missing_group: bool,
    kind: CreationKind,
) -> Result<Replacement, EditError> {
    if container
        .children()
        .any(|child| child.is_text() && child.text().is_some_and(|text| !text.trim().is_empty()))
    {
        return Err(EditError::UnsupportedValue);
    }
    let tag = kind.metadata_kind().designer_tag();
    // The first accumulation attribute includes a leading newline after
    // the resource. Later attributes follow their last peer instead.
    let after_resource = kind == CreationKind::Attribute
        && container
            .parent_element()
            .is_some_and(|owner| owner.has_tag_name((MD, "AccumulationRegister")));
    let last = (!missing_group)
        .then(|| {
            container.children().rfind(|child| {
                child.has_tag_name((MD, tag))
                    || (after_resource && child.has_tag_name((MD, "Resource")))
            })
        })
        .flatten();
    let anchor = last.or_else(|| {
        let kind_position = match kind {
            CreationKind::Attribute => 0,
            CreationKind::TablePart | CreationKind::Resource | CreationKind::Dimension => 1,
        };
        (!missing_group)
            .then(|| {
                container.children().find(|child| {
                    child.tag_name().namespace() == Some(MD)
                        && match child.tag_name().name() {
                            "TabularSection" => kind_position < 1,
                            "Attribute" => kind == CreationKind::Resource,
                            "Dimension" => {
                                matches!(kind, CreationKind::Resource | CreationKind::Attribute)
                            }
                            "Form" | "Template" | "Command" => true,
                            _ => false,
                        }
                })
            })
            .flatten()
    });
    if let Some(anchor) = anchor {
        let after = last.is_some();
        let at = if after {
            anchor.range().end
        } else {
            anchor.range().start
        };
        let separator = indentation(input, anchor.range().start).map_or_default(|indent| {
            format!(
                "{}{indent}",
                crate::project::metadata_edit::types::newline(input)
            )
        });
        return Ok(Replacement {
            range: at..at,
            text: if after {
                format!("{separator}{fragment}")
            } else {
                format!("{fragment}{separator}")
            },
        });
    }
    append(input, container, fragment)
}

fn append(input: &str, container: Node<'_, '_>, fragment: &str) -> Result<Replacement, EditError> {
    let range = container.range();
    let raw = &input[range.clone()];
    let layout = render::Layout::for_owner(input, container);
    let separator = layout.child_separator();
    let trailing = layout.parent_separator();
    if let Some(open) = raw.strip_suffix("/>") {
        let name = open
            .strip_prefix('<')
            .and_then(|open| open.split_whitespace().next())
            .ok_or(EditError::InvalidXml)?;
        return Ok(Replacement {
            range: range.end - 2..range.end,
            text: format!(">{separator}{fragment}{trailing}</{name}>"),
        });
    }
    let closing = raw.rfind("</").ok_or(EditError::InvalidXml)? + range.start;
    let mut at = closing;
    if let Some(indent) = indentation(input, closing) {
        at -= indent.len();
        if input[..at].ends_with("\r\n") {
            at -= 2;
        } else if input[..at].ends_with(['\r', '\n']) {
            at -= 1;
        }
    }
    let trailing = if at < closing {
        String::new()
    } else {
        trailing
    };
    Ok(Replacement {
        range: at..at,
        text: format!("{separator}{fragment}{trailing}"),
    })
}
