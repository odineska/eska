//! Atomic document-form wizard using the same semantic managed-form writer as the editor.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

use super::{ProjectSession, WorkspaceError, creating::CreationData};
use crate::project::{
    ProjectType,
    forms::FORM_NAMESPACE as FORM,
    metadata_edit::{
        self, EditError, EditingDocument, EditingProfile, PropertyChange, choice_fields::standard,
    },
    metadata_form_edit::{
        self, FormDefinitionKind, FormEditRequest, FormElementSpec, FormOperation, FormTarget,
    },
    metadata_model::{MetadataKind, MetadataProperty, MetadataValue, ObjectId, PropertyKey},
    metadata_objects::{
        DocumentFormDiscovery, DocumentFormField, DocumentFormPreset, DocumentFormWizard,
        ObjectError, ObjectPlan, ObjectRequest, invalid,
        inventory::{Inputs, checked_ancestry},
        xml,
    },
    metadata_parser::descriptor_identity,
    metadata_rename::{same_name, validate_name},
};

const CORE: &str = "http://v8.1c.ru/8.1/data/core";
const CFG: &str = "http://v8.1c.ru/8.1/data/enterprise/current-config";
const XSI: &str = "http://www.w3.org/2001/XMLSchema-instance";
const MAX_FIELDS: usize = 256;

impl DocumentFormPreset {
    const fn default_property(self) -> &'static str {
        match self {
            Self::List => "DefaultListForm",
            Self::Card => "DefaultObjectForm",
        }
    }
}

struct Field {
    stable: String,
    native: String,
    table: Option<String>,
    ru: String,
    en: String,
}

struct Discovery {
    name: String,
    next_name: String,
    default: Option<String>,
    fields: Vec<Field>,
    owner_path: PathBuf,
    russian: bool,
}

struct WizardSource {
    path: PathBuf,
    input: String,
    owner_snapshot: String,
    configuration_snapshot: String,
    russian: bool,
}

impl ProjectSession {
    /// One failed preset must not hide the other or ordinary empty form creation.
    /// Read-only callers still get the fields but need no write permission probes.
    pub fn document_form_presets(
        &mut self,
        owner: &ObjectId,
        writable: bool,
    ) -> Option<DocumentFormDiscovery> {
        let source = self.document_form_source(owner).ok()??;
        let document = xml::document(&source.input).ok()?;
        let node = document_node(&document, owner).ok()??;
        let mut presets = Vec::new();
        for preset in [DocumentFormPreset::Card, DocumentFormPreset::List] {
            if let Ok(found) = discover_preset(node, &source.path, preset, source.russian) {
                presets.push((preset, found));
            }
        }
        if presets.is_empty() {
            return None;
        }
        // Registration rewrites the whole document descriptor. Its file policy
        // covers the owner and all inline children, including mixed support.
        let supported = writable
            && self
                .check_object_inputs(&[source.path.clone(), self.source.descriptor().to_owned()])
                .is_ok()
            && self.source_owner(&source.path).as_ref() == Some(owner)
            && self
                .check_object_files(std::slice::from_ref(&source.path))
                .is_ok();
        Some(DocumentFormDiscovery {
            owner_snapshot: source.owner_snapshot,
            configuration_snapshot: source.configuration_snapshot,
            presets: presets
                .into_iter()
                .map(|(preset, found)| (preset, found.into_wizard(supported)))
                .collect(),
        })
    }

    /// Discover a deterministic schema for a managed form owned by a declared main document.
    ///
    /// # Errors
    /// Invalid or ambiguous XML cannot advertise a writable wizard.
    pub fn document_form_wizard(
        &mut self,
        owner: &ObjectId,
        preset: DocumentFormPreset,
        writable: bool,
    ) -> Result<DocumentFormWizard, ObjectError> {
        let found = match self.document_form_source(owner) {
            Ok(Some(source)) => {
                let document = xml::document(&source.input)?;
                document_node(&document, owner)?
                    .map(|node| discover_preset(node, &source.path, preset, source.russian))
                    .transpose()?
            }
            Ok(None) => None,
            // Unlike objectSchema, the original standalone method has no generation-bound
            // XML context. Resolve changed inputs afresh with its live validation rules.
            Err(ObjectError::Edit(EditError::Conflict)) => {
                self.document_form_discovery(owner, preset, &mut Inputs::default())?
            }
            Err(error) => return Err(error),
        };
        let Some(found) = found else {
            return Ok(DocumentFormWizard {
                supported: false,
                default_name: String::new(),
                default_form: None,
                fields: Vec::new(),
            });
        };
        let supported = writable && self.can_edit(owner, &found.owner_path)?;
        Ok(found.into_wizard(supported))
    }

    fn document_form_source(&mut self, id: &ObjectId) -> Result<Option<WizardSource>, ObjectError> {
        if self.project().configuration().project_type() != ProjectType::Configuration {
            return Ok(None);
        }
        // Top-level declarations are registered at open. A standalone wizard
        // request may arrive before objectSchema has validated the descriptor.
        if !self
            .object(id)
            .is_ok_and(|object| object.kind == MetadataKind::Document && object.parent.is_none())
        {
            // Preserve errors for malformed IDs and undeclared or broken ancestors.
            self.reveal_declared_object(id)?;
            return Ok(None);
        }
        let path = self
            .source
            .object_descriptor(id)
            .map_err(WorkspaceError::Source)?
            .ok_or(EditError::Conflict)?
            .path;
        if !self.fingerprints.contains_key(&path) {
            self.reveal_declared_object(id)?;
        }
        let (input, owner_snapshot) = self.wizard_xml(&path)?;
        let (configuration, configuration_snapshot) = self.wizard_xml(self.source.descriptor())?;
        let Some(russian) = self.wizard_language(&configuration)? else {
            return Ok(None);
        };
        Ok(Some(WizardSource {
            path,
            input,
            owner_snapshot,
            configuration_snapshot,
            russian,
        }))
    }

    /// Only a byte-for-byte match may reuse the generation's declaration and XML facts.
    fn wizard_xml(&self, path: &Path) -> Result<(String, String), ObjectError> {
        checked_ancestry(self.project().source(), path)?;
        let input = self
            .source
            .read_xml(path)
            .map_err(WorkspaceError::Source)?
            .ok_or(EditError::Conflict)?;
        let snapshot = metadata_edit::snapshot(&input);
        if self
            .fingerprints
            .get(path)
            .is_none_or(|hash| metadata_edit::snapshot_digest(hash) != snapshot)
        {
            return Err(EditError::Conflict.into());
        }
        Ok((input, snapshot))
    }

    fn wizard_language(&self, input: &str) -> Result<Option<bool>, ObjectError> {
        // The root was projected with full properties. Use its scalar only
        // when normalization preserved the writer's first XML text node.
        if let Some(root) = self.cache.peek(self.source.descriptor())
            && let Some(object) = root.objects.first()
            && let Some(properties) = &object.properties
            && standard::property(object, "ObjectBelonging").is_none()
        {
            if !wizard_version(root.version.as_deref()) {
                return Ok(None);
            }
            let variant = properties.iter().find(|field| {
                field.property.key.namespace.as_deref() == Some(xml::MD)
                    && field.property.key.name == "ScriptVariant"
            });
            let Some(variant) = variant else {
                return Ok(Some(false));
            };
            if let Some(value) = standard::scalar(object, "ScriptVariant")
                && let Some(raw) = input.get(variant.range.clone())
                && !raw.contains("<!--")
                && !raw.contains("<?")
            {
                return Ok(Some(value == "Russian"));
            }
        }
        // Eviction or a non-scalar property requires the original XML semantics.
        let document = xml::document(input)?;
        configuration_language(&document)
    }

    // Planning still resolves live source coordinates and captures both inputs
    // in the reviewed transaction, independently of discovery.
    fn document_form_discovery(
        &mut self,
        id: &ObjectId,
        preset: DocumentFormPreset,
        inputs: &mut Inputs,
    ) -> Result<Option<Discovery>, ObjectError> {
        if self.project().configuration().project_type() != ProjectType::Configuration {
            return Ok(None);
        }
        let object = self.reveal_declared_object(id)?;
        if object.kind != MetadataKind::Document || object.parent.is_some() {
            return Ok(None);
        }
        let owner = self.object_context(id, inputs)?;
        let parsed = xml::document(&owner.input)?;
        let root_id = self.source.root().id().clone();
        let configuration = self.object_context(&root_id, inputs)?;
        let configuration = xml::document(&configuration.input)?;
        let Some(russian) = configuration_language(&configuration)? else {
            return Ok(None);
        };
        document_node(&parsed, id)?
            .map(|node| discover_preset(node, &owner.path, preset, russian))
            .transpose()
    }

    pub(super) fn create_document_form(
        &mut self,
        request: &ObjectRequest,
        identities: Option<&BTreeMap<String, String>>,
        inputs: &mut Inputs,
    ) -> Result<ObjectPlan, ObjectError> {
        let ObjectRequest::CreateDocumentForm {
            owner,
            name,
            preset,
            fields,
            make_default,
            expected_default,
        } = request
        else {
            return Err(EditError::UnsupportedValue.into());
        };
        let found = self
            .document_form_discovery(owner, *preset, inputs)?
            .ok_or(EditError::ReadOnly)?;
        if *make_default && found.default != *expected_default {
            return Err(EditError::Conflict.into());
        }
        let mut wanted = BTreeSet::new();
        if fields.is_empty()
            || fields.len() > MAX_FIELDS
            || fields.iter().any(|key| !wanted.insert(key.as_str()))
        {
            return Err(invalid("fields", "empty_or_duplicate"));
        }
        let selected: Vec<_> = found
            .fields
            .iter()
            .filter(|field| wanted.contains(field.stable.as_str()))
            .collect();
        if selected.len() != wanted.len() {
            return Err(invalid("fields", "unknown_field"));
        }
        let mut plan = self.create_object(
            MetadataKind::Form,
            name,
            Some(owner),
            request,
            CreationData {
                identities,
                payload: None,
            },
            inputs,
        )?;
        let form_id = plan.object_id.clone().ok_or(EditError::Conflict)?;
        let payload = plan
            .files
            .iter_mut()
            .find(|f| f.path.ends_with("Ext/Form.xml"))
            .ok_or(EditError::Conflict)?;
        let input = std::str::from_utf8(payload.after.as_deref().ok_or(EditError::Conflict)?)
            .map_err(|_| EditError::InvalidXml)?;
        let operations = form_operations(*preset, found.russian, &found.name, &selected);
        let (edit, _) = metadata_form_edit::plan(
            input,
            &FormEditRequest {
                form: form_id,
                snapshot: metadata_edit::snapshot(input),
                operations,
            },
        )
        .map_err(|_| invalid("fields", "form_generation_failed"))?;
        payload.after = Some(edit.output().as_bytes().to_vec());
        if *make_default {
            self.form_wizard_assign_default(&mut plan, &found, owner, name, *preset)?;
        }
        Ok(plan)
    }
    fn form_wizard_assign_default(
        &self,
        plan: &mut ObjectPlan,
        found: &Discovery,
        owner: &ObjectId,
        name: &str,
        preset: DocumentFormPreset,
    ) -> Result<(), ObjectError> {
        let file = plan
            .files
            .iter_mut()
            .find(|file| file.path == found.owner_path)
            .ok_or(EditError::Conflict)?;
        let bytes = file.after.as_deref().ok_or(EditError::Conflict)?;
        let input = std::str::from_utf8(bytes).map_err(|_| EditError::InvalidXml)?;
        let editor = EditingDocument {
            input,
            id: owner,
            parent: owner.parent(),
            predefined: false,
            own_style_scalars: false,
            profile: EditingProfile::for_platform(
                self.project()
                    .configuration()
                    .build_settings()
                    .platform_version(),
            ),
        };
        let state = editor.inspect()?;
        let path = &state
            .fields
            .iter()
            .find(|f| f.path.len() == 1 && f.path[0].key.name == preset.default_property())
            .ok_or(EditError::UnsupportedValue)?
            .path;
        let edit = editor.update(
            &state.snapshot,
            path,
            &PropertyChange::Text {
                value: format!("Document.{}.Form.{name}", found.name),
            },
        )?;
        file.after = Some(edit.output().as_bytes().to_vec());
        Ok(())
    }
}

fn wizard_version(version: Option<&str>) -> bool {
    matches!(version, Some("2.20" | "2.21" | "2.22"))
}

fn configuration_language(document: &roxmltree::Document<'_>) -> Result<Option<bool>, ObjectError> {
    let root = document.root_element();
    if !wizard_version(root.attribute("version")) {
        return Ok(None);
    }
    let node = root
        .children()
        .find(|n| n.has_tag_name((xml::MD, "Configuration")))
        .ok_or(EditError::InvalidXml)?;
    let properties = xml::properties(node)?;
    reject_adopted(properties)?;
    let variant = properties
        .children()
        .find(|n| n.has_tag_name((xml::MD, "ScriptVariant")))
        .and_then(|n| n.text());
    Ok(Some(variant == Some("Russian")))
}

fn reject_adopted(properties: roxmltree::Node<'_, '_>) -> Result<(), ObjectError> {
    if properties.children().any(|node| {
        node.has_tag_name((xml::MD, "ObjectBelonging")) && node.text() == Some("Adopted")
    }) {
        return Err(EditError::ReadOnly.into());
    }
    Ok(())
}

fn document_node<'a>(
    document: &'a roxmltree::Document<'_>,
    owner: &ObjectId,
) -> Result<Option<roxmltree::Node<'a, 'a>>, ObjectError> {
    if &descriptor_identity(document).map_err(|_| EditError::InvalidXml)? != owner {
        return Err(EditError::Conflict.into());
    }
    let root = document.root_element();
    if !wizard_version(root.attribute("version")) {
        return Ok(None);
    }
    let node = root
        .children()
        .find(|n| n.has_tag_name((xml::MD, "Document")))
        .ok_or(EditError::InvalidXml)?;
    let properties = xml::properties(node)?;
    reject_adopted(properties)?;
    if properties.children().any(|n| {
        n.has_tag_name((xml::MD, "ObjectBelonging"))
            || n.has_tag_name((xml::MD, "ExtendedConfigurationObject"))
    }) {
        return Ok(None);
    }
    Ok(Some(node))
}

fn discover_preset(
    node: roxmltree::Node<'_, '_>,
    path: &Path,
    preset: DocumentFormPreset,
    russian: bool,
) -> Result<Discovery, ObjectError> {
    let properties = xml::properties(node)?;
    let name = xml::name(node)?
        .text()
        .ok_or(EditError::InvalidXml)?
        .to_owned();
    let (fields, occupied) = discover_fields(node, preset, russian)?;
    let mut defaults = properties
        .children()
        .filter(|n| n.has_tag_name((xml::MD, preset.default_property())));
    let default = defaults
        .next()
        .map(|n| {
            if n.attributes().len() != 0 || n.children().any(|n| !n.is_text()) {
                return Err(EditError::UnsupportedValue);
            }
            Ok(n.text().filter(|t| !t.is_empty()).map(str::to_owned))
        })
        .transpose()?
        .flatten();
    if defaults.next().is_some() {
        return Err(EditError::UnsupportedValue.into());
    }
    let base = match (preset, russian) {
        (DocumentFormPreset::List, true) => "ФормаСписка",
        (DocumentFormPreset::List, false) => "ListForm",
        (DocumentFormPreset::Card, true) => "ФормаДокумента",
        (DocumentFormPreset::Card, false) => "DocumentForm",
    };
    let mut next_name = base.to_owned();
    let mut n = 2;
    while occupied.iter().any(|name| same_name(name, &next_name)) {
        next_name = format!("{base}{n}");
        n += 1;
    }
    let mut keys = BTreeSet::new();
    if fields.len() > MAX_FIELDS
        || fields
            .iter()
            .any(|field| !keys.insert(field.stable.to_lowercase()))
    {
        return Err(invalid("fields", "too_many_or_ambiguous"));
    }
    Ok(Discovery {
        name,
        next_name,
        default,
        fields,
        owner_path: path.to_owned(),
        russian,
    })
}

impl Discovery {
    fn into_wizard(self, supported: bool) -> DocumentFormWizard {
        DocumentFormWizard {
            supported,
            default_name: self.next_name,
            default_form: self.default,
            fields: self
                .fields
                .into_iter()
                .map(|field| DocumentFormField {
                    key: field.stable,
                    caption: BTreeMap::from([("ru-RU", field.ru), ("en-US", field.en)]),
                    selected: true,
                })
                .collect(),
        }
    }
}

fn discover_fields<'a>(
    node: roxmltree::Node<'a, 'a>,
    preset: DocumentFormPreset,
    russian: bool,
) -> Result<(Vec<Field>, Vec<&'a str>), ObjectError> {
    let standard_field = |stable: &str, ru: &str, en: &str, table: Option<&str>| Field {
        stable: table.map_or_else(|| stable.to_owned(), |table| format!("{table}.{stable}")),
        native: if russian { ru } else { stable }.to_owned(),
        ru: table.map_or_else(|| ru.to_owned(), |table| format!("{table}: {ru}")),
        en: table.map_or_else(|| en.to_owned(), |table| format!("{table}: {en}")),
        table: table.map(str::to_owned),
    };
    // The wizard controls ordering, while the owner determines which data paths exist.
    let available = standard::fields(node, "");
    let date = ("Date", "Дата");
    let number = ("Number", "Номер");
    let order = match preset {
        DocumentFormPreset::List => [date, number],
        DocumentFormPreset::Card => [number, date],
    };
    // A disabled standard name is still reserved in both script variants.
    let check_name = |name: &str| {
        if order
            .iter()
            .any(|(key, ru)| same_name(name, key) || same_name(name, ru))
        {
            return Err(invalid("fields", "too_many_or_ambiguous"));
        }
        Ok(())
    };
    let mut fields: Vec<_> = order
        .into_iter()
        .filter(|(key, _)| available.contains(key))
        .map(|(key, ru)| standard_field(key, ru, key, None))
        .collect();
    let children = node
        .children()
        .find(|n| n.has_tag_name((xml::MD, "ChildObjects")));
    let mut occupied = Vec::new();
    if let Some(children) = children {
        for child in children.children().filter(roxmltree::Node::is_element) {
            if child.has_tag_name((xml::MD, "Attribute")) {
                if let Some(field) = attribute(child, None)? {
                    check_name(&field.stable)?;
                    fields.push(field);
                }
            } else if child.has_tag_name((xml::MD, "Form")) {
                if let Some(name) = child.text() {
                    occupied.push(name);
                }
            } else if child.has_tag_name((xml::MD, "TabularSection"))
                && preset == DocumentFormPreset::Card
            {
                let table = xml::name(child)?.text().ok_or(EditError::InvalidXml)?;
                validate_name(table).map_err(ObjectError::Name)?;
                check_name(table)?;
                fields.push(standard_field(
                    "LineNumber",
                    "НомерСтроки",
                    "Line number",
                    Some(table),
                ));
                if let Some(attrs) = child
                    .children()
                    .find(|n| n.has_tag_name((xml::MD, "ChildObjects")))
                {
                    for field in attrs
                        .children()
                        .filter(|n| n.has_tag_name((xml::MD, "Attribute")))
                    {
                        fields.extend(attribute(field, Some(table))?);
                    }
                }
            }
        }
    }
    Ok((fields, occupied))
}

fn attribute(
    node: roxmltree::Node<'_, '_>,
    table: Option<&str>,
) -> Result<Option<Field>, ObjectError> {
    let properties = xml::properties(node)?;
    let Some(ty) = properties
        .children()
        .find(|n| n.has_tag_name((xml::MD, "Type")))
    else {
        return Ok(None);
    };
    let mut keys = ty
        .children()
        .filter(|n| n.is_element() && matches!(n.tag_name().name(), "Type" | "TypeSet"));
    let Some(key) = keys
        .next()
        .filter(|n| n.has_tag_name((CORE, "Type")))
        .filter(|_| keys.next().is_none())
    else {
        return Ok(None);
    };
    let Some((prefix, local)) = key.text().and_then(|value| value.split_once(':')) else {
        return Ok(None);
    };
    let supported = match key.lookup_namespace_uri(Some(prefix)) {
        Some("http://www.w3.org/2001/XMLSchema") => {
            matches!(local, "string" | "decimal" | "boolean" | "dateTime")
        }
        Some(CFG) => local.split_once('.').is_some_and(|(family, name)| {
            matches!(family, "CatalogRef" | "DocumentRef" | "EnumRef") && !name.is_empty()
        }),
        _ => false,
    };
    if !supported {
        return Ok(None);
    }
    let name = xml::name(node)?.text().ok_or(EditError::InvalidXml)?;
    validate_name(name).map_err(ObjectError::Name)?;
    let synonym = properties
        .children()
        .find(|n| n.has_tag_name((xml::MD, "Synonym")));
    let caption = |locale| {
        let value = synonym
            .into_iter()
            .flat_map(|node| node.children())
            .filter(|item| item.has_tag_name((CORE, "item")))
            .find(|item| {
                item.children()
                    .any(|n| n.has_tag_name((CORE, "lang")) && n.text() == Some(locale))
            })
            .and_then(|item| item.children().find(|n| n.has_tag_name((CORE, "content"))))
            .and_then(|n| n.text())
            .filter(|value| !value.trim().is_empty())
            .unwrap_or(name);
        table.map_or_else(|| value.to_owned(), |table| format!("{table}: {value}"))
    };
    Ok(Some(Field {
        stable: table.map_or_else(|| name.to_owned(), |table| format!("{table}.{name}")),
        native: name.to_owned(),
        table: table.map(str::to_owned),
        ru: caption("ru"),
        en: caption("en"),
    }))
}

fn property(name: &str, namespace: &str, value: MetadataValue) -> MetadataProperty {
    MetadataProperty {
        key: PropertyKey {
            name: name.into(),
            namespace: Some(namespace.into()),
        },
        qualifiers: vec![],
        value,
    }
}

fn text_property(name: &str, value: &str) -> MetadataProperty {
    property(name, FORM, MetadataValue::Text(value.into()))
}

fn element(
    kind: &str,
    name: String,
    path: &str,
    children: Vec<FormElementSpec>,
) -> FormElementSpec {
    FormElementSpec {
        kind: kind.into(),
        name,
        properties: vec![text_property("DataPath", path)],
        children,
        auxiliary: vec![],
    }
}

const fn additive_element(element: FormElementSpec) -> FormOperation {
    FormOperation::AddElement {
        parent: FormTarget::Root {},
        before: None,
        element,
    }
}

fn form_operations(
    preset: DocumentFormPreset,
    russian: bool,
    document: &str,
    selected: &[&Field],
) -> Vec<FormOperation> {
    let attribute = match (preset, russian) {
        (DocumentFormPreset::List, true) => "Список",
        (DocumentFormPreset::List, false) => "List",
        (DocumentFormPreset::Card, true) => "Объект",
        (DocumentFormPreset::Card, false) => "Object",
    };
    let mut ops = vec![form_definition(preset, attribute, document)];
    let mut names = BTreeSet::<String>::new();
    if preset == DocumentFormPreset::List {
        names.insert(attribute.to_lowercase());
        let fields = selected
            .iter()
            .map(|field| {
                element(
                    "InputField",
                    unique_name(&field.native, &mut names),
                    &format!("{attribute}.{}", field.native),
                    vec![],
                )
            })
            .collect();
        ops.push(additive_element(element(
            "Table",
            attribute.into(),
            attribute,
            fields,
        )));
    } else {
        let mut seen = BTreeSet::new();
        for field in selected {
            if let Some(table) = &field.table {
                if seen.insert(table) {
                    let node_name = unique_name(table, &mut names);
                    let fields = selected
                        .iter()
                        .filter(|f| f.table.as_ref() == Some(table))
                        .map(|f| {
                            element(
                                "InputField",
                                unique_name(&format!("{table}_{}", f.native), &mut names),
                                &format!("{attribute}.{table}.{}", f.native),
                                vec![],
                            )
                        })
                        .collect();
                    ops.push(additive_element(element(
                        "Table",
                        node_name,
                        &format!("{attribute}.{table}"),
                        fields,
                    )));
                }
            } else {
                ops.push(additive_element(element(
                    "InputField",
                    unique_name(&field.native, &mut names),
                    &format!("{attribute}.{}", field.native),
                    vec![],
                )));
            }
        }
    }
    ops
}

fn form_definition(preset: DocumentFormPreset, attribute: &str, document: &str) -> FormOperation {
    let kind = match preset {
        DocumentFormPreset::List => "DynamicList".to_owned(),
        DocumentFormPreset::Card => format!("DocumentObject.{document}"),
    };
    let mut props = vec![
        property(
            "Type",
            FORM,
            MetadataValue::Record(vec![property(
                "Type",
                CORE,
                MetadataValue::QualifiedText {
                    text: kind.clone(),
                    key: PropertyKey {
                        name: kind,
                        namespace: Some(CFG.into()),
                    },
                },
            )]),
        ),
        text_property("MainAttribute", "true"),
    ];
    if preset == DocumentFormPreset::List {
        let mut settings = property(
            "Settings",
            FORM,
            MetadataValue::Record(vec![
                text_property("ManualQuery", "false"),
                text_property("DynamicDataRead", "true"),
                text_property("MainTable", &format!("Document.{document}")),
                text_property("ListSettings", ""),
            ]),
        );
        settings.qualifiers.push((
            PropertyKey {
                name: "type".into(),
                namespace: Some(XSI.into()),
            },
            "DynamicList".into(),
        ));
        props.push(settings);
    }
    FormOperation::AddDefinition {
        section: FormDefinitionKind::Attribute,
        table: None,
        parent: None,
        name: attribute.into(),
        properties: props,
    }
}

fn unique_name(base: &str, names: &mut BTreeSet<String>) -> String {
    let mut name = base.to_owned();
    let mut n = 2;
    while !names.insert(name.to_lowercase()) {
        name = format!("{base}{n}");
        n += 1;
    }
    name
}
