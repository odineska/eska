//! Root defined type declaration is checked separately from nested field owners.
use super::input_by_string::{fixture, write};
use super::{Client, TestDir, assert_raw, context, inspect, json, property, read_sheet};
use std::fs;
const ID: &str = "defined-type:Root";
const TYPE: &str =
    "<Type><v:Type>c:CatalogRef.Probe</v:Type><v:Type>c:DocumentRef.Probe</v:Type></Type>";
fn sample(ty: &str, extra: &str) -> TestDir {
    let dir = fixture(
        "",
        "",
        &format!(
            "<DefinedType>Root</DefinedType><Catalog>Probe</Catalog><Document>Probe</Document>{extra}"
        ),
    );
    write(
        &dir,
        "src/DefinedTypes/Root.xml",
        "DefinedType",
        "Root",
        ty,
        "",
    );
    for (kind, folder) in [("Catalog", "Catalogs"), ("Document", "Documents")] {
        write(
            &dir,
            &format!("src/{folder}/Probe.xml"),
            kind,
            "Probe",
            "<Synonym><v:item><v:lang>ru</v:lang><v:content>Цель</v:content></v:item><v:item><v:lang>en</v:lang><v:content>Target</v:content></v:item></Synonym>",
            "",
        );
    }
    dir
}
#[test]
fn defined_type_root_members_match_cli_tools_rpc_in_order() {
    let dir = sample(TYPE, "");
    let before = super::super::bytes(&dir.0);
    for lang in ["ru-RU", "en-US"] {
        let mut client = Client::new(lang);
        client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"defined-root","version":"1"},"locale":lang,"allowPropertyEdits":true}));
        let open = client.open(&dir.0);
        let cli = inspect(&dir, ID, lang, false);
        assert_eq!(cli, inspect(&dir, ID, lang, true));
        let req = || context(&open, json!({"objectId":ID}));
        let r = client.ok("metadata/properties", req());
        let p = property(&r, "Type");
        assert_eq!(p, property(&cli, "Type"));
        let items = p["presentation"]["items"].as_array().unwrap();
        assert_eq!(
            items
                .iter()
                .map(|x| x["target"].as_str())
                .collect::<Vec<_>>(),
            [Some("catalog:Probe"), Some("document:Probe")]
        );
        let mut expected = context(&open, cli["editing"].clone());
        expected["eventSequence"] = json!("0");
        assert_eq!(client.ok("metadata/propertyEditing", req()), expected);
        client.finish();
        assert_eq!(super::super::bytes(&dir.0), before);
    }
}
#[test]
fn defined_type_root_members_reject_malformed_and_ambiguous_owner() {
    for ty in [
        TYPE.replace("<Type>", "<Type unexpected='1'>"),
        TYPE.replace("CatalogRef.Probe", "CatalogRef.Probe "),
        TYPE.repeat(2),
        TYPE.replace("DocumentRef.Probe", "CatalogRef.Probe"),
    ] {
        let dir = sample(&ty, "");
        let r = read_sheet(&dir, ID);
        for f in r["properties"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|p| p["key"]["name"] == "Type")
        {
            assert_raw(f);
        }
    }
    let dir = sample(TYPE, "<DefinedType>root</DefinedType>");
    let r = read_sheet(&dir, ID);
    assert_raw(property(&r, "Type"));
}
#[test]
fn defined_type_root_members_recheck_live_target_and_registry() {
    let dir = sample(TYPE, "");
    let mut client = Client::new("en-US");
    client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"defined-root-fresh","version":"1"},"locale":"en-US","allowPropertyEdits":true}));
    let open = client.open(&dir.0);
    let req = || context(&open, json!({"objectId":ID}));
    assert_eq!(
        property(&client.ok("metadata/properties", req()), "Type")["presentation"]["items"][1]["target"],
        "document:Probe"
    );
    fs::write(dir.0.join("src/Documents/Probe.xml"), "<broken").unwrap();
    let r = client.ok("metadata/properties", req());
    assert_eq!(
        property(&r, "Type")["presentation"]["items"][0]["target"],
        "catalog:Probe"
    );
    assert!(
        property(&r, "Type")["presentation"]["items"][1]
            .get("target")
            .is_none()
    );
    assert_eq!(
        property(&r, "Type"),
        property(&inspect(&dir, ID, "en-US", true), "Type")
    );
    let cfg = dir.0.join("src/Configuration.xml");
    let xml = fs::read_to_string(&cfg)
        .unwrap()
        .replace("<DefinedType>Root</DefinedType>", "");
    fs::write(cfg, xml).unwrap();
    let r = client.ok("metadata/properties", req());
    assert_raw(property(&r, "Type"));
    client.finish();
}
