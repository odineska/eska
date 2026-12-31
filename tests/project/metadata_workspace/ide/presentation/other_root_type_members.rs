//! Other registered root type owners reuse canonical declaration validation.
use super::input_by_string::{fixture, write};
use super::{Client, TestDir, assert_raw, context, inspect, json, property, read_sheet};
use std::fs;
const ID: &[&str] = &[
    "constant:Owner",
    "session-parameter:Owner",
    "chart-of-characteristic-types:Owner",
];
const TYPE: &str = "<Type><v:Type>c:CatalogRef.Probe</v:Type></Type>";
const ALIAS: &str = "<Type><v:TypeSet>c:DefinedType.Probe</v:TypeSet></Type>";
fn sample(ty: &str, extra: &str) -> TestDir {
    let dir = fixture(
        "",
        "",
        &format!(
            "<Constant>Owner</Constant><SessionParameter>Owner</SessionParameter><ChartOfCharacteristicTypes>Owner</ChartOfCharacteristicTypes><Catalog>Probe</Catalog><DefinedType>Probe</DefinedType>{extra}"
        ),
    );
    for (kind, folder) in [
        ("Constant", "Constants"),
        ("SessionParameter", "SessionParameters"),
        ("ChartOfCharacteristicTypes", "ChartsOfCharacteristicTypes"),
    ] {
        write(
            &dir,
            &format!("src/{folder}/Owner.xml"),
            kind,
            "Owner",
            ty,
            "",
        );
    }
    for (kind, folder) in [("Catalog", "Catalogs"), ("DefinedType", "DefinedTypes")] {
        write(
            &dir,
            &format!("src/{folder}/Probe.xml"),
            kind,
            "Probe",
            "",
            "",
        );
    }
    dir
}
#[test]
fn other_root_type_members_are_equal_across_surfaces() {
    let dir = sample(TYPE, "");
    let before = super::super::bytes(&dir.0);
    for lang in ["ru-RU", "en-US"] {
        let mut client = Client::new(lang);
        client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"root-types","version":"1"},"locale":lang,"allowPropertyEdits":true}));
        let open = client.open(&dir.0);
        for id in ID {
            let cli = inspect(&dir, id, lang, false);
            assert_eq!(cli, inspect(&dir, id, lang, true));
            let req = || context(&open, json!({"objectId":id}));
            let r = client.ok("metadata/properties", req());
            assert_eq!(property(&r, "Type"), property(&cli, "Type"));
            assert_eq!(
                property(&r, "Type")["presentation"]["items"][0]["target"],
                "catalog:Probe"
            );
            let mut expected = context(&open, cli["editing"].clone());
            expected["eventSequence"] = json!("0");
            assert_eq!(client.ok("metadata/propertyEditing", req()), expected);
        }
        client.finish();
        assert_eq!(super::super::bytes(&dir.0), before);
    }
    let dir = sample(ALIAS, "");
    let r = read_sheet(&dir, ID[0]);
    assert_eq!(
        property(&r, "Type")["presentation"]["items"][0]["target"],
        "defined-type:Probe"
    );
    assert_eq!(
        property(&r, "Type"),
        property(&inspect(&dir, ID[0], "en-US", true), "Type")
    );
    // Other root type owners do not get an unverified TypeSet alias expansion.
    for id in &ID[1..] {
        assert_raw(property(&inspect(&dir, id, "en-US", false), "Type"));
    }
}
#[test]
fn other_root_type_members_reject_invalid_declaration() {
    for ty in [
        TYPE.replace("<Type>", "<Type unexpected='1'>"),
        TYPE.replace("CatalogRef.Probe", "CatalogRef.Probe "),
        TYPE.repeat(2),
    ] {
        let dir = sample(&ty, "");
        for id in ID {
            let r = read_sheet(&dir, id);
            for f in r["properties"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|p| p["key"]["name"] == "Type")
            {
                assert_raw(f);
            }
        }
    }
    let dir = sample(TYPE, "<Constant>owner</Constant>");
    assert_raw(property(&read_sheet(&dir, ID[0]), "Type"));
}
#[test]
fn other_root_type_members_recheck_targets() {
    let dir = sample(TYPE, "");
    let mut client = Client::new("en-US");
    client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"root-freshness","version":"1"},"locale":"en-US","allowPropertyEdits":true}));
    let open = client.open(&dir.0);
    for id in ID {
        let r = client.ok(
            "metadata/properties",
            context(&open, json!({"objectId":id})),
        );
        assert_eq!(
            property(&r, "Type")["presentation"]["items"][0]["target"],
            "catalog:Probe"
        );
    }
    fs::write(dir.0.join("src/Catalogs/Probe.xml"), "<broken").unwrap();
    for id in ID {
        let r = client.ok(
            "metadata/properties",
            context(&open, json!({"objectId":id})),
        );
        assert!(
            property(&r, "Type")["presentation"]["items"][0]
                .get("target")
                .is_none()
        );
        assert_eq!(
            property(&r, "Type"),
            property(&inspect(&dir, id, "en-US", true), "Type")
        );
    }
    client.finish();
}
