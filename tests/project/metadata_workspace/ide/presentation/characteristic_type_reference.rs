//! A named characteristic set links to its chart, not its expanded member types.
use super::input_by_string::{fixture, write};
use super::{Client, TestDir, assert_raw, context, inspect, json, property, read_sheet};
use std::fs;
const ID: &str = "catalog:Companies/attribute:Value";
const REG: &str = "information-register:Settings/resource:Value";
const TYPE: &str = "<Type><v:TypeSet>c:Characteristic.Probe</v:TypeSet></Type>";
fn child(kind: &str, ty: &str) -> String {
    format!(
        "<{kind} uuid='22222222-2222-4222-8222-222222222222'><Properties><Name>Value</Name>{ty}</Properties></{kind}>"
    )
}
fn sample(ty: &str, extra: &str) -> TestDir {
    let dir = fixture(
        "",
        &child("Attribute", ty),
        &format!(
            "<ChartOfCharacteristicTypes>Probe</ChartOfCharacteristicTypes><InformationRegister>Settings</InformationRegister>{extra}"
        ),
    );
    write(
        &dir,
        "src/InformationRegisters/Settings.xml",
        "InformationRegister",
        "Settings",
        "",
        &child("Resource", ty),
    );
    write(
        &dir,
        "src/ChartsOfCharacteristicTypes/Probe.xml",
        "ChartOfCharacteristicTypes",
        "Probe",
        "<Synonym><v:item><v:lang>ru</v:lang><v:content>Характеристики</v:content></v:item><v:item><v:lang>en</v:lang><v:content>Characteristics</v:content></v:item></Synonym><Type><v:Type>c:CatalogRef.Other</v:Type></Type>",
        "",
    );
    dir
}
#[test]
fn characteristic_type_reference_matches_cli_tools_rpc_without_expanding_definition() {
    let dir = sample(TYPE, "");
    let before = super::super::bytes(&dir.0);
    for lang in ["ru-RU", "en-US"] {
        let mut client = Client::new(lang);
        client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"characteristic-reference","version":"1"},"locale":lang,"allowPropertyEdits":true}));
        let open = client.open(&dir.0);
        for id in [ID, REG] {
            let cli = inspect(&dir, id, lang, false);
            assert_eq!(cli, inspect(&dir, id, lang, true));
            let req = || context(&open, json!({"objectId":id}));
            let r = client.ok("metadata/properties", req());
            let p = property(&r, "Type");
            assert_eq!(p, property(&cli, "Type"));
            let items = p["presentation"]["items"].as_array().unwrap();
            assert_eq!(items.len(), 1);
            assert_eq!(items[0]["target"], "chart-of-characteristic-types:Probe");
            assert_eq!(
                items[0]["caption"],
                json!({"ru-RU":"Характеристики","en-US":"Characteristics"})
            );
            assert!(
                items[0]["category"]["ru-RU"]
                    .as_str()
                    .unwrap()
                    .contains("характеристика")
            );
            assert!(
                items[0]["category"]["en-US"]
                    .as_str()
                    .unwrap()
                    .contains("characteristic")
            );
            let mut expected = context(&open, cli["editing"].clone());
            expected["eventSequence"] = json!("0");
            assert_eq!(client.ok("metadata/propertyEditing", req()), expected);
        }
        client.finish();
        assert_eq!(super::super::bytes(&dir.0), before);
    }
}
#[test]
fn characteristic_type_reference_rejects_invalid_or_ambiguous_declaration() {
    for ty in [
        TYPE.replace("<Type>", "<Type extra='1'>"),
        TYPE.replace("v:TypeSet>", "v:TypeSet extra='1'>")
            .replace("</v:TypeSet extra='1'>", "</v:TypeSet>"),
        TYPE.replace("Characteristic.Probe", "Characteristic.Probe "),
        TYPE.repeat(2),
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
    let dir = sample(
        TYPE,
        "<ChartOfCharacteristicTypes>probe</ChartOfCharacteristicTypes>",
    );
    assert!(
        property(&read_sheet(&dir, ID), "Type")["presentation"]["items"][0]
            .get("target")
            .is_none()
    );
    let direct_chart = sample(
        "<Type><v:Type>c:ChartOfCharacteristicTypesRef.Probe</v:Type></Type>",
        "",
    );
    let direct = read_sheet(&direct_chart, ID);
    let category = &property(&direct, "Type")["presentation"]["items"][0]["category"];
    assert!(category["ru-RU"].as_str().unwrap().contains("ссылка"));
    assert!(category["en-US"].as_str().unwrap().contains("reference"));
    let mixed = sample(
        "<Type><v:TypeSet>c:Characteristic.Probe</v:TypeSet><v:TypeSet>c:Characteristic.Probe</v:TypeSet></Type>",
        "",
    );
    assert_raw(property(&inspect(&mixed, ID, "en-US", false), "Type"));
    let dynamic = sample("<Type><v:TypeSet>c:CatalogRef</v:TypeSet></Type>", "");
    let rr = read_sheet(&dynamic, ID);
    assert!(
        property(&rr, "Type")["presentation"]["items"][0]
            .get("target")
            .is_none()
    );
    assert_raw(property(&inspect(&dynamic, ID, "en-US", false), "Type"));
}
#[test]
fn characteristic_type_reference_rechecks_live_target() {
    let dir = sample(TYPE, "");
    let mut client = Client::new("en-US");
    client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"characteristic-freshness","version":"1"},"locale":"en-US"}));
    let open = client.open(&dir.0);
    let req = || context(&open, json!({"objectId":ID}));
    assert_eq!(
        property(&client.ok("metadata/properties", req()), "Type")["presentation"]["items"][0]["target"],
        "chart-of-characteristic-types:Probe"
    );
    fs::write(
        dir.0.join("src/ChartsOfCharacteristicTypes/Probe.xml"),
        "<broken",
    )
    .unwrap();
    let res = client.ok("metadata/properties", req());
    assert!(
        property(&res, "Type")["presentation"]["items"][0]
            .get("target")
            .is_none()
    );
    assert_eq!(
        property(&res, "Type"),
        property(&inspect(&dir, ID, "en-US", true), "Type")
    );
    client.finish();
}
