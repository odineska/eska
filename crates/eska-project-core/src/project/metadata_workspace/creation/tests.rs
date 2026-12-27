use super::*;
use crate::{
    project::{metadata_model::ProjectScope, metadata_workspace::MetadataWorkspace},
    test_support::TestDir,
};
use std::{cell::Cell, fs};

// Each reconstruction opens a temporary session with its own source IO counters.
thread_local! {
    pub(super) static PLANS: Cell<usize> = const { Cell::new(0) };
    pub(super) static TARGET_READS: Cell<usize> = const { Cell::new(0) };
}

const ROOT: &str = "Configuration.xml";
const OWNER: &str = "Documents/Продажа.xml";
const TARGET: &str = "Catalogs/Контрагенты.xml";

fn fixture() -> (TestDir, MetadataWorkspace, CreateRequest) {
    let directory = TestDir::new();
    let source = directory.0.join("src");
    let fixtures =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/designer/configuration");
    for path in [ROOT, OWNER, TARGET] {
        let file = source.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::copy(fixtures.join(path), file).unwrap();
    }
    fs::write(
        directory.0.join("eska.toml"),
        "[project]\ntype='configuration'\n",
    )
    .unwrap();
    let workspace = MetadataWorkspace::open(&directory.0, &[], false).unwrap();
    let request = CreateRequest {
        owner: ObjectId::from_parts(None, "document", "Продажа"),
        snapshot: snapshot(&fs::read_to_string(source.join(OWNER)).unwrap()),
        kind: CreationKind::Attribute,
        name: "Плательщик".to_owned(),
        synonyms: Vec::new(),
        comment: String::new(),
        types: vec![CreateType::Reference {
            object: ObjectId::from_parts(None, "catalog", "Контрагенты"),
        }],
    };
    (directory, workspace, request)
}

#[test]
fn checked_apply_rebuilds_once_under_guard_before_leasing_sources() {
    let (directory, mut workspace, input) = fixture();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let reviewed = project.preview_create(&input).unwrap();
    assert_eq!(reviewed.prepared.reference_snapshots.len(), 2);
    PLANS.set(0);
    TARGET_READS.set(0);
    let mut calls = 0;
    let result = project
        .apply_create_checked(&reviewed.prepared, |fresh| {
            calls += 1;
            assert!(matches!(Guard::acquire(&directory.0), Err(EditError::Busy)));
            for path in [ROOT, OWNER, TARGET] {
                SourceLease::check(&directory.0, &directory.0.join("src").join(path)).unwrap();
            }
            assert_eq!(fresh.prepared, reviewed.prepared);
            assert_eq!(fresh.object_id, reviewed.object_id);
            assert_eq!(fresh.path, reviewed.path);
            assert_eq!(fresh.replacements(), reviewed.replacements());
            fresh.output() == reviewed.output()
        })
        .unwrap();
    assert_eq!((PLANS.get(), TARGET_READS.get(), calls), (1, 1, 1));
    assert_eq!(result.uuid, reviewed.prepared.identity.uuid);
    assert_eq!(
        fs::read_to_string(directory.0.join("src").join(OWNER)).unwrap(),
        reviewed.output()
    );
}

#[test]
fn invalid_names_precede_unknown_references_and_skip_direct_target_reads() {
    let (_directory, mut workspace, mut input) = fixture();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let column = ObjectId::from_parts(Some(&input.owner), "tabular-section", "Товары");
    for owner in [input.owner.clone(), column] {
        input.owner = owner;
        "9Bad".clone_into(&mut input.name);
        TARGET_READS.set(0);
        let mut unknown = input.clone();
        unknown.types = vec![CreateType::Reference {
            object: ObjectId::from_parts(None, "catalog", "Unknown"),
        }];
        for invalid in [&unknown, &input] {
            assert!(matches!(
                project.preview_create(invalid),
                Err(CreationError::Name(_))
            ));
        }
        "Valid".clone_into(&mut unknown.name);
        assert!(matches!(
            project.preview_create(&unknown),
            Err(CreationError::Invalid {
                field: "types",
                reason: "unknown_reference"
            })
        ));
        assert_eq!(TARGET_READS.get(), 0);
        "Valid".clone_into(&mut input.name);
        let plan = project.preview_create(&input).unwrap();
        assert_eq!(TARGET_READS.get(), 1);
        let ordinary = input.owner.parent().is_none();
        assert_eq!(
            plan.prepared.reference_snapshots.len(),
            1 + usize::from(ordinary)
        );
        assert_eq!(plan.output().contains("<Indexing>"), ordinary);
    }
}

#[test]
fn outside_indexing_profile_only_explicit_targets_are_read_and_leased() {
    let (directory, mut workspace, mut input) = fixture();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let source = directory.0.join("src");
    let _root = SourceLease::acquire(&directory.0, &[source.join(ROOT)]).unwrap();
    let target = SourceLease::acquire(&directory.0, &[source.join(TARGET)]).unwrap();
    let reference = input.types.pop().unwrap();
    input.types.push(CreateType::Boolean {});
    TARGET_READS.set(0);
    let primitive = project.preview_create(&input).unwrap();
    assert!(primitive.prepared.reference_snapshots.is_empty());
    let created = project.apply_create(&primitive.prepared).unwrap();
    assert_eq!(TARGET_READS.get(), 0);
    drop(target);

    input.snapshot = created.snapshot;
    "Смешанный".clone_into(&mut input.name);
    input.types.push(reference);
    let mixed = project.preview_create(&input).unwrap();
    assert_eq!(mixed.prepared.reference_snapshots.len(), 1);
    assert!(!mixed.output().contains("<Indexing>"));
    assert_eq!(TARGET_READS.get(), 1);
    project.apply_create(&mixed.prepared).unwrap();
    assert_eq!(TARGET_READS.get(), 2);
}
