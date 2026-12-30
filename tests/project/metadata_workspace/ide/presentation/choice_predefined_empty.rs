//! Saved choice references reuse exact predefined identity and empty literal semantics.
use super::predefined_fill_navigation::{item, sample};
use super::{Client, assert_raw, context, inspect, json, property, read_sheet};
use serde_json::Value;
const CURRENT: &str = "catalog:Companies/attribute:State";
const RAW: &str = "Catalog.Other.Active";
const TARGET: &str = "catalog:Other/predefined-item:Active";
const EMPTY: &str = "Catalog.Other.EmptyRef";
fn scalar(name: &str, raw: &str) -> String {
    format!("<a:item name='{name}'><a:value t:type='r:DesignTimeRef'>{raw}</a:value></a:item>")
}
fn array(name: &str, alias: &str, vals: &[&str]) -> String {
    let mut items = String::new();
    for raw in vals {
        items.push_str("<v:Value t:type='r:DesignTimeRef'>");
        items.push_str(raw);
        items.push_str("</v:Value>");
    }
    format!("<a:item name='{name}'><a:value t:type='{alias}:FixedArray'>{items}</a:value></a:item>")
}
fn list(rows: &str) -> String {
    format!(
        "<ChoiceParameters xmlns:a='http://v8.1c.ru/8.2/managed-application/core' xmlns:renamed='http://v8.1c.ru/8.1/data/core' xmlns:bad='urn:bad'>{rows}</ChoiceParameters>"
    )
}
fn data(v: &Value, row: usize, element: Option<usize>) -> &Value {
    let val = &property(v, "ChoiceParameters")["value"]["fields"][row]["value"]["fields"][0];
    element.map_or(val, |i| &val["value"]["fields"][i])
}
#[test]
fn scalar_and_array_named_and_empty_values_match_all_transports() {
    let account = "ChartOfAccounts.Ledger.Active";
    let characteristic = "ChartOfCharacteristicTypes.Types.Active";
    let account_target = "chart-of-accounts:Ledger/predefined-item:Folder/predefined-item:Active";
    let characteristic_target = "chart-of-characteristic-types:Types/predefined-item:Active";
    let rows = format!(
        "{}{}{}",
        scalar("Отбор.A", RAW),
        scalar("Отбор.B", EMPTY),
        array(
            "Отбор.C",
            "renamed",
            &[
                account,
                EMPTY,
                characteristic,
                RAW,
                RAW,
                "Catalog.Other.00000000-0000-0000-0000-000000000001"
            ]
        )
    );
    let direct = item("Active", 1, "");
    let nested = item("Folder", 2, &format!("<ChildItems>{direct}</ChildItems>"));
    let dir = sample(&list(&rows), &direct, &nested, &direct);
    let hashes = super::super::bytes(&dir.0);
    for lang in ["ru-RU", "en-US"] {
        let c = inspect(&dir, CURRENT, lang, false);
        assert_eq!(inspect(&dir, CURRENT, lang, true), c);
        let mut client = Client::new(lang);
        client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"choice-predefined-empty","version":"1"},"locale":lang,"allowPropertyEdits":true}));
        let open = client.open(&dir.0);
        let request = || context(&open, json!({"objectId":CURRENT}));
        let r = client.ok("metadata/properties", request());
        assert_eq!(
            property(&c, "ChoiceParameters"),
            property(&r, "ChoiceParameters")
        );
        for (row, element, target) in [
            (0, None, TARGET),
            (2, Some(0), account_target),
            (2, Some(2), characteristic_target),
            (2, Some(3), TARGET),
            (2, Some(4), TARGET),
        ] {
            let v = data(&r, row, element);
            assert_eq!(v["presentation"]["target"], target);
            assert_eq!(v["presentation"]["metadataKind"], "predefined-item");
            let reveal = client.ok(
                "metadata/reveal",
                context(&open, json!({"objectId":target})),
            );
            assert_eq!(
                reveal["ancestry"].as_array().unwrap().last().unwrap()["objectId"],
                target
            );
        }
        for (row, element) in [(1, None), (2, Some(1))] {
            let v = data(&r, row, element);
            assert_eq!(
                v["presentation"],
                json!({"kind":"empty","caption":{"ru-RU":"Пустая ссылка","en-US":"Empty reference"}})
            );
            assert_eq!(v["value"]["text"], EMPTY);
        }
        assert_raw(data(&r, 2, Some(5)));
        let edit = client.ok("metadata/propertyEditing", request());
        let mut expected = context(&open, c["editing"].clone());
        expected["eventSequence"] = json!("0");
        assert_eq!(edit, expected);
        client.finish();
        assert_eq!(super::super::bytes(&dir.0), hashes);
    }
}
#[test]
fn malformed_wrappers_and_duplicate_names_block_even_empty_values() {
    let direct = item("Active", 1, "");
    let valid = scalar("Отбор.A", RAW);
    for rows in [
        array("Отбор.A", "bad", &[RAW, EMPTY]),
        array("Отбор.A", "renamed", &[RAW, EMPTY]).replace("t:type=", "extra='1' t:type="),
        format!("{valid}{}", scalar("отбор.a", EMPTY)),
        scalar("Отбор.A", EMPTY).replace("<a:item ", "<a:item extra='1' "),
        scalar("Отбор.A", "Catalog.Other.EmptyRef.More"),
        scalar("Отбор.A", "Catalog.Other.Active "),
    ] {
        let dir = sample(&list(&rows), &direct, "", "");
        let r = read_sheet(&dir, CURRENT);
        assert_raw(property(&r, "ChoiceParameters"));
        assert_eq!(
            property(&r, "ChoiceParameters"),
            property(&inspect(&dir, CURRENT, "en-US", false), "ChoiceParameters")
        );
    }
}
#[test]
fn missing_ambiguous_and_stale_predefined_payloads_do_not_open_targets() {
    let rows = array("Отбор.A", "renamed", &[RAW, EMPTY]);
    let direct = item("Active", 1, "");
    let ambiguous = format!("{direct}{}", item("active", 2, ""));
    for (items, status) in [("", "missing"), (ambiguous.as_str(), "unavailable")] {
        let dir = sample(&list(&rows), items, "", "");
        let r = read_sheet(&dir, CURRENT);
        assert_eq!(data(&r, 0, Some(0))["presentation"]["status"], status);
        assert!(data(&r, 0, Some(0))["presentation"].get("target").is_none());
        assert_eq!(data(&r, 0, Some(1))["presentation"]["kind"], "empty");
    }
    let dir = sample(&list(&rows), &direct, "", "");
    let mut client = Client::new("en-US");
    client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"choice-predefined-freshness","version":"1"}}));
    let open = client.open(&dir.0);
    let request = || context(&open, json!({"objectId":CURRENT}));
    let r = client.ok("metadata/properties", request());
    assert_eq!(data(&r, 0, Some(0))["presentation"]["target"], TARGET);
    std::fs::write(
        dir.0.join("src/Catalogs/Other/Ext/Predefined.xml"),
        "<broken>",
    )
    .unwrap();
    let r = client.ok("metadata/properties", request());
    assert!(data(&r, 0, Some(0))["presentation"].get("target").is_none());
    assert_eq!(data(&r, 0, Some(1))["presentation"]["kind"], "empty");
    client.finish();
}

#[test]
fn warm_predefined_array_verifies_shared_owner_and_payload_once() {
    use crate::backend::project::{
        metadata_model::{MetadataValue, ObjectId, ProjectScope},
        metadata_workspace::{FieldPropertyMember, FieldTypeSelections, MetadataWorkspace},
    };
    fn read_count(values: &[&str]) -> u64 {
        let direct = item("Active", 1, "");
        let dir = sample(&list(&array("Отбор.A", "renamed", values)), &direct, "", "");
        let mut workspace = MetadataWorkspace::open(&dir.0, &[], false).unwrap();
        let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
        let id: ObjectId = serde_json::from_value(json!(CURRENT)).unwrap();
        let properties = project.properties(&id).unwrap();
        let choice = properties
            .iter()
            .find(|row| row.property.key.name == "ChoiceParameters")
            .unwrap();
        let MetadataValue::Record(rows) = &choice.property.value else {
            panic!("choice rows")
        };
        let mut count = 0;
        project.field_property_members(
            &id,
            &[],
            None,
            rows,
            FieldTypeSelections::default(),
            |member| {
                if let FieldPropertyMember::ChoiceValue(_, m) = member {
                    assert!(m.path.is_ok());
                    count += 1;
                }
            },
        );
        assert_eq!(count, values.len());
        let before = project.source_io_stats().xml_reads;
        count = 0;
        project.field_property_members(
            &id,
            &[],
            None,
            rows,
            FieldTypeSelections::default(),
            |member| {
                if let FieldPropertyMember::ChoiceValue(_, m) = member {
                    assert!(m.path.is_ok());
                    count += 1;
                }
            },
        );
        assert_eq!(count, values.len());
        project.source_io_stats().xml_reads - before
    }
    let single = read_count(&[RAW]);
    assert!(single > 0);
    assert_eq!(read_count(&[RAW; 15]), single);
}
