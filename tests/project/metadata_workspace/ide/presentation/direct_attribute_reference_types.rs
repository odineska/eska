//! Only exact single reference types in own catalog/document fields get a checked target.
use super::input_by_string::{fixture, write};
use super::{Client, TestDir, assert_raw, context, inspect, json, property, read_sheet};
use std::fs;
const FAMILIES: &[(&str, &str, &str)] = &[
    ("Catalog", "Catalogs", "catalog"),
    ("Document", "Documents", "document"),
    ("Enum", "Enums", "enum"),
    ("ChartOfAccounts", "ChartsOfAccounts", "chart-of-accounts"),
    (
        "ChartOfCharacteristicTypes",
        "ChartsOfCharacteristicTypes",
        "chart-of-characteristic-types",
    ),
    (
        "ChartOfCalculationTypes",
        "ChartsOfCalculationTypes",
        "chart-of-calculation-types",
    ),
    ("ExchangePlan", "ExchangePlans", "exchange-plan"),
    ("BusinessProcess", "BusinessProcesses", "business-process"),
    ("Task", "Tasks", "task"),
];
const ID: &str = "catalog:Companies/attribute:Ref0";
const TYPE: &str = "<Type><v:Type>c:CatalogRef.Probe</v:Type></Type>";
fn attribute(name: &str, ty: &str) -> String {
    format!(
        "<Attribute uuid='22222222-2222-4222-8222-222222222222'><Properties><Name>{name}</Name>{ty}</Properties></Attribute>"
    )
}
fn sample(first: &str, extra: &str) -> TestDir {
    use std::fmt::Write;
    let mut decl = String::from("<Document>Sale</Document>");
    let mut attrs = String::new();
    for (i, (kind, _, _)) in FAMILIES.iter().enumerate() {
        write!(decl, "<{kind}>Probe</{kind}>").unwrap();
        let ty = if i == 0 {
            first.to_owned()
        } else {
            format!("<Type><v:Type>c:{kind}Ref.Probe</v:Type></Type>")
        };
        attrs.push_str(&attribute(&format!("Ref{i}"), &ty));
    }
    decl.push_str(extra);
    let dir = fixture("", &attrs, &decl);
    write(
        &dir,
        "src/Documents/Sale.xml",
        "Document",
        "Sale",
        "",
        &format!(
            "<TabularSection uuid='33333333-3333-4333-8333-333333333333'><Properties><Name>Rows</Name></Properties><ChildObjects>{attrs}</ChildObjects></TabularSection>"
        ),
    );
    for (kind, folder, _) in FAMILIES {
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
fn direct_attribute_reference_types_match_cli_tools_rpc_for_all_nine_families() {
    let dir = sample(TYPE, "");
    let before = super::super::bytes(&dir.0);
    for lang in ["ru-RU", "en-US"] {
        let mut client = Client::new(lang);
        client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"direct-type-link","version":"1"},"locale":lang,"allowPropertyEdits":true}));
        let open = client.open(&dir.0);
        for (i, (_, _, kind)) in FAMILIES.iter().enumerate() {
            for owner in ["catalog:Companies", "document:Sale/tabular-section:Rows"] {
                let id = format!("{owner}/attribute:Ref{i}");
                let c = inspect(&dir, &id, lang, false);
                assert_eq!(inspect(&dir, &id, lang, true), c);
                let req = || context(&open, json!({"objectId":id}));
                let r = client.ok("metadata/properties", req());
                let p = property(&r, "Type");
                assert_eq!(p, property(&c, "Type"));
                let item = &p["presentation"]["items"][0];
                assert_eq!(item["target"], format!("{kind}:Probe"));
                assert_eq!(item["caption"], json!({"ru-RU":"Цель","en-US":"Target"}));
                let mut expected = context(&open, c["editing"].clone());
                expected["eventSequence"] = json!("0");
                assert_eq!(client.ok("metadata/propertyEditing", req()), expected);
            }
        }
        client.finish();
        assert_eq!(super::super::bytes(&dir.0), before);
    }
}
#[test]
fn direct_attribute_reference_types_reject_ambiguous_or_malformed_reference() {
    for ty in [
        TYPE.replace("<Type>", "<Type unexpected='1'>"),
        TYPE.replace("v:Type>", "v:Type unexpected='1'>")
            .replace("</v:Type unexpected='1'>", "</v:Type>"),
        TYPE.replace("CatalogRef.Probe", "CatalogRef.Probe "),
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
        assert_eq!(
            inspect(&dir, ID, "en-US", true)["properties"],
            r["properties"]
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
fn direct_attribute_reference_types_recheck_target_after_external_change() {
    let dir = sample(TYPE, "");
    let mut client = Client::new("en-US");
    client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"type-freshness","version":"1"},"locale":"en-US"}));
    let open = client.open(&dir.0);
    let req = || context(&open, json!({"objectId":ID}));
    assert_eq!(
        property(&client.ok("metadata/properties", req()), "Type")["presentation"]["items"][0]["target"],
        "catalog:Probe"
    );
    fs::write(dir.0.join("src/Catalogs/Probe.xml"), "<broken").unwrap();
    let r = client.ok("metadata/properties", req());
    assert!(
        property(&r, "Type")["presentation"]["items"][0]
            .get("target")
            .is_none()
    );
    client.finish();
}
