//! An extension can add own declarations without opening the adopted base descriptors to writes.

use super::{ProjectSession, context::Context};
use crate::project::{
    ProjectType,
    metadata_edit::EditError,
    metadata_model::{MetadataKind, ObjectId},
    metadata_objects::{ObjectError, invalid, inventory::Inputs, xml},
};

const OWN_TABLE: &[MetadataKind] = &[MetadataKind::Attribute];
const TOP_LEVEL: &[MetadataKind] = &[MetadataKind::Catalog];
const OWN_CATALOG: &[MetadataKind] = &[
    MetadataKind::Attribute,
    MetadataKind::TabularSection,
    MetadataKind::Form,
];

impl ProjectSession {
    pub(super) fn structural_extension(&self) -> bool {
        self.project().configuration().project_type() == ProjectType::Extension
    }

    pub(super) fn extension_name_prefix(&mut self) -> Result<String, ObjectError> {
        let root = self.source.root().id().clone();
        extension_prefix(&self.object_context(&root, &mut Inputs::default())?)
    }

    /// Keep creation independent of copy/delete until their ownership semantics are covered.
    pub(super) fn extension_creation_kinds(
        &mut self,
        parent: Option<&ObjectId>,
        inputs: &mut Inputs,
    ) -> Result<&'static [MetadataKind], ObjectError> {
        let root = self.source.root().id().clone();
        let configuration = self.object_context(&root, inputs)?;
        extension_prefix(&configuration)?;
        let Some(parent) = parent else {
            return Ok(TOP_LEVEL);
        };
        let object = self.reveal_declared_object(parent)?;
        match object.kind {
            MetadataKind::Catalog
                if object.parent.is_none() && self.extension_owns_descriptor(parent, inputs)? =>
            {
                Ok(OWN_CATALOG)
            }
            MetadataKind::TabularSection => {
                let Some(catalog) = object.parent else {
                    return Ok(&[]);
                };
                let owner = self.reveal_declared_object(&catalog)?;
                if owner.kind == MetadataKind::Catalog
                    && owner.parent.is_none()
                    && self.extension_owns_descriptor(&catalog, inputs)?
                    && self.extension_owns_descriptor(parent, inputs)?
                {
                    Ok(OWN_TABLE)
                } else {
                    Ok(&[])
                }
            }
            _ => Ok(&[]),
        }
    }

    fn extension_owns_descriptor(
        &mut self,
        id: &ObjectId,
        inputs: &mut Inputs,
    ) -> Result<bool, ObjectError> {
        let context = match self.object_context(id, inputs) {
            Ok(context) => context,
            Err(ObjectError::Edit(EditError::ReadOnly)) => return Ok(false),
            Err(error) => return Err(error),
        };
        let document = xml::document(&context.input)?;
        let node = document
            .descendants()
            .find(|node| node.is_element() && node.range() == context.range)
            .ok_or(EditError::InvalidXml)?;
        Ok(!xml::properties(node)?
            .children()
            .any(|property| property.has_tag_name((xml::MD, "ExtendedConfigurationObject"))))
    }

    pub(super) fn validate_extension_create(
        &mut self,
        kind: MetadataKind,
        name: &str,
        parent: Option<&ObjectId>,
        inputs: &mut Inputs,
    ) -> Result<(), ObjectError> {
        let parent = self.canonical_parent(parent);
        let allowed = self.extension_creation_kinds(parent.as_ref(), inputs)?;
        if !allowed.contains(&kind) {
            return Err(EditError::ReadOnly.into());
        }
        if parent.is_none() {
            let root = self.source.root().id().clone();
            let configuration = self.object_context(&root, inputs)?;
            let prefix = extension_prefix(&configuration)?;
            if !name.starts_with(&prefix) || name.len() == prefix.len() {
                return Err(invalid("name", "extension_prefix_required"));
            }
        }
        Ok(())
    }
}

fn extension_prefix(configuration: &Context) -> Result<String, ObjectError> {
    let document = xml::document(&configuration.input)?;
    let node = document
        .descendants()
        .find(|node| node.is_element() && node.range() == configuration.range)
        .ok_or(EditError::InvalidXml)?;
    let properties = xml::properties(node)?;
    let single = |key| {
        let mut found = properties
            .children()
            .filter(|property| property.has_tag_name((xml::MD, key)));
        found
            .next()
            .filter(|_| found.next().is_none())
            .and_then(|property| property.text())
    };
    if !matches!(
        single("ConfigurationExtensionPurpose"),
        Some("AddOn" | "Customization")
    ) {
        return Err(EditError::ReadOnly.into());
    }
    let prefix = single("NamePrefix")
        .filter(|prefix| !prefix.is_empty())
        .ok_or_else(|| invalid("parent", "extension_prefix_required"))?;
    crate::project::metadata_rename::validate_name(prefix).map_err(ObjectError::Name)?;
    Ok(prefix.to_owned())
}
