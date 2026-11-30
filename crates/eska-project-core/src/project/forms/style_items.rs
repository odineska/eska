//! Lazy style selectors inspect declared resources, never unrelated metadata branches.

use std::{collections::BTreeMap, path::Path};

use crate::{
    application::{ContextSnapshot, SourceRole},
    project::{
        designer_source::DesignerSource,
        metadata_model::MetadataKind,
        metadata_parser::{self, PropertiesMode},
        metadata_rename::validate_name,
    },
};

use super::{
    FormContextError, FormResource, MAX_FORM_CONTEXT_BYTES,
    context::{FormSources, open_designer, source_identity},
    layer_order::LayerOrder,
    resources::{configuration_objects, direct_property},
};

// A selector can contain far more declarations than the renderer needs as dependencies.
const MAX_STYLE_ITEM_DECLARATIONS: usize = 16_384;

/// One declared style resource usable by a managed-form property editor.
#[derive(Debug, serde::Serialize)]
pub struct FormStyleItem {
    pub name: String,
    pub kind: FormStyleItemKind,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FormStyleItemKind {
    Color,
    Font,
}

struct Layer {
    source: DesignerSource,
    root: FormResource,
}

pub fn style_items(
    context: &ContextSnapshot,
    selected: &Path,
) -> Result<Vec<FormStyleItem>, FormContextError> {
    let sources = FormSources::new(context, selected)?;
    let mut layers = Vec::new();
    let mut bytes = 0usize;
    for input in sources
        .roots()
        .filter(|input| input.role() != SourceRole::ExternalObject)
    {
        let source = open_designer(input)?;
        let id = source_identity(context, input.project().source(), input.descriptor());
        let text = source
            .read_xml(source.descriptor())
            .map_err(FormContextError::Source)?
            .ok_or_else(|| invalid(&id))?;
        budget(&mut bytes, text.len())?;
        let descriptor =
            metadata_parser::parse(&text, None, PropertiesMode::All).map_err(|_| invalid(&id))?;
        layers.push(Layer {
            source,
            root: FormResource {
                source: id.clone(),
                layer_source: id,
                descriptor,
                references: Vec::new(),
                picture: None,
                style: None,
                retained_bytes: 0,
            },
        });
    }
    // Root descriptors also define extension purpose; use the same priority as form composition.
    let order = LayerOrder::resolve_roots(context, |id| {
        layers
            .iter()
            .find(|layer| layer.root.source == id)
            .map(|layer| &layer.root)
    })?;
    order.sort_roots(&mut layers, |layer| layer.source.project().source());
    let mut result = BTreeMap::new();
    let mut count = 0usize;
    for layer in layers {
        for reference in configuration_objects(&layer.root.descriptor).filter(|reference| {
            reference.kind == MetadataKind::StyleItem && validate_name(&reference.name).is_ok()
        }) {
            count += 1;
            if count > MAX_STYLE_ITEM_DECLARATIONS {
                return Err(FormContextError::TooManyResources);
            }
            let Some(location) = layer
                .source
                .object_descriptor(&reference.id)
                .map_err(FormContextError::Source)?
            else {
                continue;
            };
            let Some(text) = layer
                .source
                .read_xml(&location.path)
                .map_err(FormContextError::Source)?
            else {
                continue;
            };
            budget(&mut bytes, text.len())?;
            let Ok(document) =
                metadata_parser::parse_xml(&text, metadata_parser::MAX_DESCRIPTOR_NODES)
            else {
                continue;
            };
            if let Some(node) =
                direct_property(document.root_element(), MetadataKind::StyleItem, "Type")
            {
                // Missing Type inherits the previous layer; an explicit empty/unknown Type does not.
                result.insert(
                    reference.name.clone(),
                    kind(node.text().unwrap_or_default()),
                );
            }
        }
    }
    Ok(result
        .into_iter()
        .filter_map(|(name, kind)| kind.map(|kind| FormStyleItem { name, kind }))
        .collect())
}

fn kind(value: &str) -> Option<FormStyleItemKind> {
    match value.trim() {
        "Color" => Some(FormStyleItemKind::Color),
        "Font" => Some(FormStyleItemKind::Font),
        _ => None,
    }
}

fn invalid(source: &str) -> FormContextError {
    FormContextError::InvalidMetadata {
        source: source.into(),
    }
}

const fn budget(bytes: &mut usize, additional: usize) -> Result<(), FormContextError> {
    *bytes = bytes.saturating_add(additional);
    if *bytes > MAX_FORM_CONTEXT_BYTES {
        Err(FormContextError::InputTooLarge)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn style_item_types_are_native_and_do_not_guess_unknown_values() {
        assert_eq!(kind("Color"), Some(FormStyleItemKind::Color));
        assert_eq!(kind(" Font "), Some(FormStyleItemKind::Font));
        for value in ["", "color", "Border", "Unknown", "ProbeFont"] {
            assert_eq!(kind(value), None);
        }
    }
}
