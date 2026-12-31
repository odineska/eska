//! Characteristics navigation binds an explicit metadata field to the row's source.
use super::input_by_string::{ATTRIBUTE, fixture, write};
use super::{Client, TestDir, assert_raw, context, inspect, json, property, read_sheet};
use serde_json::Value;
use std::fs;
const OWNER: &str = "catalog:Companies";
const TYPES: &str = "Catalog.Sets.TabularSection.Fields";
const VALUES: &str = "InformationRegister.Values";
const ROWS: &str = "<TabularSection uuid='33333333-3333-4333-8333-333333333333'><Properties><Name>Fields</Name></Properties><ChildObjects><Attribute uuid='44444444-4444-4444-8444-444444444444'><Properties><Name>Key</Name></Properties></Attribute><Attribute uuid='55555555-5555-4555-8555-555555555555'><Properties><Name>Value</Name></Properties></Attribute></ChildObjects></TabularSection>";
const REG: &str = "<Dimension uuid='77777777-7777-4777-8777-777777777777'><Properties><Name>Object</Name></Properties></Dimension><Dimension uuid='88888888-8888-4888-8888-888888888888'><Properties><Name>Kind</Name></Properties></Dimension><Resource uuid='99999999-9999-4999-8999-999999999999'><Properties><Name>Value</Name></Properties></Resource>";
fn row(
    source: &str,
    key: &str,
    filter: &str,
    values: &str,
    object: &str,
    kind: &str,
    value: &str,
) -> String {
    format!(
        "<r:Characteristic><r:CharacteristicTypes from='{source}'><r:KeyField>{key}</r:KeyField><r:TypesFilterField>{filter}</r:TypesFilterField><r:TypesFilterValue t:nil='true'/><r:DataPathField>-1</r:DataPathField><r:MultipleValuesUseField>0</r:MultipleValuesUseField></r:CharacteristicTypes><r:CharacteristicValues from='{values}'><r:ObjectField>{object}</r:ObjectField><r:TypeField>{kind}</r:TypeField><r:ValueField>{value}</r:ValueField><r:MultipleValuesKeyField>-1</r:MultipleValuesKeyField><r:MultipleValuesOrderField>0</r:MultipleValuesOrderField></r:CharacteristicValues></r:Characteristic>"
    )
}
fn main_row() -> String {
    row(
        TYPES,
        "Catalog.Sets.TabularSection.Fields.Attribute.Key",
        "Catalog.Sets.TabularSection.Fields.StandardAttribute.Ref",
        VALUES,
        "InformationRegister.Values.Dimension.Object",
        "InformationRegister.Values.Dimension.Kind",
        "InformationRegister.Values.Resource.Value",
    )
}
fn make(props: &str) -> TestDir {
    let dir = fixture(
        props,
        ATTRIBUTE,
        "<Catalog>Sets</Catalog><InformationRegister>Values</InformationRegister><Document>Order</Document><ChartOfCharacteristicTypes>Types</ChartOfCharacteristicTypes>",
    );
    write(
        &dir,
        "src/Catalogs/Sets.xml",
        "Catalog",
        "Sets",
        "<Hierarchical>true</Hierarchical>",
        ROWS,
    );
    write(
        &dir,
        "src/InformationRegisters/Values.xml",
        "InformationRegister",
        "Values",
        "",
        REG,
    );
    write(
        &dir,
        "src/Documents/Order.xml",
        "Document",
        "Order",
        "",
        ROWS,
    );
    write(
        &dir,
        "src/ChartsOfCharacteristicTypes/Types.xml",
        "ChartOfCharacteristicTypes",
        "Types",
        "",
        "",
    );
    dir
}
fn leaf(v: &Value, row: usize, group: usize, field: usize) -> &Value {
    &property(v, "Characteristics")["value"]["fields"][row]["value"]["fields"][group]["value"]["fields"]
        [field]
}
#[test]
fn exact_source_paths_and_standard_source_cards_match_all_interfaces() {
    let second = row(
        "ChartOfCharacteristicTypes.Types",
        "ChartOfCharacteristicTypes.Types.StandardAttribute.Ref",
        "ChartOfCharacteristicTypes.Types.StandardAttribute.DeletionMark",
        "Document.Order.TabularSection.Fields",
        "Document.Order.TabularSection.Fields.StandardAttribute.Ref",
        "Document.Order.TabularSection.Fields.Attribute.Key",
        "Document.Order.TabularSection.Fields.Attribute.Value",
    );
    let third = row(
        "Catalog.Sets",
        "Catalog.Sets.StandardAttribute.Ref",
        "Catalog.Sets.StandardAttribute.Parent",
        VALUES,
        "InformationRegister.Values.Dimension.Object",
        "InformationRegister.Values.Dimension.Kind",
        "InformationRegister.Values.Resource.Value",
    );
    let list = format!(
        "<Characteristics>{}{second}{third}</Characteristics>",
        main_row()
    );
    let dir = make(&list);
    let before = super::super::bytes(&dir.0);
    for lang in ["ru-RU", "en-US"] {
        let c = inspect(&dir, OWNER, lang, false);
        assert_eq!(inspect(&dir, OWNER, lang, true), c);
        let mut client = Client::new(lang);
        client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"characteristic-fields","version":"1"},"locale":lang,"allowPropertyEdits":true}));
        let open = client.open(&dir.0);
        let req = || context(&open, json!({"objectId":OWNER}));
        let r = client.ok("metadata/properties", req());
        let mut direct = property(&r, "Characteristics").clone();
        let mut cli = property(&c, "Characteristics").clone();
        // The pre-existing nil filter value retains IDE-specific non-field presentation.
        for v in [&mut direct, &mut cli] {
            for row in v["value"]["fields"].as_array_mut().unwrap() {
                row["value"]["fields"][0]["value"]["fields"][2]
                    .as_object_mut()
                    .unwrap()
                    .remove("presentation");
            }
        }
        assert_eq!(direct, cli);
        for (i, g, j, target) in [
            (0, 0, 0, "catalog:Sets/tabular-section:Fields/attribute:Key"),
            (0, 0, 1, "catalog:Sets/tabular-section:Fields"),
            (0, 1, 0, "information-register:Values/dimension:Object"),
            (0, 1, 1, "information-register:Values/dimension:Kind"),
            (0, 1, 2, "information-register:Values/resource:Value"),
            (1, 0, 0, "chart-of-characteristic-types:Types"),
            (1, 0, 1, "chart-of-characteristic-types:Types"),
            (1, 1, 0, "document:Order/tabular-section:Fields"),
            (
                1,
                1,
                1,
                "document:Order/tabular-section:Fields/attribute:Key",
            ),
            (
                1,
                1,
                2,
                "document:Order/tabular-section:Fields/attribute:Value",
            ),
            (2, 0, 0, "catalog:Sets"),
            (2, 0, 1, "catalog:Sets"),
        ] {
            assert_eq!(leaf(&r, i, g, j)["presentation"]["target"], target);
            let reveal = client.ok(
                "metadata/reveal",
                context(&open, json!({"objectId":target})),
            );
            assert_eq!(
                reveal["ancestry"].as_array().unwrap().last().unwrap()["objectId"],
                target
            );
        }
        assert_raw(leaf(&r, 0, 0, 3));
        assert_raw(leaf(&r, 0, 0, 4));
        assert_raw(leaf(&r, 0, 1, 3));
        assert_raw(leaf(&r, 0, 1, 4));
        let edit = client.ok("metadata/propertyEditing", req());
        let mut expected = context(&open, c["editing"].clone());
        expected["eventSequence"] = json!("0");
        assert_eq!(edit, expected);
        client.finish();
        assert_eq!(super::super::bytes(&dir.0), before);
    }
}
fn visit(v: &Value) {
    if matches!(
        v["key"]["name"].as_str(),
        Some("KeyField" | "ObjectField" | "TypeField" | "ValueField")
    ) {
        assert_raw(v);
    }
    if let Some(children) = v["value"]["fields"].as_array() {
        for child in children {
            visit(child);
        }
    }
}
#[test]
fn cross_source_wrong_kind_foreign_and_malformed_selectors_have_no_target() {
    let valid = main_row();
    for wrong in [
        valid.replace(
            "Catalog.Sets.TabularSection.Fields.Attribute.Key",
            "Catalog.Other.Attribute.TaxId",
        ),
        valid.replace(
            "Catalog.Sets.TabularSection.Fields.Attribute.Key",
            "Catalog.Sets.TabularSection.Fields.Resource.Key",
        ),
        valid.replace("<r:KeyField>", "<r:KeyField t:type='r:MDObjectRef'>"),
    ] {
        let dir = make(&format!("<Characteristics>{wrong}</Characteristics>"));
        assert_raw(leaf(&read_sheet(&dir, OWNER), 0, 0, 0));
    }
    for wrong in [
        valid.replace(
            "InformationRegister.Values.Dimension.Object",
            "InformationRegister.Values.Resource.Value",
        ),
        valid.replace(
            "InformationRegister.Values.Dimension.Object",
            "Document.Order.TabularSection.Fields.StandardAttribute.Ref",
        ),
    ] {
        let dir = make(&format!("<Characteristics>{wrong}</Characteristics>"));
        assert_raw(leaf(&read_sheet(&dir, OWNER), 0, 1, 0));
    }
    for props in [
        format!("<Wrapper><Characteristics>{valid}</Characteristics></Wrapper>"),
        format!("<Characteristics>{valid}</Characteristics><Characteristics/>"),
        format!(
            "<Characteristics>{}</Characteristics>",
            valid.replace(" from=", " other=")
        ),
        format!(
            "<Characteristics>{}</Characteristics>",
            valid.replace("CharacteristicTypes", "WrongGroup")
        ),
    ] {
        let dir = make(&props);
        let r = read_sheet(&dir, OWNER);
        for field in r["properties"].as_array().unwrap() {
            visit(field);
        }
    }
    let malformed = valid
        .replace("<r:KeyField>", "<r:WrongField>")
        .replace("</r:KeyField>", "</r:WrongField>");
    let dir = make(&format!("<Characteristics>{malformed}</Characteristics>"));
    let r = read_sheet(&dir, OWNER);
    assert_raw(leaf(&r, 0, 0, 1));
    assert_eq!(
        leaf(&r, 0, 1, 0)["presentation"]["target"],
        "information-register:Values/dimension:Object"
    );
    let dir = make(&format!("<Characteristics>{valid}</Characteristics>"));
    super::make_extension(&dir);
    assert_raw(leaf(&read_sheet(&dir, OWNER), 0, 0, 0));
}
#[test]
fn unavailable_source_and_disabled_parent_do_not_navigate() {
    let valid = main_row();
    let dir = make(&format!("<Characteristics>{valid}</Characteristics>"));
    fs::write(dir.0.join("src/InformationRegisters/Values.xml"), "<broken").unwrap();
    let r = read_sheet(&dir, OWNER);
    assert!(leaf(&r, 0, 1, 2)["presentation"].get("target").is_none());
    assert_eq!(
        leaf(&r, 0, 0, 0)["presentation"]["target"],
        "catalog:Sets/tabular-section:Fields/attribute:Key"
    );
    let r = row(
        "Catalog.Sets",
        "Catalog.Sets.StandardAttribute.Ref",
        "Catalog.Sets.StandardAttribute.Parent",
        VALUES,
        "InformationRegister.Values.Dimension.Object",
        "InformationRegister.Values.Dimension.Kind",
        "InformationRegister.Values.Resource.Value",
    );
    let dir = make(&format!("<Characteristics>{r}</Characteristics>"));
    write(
        &dir,
        "src/Catalogs/Sets.xml",
        "Catalog",
        "Sets",
        "<Hierarchical>false</Hierarchical>",
        ROWS,
    );
    assert_raw(leaf(&read_sheet(&dir, OWNER), 0, 0, 1));
}
