//! A pure named composite retains checked rows in its original XML order.
use super::input_by_string::{fixture, write};
use super::{Client, TestDir, assert_raw, context, inspect, json, property, read_sheet};
use std::fs;
const ID: &str = "catalog:Companies/attribute:Composite";
const REG: &str = "information-register:Stock/dimension:Composite";
const TYPE: &str = "<Type><v:Type>c:DocumentRef.Probe</v:Type><v:Type>c:CatalogRef.Probe</v:Type><v:Type>c:DocumentRef.Other</v:Type></Type>";
fn child(kind: &str, ty: &str) -> String {
    format!(
        "<{kind} uuid='22222222-2222-4222-8222-222222222222'><Properties><Name>Composite</Name>{ty}</Properties></{kind}>"
    )
}
fn sample(ty: &str) -> TestDir {
    let dir = fixture(
        "",
        &child("Attribute", ty),
        "<Catalog>Probe</Catalog><Document>Probe</Document><Document>Other</Document><InformationRegister>Stock</InformationRegister>",
    );
    write(
        &dir,
        "src/InformationRegisters/Stock.xml",
        "InformationRegister",
        "Stock",
        "",
        &child("Dimension", ty),
    );
    for (kind, folder, name) in [
        ("Catalog", "Catalogs", "Probe"),
        ("Document", "Documents", "Probe"),
        ("Document", "Documents", "Other"),
    ] {
        write(
            &dir,
            &format!("src/{folder}/{name}.xml"),
            kind,
            name,
            "",
            "",
        );
    }
    dir
}
#[test]
fn composite_reference_types_preserve_order_and_exact_cli_tools_rpc() {
    let dir = sample(TYPE);
    let before = super::super::bytes(&dir.0);
    for lang in ["ru-RU", "en-US"] {
        let mut client = Client::new(lang);
        client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"composite-type","version":"1"},"locale":lang,"allowPropertyEdits":true}));
        let open = client.open(&dir.0);
        for id in [ID, REG] {
            let cli = inspect(&dir, id, lang, false);
            assert_eq!(cli, inspect(&dir, id, lang, true));
            let req = || context(&open, json!({"objectId":id}));
            let r = client.ok("metadata/properties", req());
            let p = property(&r, "Type");
            assert_eq!(p, property(&cli, "Type"));
            let items = p["presentation"]["items"].as_array().unwrap();
            assert_eq!(items.len(), 3);
            for (row, target) in
                items
                    .iter()
                    .zip(["document:Probe", "catalog:Probe", "document:Other"])
            {
                assert_eq!(row["target"], target);
                assert_eq!(row["status"], "resolved");
            }
            let mut expected = context(&open, cli["editing"].clone());
            expected["eventSequence"] = json!("0");
            assert_eq!(client.ok("metadata/propertyEditing", req()), expected);
        }
        client.finish();
        assert_eq!(super::super::bytes(&dir.0), before);
    }
}
#[test]
fn composite_reference_types_reject_duplicate_and_malformed_declarations() {
    for ty in [
        TYPE.replace("<Type>", "<Type extra='1'>"),
        TYPE.replace("CatalogRef.Probe", "CatalogRef.Probe "),
        TYPE.replace("DocumentRef.Other", "DocumentRef.Probe"),
        TYPE.replace("DocumentRef.Other", "DocumentRef.probe"),
        TYPE.repeat(2),
    ] {
        let dir = sample(&ty);
        for id in [ID, REG] {
            let rpc = read_sheet(&dir, id);
            for f in rpc["properties"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|p| p["key"]["name"] == "Type")
            {
                assert_raw(f);
            }
            assert_eq!(
                rpc["properties"],
                inspect(&dir, id, "en-US", true)["properties"]
            );
        }
    }
}
#[test]
fn composite_reference_types_keep_verified_siblings_after_target_changes() {
    let dir = sample(TYPE);
    let mut client = Client::new("en-US");
    client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"composite-freshness","version":"1"},"locale":"en-US"}));
    let open = client.open(&dir.0);
    let req = || context(&open, json!({"objectId":ID}));
    assert_eq!(
        property(&client.ok("metadata/properties", req()), "Type")["presentation"]["items"][1]["target"],
        "catalog:Probe"
    );
    fs::write(dir.0.join("src/Catalogs/Probe.xml"), "<broken").unwrap();
    let res = client.ok("metadata/properties", req());
    let items = property(&res, "Type")["presentation"]["items"]
        .as_array()
        .unwrap();
    assert_eq!(items.len(), 3);
    assert_eq!(items[0]["target"], "document:Probe");
    assert!(items[1].get("target").is_none());
    assert_eq!(items[2]["target"], "document:Other");
    client.finish();
}

#[test]
fn large_document_composite_reuses_verified_summaries_and_rechecks_every_target() {
    use crate::backend::project::{
        metadata_model::{ObjectId, ProjectScope},
        metadata_workspace::{FieldPropertyMember, FieldTypeSelections, MetadataWorkspace},
    };
    use std::fmt::Write as _;
    let mut declarations = String::new();
    let mut ty = String::from("<Type>");
    for index in 0..64 {
        write!(declarations, "<Document>Doc{index}</Document>").unwrap();
        write!(ty, "<v:Type>c:DocumentRef.Doc{index}</v:Type>").unwrap();
    }
    ty.push_str("</Type>");
    let dir = fixture("", &child("Attribute", &ty), &declarations);
    for index in 0..64 {
        let name = format!("Doc{index}");
        write(
            &dir,
            &format!("src/Documents/{name}.xml"),
            "Document",
            &name,
            "",
            "",
        );
    }
    let mut workspace = MetadataWorkspace::open(&dir.0, &[], false).unwrap();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let id: ObjectId = serde_json::from_value(json!(ID)).unwrap();
    let properties = project.properties(&id).unwrap();
    let ty = &properties
        .iter()
        .find(|p| p.property.key.name == "Type")
        .unwrap()
        .property;
    let resolve = |project: &mut crate::backend::project::metadata_workspace::ProjectSession| {
        let mut rows = vec![None; 64];
        project.field_property_members(
            &id,
            &[],
            None,
            &[],
            FieldTypeSelections {
                declared_reference: Some(ty),
                ..FieldTypeSelections::default()
            },
            |entry| {
                if let FieldPropertyMember::DeclaredReference(member) = entry {
                    rows[member.index.unwrap()] = Some(member.path.is_ok());
                }
            },
        );
        rows
    };
    assert_eq!(resolve(project), vec![Some(true); 64]);
    let before = project.cache_stats();
    let io = project.source_io_stats();
    assert_eq!(resolve(project), vec![Some(true); 64]);
    assert_eq!(project.cache_stats().parses, before.parses);
    assert_eq!(project.cache_stats().descriptors, before.descriptors);
    assert!(project.source_io_stats().xml_reads >= io.xml_reads + 64);
    // A cached synopsis does not hide an external edit without a watcher event.
    fs::write(dir.0.join("src/Documents/Doc31.xml"), "<broken>").unwrap();
    let mut expected = vec![Some(true); 64];
    expected[31] = Some(false);
    assert_eq!(resolve(project), expected);
    // After a normal refresh, the restored descriptor becomes navigable again.
    write(&dir, "src/Documents/Doc31.xml", "Document", "Doc31", "", "");
    project
        .changed_paths(&["Documents/Doc31.xml".into()])
        .unwrap();
    assert_eq!(resolve(project), vec![Some(true); 64]);
}

#[test]
fn large_catalog_composite_reuses_verified_summaries_and_rechecks_every_target() {
    use crate::backend::project::{
        metadata_model::{ObjectId, ProjectScope},
        metadata_workspace::{FieldPropertyMember, FieldTypeSelections, MetadataWorkspace},
    };
    use std::fmt::Write as _;
    let mut declarations = String::new();
    let mut ty = String::from("<Type>");
    for index in 0..64 {
        write!(declarations, "<Catalog>Cat{index}</Catalog>").unwrap();
        write!(ty, "<v:Type>c:CatalogRef.Cat{index}</v:Type>").unwrap();
    }
    ty.push_str("</Type>");
    let dir = fixture("", &child("Attribute", &ty), &declarations);
    for index in 0..64 {
        let name = format!("Cat{index}");
        write(
            &dir,
            &format!("src/Catalogs/{name}.xml"),
            "Catalog",
            &name,
            "",
            "",
        );
    }
    let mut workspace = MetadataWorkspace::open(&dir.0, &[], false).unwrap();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let id: ObjectId = serde_json::from_value(json!(ID)).unwrap();
    let properties = project.properties(&id).unwrap();
    let ty = &properties
        .iter()
        .find(|p| p.property.key.name == "Type")
        .unwrap()
        .property;
    let resolve = |project: &mut crate::backend::project::metadata_workspace::ProjectSession| {
        let mut rows = vec![None; 64];
        project.field_property_members(
            &id,
            &[],
            None,
            &[],
            FieldTypeSelections {
                declared_reference: Some(ty),
                ..FieldTypeSelections::default()
            },
            |entry| {
                if let FieldPropertyMember::DeclaredReference(member) = entry {
                    rows[member.index.unwrap()] = Some(member.path.is_ok());
                }
            },
        );
        rows
    };
    assert_eq!(resolve(project), vec![Some(true); 64]);
    let before = project.cache_stats();
    let io = project.source_io_stats();
    assert_eq!(resolve(project), vec![Some(true); 64]);
    assert_eq!(project.cache_stats().parses, before.parses);
    assert_eq!(project.cache_stats().descriptors, before.descriptors);
    assert!(project.source_io_stats().xml_reads >= io.xml_reads + 64);
    // A cached synopsis does not hide an external edit without a watcher event.
    fs::write(dir.0.join("src/Catalogs/Cat31.xml"), "<broken>").unwrap();
    let mut expected = vec![Some(true); 64];
    expected[31] = Some(false);
    assert_eq!(resolve(project), expected);
    // After a normal refresh, the restored descriptor becomes navigable again.
    write(&dir, "src/Catalogs/Cat31.xml", "Catalog", "Cat31", "", "");
    project
        .changed_paths(&["Catalogs/Cat31.xml".into()])
        .unwrap();
    assert_eq!(resolve(project), vec![Some(true); 64]);
}
