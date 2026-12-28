//! Observations from discovery only. Write policies still verify their own live inputs.

use serde::Serialize;

use super::ProjectSession;
use crate::project::{
    Project, ProjectType, SourceFormat,
    metadata_edit::{EditingProfile, ProfileOrigin, snapshot_digest},
    metadata_model::{MetadataKind, MetadataValue, ObjectId},
    metadata_parser::{MD_NAMESPACE, ParsedDescriptor, simple_text},
};

#[derive(Clone, Copy, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
enum XmlStatus {
    #[default]
    Unavailable,
    Missing,
    Malformed,
    Known,
    Unsupported,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct XmlVersion {
    version: Option<String>,
    status: XmlStatus,
}

impl XmlVersion {
    pub(super) fn is_well_formed(text: &str) -> bool {
        let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
        text.len() <= 32
            && text
                .split_once('.')
                .is_some_and(|(a, b)| digits(a) && digits(b))
    }

    /// Bound untrusted XML tokens before retaining or publishing them.
    pub(crate) fn observed(value: Option<&str>) -> Self {
        let status = match value {
            None => XmlStatus::Missing,
            Some("2.20" | "2.21" | "2.22") => XmlStatus::Known,
            Some(text) if Self::is_well_formed(text) => XmlStatus::Unsupported,
            Some(_) => XmlStatus::Malformed,
        };
        Self {
            version: value
                .filter(|_| !matches!(status, XmlStatus::Malformed))
                .map(str::to_owned),
            status,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct DescriptorContext {
    root_xml_version: Option<String>,
    root_xml_status: XmlStatus,
    compatibility_mode: Option<String>,
    compatibility_mode_status: ModeStatus,
}

#[derive(Clone, Copy, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
enum ModeStatus {
    #[default]
    Unavailable,
    Missing,
    Observed,
}

fn mode_field(project_type: ProjectType) -> &'static str {
    if project_type == ProjectType::Extension {
        "ConfigurationExtensionCompatibilityMode"
    } else {
        "CompatibilityMode"
    }
}

impl DescriptorContext {
    pub(super) fn from_descriptor(parsed: &ParsedDescriptor, project_type: ProjectType) -> Self {
        let field = mode_field(project_type);
        let mut values = parsed
            .objects
            .first()
            .and_then(|root| root.properties.as_ref())
            .into_iter()
            .flatten()
            .map(|item| &item.property)
            .filter(|property| {
                property.key.namespace.as_deref() == Some(MD_NAMESPACE)
                    && property.key.name == field
            });
        let first = values.next();
        let mode = first.and_then(|property| match &property.value {
            MetadataValue::Text(text)
            | MetadataValue::TypedText { text, .. }
            | MetadataValue::QualifiedText { text, .. } => Some(text.as_str()),
            _ => None,
        });
        Self::new(
            parsed.version.as_deref(),
            first.is_some(),
            mode.filter(|_| values.next().is_none()),
        )
    }

    pub(super) fn from_xml(root: roxmltree::Node<'_, '_>, project_type: ProjectType) -> Self {
        let field = mode_field(project_type);
        let mut fields = root
            .children()
            .filter(|n| n.has_tag_name((MD_NAMESPACE, "Configuration")))
            .flat_map(|n| n.children())
            .filter(|n| n.has_tag_name((MD_NAMESPACE, "Properties")))
            .flat_map(|n| n.children())
            .filter(|n| n.has_tag_name((MD_NAMESPACE, field)));
        let first = fields.next();
        let mode = first
            .filter(|node| fields.next().is_none() && node.range().len() <= 512)
            .and_then(simple_text);
        Self::new(root.attribute("version"), first.is_some(), mode.as_deref())
    }

    fn new(version: Option<&str>, has_mode: bool, mode: Option<&str>) -> Self {
        let compatibility_mode = mode
            .filter(|text| text.len() <= 128 && !text.trim().is_empty())
            .map(str::to_owned);
        let version = XmlVersion::observed(version);
        Self {
            root_xml_version: version.version,
            root_xml_status: version.status,
            compatibility_mode_status: if compatibility_mode.is_some() {
                ModeStatus::Observed
            } else if has_mode {
                ModeStatus::Unavailable
            } else {
                ModeStatus::Missing
            },
            compatibility_mode,
        }
    }
}

/// Machine-readable evidence, independent of supported operations and write access.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct XmlContext {
    source_format: Option<&'static str>,
    #[serde(flatten)]
    root: DescriptorContext,
    target_kind: Option<&'static str>,
    target_xml_version: Option<String>,
    target_xml_status: XmlStatus,
    mixed_xml: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    form_owner_xml: Option<XmlVersion>,
    #[serde(skip_serializing_if = "Option::is_none")]
    form_descriptor_xml: Option<XmlVersion>,
    configured_platform_version: Option<String>,
    editing_profile: Option<&'static str>,
    profile_origin: ProfileOrigin,
}

impl XmlContext {
    pub(super) fn root_version(&self) -> Option<&str> {
        self.root.root_xml_version.as_deref()
    }

    /// A scaffold has manifest settings but no XML to observe yet.
    #[must_use]
    pub fn scaffold(project: &Project) -> Self {
        let target = project.configuration().build_settings().platform_version();
        let (profile, profile_origin) = EditingProfile::selection(target);
        Self {
            source_format: Some(match project.configuration().source_format() {
                SourceFormat::DesignerXml => "designer-xml",
            }),
            configured_platform_version: target.map(|v| v.as_str().to_owned()),
            editing_profile: Some(profile.name()),
            profile_origin,
            ..Self::default()
        }
    }
}

impl ProjectSession {
    /// Read only an already validated entry, without touching LRU order or reloading evictions.
    fn indexed_version(&self, id: &ObjectId, snapshot: Option<&str>) -> XmlVersion {
        // Resolving a command can probe disk to distinguish inline and standalone layouts.
        if self
            .objects
            .get(id)
            .is_none_or(|object| object.kind == MetadataKind::Command)
        {
            return XmlVersion::default();
        }
        let Ok((_, candidates)) = self.source.descriptor_candidates(id) else {
            return XmlVersion::default();
        };
        candidates
            .iter()
            .find_map(|path| {
                let parsed = self.cache.peek(path)?;
                if let Some(expected) = snapshot
                    && snapshot_digest(self.fingerprints.get(path)?) != expected
                {
                    return None;
                }
                Some(XmlVersion::observed(parsed.version.as_deref()))
            })
            .unwrap_or_default()
    }

    pub(super) fn object_xml_context(
        &self,
        parent: Option<&ObjectId>,
        root: DescriptorContext,
    ) -> XmlContext {
        let mut context = XmlContext {
            root,
            ..XmlContext::scaffold(self.project())
        };
        if let Some(id) = parent {
            context.set_target("objectDescriptor", self.indexed_version(id, None));
        }
        context
    }

    pub(super) fn creation_xml_context(&self, owner: &ObjectId, snapshot: &str) -> XmlContext {
        self.creation_context_for_version(self.indexed_version(owner, Some(snapshot)))
    }

    pub(super) fn creation_context_for_version(&self, version: XmlVersion) -> XmlContext {
        let mut context = self.object_xml_context(None, self.root_xml.clone());
        context.set_target("objectDescriptor", version);
        context
    }

    pub(super) fn form_xml_context(&self, form: &ObjectId, version: XmlVersion) -> XmlContext {
        let mut context = self.object_xml_context(None, self.root_xml.clone());
        context.form_owner_xml = form.parent().map(|id| self.indexed_version(&id, None));
        context.form_descriptor_xml = Some(self.indexed_version(form, None));
        context.set_target("formPayload", version);
        context
    }
}

impl XmlContext {
    fn set_target(&mut self, kind: &'static str, version: XmlVersion) {
        self.target_kind = Some(kind);
        self.target_xml_version = version.version;
        self.target_xml_status = version.status;
        self.mixed_xml = self.mixed_versions();
    }

    fn mixed_versions(&self) -> Option<bool> {
        let versions = [
            Some(&self.root.root_xml_version),
            Some(&self.target_xml_version),
            self.form_owner_xml.as_ref().map(|v| &v.version),
            self.form_descriptor_xml.as_ref().map(|v| &v.version),
        ]
        .into_iter()
        .flatten();
        let complete = versions.clone().all(Option::is_some);
        let mut known = versions.flatten();
        let first = known.next()?;
        if known.any(|v| v != first) {
            Some(true)
        } else {
            complete.then_some(false)
        }
    }
}
