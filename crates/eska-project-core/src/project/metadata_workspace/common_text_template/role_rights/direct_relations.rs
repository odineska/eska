use super::{
    ALLOWED, CONFIGURATION_RIGHTS, Choice, DELETE_RIGHTS, EXTERNAL_SOURCE_RIGHTS,
    INPUT_BY_STRING_RIGHTS, JOURNAL_RIGHTS, LIMIT, MD, MetadataKind, NS, Node, NodeId, ObjectError,
    ObjectId, POSTING_RIGHTS, PROCESS_RIGHTS, ProjectSession, ProjectType, STRICT_INSERT_RIGHTS,
    TASK_RIGHTS, TOTALS_CONTROL_RIGHTS, TargetScope, USE_RIGHTS, VERIFIED_REGISTER_RIGHTS,
    VISIBILITY_RIGHTS, bad, bool_value, children, declared_descriptor, exact_property, invalid,
    kind_tag, reject_adopted, scalar, sole_object, unique, xml,
};
use crate::project::metadata_objects::inventory::checked_ancestry;
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const MAX_CHOICES: usize = 4096;
const MAX_RIGHTS_BYTES: u64 = 64 * 1024 * 1024;
const MAX_DESCRIPTOR_BYTES: u64 = 64 * 1024;
const SOFT_DEADLINE: Duration = Duration::from_secs(2);

#[derive(Default, Serialize)]
pub struct DirectRelations {
    matches: Vec<Choice>,
    incomplete: Vec<IncompleteRelation>,
    complete: bool,
    truncated: bool,
}

#[derive(Serialize)]
struct IncompleteRelation {
    #[serde(flatten)]
    entry: Choice,
    reason: RelationIssue,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
enum RelationIssue {
    RegistryAmbiguous,
    DescriptorUnavailable,
    RightsUnavailable,
    RightsInvalid,
}

struct Registered {
    choice: Choice,
    kind: MetadataKind,
    qualified: String,
    ambiguous: bool,
}

type Registry = BTreeMap<ObjectId, Registered>;
type Candidates<'a> = BTreeMap<&'a str, MetadataKind>;

impl DirectRelations {
    fn mark(&mut self, entry: &Registered, reason: RelationIssue) {
        self.incomplete.push(IncompleteRelation {
            entry: entry.choice.clone(),
            reason,
        });
    }

    const fn finish(mut self, registry_complete: bool) -> Self {
        self.complete = registry_complete && !self.truncated && self.incomplete.is_empty();
        self
    }
}

impl Registered {
    fn new(kind: MetadataKind, name: &str, ambiguous: bool) -> Self {
        let kind_name = kind_tag(kind);
        Self {
            choice: Choice {
                id: ObjectId::from_parts(None, kind.as_str(), name),
                name: name.to_owned(),
                scope: (kind != MetadataKind::Role).then(|| TargetScope::from_kind(kind)),
                kind: kind_name,
            },
            qualified: kind_name.map_or_else(String::new, |tag| format!("{tag}.{name}")),
            kind,
            ambiguous,
        }
    }
}

struct ReadContext<'a> {
    project: &'a ProjectSession,
    root: &'a Path,
    version: &'a str,
    registry: &'a Registry,
}

impl ProjectSession {
    /// Find directly declared relations for exactly one role or object.
    /// No implicit rights, effective rights or write eligibility are computed.
    /// # Errors
    /// Invalid selection, unavailable configuration registry or unsupported project format.
    pub fn role_direct_relations(
        &self,
        object: Option<&ObjectId>,
        role: Option<&ObjectId>,
    ) -> Result<DirectRelations, ObjectError> {
        let anchor = object
            .xor(role)
            .ok_or_else(|| invalid("rights", "role_relations_require_one_anchor"))?;
        let by_role = role.is_some();
        if self.project().configuration().project_type() != ProjectType::Configuration {
            return Err(invalid("rights", "unsupported_role_relations_project"));
        }
        let root = self.project().source();
        let data = limited_bytes(root, self.source.descriptor(), LIMIT).map_err(|()| bad())?;
        let doc = xml::document(std::str::from_utf8(&data).map_err(|_| bad())?)?;
        let version = doc
            .root_element()
            .attribute("version")
            .filter(|value| matches!(*value, "2.20" | "2.22"))
            .ok_or_else(bad)?;
        let config = sole_object(doc.root_element(), "Configuration")?;
        reject_adopted(config)?;
        let NodeId::Object(root_id) = self.root() else {
            return Err(bad());
        };
        let root_name = &self.object(root_id)?.name;
        if !exact_property(config, "Name", root_name)? {
            return Err(bad());
        }
        let (registry, partial_registry) = registry(config, root_name)?;
        let item = registry
            .get(anchor)
            .filter(|entry| (entry.kind == MetadataKind::Role) == by_role)
            .ok_or_else(bad)?;
        let ctx = ReadContext {
            project: self,
            root,
            version,
            registry: &registry,
        };
        let mut out = DirectRelations::default();
        if item.ambiguous {
            out.mark(item, RelationIssue::RegistryAmbiguous);
        } else if by_role {
            ctx.for_role(item, &mut out);
        } else {
            ctx.for_object(item, &mut out);
        }
        Ok(out.finish(!partial_registry))
    }
}

fn registry(config: Node<'_, '_>, root_name: &str) -> Result<(Registry, bool), ObjectError> {
    let mut groups = config
        .children()
        .filter(|n| n.has_tag_name((MD, "ChildObjects")));
    let root_item = Registered::new(MetadataKind::Configuration, root_name, false);
    let mut result = BTreeMap::from([(root_item.choice.id.clone(), root_item)]);
    let Some(list) = groups.next() else {
        return Ok((result, false));
    };
    if groups.next().is_some() {
        return Err(bad());
    }
    let mut incomplete = false;
    for n in list.children().filter(Node::is_element) {
        let Ok(kind) = MetadataKind::from_xml_tag(n.tag_name().name()) else {
            continue;
        };
        if kind != MetadataKind::Role && kind_tag(kind).is_none() {
            continue;
        }
        let Some(name) = n.text().map(str::trim).filter(|name| !name.is_empty()) else {
            incomplete = true;
            continue;
        };
        let ambiguous = n.tag_name().namespace() != Some(MD)
            || n.attributes().len() != 0
            || n.children().filter(|c| !c.is_comment()).count() != 1
            || kind == MetadataKind::Configuration;
        let item = Registered::new(kind, name, ambiguous);
        result
            .entry(item.choice.id.clone())
            .and_modify(|previous| previous.ambiguous = true)
            .or_insert(item);
    }
    Ok((result, incomplete))
}

impl ReadContext<'_> {
    fn owned_descriptor(&self, item: &Registered) -> Result<PathBuf, RelationIssue> {
        let failed = RelationIssue::DescriptorUnavailable;
        let path = declared_descriptor(self.project, &item.choice.id).map_err(|_| failed)?;
        let limit = if item.kind == MetadataKind::Role {
            MAX_DESCRIPTOR_BYTES
        } else {
            LIMIT
        };
        let bytes = limited_bytes(self.root, &path, limit).map_err(|()| failed)?;
        let doc =
            xml::document(std::str::from_utf8(&bytes).map_err(|_| failed)?).map_err(|_| failed)?;
        if doc.root_element().attribute("version") != Some(self.version) {
            return Err(failed);
        }
        let node = sole_object(doc.root_element(), item.choice.kind.unwrap_or("Role"))
            .map_err(|_| failed)?;
        if !exact_property(node, "Name", &item.choice.name).unwrap_or(false)
            || reject_adopted(node).is_err()
        {
            return Err(failed);
        }
        Ok(path)
    }

    fn for_object(&self, item: &Registered, out: &mut DirectRelations) {
        if item.kind != MetadataKind::Configuration && self.owned_descriptor(item).is_err() {
            out.mark(item, RelationIssue::DescriptorUnavailable);
            return;
        }
        let target = BTreeMap::from([(item.qualified.as_str(), item.kind)]);
        let start = Instant::now();
        let mut remaining = MAX_RIGHTS_BYTES;
        for (index, role) in self
            .registry
            .values()
            .filter(|r| r.kind == MetadataKind::Role)
            .enumerate()
        {
            if index >= MAX_CHOICES || remaining == 0 || start.elapsed() >= SOFT_DEADLINE {
                out.truncated = true;
                break;
            }
            match self.role_matches(role, &target, &mut remaining) {
                Ok(found) if !found.is_empty() => out.matches.push(role.choice.clone()),
                Ok(_) => {}
                Err(issue) => out.mark(role, issue),
            }
        }
    }

    fn for_role(&self, item: &Registered, out: &mut DirectRelations) {
        let targets = self
            .registry
            .values()
            .filter(|r| r.kind != MetadataKind::Role)
            .map(|r| (r.qualified.as_str(), r.kind))
            .collect();
        let mut remaining = MAX_RIGHTS_BYTES;
        let found = match self.role_matches(item, &targets, &mut remaining) {
            Ok(found) => found,
            Err(issue) => {
                out.mark(item, issue);
                return;
            }
        };
        for (index, target) in self
            .registry
            .values()
            .filter(|t| found.contains(t.qualified.as_str()))
            .enumerate()
        {
            if index >= MAX_CHOICES {
                out.truncated = true;
                break;
            }
            if target.ambiguous {
                out.mark(target, RelationIssue::RegistryAmbiguous);
            } else {
                out.matches.push(target.choice.clone());
            }
        }
    }

    fn role_matches<'k>(
        &self,
        role: &Registered,
        targets: &Candidates<'k>,
        remaining: &mut u64,
    ) -> Result<BTreeSet<&'k str>, RelationIssue> {
        if role.ambiguous {
            return Err(RelationIssue::RegistryAmbiguous);
        }
        let path = self
            .owned_descriptor(role)?
            .with_extension("")
            .join("Ext/Rights.xml");
        let (file, len) = open_regular(self.root, &path, (*remaining).min(LIMIT))
            .map_err(|()| RelationIssue::RightsUnavailable)?;
        *remaining = remaining.saturating_sub(len);
        let bytes = read_regular(file, len).map_err(|()| RelationIssue::RightsUnavailable)?;
        parse_rights(&bytes, self.version, targets).map_err(|_| RelationIssue::RightsInvalid)
    }
}

fn limited_bytes(root: &Path, path: &Path, limit: u64) -> Result<Vec<u8>, ()> {
    let (file, len) = open_regular(root, path, limit)?;
    read_regular(file, len)
}

fn open_regular(root: &Path, path: &Path, limit: u64) -> Result<(File, u64), ()> {
    checked_ancestry(root, path).map_err(|_| ())?;
    let path = root.join(path);
    let meta = fs::symlink_metadata(&path).map_err(|_| ())?;
    if !meta.is_file() || meta.len() > limit {
        return Err(());
    }
    let file = File::open(path).map_err(|_| ())?;
    if !file.metadata().map_err(|_| ())?.is_file() {
        return Err(());
    }
    Ok((file, meta.len()))
}

fn read_regular(file: File, len: u64) -> Result<Vec<u8>, ()> {
    let size = usize::try_from(len + 1).map_err(|_| ())?;
    let mut bytes = Vec::with_capacity(size);
    file.take(len + 1).read_to_end(&mut bytes).map_err(|_| ())?;
    (bytes.len() as u64 == len).then_some(bytes).ok_or(())
}

fn parse_rights<'k>(
    bytes: &[u8],
    version: &str,
    targets: &Candidates<'k>,
) -> Result<BTreeSet<&'k str>, ObjectError> {
    let doc = xml::document(std::str::from_utf8(bytes).map_err(|_| bad())?)?;
    let root = doc.root_element();
    if !root.has_tag_name((NS, "Rights")) || root.attribute("version") != Some(version) {
        return Err(bad());
    }
    let mut seen = BTreeSet::new();
    let mut positive = BTreeSet::new();
    for entity in children(root, "object") {
        let name = scalar(unique(entity, "name")?.ok_or_else(bad)?)?;
        let Some((&name, &kind)) = targets.get_key_value(name) else {
            continue;
        };
        if !seen.insert(name) {
            return Err(bad());
        }
        let mut declared = BTreeSet::new();
        for entry in children(entity, "right") {
            let right = scalar(unique(entry, "name")?.ok_or_else(bad)?)?;
            if !known_right(kind, right) {
                continue;
            }
            if !declared.insert(right) {
                return Err(bad());
            }
            bool_value(scalar(unique(entry, "value")?.ok_or_else(bad)?)?)?;
            positive.insert(name);
        }
    }
    Ok(positive)
}

// A kind's known declarations are independent of whether the exact object profile is
// editable; no dependency edges/implicit grants are evaluated by this projection.
fn known_right(kind: MetadataKind, name: &str) -> bool {
    use MetadataKind as K;
    let tables: [&[_]; 4] = match kind {
        K::Configuration if name == "AllFunctionsMode" => return true,
        K::Configuration => [CONFIGURATION_RIGHTS, &[], &[], &[]],
        K::Catalog => [ALLOWED, DELETE_RIGHTS, INPUT_BY_STRING_RIGHTS, &[]],
        K::Document => [
            ALLOWED,
            DELETE_RIGHTS,
            POSTING_RIGHTS,
            INPUT_BY_STRING_RIGHTS,
        ],
        K::InformationRegister | K::AccumulationRegister | K::AccountingRegister => {
            [VERIFIED_REGISTER_RIGHTS, TOTALS_CONTROL_RIGHTS, &[], &[]]
        }
        K::CalculationRegister | K::Constant => [VERIFIED_REGISTER_RIGHTS, &[], &[], &[]],
        K::Report | K::DataProcessor => [USE_RIGHTS, &[], &[], &[]],
        K::ExternalDataSource => [EXTERNAL_SOURCE_RIGHTS, &[], &[], &[]],
        K::Subsystem | K::CommonForm | K::CommonCommand => [VISIBILITY_RIGHTS, &[], &[], &[]],
        K::DocumentJournal => [JOURNAL_RIGHTS, &[], &[], &[]],
        K::ChartOfAccounts
        | K::ChartOfCalculationTypes
        | K::ChartOfCharacteristicTypes
        | K::ExchangePlan => [STRICT_INSERT_RIGHTS, DELETE_RIGHTS, &[], &[]],
        K::BusinessProcess => [STRICT_INSERT_RIGHTS, DELETE_RIGHTS, PROCESS_RIGHTS, &[]],
        K::Task => [STRICT_INSERT_RIGHTS, DELETE_RIGHTS, TASK_RIGHTS, &[]],
        _ => return false,
    };
    tables
        .into_iter()
        .flatten()
        .any(|(right, _)| *right == name)
}
