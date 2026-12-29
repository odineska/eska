//! The explicit empty reference is a saved value, never a navigable object or runtime check.
use super::type_link_navigation::make;
use super::{Client, assert_raw, context, inspect, json, property, read_sheet};

const CURRENT: &str = "document:Order/attribute:Dependent";
const FILL: &str = "<FillValue t:type='r:DesignTimeRef'>Catalog.Other.EmptyRef</FillValue>";

#[test]
fn observed_empty_reference_literals_have_same_caption_in_all_interfaces() {
    for raw in [
        "Catalog.Other.EmptyRef",
        "Enum.Status.EmptyRef",
        "ChartOfCharacteristicTypes.Characteristics.EmptyRef",
        "ChartOfAccounts.Ledger.EmptyRef",
        "Document.Order.EmptyRef",
        "BusinessProcess.Dispatch.EmptyRef",
        // Presentation of the explicit literal does not claim a target exists.
        "Catalog.NotRegistered.EmptyRef",
    ] {
        let dir = make(
            &format!("<FillValue t:type='r:DesignTimeRef'>{raw}</FillValue>"),
            "",
            "",
        );
        let before = super::super::bytes(&dir.0);
        for lang in ["ru-RU", "en-US"] {
            let c = inspect(&dir, CURRENT, lang, false);
            assert_eq!(inspect(&dir, CURRENT, lang, true), c);
            let mut client = Client::new(lang);
            client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"empty-fill","version":"1"},"locale":lang,"allowPropertyEdits":true}));
            let open = client.open(&dir.0);
            let request = || context(&open, json!({"objectId":CURRENT}));
            let r = client.ok("metadata/properties", request());
            let f = property(&r, "FillValue");
            assert_eq!(f, property(&c, "FillValue"));
            assert_eq!(f["value"]["text"], raw);
            assert_eq!(
                f["presentation"],
                json!({"kind":"empty","caption":{"ru-RU":"Пустая ссылка","en-US":"Empty reference"}})
            );
            assert!(f["presentation"].get("target").is_none());
            let edit = client.ok("metadata/propertyEditing", request());
            let mut expected = context(&open, c["editing"].clone());
            expected["eventSequence"] = json!("0");
            assert_eq!(edit, expected);
            client.finish();
            assert_eq!(super::super::bytes(&dir.0), before);
        }
    }
}

#[test]
fn malformed_or_ambiguous_empty_reference_is_not_relabelled() {
    for fill in [
        FILL.replace("Other", " Other"),
        FILL.replace("EmptyRef", "EmptyRef.Child"),
        FILL.replace("EmptyRef", "EmptyRef "),
        FILL.replace("Catalog.Other", " Catalog.Other"),
        FILL.replace("t:type=", "custom='1' t:type="),
        FILL.replace("<FillValue ", "<FillValue xmlns='urn:foreign' "),
        FILL.repeat(2),
        "<FillValue>Catalog.Other.EmptyRef</FillValue>".to_owned(),
    ] {
        let dir = make(&fill, "", "");
        let r = read_sheet(&dir, CURRENT);
        for p in r["properties"].as_array().unwrap() {
            assert_raw(p);
        }
        assert_eq!(
            inspect(&dir, CURRENT, "en-US", false)["properties"],
            r["properties"]
        );
    }
}

#[test]
fn unobserved_and_nonempty_values_keep_the_previous_projection() {
    let dir = make(
        "<FillValue t:type='r:DesignTimeRef'>Task.Assignment.EmptyRef</FillValue>",
        "",
        "",
    );
    let r = read_sheet(&dir, CURRENT);
    assert_eq!(property(&r, "FillValue")["presentation"]["kind"], "empty");
    assert_raw(property(
        &inspect(&dir, CURRENT, "en-US", false),
        "FillValue",
    ));
    let dir = make(
        "<FillValue t:type='r:DesignTimeRef'>Catalog.Other.Main</FillValue>",
        "",
        "",
    );
    assert_ne!(
        property(&read_sheet(&dir, CURRENT), "FillValue")["presentation"]["kind"],
        "empty"
    );
    let missing = inspect(&dir, CURRENT, "en-US", false);
    assert_eq!(
        property(&missing, "FillValue")["presentation"]["status"],
        "missing"
    );
    assert!(
        property(&missing, "FillValue")["presentation"]
            .get("target")
            .is_none()
    );
    let dir = make(FILL, "", "");
    super::make_extension(&dir);
    assert_raw(property(
        &inspect(&dir, CURRENT, "en-US", false),
        "FillValue",
    ));
}
