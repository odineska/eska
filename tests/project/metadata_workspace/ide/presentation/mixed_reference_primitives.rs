//! Explicit mixed types keep primitive constraints and revalidate named targets.
use super::input_by_string::{fixture, write};
use super::{Client, TestDir, assert_raw, context, inspect, json, property, read_sheet};
use std::fs;
const ID: &str = "catalog:Companies/attribute:Mixed";
const TYPE: &str = "<Type><v:Type>c:CatalogRef.Probe</v:Type><v:Type>s:string</v:Type><v:Type>c:CatalogRef.Other</v:Type><v:StringQualifiers><v:Length>100</v:Length><v:AllowedLength>Variable</v:AllowedLength></v:StringQualifiers></Type>";
fn sample(ty: &str, extra: bool) -> TestDir {
    let suffix = if extra {
        "<Catalog>Extra</Catalog>"
    } else {
        ""
    };
    let dir = fixture(
        "",
        &format!(
            "<Attribute uuid='22222222-2222-4222-8222-222222222222'><Properties><Name>Mixed</Name>{ty}</Properties></Attribute>"
        ),
        &format!("<Catalog>Probe</Catalog>{suffix}"),
    );
    write(&dir, "src/Catalogs/Probe.xml", "Catalog", "Probe", "", "");
    if extra {
        write(&dir, "src/Catalogs/Extra.xml", "Catalog", "Extra", "", "");
    }
    dir
}
#[test]
fn mixed_reference_primitives_preserve_order_constraints_and_explicit_union() {
    let dir = sample(TYPE, false);
    let extra = sample(TYPE, true);
    let before = super::super::bytes(&dir.0);
    for lang in ["ru-RU", "en-US"] {
        let cli = inspect(&dir, ID, lang, false);
        assert_eq!(cli, inspect(&dir, ID, lang, true));
        let r = property(&cli, "Type");
        let mut client = Client::new(lang);
        client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"mixed-type","version":"1"},"locale":lang,"allowPropertyEdits":true}));
        let open = client.open(&dir.0);
        let req = || context(&open, json!({"objectId":ID}));
        assert_eq!(
            r,
            property(&client.ok("metadata/properties", req()), "Type")
        );
        let items = r["presentation"]["items"].as_array().unwrap();
        assert_eq!(items.len(), 3);
        assert_eq!(items[0]["target"], "catalog:Probe");
        assert_eq!(
            items[1]["constraints"],
            json!({"kind":"string","length":100,"allowedLength":"Variable"})
        );
        assert!(items[1].get("target").is_none());
        assert_eq!(items[2]["target"], "catalog:Other");
        assert_eq!(r, property(&inspect(&extra, ID, lang, false), "Type"));
        let mut expected = context(&open, cli["editing"].clone());
        expected["eventSequence"] = json!("0");
        assert_eq!(client.ok("metadata/propertyEditing", req()), expected);
        client.finish();
    }
    assert_eq!(super::super::bytes(&dir.0), before);
}
#[test]
fn mixed_reference_primitives_clear_stale_link_but_keep_constraint_and_sibling() {
    let dir = sample(TYPE, false);
    let mut client = Client::new("en-US");
    client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"mixed-stale","version":"1"},"locale":"en-US"}));
    let open = client.open(&dir.0);
    let req = || context(&open, json!({"objectId":ID}));
    assert_eq!(
        property(&client.ok("metadata/properties", req()), "Type")["presentation"]["items"][0]["target"],
        "catalog:Probe"
    );
    fs::write(dir.0.join("src/Catalogs/Probe.xml"), "<broken>").unwrap();
    let res = client.ok("metadata/properties", req());
    let items = property(&res, "Type")["presentation"]["items"]
        .as_array()
        .unwrap();
    assert!(items[0].get("target").is_none());
    assert_eq!(items[0]["status"], "unavailable");
    assert_eq!(
        items[1]["constraints"],
        json!({"kind":"string","length":100,"allowedLength":"Variable"})
    );
    assert_eq!(items[2]["target"], "catalog:Other");
    assert_eq!(
        property(&res, "Type"),
        property(&inspect(&dir, ID, "en-US", true), "Type")
    );
    client.finish();
}
#[test]
fn mixed_reference_primitives_invalid_shape_is_raw_dynamic_set_is_not_expanded() {
    for ty in [
        TYPE.replace("<Type>", "<Type extra='1'>"),
        TYPE.replace(">100<", ">-1<"),
        TYPE.replace("<v:AllowedLength>Variable</v:AllowedLength>", ""),
        TYPE.replace("CatalogRef.Other", "CatalogRef.Probe"),
        TYPE.replace("CatalogRef.Other", "CatalogRef.probe"),
        TYPE.replace("v:StringQualifiers", "r:StringQualifiers"),
        TYPE.repeat(2),
    ] {
        let dir = sample(&ty, false);
        let r = read_sheet(&dir, ID);
        for f in r["properties"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|p| p["key"]["name"] == "Type")
        {
            assert_raw(f);
        }
    }
    let dynamic = sample(
        "<Type><v:Type>c:CatalogRef.Probe</v:Type><v:TypeSet>c:CatalogRef</v:TypeSet></Type>",
        true,
    );
    let r = read_sheet(&dynamic, ID);
    let items = property(&r, "Type")["presentation"]["items"]
        .as_array()
        .unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["target"], "catalog:Probe");
    assert!(items[1].get("target").is_none());
    assert!(!items.iter().any(|row| row["target"] == "catalog:Extra"));
    assert_raw(property(&inspect(&dynamic, ID, "en-US", false), "Type"));
}
