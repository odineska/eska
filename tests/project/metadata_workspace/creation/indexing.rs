//! The ordinary direct-reference family shares one exact create/edit/undo contract.

use super::*;

#[test]
fn ordinary_direct_reference_family_creates_exact_default_and_edits_indexing_after_reopen() {
    for (owner_kind, owner_name, owner_path) in [
        (MetadataKind::Document, "Продажа", "Documents/Продажа.xml"),
        (
            MetadataKind::Catalog,
            "Контрагенты",
            "Catalogs/Контрагенты.xml",
        ),
    ] {
        for target in [
            (
                MetadataKind::Catalog,
                "Контрагенты",
                "CatalogRef.Контрагенты",
                "Catalogs/Контрагенты.xml",
            ),
            (
                MetadataKind::Document,
                "Продажа",
                "DocumentRef.Продажа",
                "Documents/Продажа.xml",
            ),
            (
                MetadataKind::Enum,
                "Состояния",
                "EnumRef.Состояния",
                "Enums/Состояния.xml",
            ),
        ] {
            direct_reference_case(owner_kind, owner_name, owner_path, target);
        }
    }
}

fn direct_reference_case(
    owner_kind: MetadataKind,
    owner_name: &str,
    owner_path: &str,
    (target_kind, target_name, type_name, target_path): (MetadataKind, &str, &str, &str),
) {
    let directory = TestDir::new();
    fixture(&directory.0, "configuration");
    let source = directory.0.join("src");
    let path = source.join(owner_path);
    let original = fs::read_to_string(&path).unwrap();
    let before = bytes(&source);
    let owner = object(owner_kind, owner_name, None);
    let mut workspace = MetadataWorkspace::open(&directory.0, &[], false).unwrap();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let mut input = request(project, &owner, "СсылкаДляИндекса");
    let target = object(target_kind, target_name, None);
    input.types = vec![CreateType::Reference {
        object: target.clone(),
    }];
    let plan = project.preview_create(&input).unwrap();
    let NodeId::Object(root) = project.root() else {
        panic!("configuration root")
    };
    assert_eq!(plan.prepared.reference_snapshots.len(), 2);
    assert!(plan.prepared.project_snapshot.is_none());
    assert_eq!(
        plan.prepared.reference_snapshots[root],
        snapshot(&fs::read_to_string(source.join("Configuration.xml")).unwrap())
    );
    assert_eq!(
        plan.prepared.reference_snapshots[&target],
        snapshot(&fs::read_to_string(source.join(target_path)).unwrap())
    );
    // Expected bytes are independent of the production renderer; only UUID is allocated.
    let with_links = owner_kind == MetadataKind::Document && target_kind == MetadataKind::Catalog;
    let (xs, links_ns, links) = if with_links {
        (
            r#" xmlns:xs="http://www.w3.org/2001/XMLSchema""#,
            r#" xmlns:xr="http://v8.1c.ru/8.3/xcf/readable" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance""#,
            "<ChoiceParameterLinks/>",
        )
    } else {
        ("", "", "")
    };
    let fragment = format!(
        concat!(
            "<Attribute uuid=\"{}\" xmlns:v8=\"http://v8.1c.ru/8.1/data/core\"{}",
            " xmlns:cfg=\"http://v8.1c.ru/8.1/data/enterprise/current-config\"{}>",
            "<Properties><Name>СсылкаДляИндекса</Name><Synonym><v8:item>",
            "<v8:lang>ru</v8:lang><v8:content>Новое поле &amp; данные</v8:content>",
            "</v8:item></Synonym><Comment>A &lt; B &amp; C</Comment>",
            "<Type><v8:Type>cfg:{}</v8:Type></Type>",
            "<FillChecking>DontCheck</FillChecking>{}<Indexing>DontIndex</Indexing>",
            "</Properties></Attribute>"
        ),
        plan.prepared.identity.uuid, xs, links_ns, type_name, links
    );
    let expected = original.replacen("<TabularSection", &format!("{fragment}<TabularSection"), 1);
    assert_eq!(plan.path, PathBuf::from(owner_path));
    assert_eq!(plan.output(), expected, "{owner_name}: {type_name}");
    assert_eq!(plan.prepared.expected_output_snapshot, snapshot(&expected));
    assert_eq!(plan.replacements().len(), 1);
    assert_eq!(plan.replacements()[0].text, fragment);
    assert_eq!(bytes(&source), before);
    let created = project.apply_create(&plan.prepared).unwrap();
    let mut expected_files = before;
    expected_files.insert(PathBuf::from(owner_path), expected.as_bytes().to_vec());
    assert_eq!(bytes(&source), expected_files);
    for refresh in [false, true] {
        if refresh {
            project.refresh(&NodeId::Object(owner.clone())).unwrap();
        }
        assert_default_indexing(project, &created.object_id);
    }
    workspace.close();
    let mut workspace = MetadataWorkspace::open(&directory.0, &[], false).unwrap();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    assert_default_indexing(project, &created.object_id);
    let editing = project.property_editing(&created.object_id).unwrap();
    assert_eq!(editing.properties.choice_link_list.is_some(), with_links);
    for value in ["Index", "IndexWithAdditionalOrder"] {
        edit_indexing_and_undo(
            project,
            &created.object_id,
            &source,
            owner_path,
            &expected_files,
            &expected,
            value,
        );
    }
}

fn edit_indexing_and_undo(
    project: &mut crate::backend::project::metadata_workspace::ProjectSession,
    id: &ObjectId,
    source: &Path,
    owner_path: &str,
    expected_files: &BTreeMap<PathBuf, Vec<u8>>,
    expected: &str,
    value: &str,
) {
    let state = project.property_editing(id).unwrap();
    let indexing = state
        .properties
        .fields
        .iter()
        .find(|field| field.path[0].key.name == "Indexing")
        .unwrap();
    let change = PropertyChange::Text {
        value: value.to_owned(),
    };
    let preview = project
        .preview_property(
            id,
            &state.properties.snapshot,
            None,
            &indexing.path,
            &change,
        )
        .unwrap();
    let indexed = expected.replace(
        "<Indexing>DontIndex</Indexing>",
        &format!("<Indexing>{value}</Indexing>"),
    );
    assert_eq!(preview.output(), indexed);
    assert_eq!(preview.replacements().len(), 1);
    assert_eq!(preview.replacements()[0].text, value);
    assert_eq!(bytes(source), *expected_files);
    project
        .update_property(
            id,
            &state.properties.snapshot,
            None,
            &indexing.path,
            &change,
        )
        .unwrap();
    let mut indexed_files = expected_files.clone();
    indexed_files.insert(PathBuf::from(owner_path), indexed.into_bytes());
    assert_eq!(bytes(source), indexed_files);
    let edited = project.property_editing(id).unwrap();
    assert_eq!(
        edited
            .properties
            .fields
            .iter()
            .find(|field| field.path[0].key.name == "Indexing")
            .unwrap()
            .value,
        value
    );
    assert!(edited.undo.is_some());
    project
        .undo_property(id, &edited.properties.snapshot, None, true)
        .unwrap();
    assert_eq!(bytes(source), *expected_files);
    assert_default_indexing(project, id);
}

fn assert_default_indexing(
    project: &mut crate::backend::project::metadata_workspace::ProjectSession,
    id: &ObjectId,
) {
    let state = project.property_editing(id).unwrap();
    assert!(state.writable);
    for (name, value) in [("FillChecking", "DontCheck"), ("Indexing", "DontIndex")] {
        let fields: Vec<_> = state
            .properties
            .fields
            .iter()
            .filter(|field| field.path[0].key.name == name)
            .collect();
        assert_eq!(fields.len(), 1, "{id}: {name}");
        assert_eq!(fields[0].value, value, "{id}: {name}");
    }
}
