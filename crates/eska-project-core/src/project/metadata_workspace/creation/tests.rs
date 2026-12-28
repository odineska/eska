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
fn qualified_attribute_review_uses_one_locked_plan_and_no_reference_reads() {
    let (directory, mut workspace, mut input) = fixture();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    input.owner = ObjectId::from_parts(Some(&input.owner), "tabular-section", "Товары");
    input.types = vec![CreateType::Number {
        digits: 15,
        fraction_digits: 2,
        non_negative: false,
    }];
    let reviewed = project.preview_create(&input).unwrap();
    assert!(reviewed.is_qualified_attribute());
    assert!(reviewed.prepared.project_snapshot.is_none());
    assert!(reviewed.prepared.reference_snapshots.is_empty());
    let owner = directory.0.join("src").join(OWNER);
    let before = fs::read_to_string(&owner).unwrap();
    {
        let _lease = SourceLease::acquire(&directory.0, std::slice::from_ref(&owner)).unwrap();
        let (schema, _, allowed) = project
            .creation_schema_with_profile(&input.owner, Some(input.kind))
            .unwrap();
        assert!(!allowed && !schema.writable);
        assert!(matches!(
            project.preview_create(&input),
            Err(CreationError::Edit(EditError::ReadOnly))
        ));
        assert!(matches!(
            project.apply_create_checked(&reviewed.prepared, CreationPlan::is_qualified_attribute),
            Err(CreationError::Edit(EditError::ReadOnly))
        ));
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
    }
    for approve in [false, true] {
        PLANS.set(0);
        TARGET_READS.set(0);
        let result = project.apply_create_checked(&reviewed.prepared, |fresh| {
            assert!(matches!(Guard::acquire(&directory.0), Err(EditError::Busy)));
            SourceLease::check(&directory.0, &owner).unwrap();
            assert!(fresh.is_qualified_attribute());
            assert_eq!(fresh.output(), reviewed.output());
            approve
        });
        assert_eq!((PLANS.get(), TARGET_READS.get()), (1, 0));
        if approve {
            assert_eq!(result.unwrap().uuid, reviewed.prepared.identity.uuid);
            assert_eq!(fs::read_to_string(&owner).unwrap(), reviewed.output());
        } else {
            assert!(matches!(result, Err(CreationError::ReviewMismatch)));
            assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        }
    }
}

#[test]
fn qualified_attribute_rechecks_the_root_after_review_without_changing_direct_apply() {
    let (directory, mut workspace, mut input) = fixture();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    input.types = vec![CreateType::String {
        length: 100,
        fixed: true,
    }];
    let plan = project.preview_create(&input).unwrap();
    let source = directory.0.join("src");
    let owner = source.join(OWNER);
    let root = source.join(ROOT);
    let original = fs::read_to_string(&root).unwrap();
    let before = fs::read(&owner).unwrap();
    PLANS.set(0);
    let result = project.apply_create_checked(&plan.prepared, |fresh| {
        assert!(fresh.is_qualified_attribute());
        fs::write(&root, original.replace("2.20", "2.22")).unwrap();
        true
    });
    assert!(matches!(
        result,
        Err(CreationError::Edit(EditError::Conflict))
    ));
    assert_eq!(PLANS.get(), 1);
    assert_eq!(fs::read(&owner).unwrap(), before);

    fs::write(&root, original).unwrap();
    let _lease = SourceLease::acquire(&directory.0, &[root]).unwrap();
    assert!(matches!(
        project.apply_create_checked(&plan.prepared, CreationPlan::is_qualified_attribute),
        Err(CreationError::Edit(EditError::Busy))
    ));
    assert_eq!(fs::read(&owner).unwrap(), before);
    // The direct CLI and RPC have never required a root lease for a primitive.
    project.apply_create(&plan.prepared).unwrap();
    assert_eq!(fs::read_to_string(owner).unwrap(), plan.output());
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

const INFORMATION_OWNER: &str = "InformationRegisters/Курсы.xml";

fn recorder_information_fixture() -> (TestDir, MetadataWorkspace, CreateRequest) {
    let (directory, workspace, mut input) = fixture();
    let xml = r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="2.20">
<InformationRegister uuid="22222222-2222-2222-2222-222222222222"><Properties>
<Name>Курсы</Name><WriteMode>RecorderSubordinate</WriteMode>
<InformationRegisterPeriodicity>RecorderPosition</InformationRegisterPeriodicity>
<MainFilterOnPeriod>false</MainFilterOnPeriod>
<EnableTotalsSliceFirst>false</EnableTotalsSliceFirst>
<EnableTotalsSliceLast>false</EnableTotalsSliceLast>
</Properties><ChildObjects/></InformationRegister></MetaDataObject>"#;
    let file = directory.0.join("src").join(INFORMATION_OWNER);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, xml).unwrap();
    input.owner = ObjectId::from_parts(None, "information-register", "Курсы");
    input.snapshot = snapshot(xml);
    input.kind = CreationKind::Dimension;
    "Ключ".clone_into(&mut input.name);
    (directory, workspace, input)
}

#[test]
fn recorder_information_dimension_pins_and_leases_its_selected_reference() {
    let (directory, mut workspace, input) = recorder_information_fixture();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let plan = project.preview_create(&input).unwrap();
    let source = directory.0.join("src");
    let owner_path = source.join(INFORMATION_OWNER);
    let target_path = source.join(TARGET);
    let target = fs::read_to_string(&target_path).unwrap();
    let target_id = ObjectId::from_parts(None, "catalog", "Контрагенты");
    assert_eq!(plan.prepared.reference_snapshots.len(), 1);
    assert_eq!(
        plan.prepared.reference_snapshots[&target_id],
        snapshot(&target)
    );
    let before = fs::read_to_string(&owner_path).unwrap();
    fs::write(&target_path, format!("{target}\n")).unwrap();
    assert!(matches!(
        project.apply_create(&plan.prepared),
        Err(CreationError::Edit(EditError::Conflict))
    ));
    assert_eq!(fs::read_to_string(&owner_path).unwrap(), before);
    fs::write(&target_path, &target).unwrap();
    let lease = SourceLease::acquire(&directory.0, std::slice::from_ref(&target_path)).unwrap();
    assert!(matches!(
        project.apply_create(&plan.prepared),
        Err(CreationError::Edit(EditError::Busy))
    ));
    assert_eq!(fs::read_to_string(&owner_path).unwrap(), before);
    drop(lease);
    project.apply_create(&plan.prepared).unwrap();
    assert_eq!(fs::read_to_string(&owner_path).unwrap(), plan.output());
    assert_eq!(fs::read_to_string(target_path).unwrap(), target);
}

#[test]
fn recorder_information_dimension_rechecks_owner_mode_and_protection() {
    let (directory, mut workspace, input) = recorder_information_fixture();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let plan = project.preview_create(&input).unwrap();
    let source = directory.0.join("src");
    let owner_path = source.join(INFORMATION_OWNER);
    let owner = fs::read_to_string(&owner_path).unwrap();
    let changed = owner.replace("RecorderSubordinate", "Independent");
    fs::write(&owner_path, &changed).unwrap();
    assert!(matches!(
        project.apply_create(&plan.prepared),
        Err(CreationError::Edit(EditError::ReadOnly))
    ));
    assert_eq!(fs::read_to_string(&owner_path).unwrap(), changed);
    fs::write(&owner_path, &owner).unwrap();
    fs::create_dir_all(source.join("Ext")).unwrap();
    let uuid = "22222222-2222-2222-2222-222222222222";
    fs::write(
        source.join("Ext/ParentConfigurations.bin"),
        format!(
            "{{6,0,1,{uuid},0,{uuid},\"1\",\"Vendor\",\"Test\",1,0,0,{uuid},{uuid},0,0,0,1,0,0,0,1,0,1,0,1,1,1,1}}"
        ),
    )
    .unwrap();
    TARGET_READS.set(0);
    let schema = project
        .creation_schema_for_kind(&input.owner, input.kind)
        .unwrap();
    assert!(!schema.writable);
    assert!(schema.references.is_empty());
    let (all, _) = project.register_creation_schema(&input.owner).unwrap();
    assert_eq!(all.fields.len(), 3);
    assert!(
        all.fields
            .iter()
            .all(|field| !field.writable && field.references.is_empty())
    );
    assert!(matches!(
        project.apply_create(&plan.prepared),
        Err(CreationError::Edit(EditError::ReadOnly))
    ));
    assert_eq!(TARGET_READS.get(), 0);
    assert_eq!(fs::read_to_string(&owner_path).unwrap(), owner);
}

#[test]
fn recorder_information_dimension_rejects_borrowed_reference_targets() {
    let (directory, mut workspace, input) = recorder_information_fixture();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let plan = project.preview_create(&input).unwrap();
    let source = directory.0.join("src");
    let owner_path = source.join(INFORMATION_OWNER);
    let owner = fs::read_to_string(&owner_path).unwrap();
    let target = fs::read_to_string(source.join(TARGET)).unwrap();
    for marker in [
        "<ObjectBelonging>Adopted</ObjectBelonging>",
        "<ExtendedConfigurationObject/>",
    ] {
        let changed = target.replacen("<Properties>", &format!("<Properties>{marker}"), 1);
        assert_ne!(changed, target);
        fs::write(source.join(TARGET), &changed).unwrap();
        for result in [
            project.preview_create(&input).map(|_| ()),
            project.apply_create(&plan.prepared).map(|_| ()),
        ] {
            assert!(matches!(
                result,
                Err(CreationError::Invalid {
                    field: "types",
                    reason: "unknown_reference"
                })
            ));
        }
        assert_eq!(fs::read_to_string(&owner_path).unwrap(), owner);
        assert_eq!(fs::read_to_string(source.join(TARGET)).unwrap(), changed);
    }
}
