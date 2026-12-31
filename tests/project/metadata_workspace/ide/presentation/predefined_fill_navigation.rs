//! The saved name identifies one item in the declared predefined payload, including nested items.
use super::input_by_string::{fixture, write};
use super::{Client, TestDir, assert_raw, context, inspect, json, property, read_sheet};
use std::fs;
const CURRENT: &str = "catalog:Companies/attribute:State";
pub(super) fn item(name: &str, n: u64, children: &str) -> String {
    format!(
        "<Item id='aaaaaaaa-aaaa-4aaa-8aaa-{n:012x}'><Name>{name}</Name><Description>Название {name}</Description>{children}</Item>"
    )
}
fn payload(dir: &TestDir, relative: &str, body: &str) {
    let p = dir.0.join(relative);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p,format!("<PredefinedData xmlns='http://v8.1c.ru/8.3/xcf/predef' version='2.20'>{body}</PredefinedData>")).unwrap();
}
pub(super) fn sample(
    fill: &str,
    catalog_items: &str,
    account_items: &str,
    characteristic_items: &str,
) -> TestDir {
    let attr = format!(
        "<Attribute uuid='22222222-2222-4222-8222-222222222222'><Properties><Name>State</Name>{fill}</Properties></Attribute>"
    );
    let dir = fixture(
        "",
        &attr,
        "<ChartOfAccounts>Ledger</ChartOfAccounts><ChartOfCharacteristicTypes>Types</ChartOfCharacteristicTypes>",
    );
    write(
        &dir,
        "src/ChartsOfAccounts/Ledger.xml",
        "ChartOfAccounts",
        "Ledger",
        "",
        "",
    );
    write(
        &dir,
        "src/ChartsOfCharacteristicTypes/Types.xml",
        "ChartOfCharacteristicTypes",
        "Types",
        "",
        "",
    );
    payload(&dir, "src/Catalogs/Other/Ext/Predefined.xml", catalog_items);
    payload(
        &dir,
        "src/ChartsOfAccounts/Ledger/Ext/Predefined.xml",
        account_items,
    );
    payload(
        &dir,
        "src/ChartsOfCharacteristicTypes/Types/Ext/Predefined.xml",
        characteristic_items,
    );
    dir
}
fn fill(raw: &str) -> String {
    format!("<FillValue t:type='r:DesignTimeRef'>{raw}</FillValue>")
}
#[test]
fn direct_and_nested_items_resolve_in_all_transports_and_reveal_lazily() {
    let direct = item("Active", 1, "");
    let nested = item("Folder", 2, &format!("<ChildItems>{direct}</ChildItems>"));
    for (raw, target, detail) in [
        (
            "Catalog.Other.Active",
            "catalog:Other/predefined-item:Active",
            "Other",
        ),
        (
            "ChartOfAccounts.Ledger.Active",
            "chart-of-accounts:Ledger/predefined-item:Folder/predefined-item:Active",
            "Ledger",
        ),
        (
            "ChartOfCharacteristicTypes.Types.Active",
            "chart-of-characteristic-types:Types/predefined-item:Active",
            "Types",
        ),
    ] {
        let dir = sample(&fill(raw), &direct, &nested, &direct);
        let before = super::super::bytes(&dir.0);
        for lang in ["ru-RU", "en-US"] {
            let c = inspect(&dir, CURRENT, lang, false);
            assert_eq!(inspect(&dir, CURRENT, lang, true), c);
            let mut client = Client::new(lang);
            client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"predefined-fill","version":"1"},"locale":lang,"allowPropertyEdits":true}));
            let open = client.open(&dir.0);
            let request = || context(&open, json!({"objectId":CURRENT}));
            let r = client.ok("metadata/properties", request());
            let f = property(&r, "FillValue");
            assert_eq!(f, property(&c, "FillValue"));
            assert_eq!(f["value"]["text"], raw);
            assert_eq!(f["presentation"]["target"], target);
            assert_eq!(
                f["presentation"]["caption"],
                json!({"ru-RU":"Название Active","en-US":"Название Active"})
            );
            assert_eq!(
                f["presentation"]["detail"],
                json!({"ru-RU":detail,"en-US":detail})
            );
            let reveal = client.ok(
                "metadata/reveal",
                context(&open, json!({"objectId":target})),
            );
            assert_eq!(
                reveal["ancestry"].as_array().unwrap().last().unwrap()["objectId"],
                target
            );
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
fn duplicate_casefold_missing_and_malformed_payloads_do_not_navigate() {
    let raw = "Catalog.Other.Active";
    let direct = item("Active", 1, "");
    let nested = item(
        "Folder",
        2,
        &format!("<ChildItems>{}</ChildItems>", item("active", 3, "")),
    );
    let dir = sample(&fill(raw), &format!("{direct}{nested}"), "", "");
    assert_eq!(
        property(&read_sheet(&dir, CURRENT), "FillValue")["presentation"]["status"],
        "unavailable"
    );
    let dir = sample(&fill(raw), "", "", "");
    assert_eq!(
        property(&read_sheet(&dir, CURRENT), "FillValue")["presentation"]["status"],
        "missing"
    );
    let dir = sample(&fill(raw), &direct, "", "");
    fs::write(
        dir.0.join("src/Catalogs/Other/Ext/Predefined.xml"),
        "<broken>",
    )
    .unwrap();
    assert_eq!(
        property(&read_sheet(&dir, CURRENT), "FillValue")["presentation"]["status"],
        "unavailable"
    );
    for malformed in [
        fill("Catalog.Other.Active ").replace("t:type=", "custom='1' t:type="),
        fill("Catalog. Other.Active"),
        fill(raw).repeat(2),
    ] {
        let dir = sample(&malformed, &direct, "", "");
        let r = read_sheet(&dir, CURRENT);
        for p in r["properties"].as_array().unwrap() {
            assert_raw(p);
        }
    }
}
#[test]
fn warm_payload_change_does_not_keep_previous_target() {
    let dir = sample(
        &fill("Catalog.Other.Active"),
        &item("Active", 1, ""),
        "",
        "",
    );
    let mut client = Client::new("ru-RU");
    client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"predefined-fill-warm","version":"1"},"locale":"ru-RU","allowPropertyEdits":true}));
    let open = client.open(&dir.0);
    let request = || context(&open, json!({"objectId":CURRENT}));
    let r = client.ok("metadata/properties", request());
    assert_eq!(
        property(&r, "FillValue")["presentation"]["target"],
        "catalog:Other/predefined-item:Active"
    );
    payload(
        &dir,
        "src/Catalogs/Other/Ext/Predefined.xml",
        &item("Inactive", 2, ""),
    );
    let r = client.ok("metadata/properties", request());
    assert!(
        property(&r, "FillValue")["presentation"]
            .get("target")
            .is_none()
    );
    client.finish();
}
