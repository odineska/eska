//! Explicit protocol DTO conversion; internal serde representations are not the wire format.

use eska_presentation::localization::{Locale, LocalizationValue, Localizer};
use eska_project_core::project::{
    configurator::{ChildrenState, TreeLabel, TreeNode},
    designer_source::{SourceLocation, SourceRole},
    metadata_model::{
        CollectionKind, MetadataKind, MetadataProperty, MetadataValue, NodeId, ObjectId,
        PropertyKey, ValueIssue,
    },
    metadata_parser::{Diagnostic, LocatedProperty, ParseIssue},
    metadata_workspace::{
        ObjectSummary, ProjectSession,
        search::{IndexProgress, IndexState, MatchRank, SearchHit},
    },
};
use serde_json::{Value, json};

pub struct Labels {
    pub(crate) ru: Localizer,
    pub(crate) en: Localizer,
}
impl Labels {
    /// Load both embedded locales once, independently of the client's preferred locale.
    pub fn new() -> Result<Self, eska_presentation::localization::LocalizationError> {
        Ok(Self {
            ru: Localizer::try_new(Locale::RuRu)?,
            en: Localizer::try_new(Locale::EnUs)?,
        })
    }
    pub(super) fn caption(&self, key: &str) -> Value {
        json!({"ru-RU":self.ru.text(key),"en-US":self.en.text(key)})
    }

    /// Editable choices always retain a readable fallback for each locale independently.
    pub(super) fn type_caption(&self, key: &PropertyKey) -> Value {
        let caption = |locale: &Localizer| {
            localized_type_caption(locale, key).unwrap_or_else(|| key.name.clone())
        };
        json!({"ru-RU":caption(&self.ru),"en-US":caption(&self.en)})
    }

    /// Optional DTO annotations require a known caption in both locales.
    fn known_type_caption(&self, key: &PropertyKey) -> Option<Value> {
        translations(
            localized_type_caption(&self.ru, key),
            localized_type_caption(&self.en, key),
        )
    }

    pub(super) fn label(&self, value: &TreeLabel) -> Value {
        match value {
            TreeLabel::Name(text) => json!({"kind":"name","text":text}),
            TreeLabel::Key(key) => json!({"kind":"key","key":key,"translations":self.caption(key)}),
            TreeLabel::IndexedKey { key, index } => {
                let arguments = [("index", LocalizationValue::Number(i64::from(*index)))];
                json!({"kind":"key","key":key,"translations":{
                    "ru-RU":self.ru.format(key, &arguments),
                    "en-US":self.en.format(key, &arguments)
                }})
            }
        }
    }
    /// Project one node without serializing its potentially large children list.
    pub fn node(&self, value: &TreeNode) -> Value {
        let state = match value.state {
            ChildrenState::Empty => "empty",
            ChildrenState::NonEmpty => "non_empty",
            ChildrenState::Unloaded => "unloaded",
            ChildrenState::Error => "error",
        };
        let mut result = json!({
            "metadataKind": value.metadata_kind.map(MetadataKind::as_str),
            "state": state,
            "expandedByDefault": value.expanded_by_default,
            "rootSection": value.root_section,
        });
        // Move nested values directly to avoid serializing each subtree again via json!.
        result["id"] = node_id(&value.id);
        result["parent"] = value.parent.as_ref().map_or(Value::Null, node_id);
        result["label"] = self.label(&value.label);
        result["diagnostics"] = Value::Array(value.diagnostics.iter().map(diagnostic).collect());
        if let Some(kind) = value.metadata_kind {
            let kinds = eska_project_core::project::metadata_create::kinds_for_owner(kind);
            // Keep the old lightweight hints stable; resource discovery uses an explicit capability.
            if !matches!(
                kind,
                MetadataKind::InformationRegister | MetadataKind::AccumulationRegister
            ) && !kinds.is_empty()
                && matches!(value.id, NodeId::Object(_))
            {
                result["creationKinds"] = json!(kinds);
            }
            if matches!(value.id, NodeId::Object(_)) {
                result["objectCreation"] = json!(
                    value.module_creation || !eska_project_core::project::configurator::ConfiguratorSchema::collections(
                        kind
                    )
                    .is_empty()
                );
            }
        }
        if matches!(
            &value.id,
            NodeId::Collection {
                kind: CollectionKind::Modules,
                ..
            }
        ) {
            result["objectCreation"] = json!(value.module_creation);
        }
        result
    }
}

/// Platform vocabulary takes precedence over generated configuration type names.
fn localized_type_caption(locale: &Localizer, key: &PropertyKey) -> Option<String> {
    locale
        .type_caption(key)
        .or_else(|| super::property_presentation::qualified_type_caption(locale, key))
}

/// Node identities are discriminated by role, never by a localized label or source path.
pub fn node_id(value: &NodeId) -> Value {
    match value {
        NodeId::Object(id) => json!({"kind":"object","objectId":id.as_str()}),
        NodeId::StandardAttribute { owner, name } => {
            json!({"kind":"standardAttribute","owner":owner.as_str(),"name":name})
        }
        NodeId::Module { owner, role } => {
            json!({"kind":"module","owner":owner.as_str(),"role":role.as_str()})
        }
        NodeId::Collection {
            owner,
            kind: collection,
        } => {
            let collection = match collection {
                CollectionKind::Metadata(kind) => {
                    json!({"kind":"metadata","metadataKind":kind.as_str()})
                }
                CollectionKind::Common => json!({"kind":"common"}),
                CollectionKind::StandardAttributes => json!({"kind":"standardAttributes"}),
                CollectionKind::Modules => json!({"kind":"modules"}),
                CollectionKind::Unsupported => json!({"kind":"unsupported"}),
            };
            json!({"kind":"collection","owner":owner.as_str(),"collection":collection})
        }
    }
}

/// Reuse the established reversible native path encoding.
pub fn path(value: &std::path::Path) -> Value {
    let (value, encoding) = eska_presentation::encoding::json_path(value.as_os_str());
    json!({"value":value,"encoding":encoding})
}

/// Unknown reference UUIDs remain null until that descriptor is loaded.
pub fn object(value: &ObjectSummary) -> Value {
    json!({"objectId":value.id.as_str(),"metadataKind":value.kind.as_str(),"name":value.name,"parent":value.parent.as_ref().map(eska_project_core::project::metadata_model::ObjectId::as_str),"uuid":value.uuid,"synonyms":value.synonyms})
}

/// Parser diagnostics preserve structural context without including XML source text.
pub fn diagnostic(value: &Diagnostic) -> Value {
    let (code, details) = match &value.issue {
        ParseIssue::UnsupportedRoot => ("unsupported_root", json!({})),
        ParseIssue::UnknownKind { namespace, name } => {
            ("unknown_kind", json!({"namespace":namespace,"name":name}))
        }
        ParseIssue::InvalidObject => ("invalid_object", json!({})),
        ParseIssue::DuplicateIdentity(id) => {
            ("duplicate_identity", json!({"objectId":id.as_str()}))
        }
        ParseIssue::UnsupportedValue => ("unsupported_value", json!({})),
    };
    json!({"code":code,"range":{"start":value.range.start,"end":value.range.end},"details":details})
}

#[derive(Clone, Copy)]
pub enum PropertyView {
    Inspect,
    Ide,
}

/// Only the full sheet can disambiguate a filling value using its sibling type declaration.
pub fn properties(
    labels: &Labels,
    project: &mut ProjectSession,
    id: &ObjectId,
    owner: MetadataKind,
    fields: &[LocatedProperty],
    view: PropertyView,
) -> Vec<Value> {
    use super::property_presentation::{Presenter, declared_type_index, empty_date_fill_index};
    let mut forms = eska_project_core::project::metadata_workspace::FormSelectors::default();
    let configuration = project.project().configuration().project_type()
        == eska_project_core::project::ProjectType::Configuration;
    let mut presenter = Presenter::new(labels, project, owner);
    let declared = declared_type_index(owner, fields);
    let direct_candidate = |field: &LocatedProperty| {
        if eska_project_core::project::metadata_workspace::root_type_members_profile(owner) {
            eska_project_core::project::metadata_workspace::is_root_type_members_candidate(
                owner,
                &field.property,
            )
        } else {
            eska_project_core::project::metadata_workspace::is_direct_reference_type_candidate(
                &field.property,
            )
        }
    };
    let direct_reference_profile = configuration
        && (eska_project_core::project::metadata_workspace::root_type_members_profile(owner)
            || eska_project_core::project::metadata_workspace::supports_field_links(owner))
        && declared.map_or_else(
            || fields.iter().any(direct_candidate),
            |index| direct_candidate(&fields[index]),
        )
        && (eska_project_core::project::metadata_workspace::root_type_members_profile(owner)
            || eska_project_core::project::metadata_workspace::direct_reference_type_profile(id));

    let mut values: Vec<_> = fields
        .iter()
        .enumerate()
        .map(|(index, field)| {
            let mut value = property(labels, owner, field);
            if configuration && forms.collect(index, &field.property) {
                return value;
            }
            if direct_reference_profile && direct_candidate(field) {
                return value;
            }
            let is_declaration = declared == Some(index);
            if is_declaration || matches!(view, PropertyView::Ide) {
                presenter.annotate(&field.property, &mut value, is_declaration.then_some(view));
            }
            value
        })
        .collect();
    if configuration {
        presenter.annotate_forms(id, &forms, fields, &mut values);
        presenter.annotate_members(id, fields, &mut values);
    }
    if let Some(index) = empty_date_fill_index(owner, fields, declared) {
        values[index]["value"]["caption"] = labels.caption("platform-presentation-empty-date");
    }
    values
}

/// Preserve property order, namespace-aware keys and UTF-8 byte ranges.
pub(super) fn property(labels: &Labels, owner: MetadataKind, value: &LocatedProperty) -> Value {
    let mut result = property_record(labels, owner, &value.property);
    result["range"] = json!({"start":value.range.start,"end":value.range.end});
    result
}

pub(super) fn property_record(
    labels: &Labels,
    owner: MetadataKind,
    value: &MetadataProperty,
) -> Value {
    field(labels, owner, &value.key, &mut Vec::new(), value)
}

/// Preserve the standard-attribute XML context when presenting saved overrides without its wrappers.
pub(super) fn standard_attribute_property(
    labels: &Labels,
    owner: MetadataKind,
    label: &TreeLabel,
    value: &MetadataProperty,
) -> Value {
    let root = PropertyKey {
        namespace: Some("http://v8.1c.ru/8.3/MDClasses".into()),
        name: "StandardAttributes".into(),
    };
    let attribute = PropertyKey {
        namespace: Some("http://v8.1c.ru/8.3/xcf/readable".into()),
        name: "StandardAttribute".into(),
    };
    let mut result = if value.key.namespace == attribute.namespace {
        field(labels, owner, &root, &mut vec![&root, &attribute], value)
    } else {
        property_record(labels, owner, value)
    };
    if value.key.name == "Name" {
        result["value"]["caption"] = labels.label(label)["translations"].clone();
    }
    // The virtual node intentionally has no editable source range.
    result["range"] = json!({"start":0,"end":0});
    result
}

/// Nested record fields retain repeats and qualifiers rather than becoming a JSON map.
fn field<'a>(
    labels: &Labels,
    owner: MetadataKind,
    root: &PropertyKey,
    path: &mut Vec<&'a PropertyKey>,
    value: &'a MetadataProperty,
) -> Value {
    let mut content = match &value.value {
        MetadataValue::Text(text)
        | MetadataValue::QualifiedText { text, .. }
        | MetadataValue::TypedText { text, .. } => {
            json!({"kind":"text","text":text})
        }
        MetadataValue::Localized(items) => json!({"kind":"localized","items":items}),
        MetadataValue::Record(fields) => {
            path.push(&value.key);
            let children: Vec<_> = fields
                .iter()
                .map(|value| field(labels, owner, root, path, value))
                .collect();
            path.pop();
            let mut record = json!({"kind":"record"});
            record["fields"] = Value::Array(children);
            record
        }
        MetadataValue::Unsupported(issue) => {
            json!({"kind":"unsupported","issue":match issue { ValueIssue::MixedContent => "mixed_content", ValueIssue::InvalidLocalizedText => "invalid_localized_text" }})
        }
    };
    let value_caption = match &value.value {
        MetadataValue::Text(text) => translations(
            labels
                .ru
                .property_value_caption(owner, root, path, &value.key, text),
            labels
                .en
                .property_value_caption(owner, root, path, &value.key, text),
        ),
        MetadataValue::TypedText { key, text } => translations(
            labels.ru.typed_value_caption(key, text).or_else(|| {
                labels
                    .ru
                    .property_value_caption(owner, root, path, &value.key, text)
            }),
            labels.en.typed_value_caption(key, text).or_else(|| {
                labels
                    .en
                    .property_value_caption(owner, root, path, &value.key, text)
            }),
        ),
        MetadataValue::QualifiedText { key, .. } => {
            let builtin = labels.known_type_caption(key);
            // User-defined XDTO names are meaningful; their arbitrary XML prefixes are not labels.
            builtin.or_else(|| {
                matches!(
                    value.key.name.as_str(),
                    "XDTOValueType" | "XDTOReturningValueType"
                )
                .then(|| json!({"ru-RU":key.name,"en-US":key.name}))
            })
        }
        _ => None,
    };
    if let Some(caption) = value_caption {
        content["caption"] = caption;
    }
    if super::property_types::is_boolean_value(owner, root, path, value) {
        content["scalarType"] = json!("boolean");
    }
    let qualifiers: Vec<_> = value
        .qualifiers
        .iter()
        .map(|(key, text)| qualifier(labels, value, key, text))
        .collect();
    let mut result = json!({"key":value.key});
    result["qualifiers"] = Value::Array(qualifiers);
    result["value"] = content;
    let caption_owner = path.is_empty().then_some(owner);
    if let Some(caption) = translations(
        labels.ru.property_caption(caption_owner, &value.key),
        labels.en.property_caption(caption_owner, &value.key),
    ) {
        result["caption"] = caption;
    }
    result
}

fn qualifier(labels: &Labels, field: &MetadataProperty, key: &PropertyKey, text: &str) -> Value {
    let mut qualifier = json!({"key":key,"value":text});
    if key.namespace.is_none() && matches!(key.name.as_str(), "name" | "width")
        || key.namespace.as_deref() == Some("http://www.w3.org/2001/XMLSchema-instance")
            && matches!(key.name.as_str(), "type" | "nil")
    {
        qualifier["keyCaption"] = labels.caption(&format!("form-inspector-qualifier-{}", key.name));
        if key.name == "nil" && super::property_types::boolean_literal(text) {
            qualifier["scalarType"] = json!("boolean");
        }
    }
    if let Some(caption) = translations(
        labels.ru.qualifier_caption(&field.key, key, text),
        labels.en.qualifier_caption(&field.key, key, text),
    ) {
        qualifier["caption"] = caption;
    }
    if field.key.namespace.as_deref() == Some("http://v8.1c.ru/8.3/xcf/logform")
        && field.key.name == "Event"
        && key.namespace.is_none()
        && key.name == "callType"
    {
        qualifier["keyCaption"] = labels.caption("form-inspector-qualifier-callType");
    }
    if key.namespace.is_none() && super::property_types::appearance_field(field, "Font") {
        let name = key.name.as_str();
        let flag = matches!(name, "bold" | "italic" | "underline" | "strikeout");
        if flag || matches!(name, "ref" | "kind" | "faceName" | "height" | "scale") {
            qualifier["keyCaption"] = labels.caption(&format!("form-inspector-qualifier-{name}"));
        }
        if name == "kind" {
            let family = match text {
                "StyleItem" => Some("form-inspector-style-item"),
                "WindowsFont" => Some("form-inspector-system-font"),
                _ => None,
            };
            if let Some(family) = family {
                qualifier["caption"] = labels.caption(family);
            }
        }
        if flag && super::property_types::boolean_literal(text) {
            qualifier["scalarType"] = json!("boolean");
        }
    }
    qualifier
}

/// Captions are optional additive metadata and always contain both supported locales.
pub(super) fn translations(ru: Option<String>, en: Option<String>) -> Option<Value> {
    Some(json!({"ru-RU":ru?, "en-US":en?}))
}

/// Module roles and inline logical addresses stay separate from physical paths.
pub fn source(value: &SourceLocation) -> Value {
    let role = match value.role {
        SourceRole::Descriptor => json!({"kind":"descriptor"}),
        SourceRole::Payload => json!({"kind":"payload"}),
        SourceRole::Module(role) => json!({"kind":"module","role":role.as_str()}),
    };
    json!({"path":path(&value.path),"role":role,"inline":value.inline.iter().map(|part| json!({"metadataKind":part.kind.as_str(),"name":part.name})).collect::<Vec<_>>()})
}

/// Explicit state mapping prevents internal Rust variant names from leaking into clients.
pub fn progress(value: &IndexProgress) -> Value {
    let state = match value.state {
        IndexState::NotStarted => "not_started",
        IndexState::Building => "building",
        IndexState::Cancelled => "cancelled",
        IndexState::Ready => "ready",
        IndexState::Incomplete => "incomplete",
    };
    json!({"state":state,"indexedObjects":value.indexed_objects,"pendingDescriptors":value.pending_descriptors,"failedDescriptors":value.failed_descriptors})
}

/// Scope and generation are carried once in the enclosing response.
pub fn hit(value: &SearchHit) -> Value {
    let rank = match value.rank {
        MatchRank::ExactName => "exact_name",
        MatchRank::ExactSynonym => "exact_synonym",
        MatchRank::PrefixName => "prefix_name",
        MatchRank::PrefixSynonym => "prefix_synonym",
        MatchRank::SubstringName => "substring_name",
        MatchRank::SubstringSynonym => "substring_synonym",
    };
    json!({"objectId":value.object.as_str(),"node":node_id(&value.node),"metadataKind":value.kind.as_str(),"name":value.name,"synonyms":value.synonyms,"ancestry":value.ancestry.iter().map(node_id).collect::<Vec<_>>(),"rank":rank})
}

/// Encode image bytes only at the wire boundary; status keys remain locale-independent.
pub fn picture(preview: &eska_project_core::project::designer_source::PicturePreview) -> Value {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use eska_project_core::project::designer_source::{PictureError, PicturePreview};
    let status = match preview {
        PicturePreview::Ready(picture) => {
            let mut value = json!({"status":"ready", "mimeType":picture.mime_type,
            "data":STANDARD.encode(&picture.bytes), "fileName":picture.file_name});
            if picture.is_template {
                value["isTemplate"] = json!(true);
            }
            if let Some((width, height)) = picture.glyph_size {
                value["glyph"] = json!({"width":width,"height":height});
            }
            return value;
        }
        // Metadata properties use the existing no-image status; forms retain empty semantics.
        PicturePreview::Empty { .. } | PicturePreview::Failed(PictureError::Missing) => "missing",
        PicturePreview::Failed(PictureError::Unsupported) => "unsupported",
        PicturePreview::Failed(PictureError::Invalid) => "invalid",
        PicturePreview::Failed(PictureError::TooLarge) => "too_large",
        PicturePreview::Failed(PictureError::Unavailable) => "unavailable",
    };
    json!({"status":status})
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ide::{creation, editing};
    use eska_project_core::project::{
        metadata_create::{self, CreationReference, CreationSchema},
        metadata_model::ObjectId,
        metadata_workspace::PropertyTypeChoice,
    };

    fn qualified_property(name: &str, key: &PropertyKey) -> MetadataProperty {
        MetadataProperty {
            key: PropertyKey {
                namespace: Some("http://v8.1c.ru/8.3/MDClasses".into()),
                name: name.into(),
            },
            qualifiers: Vec::new(),
            value: MetadataValue::QualifiedText {
                text: format!("prefix:{}", key.name),
                key: key.clone(),
            },
        }
    }

    #[test]
    fn primitive_type_captions_match_without_changing_keys() {
        let labels = Labels::new().unwrap();
        let capabilities = metadata_create::capabilities();
        let wire = creation::capabilities(&labels, &capabilities);
        for (choice, native) in wire["primitiveTypes"]
            .as_array()
            .unwrap()
            .iter()
            .zip(&capabilities.primitive_types)
        {
            let editing = editing::type_choice(
                &labels,
                &PropertyTypeChoice {
                    key: native.key.clone(),
                    object: None,
                },
            );
            let property = property_record(
                &labels,
                MetadataKind::Document,
                &qualified_property("Type", &native.key),
            );
            assert_eq!(choice["key"], json!(native.key));
            assert_eq!(editing["key"], choice["key"]);
            assert_eq!(editing["caption"], choice["caption"]);
            assert_eq!(property["value"]["caption"], choice["caption"]);
        }
    }

    #[test]
    fn generated_type_captions_keep_keys_and_unknown_dto_fallbacks() {
        let labels = Labels::new().unwrap();
        let capabilities = metadata_create::capabilities();
        let owner: ObjectId = serde_json::from_value(json!("document:Заявка")).unwrap();
        for (namespace, name, known) in [
            (
                "http://v8.1c.ru/8.1/data/enterprise/current-config",
                "DocumentRef.Заявка",
                true,
            ),
            (
                "http://v8.1c.ru/8.1/data/enterprise/current-config",
                "UnknownType.Заявка",
                false,
            ),
            ("urn:user-defined", "DocumentRef.Заявка", false),
        ] {
            let key = PropertyKey {
                namespace: Some(namespace.into()),
                name: name.into(),
            };
            let schema = CreationSchema {
                owner: owner.clone(),
                snapshot: "snapshot".into(),
                writable: true,
                capabilities: capabilities.clone(),
                kinds: Vec::new(),
                references: vec![CreationReference {
                    object: owner.clone(),
                    kind: MetadataKind::Document,
                    name: "Заявка".into(),
                    key: key.clone(),
                }],
                languages: Vec::new(),
            };
            let creation = creation::schema(&labels, &schema);
            let editing = editing::type_choice(
                &labels,
                &PropertyTypeChoice {
                    key: key.clone(),
                    object: None,
                },
            );
            let caption = &creation["references"][0]["caption"];
            assert_eq!(creation["references"][0]["key"], json!(key));
            assert_eq!(editing["key"], json!(key));
            assert_eq!(&editing["caption"], caption);
            for field in ["Type", "XDTOValueType", "XDTOReturningValueType"] {
                let property = qualified_property(field, &key);
                let wire = property_record(&labels, MetadataKind::Document, &property);
                assert_eq!(wire["key"], json!(property.key));
                assert_eq!(wire["value"]["text"], format!("prefix:{name}"));
                if known || field != "Type" {
                    assert_eq!(&wire["value"]["caption"], caption);
                } else {
                    assert!(wire["value"].get("caption").is_none());
                    assert_eq!(caption, &json!({"ru-RU":name,"en-US":name}));
                }
            }
        }
    }
}
