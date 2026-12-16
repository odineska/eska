use super::{
    EditError, FileChange, Guard, Inputs, MetadataKind, ObjectError, ObjectId, ProjectSession,
    ProjectType, WorkspaceError, exact_property, invalid, reject_adopted, snapshot_bytes,
    sole_object, verify_registration, xml,
};
use roxmltree::Node;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fmt::Write as _, path::PathBuf};

const NS: &str = "http://v8.1c.ru/8.2/roles";
const ALLOWED: &[(&str, &[&str])] = &[
    ("Read", &[]),
    ("View", &["Read"]),
    ("Insert", &["Read"]),
    ("Update", &["Read"]),
    ("Edit", &["Read", "View", "Update"]),
    ("InteractiveInsert", &["Read", "View", "Insert"]),
];
// Verified by native Designer 8.3.27.2342, XML 2.20, separately for both owner kinds.
const DELETE_RIGHTS: &[(&str, &[&str])] = &[
    ("Delete", &["Read"]),
    (
        "InteractiveDelete",
        &["Read", "Update", "Delete", "View", "Edit"],
    ),
];
const LIMIT: u64 = 8 * 1024 * 1024;
type Pair<'a> = (&'a ObjectId, &'a ObjectId);

#[derive(Serialize)]
pub struct Choice {
    id: ObjectId,
    name: String,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Right {
    object_id: ObjectId,
    role_id: ObjectId,
    name: String,
    #[serde(flatten)]
    declaration: Declaration,
    restricted: bool,
    editable: bool,
}
#[derive(Serialize)]
struct Declaration {
    enabled: bool,
    declared: bool,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RoleRights {
    pub snapshot: String,
    pub writable: bool,
    pub paths: Vec<PathBuf>,
    objects: Vec<Choice>,
    roles: Vec<Choice>,
    rights: Vec<Right>,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RoleChange {
    name: String,
    enabled: bool,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RightDelta {
    name: String,
    before: Option<bool>,
    after: bool,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RoleEdit {
    snapshot: String,
    output_snapshot: String,
    changed: bool,
    changes: Vec<RightDelta>,
    pub paths: Vec<PathBuf>,
}
struct Source {
    inputs: Inputs,
    paths: Vec<PathBuf>,
    bytes: Vec<u8>,
    snapshot: String,
    object_name: String,
    version: String,
    writable: bool,
    explicit_only: bool,
    delete_profile: bool,
}
const fn bad() -> ObjectError {
    invalid("rights", "unsupported_role_rights")
}
const fn kind_tag(kind: MetadataKind) -> Option<&'static str> {
    match kind {
        MetadataKind::Catalog => Some("Catalog"),
        MetadataKind::Document => Some("Document"),
        _ => None,
    }
}
fn children<'a, 'i>(node: Node<'a, 'i>, name: &'static str) -> impl Iterator<Item = Node<'a, 'i>> {
    node.children().filter(move |n| n.has_tag_name((NS, name)))
}
fn unique<'a, 'i>(
    node: Node<'a, 'i>,
    name: &'static str,
) -> Result<Option<Node<'a, 'i>>, ObjectError> {
    let mut list = children(node, name);
    let first = list.next();
    if list.next().is_some() {
        return Err(bad());
    }
    Ok(first)
}
fn scalar<'a>(node: Node<'a, '_>) -> Result<&'a str, ObjectError> {
    if node.children().any(|n| !n.is_text()) {
        return Err(bad());
    }
    node.text().ok_or_else(bad)
}
fn bool_value(value: &str) -> Result<bool, ObjectError> {
    match value {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(bad()),
    }
}
struct Fact<'a, 'i> {
    value: Node<'a, 'i>,
    enabled: bool,
    restricted: bool,
}
struct Parsed<'a, 'i> {
    object: Option<Node<'a, 'i>>,
    facts: BTreeMap<&'a str, Fact<'a, 'i>>,
    explicit_defaults: bool,
    delete_profile: bool,
}
fn parse<'a, 'i>(root: Node<'a, 'i>, source: &Source) -> Result<Parsed<'a, 'i>, ObjectError> {
    if !root.has_tag_name((NS, "Rights"))
        || root.attribute("version") != Some(source.version.as_str())
    {
        return Err(bad());
    }
    let default = unique(root, "setForNewObjects")?.map(scalar).transpose()?;
    let explicit_defaults = !source.explicit_only && default == Some("false");
    let mut object = None;
    for node in children(root, "object") {
        let name = scalar(unique(node, "name")?.ok_or_else(bad)?)?;
        if name == source.object_name && object.replace(node).is_some() {
            return Err(bad());
        }
    }
    let mut facts = BTreeMap::new();
    if let Some(object) = object {
        for node in children(object, "right") {
            let name = scalar(unique(node, "name")?.ok_or_else(bad)?)?;
            let value = unique(node, "value")?.ok_or_else(bad)?;
            let enabled = bool_value(scalar(value)?)?;
            let restricted = node.children().any(|n| {
                n.is_element() && !n.has_tag_name((NS, "name")) && !n.has_tag_name((NS, "value"))
            });
            if facts
                .insert(
                    name,
                    Fact {
                        value,
                        enabled,
                        restricted,
                    },
                )
                .is_some()
            {
                return Err(bad());
            }
        }
    }
    Ok(Parsed {
        object,
        facts,
        explicit_defaults,
        delete_profile: source.delete_profile && explicit_defaults,
    })
}
fn rules(p: &Parsed<'_, '_>) -> impl Iterator<Item = (&'static str, &'static [&'static str])> {
    ALLOWED
        .iter()
        .chain(DELETE_RIGHTS.iter().filter(|_| p.delete_profile))
        .copied()
}

fn editable(name: &str, p: &Parsed<'_, '_>) -> bool {
    rules(p).any(|(right, _)| right == name)
        && p.facts
            .get(name)
            .map_or(p.explicit_defaults, |f| !f.restricted)
}
fn display(p: &Parsed<'_, '_>, (object, role): Pair<'_>) -> Vec<Right> {
    let names: std::collections::BTreeSet<_> = p
        .facts
        .keys()
        .copied()
        .chain(
            rules(p)
                .map(|(name, _)| name)
                .filter(|name| p.explicit_defaults || p.facts.contains_key(name)),
        )
        .collect();
    names
        .into_iter()
        .map(|name| Right {
            object_id: object.clone(),
            role_id: role.clone(),
            name: name.to_owned(),
            declaration: Declaration {
                enabled: p.facts.get(name).is_some_and(|f| f.enabled),
                declared: p.facts.contains_key(name),
            },
            restricted: p.facts.get(name).is_some_and(|f| f.restricted),
            editable: editable(name, p),
        })
        .collect()
}
fn validate_dependencies(
    p: &Parsed<'_, '_>,
    overrides: &BTreeMap<&str, bool>,
) -> Result<(), ObjectError> {
    let enabled = |name: &str| {
        overrides
            .get(name)
            .copied()
            .or_else(|| p.facts.get(name).map(|f| f.enabled))
            .unwrap_or(false)
    };
    for (name, deps) in rules(p) {
        if !enabled(name) {
            continue;
        }
        let deletion = DELETE_RIGHTS.iter().any(|(right, _)| *right == name);
        if !deletion && deps.iter().any(|dep| !enabled(dep)) {
            return Err(invalid("rights", "role_right_dependencies"));
        }
        if deletion
            && (overrides.contains_key(name) || deps.iter().any(|dep| overrides.contains_key(dep)))
        {
            let granting =
                overrides.get(name) == Some(&true) && !p.facts.get(name).is_some_and(|f| f.enabled);
            let missing = deps
                .iter()
                .copied()
                .filter(|dep| {
                    !enabled(dep) || (granting && p.facts.get(dep).is_some_and(|f| f.restricted))
                })
                .collect::<Vec<_>>();
            if !missing.is_empty() {
                return Err(ObjectError::RoleRightDependencies {
                    right: name,
                    missing,
                });
            }
        }
    }
    // Do not remove base grants while native dependencies outside our known set are enabled.
    if ["Read", "Update", "Insert", "View", "Delete", "Edit"]
        .into_iter()
        .any(|name| {
            overrides.get(name) == Some(&false) && p.facts.get(name).is_some_and(|f| f.enabled)
        })
        && p.facts
            .iter()
            .any(|(name, f)| f.enabled && !rules(p).any(|(known, _)| known == *name))
    {
        return Err(invalid("rights", "role_right_dependencies_unknown"));
    }
    Ok(())
}

fn update(
    text: &str,
    root: Node<'_, '_>,
    p: &Parsed<'_, '_>,
    source: &Source,
    changes: &[RoleChange],
) -> Result<(String, Vec<RightDelta>), ObjectError> {
    if changes.is_empty() || changes.len() > rules(p).count() {
        return Err(bad());
    }
    let mut overrides = BTreeMap::new();
    for change in changes {
        if !editable(&change.name, p)
            || overrides
                .insert(change.name.as_str(), change.enabled)
                .is_some()
        {
            return Err(bad());
        }
    }
    validate_dependencies(p, &overrides)?;
    let mut edits = Vec::new();
    let mut delta = Vec::new();
    let mut added = String::new();
    for (name, enabled) in overrides {
        if let Some(f) = p.facts.get(name) {
            if f.enabled == enabled {
                continue;
            }
            let span = f.value.range();
            let start = span.start + text[span.clone()].find('>').ok_or_else(bad)? + 1;
            let end = span.start + text[span].rfind('<').ok_or_else(bad)?;
            if text.get(start..end) != Some(if f.enabled { "true" } else { "false" }) {
                return Err(bad());
            }
            edits.push((start, end, enabled.to_string()));
            delta.push(RightDelta {
                name: name.to_owned(),
                before: Some(f.enabled),
                after: enabled,
            });
        } else if enabled {
            delta.push(RightDelta {
                name: name.to_owned(),
                before: None,
                after: true,
            });
            write!(
                added,
                "<right><name>{name}</name><value>true</value></right>"
            )
            .map_err(|_| bad())?;
        }
    }
    if !added.is_empty() {
        let owner = p.object.unwrap_or(root);
        // Insert only into explicit unprefixed 1C blocks; do not normalize other layouts.
        if owner.lookup_namespace_uri(None) != Some(NS) {
            return Err(bad());
        }
        let span = owner.range();
        let tag = if p.object.is_some() {
            "</object>"
        } else {
            "</Rights>"
        };
        let at = span.end.checked_sub(tag.len()).ok_or_else(bad)?;
        if text.get(at..span.end) != Some(tag) {
            return Err(bad());
        }
        if p.object.is_none() {
            if source
                .object_name
                .chars()
                .any(|c| matches!(c, '&' | '<' | '>'))
            {
                return Err(bad());
            }
            added = format!(
                "<object><name>{}</name>{added}</object>",
                source.object_name
            );
        }
        edits.push((at, at, added));
    }
    edits.sort_unstable_by_key(|(start, ..)| std::cmp::Reverse(*start));
    let mut out = text.to_owned();
    for (start, end, new) in edits {
        out.replace_range(start..end, &new);
    }
    if out.len() as u64 > LIMIT {
        return Err(bad());
    }
    Ok((out, delta))
}

impl ProjectSession {
    /// List role/object choices or inspect a specific declared pair.
    /// # Errors
    /// Invalid objects, role declarations or unsupported XML.
    pub fn role_rights(
        &mut self,
        object: Option<&ObjectId>,
        role: Option<&ObjectId>,
    ) -> Result<RoleRights, ObjectError> {
        let prefix = match self.project().configuration().project_type() {
            ProjectType::Configuration => None,
            ProjectType::Extension => Some(
                self.extension_authoring_prefix_220(&mut Inputs::default())?
                    .ok_or_else(bad)?,
            ),
            _ => return Err(bad()),
        };
        let matching_prefix = |entry: &super::super::ObjectSummary| {
            prefix
                .as_deref()
                .is_none_or(|prefix| own_name(&entry.name, prefix))
        };
        let choice = |entry: &super::super::ObjectSummary| Choice {
            id: entry.id.clone(),
            name: entry.name.clone(),
        };
        let objects = self
            .objects
            .values()
            .filter(|o| {
                o.parent.is_none()
                    && kind_tag(o.kind).is_some()
                    && (prefix.is_none() || o.kind == MetadataKind::Catalog)
                    && matching_prefix(o)
                    && object.is_none_or(|id| id == &o.id)
            })
            .map(choice)
            .collect();
        let roles = self
            .objects
            .values()
            .filter(|o| {
                o.parent.is_none()
                    && o.kind == MetadataKind::Role
                    && matching_prefix(o)
                    && role.is_none_or(|id| id == &o.id)
            })
            .map(choice)
            .collect();
        let mut state = RoleRights {
            snapshot: String::new(),
            writable: false,
            paths: Vec::new(),
            objects,
            roles,
            rights: Vec::new(),
        };
        if let (Some(object), Some(role)) = (object, role) {
            let source = self.role_source((object, role))?;
            let text = std::str::from_utf8(&source.bytes).map_err(|_| bad())?;
            let doc = xml::document(text)?;
            state.rights = display(&parse(doc.root_element(), &source)?, (object, role));
            state.snapshot = source.snapshot;
            state.writable = source.writable;
            state.paths = source.paths;
        }
        Ok(state)
    }

    /// Preview or publish exact role source edits against reviewed snapshots.
    /// # Errors
    /// Rejects stale snapshots, invalid declarations and protected source.
    pub fn edit_role_rights(
        &mut self,
        object: &ObjectId,
        role: &ObjectId,
        snapshot: &str,
        requested: &[RoleChange],
        output: Option<&str>,
    ) -> Result<RoleEdit, ObjectError> {
        let guard = output
            .map(|_| Guard::acquire(self.project().root()))
            .transpose()?;
        if let Some(guard) = &guard {
            guard.check_clear(self.project().source())?;
        }
        let source = self.role_source((object, role))?;
        if snapshot != source.snapshot {
            return Err(EditError::Conflict.into());
        }
        if !source.writable {
            return Err(EditError::ReadOnly.into());
        }
        let text = std::str::from_utf8(&source.bytes).map_err(|_| bad())?;
        let doc = xml::document(text)?;
        let root = doc.root_element();
        let (next, delta) = update(text, root, &parse(root, &source)?, &source, requested)?;
        let out = snapshot_bytes(
            &serde_json::to_vec(&(
                "role-rights",
                object,
                role,
                snapshot,
                snapshot_bytes(next.as_bytes()),
            ))
            .map_err(|_| EditError::InvalidValue)?,
        );
        if output.is_some_and(|output| output != out) {
            return Err(EditError::Conflict.into());
        }
        let changed = next != text;
        if let Some(guard) = guard
            && changed
        {
            self.publish_template_body(
                &guard,
                &source.inputs,
                FileChange {
                    path: source.paths[3].clone(),
                    before: Some(source.bytes),
                    after: Some(next.into_bytes()),
                },
            )?;
        }
        Ok(RoleEdit {
            snapshot: source.snapshot,
            output_snapshot: out,
            changed,
            changes: delta,
            paths: if changed {
                vec![source.paths[3].clone()]
            } else {
                Vec::new()
            },
        })
    }

    fn role_source(&self, (object, role): Pair<'_>) -> Result<Source, ObjectError> {
        let mut current = Self::open(self.source.reopen().map_err(WorkspaceError::Source)?)?;
        current.source_protections = self.source_protections.clone();
        let project_type = current.project().configuration().project_type();
        let extension = project_type == ProjectType::Extension;
        if !matches!(
            project_type,
            ProjectType::Configuration | ProjectType::Extension
        ) {
            return Err(bad());
        }
        let object_entry = current.reveal_declared_object(object)?;
        let role_entry = current.reveal_declared_object(role)?;
        let tag = kind_tag(object_entry.kind).ok_or_else(bad)?;
        if role_entry.kind != MetadataKind::Role
            || role_entry.parent.is_some()
            || object_entry.parent.is_some()
        {
            return Err(bad());
        }
        let descriptor = |id: &ObjectId| {
            current
                .source
                .object_descriptor(id)
                .map_err(WorkspaceError::Source)?
                .map(|s| s.path)
                .ok_or_else(bad)
        };
        let object_desc = descriptor(object)?;
        let role_desc = descriptor(role)?;
        let root_desc = current.source.descriptor().to_owned();
        let path = role_desc.with_extension("").join("Ext/Rights.xml");
        let root_path = current.project().source().to_owned();
        let root = root_path.as_path();
        let mut inputs = Inputs::default();
        if extension {
            let prefix = current
                .extension_authoring_prefix_220(&mut inputs)?
                .ok_or_else(bad)?;
            if object_entry.kind != MetadataKind::Catalog
                || !own_name(&object_entry.name, &prefix)
                || !own_name(&role_entry.name, &prefix)
                || !current.extension_owns_role_target_220(object, &mut inputs)?
                || !current.extension_owns_role_target_220(role, &mut inputs)?
            {
                return Err(EditError::ReadOnly.into());
            }
        }
        let root_xml = inputs.required(root, &root_desc)?;
        let root_document = xml::document(std::str::from_utf8(&root_xml).map_err(|_| bad())?)?;
        let root_node = root_document.root_element();
        let version = root_node
            .attribute("version")
            .filter(|version| matches!(*version, "2.20" | "2.22"))
            .ok_or_else(bad)?;
        for (desc, tag, name) in [
            (&role_desc, "Role", &role_entry.name),
            (&object_desc, tag, &object_entry.name),
        ] {
            verify_registration(root_node, "Configuration", tag, name)?;
            let bytes = inputs.required(root, desc)?;
            let doc = xml::document(std::str::from_utf8(&bytes).map_err(|_| bad())?)?;
            if doc.root_element().attribute("version") != Some(version) {
                return Err(bad());
            }
            let node = sole_object(doc.root_element(), tag)?;
            if !exact_property(node, "Name", name)? {
                return Err(EditError::Conflict.into());
            }
            reject_adopted(node)?;
        }
        let delete_profile =
            !extension && version == "2.20" && verified_delete_profile(&current, root_node)?;
        let bytes = inputs
            .read_with_limit(root, &path, LIMIT)?
            .ok_or_else(bad)?;
        let writable = current.can_edit(role, &role_desc)?
            && current.can_edit(role, &path)?
            && !std::fs::metadata(root.join(&path))
                .map_err(EditError::Io)?
                .permissions()
                .readonly();
        let snapshot = inputs.snapshot(&("role-rights", object, role))?;
        Ok(Source {
            inputs,
            paths: vec![root_desc, object_desc, role_desc, path],
            bytes,
            snapshot,
            object_name: format!("{tag}.{}", object_entry.name),
            version: version.to_owned(),
            writable,
            explicit_only: extension,
            delete_profile,
        })
    }
}

fn verified_delete_profile(
    project: &ProjectSession,
    root: Node<'_, '_>,
) -> Result<bool, ObjectError> {
    Ok(project
        .project()
        .configuration()
        .build_settings()
        .platform_version()
        .is_some_and(|build| build.as_str() == "8.3.27.2342")
        && exact_property(
            sole_object(root, "Configuration")?,
            "CompatibilityMode",
            "Version8_3_27",
        )?)
}

fn own_name(name: &str, prefix: &str) -> bool {
    name.starts_with(prefix) && name != prefix
}
