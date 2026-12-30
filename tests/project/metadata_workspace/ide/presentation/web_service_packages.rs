//! Exact package selector rows distinguish XDTO metadata from string namespace URIs.
use super::input_by_string::{fixture, write};
use super::{Client, TestDir, assert_raw, context, inspect, json, property, read_sheet};
use serde_json::Value;
use std::fs;
const ID: &str = "web-service:Service";
const FILE: &str = "src/XDTOPackages/Package.xml";
const TARGET: &str = "xdto-package:Package";
const DECL: &str = "<WebService>Service</WebService><XDTOPackage>Package</XDTOPackage>";
fn row(raw: &str, ty: &str) -> String {
    format!(
        "<r:Item><r:Presentation/><r:CheckState>0</r:CheckState><r:Value t:type='{ty}'>{raw}</r:Value></r:Item>"
    )
}
fn list(rows: &[String]) -> String {
    format!("<XDTOPackages>{}</XDTOPackages>", rows.join(""))
}
fn sample(properties: &str, declarations: &str) -> TestDir {
    let dir = fixture("", "", declarations);
    write(
        &dir,
        "src/WebServices/Service.xml",
        "WebService",
        "Service",
        properties,
        "",
    );
    write(
        &dir,
        FILE,
        "XDTOPackage",
        "Package",
        "<Synonym><v:item><v:lang>ru</v:lang><v:content>Пакет</v:content></v:item><v:item><v:lang>en</v:lang><v:content>Package label</v:content></v:item></Synonym>",
        "",
    );
    dir
}
fn values(v: &Value) -> Vec<&Value> {
    property(v, "XDTOPackages")["value"]["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| &row["value"]["fields"][2])
        .collect()
}
#[test]
fn web_service_packages_match_cli_tools_rpc_without_models() {
    let props = list(&[
        row("XDTOPackage.Package", "r:MDObjectRef"),
        row("XDTOPackage.Package", "s:string"),
        row("http://v8.1c.ru/8.1/data/core", "s:string"),
        row("XDTOPackage.Missing", "r:MDObjectRef"),
    ]);
    let dir = sample(&props, DECL);
    let before = super::super::bytes(&dir.0);
    for lang in ["ru-RU", "en-US"] {
        let c = inspect(&dir, ID, lang, false);
        assert_eq!(inspect(&dir, ID, lang, true), c);
        let mut client = Client::new(lang);
        client.ok("initialize", json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"xdto-web-service","version":"1"},"locale":lang,"allowPropertyEdits":true}));
        let open = client.open(&dir.0);
        let req = || context(&open, json!({"objectId":ID}));
        let r = client.ok("metadata/properties", req());
        assert_eq!(property(&r, "XDTOPackages"), property(&c, "XDTOPackages"));
        let v = values(&r);
        assert_eq!(v[0]["presentation"]["target"], TARGET);
        assert_eq!(
            v[0]["presentation"]["caption"],
            json!({"ru-RU":"Пакет","en-US":"Package label"})
        );
        assert_raw(v[1]);
        assert_raw(v[2]);
        assert_eq!(v[3]["presentation"]["status"], "missing");
        assert!(v[3]["presentation"].get("target").is_none());
        let reveal = client.ok(
            "metadata/reveal",
            context(&open, json!({"objectId":TARGET})),
        );
        assert_eq!(
            reveal["ancestry"].as_array().unwrap().last().unwrap()["objectId"],
            TARGET
        );
        let mut expected = context(&open, c["editing"].clone());
        expected["eventSequence"] = json!("0");
        assert_eq!(client.ok("metadata/propertyEditing", req()), expected);
        client.finish();
        assert_eq!(super::super::bytes(&dir.0), before);
    }
}
#[test]
fn web_service_packages_reject_malformed_or_wrong_kind_rows() {
    let good = row("XDTOPackage.Package", "r:MDObjectRef");
    for invalid in [
        row("Catalog.Companies", "r:MDObjectRef"),
        row("XDTOPackage.Package ", "r:MDObjectRef"),
        good.replace("<r:Value ", "<r:Value xmlns:r='urn:wrong' "),
        good.replace("r:MDObjectRef", "s:MDObjectRef"),
        good.replace("<r:CheckState>0", "<r:CheckState>1"),
        good.replace(
            "<r:Presentation/>",
            "<r:Presentation>Custom</r:Presentation>",
        ),
        good.replace("<r:Item>", "<r:Item unexpected='1'>"),
    ] {
        let dir = sample(&list(&[invalid]), DECL);
        let r = read_sheet(&dir, ID);
        assert_raw(property(&r, "XDTOPackages"));
        assert_eq!(
            inspect(&dir, ID, "en-US", true)["properties"],
            r["properties"]
        );
    }
    for props in [
        list(std::slice::from_ref(&good)).repeat(2),
        list(std::slice::from_ref(&good))
            .replace("<XDTOPackages>", "<XDTOPackages unexpected='1'>"),
    ] {
        let dir = sample(&props, DECL);
        let r = read_sheet(&dir, ID);
        for field in r["properties"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|p| p["key"]["name"] == "XDTOPackages")
        {
            assert_raw(field);
        }
    }
}
#[test]
fn web_service_packages_recheck_target_declaration_and_descriptor() {
    let props = list(&[row("XDTOPackage.Package", "r:MDObjectRef")]);
    for declarations in [
        "<WebService>Service</WebService>",
        "<WebService>Service</WebService><XDTOPackage>Package</XDTOPackage><XDTOPackage>package</XDTOPackage>",
    ] {
        let dir = sample(&props, declarations);
        let r = read_sheet(&dir, ID);
        assert!(values(&r)[0]["presentation"].get("target").is_none());
    }
    let dir = sample(&props, DECL);
    let mut client = Client::new("en-US");
    client.ok("initialize", json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"xdto-freshness","version":"1"},"locale":"en-US"}));
    let open = client.open(&dir.0);
    let req = || context(&open, json!({"objectId":ID}));
    assert_eq!(
        values(&client.ok("metadata/properties", req()))[0]["presentation"]["target"],
        TARGET
    );
    fs::write(dir.0.join(FILE), "<broken").unwrap();
    let result = client.ok("metadata/properties", req());
    assert!(values(&result)[0]["presentation"].get("target").is_none());
    client.finish();
}
