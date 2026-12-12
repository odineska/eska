//! Typed constraints for editable predefined catalog records.

use roxmltree::Node;

use super::{EditError, schema::MD};
use crate::project::metadata_model::ObjectId;

pub const NS: &str = "http://v8.1c.ru/8.3/xcf/predef";

/// Resolve an item (or the catalog itself) without accepting arbitrary inline source shapes.
pub fn catalog_owner(id: &ObjectId) -> Option<ObjectId> {
    let mut owner = id.clone();
    while owner
        .as_str()
        .rsplit('/')
        .next()?
        .starts_with("predefined-item:")
    {
        owner = owner.parent()?;
    }
    (owner.parent().is_none() && owner.as_str().starts_with("catalog:")).then_some(owner)
}

pub struct CatalogFields {
    width: usize,
    description_width: usize,
    numeric: bool,
    pub folders: bool,
}

impl CatalogFields {
    pub fn read(properties: Node<'_, '_>) -> Result<Self, EditError> {
        let value = |key| {
            properties
                .children()
                .find(|child| child.has_tag_name((MD, key)))
                .and_then(|node| node.text())
        };
        let length = |key, default| {
            value(key).map_or(Ok(default), |raw| {
                raw.parse::<usize>()
                    .map_err(|_| EditError::UnsupportedValue)
            })
        };
        let numeric = match value("CodeType").unwrap_or("String") {
            "String" => false,
            "Number" => true,
            _ => return Err(EditError::UnsupportedValue),
        };
        Ok(Self {
            width: length("CodeLength", 9)?,
            description_width: length("DescriptionLength", 25)?,
            numeric,
            folders: matches!(value("Hierarchical"), Some("true" | "1"))
                && value("HierarchyType").is_none_or(|value| value == "HierarchyFoldersAndItems"),
        })
    }

    pub fn validate(&self, key: &str, value: &str) -> Result<(), EditError> {
        let width = match key {
            "Code" if !self.numeric || value.bytes().all(|byte| byte.is_ascii_digit()) => {
                self.width
            }
            "Description" => self.description_width,
            _ => return Err(EditError::InvalidValue),
        };
        (value.encode_utf16().count() <= width)
            .then_some(())
            .ok_or(EditError::InvalidValue)
    }
}
