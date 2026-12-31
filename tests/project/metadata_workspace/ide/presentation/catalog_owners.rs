//! Direct catalog owners remain distinct from the standard field and inverse relations.
use super::input_by_string::{fixture, write};
use super::{Client, assert_raw, context, inspect, json, property, read_sheet};
use serde_json::Value;
use std::fs;
const OWNER: &str = "catalog:Companies";
const LOCK: &str =
    "<DataLockFields><r:Field>Catalog.Companies.StandardAttribute.Owner</r:Field></DataLockFields>";
fn list(refs: &[&str]) -> String {
    let mut body = String::new();
    for r in refs {
        body.push_str("<r:Item t:type='r:MDObjectRef'>");
        body.push_str(r);
        body.push_str("</r:Item>");
    }
    format!("<Owners>{body}</Owners>")
}
fn rows(v: &Value) -> &[Value] {
    property(v, "Owners")["value"]["fields"].as_array().unwrap()
}
#[test]
fn direct_owners_match_all_interfaces_and_standard_owner_without_expansion() {
    let owners = list(&[
        "Catalog.Other",
        "ChartOfCharacteristicTypes.Types",
        "ChartOfAccounts.Ledger",
    ]);
    let dir = fixture(
        &format!("{owners}{LOCK}"),
        "",
        "<Catalog>Third</Catalog><ChartOfCharacteristicTypes>Types</ChartOfCharacteristicTypes><ChartOfAccounts>Ledger</ChartOfAccounts>",
    );
    write(
        &dir,
        "src/Catalogs/Other.xml",
        "Catalog",
        "Other",
        &list(&["Catalog.Third"]),
        "",
    );
    write(
        &dir,
        "src/Catalogs/Third.xml",
        "Catalog",
        "Third",
        "<Owners/>",
        "",
    );
    write(
        &dir,
        "src/ChartsOfCharacteristicTypes/Types.xml",
        "ChartOfCharacteristicTypes",
        "Types",
        "<Synonym><v:item><v:lang>ru</v:lang><v:content>Виды</v:content></v:item><v:item><v:lang>en</v:lang><v:content>Types</v:content></v:item></Synonym>",
        "",
    );
    write(
        &dir,
        "src/ChartsOfAccounts/Ledger.xml",
        "ChartOfAccounts",
        "Ledger",
        "",
        "",
    );
    let before = super::super::bytes(&dir.0);
    for lang in ["ru-RU", "en-US"] {
        let c = inspect(&dir, OWNER, lang, false);
        assert_eq!(inspect(&dir, OWNER, lang, true), c);
        let mut client = Client::new(lang);
        client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"owners","version":"1"},"locale":lang,"allowPropertyEdits":true}));
        let open = client.open(&dir.0);
        let request = || context(&open, json!({"objectId":OWNER}));
        let r = client.ok("metadata/properties", request());
        assert_eq!(property(&r, "Owners"), property(&c, "Owners"));
        assert_eq!(
            property(&r, "DataLockFields"),
            property(&c, "DataLockFields")
        );
        for (row, target) in rows(&r).iter().zip([
            "catalog:Other",
            "chart-of-characteristic-types:Types",
            "chart-of-accounts:Ledger",
        ]) {
            assert_eq!(row["presentation"]["target"], target);
            let reveal = client.ok(
                "metadata/reveal",
                context(&open, json!({"objectId":target})),
            );
            assert_eq!(
                reveal["ancestry"].as_array().unwrap().last().unwrap()["objectId"],
                target
            );
        }
        assert_eq!(rows(&r).len(), 3);
        assert_eq!(rows(&r)[1]["presentation"]["caption"]["ru-RU"], "Виды");
        assert_eq!(
            property(&r, "DataLockFields")["value"]["fields"][0]["presentation"]["target"],
            OWNER
        );
        let other = client.ok(
            "metadata/properties",
            context(&open, json!({"objectId":"catalog:Other"})),
        );
        assert_eq!(rows(&other).len(), 1);
        assert_eq!(rows(&other)[0]["presentation"]["target"], "catalog:Third");
        let third = client.ok(
            "metadata/properties",
            context(&open, json!({"objectId":"catalog:Third"})),
        );
        assert_raw(property(&third, "Owners"));
        let edit = client.ok("metadata/propertyEditing", request());
        let mut expected = context(&open, c["editing"].clone());
        expected["eventSequence"] = json!("0");
        assert_eq!(edit, expected);
        client.finish();
        assert_eq!(super::super::bytes(&dir.0), before);
    }
}
#[test]
fn wrong_shapes_domains_self_and_duplicates_never_fall_back() {
    let valid = list(&["Catalog.Other"]);
    for props in [
        list(&["Document.Order"]),
        list(&["Catalog.Companies"]),
        list(&["Catalog.companies"]),
        list(&["Catalog.Other.Attribute.TaxId"]),
        list(&["Catalog.Other", "Catalog.other"]),
        "<Owners><r:Item>Catalog.Other</r:Item></Owners>".into(),
        "<Owners><r:Item t:type='r:MDObjectRef' custom='1'>Catalog.Other</r:Item></Owners>".into(),
        format!("<Wrapper>{valid}</Wrapper>"),
        format!("{valid}<Owners/>"),
        valid.replace("<Owners>", "<Owners custom='1'>"),
        valid.replace("<Owners>", "<Owners xmlns='urn:foreign'>"),
        format!(
            "<Owners>{}</Owners>",
            "<r:Item t:type='r:MDObjectRef'>Catalog.Other</r:Item>".repeat(1025)
        ),
    ] {
        let dir = fixture(&props, "", "<Document>Order</Document>");
        for p in read_sheet(&dir, OWNER)["properties"].as_array().unwrap() {
            if matches!(p["key"]["name"].as_str(), Some("Owners" | "Wrapper")) {
                assert_raw(p);
            }
        }
        let c = inspect(&dir, OWNER, "en-US", false);
        assert_eq!(inspect(&dir, OWNER, "en-US", true), c);
    }
    let dir = fixture(&valid, "", "");
    super::make_extension(&dir);
    assert_raw(property(&read_sheet(&dir, OWNER), "Owners"));
}
#[test]
fn incomplete_owner_list_never_enables_the_standard_owner_field() {
    let dir = fixture(
        &format!("{}{LOCK}", list(&["Catalog.Other", "Catalog.Missing"])),
        "",
        "",
    );
    let sheet = read_sheet(&dir, OWNER);
    assert_eq!(rows(&sheet)[0]["presentation"]["target"], "catalog:Other");
    assert!(rows(&sheet)[1]["presentation"].get("target").is_none());
    assert_raw(property(&sheet, "DataLockFields"));
    let dir = fixture(
        &format!("{}{LOCK}", list(&["Catalog.Other"])),
        "",
        "<Catalog>other</Catalog>",
    );
    let sheet = read_sheet(&dir, OWNER);
    assert!(rows(&sheet)[0]["presentation"].get("target").is_none());
    assert_raw(property(&sheet, "DataLockFields"));
    let dir = fixture(&format!("{}{LOCK}", list(&["Catalog.Other"])), "", "");
    fs::write(dir.0.join("src/Catalogs/Other.xml"), "<broken").unwrap();
    let sheet = read_sheet(&dir, OWNER);
    assert!(rows(&sheet)[0]["presentation"].get("target").is_none());
    assert_raw(property(&sheet, "DataLockFields"));
}
