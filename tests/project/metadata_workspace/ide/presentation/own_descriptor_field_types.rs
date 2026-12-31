//! Explicit named types in own report/processor, chart, exchange and process fields.
use super::input_by_string::{fixture, write};
use super::{Client, TestDir, assert_raw, context, inspect, json, property, read_sheet};
use std::fs;
const TYPE: &str = "<Type><v:Type>c:CatalogRef.Probe</v:Type></Type>";
const OWNERS: &[(&str, &str, bool)] = &[
    ("Report", "Reports", true),
    ("DataProcessor", "DataProcessors", true),
    ("BusinessProcess", "BusinessProcesses", true),
    ("ExchangePlan", "ExchangePlans", true),
    ("ChartOfAccounts", "ChartsOfAccounts", true),
    ("ChartOfCalculationTypes", "ChartsOfCalculationTypes", true),
    (
        "ChartOfCharacteristicTypes",
        "ChartsOfCharacteristicTypes",
        true,
    ),
    ("Task", "Tasks", false),
];
const IDS: &[&str] = &[
    "report:Owner/attribute:Value",
    "report:Owner/tabular-section:Rows/attribute:Value",
    "data-processor:Owner/attribute:Value",
    "data-processor:Owner/tabular-section:Rows/attribute:Value",
    "business-process:Owner/attribute:Value",
    "business-process:Owner/tabular-section:Rows/attribute:Value",
    "exchange-plan:Owner/attribute:Value",
    "exchange-plan:Owner/tabular-section:Rows/attribute:Value",
    "chart-of-accounts:Owner/attribute:Value",
    "chart-of-accounts:Owner/tabular-section:Rows/attribute:Value",
    "chart-of-calculation-types:Owner/attribute:Value",
    "chart-of-calculation-types:Owner/tabular-section:Rows/attribute:Value",
    "chart-of-characteristic-types:Owner/attribute:Value",
    "chart-of-characteristic-types:Owner/tabular-section:Rows/attribute:Value",
    "task:Owner/attribute:Value",
];
fn attribute(ty: &str, uuid: &str) -> String {
    format!("<Attribute uuid='{uuid}'><Properties><Name>Value</Name>{ty}</Properties></Attribute>")
}
fn sample(ty: &str, extra: &str) -> TestDir {
    use std::fmt::Write as _;
    let mut declarations = format!(
        "<Catalog>Probe</Catalog><DefinedType>Probe</DefinedType><ChartOfCharacteristicTypes>Probe</ChartOfCharacteristicTypes>{extra}"
    );
    for (kind, _, _) in OWNERS {
        write!(declarations, "<{kind}>Owner</{kind}>").unwrap();
    }
    let dir = fixture("", "", &declarations);
    for (kind, folder, has_tabular) in OWNERS {
        let mut children = attribute(ty, "22222222-2222-4222-8222-222222222222");
        if *has_tabular {
            let tabular = attribute(ty, "44444444-4444-4444-8444-444444444444");
            write!(children, "<TabularSection uuid='33333333-3333-4333-8333-333333333333'><Properties><Name>Rows</Name></Properties><ChildObjects>{tabular}</ChildObjects></TabularSection>").unwrap();
        }
        write(
            &dir,
            &format!("src/{folder}/Owner.xml"),
            kind,
            "Owner",
            "",
            &children,
        );
    }
    for (kind, folder) in [
        ("Catalog", "Catalogs"),
        ("DefinedType", "DefinedTypes"),
        ("ChartOfCharacteristicTypes", "ChartsOfCharacteristicTypes"),
    ] {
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
fn own_descriptor_field_types_match_all_surfaces_and_shapes() {
    let profiles = [
        (TYPE, vec![Some("catalog:Probe")]),
        (
            "<Type><v:Type>c:CatalogRef.Probe</v:Type><v:Type>c:CatalogRef.Other</v:Type></Type>",
            vec![Some("catalog:Probe"), Some("catalog:Other")],
        ),
        (
            "<Type><v:TypeSet>c:DefinedType.Probe</v:TypeSet></Type>",
            vec![Some("defined-type:Probe")],
        ),
        (
            "<Type><v:TypeSet>c:Characteristic.Probe</v:TypeSet></Type>",
            vec![Some("chart-of-characteristic-types:Probe")],
        ),
    ];
    for (ty, targets) in profiles {
        let dir = sample(ty, "");
        let before = super::super::bytes(&dir.0);
        for lang in ["ru-RU", "en-US"] {
            let mut client = Client::new(lang);
            client.ok("initialize", json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"report-types","version":"1"},"locale":lang,"allowPropertyEdits":true}));
            let open = client.open(&dir.0);
            for id in IDS {
                let cli = inspect(&dir, id, lang, false);
                assert_eq!(cli, inspect(&dir, id, lang, true));
                let req = || context(&open, json!({"objectId":id}));
                let r = client.ok("metadata/properties", req());
                let p = property(&r, "Type");
                assert_eq!(p, property(&cli, "Type"), "{id}");
                let items = p["presentation"]["items"].as_array().unwrap();
                assert_eq!(
                    items
                        .iter()
                        .map(|x| x["target"].as_str())
                        .collect::<Vec<_>>(),
                    targets
                );
                let mut expected = context(&open, cli["editing"].clone());
                expected["eventSequence"] = json!("0");
                assert_eq!(client.ok("metadata/propertyEditing", req()), expected);
            }
            client.finish();
            assert_eq!(super::super::bytes(&dir.0), before);
        }
    }
}
#[test]
fn own_descriptor_field_types_reject_malformed_or_ambiguous_reference() {
    for ty in [
        TYPE.replace("<Type>", "<Type unexpected='1'>"),
        TYPE.replace("CatalogRef.Probe", "CatalogRef.Probe "),
        TYPE.repeat(2),
    ] {
        let dir = sample(&ty, "");
        for id in IDS {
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
    let dir = sample(TYPE, "<Catalog>probe</Catalog>");
    for id in IDS {
        assert!(
            property(&read_sheet(&dir, id), "Type")["presentation"]["items"][0]
                .get("target")
                .is_none()
        );
    }
}
#[test]
fn own_descriptor_field_types_recheck_live_target() {
    let dir = sample(TYPE, "");
    let mut client = Client::new("en-US");
    client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"report-freshness","version":"1"},"locale":"en-US","allowPropertyEdits":true}));
    let open = client.open(&dir.0);
    for id in IDS {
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
    for id in IDS {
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

#[test]
fn accumulation_resource_named_defined_type_is_checked_without_writer_change() {
    let dir = fixture(
        "",
        "",
        "<AccumulationRegister>Totals</AccumulationRegister><DefinedType>Numeric</DefinedType>",
    );
    write(
        &dir,
        "src/DefinedTypes/Numeric.xml",
        "DefinedType",
        "Numeric",
        "",
        "",
    );
    let ty = "<Resource uuid='22222222-2222-4222-8222-222222222222'><Properties><Name>Amount</Name><Type><v:TypeSet>c:DefinedType.Numeric</v:TypeSet></Type></Properties></Resource>";
    write(
        &dir,
        "src/AccumulationRegisters/Totals.xml",
        "AccumulationRegister",
        "Totals",
        "",
        ty,
    );
    let id = "accumulation-register:Totals/resource:Amount";
    let before = super::super::bytes(&dir.0);
    for lang in ["ru-RU", "en-US"] {
        let mut client = Client::new(lang);
        client.ok("initialize", json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"accum-resource","version":"1"},"locale":lang,"allowPropertyEdits":true}));
        let open = client.open(&dir.0);
        let cli = inspect(&dir, id, lang, false);
        assert_eq!(cli, inspect(&dir, id, lang, true));
        let req = || context(&open, json!({"objectId":id}));
        let r = client.ok("metadata/properties", req());
        assert_eq!(property(&r, "Type"), property(&cli, "Type"));
        assert_eq!(
            property(&r, "Type")["presentation"]["items"][0]["target"],
            "defined-type:Numeric"
        );
        let mut expected = context(&open, cli["editing"].clone());
        expected["eventSequence"] = json!("0");
        assert_eq!(client.ok("metadata/propertyEditing", req()), expected);
        client.finish();
    }
    assert_eq!(super::super::bytes(&dir.0), before);
}
