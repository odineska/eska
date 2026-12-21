//! One own managed form on a borrowed catalog or document with explicit name mapping.

use std::path::Path;

use crate::{
    application::{ConfigurationReference, resolve_project_reference},
    project::{
        metadata_model::{MetadataKind, ObjectId, ProjectScope},
        metadata_objects::inventory::text,
        metadata_rename::{same_name, validate_name},
        metadata_workspace::ObjectSummary,
    },
};

use super::{
    Inputs, ObjectError, ProjectSession, context_node, literal, owns_properties, unique_child, xml,
};

impl ProjectSession {
    pub(super) fn mixed_owner_form_module(
        &mut self,
        root: &ObjectId,
        owner: &ObjectSummary,
        form: &ObjectId,
        prefix: &str,
        inputs: &mut Inputs,
    ) -> Result<bool, ObjectError> {
        if self.source.scope() != &ProjectScope::Standalone {
            return Ok(false);
        }
        let folder = match owner.kind {
            MetadataKind::Catalog => "Catalogs",
            MetadataKind::Document => "Documents",
            _ => return Ok(false),
        };
        let tag = owner.kind.designer_tag();
        let name = self.reveal_declared_object(form)?.name;
        if !name.starts_with(prefix)
            || name == prefix
            || validate_name(&owner.name).is_err()
            || validate_name(&name).is_err()
        {
            return Ok(false);
        }
        let config = self.object_context(root, inputs)?;
        let document = xml::document(&config.input)?;
        let config_node = context_node(&document, &config)?;
        if unique_child(
            xml::properties(config_node)?,
            "KeepMappingToExtendedConfigurationObjectsByIDs",
        )
        .and_then(literal)
            != Some("false")
            || !unique_registration(config_node, tag, &owner.name)
        {
            return Ok(false);
        }
        let owner_path = Path::new(folder).join(format!("{}.xml", owner.name));
        let Some(xml) = inputs.read_with_limit(self.project().source(), &owner_path, 512 * 1024)?
        else {
            return Ok(false);
        };
        let Some(adopted) = owner_shape(&xml, tag, &owner.name, &name, true) else {
            return Ok(false);
        };
        if !self.own_managed_form_module(form, inputs)? {
            return Ok(false);
        }
        let form = self.object_context(form, inputs)?;
        let descriptor = xml::document(&form.input)?;
        let form_properties = xml::properties(context_node(&descriptor, &form)?)?;
        let body = form.path.with_extension("").join("Ext/Form.xml");
        let body = inputs.required(self.project().source(), &body)?;
        let body = xml::document(text(&body)?)?;
        if form_properties.children().any(is_base_form_marker)
            || body.root_element().children().any(is_base_form_marker)
        {
            return Ok(false);
        }
        self.read_mixed_owner_reference(&owner_path, tag, &owner.name, &name, &adopted, inputs)
    }

    fn read_mixed_owner_reference(
        &self,
        owner_path: &Path,
        tag: &str,
        owner: &str,
        form: &str,
        adopted: &str,
        inputs: &mut Inputs,
    ) -> Result<bool, ObjectError> {
        let project = self.project();
        let Some(ConfigurationReference::Source(path)) = project
            .configuration()
            .analysis_settings()
            .options()
            .configuration()
        else {
            return Ok(false);
        };
        let Ok(Some(reference)) = resolve_project_reference(project, None) else {
            return Ok(false);
        };
        if reference.descriptor() != Path::new("Configuration.xml") {
            return Ok(false);
        }
        let locator = project.root().join(path);
        let source = reference.project().source();
        let Some(bytes) =
            inputs.read_reference(&locator, source, reference.descriptor(), 2 * 1024 * 1024)?
        else {
            return Ok(false);
        };
        let Ok(config) = text(&bytes).and_then(xml::document) else {
            return Ok(false);
        };
        let Some(config) = descriptor(config.root_element(), "Configuration") else {
            return Ok(false);
        };
        let properties = xml::properties(config)?;
        if unique_child(properties, "CompatibilityMode").and_then(literal) != Some("Version8_3_27")
            || unique_child(properties, "InterfaceCompatibilityMode").and_then(literal)
                != Some("Taxi")
            || !owns_properties(properties)
            || !unique_registration(config, tag, owner)
        {
            return Ok(false);
        }
        let Some(bytes) = inputs.read_reference(&locator, source, owner_path, 512 * 1024)? else {
            return Ok(false);
        };
        if owner_shape(&bytes, tag, owner, form, false).is_none_or(|id| id == adopted) {
            return Ok(false);
        }
        let orphan = owner_path
            .with_extension("")
            .join("Forms")
            .join(format!("{form}.xml"));
        Ok(inputs
            .read_reference(&locator, source, &orphan, 32 * 1024)?
            .is_none())
    }
}

fn descriptor<'a, 'i>(root: roxmltree::Node<'a, 'i>, tag: &str) -> Option<roxmltree::Node<'a, 'i>> {
    if !root.has_tag_name((xml::MD, "MetaDataObject")) || root.attribute("version") != Some("2.20")
    {
        return None;
    }
    let body = unique_child(root, tag)?;
    (root.children().filter(roxmltree::Node::is_element).count() == 1
        && body.attribute("uuid").is_some_and(xml::valid_uuid))
    .then_some(body)
}

fn owner_shape(input: &[u8], tag: &str, name: &str, form: &str, adopted: bool) -> Option<String> {
    let xml = text(input).and_then(xml::document).ok()?;
    let owner = descriptor(xml.root_element(), tag)?;
    let properties = unique_child(owner, "Properties")?;
    if unique_child(properties, "Name").and_then(literal) != Some(name) {
        return None;
    }
    if adopted {
        if unique_child(properties, "ObjectBelonging").and_then(literal) != Some("Adopted")
            || properties
                .children()
                .any(|node| node.has_tag_name((xml::MD, "ExtendedConfigurationObject")))
            || !unique_registration(owner, "Form", form)
        {
            return None;
        }
    } else {
        if !owns_properties(properties) {
            return None;
        }
        let children = unique_child(owner, "ChildObjects")?;
        if children.children().any(|node| {
            node.has_tag_name((xml::MD, "Form"))
                && literal(node).is_none_or(|value| same_name(value, form))
        }) {
            return None;
        }
    }
    owner.attribute("uuid").map(str::to_ascii_lowercase)
}

fn unique_registration(node: roxmltree::Node<'_, '_>, tag: &str, name: &str) -> bool {
    let Some(children) = unique_child(node, "ChildObjects") else {
        return false;
    };
    let mut matching = children.children().filter(|node| {
        node.has_tag_name((xml::MD, tag))
            && literal(*node).is_some_and(|value| same_name(value, name))
    });
    matching.next().and_then(literal) == Some(name) && matching.next().is_none()
}

fn is_base_form_marker(node: roxmltree::Node<'_, '_>) -> bool {
    node.is_element()
        && matches!(
            node.tag_name().name(),
            "BaseForm" | "ExtendedConfigurationObject"
        )
}
