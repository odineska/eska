//! An extension can add own declarations without opening the adopted base descriptors to writes.

use super::{ProjectSession, context::Context};
use crate::project::{
    ProjectType,
    metadata_edit::EditError,
    metadata_model::{MetadataKind, ModuleRole, ObjectId},
    metadata_objects::{
        ObjectError, invalid,
        inventory::{Inputs, text},
        xml,
    },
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
    own_resources_220: bool,
    empty_role_220: bool,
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
        if self.own_resources_220 {
            kinds.extend([MetadataKind::CommonModule, MetadataKind::CommonPicture]);
        }
        if self.empty_role_220 {
            kinds.push(MetadataKind::Role);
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

    /// One ownership check feeds both discovery and prepare/apply.
    pub(super) fn allowed_extension_module_roles(
        &mut self,
        owner: &ObjectId,
        inputs: &mut Inputs,
    ) -> Result<&'static [ModuleRole], ObjectError> {
        let object = self.reveal_declared_object(owner)?;
        let (top, roles, managed_form): (_, &[_], _) = match (object.kind, object.parent.as_ref()) {
            (MetadataKind::CommonModule, None) => (object, &[ModuleRole::Module], false),
            (MetadataKind::CommonForm, None) => (object, &[ModuleRole::Module], true),
            (MetadataKind::Catalog, None) => {
                (object, &[ModuleRole::Object, ModuleRole::Manager], false)
            }
            (MetadataKind::Form, Some(parent)) => {
                let parent = self.reveal_declared_object(parent)?;
                if parent.kind != MetadataKind::Catalog || parent.parent.is_some() {
                    return Ok(&[]);
                }
                (parent, &[ModuleRole::Module], true)
            }
            _ => return Ok(&[]),
        };
        let root = self.source.root().id().clone();
        let profile = self.extension_profile(&root, inputs)?;
        if !profile.own_resources_220
            || !top.name.starts_with(&profile.prefix)
            || top.name == profile.prefix
            || self.owned_context_220(&top.id, inputs)?.is_none()
        {
            return Ok(&[]);
        }
        if managed_form && !self.own_managed_form_module(owner, inputs)? {
            return Ok(&[]);
        }
        Ok(roles)
    }

    pub(in crate::project::metadata_workspace) fn own_extension_picture_220(
        &mut self,
        owner: &ObjectId,
        inputs: &mut Inputs,
    ) -> Result<bool, ObjectError> {
        let object = self.reveal_declared_object(owner)?;
        if object.kind != MetadataKind::CommonPicture || object.parent.is_some() {
            return Ok(false);
        }
        let root = self.source.root().id().clone();
        let profile = self.extension_profile(&root, inputs)?;
        Ok(profile.own_resources_220
            && object.name.starts_with(&profile.prefix)
            && object.name != profile.prefix
            && self.owned_context_220(owner, inputs)?.is_some())
    }

    pub(in crate::project::metadata_workspace) fn extension_authoring_prefix_220(
        &mut self,
        inputs: &mut Inputs,
    ) -> Result<Option<String>, ObjectError> {
        let root = self.source.root().id().clone();
        let profile = self.extension_profile(&root, inputs)?;
        Ok(profile.own_resources_220.then_some(profile.prefix))
    }

    pub(in crate::project::metadata_workspace) fn extension_owns_role_target_220(
        &mut self,
        owner: &ObjectId,
        inputs: &mut Inputs,
    ) -> Result<bool, ObjectError> {
        Ok(self.owned_context_220(owner, inputs)?.is_some())
    }

    /// Only a registered own style or style item in the evidenced extension profile.
    pub(in crate::project::metadata_workspace) fn extension_owns_style_color_220(
        &mut self,
        owner: &ObjectId,
        inputs: &mut Inputs,
    ) -> Result<bool, ObjectError> {
        let Some(prefix) = self.extension_style_color_prefix_220(inputs)? else {
            return Ok(false);
        };
        self.extension_owns_style_color_with_prefix(owner, &prefix, inputs)
    }

    pub(in crate::project::metadata_workspace) fn extension_style_color_prefix_220(
        &mut self,
        inputs: &mut Inputs,
    ) -> Result<Option<String>, ObjectError> {
        let root = self.source.root().id().clone();
        let profile = self.extension_profile(&root, inputs)?;
        let platform = self
            .project()
            .configuration()
            .build_settings()
            .platform_version();
        Ok((profile.own_resources_220
            && profile.compatibility >= [8, 3, 13]
            && platform.is_none_or(|value| value.series_components() >= [8, 3, 13]))
        .then_some(profile.prefix))
    }

    pub(in crate::project::metadata_workspace) fn extension_owns_style_color_with_prefix(
        &mut self,
        owner: &ObjectId,
        prefix: &str,
        inputs: &mut Inputs,
    ) -> Result<bool, ObjectError> {
        let object = self.reveal_declared_object(owner)?;
        Ok(
            matches!(object.kind, MetadataKind::Style | MetadataKind::StyleItem)
                && object.parent.is_none()
                && object.name.starts_with(prefix)
                && object.name != prefix
                && self.owned_context_220(owner, inputs)?.is_some(),
        )
    }

    fn owned_context_220(
        &mut self,
        owner: &ObjectId,
        inputs: &mut Inputs,
    ) -> Result<Option<Context>, ObjectError> {
        let context = match self.object_context(owner, inputs) {
            Ok(context) => context,
            Err(ObjectError::Edit(EditError::ReadOnly)) => return Ok(None),
            Err(error) => return Err(error),
        };
        let document = xml::document(&context.input)?;
        let allowed = document.root_element().attribute("version") == Some("2.20")
            && owns_descriptor(&context)?;
        Ok(allowed.then_some(context))
    }

    fn own_managed_form_module(
        &mut self,
        owner: &ObjectId,
        inputs: &mut Inputs,
    ) -> Result<bool, ObjectError> {
        let Some(context) = self.owned_context_220(owner, inputs)? else {
            return Ok(false);
        };
        let document = xml::document(&context.input)?;
        let form = document
            .descendants()
            .find(|node| node.is_element() && node.range() == context.range)
            .ok_or(EditError::InvalidXml)?;
        let mut types = xml::properties(form)?
            .children()
            .filter(|node| node.has_tag_name((xml::MD, "FormType")));
        if !types.next().is_some_and(|node| {
            node.text() == Some("Managed")
                && node.attributes().len() == 0
                && node.children().all(|node| node.is_text())
        }) || types.next().is_some()
        {
            return Ok(false);
        }
        let path = context.path.with_extension("").join("Ext/Form.xml");
        let Some(bytes) = inputs.read(self.project().source(), &path)? else {
            return Ok(false);
        };
        let body = xml::document(text(&bytes)?)?;
        Ok(body
            .root_element()
            .has_tag_name((crate::project::forms::FORM_NAMESPACE, "Form"))
            && body.root_element().attribute("version") == Some("2.20"))
    }

    pub(super) fn extension_module_roles(
        &mut self,
        owner: &ObjectId,
    ) -> Result<Vec<ModuleRole>, ObjectError> {
        let allowed = self.allowed_extension_module_roles(owner, &mut Inputs::default())?;
        if allowed.is_empty() {
            return Ok(Vec::new());
        }
        Ok(self
            .missing_module_roles(owner)?
            .into_iter()
            .filter(|role| allowed.contains(role))
            .collect())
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
    let own_resources_220 = document.root_element().attribute("version") == Some("2.20")
        && compatibility >= [8, 3, 11]
        && platform.is_none_or(|value| value.series_components() >= [8, 3, 11]);
    let empty_role_220 = own_resources_220
        && matches!(
            single("ConfigurationExtensionPurpose"),
            Some("Customization" | "AddOn")
        )
        && single("ConfigurationExtensionCompatibilityMode") == Some("Version8_3_27")
        && platform.is_some_and(|value| value.as_str() == "8.3.27.2342");
    Ok(ExtensionProfile {
        prefix: prefix.to_owned(),
        compatibility,
        own_resources_220,
        empty_role_220,
    })
}
