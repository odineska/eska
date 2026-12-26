//! Structural overrides reuse existing scalar schemas; they cannot inject XML or change identity.

use std::collections::BTreeMap;

use super::{ProjectSession, WorkspaceError};
use crate::project::{
    metadata_edit::{
        EditError, EditPlan, EditableField, EditingDocument, EditingProfile, PropertyChange,
        Replacement, ScalarSchema, escape_attribute, escape_xml, snapshot,
    },
    metadata_model::{MetadataKind, NodeId, ObjectId},
    metadata_objects::{
        ObjectCreationProperty, ObjectError, ObjectPlan, ObjectRequest, ObjectSchema, invalid,
        inventory::{Inputs, target_directories, text},
        templates, xml,
    },
    metadata_parser::{self, PropertiesMode},
    metadata_workspace::XmlContext,
    metadata_write::FileChange,
};

struct Target<'a> {
    id: &'a ObjectId,
    parent: Option<ObjectId>,
    profile: EditingProfile,
}
impl Target<'_> {
    fn editing<'a>(&'a self, input: &'a str) -> EditingDocument<'a> {
        EditingDocument {
            input,
            id: self.id,
            parent: self.parent.clone(),
            predefined: false,
            own_style_scalars: false,
            profile: self.profile,
        }
    }
}

fn keep_generated_value(request: &ObjectRequest, key: &str, value: &str) -> bool {
    let ObjectRequest::Create {
        kind,
        template: None,
        ..
    } = request
    else {
        return false;
    };
    (key == "Color" && value.is_empty() && *kind == MetadataKind::PaletteColor)
        || (matches!(key, "TableType" | "TableDataType")
            && *kind == MetadataKind::ExternalDataTable)
}

fn scalar_key(key: &str) -> bool {
    !matches!(key, "Name" | "uuid" | "InternalInfo" | "ObjectBelonging")
        && crate::project::metadata_rename::validate_name(key).is_ok()
}

impl ProjectSession {
    fn object_editing_profile(&self) -> EditingProfile {
        EditingProfile::for_platform(
            self.project()
                .configuration()
                .build_settings()
                .platform_version(),
        )
    }

    /// Discover overrides only for a selected standalone declaration. No project reads,
    /// identity allocation, reference expansion or preview are needed for this projection.
    /// An absent result means that the creation path has no verified projection.
    #[must_use]
    pub fn object_creation_properties(
        &self,
        schema: &ObjectSchema,
        context: &XmlContext,
        kind: MetadataKind,
    ) -> Option<BTreeMap<String, ObjectCreationProperty>> {
        // These local slots only let the descriptor parser bind the template to an ID.
        // Neither an identity nor the placeholder name is a property default.
        const NAME: &str = "EskaDiscoveryObject";
        if schema.parent.is_some() || !schema.kinds.contains(&kind) {
            return None;
        }
        kind.collection_folder()?;
        let slots = templates::identity_slots(kind)
            .into_iter()
            .enumerate()
            .map(|(index, key)| (key, format!("00000000-0000-4000-8000-{index:012}")))
            .collect();
        let input = templates::descriptor(
            kind,
            NAME,
            &slots,
            MetadataKind::Configuration,
            &[],
            None,
            context
                .root_version()
                .filter(|_| super::creating::inherits_owner_version(kind)),
        )
        .ok()?;
        let doc = xml::document(&input).ok()?;
        let owner = doc
            .root_element()
            .children()
            .find(roxmltree::Node::is_element)?;
        let properties = xml::properties(owner).ok()?;
        let id = ObjectId::from_parts(None, kind.as_str(), NAME);
        let target = Target {
            id: &id,
            parent: None,
            profile: self.object_editing_profile(),
        };
        let editing = target.editing(&input);
        let required = templates::required_properties_at(kind, &id);
        let mut result = BTreeMap::new();
        let mut add = |key: &str, mut schema: ScalarSchema, default: Option<String>| {
            if !scalar_key(key)
                || matches!(
                    schema,
                    ScalarSchema::Value { .. } | ScalarSchema::DataType { .. }
                )
            {
                return;
            }
            let required = required.contains(&key);
            if required && let ScalarSchema::Reference { nullable, .. } = &mut schema {
                // A reference that can be cleared later must still pass validate_required.
                *nullable = false;
            }
            result
                .entry(key.to_owned())
                .or_insert(ObjectCreationProperty {
                    schema,
                    required,
                    default,
                });
        };
        for field in editing.inspect().ok()?.fields {
            let [step] = field.path.as_slice() else {
                continue;
            };
            let key = step.key.name.as_str();
            if step.key.namespace.as_deref() != Some(xml::MD) {
                continue;
            }
            let default = match &field.schema {
                ScalarSchema::Types { .. } | ScalarSchema::References { .. } => None,
                _ if properties
                    .children()
                    .any(|node| node.has_tag_name((xml::MD, key))) =>
                {
                    (!field.value.contains(NAME)).then_some(field.value)
                }
                _ => continue,
            };
            add(key, field.schema, default);
        }
        for (key, scalar) in editing.insertable_scalars(properties) {
            add(key, scalar, None);
        }
        Some(result)
    }

    pub(super) fn object_properties(
        &mut self,
        plan: &mut ObjectPlan,
        inputs: &mut Inputs,
    ) -> Result<(), ObjectError> {
        let (values, lists, types) = match &plan.prepared.request {
            ObjectRequest::Create {
                property_values,
                property_references,
                property_types,
                ..
            }
            | ObjectRequest::Copy {
                property_values,
                property_references,
                property_types,
                ..
            } => (property_values, property_references, property_types),
            ObjectRequest::Delete { .. }
            | ObjectRequest::CreateModule { .. }
            | ObjectRequest::CreateDocumentForm { .. } => return Ok(()),
        };
        let id = plan.object_id.as_ref().ok_or(EditError::Conflict)?;
        let (owner, paths) = self
            .source
            .descriptor_candidates(id)
            .map_err(WorkspaceError::Source)?;
        let file = plan
            .files
            .iter_mut()
            .find(|file| paths.contains(&file.path))
            .ok_or(EditError::Conflict)?;
        let mut input = text(file.after.as_deref().ok_or(EditError::Conflict)?)?.to_owned();
        let target = Target {
            id,
            parent: owner.parent(),
            profile: self.object_editing_profile(),
        };
        for (key, keys) in types {
            input = self.override_types(&input, &target, key, keys, inputs)?;
        }
        let new_package = matches!(
            plan.prepared.request,
            ObjectRequest::Create {
                kind: MetadataKind::XDTOPackage,
                template: None,
                ..
            }
        );
        for (key, value) in values {
            if id.as_str().starts_with("xdto-package:") && key == "Namespace" {
                if !new_package {
                    return Err(invalid("Namespace", "unsupported_property"));
                }
                if value.is_empty() {
                    continue; // Blank optional input uses the descriptor's generated namespace.
                }
            }
            if keep_generated_value(&plan.prepared.request, key, value) {
                continue;
            }
            input = self.override_scalar(&input, &target, key, value, inputs)?;
        }
        for (key, values) in lists {
            input = self.override_list(&input, &target, key, values, inputs)?;
        }
        let parsed = metadata_parser::parse(&input, owner.parent(), PropertiesMode::Summary)
            .map_err(|_| EditError::InvalidXml)?;
        let object = parsed
            .objects
            .iter()
            .find(|object| object.metadata.id() == id)
            .ok_or(EditError::Conflict)?;
        if matches!(
            plan.prepared.request,
            ObjectRequest::Create { template: None, .. }
        ) {
            validate_required(&input, object.metadata.kind(), id, object.range.clone())?;
        }
        self.unique_properties(
            id,
            object.metadata.kind(),
            &input,
            object.range.clone(),
            inputs,
        )?;
        file.after = Some(input.into_bytes());
        self.add_initial_resource(plan, inputs)
    }

    fn add_initial_resource(
        &self,
        plan: &mut ObjectPlan,
        inputs: &mut Inputs,
    ) -> Result<(), ObjectError> {
        let ObjectRequest::Create {
            kind,
            template: None,
            ..
        } = plan.prepared.request
        else {
            return Ok(());
        };
        match kind {
            MetadataKind::XDTOPackage => self.add_xdto_payload(plan, inputs),
            MetadataKind::WSReference => {
                use crate::project::metadata_workspace::ws_reference::{EMPTY, PAYLOAD};
                let id = plan.object_id.as_ref().ok_or(EditError::Conflict)?;
                let (_, paths) = self
                    .source
                    .descriptor_candidates(id)
                    .map_err(WorkspaceError::Source)?;
                let file = plan
                    .files
                    .iter()
                    .find(|f| paths.contains(&f.path))
                    .ok_or(EditError::Conflict)?;
                self.add_initial_payload(
                    plan,
                    inputs,
                    file.path.with_extension("").join(PAYLOAD),
                    EMPTY.as_bytes().to_vec(),
                )
            }
            _ => Ok(()),
        }
    }

    fn add_xdto_payload(
        &self,
        plan: &mut ObjectPlan,
        inputs: &mut Inputs,
    ) -> Result<(), ObjectError> {
        let id = plan.object_id.as_ref().ok_or(EditError::Conflict)?;
        let (_, paths) = self
            .source
            .descriptor_candidates(id)
            .map_err(WorkspaceError::Source)?;
        let file = plan
            .files
            .iter()
            .find(|file| paths.contains(&file.path))
            .ok_or(EditError::Conflict)?;
        let input = text(file.after.as_deref().ok_or(EditError::Conflict)?)?;
        let document = xml::document(input)?;
        let node = document
            .root_element()
            .children()
            .find(|node| node.has_tag_name((xml::MD, "XDTOPackage")))
            .ok_or(EditError::InvalidXml)?;
        let namespace = unique_value(node, MetadataKind::XDTOPackage, "Namespace")?;
        let path = file.path.with_extension("").join("Ext/Package.bin");
        self.add_initial_payload(plan, inputs, path, empty_xdto_package(namespace)?)
    }

    fn add_initial_payload(
        &self,
        plan: &mut ObjectPlan,
        inputs: &mut Inputs,
        path: std::path::PathBuf,
        bytes: Vec<u8>,
    ) -> Result<(), ObjectError> {
        let root = self.project().source();
        let id = plan.object_id.as_ref().ok_or(EditError::Conflict)?;
        super::copying::ensure_absent(root, inputs, &path, id)?;
        plan.files.push(FileChange {
            path,
            before: None,
            after: Some(bytes),
        });
        plan.directories = target_directories(root, inputs, &plan.files, Vec::new())?;
        Ok(())
    }

    fn override_scalar(
        &mut self,
        input: &str,
        target: &Target<'_>,
        key: &str,
        value: &str,
        inputs: &mut Inputs,
    ) -> Result<String, ObjectError> {
        if !scalar_key(key) {
            return Err(invalid("propertyValues", "structural_property"));
        }
        let input = insert_scalar(input, target, key, value)?;
        let editing = target.editing(&input);
        let field = property_field(&editing, key, "propertyValues")?;
        if let ScalarSchema::Reference { domain, .. } = &field.schema {
            // Inline table fields are not selectable at creation time; a copy rewrites its
            // existing references, and afterwards the scoped field editor can change them.
            if matches!(
                domain.as_str(),
                crate::project::metadata_edit::references::EXTERNAL_TABLE_FIELD
                    | crate::project::metadata_edit::external_hierarchy::PARENT_DOMAIN
            ) {
                return Err(invalid("propertyValues", "unsupported_property"));
            }
            if !value.is_empty() {
                self.override_reference(value, inputs)?;
            }
        }
        if matches!(
            field.schema,
            ScalarSchema::Text {
                domain: Some(crate::project::metadata_edit::TextDomain::CommandGroup)
            }
        ) && !crate::project::metadata_edit::references::COMMAND_GROUPS.contains(&value)
        {
            self.override_reference(value, inputs)?;
        }
        Ok(editing
            .update(
                &snapshot(&input),
                &field.path,
                &PropertyChange::Text {
                    value: value.to_owned(),
                },
            )?
            .output()
            .to_owned())
    }

    fn override_list(
        &mut self,
        input: &str,
        target: &Target<'_>,
        key: &str,
        values: &[String],
        inputs: &mut Inputs,
    ) -> Result<String, ObjectError> {
        let editing = target.editing(input);
        let field = property_field(&editing, key, "propertyReferences")?;
        let ScalarSchema::References { domain, .. } = &field.schema else {
            return Err(invalid("propertyReferences", "unsupported_property"));
        };
        // Key fields can only target a field in the current table. A new table
        // does not yet have any fields; a copy rewrites its existing field links.
        if domain == crate::project::metadata_edit::reference_lists::EXTERNAL_TABLE_FIELDS {
            return Err(invalid("propertyReferences", "unsupported_property"));
        }
        crate::project::metadata_edit::reference_lists::validate(domain, values)?;
        for value in values {
            self.override_reference(value, inputs)?;
        }
        Ok(editing
            .update(
                &snapshot(input),
                &field.path,
                &PropertyChange::References {
                    values: values.to_vec(),
                },
            )?
            .output()
            .to_owned())
    }

    fn override_reference(&mut self, value: &str, inputs: &mut Inputs) -> Result<(), ObjectError> {
        let parts =
            crate::project::metadata_edit::reference_parts(value).ok_or(EditError::InvalidValue)?;
        let target = self.property_reference(&parts)?;
        if let Some(location) = self
            .source
            .object_descriptor(&target.id)
            .map_err(WorkspaceError::Source)?
        {
            inputs.required(self.project().source(), &location.path)?;
        }
        Ok(())
    }

    fn override_types(
        &mut self,
        input: &str,
        target: &Target<'_>,
        key: &str,
        keys: &[crate::project::metadata_model::PropertyKey],
        inputs: &mut Inputs,
    ) -> Result<String, ObjectError> {
        let editing = target.editing(input);
        let field = property_field(&editing, key, "propertyTypes")?;
        let ScalarSchema::Types { domain, .. } = field.schema else {
            return Err(invalid("propertyTypes", "unsupported_property"));
        };
        crate::project::metadata_edit::type_sets::validate(domain, keys)?;
        for key in keys {
            if let Some(parts) = crate::project::metadata_edit::type_sets::target(domain, key) {
                let object = self.property_reference(&parts)?;
                crate::project::metadata_edit::type_sets::validate_dimension_scope(
                    domain, target.id, &object.id,
                )?;
                if domain == crate::project::metadata_edit::TypeDomain::ExternalTableColumn {
                    if object.parent != target.id.parent().and_then(|table| table.parent()) {
                        return Err(EditError::InvalidValue.into());
                    }
                    let location = self
                        .source
                        .object_descriptor(&object.id)
                        .map_err(WorkspaceError::Source)?
                        .ok_or(EditError::UnsupportedValue)?;
                    let bytes = inputs.required(self.project().source(), &location.path)?;
                    if !crate::project::metadata_edit::type_sets::external_object_table(
                        text(&bytes)?,
                        &key.name,
                    )? {
                        return Err(EditError::InvalidValue.into());
                    }
                }
                if let Some(location) = self
                    .source
                    .object_descriptor(&object.id)
                    .map_err(WorkspaceError::Source)?
                {
                    inputs.required(self.project().source(), &location.path)?;
                }
            }
        }
        Ok(editing
            .update(
                &snapshot(input),
                &field.path,
                &PropertyChange::Types {
                    keys: keys.to_vec(),
                },
            )?
            .output()
            .to_owned())
    }

    fn unique_properties(
        &mut self,
        id: &ObjectId,
        kind: MetadataKind,
        input: &str,
        range: std::ops::Range<usize>,
        inputs: &mut Inputs,
    ) -> Result<(), ObjectError> {
        let Some(key) = crate::project::metadata_objects::templates::unique_property(kind) else {
            return Ok(());
        };
        let document = xml::document(input)?;
        let node = document
            .descendants()
            .find(|node| node.is_element() && node.range() == range)
            .ok_or(EditError::Conflict)?;
        let value = unique_value(node, kind, key)?;
        if value.is_empty() && kind != MetadataKind::URLTemplate {
            return Err(invalid("propertyValues", "required_property"));
        }
        let parent = id.parent();
        if let Some(parent) = &parent {
            self.children(
                &NodeId::Object(parent.clone()),
                crate::project::configurator::TreeOptions::default(),
            )?;
        }
        let candidates: Vec<_> = self
            .objects
            .values()
            .filter(|object| object.kind == kind && object.parent == parent && object.id != *id)
            .map(|object| object.id.clone())
            .collect();
        for candidate in candidates {
            let context = self.object_context(&candidate, inputs)?;
            let document = xml::document(&context.input)?;
            let node = document
                .descendants()
                .find(|node| node.is_element() && node.range() == context.range)
                .ok_or(EditError::Conflict)?;
            let other = unique_value(node, kind, key)?;
            let equal = if matches!(kind, MetadataKind::URLTemplate | MetadataKind::XDTOPackage) {
                other == value
            } else {
                crate::project::metadata_rename::same_name(other, value)
            };
            if equal {
                return Err(ObjectError::PropertyConflict {
                    property: key.to_owned(),
                    value: value.to_owned(),
                    object: candidate,
                });
            }
        }
        Ok(())
    }
}

/// Designer uses an XML package payload despite the binary-looking file suffix.
fn empty_xdto_package(namespace: &str) -> Result<Vec<u8>, ObjectError> {
    if namespace.is_empty()
        || namespace
            .chars()
            .any(|ch| ch.is_whitespace() || ch.is_control())
        || matches!(
            namespace,
            "http://www.w3.org/2001/XMLSchema"
                | "http://www.w3.org/2001/XMLSchema-instance"
                | "http://www.w3.org/XML/1998/namespace"
                | "http://www.w3.org/2000/xmlns/"
                | "http://v8.1c.ru/8.1/data/core"
                | "http://v8.1c.ru/8.1/data/enterprise/current-config"
        )
    {
        return Err(invalid("Namespace", "invalid_value"));
    }
    let namespace = escape_attribute(namespace)?;
    Ok(format!(
        "\u{feff}<package xmlns=\"http://v8.1c.ru/8.1/xdto\" xmlns:xs=\"http://www.w3.org/2001/XMLSchema\" \
         xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" targetNamespace=\"{namespace}\">\r\n</package>\r\n"
    ).into_bytes())
}

/// Omitted HTTP fields use platform defaults; an explicit empty URL template stays empty.
fn unique_value<'a>(
    node: roxmltree::Node<'a, 'a>,
    kind: MetadataKind,
    key: &str,
) -> Result<&'a str, ObjectError> {
    let default = match kind {
        MetadataKind::URLTemplate => "/*",
        MetadataKind::Method => "GET",
        _ => "",
    };
    Ok(xml::properties(node)?
        .children()
        .find(|node| node.has_tag_name((xml::MD, key)))
        .map_or(default, |node| node.text().unwrap_or_default()))
}

fn property_field(
    editing: &EditingDocument<'_>,
    key: &str,
    input_field: &'static str,
) -> Result<EditableField, ObjectError> {
    editing
        .inspect()?
        .fields
        .into_iter()
        .find(|field| {
            field.path.len() == 1
                && field.path[0].key.namespace.as_deref() == Some(xml::MD)
                && field.path[0].key.name == key
        })
        .ok_or_else(|| invalid(input_field, "unsupported_property"))
}

fn insert_scalar(
    input: &str,
    target: &Target<'_>,
    key: &str,
    value: &str,
) -> Result<String, ObjectError> {
    let parsed = metadata_parser::parse(input, target.parent.clone(), PropertiesMode::Summary)
        .map_err(|_| EditError::InvalidXml)?;
    let range = &parsed
        .objects
        .iter()
        .find(|object| object.metadata.id() == target.id)
        .ok_or(EditError::Conflict)?
        .range;
    let document = xml::document(input)?;
    let node = document
        .descendants()
        .find(|node| node.is_element() && node.range() == *range)
        .ok_or(EditError::Conflict)?;
    let properties = xml::properties(node)?;
    if properties
        .children()
        .any(|node| node.has_tag_name((xml::MD, key)))
    {
        return Ok(input.to_owned());
    }
    let prefix = if properties.default_namespace() == Some(xml::MD) {
        String::new()
    } else {
        properties
            .lookup_prefix(xml::MD)
            .map(|prefix| format!("{prefix}:"))
            .ok_or(EditError::InvalidXml)?
    };
    let at = properties.range().start
        + input[properties.range()]
            .rfind("</")
            .ok_or(EditError::InvalidXml)?;
    let fragment = format!("<{prefix}{key}>{}</{prefix}{key}>", escape_xml(value)?);
    Ok(EditPlan::from_replacements(
        input,
        vec![Replacement {
            range: at..at,
            text: fragment,
        }],
    )?
    .output()
    .to_owned())
}

fn validate_required(
    input: &str,
    kind: MetadataKind,
    id: &ObjectId,
    range: std::ops::Range<usize>,
) -> Result<(), ObjectError> {
    let document = xml::document(input)?;
    let node = document
        .descendants()
        .find(|node| node.is_element() && node.range() == range)
        .ok_or(EditError::InvalidXml)?;
    let properties = xml::properties(node)?;
    let table_binding;
    let required = if kind == MetadataKind::ExternalDataTable {
        table_binding = [
            crate::project::metadata_objects::external_table_binding(properties)
                .ok_or(EditError::InvalidXml)?,
        ];
        &table_binding[..]
    } else {
        crate::project::metadata_objects::templates::required_properties_at(kind, id)
    };
    for key in required {
        if !properties.children().any(|node| {
            node.has_tag_name((xml::MD, *key))
                && (node.children().any(|node| node.is_element())
                    || node.text().is_some_and(|text| !text.is_empty()))
        }) {
            return Err(invalid(key, "required_property"));
        }
    }
    Ok(())
}
