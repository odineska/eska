//! Deletion retains a full dependency preview; force permits dangling references, never hidden rewrites.

use super::super::renaming::bsl::Environment;
use super::{ProjectSession, context::Context, empty_plan};
use crate::project::{
    ProjectType,
    metadata_edit::{
        EditError, EditPlan, Replacement,
        predefined::{NS, OwnerKind},
        snapshot,
    },
    metadata_model::{MetadataKind, ObjectId},
    metadata_objects::{
        ObjectError, ObjectPlan, ObjectReference, ObjectRequest, invalid,
        inventory::{Inputs, io, text},
        xml,
    },
    metadata_parser::{self, PropertiesMode},
    metadata_rename::{
        ReferenceRename,
        bsl::BslRename,
        inventory::{Inventory, MAX_XML_BYTES, file_hash, read_text},
    },
    metadata_write::{DirectoryChange, FileChange},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
    path::Path,
};

struct Incoming<'a> {
    ancestry: &'a [(String, String)],
    predefined: bool,
    parent_path: &'a Path,
    removal: Range<usize>,
    rename: ReferenceRename,
    code: BslRename,
    identifiers: BTreeSet<String>,
}

impl ProjectSession {
    pub(super) fn delete_object(
        &mut self,
        id: &ObjectId,
        request: &ObjectRequest,
        saved: Option<&BTreeMap<String, String>>,
        inputs: &mut Inputs,
    ) -> Result<ObjectPlan, ObjectError> {
        if saved.is_some_and(|saved| !saved.is_empty()) {
            return Err(invalid("identities", "unexpected_mapping"));
        }
        if is_predefined(id) {
            return self.delete_predefined(id, request, inputs);
        }
        let context = self.object_context(id, inputs)?;
        // Form palette references do not use the generic metadata reference codec.
        if id == self.source.root().id()
            || context.kind == MetadataKind::PaletteColor
            || id.as_str().starts_with("queue:")
        {
            return Err(ObjectError::Unsupported(context.kind));
        }
        let root = self.project().source().to_path_buf();
        let parent = context
            .parent
            .clone()
            .unwrap_or_else(|| self.source.root().id().clone());
        let owner = self.object_context(&parent, inputs)?;
        let artifacts = self.object_sources(id, &context, inputs)?;
        let paths: BTreeSet<_> = artifacts.files.into_iter().collect();
        let mut plan = empty_plan(request, None, BTreeMap::new());
        let mut identifiers =
            xml::owned_ids(&context.input, context.inline.then_some(&context.range))?;
        for path in &paths {
            let bytes = inputs.required(&root, path)?;
            if let Some(input) = super::copying::xml_payload(path, &bytes)? {
                identifiers.extend(xml::owned_ids(input, None)?);
            }
            plan.files.push(FileChange {
                path: path.clone(),
                before: Some(bytes),
                after: None,
            });
        }
        plan.directories = artifacts
            .directories
            .into_iter()
            .map(|path| DirectoryChange {
                path,
                before: true,
                after: false,
            })
            .collect();
        let removal = declaration_removal(&context, &owner, id)?;
        let after = xml::remove(&owner.input, removal.clone())?;
        plan.files.push(FileChange {
            path: owner.path.clone(),
            before: Some(owner.input.as_bytes().to_vec()),
            after: Some(after.into_bytes()),
        });
        let incoming = make_incoming(
            &context.ancestry,
            &owner.path,
            removal,
            identifiers,
            &xml::generated(&context.input)?,
            false,
        )?;
        self.scan_incoming(&incoming, &paths, inputs, &mut plan)?;
        Ok(plan)
    }

    fn delete_predefined(
        &mut self,
        id: &ObjectId,
        request: &ObjectRequest,
        inputs: &mut Inputs,
    ) -> Result<ObjectPlan, ObjectError> {
        if self.project().configuration().project_type() != ProjectType::Configuration {
            return Err(EditError::ReadOnly.into());
        }
        if matches!(request, ObjectRequest::Delete { force: true, .. }) {
            return Err(invalid("force", "predefined_force_not_allowed"));
        }
        let (kind, owner_id) = OwnerKind::from_id(id).ok_or(EditError::UnsupportedValue)?;
        let owner = self.object_context(&owner_id, inputs)?;
        let root = self.project().source();
        let config_path = self.source.descriptor();
        let config = inputs.required(root, config_path)?;
        let parsed = metadata_parser::parse(text(&config)?, None, PropertiesMode::Summary)
            .map_err(|_| EditError::InvalidXml)?;
        if parsed
            .references
            .iter()
            .filter(|entry| entry.id == owner_id)
            .count()
            != 1
        {
            return Err(EditError::Conflict.into());
        }
        let path = owner.path.with_extension("").join("Ext/Predefined.xml");
        let bytes = inputs.required(root, &path)?;
        let source = text(&bytes)?;
        let document = xml::document(source)?;
        kind.validate_payload_type(document.root_element())?;
        let parsed = metadata_parser::parse_predefined(source, &owner_id, PropertiesMode::Summary)
            .map_err(|_| EditError::InvalidXml)?;
        let mut ids = BTreeSet::new();
        let mut names = BTreeSet::new();
        for entry in &parsed.objects {
            let item = &entry.metadata;
            let uuid = item.uuid().to_ascii_lowercase();
            if !xml::valid_uuid(&uuid)
                || uuid == "00000000-0000-0000-0000-000000000000"
                || !ids.insert(uuid)
                || !names.insert(item.name().to_lowercase())
            {
                return Err(EditError::InvalidValue.into());
            }
        }
        let target = parsed
            .objects
            .iter()
            .find(|entry| entry.metadata.id() == id)
            .ok_or(EditError::Conflict)?;
        let item = document
            .descendants()
            .find(|node| node.has_tag_name((NS, "Item")) && node.range() == target.range)
            .ok_or(EditError::Conflict)?;
        if item
            .descendants()
            .skip(1)
            .any(|node| node.is_element() && node.tag_name().name() == "Item")
        {
            return Err(invalid("object", "predefined_has_children"));
        }
        let name = target.metadata.name();
        if name.eq_ignore_ascii_case("EmptyRef") {
            return Err(EditError::InvalidValue.into());
        }
        let mut ancestry = owner.ancestry;
        ancestry.push(("PredefinedItem".to_owned(), name.to_owned()));
        let removal = target.range.clone();
        let after = xml::remove(source, removal.clone())?;
        let remaining =
            metadata_parser::parse_predefined(&after, &owner_id, PropertiesMode::Summary)
                .map_err(|_| EditError::InvalidXml)?;
        if !remaining
            .objects
            .iter()
            .map(|entry| (entry.metadata.id(), entry.metadata.uuid()))
            .eq(parsed
                .objects
                .iter()
                .filter(|entry| entry.metadata.id() != id)
                .map(|entry| (entry.metadata.id(), entry.metadata.uuid())))
        {
            return Err(EditError::Conflict.into());
        }
        let identifiers = BTreeSet::from([target.metadata.uuid().to_ascii_lowercase()]);
        let mut plan = empty_plan(request, None, BTreeMap::new());
        plan.files.push(FileChange {
            path: path.clone(),
            before: Some(bytes),
            after: Some(after.into_bytes()),
        });
        let incoming = make_incoming(&ancestry, &path, removal, identifiers, &[], true)?;
        self.scan_incoming(&incoming, &BTreeSet::new(), inputs, &mut plan)?;
        Ok(plan)
    }

    fn scan_incoming(
        &self,
        incoming: &Incoming<'_>,
        deleted: &BTreeSet<std::path::PathBuf>,
        inputs: &mut Inputs,
        plan: &mut ObjectPlan,
    ) -> Result<(), ObjectError> {
        let root = self.project().source();
        let excluded = self.rename_exclusions();
        let inventory =
            Inventory::read(root, &excluded).map_err(|error| io(Path::new("."), error))?;
        inputs.observe_inventory(Path::new(""), &excluded, &inventory);
        let environment = Environment::read(
            root,
            self.source.descriptor(),
            self.project().configuration().project_type(),
            &inventory,
        )
        .map_err(super::copying::rename_error)?;
        for directory in &inventory.directories {
            inputs.directories.insert(directory.clone(), true);
        }
        for path in inventory.files {
            incoming.scan(
                root,
                &path,
                deleted.contains(&path),
                &environment,
                inputs,
                plan,
            )?;
        }
        environment
            .check_snapshots(&inputs.observed)
            .map_err(super::copying::rename_error)?;
        plan.references.sort_by(|left, right| {
            (&left.path, left.range.start, left.reason).cmp(&(
                &right.path,
                right.range.start,
                right.reason,
            ))
        });
        plan.references.dedup();
        Ok(())
    }
}

fn make_incoming<'a>(
    ancestry: &'a [(String, String)],
    parent_path: &'a Path,
    removal: Range<usize>,
    identifiers: BTreeSet<String>,
    generated: &[String],
    predefined: bool,
) -> Result<Incoming<'a>, ObjectError> {
    // An equal probe suppresses real replacements in the XML analyzer.
    let probe = if ancestry
        .last()
        .is_some_and(|(_, name)| name.eq_ignore_ascii_case("ESKADeletedObject"))
    {
        "ESKADeletedAlternate"
    } else {
        "ESKADeletedObject"
    };
    Ok(Incoming {
        ancestry,
        predefined,
        parent_path,
        removal,
        rename: ReferenceRename::new(ancestry, probe, generated).map_err(ObjectError::Name)?,
        code: BslRename::new(ancestry, probe),
        identifiers,
    })
}

fn is_predefined(id: &ObjectId) -> bool {
    id.as_str()
        .rsplit('/')
        .next()
        .is_some_and(|part| part.starts_with("predefined-item:"))
}

fn declaration_removal(
    context: &Context,
    owner: &Context,
    id: &ObjectId,
) -> Result<Range<usize>, ObjectError> {
    if context.inline {
        return Ok(context.range.clone());
    }
    let parsed = metadata_parser::parse(
        &owner.input,
        owner.descriptor_parent.clone(),
        PropertiesMode::Summary,
    )
    .map_err(|_| EditError::InvalidXml)?;
    Ok(parsed
        .references
        .into_iter()
        .find(|reference| reference.id == *id)
        .ok_or(EditError::Conflict)?
        .range)
}

impl Incoming<'_> {
    fn scan(
        &self,
        root: &Path,
        path: &Path,
        deleted: bool,
        environment: &Environment,
        inputs: &mut Inputs,
        plan: &mut ObjectPlan,
    ) -> Result<(), ObjectError> {
        let is_xml = path.extension().is_some_and(|extension| extension == "xml")
            || path.file_name().is_some_and(|name| name == "Package.bin");
        let is_bsl = path.extension().is_some_and(|extension| extension == "bsl");
        if !is_xml && !is_bsl {
            let hash = file_hash(&root.join(path)).map_err(|error| io(path, error))?;
            let snapshot = crate::project::metadata_edit::snapshot_digest(&hash);
            // Empty supplier settings are emitted in ordinary Designer dumps. Nothing else
            // under this name can be ignored based solely on its path.
            let empty_support = path == Path::new("Ext/ParentConfigurations.bin")
                && snapshot == crate::project::metadata_edit::snapshot_bytes(b"{6,0,0,0,0,0}");
            inputs.observed.insert(path.to_path_buf(), snapshot);
            if self.predefined
                && !empty_support
                && path.extension().is_some_and(|extension| extension == "bin")
            {
                plan.references.push(ObjectReference {
                    path: path.to_path_buf(),
                    range: 0..0,
                    reason: "opaque_binary",
                    confirmed: false,
                });
            }
            return Ok(());
        }
        let input = read_text(&root.join(path), MAX_XML_BYTES).map_err(|error| io(path, error))?;
        inputs.observed.insert(path.to_path_buf(), snapshot(&input));
        if deleted {
            return Ok(());
        }
        if !self.predefined && path == Path::new("ConfigDumpInfo.xml") {
            let edit = remove_dump_entries(&input, self.ancestry)?;
            if !edit.is_empty() {
                plan.files.push(FileChange {
                    path: path.to_path_buf(),
                    before: Some(input.into_bytes()),
                    after: Some(edit.output().as_bytes().to_vec()),
                });
            }
            return Ok(());
        }
        let analysis = if is_xml {
            self.rename.analyze_xml(&input, &[])?
        } else {
            self.code
                .analyze(&input, &environment.globals, environment.known_module(path))
        };
        plan.references.extend(
            analysis
                .replacements
                .into_iter()
                .filter(|item| !self.removed(path, &item.range))
                .map(|item| ObjectReference {
                    path: path.to_path_buf(),
                    range: item.range,
                    reason: "metadata_reference",
                    confirmed: true,
                }),
        );
        plan.references.extend(
            analysis
                .uncertain
                .into_iter()
                .filter(|item| !self.removed(path, &item.range))
                .map(|item| ObjectReference {
                    path: path.to_path_buf(),
                    range: item.range,
                    reason: item.reason,
                    confirmed: false,
                }),
        );
        if is_xml {
            plan.references.extend(self.uuid_references(path, &input)?);
        }
        Ok(())
    }

    fn removed(&self, path: &Path, range: &Range<usize>) -> bool {
        path == self.parent_path
            && range.start >= self.removal.start
            && range.end <= self.removal.end
    }

    fn uuid_references(
        &self,
        path: &Path,
        input: &str,
    ) -> Result<Vec<ObjectReference>, ObjectError> {
        let document = xml::document(input)?;
        let mut references = Vec::new();
        for node in document
            .descendants()
            .filter(roxmltree::Node::is_element)
            .filter(|node| !self.removed(path, &node.range()))
        {
            let ranges = node
                .attributes()
                .filter(|attribute| {
                    self.identifiers
                        .contains(&attribute.value().to_ascii_lowercase())
                })
                .map(|attribute| attribute.range_value())
                .chain(
                    node.children()
                        .filter(roxmltree::Node::is_text)
                        .filter(|text| {
                            text.text().is_some_and(|value| {
                                self.identifiers.contains(&value.to_ascii_lowercase())
                            })
                        })
                        .map(|text| text.range()),
                );
            references.extend(ranges.map(|range| ObjectReference {
                path: path.to_path_buf(),
                range,
                reason: "uuid_reference",
                confirmed: true,
            }));
        }
        Ok(references)
    }
}

fn remove_dump_entries(
    input: &str,
    ancestry: &[(String, String)],
) -> Result<EditPlan, ObjectError> {
    let document = xml::document(input)?;
    let name = ancestry
        .iter()
        .flat_map(|(kind, name)| [kind.as_str(), name.as_str()])
        .collect::<Vec<_>>()
        .join(".");
    let prefix = format!("{name}.");
    let matches = |node: roxmltree::Node<'_, '_>| {
        node.has_tag_name(("http://v8.1c.ru/8.3/xcf/dumpinfo", "Metadata"))
            && node
                .attribute("name")
                .is_some_and(|value| value == name || value.starts_with(&prefix))
    };
    let changes = document
        .descendants()
        .filter(roxmltree::Node::is_element)
        .filter(|node| matches(*node) && !node.ancestors().skip(1).any(matches))
        .map(|node| Replacement {
            range: node.range(),
            text: String::new(),
        })
        .collect();
    Ok(EditPlan::from_replacements(input, changes)?)
}
