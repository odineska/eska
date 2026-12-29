//! Location uses the editor's scalar domain, independently of option membership.
use super::{
    Client, TestDir, assert_raw, context, descriptor, functional_option_content_fixture, inspect,
    json, property, read_sheet,
};
use crate::backend::project::metadata_edit::snapshot;
use std::fs;

const ID: &str = "functional-option:Enabled";
const LOCATION: &str = "<Location>InformationRegister.Settings.Resource.Active</Location>";
const TARGET: &str = "information-register:Settings/resource:Active";
const REGISTER: &str = "src/InformationRegisters/Settings.xml";

fn sample(properties: &str, extra_children: &str) -> TestDir {
    let dir = functional_option_content_fixture(
        properties,
        "<InformationRegister>Settings</InformationRegister><Document>Order</Document>",
        &descriptor("Document", "Order", "", ""),
    );
    fs::write(
        dir.0.join("eska.toml"),
        "[project]\ntype='configuration'\n[build]\nplatform_version='8.3.27.2342'\n",
    )
    .unwrap();
    fs::create_dir_all(dir.0.join("src/InformationRegisters")).unwrap();
    let synonym = "<Synonym><v:item><v:lang>ru</v:lang><v:content>Настройки</v:content></v:item>
        <v:item><v:lang>en</v:lang><v:content>Settings</v:content></v:item></Synonym>";
    let children = format!(
        "<Resource uuid='22222222-2222-4222-8222-222222222222'>
        <Properties><Name>Active</Name></Properties></Resource>{extra_children}"
    );
    fs::write(
        dir.0.join(REGISTER),
        descriptor("InformationRegister", "Settings", synonym, &children),
    )
    .unwrap();
    dir
}

#[test]
fn scalar_and_content_share_a_target_without_changing_the_editor_or_source() {
    let content =
        "<Content><r:Object>InformationRegister.Settings.Resource.Active</r:Object></Content>";
    let dir = sample(&format!("{LOCATION}{content}"), "");
    let xml = fs::read_to_string(dir.0.join("src/FunctionalOptions/Enabled.xml")).unwrap();
    let before = super::super::bytes(&dir.0);
    let mut previous = None;
    for locale in ["ru-RU", "en-US"] {
        let result = inspect(&dir, ID, locale, false);
        assert_eq!(inspect(&dir, ID, locale, true), result);
        if let Some(previous) = previous {
            assert_eq!(previous, result);
        }
        let mut client = Client::new(locale);
        client.ok(
            "initialize",
            json!({"apiVersion":{"major":1,"minor":138},
            "client":{"name":"location","version":"1"},"locale":locale,"allowPropertyEdits":true}),
        );
        let open = client.open(&dir.0);
        let request = || context(&open, json!({"objectId":ID}));
        let sheet = client.ok("metadata/properties", request());
        let location = property(&sheet, "Location");
        assert_eq!(location, property(&result, "Location"));
        assert_eq!(
            location["caption"],
            json!({"ru-RU":"Хранение","en-US":"Location"})
        );
        assert_eq!(
            location["value"]["text"],
            "InformationRegister.Settings.Resource.Active"
        );
        let range: std::ops::Range<usize> =
            serde_json::from_value(location["range"].clone()).unwrap();
        assert_eq!(&xml[range], LOCATION);
        assert_eq!(
            location["presentation"],
            json!({"kind":"reference","metadataKind":"resource",
            "status":"resolved","target":TARGET,"caption":{"ru-RU":"Active","en-US":"Active"},
            "category":{"ru-RU":"Ресурс","en-US":"Resource"},
            "detail":{"ru-RU":"Настройки","en-US":"Settings"}})
        );
        assert_eq!(
            property(&sheet, "Content")["value"]["fields"][0]["presentation"],
            location["presentation"]
        );
        let editing = client.ok("metadata/propertyEditing", request());
        let mut expected = context(&open, result["editing"].clone());
        expected["eventSequence"] = json!("0");
        assert_eq!(editing, expected);
        assert_eq!(editing["snapshot"], snapshot(&xml));
        let field = editing["fields"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["path"][0]["key"]["name"] == "Location")
            .unwrap();
        assert_eq!(
            field["schema"],
            json!({"kind":"reference","domain":"FunctionalOptionLocation","nullable":false})
        );
        let reveal = client.ok(
            "metadata/reveal",
            context(&open, json!({"objectId":TARGET})),
        );
        assert_eq!(
            reveal["ancestry"].as_array().unwrap().last().unwrap()["objectId"],
            TARGET
        );
        client.finish();
        assert_eq!(super::super::bytes(&dir.0), before);
        previous = Some(result);
    }
}

#[test]
fn invalid_selectors_cannot_fall_back_to_unrestricted_rpc_links() {
    let typed = "<Location t:type='r:MDObjectRef'>Document.Order</Location>";
    for fields in [
        "<Location>Document.Order</Location>".to_owned(),
        "<Location>InformationRegister.Settings</Location>".to_owned(),
        "<Location> InformationRegister.Settings.Resource.Active </Location>".to_owned(),
        LOCATION.repeat(2),
        format!("{LOCATION}<Location/>"),
        LOCATION.replace("<Location>", "<Location custom='1'>"),
        typed.to_owned(),
        typed.replace("<Location ", "<Location xmlns='urn:foreign' "),
        format!("<Wrapper>{typed}</Wrapper>"),
        "<Location><r:Item t:type='r:MDObjectRef'>Document.Order</r:Item></Location>".to_owned(),
    ] {
        let dir = sample(&fields, "");
        let sheet = read_sheet(&dir, ID);
        for field in sheet["properties"].as_array().unwrap() {
            assert_raw(field);
        }
    }
    let dir = sample(LOCATION, "");
    fs::write(
        dir.0.join("src/Documents/Order.xml"),
        descriptor("Document", "Order", typed, ""),
    )
    .unwrap();
    assert_raw(property(&read_sheet(&dir, "document:Order"), "Location"));
    super::make_extension(&dir);
    assert_raw(property(&read_sheet(&dir, ID), "Location"));
}

#[test]
fn missing_ambiguous_and_stale_fields_have_no_target() {
    for (name, issue) in [
        ("Absent", "missing"),
        ("active", "unavailable"),
        ("Active", "unavailable"),
    ] {
        let extra = format!(
            "<Resource uuid='33333333-3333-4333-8333-333333333333'>
            <Properties><Name>{name}</Name></Properties></Resource>"
        );
        let dir = if name == "Absent" {
            sample(&LOCATION.replace("Active", name), "")
        } else {
            sample(LOCATION, &extra)
        };
        let sheet = read_sheet(&dir, ID);
        let presentation = &property(&sheet, "Location")["presentation"];
        assert_eq!(presentation["status"], issue);
        assert!(presentation.get("target").is_none());
    }
    let dir = sample(LOCATION, "");
    let mut client = Client::new("ru-RU");
    client.initialize("ru-RU");
    let open = client.open(&dir.0);
    let request = || context(&open, json!({"objectId":ID}));
    let first = client.ok("metadata/properties", request());
    assert_eq!(
        property(&first, "Location")["presentation"]["target"],
        TARGET
    );
    // The descriptor changed before a file event reached the session.
    let path = dir.0.join(REGISTER);
    fs::write(
        &path,
        fs::read_to_string(&path)
            .unwrap()
            .replace("Active", "Hidden"),
    )
    .unwrap();
    let stale = client.ok("metadata/properties", request());
    let presentation = &property(&stale, "Location")["presentation"];
    assert_eq!(presentation["status"], "unavailable");
    assert!(presentation.get("target").is_none());
    client.finish();
}
