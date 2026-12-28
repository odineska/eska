//! Opt-in explanations derived from the same parsed source and rules as edits.

use super::{
    Declaration, EditError, Guard, Inputs, MetadataKind, ObjectError, ObjectId, Pair, Parsed,
    ProjectSession, ProjectType, Review, RoleChange, RoleEdit, Source, TargetScope, WorkspaceError,
    bad, display, edit_guard, invalid, kind_tag, parse, rules, unmodeled_enabled, xml,
};
use crate::project::{
    designer_source::{open_role_root, select_scoped_project},
    metadata_objects::inventory::checked_ancestry,
    metadata_parser::{self, LoadError, PropertiesMode},
    metadata_workspace::MetadataWorkspace,
};
use roxmltree::Document;
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RoleRightsDiscovery {
    object_id: ObjectId,
    role_id: ObjectId,
    scope: TargetScope,
    snapshot: String,
    writable: bool,
    rights: Vec<DiscoveryRight>,
    discovery: Discovery,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DiscoveryRight {
    name: String,
    #[serde(flatten)]
    declaration: Declaration,
    restricted: bool,
    editable: bool,
    requires: Option<&'static [&'static str]>,
    enabled_dependents: Vec<&'static str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Discovery {
    version: u32,
    direct_only: bool,
    unmodeled_enabled: bool,
    request_schemas: Value,
}

/// Detailed dependency failures are confined to the opt-in discovery interface.
#[derive(Debug)]
pub enum RoleRightsDiscoveryError {
    Object(ObjectError),
    Dependencies(RoleRightDependencyDetails),
}

impl From<ObjectError> for RoleRightsDiscoveryError {
    fn from(error: ObjectError) -> Self {
        Self::Object(error)
    }
}

impl From<EditError> for RoleRightsDiscoveryError {
    fn from(error: EditError) -> Self {
        Self::Object(error.into())
    }
}

impl RoleRightsDiscoveryError {
    pub(super) fn into_object_error(self) -> ObjectError {
        match self {
            Self::Object(error) => error,
            Self::Dependencies(details) => {
                if details.legacy_short {
                    invalid("rights", "role_right_dependencies")
                } else {
                    ObjectError::RoleRightDependencies {
                        right: details.right,
                        missing: details.missing,
                    }
                }
            }
        }
    }
}

#[derive(Debug, Serialize)]
pub struct RoleRightDependencyDetails {
    field: &'static str,
    reason: &'static str,
    right: &'static str,
    missing: Vec<&'static str>,
    blockers: Vec<DependencyBlocker>,
    #[serde(skip)]
    legacy_short: bool,
}

#[derive(Debug, Serialize)]
struct DependencyBlocker {
    prerequisite: &'static str,
    state: BlockerState,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum BlockerState {
    Absent,
    Disabled,
    Restricted,
    Unavailable,
}

impl RoleRightDependencyDetails {
    pub(super) fn has_disabled(&self) -> bool {
        self.blockers
            .iter()
            .any(|blocker| blocker.state != BlockerState::Restricted)
    }

    pub(super) const fn is_empty(&self) -> bool {
        self.blockers.is_empty()
    }

    pub(super) const fn failure(mut self, legacy_short: bool) -> RoleRightsDiscoveryError {
        self.legacy_short = legacy_short;
        RoleRightsDiscoveryError::Dependencies(self)
    }
}

pub(super) fn effective_enabled(
    parsed: &Parsed<'_, '_>,
    overrides: &BTreeMap<&str, bool>,
    name: &str,
) -> bool {
    overrides
        .get(name)
        .copied()
        .or_else(|| parsed.facts.get(name).map(|fact| fact.enabled))
        .unwrap_or(false)
}

pub(super) fn dependency_details(
    parsed: &Parsed<'_, '_>,
    overrides: &BTreeMap<&str, bool>,
    right: &'static str,
    dependencies: &'static [&'static str],
    granting: bool,
) -> RoleRightDependencyDetails {
    let blockers = dependencies
        .iter()
        .copied()
        .filter_map(|prerequisite| {
            let fact = parsed.facts.get(prerequisite);
            let enabled = effective_enabled(parsed, overrides, prerequisite);
            let state = if !enabled {
                // A request to disable an absent row never creates an explicit denial.
                if fact.is_none() {
                    BlockerState::Absent
                } else if overrides.get(prerequisite) == Some(&false)
                    || fact.is_some_and(|fact| !fact.enabled)
                {
                    BlockerState::Disabled
                } else {
                    BlockerState::Unavailable
                }
            } else if granting && fact.is_some_and(|fact| fact.restricted) {
                BlockerState::Restricted
            } else {
                return None;
            };
            Some(DependencyBlocker {
                prerequisite,
                state,
            })
        })
        .collect::<Vec<_>>();
    RoleRightDependencyDetails {
        field: "rights",
        reason: "role_right_dependencies",
        right,
        missing: blockers
            .iter()
            .map(|blocker| blocker.prerequisite)
            .collect(),
        blockers,
        legacy_short: false,
    }
}

/// Build request schemas bound to one exact pair and source snapshot.
/// An empty editable set makes both operations impossible.
#[must_use]
pub fn role_rights_request_schemas(
    object_id: &str,
    role_id: &str,
    snapshot: &str,
    editable_names: &[&str],
) -> Value {
    if editable_names.is_empty() {
        return json!({"preview": {"not": {}}, "apply": {"not": {}}});
    }
    let unique_names = editable_names
        .iter()
        .map(|name| {
            json!({
                "contains": {"properties": {"name": {"const": name}}},
                "minContains": 0,
                "maxContains": 1
            })
        })
        .collect::<Vec<_>>();
    let preview = json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "type": "object",
        "properties": {
            "schemaVersion": {"const": 1},
            "objectId": {"const": object_id},
            "roleId": {"const": role_id},
            "snapshot": {"const": snapshot},
            "changes": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "name": {"enum": editable_names},
                        "enabled": {"type": "boolean"}
                    },
                    "required": ["name", "enabled"],
                    "additionalProperties": false
                },
                "minItems": 1,
                "maxItems": editable_names.len(),
                "uniqueItems": true,
                "allOf": unique_names
            }
        },
        "required": ["schemaVersion", "objectId", "roleId", "snapshot", "changes"],
        "additionalProperties": false
    });
    let mut apply = preview.clone();
    apply["properties"]["outputSnapshot"] = json!({"type": "string", "minLength": 1});
    apply["required"] = json!([
        "schemaVersion",
        "objectId",
        "roleId",
        "snapshot",
        "changes",
        "outputSnapshot"
    ]);
    Value::Object(serde_json::Map::from_iter([
        ("preview".to_owned(), preview),
        ("apply".to_owned(), apply),
    ]))
}

impl MetadataWorkspace {
    /// Discover direct rights for one exact pair without opening other projects or branches.
    /// Returns None if selection does not identify a single project.
    ///
    /// # Errors
    /// Rejects unsupported or undeclared targets and invalid source files.
    pub fn role_rights_discovery(
        start: &Path,
        names: &[String],
        object: &ObjectId,
        role: &ObjectId,
    ) -> Result<Option<RoleRightsDiscovery>, ObjectError> {
        let Some(scoped) = open_pair(start, names, (object, role), false)? else {
            return Ok(None);
        };
        RoleRightsDiscovery::from_source(scoped.source, (object, role)).map(Some)
    }

    /// Preview direct changes, or apply them under the write guard when a proof is supplied.
    /// Returns None if selection does not identify a single project.
    ///
    /// # Errors
    /// Rejects unsupported changes, stale evidence, protected sources and no-op writes.
    pub fn edit_role_rights_discovery(
        start: &Path,
        names: &[String],
        pair: (&ObjectId, &ObjectId),
        snapshot: &str,
        requested: &[RoleChange],
        output: Option<&str>,
    ) -> Result<Option<RoleEdit>, RoleRightsDiscoveryError> {
        let Some(mut scoped) = open_pair(start, names, pair, output.is_some())? else {
            return Ok(None);
        };
        let review = Review {
            snapshot,
            requested,
            output,
            reject_noop: true,
        };
        scoped
            .session
            .finish_role_edit(pair, scoped.source, review, scoped.guard.as_ref())
            .map(Some)
    }
}

pub(super) type Documents<'a> = BTreeMap<PathBuf, Document<'a>>;

struct ScopedPair {
    session: ProjectSession,
    source: Source,
    guard: Option<Guard>,
}

fn open_pair(
    start: &Path,
    names: &[String],
    pair @ (object, role): Pair<'_>,
    apply: bool,
) -> Result<Option<ScopedPair>, ObjectError> {
    if object.parent().is_some() || role.parent().is_some() {
        return Err(bad());
    }
    let Some((project, scope)) =
        select_scoped_project(start, names).map_err(WorkspaceError::Source)?
    else {
        return Ok(None);
    };
    if !matches!(
        project.configuration().project_type(),
        ProjectType::Configuration | ProjectType::Extension
    ) {
        return Err(bad());
    }
    let guard = edit_guard(&project, apply)?;
    let mut input = String::new();
    checked_ancestry(project.source(), Path::new("Configuration.xml"))?;
    let (mut designer, document) =
        open_role_root(project, scope, apply, &mut input).map_err(WorkspaceError::Source)?;
    let mut parsed = metadata_parser::parse_descriptor(&document, None, PropertiesMode::All)
        .map_err(|source| {
            WorkspaceError::Source(crate::project::designer_source::SourceError::Parse {
                path: designer.descriptor().to_owned(),
                source,
            })
        })?;
    // The root declares both selectors. Do not project other choices, probe their
    // modules or open a client-supplied descriptor before checking its declaration.
    parsed
        .objects
        .retain(|entry| entry.metadata.id() == designer.root().id());
    parsed
        .references
        .retain(|r| &r.id == object || &r.id == role);
    let root = designer.project().source();
    let root_path = designer.descriptor().to_owned();
    let mut paths = Vec::new();
    for id in [object, role] {
        if id == designer.root().id() && id == object {
            continue;
        }
        let mut matches = parsed.references.iter().filter(|entry| &entry.id == id);
        let entry = matches.next().ok_or_else(bad)?;
        if matches.next().is_some()
            || (id == role && entry.kind != MetadataKind::Role)
            || (id == object && kind_tag(entry.kind).is_none())
        {
            return Err(bad());
        }
        let location = designer
            .object_descriptor(id)
            .map_err(WorkspaceError::Source)?
            .ok_or_else(bad)?;
        checked_ancestry(root, &location.path)?;
        paths.push((id, location.path));
    }
    // Only open children after both declarations and their paths are valid.
    let mut captured = BTreeMap::from([(root_path.clone(), document.input_text().to_owned())]);
    let mut selected = Vec::new();
    for (id, path) in paths {
        let text = designer
            .read_exact_xml(&path)
            .map_err(WorkspaceError::Source)?
            .ok_or_else(bad)?;
        captured.insert(path.clone(), text.clone());
        selected.push((id, path, text));
    }
    let mut inputs = Inputs::default();
    for (path, text) in &captured {
        inputs
            .files
            .insert(path.clone(), Some(text.as_bytes().to_vec()));
    }
    let captured_bytes = captured.values().map(String::len).sum();
    designer.set_scoped_xml(Some(captured));
    let mut session =
        ProjectSession::open_role_pair(designer, parsed, document.input_text(), captured_bytes)?;
    let mut documents = BTreeMap::from([(root_path, document)]);
    admit_targets(&mut session, &selected, &mut documents)?;
    session.share_form_descriptors();
    let source =
        ProjectSession::role_source_in(&mut session, pair, false, Some((inputs, &documents)))?;
    // Publication independently verifies the live inputs under the existing lease.
    session.source.set_scoped_xml(None);
    Ok(Some(ScopedPair {
        session,
        source,
        guard,
    }))
}

fn admit_targets<'a>(
    session: &mut ProjectSession,
    selected: &'a [(&ObjectId, PathBuf, String)],
    documents: &mut Documents<'a>,
) -> Result<(), ObjectError> {
    for (id, path, text) in selected {
        let invalid_xml = |source| {
            WorkspaceError::Load(LoadError::Parse {
                path: path.clone(),
                source,
            })
        };
        let doc = metadata_parser::parse_xml(text, metadata_parser::MAX_DESCRIPTOR_NODES)
            .map_err(invalid_xml)?;
        let summary = metadata_parser::parse_descriptor(&doc, id.parent(), PropertiesMode::Summary)
            .map_err(invalid_xml)?;
        session.admit_opened_descriptor(
            id,
            path.clone(),
            summary,
            text,
            PropertiesMode::Summary,
        )?;
        documents.insert(path.clone(), doc);
    }
    Ok(())
}

impl RoleRightsDiscovery {
    fn from_source(source: Source, (object, role): Pair<'_>) -> Result<Self, ObjectError> {
        let text = std::str::from_utf8(&source.bytes).map_err(|_| bad())?;
        let document = xml::document(text)?;
        let parsed = parse(document.root_element(), &source)?;
        let rights = discovery_rights(&parsed, (object, role));
        let writable = source.writable && rules(&parsed).next().is_some();
        let editable_names = rights
            .iter()
            .filter(|row| writable && row.editable)
            .map(|row| row.name.as_str())
            .collect::<Vec<_>>();
        let request_schemas = role_rights_request_schemas(
            object.as_str(),
            role.as_str(),
            &source.snapshot,
            &editable_names,
        );
        let unmodeled_enabled = unmodeled_enabled(&parsed);
        Ok(Self {
            object_id: object.clone(),
            role_id: role.clone(),
            scope: if source.scope.is_configuration() {
                TargetScope::Configuration
            } else {
                TargetScope::Object
            },
            snapshot: source.snapshot,
            writable,
            rights,
            discovery: Discovery {
                version: 1,
                direct_only: true,
                unmodeled_enabled,
                request_schemas,
            },
        })
    }
}

fn discovery_rights(parsed: &Parsed<'_, '_>, pair: Pair<'_>) -> Vec<DiscoveryRight> {
    display(parsed, pair)
        .into_iter()
        .map(|row| {
            let requires = rules(parsed)
                .find(|(known, _)| *known == row.name)
                .map(|(_, dependencies)| dependencies);
            let mut enabled_dependents = rules(parsed)
                .filter(|(name, dependencies)| {
                    dependencies.contains(&row.name.as_str())
                        && parsed.facts.get(name).is_some_and(|fact| fact.enabled)
                })
                .map(|(name, _)| name)
                .collect::<Vec<_>>();
            enabled_dependents.sort_unstable();
            DiscoveryRight {
                name: row.name,
                declaration: row.declaration,
                restricted: row.restricted,
                editable: row.editable,
                requires,
                enabled_dependents,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::{Scope, SourceDiagnostics, update, validate_dependencies};
    use super::*;
    use crate::test_support::TestDir;
    use std::fs;

    const RIGHTS: &str = "<Rights xmlns='http://v8.1c.ru/8.2/roles' version='2.20'><setForNewObjects>false</setForNewObjects><object><name>Catalog.Items</name><right><name>Read</name><value>true</value></right><right><name>View</name><value>true</value></right><right><name>Update</name><value>true</value></right><right><name>Edit</name><value>true</value></right><right><name>Delete</name><value>false</value></right></object></Rights>";

    fn source(scope: Scope) -> Source {
        Source {
            inputs: Inputs::default(),
            paths: Vec::new(),
            bytes: Vec::new(),
            snapshot: "reviewed".to_owned(),
            object_name: "Catalog.Items".to_owned(),
            version: "2.20".to_owned(),
            diagnostics: SourceDiagnostics::Discovery,
            writable: true,
            explicit_only: false,
            restrictions_profile: None,
            scope,
        }
    }

    fn pair() -> (ObjectId, ObjectId) {
        (
            ObjectId::from_parts(None, "catalog", "Items"),
            ObjectId::from_parts(None, "role", "Operator"),
        )
    }

    fn details(error: RoleRightsDiscoveryError) -> Value {
        match error {
            RoleRightsDiscoveryError::Dependencies(details) => {
                serde_json::to_value(details).unwrap()
            }
            RoleRightsDiscoveryError::Object(error) => panic!("unexpected error: {error:?}"),
        }
    }

    fn pair_fixture() -> TestDir {
        let files: Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/role-rights-discovery/synthetic.json"
        )))
        .unwrap();
        let dir = TestDir::new();
        for (path, content) in files.as_object().unwrap() {
            let path = dir.0.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content.as_str().unwrap()).unwrap();
        }
        dir
    }

    #[test]
    fn missing_rights_requires_a_declared_pair_with_matching_descriptors() {
        let dir = pair_fixture();
        let (object, role) = pair();
        let read = || MetadataWorkspace::role_rights_discovery(&dir.0, &[], &object, &role);
        assert!(matches!(read(), Ok(Some(_))));
        let rights = dir.0.join("src/Roles/Operator/Ext/Rights.xml");
        fs::remove_file(&rights).unwrap();
        assert!(matches!(
            read(),
            Err(ObjectError::Invalid {
                field: "rights",
                reason: "role_rights_source_missing"
            })
        ));
        for path in ["src/Roles/Operator.xml", "src/Catalogs/Items.xml"] {
            let path = dir.0.join(path);
            let original = fs::read_to_string(&path).unwrap();
            fs::write(&path, original.replace("2.20", "2.22")).unwrap();
            assert!(matches!(
                read(),
                Err(ObjectError::Invalid {
                    field: "rights",
                    reason: "role_rights_descriptor_version_mismatch"
                })
            ));
            fs::remove_file(&path).unwrap();
            assert!(matches!(
                read(),
                Err(ObjectError::Invalid {
                    field: "rights",
                    reason: "unsupported_role_rights"
                })
            ));
            fs::write(&path, original).unwrap();
        }
        let root = dir.0.join("src/Configuration.xml");
        let xml = fs::read_to_string(&root).unwrap();
        fs::write(&root, xml.replace("2.20", "2.21")).unwrap();
        assert!(matches!(
            read(),
            Err(ObjectError::Invalid {
                field: "rights",
                reason: "unsupported_role_rights"
            })
        ));
        assert!(!rights.exists());
    }

    #[test]
    fn invalid_rights_are_neither_missing_nor_evidence_of_a_version_mismatch() {
        let dir = pair_fixture();
        let (object, role) = pair();
        let read = || MetadataWorkspace::role_rights_discovery(&dir.0, &[], &object, &role);
        let rights = dir.0.join("src/Roles/Operator/Ext/Rights.xml");
        for input in [
            RIGHTS.replace("version='2.20'", "").into_bytes(),
            RIGHTS.replace("2.20", "broken").into_bytes(),
            RIGHTS
                .replace("http://v8.1c.ru/8.2/roles", "urn:other")
                .into_bytes(),
            vec![0xff, 0xfe],
        ] {
            fs::write(&rights, &input).unwrap();
            assert!(matches!(
                read(),
                Err(ObjectError::Invalid {
                    field: "rights",
                    reason: "unsupported_role_rights"
                })
            ));
            assert_eq!(fs::read(&rights).unwrap(), input);
        }
        fs::write(&rights, "<Rights>").unwrap();
        assert!(matches!(
            read(),
            Err(ObjectError::Edit(EditError::InvalidXml))
        ));
        fs::remove_file(&rights).unwrap();
        fs::create_dir(&rights).unwrap();
        assert!(matches!(
            read(),
            Err(ObjectError::Edit(EditError::UnsafePath) | ObjectError::Io { .. })
        ));
        assert!(rights.is_dir());
    }

    #[test]
    fn scoped_operation_reads_each_selected_descriptor_once_and_skips_other_branches() {
        let dir = pair_fixture();
        let root = dir.0.join("src/Configuration.xml");
        let xml = fs::read_to_string(&root).unwrap().replace(
            "</ChildObjects>",
            "<Role>Unrelated</Role><Catalog>Other</Catalog></ChildObjects>",
        );
        fs::write(root, xml).unwrap();
        for other in [
            "Roles/Unrelated.xml",
            "Catalogs/Other.xml",
            "Documents/Order.xml",
        ] {
            fs::write(dir.0.join("src").join(other), [0xff, 0xfe]).unwrap();
        }
        let (object, role) = pair();
        let configuration = ObjectId::from_parts(None, "configuration", "Sample");
        for (target, descriptor_reads) in [(&object, 3), (&configuration, 2)] {
            let scoped = open_pair(&dir.0, &[], (target, &role), false)
                .unwrap()
                .unwrap();
            let stats = scoped.session.source_io_stats();
            assert_eq!(stats.xml_reads, descriptor_reads);
            assert_eq!(stats.root_parses, 1);
            assert_eq!(scoped.session.cache_stats().parses, descriptor_reads);
            assert_eq!(stats.directory_reads, 0);
            assert!(scoped.session.nodes.is_empty());
            let inputs = &scoped.source.inputs.files;
            // Rights.xml is a payload captured by Inputs, outside the descriptor counter.
            assert_eq!(inputs.len() as u64, descriptor_reads + 1);
            assert!(inputs.contains_key(Path::new("Roles/Operator/Ext/Rights.xml")));
            assert!(scoped.source.writable);
            for id in scoped.session.objects.keys() {
                assert!(id == &configuration || id == target || id == &role, "{id}");
            }
        }
    }

    #[test]
    fn undeclared_role_is_rejected_before_opening_the_selected_object() {
        let files: Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/role-rights-discovery/synthetic.json"
        )))
        .unwrap();
        let dir = TestDir::new();
        fs::create_dir_all(dir.0.join("src/Catalogs")).unwrap();
        for path in ["eska.toml", "src/Configuration.xml"] {
            fs::write(dir.0.join(path), files[path].as_str().unwrap()).unwrap();
        }
        // Reading the descriptor would fail UTF-8 decoding before the pair check.
        fs::write(dir.0.join("src/Catalogs/Items.xml"), [0xff, 0xfe]).unwrap();
        let (object, _) = pair();
        let missing = ObjectId::from_parts(None, "role", "Missing");
        assert!(matches!(
            open_pair(&dir.0, &[], (&object, &missing), false),
            Err(ObjectError::Invalid {
                field: "rights",
                reason: "unsupported_role_rights"
            })
        ));
    }

    #[test]
    fn discovery_explains_old_short_failure_without_changing_legacy_error() {
        let document = xml::document(RIGHTS).unwrap();
        let source = source(Scope::Deletion);
        let parsed = parse(document.root_element(), &source).unwrap();
        let overrides = BTreeMap::from([("Update", false)]);
        let failure = details(validate_dependencies(&parsed, &overrides).unwrap_err());
        assert_eq!(
            failure,
            json!({
                "field": "rights", "reason": "role_right_dependencies", "right": "Edit",
                "missing": ["Update"],
                "blockers": [{"prerequisite": "Update", "state": "disabled"}]
            })
        );
        assert!(matches!(
            validate_dependencies(&parsed, &overrides)
                .map_err(RoleRightsDiscoveryError::into_object_error),
            Err(ObjectError::Invalid {
                field: "rights",
                reason: "role_right_dependencies"
            })
        ));
        let both = [("Update", false), ("Edit", false)].into_iter().collect();
        assert!(validate_dependencies(&parsed, &both).is_ok());
    }

    #[test]
    fn restricted_and_absent_prerequisites_remain_distinct() {
        let source = source(Scope::Deletion);
        let text = RIGHTS
            .replace(
                "<value>true</value>",
                "<value>true</value><restrictionByCondition/>",
            )
            .replace(
                "<name>View</name><value>true</value>",
                "<name>View</name><value>false</value>",
            )
            .replace(
                "<name>Edit</name><value>true</value>",
                "<name>Edit</name><value>false</value>",
            );
        let document = xml::document(&text).unwrap();
        let parsed = parse(document.root_element(), &source).unwrap();
        let overrides = BTreeMap::from([("View", true)]);
        let failure = details(validate_dependencies(&parsed, &overrides).unwrap_err());
        assert_eq!(failure["right"], "View");
        assert_eq!(
            failure["blockers"],
            json!([{"prerequisite": "Read", "state": "restricted"}])
        );
        let text = RIGHTS.replace("<right><name>Read</name><value>true</value></right>", "");
        let document = xml::document(&text).unwrap();
        let parsed = parse(document.root_element(), &source).unwrap();
        let failure = details(validate_dependencies(&parsed, &BTreeMap::new()).unwrap_err());
        assert_eq!(failure["right"], "View");
        assert_eq!(
            failure["blockers"],
            json!([{"prerequisite": "Read", "state": "absent"}])
        );
    }

    #[test]
    fn rows_explain_direct_rules_and_keep_unknowns_unknown() {
        let text = RIGHTS.replace(
            "</object>",
            "<right><name>VendorRight</name><value>true</value></right></object>",
        );
        let document = xml::document(&text).unwrap();
        let source = source(Scope::Deletion);
        let parsed = parse(document.root_element(), &source).unwrap();
        let (object, role) = pair();
        let rows = serde_json::to_value(discovery_rights(&parsed, (&object, &role))).unwrap();
        let rows = rows.as_array().unwrap();
        let row = |name: &str| rows.iter().find(|row| row["name"] == name).unwrap();
        assert_eq!(row("Update")["requires"], json!(["Read"]));
        assert_eq!(row("Update")["enabledDependents"], json!(["Edit"]));
        assert_eq!(row("Read")["requires"], json!([]));
        assert_eq!(
            row("Read")["enabledDependents"],
            json!(["Edit", "Update", "View"])
        );
        assert_eq!(row("VendorRight")["requires"], Value::Null);
        assert_eq!(row("VendorRight")["editable"], false);
        assert!(row("Update").get("objectId").is_none());
        let overrides = [("Update", false), ("Edit", false)].into_iter().collect();
        assert!(matches!(
            validate_dependencies(&parsed, &overrides),
            Err(RoleRightsDiscoveryError::Object(ObjectError::Invalid {
                reason: "role_right_dependencies_unknown",
                ..
            }))
        ));
    }

    #[test]
    fn schemas_bind_the_pair_and_snapshot_and_separate_preview_from_apply() {
        let schemas = role_rights_request_schemas(
            "catalog:Items",
            "role:Operator",
            "exact",
            &["Edit", "Update"],
        );
        for name in ["preview", "apply"] {
            let schema = &schemas[name];
            assert_eq!(
                schema["$schema"],
                "https://json-schema.org/draft/2020-12/schema"
            );
            assert_eq!(schema["properties"]["objectId"]["const"], "catalog:Items");
            assert_eq!(schema["properties"]["roleId"]["const"], "role:Operator");
            assert_eq!(schema["properties"]["snapshot"]["const"], "exact");
            assert_eq!(schema["properties"]["changes"]["maxItems"], 2);
            assert_eq!(
                schema["properties"]["changes"]["allOf"],
                json!([
                    {
                        "contains": {"properties": {"name": {"const": "Edit"}}},
                        "minContains": 0,
                        "maxContains": 1
                    },
                    {
                        "contains": {"properties": {"name": {"const": "Update"}}},
                        "minContains": 0,
                        "maxContains": 1
                    }
                ])
            );
            assert_eq!(schema["additionalProperties"], false);
            assert_eq!(
                schema["properties"]["changes"]["items"]["additionalProperties"],
                false
            );
            assert_eq!(
                schema["properties"]["changes"]["items"]["properties"]["name"]["enum"],
                json!(["Edit", "Update"])
            );
        }
        assert!(
            schemas["preview"]["properties"]
                .get("outputSnapshot")
                .is_none()
        );
        assert_eq!(
            schemas["apply"]["properties"]["outputSnapshot"]["minLength"],
            1
        );
        assert!(
            schemas["apply"]["required"]
                .as_array()
                .unwrap()
                .contains(&json!("outputSnapshot"))
        );
        assert_eq!(
            role_rights_request_schemas("x", "y", "z", &[]),
            json!({
                "preview": {"not": {}}, "apply": {"not": {}}
            })
        );
    }

    #[test]
    fn shared_update_keeps_exact_deltas_and_rejects_duplicate_names() {
        let document = xml::document(RIGHTS).unwrap();
        let source = source(Scope::Deletion);
        let root = document.root_element();
        let parsed = parse(root, &source).unwrap();
        for changes in [
            json!([{"name": "Update", "enabled": false}, {"name": "Edit", "enabled": false}]),
            json!([{"name": "Edit", "enabled": false}, {"name": "Update", "enabled": false}]),
        ] {
            let changes: Vec<RoleChange> = serde_json::from_value(changes).unwrap();
            let (next, delta) = update(RIGHTS, root, &parsed, &source, &changes).unwrap();
            assert_eq!(
                next,
                RIGHTS
                    .replace(
                        "<name>Edit</name><value>true</value>",
                        "<name>Edit</name><value>false</value>"
                    )
                    .replace(
                        "<name>Update</name><value>true</value>",
                        "<name>Update</name><value>false</value>"
                    )
            );
            assert_eq!(
                serde_json::to_value(delta).unwrap(),
                json!([
                    {"name": "Edit", "before": true, "after": false},
                    {"name": "Update", "before": true, "after": false}
                ])
            );
        }
        let changes: Vec<RoleChange> = serde_json::from_value(json!([
            {"name": "Insert", "enabled": false}
        ]))
        .unwrap();
        let (next, delta) = update(RIGHTS, root, &parsed, &source, &changes).unwrap();
        assert_eq!(next, RIGHTS);
        assert!(delta.is_empty());
        let changes: Vec<RoleChange> = serde_json::from_value(json!([
            {"name": "Edit", "enabled": true}, {"name": "Edit", "enabled": false}
        ]))
        .unwrap();
        assert!(update(RIGHTS, root, &parsed, &source, &changes).is_err());
    }
}

#[cfg(test)]
mod multi_blocker_tests {
    use super::super::{Fact, Node, Scope, validate_dependencies};
    use super::*;

    #[test]
    fn one_failure_preserves_rule_order_for_mixed_blocker_states() {
        let text = "<Rights xmlns='http://v8.1c.ru/8.2/roles'><value>true</value><value>false</value></Rights>";
        let document = xml::document(text).unwrap();
        let mut values = document.root_element().children().filter(Node::is_element);
        let read = values.next().unwrap();
        let update = values.next().unwrap();
        let parsed = Parsed {
            object: None,
            explicit_defaults: true,
            scope: Scope::VerifiedExchangePlan { interactive: true },
            facts: [
                (
                    "Read",
                    Fact {
                        value: read,
                        enabled: true,
                        restricted: true,
                    },
                ),
                (
                    "Update",
                    Fact {
                        value: update,
                        enabled: false,
                        restricted: false,
                    },
                ),
            ]
            .into_iter()
            .collect(),
        };
        let overrides = BTreeMap::from([("InteractiveInsert", true)]);
        let error = validate_dependencies(&parsed, &overrides).unwrap_err();
        let RoleRightsDiscoveryError::Dependencies(details) = error else {
            panic!("expected detailed dependency failure");
        };
        assert_eq!(
            serde_json::to_value(details).unwrap(),
            json!({
                "field": "rights",
                "reason": "role_right_dependencies",
                "right": "InteractiveInsert",
                "missing": ["Read", "Insert", "Update", "View", "Edit"],
                "blockers": [
                    {"prerequisite": "Read", "state": "restricted"},
                    {"prerequisite": "Insert", "state": "absent"},
                    {"prerequisite": "Update", "state": "disabled"},
                    {"prerequisite": "View", "state": "absent"},
                    {"prerequisite": "Edit", "state": "absent"}
                ]
            })
        );
    }
}
