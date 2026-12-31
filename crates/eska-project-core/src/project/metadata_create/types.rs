//! Type qualifiers are validated before native XML can silently normalize unsupported values.

use std::collections::BTreeSet;

use super::{
    CreateRequest, CreateType, CreationError, CreationKind, CreationReference, capabilities,
};
use crate::project::metadata_model::{MetadataKind, PropertyKey};

#[derive(Default)]
pub(super) struct ValidatedTypes<'a> {
    pub keys: Vec<PropertyKey>,
    pub native_fill_check: bool,
    pub indexing_reference: Option<&'a CreationReference>,
}

/// Only combinations verified by native Designer XML 2.20 round-trips are included.
/// A named type enters the reference choices only after its profile and target are checked.
fn native_fill_check_types(
    owner: MetadataKind,
    types: &[CreateType],
    references: &[MetadataKind],
) -> bool {
    use MetadataKind::{Catalog, DefinedType, Document, Enum};
    match (types, references) {
        ([_], [] | [Catalog | Document | Enum | DefinedType])
        | ([_, _], [Catalog, Document | Enum] | [Document | Enum, Catalog]) => true,
        // Only the verified register profile admits this direct reference.
        ([_], [MetadataKind::ChartOfCharacteristicTypes]) => {
            owner == MetadataKind::InformationRegister
        }
        ([_, _], [Catalog | Enum]) => types
            .iter()
            .any(|value| matches!(value, CreateType::String { fixed: false, .. })),
        _ => false,
    }
}

pub(super) fn validate<'a>(
    owner: MetadataKind,
    request: &CreateRequest,
    references: &'a [CreationReference],
    max_types: usize,
) -> Result<ValidatedTypes<'a>, CreationError> {
    if request.kind == CreationKind::TablePart {
        return if request.types.is_empty() {
            Ok(ValidatedTypes::default())
        } else {
            Err(invalid("not_applicable"))
        };
    }
    if request.types.is_empty() || request.types.len() > max_types {
        return Err(invalid("required_or_too_many"));
    }
    let limits = capabilities().limits;
    let mut keys = Vec::with_capacity(request.types.len());
    let mut reference_kinds = Vec::new();
    let mut indexing_reference = None;
    let mut unique = BTreeSet::new();
    for value in &request.types {
        let name = match value {
            CreateType::String { length, fixed } => {
                if *length > limits.string_length_max
                    || (*fixed
                        && (*length < limits.string_fixed_length_min
                            || *length > limits.string_fixed_length_max))
                {
                    return Err(invalid("string_length"));
                }
                "string"
            }
            CreateType::Number {
                digits,
                fraction_digits,
                ..
            } => {
                if *digits < limits.number_digits_min
                    || *digits > limits.number_digits_max
                    || fraction_digits > digits
                {
                    return Err(invalid("number_qualifiers"));
                }
                "decimal"
            }
            CreateType::Boolean {} => "boolean",
            CreateType::Date { .. } => "dateTime",
            CreateType::Uuid {} => "UUID",
            CreateType::ValueStorage {} => "ValueStorage",
            CreateType::Reference { object } | CreateType::CharacteristicValue { object } => {
                let domain = matches!(value, CreateType::CharacteristicValue { .. });
                let reference = references
                    .iter()
                    .find(|reference| {
                        &reference.object == object && reference.characteristic_value() == domain
                    })
                    .ok_or_else(|| invalid("unknown_reference"))?;
                if domain && request.types.len() != 1 {
                    return Err(invalid("unsupported_type"));
                }
                if !unique.insert((reference.key.namespace.clone(), reference.key.name.clone())) {
                    return Err(invalid("duplicate"));
                }
                if request.types.len() == 1
                    && matches!(
                        reference.kind,
                        MetadataKind::Catalog | MetadataKind::Document | MetadataKind::Enum
                    )
                {
                    indexing_reference = Some(reference);
                }
                keys.push(reference.key.clone());
                // Fill-check rules apply to at most two direct types.
                if request.types.len() <= 2 {
                    reference_kinds.push(reference.kind);
                }
                continue;
            }
        };
        let key = PropertyKey {
            namespace: Some(
                if value.special_core_name().is_some() {
                    super::CORE
                } else {
                    super::XS
                }
                .to_owned(),
            ),
            name: name.to_owned(),
        };
        if !unique.insert((key.namespace.clone(), key.name.clone())) {
            return Err(invalid("duplicate"));
        }
        keys.push(key);
    }
    Ok(ValidatedTypes {
        keys,
        native_fill_check: native_fill_check_types(owner, &request.types, &reference_kinds),
        indexing_reference,
    })
}

const fn invalid(reason: &'static str) -> CreationError {
    CreationError::Invalid {
        field: "types",
        reason,
    }
}
