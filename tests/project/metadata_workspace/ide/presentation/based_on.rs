//! The explicit input list is not the inverse or a transitive closure.
use super::{
    Client, TestDir, assert_raw, context, descriptor, inspect, json, property, read_sheet,
};
use serde_json::Value;
use std::fs;

const INVOICE: &str = "document:Invoice";
const OWNER: &str = "src/Documents/Invoice.xml";
fn row(raw: &str) -> String {
    format!("<r:Item t:type='r:MDObjectRef'>{raw}</r:Item>")
}
fn list(prop: &str, refs: &[&str]) -> String {
    format!(
        "<{prop}>{}</{prop}>",
        refs.iter().map(|value| row(value)).collect::<String>()
    )
}
fn fixture(invoice: &str, catalog: &str, process: &str, extra: &str) -> TestDir {
    let dir = TestDir::new();
    fs::write(
        dir.0.join("eska.toml"),
        "[project]\ntype='configuration'\n[build]\nplatform_version='8.3.27.2342'\n",
    )
    .unwrap();
    let declarations = format!(
        "<Document>Order</Document><Document>Invoice</Document><Document>Shipment</Document><Catalog>Companies</Catalog><Catalog>Other</Catalog><BusinessProcess>Dispatch</BusinessProcess><Task>Assignment</Task><InformationRegister>Ledger</InformationRegister>{extra}"
    );
    for (file, xml) in [
        (
            "src/Configuration.xml",
            descriptor("Configuration", "Sample", "", &declarations),
        ),
        (
            "src/Documents/Order.xml",
            descriptor(
                "Document",
                "Order",
                "<BasedOn/>",
                "<Attribute uuid='22222222-2222-4222-8222-222222222222'><Properties><Name>Code</Name></Properties></Attribute>",
            ),
        ),
        (OWNER, descriptor("Document", "Invoice", invoice, "")),
        (
            "src/Documents/Shipment.xml",
            descriptor(
                "Document",
                "Shipment",
                &list("BasedOn", &["Document.Invoice"]),
                "",
            ),
        ),
        (
            "src/Catalogs/Companies.xml",
            descriptor("Catalog", "Companies", catalog, ""),
        ),
        (
            "src/Catalogs/Other.xml",
            descriptor(
                "Catalog",
                "Other",
                "<Synonym><v:item><v:lang>ru</v:lang><v:content>Другой</v:content></v:item><v:item><v:lang>en</v:lang><v:content>Other catalog</v:content></v:item></Synonym>",
                "",
            ),
        ),
        (
            "src/BusinessProcesses/Dispatch.xml",
            descriptor("BusinessProcess", "Dispatch", process, ""),
        ),
        (
            "src/Tasks/Assignment.xml",
            descriptor("Task", "Assignment", "", ""),
        ),
        (
            "src/InformationRegisters/Ledger.xml",
            descriptor("InformationRegister", "Ledger", "", ""),
        ),
    ] {
        let p = dir.0.join(file);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(
            p,
            xml.replacen("<MetaDataObject ", "<MetaDataObject version='2.20' ", 1),
        )
        .unwrap();
    }
    dir
}
fn targets(value: &Value, name: &str) -> Vec<String> {
    property(value, name)["value"]["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["presentation"]["target"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn direct_inputs_are_not_inverse_or_transitive_and_match_all_interfaces() {
    let based_on = list("BasedOn", &["Document.Order", "Catalog.Other"]);
    let records = list("RegisterRecords", &["InformationRegister.Ledger"]);
    let dir = fixture(
        &format!("{based_on}{records}"),
        &list("BasedOn", &["Catalog.Other", "Document.Order"]),
        &list("BasedOn", &["Catalog.Companies", "Task.Assignment"]),
        "",
    );
    let before = super::super::bytes(&dir.0);
    let cases = [
        (INVOICE, &["document:Order", "catalog:Other"][..]),
        ("document:Shipment", &["document:Invoice"][..]),
        (
            "catalog:Companies",
            &["catalog:Other", "document:Order"][..],
        ),
        (
            "business-process:Dispatch",
            &["catalog:Companies", "task:Assignment"][..],
        ),
    ];
    for lang in ["ru-RU", "en-US"] {
        let mut client = Client::new(lang);
        client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"based-on","version":"1"},"locale":lang,"allowPropertyEdits":true}));
        let open = client.open(&dir.0);
        for (id, expected) in cases {
            let c = inspect(&dir, id, lang, false);
            assert_eq!(inspect(&dir, id, lang, true), c);
            let request = || context(&open, json!({"objectId":id}));
            let r = client.ok("metadata/properties", request());
            assert_eq!(property(&r, "BasedOn"), property(&c, "BasedOn"));
            assert_eq!(targets(&r, "BasedOn"), expected);
            if id == INVOICE {
                assert_eq!(
                    targets(&r, "RegisterRecords"),
                    ["information-register:Ledger"]
                );
                let field = property(&r, "BasedOn");
                let range: std::ops::Range<usize> =
                    serde_json::from_value(field["range"].clone()).unwrap();
                assert_eq!(
                    &fs::read_to_string(dir.0.join(OWNER)).unwrap()[range],
                    based_on
                );
                assert_eq!(
                    field["value"]["fields"][1]["presentation"]["caption"],
                    json!({"ru-RU":"Другой","en-US":"Other catalog"})
                );
            }
            for target in expected {
                let reveal = client.ok(
                    "metadata/reveal",
                    context(&open, json!({"objectId":target})),
                );
                assert_eq!(
                    reveal["ancestry"].as_array().unwrap().last().unwrap()["objectId"],
                    *target
                );
            }
            let edit = client.ok("metadata/propertyEditing", request());
            let mut expected = context(&open, c["editing"].clone());
            expected["eventSequence"] = json!("0");
            assert_eq!(edit, expected);
        }
        let empty = client.ok(
            "metadata/properties",
            context(&open, json!({"objectId":"document:Order"})),
        );
        assert_raw(property(&empty, "BasedOn"));
        client.finish();
        assert_eq!(super::super::bytes(&dir.0), before);
    }
}

#[test]
fn invalid_input_domains_and_shapes_stay_raw() {
    let valid = row("Document.Order");
    for props in [
        list("BasedOn", &["Task.Assignment"]),
        list("BasedOn", &["Document.Order.Attribute.Code"]),
        list("BasedOn", &["Document.Order", "Document.order"]),
        format!("<BasedOn>{valid}</BasedOn><BasedOn/>"),
        format!("<Wrapper><BasedOn>{valid}</BasedOn></Wrapper>"),
        format!("<BasedOn custom='1'>{valid}</BasedOn>"),
        format!("<BasedOn xmlns='urn:foreign'>{valid}</BasedOn>"),
        format!("<BasedOn>{}</BasedOn>", valid.replace("r:Item", "r:Object")),
        format!(
            "<BasedOn>{}</BasedOn>",
            valid.replace("r:MDObjectRef", " r:MDObjectRef ")
        ),
        format!("<BasedOn>{valid}{}</BasedOn>", "<r:Item/>".repeat(1024)),
    ] {
        let dir = fixture(&props, "", "", "");
        for p in read_sheet(&dir, INVOICE)["properties"].as_array().unwrap() {
            assert_raw(p);
        }
        let c = inspect(&dir, INVOICE, "en-US", false);
        assert_eq!(inspect(&dir, INVOICE, "en-US", true), c);
    }
    let dir = fixture(
        "<BasedOn/>",
        &list("BasedOn", &["Task.Assignment"]),
        &list("BasedOn", &["Document.Order"]),
        "",
    );
    assert_raw(property(&read_sheet(&dir, "catalog:Companies"), "BasedOn"));
    assert_raw(property(
        &read_sheet(&dir, "business-process:Dispatch"),
        "BasedOn",
    ));
}

#[test]
fn ambiguous_unregistered_broken_and_extension_sources_do_not_navigate() {
    let list = list("BasedOn", &["Document.Order"]);
    let dir = fixture(&list, "", "", "<Document>order</Document>");
    let sheet = read_sheet(&dir, INVOICE);
    let r = &property(&sheet, "BasedOn")["value"]["fields"][0];
    assert_eq!(r["presentation"]["status"], "unavailable");
    assert!(r["presentation"].get("target").is_none());
    let dir = fixture(&list, "", "", "");
    fs::write(dir.0.join("src/Documents/Order.xml"), "<broken").unwrap();
    let sheet = read_sheet(&dir, INVOICE);
    let r = &property(&sheet, "BasedOn")["value"]["fields"][0];
    assert_eq!(r["presentation"]["status"], "unavailable");
    assert!(r["presentation"].get("target").is_none());
    let dir = fixture(&list, "", "", "");
    let root = dir.0.join("src/Configuration.xml");
    let bytes = fs::read_to_string(&root)
        .unwrap()
        .replace("<Document>Order</Document>", "");
    fs::write(root, bytes).unwrap();
    let sheet = read_sheet(&dir, INVOICE);
    let r = &property(&sheet, "BasedOn")["value"]["fields"][0];
    assert_eq!(r["presentation"]["status"], "missing");
    assert!(r["presentation"].get("target").is_none());
    let dir = fixture(&list, "", "", "");
    super::make_extension(&dir);
    assert_raw(property(&read_sheet(&dir, INVOICE), "BasedOn"));
}
