//! Explicit data lock fields do not assert runtime locking or string-search eligibility.
use super::input_by_string::{ATTRIBUTE, fixture, write};
use super::{Client, assert_raw, context, inspect, json, property, read_sheet};
use serde_json::Value;
use std::fs;
const OWNER: &str = "catalog:Companies";
fn list(tag: &str, refs: &[&str]) -> String {
    let mut body = String::new();
    for r in refs {
        body.push_str("<r:Field>");
        body.push_str(r);
        body.push_str("</r:Field>");
    }
    format!("<{tag}>{body}</{tag}>")
}
fn fields<'a>(v: &'a Value, tag: &str) -> &'a [Value] {
    property(v, tag)["value"]["fields"].as_array().unwrap()
}
const OWNERS: &str = "<Owners><r:Item t:type='r:MDObjectRef'>Catalog.Other</r:Item></Owners>";
#[test]
fn domains_are_independent_with_one_owner_and_exact_targets() {
    let input = list(
        "InputByString",
        &[
            "Catalog.Companies.StandardAttribute.Code",
            "Catalog.Companies.Attribute.TaxId",
            "Catalog.Companies.StandardAttribute.Parent",
        ],
    );
    let lock = list(
        "DataLockFields",
        &[
            "Catalog.Companies.StandardAttribute.Parent",
            "Catalog.Companies.StandardAttribute.Owner",
            "Catalog.Companies.Attribute.TaxId",
            "Catalog.Other.Attribute.TaxId",
            "Catalog.Companies.StandardAttribute.Number",
        ],
    );
    let dir = fixture(
        &format!(
            "<CodeLength>9</CodeLength><Hierarchical>true</Hierarchical>{OWNERS}{input}{lock}"
        ),
        ATTRIBUTE,
        "",
    );
    let before = super::super::bytes(&dir.0);
    for lang in ["ru-RU", "en-US"] {
        let c = inspect(&dir, OWNER, lang, false);
        assert_eq!(inspect(&dir, OWNER, lang, true), c);
        let mut client = Client::new(lang);
        client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"lock","version":"1"},"locale":lang,"allowPropertyEdits":true}));
        let open = client.open(&dir.0);
        let req = || context(&open, json!({"objectId":OWNER}));
        let r = client.ok("metadata/properties", req());
        for (name, expected) in [
            (
                "InputByString",
                vec![Some(OWNER), Some("catalog:Companies/attribute:TaxId"), None],
            ),
            (
                "DataLockFields",
                vec![
                    Some(OWNER),
                    Some(OWNER),
                    Some("catalog:Companies/attribute:TaxId"),
                    None,
                    None,
                ],
            ),
        ] {
            assert_eq!(property(&r, name), property(&c, name));
            for (row, target) in fields(&r, name).iter().zip(expected) {
                assert_eq!(row["presentation"]["target"].as_str(), target);
                if let Some(target) = target {
                    let reveal = client.ok(
                        "metadata/reveal",
                        context(&open, json!({"objectId":target})),
                    );
                    assert_eq!(
                        reveal["ancestry"].as_array().unwrap().last().unwrap()["objectId"],
                        target
                    );
                } else {
                    assert_raw(row);
                }
            }
        }
        let edit = client.ok("metadata/propertyEditing", req());
        let mut expected = context(&open, c["editing"].clone());
        expected["eventSequence"] = json!("0");
        assert_eq!(edit, expected);
        client.finish();
        assert_eq!(super::super::bytes(&dir.0), before);
    }
}
#[test]
fn observed_standard_profiles_do_not_change_input_by_string_domain() {
    let dir = fixture(
        "",
        "",
        "<Document>Order</Document><BusinessProcess>Dispatch</BusinessProcess><Task>Assignment</Task><ExchangePlan>Sync</ExchangePlan>",
    );
    for (folder, kind, id, name, standard, settings, allowed_input) in [
        (
            "Documents",
            "Document",
            "document:Order",
            "Order",
            "Date",
            "",
            false,
        ),
        (
            "BusinessProcesses",
            "BusinessProcess",
            "business-process:Dispatch",
            "Dispatch",
            "HeadTask",
            "",
            false,
        ),
        (
            "Tasks",
            "Task",
            "task:Assignment",
            "Assignment",
            "BusinessProcess",
            "",
            false,
        ),
        (
            "ExchangePlans",
            "ExchangePlan",
            "exchange-plan:Sync",
            "Sync",
            "Code",
            "<CodeLength>9</CodeLength>",
            true,
        ),
    ] {
        let raw = format!("{kind}.{name}.StandardAttribute.{standard}");
        let props = format!(
            "{settings}{}{}",
            list("DataLockFields", &[&raw]),
            list("InputByString", &[&raw])
        );
        write(
            &dir,
            &format!("src/{folder}/{name}.xml"),
            kind,
            name,
            &props,
            "",
        );
        let c = inspect(&dir, id, "en-US", false);
        assert_eq!(
            fields(&c, "DataLockFields")[0]["presentation"]["target"],
            id
        );
        assert_eq!(
            fields(&c, "InputByString")[0]["presentation"]
                .get("target")
                .is_some(),
            allowed_input
        );
        assert_eq!(inspect(&dir, id, "en-US", true), c);
    }
}
#[test]
fn disabled_malformed_cross_owner_and_unregistered_fields_stay_raw() {
    for settings in [
        "",
        "<Hierarchical>false</Hierarchical><CodeLength>0</CodeLength>",
        "<Hierarchical>true</Hierarchical><Hierarchical>false</Hierarchical><CodeLength>9</CodeLength><CodeLength>0</CodeLength>",
    ] {
        let dir = fixture(
            &format!(
                "{settings}{}",
                list(
                    "DataLockFields",
                    &[
                        "Catalog.Companies.StandardAttribute.Parent",
                        "Catalog.Companies.StandardAttribute.Code",
                        "Catalog.Companies.StandardAttribute.Owner"
                    ]
                )
            ),
            ATTRIBUTE,
            "",
        );
        assert_raw(property(&read_sheet(&dir, OWNER), "DataLockFields"));
    }
    for owners in [
        "<Owners><r:Item t:type='r:MDObjectRef'>Catalog.Missing</r:Item></Owners>",
        "<Owners><r:Item>Catalog.Other</r:Item></Owners>",
        "<Owners><r:Item t:type='r:MDObjectRef'>Catalog.Other</r:Item><r:Item t:type='r:MDObjectRef'>Catalog.other</r:Item></Owners>",
    ] {
        let dir = fixture(
            &format!(
                "{owners}{}",
                list(
                    "DataLockFields",
                    &["Catalog.Companies.StandardAttribute.Owner"]
                )
            ),
            ATTRIBUTE,
            "",
        );
        assert_raw(property(&read_sheet(&dir, OWNER), "DataLockFields"));
    }
    let lock = list(
        "DataLockFields",
        &["Catalog.Companies.StandardAttribute.Owner"],
    );
    let dir = fixture(&format!("{OWNERS}{lock}"), ATTRIBUTE, "");
    fs::write(dir.0.join("src/Catalogs/Other.xml"), "<broken").unwrap();
    assert_raw(property(&read_sheet(&dir, OWNER), "DataLockFields"));
    let own = list("DataLockFields", &["Catalog.Companies.Attribute.TaxId"]);
    for props in [
        format!("<Wrapper>{own}</Wrapper>"),
        format!("{own}<DataLockFields/>"),
        "<DataLockFields custom='x'><r:Field>Catalog.Companies.Attribute.TaxId</r:Field></DataLockFields>".into(),
        "<DataLockFields><r:Field t:type='r:MDObjectRef'>Catalog.Companies.Attribute.TaxId</r:Field></DataLockFields>".into(),
        list("DataLockFields",&["Catalog.Companies.Attribute.TaxId","Catalog.Companies.Attribute.taxid"]),
        list("DataLockFields",&["Catalog.Other.Attribute.TaxId","Catalog.Companies.StandardAttribute.Ref"]),
    ]{
        let dir=fixture(&props,ATTRIBUTE,"");
        for p in read_sheet(&dir,OWNER)["properties"].as_array().unwrap(){
            if matches!(p["key"]["name"].as_str(),Some("DataLockFields"|"Wrapper")){assert_raw(p)}
        }
    }
    let dir = fixture(&own, ATTRIBUTE, "");
    super::make_extension(&dir);
    assert_raw(property(&read_sheet(&dir, OWNER), "DataLockFields"));
}
