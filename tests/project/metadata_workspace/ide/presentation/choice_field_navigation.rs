//! Choice parameter paths share the verified type-link scope, not its row shape.
use super::type_link_navigation::make;
use super::{Client, assert_raw, context, inspect, json, property, read_sheet};
use serde_json::Value;
const CURRENT: &str = "document:Order/attribute:Dependent";
fn row(name: &str, path: &str, change: &str) -> String {
    format!(
        "<r:Link><r:Name>{name}</r:Name><r:DataPath t:type='s:string'>{path}</r:DataPath><r:ValueChange>{change}</r:ValueChange></r:Link>"
    )
}
fn list(rows: &str) -> String {
    format!("<ChoiceParameterLinks>{rows}</ChoiceParameterLinks>")
}
fn data(v: &Value, index: usize) -> &Value {
    &property(v, "ChoiceParameterLinks")["value"]["fields"][index]["value"]["fields"][1]
}
#[test]
fn shared_scope_preserves_distinct_names_with_the_same_source_and_writer() {
    let links = list(&format!(
        "{}{}{}{}",
        row("Отбор.Поле", "Document.Order.Attribute.Source", "Clear"),
        row(
            "Отбор.Другое",
            "Document.Order.Attribute.Source",
            "DontChange"
        ),
        row(
            "Отбор.Номер",
            "Document.Order.StandardAttribute.Number",
            "Clear"
        ),
        row(
            "Отбор.Чужое",
            "Document.Order.TabularSection.Other.Attribute.Source",
            "Clear"
        )
    ));
    let type_link = "<LinkByType><r:DataPath>Document.Order.Attribute.Source</r:DataPath><r:LinkItem>2</r:LinkItem></LinkByType>";
    let dir = make(
        &format!("{links}{type_link}"),
        "<NumberLength>9</NumberLength>",
        "",
    );
    let before = super::super::bytes(&dir.0);
    for lang in ["ru-RU", "en-US"] {
        let c = inspect(&dir, CURRENT, lang, false);
        assert_eq!(inspect(&dir, CURRENT, lang, true), c);
        let mut client = Client::new(lang);
        client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"choice-field","version":"1"},"locale":lang,"allowPropertyEdits":true}));
        let open = client.open(&dir.0);
        let req = || context(&open, json!({"objectId":CURRENT}));
        let r = client.ok("metadata/properties", req());
        assert_eq!(
            property(&r, "ChoiceParameterLinks"),
            property(&c, "ChoiceParameterLinks")
        );
        assert_eq!(property(&r, "LinkByType"), property(&c, "LinkByType"));
        for (i, target) in [
            "document:Order/attribute:Source",
            "document:Order/attribute:Source",
            "document:Order",
        ]
        .iter()
        .enumerate()
        {
            assert_eq!(data(&r, i)["presentation"]["target"], *target);
            let reveal = client.ok(
                "metadata/reveal",
                context(&open, json!({"objectId":target})),
            );
            assert_eq!(
                reveal["ancestry"].as_array().unwrap().last().unwrap()["objectId"],
                *target
            );
        }
        assert_raw(data(&r, 3));
        assert_eq!(
            property(&r, "LinkByType")["value"]["fields"][0]["presentation"]["target"],
            "document:Order/attribute:Source"
        );
        let edit = client.ok("metadata/propertyEditing", req());
        let mut expected = context(&open, c["editing"].clone());
        expected["eventSequence"] = json!("0");
        assert_eq!(edit, expected);
        client.finish();
        assert_eq!(super::super::bytes(&dir.0), before);
    }
}
#[test]
fn unavailable_invalid_duplicate_and_opaque_paths_stay_readable() {
    let valid = row("Отбор.Поле", "Document.Order.Attribute.Source", "Clear");
    for invalid in [
        row("Отбор.Поле", "Document.Order.Attribute.Dependent", "Clear"),
        row("Отбор.Поле", "Catalog.Other.Attribute.TaxId", "Clear"),
        row(
            "Отбор.Поле",
            "Document.Order.TabularSection.Items.Attribute.Source",
            "Clear",
        ),
        row("Отбор.Поле", "0:1234/0:5678", "Clear"),
        row("Отбор.Поле", "-8", "Clear"),
        row("Отбор. Поле", "Document.Order.Attribute.Source", "Clear"),
        row("Отбор.Поле", "Document.Order.Attribute.Source", "Unknown"),
        valid.replace("s:string", "r:MDObjectRef"),
    ] {
        let dir = make(&list(&invalid), "", "");
        assert_raw(data(&read_sheet(&dir, CURRENT), 0));
    }
    let duplicate = format!(
        "{valid}{}",
        row(
            "отбор.поле",
            "Document.Order.Attribute.Source",
            "DontChange"
        )
    );
    let dir = make(&list(&duplicate), "", "");
    let r = read_sheet(&dir, CURRENT);
    assert_raw(data(&r, 0));
    assert_raw(data(&r, 1));
    let dir = make(
        &list(&row(
            "Отбор.Номер",
            "Document.Order.StandardAttribute.Number",
            "Clear",
        )),
        "<NumberLength>0</NumberLength>",
        "",
    );
    assert_raw(data(&read_sheet(&dir, CURRENT), 0));
    let dir = make(
        &list(&row(
            "Отбор.Поле",
            "Document.Order.Attribute.Missing",
            "Clear",
        )),
        "",
        "",
    );
    assert!(
        data(&read_sheet(&dir, CURRENT), 0)["presentation"]
            .get("target")
            .is_none()
    );
    let dir = make(&list(&valid), "", "");
    super::make_extension(&dir);
    assert_raw(data(&read_sheet(&dir, CURRENT), 0));
}
