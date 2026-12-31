//! Structural operations resolve live ownership and support through the existing project session.

mod blank_spreadsheet;
mod context;
mod copying;
mod creating;
mod deleting;
mod discovery;
mod document_form;
mod extension;
mod modules;
mod predefined;
mod properties;
mod template_payload;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use super::{ProjectSession, WorkspaceError, xml_context::DescriptorContext};
use crate::project::{
    configurator::ConfiguratorSchema,
    metadata_edit::EditError,
    metadata_model::{MetadataKind, ObjectId},
    metadata_objects::{
        ObjectError, ObjectPlan, ObjectRequest, ObjectResult, ObjectSchema, PreparedObject,
        inventory::{InputChecks, Inputs, output_snapshot},
    },
    metadata_rename::transaction::Guard,
    source_lock::SourceLease,
};
pub use blank_spreadsheet::BlankSpreadsheetSpec;
pub(super) use extension::document_records_register;
pub use template_payload::HtmlCreationLanguage;
use template_payload::{
    ExternalTemplateKind, InitialTemplate, NestedTemplateKind, OwnedTemplateResource,
};

// These fields require the typed register planner for both creation and copying.
fn generic_child(owner: MetadataKind, kind: MetadataKind) -> bool {
    !(owner == MetadataKind::AccumulationRegister
        && matches!(
            kind,
            MetadataKind::Resource | MetadataKind::Dimension | MetadataKind::Attribute
        ))
}

impl ProjectSession {
    pub(super) fn can_preview_module_creation(&mut self, owner: &ObjectId) -> bool {
        let roles = if self.structural_extension() {
            self.extension_module_roles(owner)
        } else {
            self.missing_module_roles(owner)
        };
        roles.is_ok_and(|roles| {
            roles.into_iter().any(|role| {
                self.preview_object(&ObjectRequest::CreateModule {
                    owner: owner.clone(),
                    role,
                })
                .is_ok()
            })
        })
    }

    /// Discover valid owner/kind pairs from the existing configurator schema.
    ///
    /// # Errors
    /// Rejects a missing parent instead of inventing a descriptor path.
    pub fn object_schema(
        &mut self,
        parent: Option<&ObjectId>,
    ) -> Result<ObjectSchema, ObjectError> {
        self.object_schema_with_context(parent)
            .map(|(schema, _)| schema)
    }

    /// Return the facts used by structural discovery at the current generation.
    ///
    /// # Errors
    /// Returns the usual object schema errors.
    pub fn object_schema_with_context(
        &mut self,
        parent: Option<&ObjectId>,
    ) -> Result<(ObjectSchema, super::XmlContext), ObjectError> {
        let parent = self.canonical_parent(parent);
        let module_owner = parent
            .as_ref()
            .unwrap_or_else(|| self.source.root().id())
            .clone();
        let extension = self.structural_extension();
        let module_roles = if extension {
            self.extension_module_roles(&module_owner)?
        } else {
            self.missing_module_roles(&module_owner)?
        };
        let (mut kinds, name_prefix, root) = if extension {
            self.extension_schema(parent.as_ref())?
        } else if let Some(parent) = parent.as_ref() {
            (
                self.child_creation_kinds(parent)?,
                None,
                self.root_xml.clone(),
            )
        } else {
            let (kinds, root) = self.root_creation_kinds()?;
            (kinds, None, root)
        };
        let context = self.object_xml_context(parent.as_ref(), root);
        let optional_properties = self.structural_optional_fields(parent.as_ref(), &mut kinds)?;
        let operations = if extension {
            if kinds.is_empty() && module_roles.is_empty() {
                Vec::new()
            } else {
                vec!["create"]
            }
        } else {
            vec!["create", "copy", "delete"]
        };
        let schema = ObjectSchema {
            schema_version: 1,
            name_prefix,
            optional_properties,
            required_properties: kinds
                .iter()
                .copied()
                .filter_map(|kind| {
                    let required =
                        crate::project::metadata_objects::templates::required_properties_at(
                            kind,
                            &ObjectId::from_parts(parent.as_ref(), kind.as_str(), "Object"),
                        );
                    (!required.is_empty()).then(|| {
                        (
                            kind.as_str().to_owned(),
                            required.iter().map(|key| (*key).to_owned()).collect(),
                        )
                    })
                })
                .collect(),
            reference_properties: kinds
                .iter()
                .copied()
                .filter_map(|kind| {
                    let keys: Vec<_> =
                        crate::project::metadata_edit::reference_lists::rules(kind.designer_tag())
                            .filter(|rule| {
                                rule.domain
                            != crate::project::metadata_edit::reference_lists::EXTERNAL_TABLE_FIELDS
                            })
                            .map(|rule| rule.property.to_owned())
                            .collect();
                    (!keys.is_empty()).then(|| (kind.as_str().to_owned(), keys))
                })
                .collect(),
            type_properties: kinds
                .iter()
                .copied()
                .filter_map(|kind| {
                    let id = ObjectId::from_parts(parent.as_ref(), kind.as_str(), "Object");
                    let keys: Vec<_> = crate::project::metadata_edit::type_sets::rules(&id)
                        .map(|rule| rule.property.to_owned())
                        .collect();
                    (!keys.is_empty()).then(|| (kind.as_str().to_owned(), keys))
                })
                .collect(),
            unique_properties: kinds
                .iter()
                .filter_map(|kind| {
                    crate::project::metadata_objects::templates::unique_property(*kind)
                        .map(|key| (kind.as_str().to_owned(), vec![key.to_owned()]))
                })
                .collect(),
            kinds,
            parent,
            module_roles,
            operations,
            prepared_plans: true,
        };
        Ok((schema, context))
    }

    fn child_creation_kinds(
        &mut self,
        parent: &ObjectId,
    ) -> Result<Vec<MetadataKind>, ObjectError> {
        let kind = self.reveal_declared_object(parent)?.kind;
        if kind == MetadataKind::Queue
            && !self.queue_writes_supported(parent, &mut Inputs::default())?
        {
            return Ok(Vec::new());
        }
        Ok(ConfiguratorSchema::collections(kind)
            .iter()
            .copied()
            .filter(|child| generic_child(kind, *child))
            .collect())
    }

    fn root_creation_kinds(
        &mut self,
    ) -> Result<(Vec<MetadataKind>, DescriptorContext), ObjectError> {
        let root = self.source.root().id().clone();
        let context = self.object_context(&root, &mut Inputs::default())?;
        let document = crate::project::metadata_objects::xml::document(&context.input)?;
        let root = document.root_element();
        let (palette, queue) = self.modern_root_flags(root);
        let kinds = MetadataKind::ALL
            .iter()
            .copied()
            .filter(|kind| {
                kind.collection_folder().is_some()
                    && (*kind != MetadataKind::PaletteColor || palette)
                    && (*kind != MetadataKind::Queue || queue)
            })
            .collect();
        Ok((
            kinds,
            DescriptorContext::from_xml(root, self.project().configuration().project_type()),
        ))
    }

    fn structural_optional_fields(
        &mut self,
        parent: Option<&ObjectId>,
        kinds: &mut Vec<MetadataKind>,
    ) -> Result<BTreeMap<String, Vec<String>>, ObjectError> {
        if kinds.contains(&MetadataKind::ExternalDataFunction) {
            return Ok(BTreeMap::from([(
                MetadataKind::ExternalDataFunction.as_str().to_owned(),
                vec!["Type".to_owned()],
            )]));
        }
        let root_options: BTreeMap<_, _> = [
            (MetadataKind::XDTOPackage, "Namespace"),
            (MetadataKind::PaletteColor, "Color"),
        ]
        .into_iter()
        .filter(|(kind, _)| kinds.contains(kind))
        .map(|(kind, field)| (kind.as_str().to_owned(), vec![field.to_owned()]))
        .collect();
        if !root_options.is_empty() {
            return Ok(root_options);
        }
        if kinds.contains(&MetadataKind::PredefinedItem) {
            if let Some(parent) = parent
                && let Some(fields) = self.predefined_creation_fields(parent)?
            {
                return Ok(BTreeMap::from([(
                    MetadataKind::PredefinedItem.as_str().to_owned(),
                    fields,
                )]));
            }
            kinds.retain(|kind| *kind != MetadataKind::PredefinedItem);
        }
        Ok(BTreeMap::new())
    }

    /// Prepare registration, descriptor and exact initial contents in one plan.
    ///
    /// # Errors
    /// Rejects invalid contents, unsupported Designer profiles, or ordinary creation conflicts.
    pub fn preview_create_common_text_template(
        &self,
        name: &str,
        bytes: &[u8],
    ) -> Result<ObjectPlan, ObjectError> {
        self.preview_create_template(name, InitialTemplate::Text(bytes))
    }

    /// Prepare a one-language HTML template creation from exact local bytes.
    ///
    /// # Errors
    /// Rejects unregistered languages, unsafe page names and unsupported sources.
    pub fn preview_create_common_html_template(
        &self,
        name: &str,
        language: &ObjectId,
        bytes: &[u8],
    ) -> Result<ObjectPlan, ObjectError> {
        self.preview_create_template(name, InitialTemplate::Html { language, bytes })
    }

    /// Plan registration, descriptor and opaque payload for a common binary template.
    ///
    /// # Errors
    /// Rejects unsupported profiles, invalid payload size and occupied destinations.
    pub fn preview_create_common_binary_template(
        &self,
        name: &str,
        bytes: &[u8],
    ) -> Result<ObjectPlan, ObjectError> {
        self.preview_create_template(name, InitialTemplate::Binary(bytes))
    }

    /// Apply a reviewed binary template creation using the exact same bytes.
    ///
    /// # Errors
    /// Rejects stale source, protected destinations and changed payloads.
    pub fn apply_create_common_binary_template(
        &mut self,
        prepared: &PreparedObject,
        bytes: &[u8],
    ) -> Result<ObjectResult, ObjectError> {
        self.publish_object_plan(prepared, Some(InitialTemplate::Binary(bytes)))
    }

    /// Plan registration, descriptor and exact XML for a common spreadsheet template.
    /// # Errors
    /// Rejects unsupported versions, malformed spreadsheet XML and occupied destinations.
    pub fn preview_create_common_spreadsheet_template(
        &self,
        name: &str,
        bytes: &[u8],
    ) -> Result<ObjectPlan, ObjectError> {
        self.preview_create_template(name, InitialTemplate::Spreadsheet(bytes))
    }

    /// Create a common spreadsheet from a reviewed plan and identical XML bytes.
    /// # Errors
    /// Rejects stale plans, protected destinations and changed payloads.
    pub fn apply_create_common_spreadsheet_template(
        &mut self,
        prepared: &PreparedObject,
        bytes: &[u8],
    ) -> Result<ObjectResult, ObjectError> {
        self.publish_object_plan(prepared, Some(InitialTemplate::Spreadsheet(bytes)))
    }

    /// Plan creation of a nested spreadsheet under a registered own document.
    /// # Errors
    /// Rejects invalid XML, unsupported ownership or profile, and occupied paths.
    pub fn preview_create_document_spreadsheet_template(
        &self,
        document: &ObjectId,
        name: &str,
        bytes: &[u8],
    ) -> Result<ObjectPlan, ObjectError> {
        self.preview_create_nested_template(
            document,
            name,
            bytes,
            NestedTemplateKind::Spreadsheet(MetadataKind::Document),
        )
    }

    /// Plan creation of a nested spreadsheet under a registered own report.
    /// # Errors
    /// Rejects invalid XML, unsupported ownership or profile, and occupied paths.
    pub fn preview_create_report_spreadsheet_template(
        &self,
        report: &ObjectId,
        name: &str,
        bytes: &[u8],
    ) -> Result<ObjectPlan, ObjectError> {
        self.preview_create_nested_template(
            report,
            name,
            bytes,
            NestedTemplateKind::Spreadsheet(MetadataKind::Report),
        )
    }

    /// Plan creation of a nested spreadsheet under a registered own data processor.
    /// # Errors
    /// Rejects invalid XML, unsupported ownership or profile, and occupied paths.
    pub fn preview_create_data_processor_spreadsheet_template(
        &self,
        processor: &ObjectId,
        name: &str,
        bytes: &[u8],
    ) -> Result<ObjectPlan, ObjectError> {
        self.preview_create_nested_template(
            processor,
            name,
            bytes,
            NestedTemplateKind::Spreadsheet(MetadataKind::DataProcessor),
        )
    }

    /// Plan creation of a spreadsheet in a standalone external report or processor.
    /// # Errors
    /// Rejects unsupported ownership, XML, profile or occupied paths.
    pub fn preview_create_external_spreadsheet_template(
        &self,
        owner: &ObjectId,
        name: &str,
        bytes: &[u8],
    ) -> Result<ObjectPlan, ObjectError> {
        self.preview_create_nested_template(
            owner,
            name,
            bytes,
            NestedTemplateKind::External(ExternalTemplateKind::Spreadsheet),
        )
    }

    /// Plan creation of a text template in a standalone external report or processor.
    /// # Errors
    /// Rejects unsupported ownership, encoding, profile or occupied paths.
    pub fn preview_create_external_text_template(
        &self,
        owner: &ObjectId,
        name: &str,
        bytes: &[u8],
    ) -> Result<ObjectPlan, ObjectError> {
        self.preview_create_nested_template(
            owner,
            name,
            bytes,
            NestedTemplateKind::External(ExternalTemplateKind::Text),
        )
    }

    /// Plan creation of a binary template in a standalone external report or processor.
    /// # Errors
    /// Rejects unsupported ownership, payload size, profile or occupied paths.
    pub fn preview_create_external_binary_template(
        &self,
        owner: &ObjectId,
        name: &str,
        bytes: &[u8],
    ) -> Result<ObjectPlan, ObjectError> {
        self.preview_create_nested_template(
            owner,
            name,
            bytes,
            NestedTemplateKind::External(ExternalTemplateKind::Binary),
        )
    }

    /// Plan a standalone EPF XML 2.20 HTML template with one explicitly selected Russian page.
    ///
    /// # Errors
    /// Rejects unsupported language, ownership, profile, encoding or occupied paths.
    pub fn preview_create_external_html_template(
        &self,
        owner: &ObjectId,
        name: &str,
        language: &str,
        bytes: &[u8],
    ) -> Result<ObjectPlan, ObjectError> {
        if language != "ru" {
            return Err(crate::project::metadata_objects::invalid(
                "language",
                "unsupported_language",
            ));
        }
        self.preview_create_nested_template(
            owner,
            name,
            bytes,
            NestedTemplateKind::External(ExternalTemplateKind::HtmlRu),
        )
    }

    /// Prepare a document text template with reviewed initial bytes in XML 2.20 or 2.21.
    ///
    /// # Errors
    /// Rejects unsupported ownership and profiles, occupied names and invalid contents.
    pub fn preview_create_document_text_template(
        &self,
        owner: &ObjectId,
        name: &str,
        bytes: &[u8],
    ) -> Result<ObjectPlan, ObjectError> {
        self.preview_create_nested_template(
            owner,
            name,
            bytes,
            NestedTemplateKind::OwnedResource(OwnedTemplateResource::DocumentText),
        )
    }

    /// Publish a reviewed document text template without changing other resources.
    ///
    /// # Errors
    /// Rejects stale plans, protected destinations and changed payload bytes.
    pub fn apply_create_document_text_template(
        &mut self,
        prepared: &PreparedObject,
        bytes: &[u8],
    ) -> Result<ObjectResult, ObjectError> {
        self.apply_create_nested_template(
            prepared,
            bytes,
            NestedTemplateKind::OwnedResource(OwnedTemplateResource::DocumentText),
        )
    }

    /// Prepare a data processor text template with reviewed initial bytes in XML 2.20–2.22.
    ///
    /// # Errors
    /// Rejects unsupported ownership and profiles, occupied names and invalid contents.
    pub fn preview_create_data_processor_text_template(
        &self,
        owner: &ObjectId,
        name: &str,
        bytes: &[u8],
    ) -> Result<ObjectPlan, ObjectError> {
        self.preview_create_nested_template(
            owner,
            name,
            bytes,
            NestedTemplateKind::OwnedResource(OwnedTemplateResource::DataProcessorText),
        )
    }

    /// Publish a reviewed data processor text template without changing other resources.
    ///
    /// # Errors
    /// Rejects stale plans, protected destinations and changed payload bytes.
    pub fn apply_create_data_processor_text_template(
        &mut self,
        prepared: &PreparedObject,
        bytes: &[u8],
    ) -> Result<ObjectResult, ObjectError> {
        self.apply_create_nested_template(
            prepared,
            bytes,
            NestedTemplateKind::OwnedResource(OwnedTemplateResource::DataProcessorText),
        )
    }

    /// Prepare a report text template with reviewed initial bytes in XML 2.20–2.21.
    ///
    /// # Errors
    /// Rejects unsupported ownership and profiles, occupied names and invalid contents.
    pub fn preview_create_report_text_template(
        &self,
        owner: &ObjectId,
        name: &str,
        bytes: &[u8],
    ) -> Result<ObjectPlan, ObjectError> {
        self.preview_create_nested_template(
            owner,
            name,
            bytes,
            NestedTemplateKind::OwnedResource(OwnedTemplateResource::ReportText),
        )
    }

    /// Publish a reviewed report text template without changing other resources.
    ///
    /// # Errors
    /// Rejects stale plans, protected destinations and changed payload bytes.
    pub fn apply_create_report_text_template(
        &mut self,
        prepared: &PreparedObject,
        bytes: &[u8],
    ) -> Result<ObjectResult, ObjectError> {
        self.apply_create_nested_template(
            prepared,
            bytes,
            NestedTemplateKind::OwnedResource(OwnedTemplateResource::ReportText),
        )
    }

    /// Prepare a document binary template with reviewed initial bytes in XML 2.20–2.22.
    ///
    /// # Errors
    /// Rejects unsupported ownership and profiles, occupied names and invalid contents.
    pub fn preview_create_document_binary_template(
        &self,
        owner: &ObjectId,
        name: &str,
        bytes: &[u8],
    ) -> Result<ObjectPlan, ObjectError> {
        self.preview_create_nested_template(
            owner,
            name,
            bytes,
            NestedTemplateKind::OwnedResource(OwnedTemplateResource::DocumentBinary),
        )
    }

    /// Publish a reviewed document binary template without changing other resources.
    ///
    /// # Errors
    /// Rejects stale plans, protected destinations and changed payload bytes.
    pub fn apply_create_document_binary_template(
        &mut self,
        prepared: &PreparedObject,
        bytes: &[u8],
    ) -> Result<ObjectResult, ObjectError> {
        self.apply_create_nested_template(
            prepared,
            bytes,
            NestedTemplateKind::OwnedResource(OwnedTemplateResource::DocumentBinary),
        )
    }

    /// Prepare a data processor binary template with reviewed initial bytes in XML 2.20–2.21.
    ///
    /// # Errors
    /// Rejects unsupported ownership and profiles, occupied names and invalid contents.
    pub fn preview_create_data_processor_binary_template(
        &self,
        owner: &ObjectId,
        name: &str,
        bytes: &[u8],
    ) -> Result<ObjectPlan, ObjectError> {
        self.preview_create_nested_template(
            owner,
            name,
            bytes,
            NestedTemplateKind::OwnedResource(OwnedTemplateResource::DataProcessorBinary),
        )
    }

    /// Publish a reviewed document binary template without changing other resources.
    ///
    /// # Errors
    /// Rejects stale plans, protected destinations and changed payload bytes.
    pub fn apply_create_data_processor_binary_template(
        &mut self,
        prepared: &PreparedObject,
        bytes: &[u8],
    ) -> Result<ObjectResult, ObjectError> {
        self.apply_create_nested_template(
            prepared,
            bytes,
            NestedTemplateKind::OwnedResource(OwnedTemplateResource::DataProcessorBinary),
        )
    }

    /// Prepare a report binary template with reviewed initial bytes in XML 2.20–2.21.
    ///
    /// # Errors
    /// Rejects unsupported ownership and profiles, occupied names and invalid contents.
    pub fn preview_create_report_binary_template(
        &self,
        owner: &ObjectId,
        name: &str,
        bytes: &[u8],
    ) -> Result<ObjectPlan, ObjectError> {
        self.preview_create_nested_template(
            owner,
            name,
            bytes,
            NestedTemplateKind::OwnedResource(OwnedTemplateResource::ReportBinary),
        )
    }

    /// Publish a reviewed document binary template without changing other resources.
    ///
    /// # Errors
    /// Rejects stale plans, protected destinations and changed payload bytes.
    pub fn apply_create_report_binary_template(
        &mut self,
        prepared: &PreparedObject,
        bytes: &[u8],
    ) -> Result<ObjectResult, ObjectError> {
        self.apply_create_nested_template(
            prepared,
            bytes,
            NestedTemplateKind::OwnedResource(OwnedTemplateResource::ReportBinary),
        )
    }

    /// Plan an owned data processor HTML template with one registered language.
    /// # Errors
    /// Rejects unsupported ownership, XML profiles, language, name or input bytes.
    pub fn preview_create_data_processor_html_template(
        &self,
        owner: &ObjectId,
        name: &str,
        language: &ObjectId,
        bytes: &[u8],
    ) -> Result<ObjectPlan, ObjectError> {
        self.preview_create_nested_template(
            owner,
            name,
            bytes,
            NestedTemplateKind::DataProcessorHtml(language),
        )
    }

    /// Apply a reviewed one-page HTML template creation.
    /// # Errors
    /// Rejects stale snapshots, protected destinations and modified input bytes.
    pub fn apply_create_data_processor_html_template(
        &mut self,
        prepared: &PreparedObject,
        language: &ObjectId,
        bytes: &[u8],
    ) -> Result<ObjectResult, ObjectError> {
        self.apply_create_nested_template(
            prepared,
            bytes,
            NestedTemplateKind::DataProcessorHtml(language),
        )
    }

    fn preview_create_nested_template(
        &self,
        owner: &ObjectId,
        name: &str,
        bytes: &[u8],
        template: NestedTemplateKind<'_>,
    ) -> Result<ObjectPlan, ObjectError> {
        self.object_plan(
            &ObjectRequest::Create {
                kind: MetadataKind::Template,
                name: name.to_owned(),
                parent: Some(owner.clone()),
                template: None,
                property_values: BTreeMap::new(),
                property_references: BTreeMap::new(),
                property_types: BTreeMap::new(),
            },
            None,
            Some(template.initial(bytes, owner)),
        )
    }

    /// Apply a reviewed document spreadsheet creation with identical XML bytes.
    /// # Errors
    /// Rejects invalid or stale plans, changed bytes and protected destinations.
    pub fn apply_create_document_spreadsheet_template(
        &mut self,
        prepared: &PreparedObject,
        bytes: &[u8],
    ) -> Result<ObjectResult, ObjectError> {
        self.apply_create_nested_template(
            prepared,
            bytes,
            NestedTemplateKind::Spreadsheet(MetadataKind::Document),
        )
    }

    /// Apply a reviewed report spreadsheet creation with identical XML bytes.
    /// # Errors
    /// Rejects invalid or stale plans, changed bytes and protected destinations.
    pub fn apply_create_report_spreadsheet_template(
        &mut self,
        prepared: &PreparedObject,
        bytes: &[u8],
    ) -> Result<ObjectResult, ObjectError> {
        self.apply_create_nested_template(
            prepared,
            bytes,
            NestedTemplateKind::Spreadsheet(MetadataKind::Report),
        )
    }

    /// Apply a reviewed data processor spreadsheet creation with identical XML bytes.
    /// # Errors
    /// Rejects invalid or stale plans, changed bytes and protected destinations.
    pub fn apply_create_data_processor_spreadsheet_template(
        &mut self,
        prepared: &PreparedObject,
        bytes: &[u8],
    ) -> Result<ObjectResult, ObjectError> {
        self.apply_create_nested_template(
            prepared,
            bytes,
            NestedTemplateKind::Spreadsheet(MetadataKind::DataProcessor),
        )
    }

    /// Apply a reviewed external spreadsheet creation with identical XML bytes.
    /// # Errors
    /// Rejects stale plans, changed bytes, and unsupported or protected owners.
    pub fn apply_create_external_spreadsheet_template(
        &mut self,
        prepared: &PreparedObject,
        bytes: &[u8],
    ) -> Result<ObjectResult, ObjectError> {
        self.apply_create_nested_template(
            prepared,
            bytes,
            NestedTemplateKind::External(ExternalTemplateKind::Spreadsheet),
        )
    }

    /// Apply a reviewed external text template creation with identical bytes.
    /// # Errors
    /// Rejects stale plans, changed bytes, and unsupported or protected owners.
    pub fn apply_create_external_text_template(
        &mut self,
        prepared: &PreparedObject,
        bytes: &[u8],
    ) -> Result<ObjectResult, ObjectError> {
        self.apply_create_nested_template(
            prepared,
            bytes,
            NestedTemplateKind::External(ExternalTemplateKind::Text),
        )
    }

    /// Apply a reviewed external binary template creation with identical bytes.
    /// # Errors
    /// Rejects stale plans, changed bytes, and unsupported or protected owners.
    pub fn apply_create_external_binary_template(
        &mut self,
        prepared: &PreparedObject,
        bytes: &[u8],
    ) -> Result<ObjectResult, ObjectError> {
        self.apply_create_nested_template(
            prepared,
            bytes,
            NestedTemplateKind::External(ExternalTemplateKind::Binary),
        )
    }

    /// Apply a reviewed standalone EPF HTML template plan with identical page bytes.
    ///
    /// # Errors
    /// Rejects unsupported language, changed bytes, stale plans or protected owners.
    pub fn apply_create_external_html_template(
        &mut self,
        prepared: &PreparedObject,
        language: &str,
        bytes: &[u8],
    ) -> Result<ObjectResult, ObjectError> {
        if language != "ru" {
            return Err(crate::project::metadata_objects::invalid(
                "language",
                "unsupported_language",
            ));
        }
        self.apply_create_nested_template(
            prepared,
            bytes,
            NestedTemplateKind::External(ExternalTemplateKind::HtmlRu),
        )
    }

    fn apply_create_nested_template(
        &mut self,
        prepared: &PreparedObject,
        bytes: &[u8],
        template: NestedTemplateKind<'_>,
    ) -> Result<ObjectResult, ObjectError> {
        let ObjectRequest::Create {
            parent: Some(owner),
            ..
        } = &prepared.request
        else {
            return Err(EditError::UnsupportedValue.into());
        };
        self.publish_object_plan(prepared, Some(template.initial(bytes, owner)))
    }

    fn preview_create_template(
        &self,
        name: &str,
        initial: InitialTemplate<'_>,
    ) -> Result<ObjectPlan, ObjectError> {
        self.object_plan(
            &ObjectRequest::Create {
                kind: MetadataKind::CommonTemplate,
                name: name.to_owned(),
                parent: None,
                template: None,
                property_values: BTreeMap::new(),
                property_references: BTreeMap::new(),
                property_types: BTreeMap::new(),
            },
            None,
            Some(initial),
        )
    }

    /// Apply a reviewed creation with the same initial text bytes.
    ///
    /// # Errors
    /// Rejects unexpected operations, stale inputs, mismatched contents, or protected files.
    pub fn apply_create_common_text_template(
        &mut self,
        prepared: &PreparedObject,
        bytes: &[u8],
    ) -> Result<ObjectResult, ObjectError> {
        self.publish_object_plan(prepared, Some(InitialTemplate::Text(bytes)))
    }

    /// Apply a reviewed HTML template creation with the same language and bytes.
    ///
    /// # Errors
    /// Rejects stale source or different bytes, language, identities or destinations.
    pub fn apply_create_common_html_template(
        &mut self,
        prepared: &PreparedObject,
        language: &ObjectId,
        bytes: &[u8],
    ) -> Result<ObjectResult, ObjectError> {
        self.publish_object_plan(prepared, Some(InitialTemplate::Html { language, bytes }))
    }

    /// Allocate all new identities once and compute a source-only structural preview.
    ///
    /// # Errors
    /// Rejects unsupported ownership, invalid identities, collisions and protected source paths.
    pub fn preview_object(&mut self, request: &ObjectRequest) -> Result<ObjectPlan, ObjectError> {
        self.object_plan(request, None, None)
    }

    /// Rebuild an exact saved plan without trusting its serialized display-only file diffs.
    ///
    /// # Errors
    /// Rejects changed inputs, changed identity allocations or changed computed output.
    pub fn preview_prepared_object(
        &mut self,
        prepared: &PreparedObject,
    ) -> Result<ObjectPlan, ObjectError> {
        self.preview_prepared_object_with_payload(prepared, None)
    }

    fn preview_prepared_object_with_payload(
        &self,
        prepared: &PreparedObject,
        initial_template: Option<InitialTemplate<'_>>,
    ) -> Result<ObjectPlan, ObjectError> {
        let plan = self.object_plan(
            &prepared.request,
            Some(&prepared.identities),
            initial_template,
        )?;
        if plan.prepared.source_snapshot != prepared.source_snapshot
            || plan.prepared.expected_output_snapshot != prepared.expected_output_snapshot
        {
            return Err(EditError::Conflict.into());
        }
        Ok(plan)
    }

    /// Publish the reviewed multi-file operation under the shared lock and recovery journal.
    ///
    /// # Errors
    /// Incoming references require explicit force; conflicts or protected files prevent any write.
    pub fn apply_object(&mut self, prepared: &PreparedObject) -> Result<ObjectResult, ObjectError> {
        self.publish_object_plan(prepared, None)
    }

    fn publish_object_plan(
        &mut self,
        prepared: &PreparedObject,
        initial_template: Option<InitialTemplate<'_>>,
    ) -> Result<ObjectResult, ObjectError> {
        let guard = Guard::acquire(self.project().root())?;
        guard.check_clear(self.project().source())?;
        let plan = self.preview_prepared_object_with_payload(prepared, initial_template)?;
        if matches!(prepared.request, ObjectRequest::Delete { force: false, .. })
            && !plan.references.is_empty()
        {
            return Err(ObjectError::ReviewRequired(plan.references));
        }
        let paths: Vec<_> = plan
            .inputs
            .iter()
            .map(|path| self.project().source().join(path))
            .collect();
        let _lease =
            SourceLease::acquire_batch(self.project().root(), &paths).map_err(lock_error)?;
        plan.input_checks.verify(self.project().source())?;
        self.generation
            .checked_add(1)
            .ok_or(WorkspaceError::GenerationExhausted)?;
        let histories: Vec<_> = self
            .edit_history
            .keys()
            .filter(|id| {
                self.source
                    .object_descriptor(id.object())
                    .ok()
                    .flatten()
                    .is_some_and(|location| {
                        plan.files.iter().any(|file| file.path == location.path)
                    })
            })
            .cloned()
            .collect();
        guard.publish_files(self.project().source(), &plan.files, &plan.directories)?;
        for id in histories {
            self.edit_history.remove(&id);
        }
        let paths: Vec<_> = plan.files.iter().map(|file| file.path.clone()).collect();
        let refresh = self
            .changed_paths(&paths)
            .map_err(|error| ObjectError::Committed(Box::new(error)))?;
        if let Some(id) = &plan.object_id {
            self.reveal_declared_object(id)
                .map_err(|error| ObjectError::Committed(Box::new(error)))?;
        }
        Ok(ObjectResult {
            object_id: plan.object_id,
            snapshot: plan.prepared.expected_output_snapshot,
            refresh,
        })
    }

    fn object_plan(
        &self,
        request: &ObjectRequest,
        identities: Option<&BTreeMap<String, String>>,
        initial_template: Option<InitialTemplate<'_>>,
    ) -> Result<ObjectPlan, ObjectError> {
        let source = self.source.reopen().map_err(WorkspaceError::Source)?;
        let mut current = Self::open(source)?;
        current.source_protections = self.source_protections.clone();
        let mut inputs = Inputs::default();
        let payload = if let Some(initial) = initial_template {
            current.validate_template_creation(request, initial)?;
            Some(initial.resolve(&current, &mut inputs)?)
        } else {
            None
        };
        current.validate_structural_request(request, &mut inputs)?;
        let mut plan = match request {
            ObjectRequest::CreateDocumentForm { .. } => {
                current.create_document_form(request, identities, &mut inputs)?
            }
            ObjectRequest::CreateModule { owner, role } => {
                current.create_module(owner, *role, request, &mut inputs)?
            }
            ObjectRequest::Copy {
                source,
                name,
                parent,
                ..
            } => current.copy_object(
                source,
                name,
                parent.as_ref(),
                request,
                identities,
                &mut inputs,
            )?,
            ObjectRequest::Create {
                kind,
                name,
                parent,
                template,
                ..
            } => {
                if *kind == MetadataKind::PredefinedItem && template.is_none() {
                    current.create_predefined(
                        name,
                        parent.as_ref(),
                        request,
                        identities,
                        &mut inputs,
                    )?
                } else if let Some(template) = template {
                    if current.reveal_declared_object(template)?.kind != *kind {
                        return Err(crate::project::metadata_objects::invalid(
                            "template",
                            "kind_mismatch",
                        ));
                    }
                    current.copy_object(
                        template,
                        name,
                        parent.as_ref(),
                        request,
                        identities,
                        &mut inputs,
                    )?
                } else {
                    current.create_object(
                        *kind,
                        name,
                        parent.as_ref(),
                        request,
                        creating::CreationData {
                            identities,
                            payload: payload.as_ref(),
                        },
                        &mut inputs,
                    )?
                }
            }
            ObjectRequest::Delete { object, .. } => {
                current.delete_object(object, request, identities, &mut inputs)?
            }
        };
        if !matches!(
            request,
            ObjectRequest::Create {
                kind: MetadataKind::PredefinedItem,
                template: None,
                ..
            }
        ) {
            current.object_properties(&mut plan, &mut inputs)?;
        }
        current.finalize_object_plan(
            plan,
            &inputs,
            payload.is_some() || matches!(request, ObjectRequest::CreateDocumentForm { .. }),
        )
    }

    fn finalize_object_plan(
        &mut self,
        mut plan: ObjectPlan,
        inputs: &Inputs,
        has_payload: bool,
    ) -> Result<ObjectPlan, ObjectError> {
        plan.inputs = inputs
            .files
            .iter()
            .filter(|(_, bytes)| bytes.is_some())
            .map(|(path, _)| path.clone())
            .chain(inputs.observed.keys().cloned())
            .collect();
        plan.inputs.sort();
        plan.inputs.dedup();
        plan.input_checks = InputChecks::capture(inputs)?;
        plan.files.sort_by(|left, right| left.path.cmp(&right.path));
        plan.directories
            .sort_by(|left, right| left.path.cmp(&right.path));
        plan.prepared.source_snapshot = inputs.snapshot(&plan.prepared.request)?;
        plan.prepared.expected_output_snapshot = output_snapshot(&plan);
        if has_payload
            && plan
                .files
                .iter()
                .any(|file| self.source_protections.blocks(&file.path, None))
        {
            return Err(EditError::ReadOnly.into());
        }
        self.object_support(&plan)?;
        Ok(plan)
    }

    fn validate_template_creation(
        &mut self,
        request: &ObjectRequest,
        initial: InitialTemplate<'_>,
    ) -> Result<(), ObjectError> {
        let ObjectRequest::Create {
            kind,
            parent,
            template: None,
            property_values,
            property_references,
            property_types,
            ..
        } = request
        else {
            return Err(EditError::UnsupportedValue.into());
        };
        if self.structural_extension()
            || !property_values.is_empty()
            || !property_references.is_empty()
            || !property_types.is_empty()
        {
            return Err(EditError::UnsupportedValue.into());
        }
        let nested_owner = match (initial, *kind, parent.as_ref()) {
            (
                InitialTemplate::NestedSpreadsheet(_, owner, owner_kind)
                | InitialTemplate::BlankSpreadsheet(_, Some((owner, owner_kind))),
                MetadataKind::Template,
                Some(parent),
            ) if owner == parent => Some((owner, owner_kind)),
            (
                InitialTemplate::OwnedResource(_, owner, resource),
                MetadataKind::Template,
                Some(parent),
            ) if owner == parent => Some((owner, resource.owner())),
            (
                InitialTemplate::DataProcessorHtml { owner, .. },
                MetadataKind::Template,
                Some(parent),
            ) if owner == parent => Some((owner, MetadataKind::DataProcessor)),
            (InitialTemplate::External(_, owner, _), MetadataKind::Template, Some(parent))
                if owner == parent && self.source.root().id() == owner =>
            {
                None
            }
            (
                InitialTemplate::NestedSpreadsheet(..)
                | InitialTemplate::BlankSpreadsheet(_, Some(_))
                | InitialTemplate::External(..)
                | InitialTemplate::OwnedResource(..)
                | InitialTemplate::DataProcessorHtml { .. },
                _,
                _,
            ) => {
                return Err(EditError::UnsupportedValue.into());
            }
            (_, MetadataKind::CommonTemplate, None) => None,
            _ => return Err(EditError::UnsupportedValue.into()),
        };
        if let Some((owner, kind)) = nested_owner {
            let owner = self.reveal_declared_object(owner)?;
            if owner.kind != kind || owner.parent.is_some() {
                return Err(ObjectError::Unsupported(owner.kind));
            }
        }
        Ok(())
    }

    fn validate_structural_request(
        &mut self,
        request: &ObjectRequest,
        inputs: &mut Inputs,
    ) -> Result<(), ObjectError> {
        if self.structural_extension() {
            match request {
                ObjectRequest::Create {
                    kind,
                    name,
                    parent,
                    template: None,
                    ..
                } => {
                    self.validate_extension_create(*kind, name, parent.as_ref(), inputs)?;
                }
                ObjectRequest::CreateModule { owner, role }
                    if self
                        .allowed_extension_module_roles(owner, inputs)?
                        .contains(role) => {}
                _ => return Err(EditError::ReadOnly.into()),
            }
        }
        Ok(())
    }

    fn check_object_inputs(&self, inputs: &[std::path::PathBuf]) -> Result<(), EditError> {
        for path in inputs {
            if self.source_protections.blocks(path, None) {
                return Err(EditError::ReadOnly);
            }
        }
        SourceLease::check_many(
            self.project().root(),
            &inputs
                .iter()
                .map(|path| self.project().source().join(path))
                .collect::<Vec<_>>(),
        )
        .map_err(lock_error)
    }

    fn object_support(&mut self, plan: &ObjectPlan) -> Result<(), ObjectError> {
        self.check_object_inputs(&plan.inputs)?;
        let existing: Vec<_> = plan
            .files
            .iter()
            .filter(|file| file.before.is_some())
            .map(|file| file.path.clone())
            .collect();
        for path in &existing {
            if self.source_protections.blocks(path, None) {
                return Err(EditError::ReadOnly.into());
            }
        }
        let mut permission_paths: Vec<_> = existing
            .into_iter()
            .filter(|path| path != std::path::Path::new("ConfigDumpInfo.xml"))
            .collect();
        if matches!(plan.prepared.request, ObjectRequest::CreateModule { .. }) {
            permission_paths.extend(plan.files.iter().map(|file| file.path.clone()));
        }
        self.check_object_files(&permission_paths)?;
        for directory in &plan.directories {
            if self.source_protections.blocks_move(&directory.path) {
                return Err(EditError::ReadOnly.into());
            }
        }
        Ok(())
    }

    fn check_object_files(&mut self, paths: &[std::path::PathBuf]) -> Result<(), ObjectError> {
        let support = self.support_files(paths)?;
        if !support.diagnostics.is_empty()
            || support
                .files
                .iter()
                .any(|file| file.read_only || file.unknown)
        {
            return Err(EditError::ReadOnly.into());
        }
        Ok(())
    }
}

fn empty_plan(
    request: &ObjectRequest,
    object_id: Option<ObjectId>,
    identities: BTreeMap<String, String>,
) -> ObjectPlan {
    ObjectPlan {
        prepared: PreparedObject {
            request: request.clone(),
            source_snapshot: String::new(),
            identities,
            expected_output_snapshot: String::new(),
        },
        object_id,
        files: Vec::new(),
        directories: Vec::new(),
        references: Vec::new(),
        inputs: Vec::new(),
        input_checks: InputChecks::default(),
    }
}

fn lock_error(error: std::io::Error) -> EditError {
    if error.kind() == std::io::ErrorKind::WouldBlock {
        EditError::Busy
    } else {
        EditError::Io(error)
    }
}
