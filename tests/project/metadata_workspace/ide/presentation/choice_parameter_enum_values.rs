//! Scalar enum choice parameters preserve exact names, target scope and unrelated array values.
use super::input_by_string::{fixture, write};
use super::{Client, TestDir, assert_raw, context, inspect, json, property, read_sheet};
use serde_json::Value;
const CURRENT: &str = "document:Order/attribute:State";
const TARGET: &str = "enum:Status/enum-value:Active";
const RAW: &str = "Enum.Status.EnumValue.Active";
pub(super) const ACTIVE: &str = "<EnumValue uuid='bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb'><Properties><Name>Active</Name><Synonym><v:item><v:lang>ru</v:lang><v:content>Активен</v:content></v:item></Synonym></Properties></EnumValue>";
fn scalar(name: &str, raw: &str) -> String {
    format!("<a:item name='{name}'><a:value t:type='r:DesignTimeRef'>{raw}</a:value></a:item>")
}
fn list(rows: &str) -> String {
    format!(
        "<ChoiceParameters xmlns:a='http://v8.1c.ru/8.2/managed-application/core'>{rows}</ChoiceParameters>"
    )
}
fn field(kind: &str, name: &str, props: &str, n: u64) -> String {
    format!(
        "<{kind} uuid='11111111-1111-4111-8111-{n:012x}'><Properties><Name>{name}</Name>{props}</Properties></{kind}>"
    )
}
pub(super) fn sample(props: &str, values: &str) -> TestDir {
    let dir = fixture(
        "",
        "",
        "<Document>Order</Document><InformationRegister>Ledger</InformationRegister><Enum>Status</Enum>",
    );
    let fields = format!(
        "{}{}",
        field("Attribute", "Source", "", 1),
        field("Attribute", "State", props, 2)
    );
    write(
        &dir,
        "src/Documents/Order.xml",
        "Document",
        "Order",
        "",
        &fields,
    );
    let fields = format!(
        "{}{}",
        field("Dimension", "Stage", props, 3),
        field("Resource", "State", props, 4)
    );
    write(
        &dir,
        "src/InformationRegisters/Ledger.xml",
        "InformationRegister",
        "Ledger",
        "",
        &fields,
    );
    write(&dir, "src/Enums/Status.xml", "Enum", "Status", "", values);
    dir
}
fn data(v: &Value, i: usize) -> &Value {
    &property(v, "ChoiceParameters")["value"]["fields"][i]["value"]["fields"][0]
}
#[test]
fn scalar_values_match_all_interfaces_and_preserve_array_and_sibling_properties() {
    let rows = format!(
        "{}{}{}",
        scalar("Отбор.Состояние", RAW),
        scalar("Отбор.Другое", RAW),
        "<a:item name='Отбор.Массив'><a:value t:type='v:FixedArray'><v:Value t:type='r:DesignTimeRef'>Enum.Status.EnumValue.Active</v:Value></a:value></a:item>"
    );
    let dir = sample(
        &format!(
            "{}<FillValue t:type='r:DesignTimeRef'>{RAW}</FillValue>",
            list(&rows)
        ),
        ACTIVE,
    );
    let before = super::super::bytes(&dir.0);
    for lang in ["ru-RU", "en-US"] {
        let mut client = Client::new(lang);
        client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"choice-enum","version":"1"},"locale":lang,"allowPropertyEdits":true}));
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
            for i in 0..2 {
                let f = data(&r, i);
                assert_eq!(f, data(&c, i));
                assert_eq!(f["value"]["text"], RAW);
                assert_eq!(f["presentation"]["target"], TARGET);
                assert_eq!(
                    f["presentation"]["caption"],
                    json!({"ru-RU":"Активен","en-US":"Активен"})
                );
            }
            assert_eq!(
                data(&r, 2)["value"]["fields"][0]["presentation"]["target"],
                TARGET
            );
            assert_eq!(data(&c, 2), data(&r, 2));
            assert_eq!(property(&r, "FillValue"), property(&c, "FillValue"));
            assert_eq!(property(&r, "FillValue")["presentation"]["target"], TARGET);
            let reveal = client.ok(
                "metadata/reveal",
                context(&open, json!({"objectId":TARGET})),
            );
            assert_eq!(
                reveal["ancestry"].as_array().unwrap().last().unwrap()["objectId"],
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
fn malformed_and_duplicate_choice_parameter_rows_remain_raw() {
    let valid = scalar("Отбор.Поле", RAW);
    for malformed in [
        scalar("Отбор.Поле", "Enum.Status.EnumValue.Active "),
        valid.replace("t:type=", "custom='1' t:type="),
        valid.replace("<a:item ", "<a:item extra='1' "),
        valid.replace("<a:value ", "<a:value xmlns:a='urn:foreign' "),
        format!("{valid}{}", scalar("отбор.поле", RAW)),
        format!("{valid}{}", valid.replace("<a:item ", "<a:item extra='1' ")),
    ] {
        let dir = sample(&list(&malformed), ACTIVE);
        let r = read_sheet(&dir, CURRENT);
        assert_raw(property(&r, "ChoiceParameters"));
        assert_eq!(
            property(&r, "ChoiceParameters"),
            property(&inspect(&dir, CURRENT, "en-US", false), "ChoiceParameters")
        );
    }
}
#[test]
fn missing_targets_and_other_saved_values_do_not_gain_links() {
    let rows = format!(
        "{}<a:item name='Отбор.Число'><a:value t:type='s:decimal'>1</a:value></a:item>",
        scalar("Отбор.Поле", RAW)
    );
    let dir = sample(&list(&rows), "");
    let r = read_sheet(&dir, CURRENT);
    assert_eq!(data(&r, 0)["presentation"]["status"], "missing");
    assert!(data(&r, 0)["presentation"].get("target").is_none());
    assert_raw(data(&r, 1));
    let dir = sample(&list(&scalar("Отбор.Поле", RAW)), ACTIVE);
    super::make_extension(&dir);
    assert_raw(data(&inspect(&dir, CURRENT, "en-US", false), 0));
}
