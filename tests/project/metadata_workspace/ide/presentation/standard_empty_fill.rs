//! Saved standard attribute empty literals agree in root and virtual cards.
use super::input_by_string::{fixture, write};
use super::standard_field_links::{catalog, choice, group, root_link, saved, virtual_sheet};
use super::{Client, assert_raw, context, inspect, json, property, read_sheet};
const CATALOG: &str = "catalog:Companies";
const RAW: &str = "Catalog.Companies.EmptyRef";
const OWNERS: &str = "<Owners><r:Item t:type='r:MDObjectRef'>Catalog.Other</r:Item></Owners>";
fn fill(raw: &str) -> String {
    format!("<r:FillValue t:type='r:DesignTimeRef'>{raw}</r:FillValue>")
}
#[test]
fn exact_saved_profiles_have_same_localized_literal_everywhere() {
    let overrides = format!(
        "{}{}{}",
        saved(
            "Parent",
            &format!(
                "{}{}",
                fill(RAW),
                choice("Catalog.Companies.StandardAttribute.Owner")
            )
        ),
        saved("Owner", &fill("Catalog.Other.EmptyRef")),
        saved("Ref", &fill("Catalog.Companies.EmptyRef"))
    );
    let dir = fixture(
        &format!(
            "<Hierarchical>true</Hierarchical>{OWNERS}<StandardAttributes>{overrides}</StandardAttributes>"
        ),
        "",
        "<ChartOfAccounts>Ledger</ChartOfAccounts><ChartOfCharacteristicTypes>Types</ChartOfCharacteristicTypes><BusinessProcess>Flow</BusinessProcess><Task>Action</Task>",
    );
    for (path, kind, name, standard, raw) in [
        (
            "src/ChartsOfAccounts/Ledger.xml",
            "ChartOfAccounts",
            "Ledger",
            "Parent",
            "ChartOfAccounts.Unregistered.EmptyRef",
        ),
        (
            "src/ChartsOfCharacteristicTypes/Types.xml",
            "ChartOfCharacteristicTypes",
            "Types",
            "Parent",
            "ChartOfCharacteristicTypes.Types.EmptyRef",
        ),
        (
            "src/BusinessProcesses/Flow.xml",
            "BusinessProcess",
            "Flow",
            "HeadTask",
            "Task.Action.EmptyRef",
        ),
    ] {
        write(
            &dir,
            path,
            kind,
            name,
            &format!(
                "<StandardAttributes>{}</StandardAttributes>",
                saved(standard, &fill(raw))
            ),
            "",
        );
    }
    let before = super::super::bytes(&dir.0);
    for lang in ["ru-RU", "en-US"] {
        let mut client = Client::new(lang);
        client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"standard-empty","version":"1"},"locale":lang,"allowPropertyEdits":true}));
        let open = client.open(&dir.0);
        for (id, names) in [
            (CATALOG, vec!["Parent", "Owner", "Ref"]),
            ("chart-of-accounts:Ledger", vec!["Parent"]),
            ("chart-of-characteristic-types:Types", vec!["Parent"]),
            ("business-process:Flow", vec!["HeadTask"]),
        ] {
            let c = inspect(&dir, id, lang, false);
            assert_eq!(inspect(&dir, id, lang, true), c);
            let r = client.ok(
                "metadata/properties",
                context(&open, json!({"objectId":id})),
            );
            assert_eq!(
                property(&c, "StandardAttributes"),
                property(&r, "StandardAttributes")
            );
            group(&mut client, &open, id);
            for (i, name) in names.into_iter().enumerate() {
                let v = virtual_sheet(&mut client, &open, id, name);
                let f = property(&v, "FillValue");
                let expected = root_link(&r, i);
                assert_eq!(f["value"], expected["value"]);
                assert_eq!(f["presentation"], expected["presentation"]);
                assert_eq!(
                    f["presentation"],
                    json!({"kind":"empty","caption":{"ru-RU":"Пустая ссылка","en-US":"Empty reference"}})
                );
            }
            if id == CATALOG {
                let link = &property(&r, "StandardAttributes")["value"]["fields"][0]["value"]["fields"]
                    [1]["value"]["fields"][0]["value"]["fields"][1];
                assert_eq!(link["presentation"]["target"], CATALOG);
            }
        }
        client.finish();
        assert_eq!(super::super::bytes(&dir.0), before);
    }
}
#[test]
fn malformed_duplicate_and_unobserved_wrappers_do_not_claim_an_empty_literal() {
    let good = saved("Parent", &fill(RAW));
    for row in [
        good.replace("name='Parent'", "name='Parent' extra='1'"),
        good.replace("t:type=", "extra='1' t:type="),
        good.replace("<r:FillValue ", "<r:FillValue xmlns:r='urn:bad' ")
            .replace("r:DesignTimeRef", "rr:DesignTimeRef")
            .replace(
                "xmlns:r='urn:bad'",
                "xmlns:r='urn:bad' xmlns:rr='http://v8.1c.ru/8.3/xcf/readable'",
            ),
        saved("Parent", &fill("Catalog.Companies.EmptyRef.More")),
        saved("Parent", &fill("Task.Action.EmptyRef")),
        saved("Parent", &fill("Catalog. Companies.EmptyRef")),
        saved("Parent", &format!("{}{}", fill(RAW), fill(RAW))),
        format!("{good}{good}"),
        saved(
            "Parent",
            &fill("357cf802-45da-4084-adb7-a07496253859.00000000-0000-0000-0000-000000000000"),
        ),
    ] {
        let dir = catalog(&row, OWNERS);
        let r = read_sheet(&dir, CATALOG);
        assert_raw(property(&r, "StandardAttributes"));
        assert_eq!(
            property(&r, "StandardAttributes"),
            property(
                &inspect(&dir, CATALOG, "en-US", false),
                "StandardAttributes"
            )
        );
    }
}
#[test]
fn malformed_virtual_card_keeps_original_override_and_no_caption() {
    let row = saved("Parent", &fill(RAW)).replace("name='Parent'", "name='Parent' extra='1'");
    let dir = catalog(&row, OWNERS);
    let mut client = Client::new("en-US");
    client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"standard-empty-invalid","version":"1"},"locale":"en-US"}));
    let open = client.open(&dir.0);
    group(&mut client, &open, CATALOG);
    let v = virtual_sheet(&mut client, &open, CATALOG, "Parent");
    let f = property(&v, "FillValue");
    assert_eq!(f["value"]["text"], RAW);
    assert_raw(f);
    client.finish();
}
