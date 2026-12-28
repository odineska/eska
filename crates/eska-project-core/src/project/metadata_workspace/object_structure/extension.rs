//! An extension can add own declarations without opening the adopted base descriptors to writes.

use super::super::xml_context::DescriptorContext;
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

mod mixed_form;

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
    verified_own_modules_220: bool,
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

    /// Discovery uses one live root for the prefix, allowed kinds and XML facts.
    pub(super) fn extension_schema(
        &mut self,
        parent: Option<&ObjectId>,
    ) -> Result<(Vec<MetadataKind>, Option<String>, DescriptorContext), ObjectError> {
        let mut inputs = Inputs::default();
        let root = self.source.root().id().clone();
        let context = self.object_context(&root, &mut inputs)?;
        let document = xml::document(&context.input)?;
        let platform = self
            .project()
            .configuration()
            .build_settings()
            .platform_version();
        let profile = extension_profile(&document, &context, platform)?;
        let kinds = self.extension_kinds(parent, &mut inputs, profile.kinds())?;
        let facts = DescriptorContext::from_xml(document.root_element(), ProjectType::Extension);
        Ok((kinds, parent.is_none().then_some(profile.prefix), facts))
    }

    /// Keep creation independent of copy/delete until their ownership semantics are covered.
    fn extension_creation_kinds(
        &mut self,
        parent: Option<&ObjectId>,
        inputs: &mut Inputs,
    ) -> Result<Vec<MetadataKind>, ObjectError> {
        let root = self.source.root().id().clone();
        let profile = self.extension_profile(&root, inputs)?;
        self.extension_kinds(parent, inputs, profile.kinds())
    }

    fn extension_kinds(
        &mut self,
        parent: Option<&ObjectId>,
        inputs: &mut Inputs,
        kinds: Vec<MetadataKind>,
    ) -> Result<Vec<MetadataKind>, ObjectError> {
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
                .filter(|kind| {
                    *kind != MetadataKind::PredefinedItem
                        && super::generic_child(object.kind, *kind)
                })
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
        extension_profile(&xml::document(&context.input)?, &context, platform)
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
            (
                MetadataKind::Catalog
                | MetadataKind::Document
                | MetadataKind::ExchangePlan
                | MetadataKind::ChartOfAccounts
                | MetadataKind::ChartOfCalculationTypes
                | MetadataKind::ChartOfCharacteristicTypes,
                None,
            ) => (object, &[ModuleRole::Object, ModuleRole::Manager], false),
            (
                MetadataKind::InformationRegister
                | MetadataKind::AccumulationRegister
                | MetadataKind::AccountingRegister
                | MetadataKind::CalculationRegister,
                None,
            ) => (object, &[ModuleRole::Manager, ModuleRole::RecordSet], false),
            (MetadataKind::Form, Some(parent)) => {
                let parent = self.reveal_declared_object(parent)?;
                if !matches!(parent.kind, MetadataKind::Catalog | MetadataKind::Document)
                    || parent.parent.is_some()
                {
                    return Ok(&[]);
                }
                (parent, &[ModuleRole::Module], true)
            }
            _ => return Ok(&[]),
        };
        let root = self.source.root().id().clone();
        let profile = self.extension_profile(&root, inputs)?;
        if managed_form
            && profile.verified_own_modules_220
            && !top.name.starts_with(&profile.prefix)
        {
            return if self.mixed_owner_form_module(&root, &top, owner, &profile.prefix, inputs)? {
                Ok(roles)
            } else {
                Ok(&[])
            };
        }
        if !profile.own_resources_220
            || (matches!(
                top.kind,
                MetadataKind::Document
                    | MetadataKind::ExchangePlan
                    | MetadataKind::InformationRegister
                    | MetadataKind::AccumulationRegister
                    | MetadataKind::AccountingRegister
                    | MetadataKind::CalculationRegister
                    | MetadataKind::ChartOfAccounts
                    | MetadataKind::ChartOfCalculationTypes
                    | MetadataKind::ChartOfCharacteristicTypes
            ) && !profile.verified_own_modules_220)
            || !top.name.starts_with(&profile.prefix)
            || top.name == profile.prefix
        {
            return Ok(&[]);
        }
        let Some(top_context) = self.owned_context_220(&top.id, inputs)? else {
            return Ok(&[]);
        };
        if top.kind == MetadataKind::ExchangePlan
            && !self.own_exchange_module_profile(&root, &profile.prefix, &top_context, inputs)?
        {
            return Ok(&[]);
        }
        if matches!(
            top.kind,
            MetadataKind::ChartOfAccounts
                | MetadataKind::ChartOfCalculationTypes
                | MetadataKind::ChartOfCharacteristicTypes
        ) && !self.own_chart_module_profile(&top_context, inputs)?
        {
            return Ok(&[]);
        }
        if !self.verified_register_module_links(
            &root,
            &profile.prefix,
            &top_context,
            &top.name,
            inputs,
        )? {
            return Ok(&[]);
        }
        if managed_form && !self.own_managed_form_module(owner, inputs)? {
            return Ok(&[]);
        }
        Ok(roles)
    }

    fn verified_register_module_links(
        &mut self,
        root: &ObjectId,
        prefix: &str,
        context: &Context,
        name: &str,
        inputs: &mut Inputs,
    ) -> Result<bool, ObjectError> {
        match context.kind {
            MetadataKind::InformationRegister => match register_module_profile(context)? {
                RegisterModuleProfile::Independent => return Ok(true),
                RegisterModuleProfile::Recorder => {}
                RegisterModuleProfile::Unsupported => return Ok(false),
            },
            MetadataKind::AccumulationRegister => {
                if !accumulation_register_module_profile(context)? {
                    return Ok(false);
                }
            }
            MetadataKind::AccountingRegister | MetadataKind::CalculationRegister => {
                let Some((kind, chart)) = module_register_chart(context, context.kind)? else {
                    return Ok(false);
                };
                if !self.has_owned_module_dependency(root, prefix, kind, &chart, inputs)? {
                    return Ok(false);
                }
            }
            _ => return Ok(true),
        }
        let target = format!("{}.{name}", context.kind.designer_tag());
        self.has_own_module_registrar(root, prefix, &target, inputs)
    }

    fn own_chart_module_profile(
        &self,
        context: &Context,
        inputs: &mut Inputs,
    ) -> Result<bool, ObjectError> {
        if !simple_chart_module_descriptor(context)? {
            return Ok(false);
        }
        let predefined = context.path.with_extension("").join("Ext/Predefined.xml");
        let Some(bytes) =
            inputs.read_with_limit(self.project().source(), &predefined, 64 * 1024)?
        else {
            return Ok(true);
        };
        let Ok(payload) = text(&bytes).and_then(xml::document) else {
            return Ok(false);
        };
        Ok(simple_chart_module_predefined(
            payload.root_element(),
            context.kind,
        ))
    }

    fn own_exchange_module_profile(
        &mut self,
        root: &ObjectId,
        prefix: &str,
        context: &Context,
        inputs: &mut Inputs,
    ) -> Result<bool, ObjectError> {
        let doc = xml::document(&context.input)?;
        let properties = xml::properties(context_node(&doc, context)?)?;
        if ![
            "DistributedInfoBase",
            "IncludeConfigurationExtensions",
            "UseStandardCommands",
        ]
        .into_iter()
        .all(|key| unique_child(properties, key).and_then(literal) == Some("false"))
        {
            return Ok(false);
        }
        let path = context.path.with_extension("").join("Ext/Content.xml");
        let Some(bytes) = inputs.read_with_limit(self.project().source(), &path, 64 * 1024)? else {
            return Ok(false);
        };
        let Ok(payload) = text(&bytes).and_then(xml::document) else {
            return Ok(false);
        };
        match xml::simple_exchange_content(payload.root_element(), "2.20") {
            Some(xml::SimpleExchangeContent::Empty) => Ok(true),
            Some(xml::SimpleExchangeContent::Document(name)) => {
                self.has_owned_module_dependency(root, prefix, MetadataKind::Document, name, inputs)
            }
            None => Ok(false),
        }
    }

    fn has_owned_module_dependency(
        &mut self,
        root: &ObjectId,
        prefix: &str,
        kind: MetadataKind,
        name: &str,
        inputs: &mut Inputs,
    ) -> Result<bool, ObjectError> {
        if !name.starts_with(prefix)
            || name == prefix
            || crate::project::metadata_rename::validate_name(name).is_err()
        {
            return Ok(false);
        }
        let config = self.object_context(root, inputs)?;
        let xml = xml::document(&config.input)?;
        let node = context_node(&xml, &config)?;
        let Some(children) = unique_child(node, "ChildObjects") else {
            return Ok(false);
        };
        let mut matches = children.children().filter(|node| {
            node.has_tag_name((xml::MD, kind.designer_tag())) && literal(*node) == Some(name)
        });
        if matches.next().is_none() || matches.next().is_some() {
            return Ok(false);
        }
        let dependency = ObjectId::from_parts(None, kind.as_str(), name);
        Ok(self.owned_context_220(&dependency, inputs)?.is_some())
    }

    /// Look only at registered extension-owned document candidates, never at the base project.
    fn has_own_module_registrar(
        &mut self,
        root: &ObjectId,
        prefix: &str,
        target: &str,
        inputs: &mut Inputs,
    ) -> Result<bool, ObjectError> {
        let config = self.object_context(root, inputs)?;
        let xml = xml::document(&config.input)?;
        let node = context_node(&xml, &config)?;
        let Some(children) = unique_child(node, "ChildObjects") else {
            return Ok(false);
        };
        let mut names = std::collections::BTreeSet::new();
        for name in children
            .children()
            .filter(|node| node.has_tag_name((xml::MD, "Document")))
            .filter_map(literal)
            .filter(|name| name.starts_with(prefix) && *name != prefix)
        {
            if !names.insert(name) || names.len() > 128 {
                return Ok(false);
            }
        }
        let mut remaining = 16 * 1024 * 1024;
        for name in names {
            if crate::project::metadata_rename::validate_name(name).is_err() {
                continue;
            }
            let candidate = ObjectId::from_parts(None, MetadataKind::Document.as_str(), name);
            let Some(location) = self
                .source
                .object_descriptor(&candidate)
                .map_err(super::WorkspaceError::Source)?
            else {
                continue;
            };
            let Some(value) =
                inputs.read_with_limit(self.project().source(), &location.path, remaining)?
            else {
                continue;
            };
            remaining -= value.len() as u64;
            let Ok(body) = text(&value).and_then(xml::document) else {
                continue;
            };
            if document_records_register(&body, name, target) {
                return Ok(true);
            }
        }
        Ok(false)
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

    /// Reuse the checked descriptor ranges and trees from the one-shot role read.
    pub(in crate::project::metadata_workspace) fn scoped_role_extension_prefix(
        &mut self,
        root: &roxmltree::Document<'_>,
        targets: [(&ObjectId, &roxmltree::Document<'_>); 2],
    ) -> Result<Option<String>, ObjectError> {
        let root_id = self.source.root().id().clone();
        let node = self.scoped_role_node(&root_id, root)?;
        let platform = self
            .project()
            .configuration()
            .build_settings()
            .platform_version();
        let profile = extension_profile_at(root, node, platform)?;
        if !profile.own_resources_220 {
            return Ok(None);
        }
        for (id, document) in targets {
            let node = self.scoped_role_node(id, document)?;
            if document.root_element().attribute("version") != Some("2.20")
                || !owns_properties(xml::properties(node)?)
            {
                return Err(EditError::ReadOnly.into());
            }
        }
        Ok(Some(profile.prefix))
    }

    fn scoped_role_node<'a, 'i>(
        &mut self,
        id: &ObjectId,
        document: &'a roxmltree::Document<'i>,
    ) -> Result<roxmltree::Node<'a, 'i>, ObjectError> {
        self.reveal_declared_object(id)?;
        let parsed = self.load(id, crate::project::metadata_parser::PropertiesMode::Summary)?;
        let target = parsed
            .objects
            .iter()
            .find(|object| object.metadata.id() == id)
            .ok_or(EditError::Conflict)?;
        let node = document
            .descendants()
            .find(|node| node.is_element() && node.range() == target.range)
            .ok_or(EditError::Conflict)?;
        xml::name(node)?;
        Ok(node)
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

#[derive(Clone, Copy)]
enum RegisterModuleProfile {
    Independent,
    Recorder,
    Unsupported,
}

fn context_node<'doc, 'input>(
    doc: &'doc roxmltree::Document<'input>,
    context: &Context,
) -> Result<roxmltree::Node<'doc, 'input>, ObjectError> {
    doc.descendants()
        .find(|node| node.is_element() && node.range() == context.range)
        .ok_or_else(|| EditError::InvalidXml.into())
}

fn unique_child<'a, 'input>(
    node: roxmltree::Node<'a, 'input>,
    name: &str,
) -> Option<roxmltree::Node<'a, 'input>> {
    let mut nodes = node
        .children()
        .filter(|node| node.has_tag_name((xml::MD, name)));
    nodes.next().filter(|_| nodes.next().is_none())
}

fn literal<'a>(node: roxmltree::Node<'a, '_>) -> Option<&'a str> {
    (node.attributes().len() == 0 && node.children().all(|node| node.is_text()))
        .then(|| node.text())
        .flatten()
}

fn register_module_profile(context: &Context) -> Result<RegisterModuleProfile, ObjectError> {
    let doc = xml::document(&context.input)?;
    let owner = context_node(&doc, context)?;
    let properties = xml::properties(owner)?;
    let mode = unique_child(properties, "WriteMode").and_then(literal);
    let period = unique_child(properties, "InformationRegisterPeriodicity").and_then(literal);
    let calendar_period = matches!(
        period,
        Some("Nonperiodical" | "Second" | "Day" | "Month" | "Quarter" | "Year")
    );
    Ok(match mode {
        Some("Independent") if calendar_period => RegisterModuleProfile::Independent,
        Some("RecorderSubordinate") if calendar_period || period == Some("RecorderPosition") => {
            RegisterModuleProfile::Recorder
        }
        _ => RegisterModuleProfile::Unsupported,
    })
}

fn accumulation_register_module_profile(context: &Context) -> Result<bool, ObjectError> {
    let doc = xml::document(&context.input)?;
    let owner = context_node(&doc, context)?;
    let properties = xml::properties(owner)?;
    Ok(matches!(
        unique_child(properties, "RegisterType").and_then(literal),
        Some("Balance" | "Turnovers")
    ))
}

fn simple_chart_module_descriptor(context: &Context) -> Result<bool, ObjectError> {
    let doc = xml::document(&context.input)?;
    let owner = context_node(&doc, context)?;
    let Some(properties) = unique_child(owner, "Properties") else {
        return Ok(false);
    };
    let empty = |parent, key| {
        unique_child(parent, key).is_some_and(|node| {
            node.attributes().len() == 0 && node.children().all(xml::ignorable_profile_node)
        })
    };
    let property = |key| unique_child(properties, key).and_then(literal);
    if !empty(owner, "ChildObjects")
        || !empty(properties, "Characteristics")
        || property("UseStandardCommands") != Some("true")
    {
        return Ok(false);
    }
    Ok(match context.kind {
        MetadataKind::ChartOfAccounts => {
            property("MaxExtDimensionCount") == Some("0") && empty(properties, "ExtDimensionTypes")
        }
        MetadataKind::ChartOfCalculationTypes => {
            property("DependenceOnCalculationTypes") == Some("DontUse")
                && property("ActionPeriodUse") == Some("false")
                && empty(properties, "BaseCalculationTypes")
        }
        MetadataKind::ChartOfCharacteristicTypes => {
            property("Hierarchical") == Some("false")
                && empty(properties, "CharacteristicExtValues")
                && unique_child(properties, "Type").is_some_and(|node| {
                    node.attributes().len() == 0 && xml::variable_string_type(node)
                })
        }
        _ => false,
    })
}

/// Module creation preserves this exact, flat existing payload without editing it.
fn simple_chart_module_predefined(root: roxmltree::Node<'_, '_>, kind: MetadataKind) -> bool {
    use crate::project::metadata_edit::predefined::{NS, OwnerKind};
    const XSI: &str = "http://www.w3.org/2001/XMLSchema-instance";
    let profile = match kind {
        MetadataKind::ChartOfAccounts => OwnerKind::Accounts,
        MetadataKind::ChartOfCalculationTypes => OwnerKind::CalculationTypes,
        MetadataKind::ChartOfCharacteristicTypes => OwnerKind::Characteristics,
        _ => return false,
    };
    if !root.has_tag_name((NS, "PredefinedData"))
        || root.attributes().len() != 2
        || root.attribute("version") != Some("2.20")
        || root.attribute((XSI, "type")).is_none()
        || profile.validate_payload_type(root).is_err()
    {
        return false;
    }
    let mut items = root
        .children()
        .filter(|node| !xml::ignorable_profile_node(*node));
    let Some(item) = items.next() else {
        return false;
    };
    if items.next().is_some()
        || !item.has_tag_name((NS, "Item"))
        || item.attributes().len() != 1
        || !item.attribute("id").is_some_and(xml::valid_uuid)
    {
        return false;
    }
    let fields = match profile {
        OwnerKind::Accounts => &[
            "Name",
            "Code",
            "Description",
            "AccountType",
            "OffBalance",
            "Order",
            "AccountingFlags",
        ][..],
        OwnerKind::CalculationTypes => &["Name", "Code", "Description", "ActionPeriodIsBase"][..],
        OwnerKind::Characteristics => &["Name", "Code", "Description", "Type", "IsFolder"][..],
        OwnerKind::Catalog => return false,
    };
    let mut children = item
        .children()
        .filter(|node| !xml::ignorable_profile_node(*node));
    fields.iter().all(|&field| {
        let Some(node) = children.next() else {
            return false;
        };
        node.has_tag_name((NS, field))
            && node.attributes().len() == 0
            && match field {
                "Name" => literal(node).is_some_and(|name| {
                    crate::project::metadata_rename::validate_name(name).is_ok()
                }),
                "AccountType" => literal(node) == Some("ActivePassive"),
                "OffBalance" | "ActionPeriodIsBase" | "IsFolder" => literal(node) == Some("false"),
                "AccountingFlags" => node.children().all(xml::ignorable_profile_node),
                "Type" => xml::variable_string_type(node),
                _ => node.children().all(|child| child.is_text()),
            }
    }) && children.next().is_none()
}

fn module_register_chart(
    context: &Context,
    kind: MetadataKind,
) -> Result<Option<(MetadataKind, String)>, ObjectError> {
    let doc = xml::document(&context.input)?;
    let owner = context_node(&doc, context)?;
    let properties = xml::properties(owner)?;
    let value = |name| unique_child(properties, name).and_then(literal);
    let empty = |name| {
        unique_child(properties, name)
            .is_some_and(|node| node.attributes().len() == 0 && node.children().next().is_none())
    };
    let chart = match kind {
        MetadataKind::AccountingRegister if value("Correspondence") == Some("false") => {
            MetadataKind::ChartOfAccounts
        }
        MetadataKind::CalculationRegister
            if value("Periodicity") == Some("Month")
                && value("ActionPeriod") == Some("false")
                && value("BasePeriod") == Some("false")
                && ["Schedule", "ScheduleValue", "ScheduleDate"]
                    .into_iter()
                    .all(empty) =>
        {
            MetadataKind::ChartOfCalculationTypes
        }
        _ => return Ok(None),
    };
    Ok(value(chart.designer_tag())
        .and_then(|value| value.split_once('.'))
        .filter(|(tag, _)| *tag == chart.designer_tag())
        .map(|(_, name)| (chart, name.to_owned())))
}

pub(in crate::project::metadata_workspace) fn document_records_register(
    doc: &roxmltree::Document<'_>,
    name: &str,
    target: &str,
) -> bool {
    const XSI: &str = "http://www.w3.org/2001/XMLSchema-instance";
    let root = doc.root_element();
    if !root.has_tag_name((xml::MD, "MetaDataObject")) || root.attribute("version") != Some("2.20")
    {
        return false;
    }
    let Some(properties) =
        unique_child(root, "Document").and_then(|owner| unique_child(owner, "Properties"))
    else {
        return false;
    };
    if unique_child(properties, "Name").and_then(literal) != Some(name)
        || unique_child(properties, "Posting").and_then(literal) != Some("Allow")
        || !owns_properties(properties)
    {
        return false;
    }
    let Some(records) = unique_child(properties, "RegisterRecords") else {
        return false;
    };
    let mut matches = records
        .children()
        .filter(|node| node.is_element() && node.text() == Some(target));
    matches.next().is_some_and(|node| {
        node.has_tag_name((xml::XR, "Item"))
            && node.attributes().len() == 1
            && node.children().all(|node| node.is_text())
            && node
                .attribute((XSI, "type"))
                .and_then(|value| value.split_once(':'))
                .is_some_and(|(prefix, name)| {
                    name == "MDObjectRef"
                        && node.lookup_namespace_uri(Some(prefix)) == Some(xml::XR)
                })
    }) && matches.next().is_none()
}

fn owns_descriptor(context: &Context) -> Result<bool, ObjectError> {
    let document = xml::document(&context.input)?;
    let node = document
        .descendants()
        .find(|node| node.is_element() && node.range() == context.range)
        .ok_or(EditError::InvalidXml)?;
    Ok(owns_properties(xml::properties(node)?))
}

fn owns_properties(properties: roxmltree::Node<'_, '_>) -> bool {
    let mut ownership = properties
        .children()
        .filter(|property| property.has_tag_name((xml::MD, "ObjectBelonging")));
    let unambiguous = ownership.next().is_none_or(|value| {
        value.text() == Some("Own")
            && value.attributes().len() == 0
            && value.children().all(|node| node.is_text())
    }) && ownership.next().is_none();
    unambiguous
        && !properties
            .children()
            .any(|property| property.has_tag_name((xml::MD, "ExtendedConfigurationObject")))
}

fn extension_profile(
    document: &roxmltree::Document<'_>,
    configuration: &Context,
    platform: Option<&crate::project::build::PlatformVersion>,
) -> Result<ExtensionProfile, ObjectError> {
    let node = document
        .descendants()
        .find(|node| node.is_element() && node.range() == configuration.range)
        .ok_or(EditError::InvalidXml)?;
    extension_profile_at(document, node, platform)
}

fn extension_profile_at(
    document: &roxmltree::Document<'_>,
    node: roxmltree::Node<'_, '_>,
    platform: Option<&crate::project::build::PlatformVersion>,
) -> Result<ExtensionProfile, ObjectError> {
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
        verified_own_modules_220: own_resources_220
            && single("ConfigurationExtensionPurpose") == Some("Customization")
            && single("ConfigurationExtensionCompatibilityMode") == Some("Version8_3_27")
            && platform.is_some_and(|value| value.as_str() == "8.3.27.2342"),
    })
}
