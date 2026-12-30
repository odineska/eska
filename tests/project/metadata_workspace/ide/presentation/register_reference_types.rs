//! Direct register field references share the checked owner and target contract.
use super::input_by_string::{fixture, write};
use super::{Client, TestDir, assert_raw, context, inspect, json, property, read_sheet};
use std::fs;

const ID: &str = "information-register:Stocks/dimension:Link";
const TYPE: &str = "<Type><v:Type>c:CatalogRef.Probe</v:Type></Type>";
const PROFILES: &[(&str, &str, &str, &[&str])] = &[
    (
        "InformationRegister",
        "InformationRegisters",
        "information-register",
        &["Dimension", "Resource", "Attribute"],
    ),
    (
        "AccumulationRegister",
        "AccumulationRegisters",
        "accumulation-register",
        &["Dimension", "Attribute"],
    ),
    (
        "AccountingRegister",
        "AccountingRegisters",
        "accounting-register",
        &["Dimension", "Attribute"],
    ),
];
fn child(kind: &str, ty: &str) -> String {
    format!(
        "<{kind} uuid='22222222-2222-4222-8222-222222222222'><Properties><Name>Link</Name>{ty}</Properties></{kind}>"
    )
}
fn sample(ty: &str, extra: &str) -> TestDir {
    let dir = fixture(
        "",
        "",
        &format!(
            "<Catalog>Probe</Catalog><InformationRegister>Stocks</InformationRegister><AccumulationRegister>Stocks</AccumulationRegister><AccountingRegister>Stocks</AccountingRegister>{extra}"
        ),
    );
    for (tag, folder, _, fields) in PROFILES {
        let list: String = fields.iter().map(|kind| child(kind, ty)).collect();
        write(
            &dir,
            &format!("src/{folder}/Stocks.xml"),
            tag,
            "Stocks",
            "",
            &list,
        );
    }
    write(
        &dir,
        "src/Catalogs/Probe.xml",
        "Catalog",
        "Probe",
        "<Synonym><v:item><v:lang>ru</v:lang><v:content>Цель</v:content></v:item><v:item><v:lang>en</v:lang><v:content>Target</v:content></v:item></Synonym>",
        "",
    );
    dir
}

#[test]
fn register_reference_types_match_cli_tools_rpc_for_seven_observed_profiles() {
    let dir = sample(TYPE, "");
    let before = super::super::bytes(&dir.0);
    for lang in ["ru-RU", "en-US"] {
        let mut client = Client::new(lang);
        client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"register-type-link","version":"1"},"locale":lang,"allowPropertyEdits":true}));
        let open = client.open(&dir.0);
        for (_, _, kind, fields) in PROFILES {
            for field in *fields {
                let id = format!("{kind}:Stocks/{}:Link", field.to_ascii_lowercase());
                let cli = inspect(&dir, &id, lang, false);
                assert_eq!(cli, inspect(&dir, &id, lang, true));
                let req = || context(&open, json!({"objectId":id}));
                let rpc = client.ok("metadata/properties", req());
                let p = property(&rpc, "Type");
                assert_eq!(p, property(&cli, "Type"));
                assert_eq!(p["presentation"]["items"][0]["target"], "catalog:Probe");
                assert_eq!(
                    p["presentation"]["items"][0]["caption"],
                    json!({"ru-RU":"Цель","en-US":"Target"})
                );
                let mut expected = context(&open, cli["editing"].clone());
                expected["eventSequence"] = json!("0");
                assert_eq!(client.ok("metadata/propertyEditing", req()), expected);
            }
        }
        client.finish();
        assert_eq!(super::super::bytes(&dir.0), before);
    }
}

#[test]
fn register_reference_types_reject_invalid_descriptor_and_field() {
    for ty in [
        TYPE.replace("<Type>", "<Type invalid='1'>"),
        TYPE.repeat(2),
        TYPE.replace("CatalogRef.Probe", "CatalogRef.Probe "),
    ] {
        let dir = sample(&ty, "");
        let rpc = read_sheet(&dir, ID);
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
            inspect(&dir, ID, "en-US", true)["properties"]
        );
    }
    let dir = sample(TYPE, "<Catalog>probe</Catalog>");
    assert!(
        property(&read_sheet(&dir, ID), "Type")["presentation"]["items"][0]
            .get("target")
            .is_none()
    );
}

#[test]
fn register_reference_types_recheck_declared_target_and_owner() {
    let dir = sample(TYPE, "");
    let mut client = Client::new("en-US");
    client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"register-type-freshness","version":"1"},"locale":"en-US"}));
    let open = client.open(&dir.0);
    let req = || context(&open, json!({"objectId":ID}));
    assert_eq!(
        property(&client.ok("metadata/properties", req()), "Type")["presentation"]["items"][0]["target"],
        "catalog:Probe"
    );
    fs::write(dir.0.join("src/Catalogs/Probe.xml"), "<broken").unwrap();
    assert!(
        property(&client.ok("metadata/properties", req()), "Type")["presentation"]["items"][0]
            .get("target")
            .is_none()
    );
    client.finish();
    // The source's exact identity must still be registered: stale or duplicate owner names do not resolve.
    let dir = sample(TYPE, "<InformationRegister>stocks</InformationRegister>");
    assert!(
        property(&read_sheet(&dir, ID), "Type")["presentation"]["items"][0]
            .get("target")
            .is_none()
    );
}
