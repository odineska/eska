//! Resolve style references and partial font overrides without coupling the model to browser CSS.

use serde::Serialize;
use std::collections::HashMap;

use super::{
    FormDocument, FormReference, FormResource, PropertySource, ReferenceSlot, SourcedProperty,
    references,
};
use crate::project::metadata_model::{MetadataKind, MetadataProperty, MetadataValue, PropertyKey};

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedFont {
    pub face: Option<String>,
    pub points: f64,
    pub weight: u16,
    pub italic: bool,
    pub underline: bool,
    pub strikeout: bool,
    pub origins: Vec<PropertySource>,
}
impl Default for ResolvedFont {
    fn default() -> Self {
        Self {
            face: None,
            points: 10.0,
            weight: 400,
            italic: false,
            underline: false,
            strikeout: false,
            origins: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
pub enum ResolvedColor {
    Rgb(String),
    Role(String),
    Web(String),
    System(String),
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppearanceDiagnostic {
    pub code: &'static str,
    pub origin: PropertySource,
    pub target: Option<PropertyKey>,
}

pub(super) struct Appearance<'a> {
    documents: &'a [FormDocument],
    resources: &'a [FormResource],
    active_style: Option<String>,
    index: Option<AppearanceIndex<'a>>,
    pub diagnostics: Vec<AppearanceDiagnostic>,
}

struct AppearanceIndex<'a> {
    items: HashMap<&'a str, SourcedProperty>,
    references: HashMap<(&'a str, usize, usize, bool), &'a PropertyKey>,
    styles: HashMap<&'a str, &'a SourcedProperty>,
}
impl<'a> Appearance<'a> {
    pub fn new(documents: &'a [FormDocument], resources: &'a [FormResource]) -> Self {
        let active_style = resources
            .iter()
            .rev()
            .find_map(|resource| {
                resource
                    .descriptor
                    .objects
                    .iter()
                    .filter(|object| object.metadata.kind() == MetadataKind::Configuration)
                    .find_map(|object| {
                        object
                            .properties
                            .as_ref()?
                            .iter()
                            .find(|value| value.property.key.name == "DefaultStyle")
                    })
            })
            .and_then(|value| text(&value.property.value))
            .and_then(|value| value.strip_prefix("Style."))
            .map(str::to_owned);
        Self {
            documents,
            resources,
            active_style,
            index: None,
            diagnostics: Vec::new(),
        }
    }

    /// Catalogs resolve every declaration; previews usually touch only a small subset.
    pub(super) fn indexed(resources: &'a [FormResource]) -> Self {
        let mut result = Self::new(&[], resources);
        let mut definitions = HashMap::new();
        let mut items = HashMap::new();
        let mut references = HashMap::new();
        let mut styles = HashMap::new();
        let mut layer_styles = HashMap::new();
        for resource in resources {
            for reference in &resource.references {
                references.insert(
                    (
                        resource.source.as_str(),
                        reference.range.start,
                        reference.range.end,
                        reference.slot == ReferenceSlot::Text,
                    ),
                    &reference.target,
                );
            }
            for object in &resource.descriptor.objects {
                if object.metadata.kind() == MetadataKind::StyleItem {
                    let name = object.metadata.name();
                    definitions
                        .entry(name)
                        .or_insert(resource.layer_source.as_str());
                    if let Some(value) = object.properties.as_ref().and_then(|properties| {
                        properties
                            .iter()
                            .find(|value| value.property.key.name == "Value")
                    }) {
                        items.insert(
                            name,
                            SourcedProperty {
                                origin: PropertySource {
                                    source: resource.source.clone(),
                                    range: value.range.clone(),
                                },
                                property: value.property.clone(),
                            },
                        );
                    }
                }
            }
            if let Some(style) = &resource.style {
                for reference in &style.references {
                    references.insert(
                        (
                            style.source.as_str(),
                            reference.range.start,
                            reference.range.end,
                            reference.slot == ReferenceSlot::Text,
                        ),
                        &reference.target,
                    );
                }
                if resource.descriptor.objects.iter().any(|object| {
                    object.metadata.kind() == MetadataKind::Style
                        && Some(object.metadata.name()) == result.active_style.as_deref()
                }) {
                    for item in &style.items {
                        styles.insert(item.name.as_str(), &item.value);
                        layer_styles.insert(
                            (resource.layer_source.as_str(), item.name.as_str()),
                            &item.value,
                        );
                    }
                }
            }
        }
        for (name, layer) in definitions {
            if let Some(value) = layer_styles.get(&(layer, format!("StyleItem.{name}").as_str())) {
                items.insert(name, (*value).clone());
            }
        }
        result.index = Some(AppearanceIndex {
            items,
            references,
            styles,
        });
        result
    }

    pub fn font(&mut self, property: Option<&SourcedProperty>, role: &str) -> ResolvedFont {
        let mut visited = Vec::new();
        // An explicit platform font starts at 8pt. Taxi's absent Font is
        // a separate 10pt role, with contextual bold for default buttons.
        property.map_or_else(
            || Self::automatic_font(role),
            |property| {
                self.resolve_font(
                    property,
                    ResolvedFont {
                        points: 8.0,
                        ..ResolvedFont::default()
                    },
                    role == "PrimaryButtonFont",
                    &mut visited,
                )
            },
        )
    }
    pub fn color(&mut self, property: Option<&SourcedProperty>, role: &str) -> ResolvedColor {
        let mut visited = Vec::new();
        if let Some(property) = property {
            return self.resolve_color(property, role, &mut visited);
        }
        self.default_color(role, &mut visited)
    }
    pub(super) fn item_color(&mut self, name: &str) -> Option<ResolvedColor> {
        let target = PropertyKey {
            namespace: Some(references::CONFIG.into()),
            name: format!("StyleItem.{name}"),
        };
        let property = self.item(&target)?;
        let diagnostics = self.diagnostics.len();
        let color = self.resolve_color(&property, "", &mut vec![target]);
        if self.diagnostics.len() != diagnostics
            || matches!(&color, ResolvedColor::Role(role) if role.is_empty())
        {
            return None;
        }
        Some(color)
    }
    fn default_color(&mut self, role: &str, visited: &mut Vec<PropertyKey>) -> ResolvedColor {
        let selected = match role {
            "GroupTitleTextColor" => "AccentColor",
            role if modern_color_role(role) => role,
            _ => return ResolvedColor::Role(role.into()),
        };
        if let Some(property) = self.style_property(selected, None) {
            if text(&property.property.value)
                .is_none_or(|value| value.is_empty() || value == "Auto")
            {
                return ResolvedColor::Role(role.into());
            }
            return self.resolve_color(&property, role, visited);
        }
        ResolvedColor::Role(role.into())
    }
    fn automatic_font(role: &str) -> ResolvedFont {
        let points = match role {
            "SmallTextFont" => 8.0,
            "LargeTextFont" | "TitleFont" | "FormTitleFont" => 12.0,
            "ExtraLargeTextFont" => 14.0,
            _ => 10.0,
        };
        ResolvedFont {
            points,
            weight: if role == "PrimaryButtonFont" {
                700
            } else {
                400
            },
            ..ResolvedFont::default()
        }
    }
    fn refs(&self, source: &str) -> &[FormReference] {
        self.documents
            .iter()
            .find(|document| document.source == source)
            .map(|document| document.references.as_slice())
            .or_else(|| {
                self.resources
                    .iter()
                    .find(|resource| resource.source == source)
                    .map(|resource| resource.references.as_slice())
            })
            .or_else(|| {
                self.resources
                    .iter()
                    .filter_map(|resource| resource.style.as_ref())
                    .find(|style| style.source == source)
                    .map(|style| style.references.as_slice())
            })
            .unwrap_or_default()
    }
    fn target(&self, property: &SourcedProperty, slot: ReferenceSlot) -> Option<PropertyKey> {
        if let Some(index) = &self.index {
            return index
                .references
                .get(&(
                    property.origin.source.as_str(),
                    property.origin.range.start,
                    property.origin.range.end,
                    slot == ReferenceSlot::Text,
                ))
                .map(|target| (*target).clone());
        }
        self.refs(&property.origin.source)
            .iter()
            .find(|reference| reference.range == property.origin.range && reference.slot == slot)
            .map(|reference| reference.target.clone())
    }
    fn style_property(&self, name: &str, layer: Option<&str>) -> Option<SourcedProperty> {
        self.active_style.as_ref()?;
        if let Some(index) = &self.index {
            // Indexed item overrides already account for their defining layer.
            debug_assert!(layer.is_none());
            return index.styles.get(name).map(|value| (*value).clone());
        }
        self.resources.iter().rev().find_map(|resource| {
            if layer.is_some_and(|layer| resource.layer_source != layer) {
                return None;
            }
            if !resource.descriptor.objects.iter().any(|object| {
                object.metadata.kind() == MetadataKind::Style
                    && Some(object.metadata.name()) == self.active_style.as_deref()
            }) {
                return None;
            }
            resource
                .style
                .as_ref()?
                .items
                .iter()
                .find(|item| item.name == name)
                .map(|item| item.value.clone())
        })
    }
    fn item(&self, target: &PropertyKey) -> Option<SourcedProperty> {
        let name = target
            .name
            .strip_prefix("StyleItem.")
            .unwrap_or(&target.name);
        if let Some(index) = &self.index {
            return index.items.get(name).cloned();
        }
        let definition = self.resources.iter().find(|resource| {
            resource.descriptor.objects.iter().any(|object| {
                object.metadata.kind() == MetadataKind::StyleItem && object.metadata.name() == name
            })
        })?;
        // A borrowed item's Value can change in a later layer without moving the
        // item into that layer's common-style value table. Standard roles stay shared.
        if let Some(value) =
            self.style_property(&format!("StyleItem.{name}"), Some(&definition.layer_source))
        {
            return Some(value);
        }
        self.resources.iter().rev().find_map(|resource| {
            resource
                .descriptor
                .objects
                .iter()
                .find(|object| {
                    object.metadata.kind() == MetadataKind::StyleItem
                        && object.metadata.name() == name
                })
                .and_then(|object| {
                    object
                        .properties
                        .as_ref()?
                        .iter()
                        .find(|value| value.property.key.name == "Value")
                })
                .map(|value| SourcedProperty {
                    origin: PropertySource {
                        source: resource.source.clone(),
                        range: value.range.clone(),
                    },
                    property: value.property.clone(),
                })
        })
    }
    fn problem(
        &mut self,
        code: &'static str,
        property: &SourcedProperty,
        target: Option<PropertyKey>,
    ) {
        self.diagnostics.push(AppearanceDiagnostic {
            code,
            origin: property.origin.clone(),
            target,
        });
    }
    fn resolve_font(
        &mut self,
        property: &SourcedProperty,
        inherited: ResolvedFont,
        primary: bool,
        visited: &mut Vec<PropertyKey>,
    ) -> ResolvedFont {
        let mut result = inherited;
        if let Some(target) = self.target(property, ReferenceSlot::Ref) {
            if visited.contains(&target) || visited.len() >= 32 {
                self.problem("style_cycle", property, Some(target));
                return result;
            }
            visited.push(target.clone());
            match target.namespace.as_deref() {
                Some(namespace @ (references::CONFIG | references::STYLE)) => {
                    if namespace == references::STYLE
                        && let Some(mut font) = predefined_font(&target.name)
                    {
                        if primary && target.name == "NormalTextFont" {
                            font.weight = 700;
                        }
                        result = font;
                    } else if let Some(value) = self.item(&target) {
                        result = self.resolve_font(&value, result, primary, visited);
                    } else {
                        self.problem("style_missing", property, Some(target));
                    }
                }
                Some(references::SYSTEM_FONT) => {
                    result = ResolvedFont {
                        points: 8.0,
                        ..ResolvedFont::default()
                    };
                }
                _ => self.problem("font_reference_unsupported", property, Some(target)),
            }
            visited.pop();
        }
        for (key, value) in &property.property.qualifiers {
            if key.namespace.is_some() {
                continue;
            }
            match key.name.as_str() {
                "faceName" if !value.is_empty() => result.face = Some(value.clone()),
                "height" => {
                    if let Ok(points) = value.parse::<f64>() {
                        if points > 0.0 && points <= 1024.0 {
                            result.points = points;
                        } else if !points.is_finite()
                            || ((points + 1.0).abs() > f64::EPSILON && points.abs() > f64::EPSILON)
                        {
                            self.problem("font_size_invalid", property, None);
                        }
                    }
                }
                "bold" => {
                    if let Ok(value) = value.parse() {
                        result.weight = if value { 700 } else { 400 };
                    }
                }
                "italic" => {
                    if let Ok(value) = value.parse() {
                        result.italic = value;
                    }
                }
                "underline" => {
                    if let Ok(value) = value.parse() {
                        result.underline = value;
                    }
                }
                "strikeout" => {
                    if let Ok(value) = value.parse() {
                        result.strikeout = value;
                    }
                }
                _ => {}
            }
        }
        if let Some(scale) =
            qualifier(&property.property, "scale").and_then(|value| value.parse::<f64>().ok())
        {
            if scale.is_finite() && scale > 0.0 && scale <= 1000.0 {
                result.points *= scale / 100.0;
            } else {
                self.problem("font_scale_invalid", property, None);
            }
        }
        result.origins.push(property.origin.clone());
        result
    }
    fn resolve_color(
        &mut self,
        property: &SourcedProperty,
        role: &str,
        visited: &mut Vec<PropertyKey>,
    ) -> ResolvedColor {
        if let Some(target) = self.target(property, ReferenceSlot::Text) {
            if visited.contains(&target) || visited.len() >= 32 {
                self.problem("style_cycle", property, Some(target));
                return ResolvedColor::Role(role.into());
            }
            visited.push(target.clone());
            let result = match target.namespace.as_deref() {
                Some(references::STYLE) if predefined_color_role(&target.name) => {
                    if modern_color_role(&target.name) {
                        self.default_color(&target.name, visited)
                    } else {
                        ResolvedColor::Role(target.name.clone())
                    }
                }
                Some(references::CONFIG | references::STYLE) => {
                    if let Some(value) = self.item(&target) {
                        self.resolve_color(&value, role, visited)
                    } else {
                        self.problem("style_missing", property, Some(target));
                        ResolvedColor::Role(role.into())
                    }
                }
                Some(references::WEB_COLOR)
                    if target.name.chars().all(|value| value.is_ascii_alphabetic()) =>
                {
                    ResolvedColor::Web(target.name)
                }
                Some(references::WINDOWS_COLOR) => ResolvedColor::System(target.name),
                Some(references::PALETTE_COLOR)
                    if matches!(
                        target.name.as_str(),
                        "Red"
                            | "Orange"
                            | "Yellow"
                            | "Green"
                            | "LightBlue"
                            | "Blue"
                            | "Purple"
                            | "Gray"
                    ) =>
                {
                    // Keep palette colors semantic so the preview can resolve either theme.
                    ResolvedColor::Role(format!("Palette{}", target.name))
                }
                _ => {
                    self.problem("color_reference_unsupported", property, Some(target));
                    ResolvedColor::Role(role.into())
                }
            };
            visited.pop();
            return result;
        }
        let text = text(&property.property.value).unwrap_or_default();
        if text.len() == 7
            && text.starts_with('#')
            && text[1..].bytes().all(|value| value.is_ascii_hexdigit())
        {
            ResolvedColor::Rgb(text.to_ascii_lowercase())
        } else if text.is_empty() || text == "Auto" {
            self.default_color(role, visited)
        } else {
            self.problem("color_invalid", property, None);
            ResolvedColor::Role(role.into())
        }
    }
}

pub(super) fn text(value: &MetadataValue) -> Option<&str> {
    match value {
        MetadataValue::Text(value)
        | MetadataValue::QualifiedText { text: value, .. }
        | MetadataValue::TypedText { text: value, .. } => Some(value),
        _ => None,
    }
}
pub(super) fn qualifier<'a>(property: &'a MetadataProperty, name: &str) -> Option<&'a str> {
    property
        .qualifiers
        .iter()
        .find(|(key, _)| key.namespace.is_none() && key.name == name)
        .map(|(_, value)| value.as_str())
}
fn predefined_font(name: &str) -> Option<ResolvedFont> {
    // Explicit style references have different metrics from automatic Taxi fonts.
    let (points, weight) = match name {
        "NormalTextFont" => (10.0, 400),
        "SmallTextFont" | "TextFont" => (8.0, 400),
        "LargeTextFont" => (14.0, 400),
        "ExtraLargeTextFont" => (18.0, 400),
        _ => return None,
    };
    Some(ResolvedFont {
        points,
        weight,
        ..ResolvedFont::default()
    })
}
fn predefined_color_role(name: &str) -> bool {
    modern_color_role(name)
        || matches!(
            name,
            "BorderColor"
                | "ButtonTextColor"
                | "ButtonBackColor"
                | "ButtonBorderColor"
                | "FieldTextColor"
                | "FieldBackColor"
                | "SpecialTextColor"
                | "FormBackColor"
                | "ToolTipBackColor"
                | "FieldSelectionBackColor"
                | "FormTextColor"
                | "TableFooterBackColor"
                | "TooltipBackColor"
                | "TooltipTextColor"
        )
}

fn modern_color_role(name: &str) -> bool {
    matches!(
        name,
        "ImportantColor"
            | "AccentColor"
            | "ActivityColor"
            | "NavigationColor"
            | "AuxiliaryNavigationColor"
    )
}

#[cfg(test)]
mod tests;
