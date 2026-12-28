//! Only the reviewed, single-reference insertion may materialize Indexing.

use super::*;
use crate::backend::project::{
    metadata_edit::FieldStep, metadata_model::PropertyKey, metadata_workspace::ProjectSession,
    source_lock::SourceLease,
};

const ROOT: &str = "Configuration.xml";
const OWNER: &str = "Documents/Продажа.xml";
const TARGET: &str = "Catalogs/Контрагенты.xml";
const DEFAULT: &str = "<Indexing>DontIndex</Indexing>";

fn direct_request(project: &mut ProjectSession) -> CreateRequest {
    let owner = object(MetadataKind::Document, "Продажа", None);
    let mut input = request(project, &owner, "Плательщик");
    input.types = vec![CreateType::Reference {
        object: object(MetadataKind::Catalog, "Контрагенты", None),
    }];
    input
}

#[test]
fn indexing_default_does_not_follow_fill_checking_or_retrofit_existing_leaves() {
    let directory = TestDir::new();
    fixture(&directory.0, "configuration");
    let source = directory.0.join("src");
    let before = bytes(&source);
    let mut workspace = MetadataWorkspace::open(&directory.0, &[], false).unwrap();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let input = direct_request(project);
    let catalog = input.types[0].clone();
    let mut column = input.clone();
    column.owner = object(
        MetadataKind::TabularSection,
        "Товары",
        Some(input.owner.clone()),
    );
    let mut composite = input.clone();
    composite.types.push(CreateType::Reference {
        object: object(MetadataKind::Enum, "Состояния", None),
    });
    let mut mixed = request(project, &input.owner, "Смешанный");
    mixed.types.push(catalog.clone());
    let primitive = request(project, &input.owner, "Простой");
    for case in [primitive, mixed, composite, column] {
        let plan = project.preview_create(&case).unwrap();
        let insertion = &plan.replacements()[0].text;
        assert!(insertion.contains("<FillChecking>DontCheck</FillChecking>"));
        assert!(!insertion.contains("<Indexing>"));
        assert!(!insertion.contains("ChoiceParameterLinks"));
        let NodeId::Object(root) = project.root() else {
            panic!("configuration root")
        };
        assert!(!plan.prepared.reference_snapshots.contains_key(root));
    }
    let old = object(
        MetadataKind::Attribute,
        "Комментарий",
        Some(input.owner.clone()),
    );
    let existing = project.property_editing(&old).unwrap().properties;
    assert!(existing.choice_link_list.is_none());
    assert!(
        !existing
            .fields
            .iter()
            .any(|field| field.path[0].key.name == "Indexing")
    );
    let missing = FieldStep {
        key: PropertyKey {
            namespace: Some(MD.to_owned()),
            name: "Indexing".to_owned(),
        },
        occurrence: 0,
    };
    let change = PropertyChange::Text {
        value: "Index".to_owned(),
    };
    assert!(
        project
            .update_property(&old, &existing.snapshot, None, &[missing], &change)
            .is_err()
    );
    let mut invalid = input;
    invalid.types.push(catalog);
    assert!(project.preview_create(&invalid).is_err());
    invalid.types = vec![CreateType::Reference {
        object: object(MetadataKind::Catalog, "БезФайла", None),
    }];
    assert!(project.preview_create(&invalid).is_err());
    assert_eq!(bytes(&source), before);
}

#[test]
fn indexing_default_requires_own_220_root_owner_and_target() {
    for path in [ROOT, OWNER, TARGET] {
        for marker in [
            None,
            Some("<ExtendedConfigurationObject>base</ExtendedConfigurationObject>"),
        ] {
            let directory = TestDir::new();
            fixture(&directory.0, "configuration");
            let source = directory.0.join("src");
            let file = source.join(path);
            let xml = fs::read_to_string(&file).unwrap();
            let changed = marker.map_or_else(
                || xml.replacen("2.20", "2.22", 1),
                |marker| xml.replacen("</Properties>", &format!("{marker}</Properties>"), 1),
            );
            assert_ne!(xml, changed);
            fs::write(file, changed).unwrap();
            let before = bytes(&source);
            let mut workspace = MetadataWorkspace::open(&directory.0, &[], false).unwrap();
            let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
            let input = direct_request(project);
            let plan = project.preview_create(&input).unwrap();
            let insertion = &plan.replacements()[0].text;
            assert!(!insertion.contains("<Indexing>"), "{path} {marker:?}");
            assert!(
                !insertion.contains("ChoiceParameterLinks"),
                "{path} {marker:?}"
            );
            assert_eq!(
                insertion.contains("<FillChecking>DontCheck</FillChecking>"),
                path != OWNER || marker.is_some()
            );
            assert_eq!(plan.prepared.reference_snapshots.len(), 1);
            assert_eq!(bytes(&source), before);
        }
    }
}

#[test]
fn other_reference_families_and_owners_keep_their_existing_declarations() {
    let directory = TestDir::new();
    fixture(&directory.0, "configuration");
    let source = directory.0.join("src");
    let root = source.join(ROOT);
    let mut config = fs::read_to_string(&root).unwrap();
    for (tag, folder, name) in [
        ("ChartOfAccounts", "ChartsOfAccounts", "Ledger"),
        ("DataProcessor", "DataProcessors", "Importer"),
    ] {
        config = config.replace(
            "</ChildObjects>",
            &format!("<{tag}>{name}</{tag}></ChildObjects>"),
        );
        fs::create_dir_all(source.join(folder)).unwrap();
        let xml = format!(
            r#"<MetaDataObject xmlns="{MD}" version="2.20"><{tag} uuid="22222222-2222-4222-8222-222222222222"><Properties><Name>{name}</Name></Properties><ChildObjects/></{tag}></MetaDataObject>"#
        );
        fs::write(source.join(folder).join(format!("{name}.xml")), xml).unwrap();
    }
    fs::write(root, config).unwrap();
    let before = bytes(&source);
    let mut workspace = MetadataWorkspace::open(&directory.0, &[], false).unwrap();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let mut ledger = direct_request(project);
    let mut importer = request(
        project,
        &object(MetadataKind::DataProcessor, "Importer", None),
        "Link",
    );
    importer.types.clone_from(&ledger.types);
    ledger.types = vec![CreateType::Reference {
        object: object(MetadataKind::ChartOfAccounts, "Ledger", None),
    }];
    for (input, reference) in [
        (ledger, "ChartOfAccountsRef.Ledger"),
        (importer, "CatalogRef.Контрагенты"),
    ] {
        let plan = project.preview_create(&input).unwrap();
        let insertion = &plan.replacements()[0].text;
        assert!(insertion.contains(&format!("cfg:{reference}</v8:Type></Type></Properties>")));
        assert_eq!(plan.prepared.reference_snapshots.len(), 1);
    }
    assert_eq!(bytes(&source), before);
}

#[test]
fn indexing_never_authorizes_adopted_owners_or_extension_writes() {
    for case in ["configuration", "extension"] {
        let directory = TestDir::new();
        fixture(&directory.0, case);
        let source = directory.0.join("src");
        let owner = source.join(TARGET);
        let mut xml = fs::read_to_string(&owner).unwrap();
        if case == "configuration" {
            xml = xml.replacen(
                "<Properties>",
                "<Properties><ObjectBelonging>Adopted</ObjectBelonging>",
                1,
            );
            fs::write(&owner, &xml).unwrap();
        }
        let before = bytes(&source);
        let mut workspace = MetadataWorkspace::open(&directory.0, &[], false).unwrap();
        let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
        let catalog = object(MetadataKind::Catalog, "Контрагенты", None);
        let input = CreateRequest {
            owner: catalog.clone(),
            snapshot: snapshot(&xml),
            kind: CreationKind::Attribute,
            name: "Related".to_owned(),
            synonyms: Vec::new(),
            comment: String::new(),
            types: vec![CreateType::Reference { object: catalog }],
        };
        assert!(project.preview_create(&input).is_err());
        assert_eq!(bytes(&source), before);
    }
}

#[test]
fn checked_apply_rejects_rebound_target_uuids_before_review() {
    let directory = TestDir::new();
    fixture(&directory.0, "configuration");
    let source = directory.0.join("src");
    let target = source.join(TARGET);
    let existing = "11111111-1111-1111-1111-111111111111";
    let catalog = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
    let child = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
    let xml = fs::read_to_string(&target)
        .unwrap()
        .replacen(existing, catalog, 1)
        .replacen(existing, child, 1);
    fs::write(target, xml).unwrap();
    let before = bytes(&source);
    let mut workspace = MetadataWorkspace::open(&directory.0, &[], false).unwrap();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let input = direct_request(project);
    let plan = project.preview_create(&input).unwrap();
    for uuid in [catalog, child] {
        let mut rebound = plan.prepared.clone();
        rebound.identity.uuid = uuid.to_ascii_uppercase();
        rebound.expected_output_snapshot = snapshot(
            &plan
                .output()
                .replace(&plan.prepared.identity.uuid, &rebound.identity.uuid),
        );
        assert!(matches!(
            project.apply_create_checked(&rebound, |_| panic!("UUID collision reached review")),
            Err(CreationError::Invalid {
                field: "identity",
                reason: "collision"
            })
        ));
        assert_eq!(bytes(&source), before);
    }
}

#[test]
fn checked_apply_rechecks_each_source_after_review_and_releases_the_lease() {
    let directory = TestDir::new();
    fixture(&directory.0, "configuration");
    let source = directory.0.join("src");
    let before = bytes(&source);
    let mut workspace = MetadataWorkspace::open(&directory.0, &[], false).unwrap();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let input = direct_request(project);
    let plan = project.preview_create(&input).unwrap();
    for path in [ROOT, TARGET, OWNER] {
        let file = source.join(path);
        let original = fs::read_to_string(&file).unwrap();
        let changed = format!("{original}<!-- concurrent edit -->");
        let result = project.apply_create_checked(&plan.prepared, |fresh| {
            assert_eq!(fresh.output(), plan.output());
            fs::write(&file, &changed).unwrap();
            true
        });
        assert!(matches!(
            result,
            Err(CreationError::Edit(EditError::Conflict))
        ));
        let mut expected = before.clone();
        expected.insert(PathBuf::from(path), changed.into_bytes());
        assert_eq!(bytes(&source), expected);
        assert!(matches!(
            project.apply_create_checked(&plan.prepared, |_| panic!("stale plan reached review")),
            Err(CreationError::Edit(EditError::Conflict))
        ));
        fs::write(&file, original).unwrap();
        let mut competing = None;
        let result = project.apply_create_checked(&plan.prepared, |_| {
            competing = Some(SourceLease::acquire(&directory.0, &[file]).unwrap());
            true
        });
        assert!(matches!(result, Err(CreationError::Edit(EditError::Busy))));
        drop(competing);
        assert_eq!(bytes(&source), before);
    }
    let lease = SourceLease::acquire(&directory.0, &[source.join(TARGET)]).unwrap();
    assert!(matches!(
        project.apply_create_checked(&plan.prepared, |_| false),
        Err(CreationError::ReviewMismatch)
    ));
    assert_eq!(bytes(&source), before);
    drop(lease);
    project
        .apply_create_checked(&plan.prepared, |_| true)
        .unwrap();
    assert_eq!(
        fs::read_to_string(source.join(OWNER)).unwrap(),
        plan.output()
    );
}

#[test]
fn indexing_plans_reject_old_output_changed_dependencies_and_conflicting_leases() {
    let directory = TestDir::new();
    fixture(&directory.0, "configuration");
    let source = directory.0.join("src");
    let before = bytes(&source);
    let mut workspace = MetadataWorkspace::open(&directory.0, &[], false).unwrap();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let input = direct_request(project);
    let plan = project.preview_create(&input).unwrap();
    let NodeId::Object(root) = project.root().clone() else {
        panic!("configuration root")
    };
    let mut old = plan.prepared.clone();
    old.expected_output_snapshot = snapshot(&plan.output().replace(DEFAULT, ""));
    let mut stripped = plan.prepared.clone();
    stripped.reference_snapshots.remove(&root);
    let mut legacy = old.clone();
    legacy.reference_snapshots.remove(&root);
    let mut forged = plan.prepared.clone();
    forged.expected_output_snapshot =
        snapshot(&plan.output().replace(DEFAULT, "<Indexing>Index</Indexing>"));
    for invalid in [old, stripped, legacy, forged] {
        assert!(matches!(
            project.preview_prepared_create(&invalid),
            Err(CreationError::Edit(EditError::Conflict))
        ));
        assert!(project.apply_create(&invalid).is_err());
        assert_eq!(bytes(&source), before);
    }
    for path in [ROOT, OWNER, TARGET] {
        let file = source.join(path);
        let lease = SourceLease::acquire(&directory.0, std::slice::from_ref(&file)).unwrap();
        assert!(matches!(
            project.apply_create(&plan.prepared),
            Err(CreationError::Edit(EditError::Busy | EditError::ReadOnly))
        ));
        assert_eq!(bytes(&source), before);
        drop(lease);
        let xml = fs::read_to_string(&file).unwrap();
        fs::write(&file, format!("{xml}<!-- change -->")).unwrap();
        let changed = bytes(&source);
        assert!(matches!(
            project.apply_create(&plan.prepared),
            Err(CreationError::Edit(EditError::Conflict))
        ));
        assert_eq!(bytes(&source), changed);
        fs::write(file, xml).unwrap();
    }
    project.apply_create(&plan.prepared).unwrap();
    assert_eq!(
        fs::read_to_string(source.join(OWNER)).unwrap(),
        plan.output()
    );
}
