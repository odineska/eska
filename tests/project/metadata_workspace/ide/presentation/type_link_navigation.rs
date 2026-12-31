//! Read navigation preserves the native writer's reviewed owner and row scopes.
use super::input_by_string::{fixture, write};
use super::{Client, TestDir, assert_raw, context, inspect, json, property, read_sheet};
use serde_json::Value;
const CURRENT: &str = "document:Order/attribute:Dependent";
fn attr(name: &str, props: &str, uuid: &str) -> String {
    format!(
        "<Attribute uuid='{uuid}'><Properties><Name>{name}</Name>{props}</Properties></Attribute>"
    )
}
fn link(path: &str, item: &str) -> String {
    format!(
        "<LinkByType><r:DataPath>{path}</r:DataPath><r:LinkItem>{item}</r:LinkItem></LinkByType>"
    )
}
fn section(name: &str, children: &str, uuid: &str) -> String {
    format!(
        "<TabularSection uuid='{uuid}'><Properties><Name>{name}</Name></Properties><ChildObjects>{children}</ChildObjects></TabularSection>"
    )
}
fn source(dir: &TestDir, current: &str, root: &str, extra: &str) {
    let a = attr("Source", "", "22222222-2222-4222-8222-222222222222");
    let b = attr("Dependent", current, "33333333-3333-4333-8333-333333333333");
    let items = format!(
        "{}{}{}{}",
        attr("Source", "", "44444444-4444-4444-8444-444444444444"),
        attr(
            "SameRow",
            &link("Document.Order.TabularSection.Items.Attribute.Source", "1"),
            "55555555-5555-4555-8555-555555555555"
        ),
        attr(
            "Header",
            &link("Document.Order.Attribute.Source", "2"),
            "66666666-6666-4666-8666-666666666666"
        ),
        attr(
            "WrongRow",
            &link("Document.Order.TabularSection.Other.Attribute.Source", "3"),
            "77777777-7777-4777-8777-777777777777"
        )
    );
    let rows = section("Items", &items, "88888888-8888-4888-8888-888888888888");
    let other = section(
        "Other",
        &attr("Source", "", "99999999-9999-4999-8999-999999999999"),
        "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",
    );
    write(
        dir,
        "src/Documents/Order.xml",
        "Document",
        "Order",
        root,
        &format!("{a}{b}{rows}{other}{extra}"),
    );
}
pub(super) fn make(current: &str, root: &str, extra: &str) -> TestDir {
    let dir = fixture("", "", "<Document>Order</Document>");
    source(&dir, current, root, extra);
    dir
}
fn data(v: &Value) -> &Value {
    &property(v, "LinkByType")["value"]["fields"][0]
}
#[test]
fn exact_same_row_and_owner_paths_match_all_interfaces_and_edit_schema() {
    let dir = make(
        &link("Document.Order.Attribute.Source", "0"),
        "<NumberLength>9</NumberLength>",
        "",
    );
    let before = super::super::bytes(&dir.0);
    for lang in ["ru-RU", "en-US"] {
        let mut client = Client::new(lang);
        client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"type-link","version":"1"},"locale":lang,"allowPropertyEdits":true}));
        let open = client.open(&dir.0);
        for (id, target) in [
            (CURRENT, "document:Order/attribute:Source"),
            (
                "document:Order/tabular-section:Items/attribute:SameRow",
                "document:Order/tabular-section:Items/attribute:Source",
            ),
            (
                "document:Order/tabular-section:Items/attribute:Header",
                "document:Order/attribute:Source",
            ),
        ] {
            let c = inspect(&dir, id, lang, false);
            assert_eq!(inspect(&dir, id, lang, true), c);
            let request = || context(&open, json!({"objectId":id}));
            let r = client.ok("metadata/properties", request());
            assert_eq!(property(&r, "LinkByType"), property(&c, "LinkByType"));
            assert_eq!(data(&r)["presentation"]["target"], target);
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
        }
        let r = client.ok(
            "metadata/properties",
            context(
                &open,
                json!({"objectId":"document:Order/tabular-section:Items/attribute:WrongRow"}),
            ),
        );
        assert_raw(data(&r));
        client.finish();
        assert_eq!(super::super::bytes(&dir.0), before);
    }
}
#[test]
fn standard_source_uses_existing_available_field_domain() {
    let l = link("Document.Order.StandardAttribute.Number", "1");
    let dir = make(
        &l,
        "<NumberLength>9</NumberLength><NumberType>String</NumberType>",
        "",
    );
    let c = inspect(&dir, CURRENT, "ru-RU", false);
    assert_eq!(data(&c)["presentation"]["target"], "document:Order");
    assert_eq!(data(&c)["presentation"]["caption"]["ru-RU"], "Номер");
    assert_eq!(inspect(&dir, CURRENT, "ru-RU", true), c);
    for root in [
        "<NumberLength>0</NumberLength>",
        "<NumberLength>9</NumberLength><NumberLength>0</NumberLength>",
        "<NumberType>Wrong</NumberType><NumberLength>9</NumberLength>",
    ] {
        let dir = make(&l, root, "");
        assert_raw(data(&read_sheet(&dir, CURRENT)));
    }
}
#[test]
fn invalid_self_cross_row_index_and_opaque_paths_remain_raw() {
    for props in [
        link("Catalog.Other.Attribute.TaxId", "0"),
        link("Document.Order.Attribute.Dependent", "0"),
        link("Document.Order.TabularSection.Items.Attribute.Source", "0"),
        link("0:1234/0:5678", "0"),
        link("Document.Order.Attribute.Source", "-1"),
        link("Document.Order.Attribute.Source", "4294967296"),
        link("Document.Order.Attribute.Source", "1")
            .replace("<r:DataPath>", "<r:DataPath t:type='r:MDObjectRef'>"),
    ] {
        let dir = make(&props, "", "");
        assert_raw(data(&read_sheet(&dir, CURRENT)));
    }
    let valid = link("Document.Order.Attribute.Source", "0");
    for props in [
        format!("<Wrapper>{valid}</Wrapper>"),
        format!("{valid}<LinkByType/>"),
        valid.replace("<LinkByType>", "<LinkByType xmlns='urn:foreign'>"),
    ] {
        let dir = make(&props, "", "");
        for p in read_sheet(&dir, CURRENT)["properties"].as_array().unwrap() {
            if matches!(p["key"]["name"].as_str(), Some("LinkByType" | "Wrapper")) {
                assert_raw(p);
            }
        }
    }
    let duplicate = attr("source", "", "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb");
    let dir = make(&valid, "", &duplicate);
    assert!(
        data(&read_sheet(&dir, CURRENT))["presentation"]
            .get("target")
            .is_none()
    );
    let dir = make(&valid, "", "");
    super::make_extension(&dir);
    assert_raw(data(&read_sheet(&dir, CURRENT)));
}
