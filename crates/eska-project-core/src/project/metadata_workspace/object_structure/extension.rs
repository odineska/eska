//! An extension can add own declarations without opening the adopted base descriptors to writes.

use super::{ProjectSession, context::Context};
use crate::project::{
    ProjectType,
    metadata_edit::EditError,
    metadata_model::{MetadataKind, ModuleRole, ObjectId},
    metadata_objects::{ObjectError, invalid, inventory::Inputs, xml},
};

const BASE: &[MetadataKind] = &[
    MetadataKind::Catalog,
    MetadataKind::Document,
    MetadataKind::ExchangePlan,
    MetadataKind::InformationRegister,
];
const EXTENDED: &[MetadataKind] = &[
    MetadataKind::AccumulationRegister,
    MetadataKind::AccountingRegister,
    MetadataKind::CalculationRegister,
    MetadataKind::ChartOfAccounts,
    MetadataKind::ChartOfCalculationTypes,
    MetadataKind::ChartOfCharacteristicTypes,
];

struct ExtensionProfile {
    prefix: String,
    compatibility: [u32; 3],
    common_module: bool,
}

impl ExtensionProfile {
    fn kinds(&self) -> Vec<MetadataKind> {
        let mut kinds = if self.compatibility == [0; 3] {
            vec![MetadataKind::Catalog]
        } else if self.compatibility >= [8, 3, 11] {
            BASE.to_vec()
        } else {
            Vec::new()
        };
        if self.compatibility >= [8, 3, 13] {
            kinds.extend_from_slice(EXTENDED);
        }
        if self.common_module {
            kinds.push(MetadataKind::CommonModule);
        }
        kinds
    }
}

impl ProjectSession {
    pub(super) fn structural_extension(&self) -> bool {
        self.project().configuration().project_type() == ProjectType::Extension
    }

    pub(super) fn extension_name_prefix(&mut self) -> Result<String, ObjectError> {
        let root = self.source.root().id().clone();
        Ok(self
            .extension_profile(&root, &mut Inputs::default())?
            .prefix)
    }

    /// Keep creation independent of copy/delete until their ownership semantics are covered.
    pub(super) fn extension_creation_kinds(
        &mut self,
        parent: Option<&ObjectId>,
        inputs: &mut Inputs,
    ) -> Result<Vec<MetadataKind>, ObjectError> {
        let root = self.source.root().id().clone();
        let profile = self.extension_profile(&root, inputs)?;
        let kinds = profile.kinds();
        let Some(parent) = parent else {
            return Ok(kinds);
        };
        let object = self.reveal_declared_object(parent)?;
        let mut current = object.clone();
        loop {
            if !self.extension_owns_descriptor(&current.id, inputs)? {
                return Ok(Vec::new());
            }
            let Some(parent) = current.parent else {
                if !kinds.contains(&current.kind) {
                    return Ok(Vec::new());
                }
                break;
            };
            current = self.reveal_declared_object(&parent)?;
        }
        Ok(
            crate::project::configurator::ConfiguratorSchema::collections(object.kind)
                .iter()
                .copied()
                .filter(|kind| *kind != MetadataKind::PredefinedItem)
                .collect(),
        )
    }

    fn extension_profile(
        &mut self,
        root: &ObjectId,
        inputs: &mut Inputs,
    ) -> Result<ExtensionProfile, ObjectError> {
        let context = self.object_context(root, inputs)?;
        let platform = self
            .project()
            .configuration()
            .build_settings()
            .platform_version();
        extension_profile(&context, platform)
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
        owns_descriptor(&context)
    }

    /// Common modules are independent own declarations; never create a BSL body for a borrowed shell.
    pub(super) fn extension_common_module(
        &mut self,
        owner: &ObjectId,
        inputs: &mut Inputs,
    ) -> Result<bool, ObjectError> {
        let object = self.reveal_declared_object(owner)?;
        if object.kind != MetadataKind::CommonModule || object.parent.is_some() {
            return Ok(false);
        }
        let root = self.source.root().id().clone();
        let profile = self.extension_profile(&root, inputs)?;
        if !profile.common_module
            || !object.name.starts_with(&profile.prefix)
            || object.name == profile.prefix
        {
            return Ok(false);
        }
        let context = match self.object_context(owner, inputs) {
            Ok(context) => context,
            Err(ObjectError::Edit(EditError::ReadOnly)) => return Ok(false),
            Err(error) => return Err(error),
        };
        let document = xml::document(&context.input)?;
        Ok(document.root_element().attribute("version") == Some("2.20")
            && owns_descriptor(&context)?)
    }

    pub(super) fn extension_module_roles(
        &mut self,
        owner: &ObjectId,
    ) -> Result<Vec<ModuleRole>, ObjectError> {
        if self.extension_common_module(owner, &mut Inputs::default())? {
            self.missing_module_roles(owner)
        } else {
            Ok(Vec::new())
        }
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
            let prefix = self.extension_profile(&root, inputs)?.prefix;
            if !name.starts_with(&prefix) || name.len() == prefix.len() {
                return Err(invalid("name", "extension_prefix_required"));
            }
        }
        Ok(())
    }
}

fn owns_descriptor(context: &Context) -> Result<bool, ObjectError> {
    let document = xml::document(&context.input)?;
    let node = document
        .descendants()
        .find(|node| node.is_element() && node.range() == context.range)
        .ok_or(EditError::InvalidXml)?;
    let properties = xml::properties(node)?;
    let mut ownership = properties
        .children()
        .filter(|property| property.has_tag_name((xml::MD, "ObjectBelonging")));
    let unambiguous = ownership.next().is_none_or(|value| {
        value.text() == Some("Own")
            && value.attributes().len() == 0
            && value.children().all(|node| node.is_text())
    }) && ownership.next().is_none();
    Ok(unambiguous
        && !properties
            .children()
            .any(|property| property.has_tag_name((xml::MD, "ExtendedConfigurationObject"))))
}

fn extension_profile(
    configuration: &Context,
    platform: Option<&crate::project::build::PlatformVersion>,
) -> Result<ExtensionProfile, ObjectError> {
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
    let compatibility = match single("ConfigurationExtensionCompatibilityMode") {
        Some("DontUse") => platform.map_or(
            [0; 3],
            crate::project::build::PlatformVersion::series_components,
        ),
        Some(value) => value
            .strip_prefix("Version")
            .and_then(|parts| {
                crate::project::build::PlatformVersion::parse(&parts.replace('_', ".")).ok()
            })
            .map_or([0; 3], |version| version.series_components()),
        None => [0; 3],
    };
    let common_module = document.root_element().attribute("version") == Some("2.20")
        && compatibility >= [8, 3, 11]
        && platform.is_none_or(|value| value.series_components() >= [8, 3, 11]);
    Ok(ExtensionProfile {
        prefix: prefix.to_owned(),
        compatibility,
        common_module,
    })
}
