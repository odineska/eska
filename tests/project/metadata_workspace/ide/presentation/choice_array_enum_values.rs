//! Array enum values require a resolved container `QName` and preserve original row/member indices.
use super::choice_parameter_enum_values::{ACTIVE, sample};
use super::{Client, assert_raw, context, inspect, json, property, read_sheet};
use serde_json::Value;
const CURRENT: &str = "document:Order/attribute:State";
const TARGET: &str = "enum:Status/enum-value:Active";
const ENUM: &str = "<v:Value t:type='r:DesignTimeRef'>Enum.Status.EnumValue.Active</v:Value>";
const EMPTY: &str = "<v:Value t:type='r:DesignTimeRef'>Enum.Status.EmptyRef</v:Value>";
const INACTIVE: &str = "<EnumValue uuid='cccccccc-cccc-4ccc-8ccc-cccccccccccc'><Properties><Name>Inactive</Name></Properties></EnumValue>";
fn array(row: &str, alias: &str, items: &str) -> String {
    format!("<a:item name='{row}'><a:value t:type='{alias}:FixedArray'>{items}</a:value></a:item>")
}
fn list(rows: &str) -> String {
    format!(
        "<ChoiceParameters xmlns:a='http://v8.1c.ru/8.2/managed-application/core' xmlns:renamed='http://v8.1c.ru/8.1/data/core' xmlns:bad='urn:foreign'>{rows}</ChoiceParameters>"
    )
}
fn scalar(row: &str) -> String {
    format!(
        "<a:item name='{row}'><a:value t:type='r:DesignTimeRef'>Enum.Status.EnumValue.Active</a:value></a:item>"
    )
}
fn data(v: &Value, row: usize, i: usize) -> &Value {
    &property(v, "ChoiceParameters")["value"]["fields"][row]["value"]["fields"][0]["value"]["fields"]
        [i]
}
#[test]
fn exact_aliased_array_preserves_order_duplicates_and_other_values() {
    let inactive = ENUM.replace("Active", "Inactive");
    let numeric = "<v:Value t:type='s:decimal'>1</v:Value>";
    let rows = format!(
        "{}{}",
        array(
            "Отбор.Состояние",
            "renamed",
            &format!("{ENUM}{EMPTY}{inactive}{ENUM}{numeric}")
        ),
        scalar("Отбор.Другое")
    );
    let dir = sample(&list(&rows), &format!("{ACTIVE}{INACTIVE}"));
    let before = super::super::bytes(&dir.0);
    for lang in ["ru-RU", "en-US"] {
        let mut client = Client::new(lang);
        client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"choice-array","version":"1"},"locale":lang,"allowPropertyEdits":true}));
        let open = client.open(&dir.0);
        for id in [
            CURRENT,
            "information-register:Ledger/dimension:Stage",
            "information-register:Ledger/resource:State",
        ] {
            let c = inspect(&dir, id, lang, false);
            assert_eq!(inspect(&dir, id, lang, true), c);
            let request = || context(&open, json!({"objectId":id}));
            let r = client.ok("metadata/properties", request());
            for (i, target) in [
                (0, TARGET),
                (2, "enum:Status/enum-value:Inactive"),
                (3, TARGET),
            ] {
                assert_eq!(data(&r, 0, i), data(&c, 0, i));
                assert_eq!(data(&r, 0, i)["presentation"]["target"], target);
                let reveal = client.ok(
                    "metadata/reveal",
                    context(&open, json!({"objectId":target})),
                );
                assert_eq!(
                    reveal["ancestry"].as_array().unwrap().last().unwrap()["objectId"],
                    target
                );
            }
            assert_eq!(data(&r, 0, 1)["presentation"]["kind"], "empty");
            assert_eq!(data(&c, 0, 1), data(&r, 0, 1));
            assert_raw(data(&r, 0, 4));
            assert_eq!(data(&r, 0, 4), data(&c, 0, 4));
            assert_eq!(
                property(&r, "ChoiceParameters")["value"]["fields"][1]["value"]["fields"][0]["presentation"]
                    ["target"],
                TARGET
            );
            let edit = client.ok("metadata/propertyEditing", request());
            let mut expected = context(&open, c["editing"].clone());
            expected["eventSequence"] = json!("0");
            assert_eq!(edit, expected);
        }
        client.finish();
        assert_eq!(super::super::bytes(&dir.0), before);
    }
}
#[test]
fn wrong_namespace_malformed_container_and_duplicate_row_are_not_navigable() {
    let valid = array("Отбор.Поле", "renamed", ENUM);
    for rows in [
        array("Отбор.Поле", "bad", ENUM),
        valid.replace("t:type=", "custom='1' t:type="),
        valid.replace("<v:Value ", "<v:Value xmlns:v='urn:foreign' "),
        format!("{valid}{}", scalar("отбор.поле")),
    ] {
        let dir = sample(&list(&rows), ACTIVE);
        let r = read_sheet(&dir, CURRENT);
        assert_raw(property(&r, "ChoiceParameters"));
        assert_eq!(
            property(&r, "ChoiceParameters"),
            property(&inspect(&dir, CURRENT, "en-US", false), "ChoiceParameters")
        );
    }
    let dir = sample(
        &list(&array(
            "Отбор.Поле",
            "renamed",
            &format!("{}{}", ENUM.replace("t:type=", "custom='1' t:type="), ENUM),
        )),
        ACTIVE,
    );
    let r = read_sheet(&dir, CURRENT);
    assert_raw(data(&r, 0, 0));
    assert_eq!(data(&r, 0, 1)["presentation"]["target"], TARGET);
}
#[test]
fn unobserved_container_type_and_extension_keep_previous_generic_behavior() {
    let rows =
        array("Отбор.Поле", "renamed", ENUM).replace("renamed:FixedArray", "renamed:OtherArray");
    let dir = sample(&list(&rows), ACTIVE);
    let r = read_sheet(&dir, CURRENT);
    assert_eq!(data(&r, 0, 0)["presentation"]["target"], TARGET);
    assert_raw(data(&inspect(&dir, CURRENT, "en-US", false), 0, 0));
    let dir = sample(&list(&array("Отбор.Поле", "renamed", ENUM)), ACTIVE);
    super::make_extension(&dir);
    assert_raw(data(&inspect(&dir, CURRENT, "en-US", false), 0, 0));
}
