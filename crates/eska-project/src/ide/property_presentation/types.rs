//! Compact type descriptions are emitted only when every field has known semantics.

use super::{CFG, CORE, MD, Presenter, PropertyView, XS, plain_record, text, unique_index};
use eska_presentation::localization::LocalizationValue;
use eska_project_core::project::{
    metadata_model::{
        MetadataKind, MetadataProperty, MetadataValue, ObjectId, PropertyKey,
        type_description::{Qualifier, TypeDescription},
    },
    metadata_parser::LocatedProperty,
    metadata_workspace::{EventSourceMember, ModuleMethodMember},
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Form property records reuse the same generated-type vocabulary as metadata properties.
pub(in crate::ide) fn qualified_type_caption(
    locale: &eska_presentation::localization::Localizer,
    key: &PropertyKey,
) -> Option<String> {
    if key.namespace.as_deref() != Some(CFG) {
        return None;
    }
    let (prefix, name) = key.name.split_once('.')?;
    if name.is_empty() {
        return None;
    }
    let category = type_category(locale, prefix)?;
    Some(format!("{category}: {name}"))
}

pub(in crate::ide) fn type_category(
    locale: &eska_presentation::localization::Localizer,
    prefix: &str,
) -> Option<String> {
    let (tag, role) = generated_type(prefix)?;
    let kind = MetadataKind::from_xml_tag(tag).ok()?;
    let category = locale.text(&format!("platform-kind-{}", kind.as_str()));
    let category = if let Some(role) = role {
        locale.format(
            "platform-presentation-type-category",
            &[
                ("category", LocalizationValue::Text(&category)),
                (
                    "role",
                    LocalizationValue::Text(&locale.text(&format!("platform-type-role-{role}"))),
                ),
            ],
        )
    } else {
        category
    };
    Some(category)
}

impl Presenter<'_> {
    /// Event source and method selectors share one verified owner and never execute BSL.
    pub(super) fn annotate_module_methods(
        &mut self,
        id: &ObjectId,
        fields: &[LocatedProperty],
        values: &mut [Value],
    ) {
        let source = unique_index(fields, "Source")
            .and_then(|index| plain_record(&fields[index].property).map(|rows| (index, rows)));
        let labels = self.labels;
        let mut items = Vec::new();
        let mut categories = BTreeMap::<String, Value>::new();
        self.project.module_method_members(id, fields, |entry| {
            let member = match entry {
                ModuleMethodMember::Method { name, module } => {
                    if let Some(value) = module.index.and_then(|index| values.get_mut(index))
                        && let Some(mut result) = super::references::member_reference(&module, labels.caption("platform-presentation-procedure"))
                    {
                        result["detail"] = result["caption"].clone();
                        result["caption"] = json!({"ru-RU":name,"en-US":name});
                        value["presentation"] = result;
                    }
                    return;
                }
                ModuleMethodMember::Source { property, member } => {
                    if source.is_none_or(|(index, _)| index != property) {
                        return;
                    }
                    member
                }
            };
            let (index, item) = match member {
                EventSourceMember::Family { index, kind, family } => {
                    let role = generated_type(family).and_then(|(_, role)| role)
                        .or_else(|| (family == "RecalculationRecordSet").then_some("record-set"));
                    let mut item = json!({"caption":labels.caption(&format!("platform-type-set-{}", kind.designer_tag()))});
                    if let Some(role) = role {
                        item["category"] = labels.caption(&format!("platform-type-role-{role}"));
                    }
                    (index, item)
                }
                EventSourceMember::Named { family, member } => {
                    let (Some(index), kind) = (member.index, member.kind) else { return };
                    if !categories.contains_key(family) {
                        let caption = |locale: &eska_presentation::localization::Localizer| {
                            type_category(locale, family).unwrap_or_else(|| locale.text(&format!("platform-kind-{}", kind.as_str())))
                        };
                        let value = json!({"ru-RU":caption(&labels.ru),"en-US":caption(&labels.en)});
                        categories.insert(family.to_owned(), value);
                    }
                    let Some(category) = categories.get(family).cloned() else { return };
                    let Some(item) = super::references::member_reference(&member, category) else { return };
                    (index, item)
                }
            };
            if items.is_empty() {
                if let Some((_, rows)) = source {
                    items.resize(rows.len(), Value::Null);
                } else { return; }
            }
            if let Some(value) = items.get_mut(index) {
                *value = item;
            }
        });
        if let Some((index, rows)) = source
            && items.len() == rows.len()
            && !items.is_empty()
            && items.iter().all(|item| !item.is_null())
        {
            values[index]["presentation"] = json!({"kind":"types"});
            values[index]["presentation"]["items"] = Value::Array(items);
        }
    }

    /// Collapse the XML Type wrapper only if no unknown qualifiers or children would disappear.
    pub(super) fn types(
        &mut self,
        field: &MetadataProperty,
        declaration: Option<PropertyView>,
    ) -> Option<Value> {
        if !matches!(
            field.key.namespace.as_deref(),
            Some(MD | CORE | "http://v8.1c.ru/8.3/xcf/predef")
        ) || !matches!(
            field.key.name.as_str(),
            "Type" | "TypeDescription" | "CommandParameterType" | "Source"
        ) {
            return None;
        }
        let description = TypeDescription::parse(field)?;
        let structured = declaration.is_some() && description.complete;
        // Unqualified lists can name many unrelated objects. Only the IDE needs those targets.
        if matches!(declaration, Some(PropertyView::Inspect)) && !structured {
            return None;
        }
        let mut items = Vec::new();
        for key in description.members {
            items.push(self.described_item(field, key, &description.qualifiers, structured)?);
        }
        Some(json!({"kind":"types","items":items}))
    }

    fn described_item(
        &mut self,
        field: &MetadataProperty,
        key: &PropertyKey,
        qualifiers: &BTreeMap<&'static str, Qualifier<'_>>,
        structured: bool,
    ) -> Option<Value> {
        let mut item = self.type_item(key)?;
        if key.namespace.as_deref() == Some(XS)
            && let Some(qualifier) = qualifiers.get(key.name.as_str())
        {
            item["detail"] = self.qualifier_caption(field, qualifier.field)?;
            if structured {
                item["constraints"] = json!(qualifier.constraints);
            }
        }
        Some(item)
    }

    /// For a checked named declaration, build primitive rows without resolving
    /// any reference through the generic cache. The verified selector later fills
    /// the named slots, so malformed declarations never expose partial links.
    pub(super) fn declared_type_items(
        &mut self,
        field: &MetadataProperty,
    ) -> Option<(usize, Vec<Value>)> {
        let MetadataValue::Record(rows) = &field.value else {
            return None;
        };
        if rows.iter().all(|row| matches!(&row.value, MetadataValue::QualifiedText { key, .. } if key.namespace.as_deref() == Some(CFG))) {
            return Some((rows.len(), Vec::new()));
        }
        let description = TypeDescription::parse(field)?;
        if !description.complete {
            return None;
        }
        let count = description.members.len();
        let items = description
            .members
            .iter()
            .map(|key| {
                if key.namespace.as_deref() == Some(CFG) {
                    Some(Value::Null)
                } else if key.namespace.as_deref() == Some(XS) {
                    self.described_item(field, key, &description.qualifiers, true)
                } else {
                    None
                }
            })
            .collect::<Option<Vec<_>>>()?;
        Some((count, items))
    }

    /// Built-ins use their namespace; generated configuration types retain their exact identity.
    fn type_item(&mut self, key: &PropertyKey) -> Option<Value> {
        if let (Some(ru), Some(en)) = (
            self.labels.ru.type_caption(key),
            self.labels.en.type_caption(key),
        ) {
            return Some(json!({"caption":{"ru-RU":ru,"en-US":en}}));
        }
        if key.namespace.as_deref() != Some(CFG) {
            return None;
        }
        if !key.name.contains('.') {
            return self.type_set(&key.name);
        }
        let (prefix, name) = key.name.split_once('.')?;
        if name.is_empty() || name.contains('.') || name.chars().any(char::is_whitespace) {
            return None;
        }
        let (tag, role) = generated_type(prefix)?;
        let kind = MetadataKind::from_xml_tag(tag).ok()?;
        let mut reference = self.resolved_reference(&format!("{tag}.{name}"), &[(kind, name)])?;
        if let Some(role) = role {
            let category = reference["category"].clone();
            reference["category"] = self.localized(|locale| {
                locale.format(
                    "platform-presentation-type-category",
                    &[
                        (
                            "category",
                            LocalizationValue::Text(
                                category[locale.locale().as_str()].as_str().unwrap_or(tag),
                            ),
                        ),
                        (
                            "role",
                            LocalizationValue::Text(
                                &locale.text(&format!("platform-type-role-{role}")),
                            ),
                        ),
                    ],
                )
            });
        }
        Some(reference)
    }

    /// Generic type sets describe a family; they are not a link to one arbitrary object.
    fn type_set(&self, name: &str) -> Option<Value> {
        if name == "BusinessProcessRoutePointRef" {
            return Some(
                json!({"caption": self.caption("platform-type-set-BusinessProcessRoutePointRef")}),
            );
        }
        if matches!(name, "AnyRef" | "AnyIBRef") {
            return Some(json!({"caption": self.caption(&format!("platform-type-set-{name}"))}));
        }
        let (tag, role) = generated_type(name)?;
        if !matches!(role, Some("reference" | "object")) {
            return None;
        }
        Some(
            json!({"caption":self.caption(&format!("platform-type-set-{tag}")),
            "category":self.caption(&format!("platform-type-role-{}", role?))}),
        )
    }

    /// Keep every supported constraint beside its primitive type in the original order.
    fn qualifier_caption(
        &self,
        root: &MetadataProperty,
        qualifier: &MetadataProperty,
    ) -> Option<Value> {
        let MetadataValue::Record(fields) = &qualifier.value else {
            return None;
        };
        let captions = |locale: &eska_presentation::localization::Localizer| -> Option<String> {
            fields
                .iter()
                .map(|field| {
                    let name = locale.property_caption(None, &field.key)?;
                    let raw = text(&field.value)?;
                    let value = locale
                        .property_value_caption(
                            MetadataKind::Attribute,
                            &root.key,
                            &[&root.key, &qualifier.key],
                            &field.key,
                            raw,
                        )
                        .unwrap_or_else(|| raw.to_owned());
                    Some(locale.format(
                        "platform-presentation-constraint",
                        &[
                            ("name", LocalizationValue::Text(&name)),
                            ("value", LocalizationValue::Text(&value)),
                        ],
                    ))
                })
                .collect::<Option<Vec<_>>>()
                .map(|values| values.join(" · "))
        };
        Some(json!({"ru-RU":captions(&self.labels.ru)?,"en-US":captions(&self.labels.en)?}))
    }
}

/// Generated type families differ from metadata kinds; only audited platform names are mapped.
fn generated_type(prefix: &str) -> Option<(&str, Option<&str>)> {
    if prefix == "ConstantValueManager" {
        return Some(("Constant", Some("value-manager")));
    }
    if prefix == "BusinessProcessRoutePointRef" {
        return Some(("BusinessProcess", Some("route-point-reference")));
    }
    if prefix == "Characteristic" {
        return Some(("ChartOfCharacteristicTypes", Some("characteristic")));
    }
    if prefix == "DefinedType" {
        return Some(("DefinedType", None));
    }
    for (suffix, role) in [
        ("Ref", "reference"),
        ("Object", "object"),
        ("Manager", "manager"),
        ("RecordSet", "record-set"),
        ("RecordKey", "record-key"),
        ("List", "list"),
    ] {
        if let Some(tag) = prefix.strip_suffix(suffix) {
            let reference_family = matches!(
                tag,
                "Catalog"
                    | "Document"
                    | "Enum"
                    | "ChartOfAccounts"
                    | "ChartOfCalculationTypes"
                    | "ChartOfCharacteristicTypes"
                    | "ExchangePlan"
                    | "BusinessProcess"
                    | "Task"
            );
            let register_family = matches!(
                tag,
                "InformationRegister"
                    | "AccumulationRegister"
                    | "AccountingRegister"
                    | "CalculationRegister"
            );
            let allowed = match suffix {
                "Ref" => reference_family,
                "Object" => {
                    (reference_family && tag != "Enum") || matches!(tag, "Report" | "DataProcessor")
                }
                "RecordSet" => register_family || tag == "Sequence",
                "RecordKey" => register_family,
                "Manager" => {
                    reference_family
                        || register_family
                        || matches!(
                            tag,
                            "Report"
                                | "DataProcessor"
                                | "Constant"
                                | "Sequence"
                                | "DocumentJournal"
                                | "FilterCriterion"
                                | "SettingsStorage"
                                | "IntegrationService"
                        )
                }
                "List" => {
                    reference_family
                        || register_family
                        || matches!(tag, "DocumentJournal" | "FilterCriterion")
                }
                _ => false,
            };
            return allowed.then_some((tag, Some(role)));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::{CORE, MD, TypeDescription, XS};
    use crate::ide::property_presentation::declared_type_index;
    use eska_project_core::project::{
        metadata_model::MetadataKind,
        metadata_parser::{PropertiesMode, parse},
    };

    fn has_constraints(owner: MetadataKind, source: &str) -> bool {
        let xml = format!(
            r#"<MetaDataObject xmlns="{MD}" xmlns:v="{CORE}" xmlns:s="{XS}"
            xmlns:q="{XS}" xmlns:f="urn:foreign"><DefinedType uuid="test">
            <Properties><Name>Example</Name>{source}</Properties></DefinedType></MetaDataObject>"#
        );
        let parsed = parse(&xml, None, PropertiesMode::All).unwrap();
        let properties = parsed.objects[0].properties.as_ref().unwrap();
        declared_type_index(owner, properties)
            .and_then(|index| TypeDescription::parse(&properties[index].property))
            .is_some_and(|description| description.complete)
    }

    #[test]
    fn type_constraints_require_one_direct_declaration_and_unambiguous_groups() {
        let member = "<v:Type>s:decimal</v:Type>";
        let group = "<v:NumberQualifiers><v:Digits>15</v:Digits><v:FractionDigits>2</v:FractionDigits><v:AllowedSign>Any</v:AllowedSign></v:NumberQualifiers>";
        let valid = format!("<Type>{member}{group}</Type>");
        let supported = |xml: &str| has_constraints(MetadataKind::DefinedType, xml);
        assert!(supported(&valid));
        assert!(!has_constraints(MetadataKind::Document, &valid));
        for malformed in [
            format!("{valid}{valid}"),
            format!("<Other>{valid}</Other>"),
            format!("<Type>{member}{group}{group}</Type>"),
            format!("<Type>{group}{member}</Type>"),
            format!("<Type>{member}<v:Type>q:decimal</v:Type>{group}</Type>"),
            valid.replace("<Type>", "<Type extra='1'>"),
            valid.replace("v:Type", "v:TypeSet"),
            valid.replace("s:decimal", "s:string"),
            valid.replace("s:decimal", "f:decimal"),
            valid.replace("s:decimal", "undeclared:decimal"),
            valid.replace("v:NumberQualifiers", "f:NumberQualifiers"),
            valid.replace("v:Digits", "f:Digits"),
            valid.replace("<v:Digits>", "<v:Digits extra='1'>"),
            valid.replace("<v:Digits>", "<v:Digits>5</v:Digits><v:Digits>"),
            valid.replace("<v:Digits>", "<v:Future/><v:Digits>"),
            valid.replace("<v:Digits>15</v:Digits>", ""),
            valid.replace(">15<", ">0<"),
            valid.replace(">15<", ">39<"),
            valid.replace(">2<", ">16<"),
            valid.replace(">2<", ">-1<"),
            valid.replace(">Any<", ">Other<"),
        ] {
            assert!(!supported(&malformed), "{malformed}");
        }
    }

    #[test]
    fn type_constraints_preserve_zero_and_do_not_infer_missing_values() {
        let string = "<Type><v:Type>s:string</v:Type><v:StringQualifiers><v:Length>0</v:Length><v:AllowedLength>Variable</v:AllowedLength></v:StringQualifiers></Type>";
        let date = "<Type><v:Type>s:dateTime</v:Type><v:DateQualifiers><v:DateFractions>Date</v:DateFractions></v:DateQualifiers></Type>";
        let supported = |xml: &str| has_constraints(MetadataKind::Constant, xml);
        assert!(supported(string));
        assert!(supported(date));
        for malformed in [
            string.replace(">0<", ">-1<"),
            string.replace(">0<", ">4294967296<"),
            string.replace("Variable", "Unknown"),
            string.replace("<v:AllowedLength>Variable</v:AllowedLength>", ""),
            date.replace(">Date<", ">Unknown<"),
            date.replace("<v:DateFractions>Date</v:DateFractions>", ""),
            date.replace("v:DateFractions", "f:DateFractions"),
        ] {
            assert!(!supported(&malformed), "{malformed}");
        }
    }
}
