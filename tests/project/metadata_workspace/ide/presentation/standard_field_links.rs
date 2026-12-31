//! Existing saved standard field links are identical in root and virtual read-only cards.
use super::input_by_string::{fixture, write};
use super::{Client, TestDir, assert_raw, context, inspect, json, property, read_sheet};
use serde_json::Value;
const CATALOG: &str = "catalog:Companies";
const REGISTER: &str = "accounting-register:Entries";
const OWNERS: &str = "<Owners><r:Item t:type='r:MDObjectRef'>Catalog.Other</r:Item></Owners>";
pub(super) fn choice(raw: &str) -> String {
    format!(
        "<r:ChoiceParameterLinks><r:Link><r:Name>Отбор.Владелец</r:Name><r:DataPath t:type='s:string'>{raw}</r:DataPath><r:ValueChange>Clear</r:ValueChange></r:Link></r:ChoiceParameterLinks>"
    )
}
fn type_link(raw: &str) -> String {
    format!("<r:LinkByType><r:DataPath>{raw}</r:DataPath><r:LinkItem>1</r:LinkItem></r:LinkByType>")
}
pub(super) fn saved(name: &str, field: &str) -> String {
    format!("<r:StandardAttribute name='{name}'>{field}</r:StandardAttribute>")
}
pub(super) fn catalog(overrides: &str, owners: &str) -> TestDir {
    fixture(
        &format!(
            "<Hierarchical>false</Hierarchical>{owners}<StandardAttributes>{overrides}</StandardAttributes>"
        ),
        "",
        "",
    )
}
fn accounting(count: u32) -> TestDir {
    let dir = TestDir::new();
    crate::project::metadata_workspace::standard_attributes::accounting::fixture(&dir.0, count);
    let values = (1..=3).fold(String::new(), |mut s, n| {
        s.push_str(&saved(
            &format!("ExtDimension{n}"),
            &type_link("AccountingRegister.Entries.StandardAttribute.Account"),
        ));
        s
    });
    write(
        &dir,
        "src/AccountingRegisters/Entries.xml",
        "AccountingRegister",
        "Entries",
        &format!(
            "<ChartOfAccounts>ChartOfAccounts.Main</ChartOfAccounts><Correspondence>true</Correspondence><StandardAttributes>{values}</StandardAttributes>"
        ),
        "",
    );
    dir
}
pub(super) fn root_link(v: &Value, index: usize) -> &Value {
    &property(v, "StandardAttributes")["value"]["fields"][index]["value"]["fields"][0]
}
fn data(v: &Value, choice: bool) -> &Value {
    if choice {
        &v["value"]["fields"][0]["value"]["fields"][1]
    } else {
        &v["value"]["fields"][0]
    }
}
pub(super) fn group(client: &mut Client, open: &Value, id: &str) -> Value {
    client.ok(
        "metadata/children",
        context(open, json!({"node":{"kind":"object","objectId":id}})),
    );
    client.ok("metadata/children",context(open,json!({"node":{"kind":"collection","owner":id,"collection":{"kind":"standardAttributes"}}})))
}
pub(super) fn virtual_sheet(client: &mut Client, open: &Value, id: &str, name: &str) -> Value {
    let node = json!({"kind":"standardAttribute","owner":id,"name":name});
    let v = client.ok("metadata/properties", context(open, json!({"node":node})));
    assert_eq!(v["readOnly"], true);
    assert_eq!(v["sourceAvailable"], false);
    let denied = client.request(
        "metadata/propertyEditing",
        context(open, json!({"node":node})),
    );
    assert_eq!(denied["error"]["code"], -32602);
    v
}
#[test]
fn saved_parent_link_and_numbered_dimensions_share_exact_virtual_targets() {
    let fixtures = [
        (
            catalog(
                &saved(
                    "Parent",
                    &choice("Catalog.Companies.StandardAttribute.Owner"),
                ),
                OWNERS,
            ),
            CATALOG,
            vec!["Parent"],
            "ChoiceParameterLinks",
            "Владелец",
            true,
        ),
        (
            accounting(3),
            REGISTER,
            vec!["ExtDimension1", "ExtDimension2", "ExtDimension3"],
            "LinkByType",
            "Счёт",
            false,
        ),
    ];
    for (dir, id, names, kind, caption, choice) in fixtures {
        let before = super::super::bytes(&dir.0);
        for lang in ["ru-RU", "en-US"] {
            let c = inspect(&dir, id, lang, false);
            assert_eq!(inspect(&dir, id, lang, true), c);
            let mut client = Client::new(lang);
            client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"standard-links","version":"1"},"locale":lang,"allowPropertyEdits":true}));
            let open = client.open(&dir.0);
            let request = || context(&open, json!({"objectId":id}));
            let r = client.ok("metadata/properties", request());
            assert_eq!(
                property(&r, "StandardAttributes"),
                property(&c, "StandardAttributes")
            );
            group(&mut client, &open, id);
            for (i, name) in names.iter().enumerate() {
                let v = virtual_sheet(&mut client, &open, id, name);
                let actual = &data(property(&v, kind), choice)["presentation"];
                let expected = &data(root_link(&r, i), choice)["presentation"];
                assert_eq!(actual, expected);
                assert_eq!(actual["target"], id);
                assert_eq!(actual["caption"]["ru-RU"], caption);
                let reveal = client.ok("metadata/reveal", context(&open, json!({"objectId":id})));
                assert_eq!(
                    reveal["ancestry"].as_array().unwrap().last().unwrap()["objectId"],
                    id
                );
            }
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
fn malformed_scope_and_unavailable_standard_owners_do_not_navigate() {
    for (override_row, owners) in [
        (
            saved("Parent", &choice("Catalog.Other.StandardAttribute.Owner")),
            OWNERS,
        ),
        (
            saved(
                "Parent",
                &choice("Catalog.Companies.StandardAttribute.Description"),
            ),
            OWNERS,
        ),
        (
            saved(
                "Parent",
                &choice("Catalog.Companies.StandardAttribute.Owner"),
            ),
            "",
        ),
        (
            saved(
                "Parent",
                &choice("Catalog.Companies.StandardAttribute.Owner"),
            ),
            "<Owners><r:Item t:type='r:MDObjectRef'>Catalog.Missing</r:Item></Owners>",
        ),
        (
            saved(
                "Parent",
                &choice("Catalog.Companies.StandardAttribute.Owner"),
            )
            .replace("name='Parent'", "name='Parent' extra='1'"),
            OWNERS,
        ),
    ] {
        let dir = catalog(&override_row, owners);
        assert_raw(data(root_link(&read_sheet(&dir, CATALOG), 0), true));
    }
    let valid = saved(
        "Parent",
        &choice("Catalog.Companies.StandardAttribute.Owner"),
    );
    let dir = catalog(&format!("{valid}{valid}"), OWNERS);
    let v = read_sheet(&dir, CATALOG);
    assert_raw(data(root_link(&v, 0), true));
    assert_raw(data(root_link(&v, 1), true));
    let dir = catalog(&valid, OWNERS);
    super::make_extension(&dir);
    assert_raw(data(root_link(&read_sheet(&dir, CATALOG), 0), true));
}
#[test]
fn accounting_link_does_not_invent_unavailable_dynamic_standard_field() {
    let dir = accounting(1);
    let r = read_sheet(&dir, REGISTER);
    assert_eq!(
        data(root_link(&r, 0), false)["presentation"]["target"],
        REGISTER
    );
    assert_raw(data(root_link(&r, 1), false));
    assert_raw(data(root_link(&r, 2), false));
    let mut client = Client::new("en-US");
    client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"standard-link-context","version":"1"},"locale":"en-US"}));
    let open = client.open(&dir.0);
    let g = group(&mut client, &open, REGISTER);
    assert!(
        !g["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n["id"]["name"] == "ExtDimension2")
    );
    client.finish();
}
