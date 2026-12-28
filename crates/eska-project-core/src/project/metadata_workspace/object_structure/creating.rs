//! Empty objects and deep copies publish through the same ownership and transaction path.

use super::{ProjectSession, empty_plan, template_payload::TemplatePayload};
use crate::project::{
    metadata_edit::EditError,
    metadata_model::{MetadataKind, ObjectId},
    metadata_objects::{
        ObjectError, ObjectPlan, ObjectRequest,
        inventory::{Inputs, target_directories, text},
        templates, xml,
    },
    metadata_write::FileChange,
};
use std::collections::BTreeMap;

// Native 8.3.27.2342 emits these flags even for a role that has no object records.
const EMPTY_EXTENSION_ROLE_RIGHTS_220: &str = concat!(
    "\u{feff}<?xml version=\"1.0\" encoding=\"UTF-8\"?>\r\n",
    "<Rights xmlns=\"http://v8.1c.ru/8.2/roles\" xmlns:xs=\"http://www.w3.org/2001/XMLSchema\" ",
    "xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" xsi:type=\"Rights\" version=\"2.20\">\r\n",
    "\t<setForNewObjects>false</setForNewObjects>\r\n",
    "\t<setForAttributesByDefault>true</setForAttributesByDefault>\r\n",
    "\t<independentRightsOfChildObjects>false</independentRightsOfChildObjects>\r\n",
    "</Rights>"
);

#[derive(Clone, Copy)]
pub(super) struct CreationData<'a> {
    pub identities: Option<&'a BTreeMap<String, String>>,
    pub payload: Option<&'a TemplatePayload<'a>>,
}

impl ProjectSession {
    // Read only the root descriptor and retain it as a prepared-plan dependency.
    // UI locale does not determine technical Designer element names.
    fn new_form_script_variant(
        &self,
        inputs: &mut Inputs,
    ) -> Result<Option<crate::project::forms::FormScriptVariant>, ObjectError> {
        use crate::project::forms::FormScriptVariant;
        if self.source.root().kind() != MetadataKind::Configuration {
            return Ok(None);
        }
        let Some(location) = self
            .source
            .object_descriptor(self.source.root().id())
            .map_err(super::WorkspaceError::Source)?
        else {
            return Ok(None);
        };
        let bytes = inputs.required(self.project().source(), &location.path)?;
        let document = xml::document(text(&bytes)?)?;
        let variant = document
            .root_element()
            .children()
            .find(|node| node.has_tag_name((xml::MD, "Configuration")))
            .and_then(|node| xml::properties(node).ok())
            .and_then(|node| {
                node.children()
                    .find(|child| child.has_tag_name((xml::MD, "ScriptVariant")))
            })
            .and_then(|node| node.text());
        Ok(match variant {
            Some("Russian") => Some(FormScriptVariant::Russian),
            Some("English") => Some(FormScriptVariant::English),
            _ => None,
        })
    }

    pub(super) fn create_object(
        &mut self,
        kind: MetadataKind,
        name: &str,
        parent: Option<&ObjectId>,
        request: &ObjectRequest,
        data: CreationData<'_>,
        inputs: &mut Inputs,
    ) -> Result<ObjectPlan, ObjectError> {
        let (id, owner) = self.target_identity(kind, name, parent, inputs)?;
        let identities = templates::allocate(kind, data.identities)?;
        let descriptor = object_descriptor(kind, name, request, &owner, &identities, data.payload)?;
        let mut plan = empty_plan(request, Some(id.clone()), identities);
        let root = self.project().source().to_path_buf();
        let after = if let Some(path) = self.new_descriptor(&id, &owner)? {
            super::copying::ensure_absent(&root, inputs, &path, &id)?;
            super::copying::ensure_absent_tree(&root, inputs, &path.with_extension(""), &id)?;
            plan.files.push(FileChange {
                path: path.clone(),
                before: None,
                after: Some(descriptor.into_bytes()),
            });
            if let Some(payload) = data.payload {
                for (relative, bytes) in payload.files() {
                    let path = path.with_extension("").join(relative);
                    super::copying::ensure_absent(&root, inputs, &path, &id)?;
                    plan.files.push(FileChange {
                        path,
                        before: None,
                        after: Some(bytes),
                    });
                }
            }
            if kind == MetadataKind::Role && self.structural_extension() {
                let rights = path.with_extension("").join("Ext/Rights.xml");
                super::copying::ensure_absent(&root, inputs, &rights, &id)?;
                plan.files.push(FileChange {
                    path: rights,
                    before: None,
                    after: Some(EMPTY_EXTENSION_ROLE_RIGHTS_220.as_bytes().to_vec()),
                });
            }
            if matches!(kind, MetadataKind::Form | MetadataKind::CommonForm) {
                let payload = path.with_extension("").join("Ext/Form.xml");
                super::copying::ensure_absent(&root, inputs, &payload, &id)?;
                plan.files.push(FileChange {
                    path: payload,
                    before: None,
                    after: Some(
                        crate::project::metadata_form_edit::empty_form_for_script_variant(
                            self.new_form_script_variant(inputs)?,
                        )
                        .into_bytes(),
                    ),
                });
            }
            xml::add_reference(&owner.input, owner.range, kind.designer_tag(), name)?
        } else {
            let parsed = xml::document(&descriptor)?;
            let node = parsed
                .root_element()
                .children()
                .find(roxmltree::Node::is_element)
                .ok_or(EditError::InvalidXml)?;
            // Self-contained namespace declarations permit insertion into prefixed/legacy descriptors.
            let fragment = &descriptor[node.range()];
            let end = fragment.find('>').ok_or(EditError::InvalidXml)?;
            let fragment = format!(
                "{} xmlns=\"{}\" xmlns:xr=\"{}\" xmlns:v8=\"http://v8.1c.ru/8.1/data/core\" xmlns:xs=\"http://www.w3.org/2001/XMLSchema\"{}",
                &fragment[..end],
                xml::MD,
                xml::XR,
                &fragment[end..]
            );
            xml::insert_child(
                &owner.input,
                owner.range,
                xml::Fragment::Generated(xml::document(&fragment)?.root_element()),
            )?
        };
        plan.files.push(FileChange {
            path: owner.path,
            before: Some(owner.input.into_bytes()),
            after: Some(after.into_bytes()),
        });
        plan.directories = target_directories(&root, inputs, &plan.files, Vec::new())?;
        Ok(plan)
    }
}

pub(super) const fn inherits_owner_version(kind: MetadataKind) -> bool {
    matches!(
        kind,
        MetadataKind::ExternalDataTable
            | MetadataKind::XDTOPackage
            | MetadataKind::WSReference
            | MetadataKind::CommonPicture
            | MetadataKind::PaletteColor
            | MetadataKind::Queue
    )
}

fn object_descriptor(
    kind: MetadataKind,
    name: &str,
    request: &ObjectRequest,
    owner: &super::context::Context,
    identities: &BTreeMap<String, String>,
    payload: Option<&TemplatePayload<'_>>,
) -> Result<String, ObjectError> {
    let table_mode = match request {
        ObjectRequest::Create {
            property_values, ..
        } if kind == MetadataKind::ExternalDataTable => external_table_variant(property_values)?,
        _ => None,
    };
    let template_type = payload.map(TemplatePayload::kind);
    let external = matches!(payload, Some(TemplatePayload::External(..)));
    let owner_document = (template_type.is_some() || inherits_owner_version(kind))
        .then(|| xml::document(&owner.input))
        .transpose()?;
    let owner_version = owner_document
        .as_ref()
        .and_then(|document| document.root_element().attribute("version"));
    if let Some(template_type) = template_type
        && (!(owner.kind == MetadataKind::Configuration
            || (matches!(
                owner.kind,
                MetadataKind::Document | MetadataKind::Report | MetadataKind::DataProcessor
            ) && kind == MetadataKind::Template
                && (external
                    || template_type == "SpreadsheetDocument"
                    || (owner.kind == MetadataKind::DataProcessor
                        && matches!(payload, Some(TemplatePayload::Html { owned: true, .. })))
                    || matches!(payload, Some(TemplatePayload::OwnedResource(_, resource))
                        if owner.kind == resource.owner()
                            && owner_version.is_some_and(|version| resource.versions().contains(&version))))))
            || !matches!(owner_version, Some("2.20" | "2.21" | "2.22"))
            || template_type == "HTMLDocument"
                && if external {
                    owner_version != Some("2.20")
                } else {
                    super::super::common_text_template::common_html_version(owner_version).is_none()
                })
    {
        return Err(crate::project::metadata_objects::invalid(
            "text",
            "unsupported_version",
        ));
    }
    templates::descriptor(
        kind,
        name,
        identities,
        owner.kind,
        &owner.ancestry,
        template_type.or(table_mode),
        owner_version,
    )
}

fn external_table_variant(values: &BTreeMap<String, String>) -> Result<Option<&str>, ObjectError> {
    use crate::project::metadata_objects::{EXTERNAL_TABLE_BINDINGS, invalid};

    let mode = values.get("TableType").map_or("Table", String::as_str);
    if !EXTERNAL_TABLE_BINDINGS.iter().any(|(key, _)| *key == mode) {
        return Err(invalid("TableType", "unsupported_property"));
    }
    let data = values.get("TableDataType").map(String::as_str);
    match (mode, data) {
        ("Table", Some("NonobjectData")) => Ok(Some("NonobjectData")),
        ("Table", None | Some("ObjectData")) => Ok(Some("Table")),
        ("Expression", None | Some("NonobjectData")) => Ok(Some("Expression")),
        _ => Err(invalid("TableDataType", "unsupported_property")),
    }
}
