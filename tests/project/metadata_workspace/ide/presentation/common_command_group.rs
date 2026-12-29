//! Named common-command groups are verified scalar references, not native group tokens.
use super::{
    Client, TestDir, assert_raw, context, descriptor, inspect, json, property, read_sheet,
};
use std::fs;

const ID: &str = "common-command:Open";
const OWNER: &str = "src/CommonCommands/Open.xml";
const GROUP: &str = "src/CommandGroups/Tools.xml";
const SELECTOR: &str = "<Group>CommandGroup.Tools</Group>";

fn fixture(props: &str, extra: &str) -> TestDir {
    let dir = TestDir::new();
    fs::write(
        dir.0.join("eska.toml"),
        "[project]\ntype='configuration'\n[build]\nplatform_version='8.3.27.2342'\n",
    )
    .unwrap();
    let declarations = format!(
        "<CommonCommand>Open</CommonCommand><CommandGroup>Tools</CommandGroup><Catalog>Other</Catalog>{extra}"
    );
    let syn = "<Synonym><v:item><v:lang>ru</v:lang><v:content>Инструменты</v:content></v:item><v:item><v:lang>en</v:lang><v:content>Tools</v:content></v:item></Synonym>";
    for (p, xml) in [
        (
            "src/Configuration.xml",
            descriptor("Configuration", "Demo", "", &declarations),
        ),
        (OWNER, descriptor("CommonCommand", "Open", props, "")),
        (GROUP, descriptor("CommandGroup", "Tools", syn, "")),
        (
            "src/Catalogs/Other.xml",
            descriptor("Catalog", "Other", "", ""),
        ),
    ] {
        let path = dir.0.join(p);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            path,
            xml.replacen("<MetaDataObject ", "<MetaDataObject version='2.20' ", 1),
        )
        .unwrap();
    }
    dir
}

#[test]
fn named_selector_matches_cli_tools_and_rpc_in_both_locales() {
    let dir = fixture(SELECTOR, "");
    let before = super::super::bytes(&dir.0);
    let xml = fs::read_to_string(dir.0.join(OWNER)).unwrap();
    for locale in ["ru-RU", "en-US"] {
        let result = inspect(&dir, ID, locale, false);
        assert_eq!(inspect(&dir, ID, locale, true), result);
        let mut client = Client::new(locale);
        client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"command-group","version":"1"},"locale":locale,"allowPropertyEdits":true}));
        let open = client.open(&dir.0);
        let request = || context(&open, json!({"objectId":ID}));
        let sheet = client.ok("metadata/properties", request());
        let field = property(&sheet, "Group");
        assert_eq!(field, property(&result, "Group"));
        let range: std::ops::Range<usize> = serde_json::from_value(field["range"].clone()).unwrap();
        assert_eq!(&xml[range], SELECTOR);
        assert_eq!(field["value"]["text"], "CommandGroup.Tools");
        assert_eq!(field["presentation"]["target"], "command-group:Tools");
        assert_eq!(field["presentation"]["status"], "resolved");
        assert_eq!(
            field["presentation"]["caption"],
            json!({"ru-RU":"Инструменты","en-US":"Tools"})
        );
        let reveal = client.ok(
            "metadata/reveal",
            context(&open, json!({"objectId":"command-group:Tools"})),
        );
        assert_eq!(
            reveal["ancestry"].as_array().unwrap().last().unwrap()["objectId"],
            "command-group:Tools"
        );
        let editing = client.ok("metadata/propertyEditing", request());
        let mut expected = context(&open, result["editing"].clone());
        expected["eventSequence"] = json!("0");
        assert_eq!(editing, expected);
        client.finish();
        assert_eq!(super::super::bytes(&dir.0), before);
    }
}

#[test]
fn native_tokens_and_malformed_selectors_do_not_become_metadata_links() {
    for token in [
        "NavigationPanelOrdinary",
        "NavigationPanelImportant",
        "NavigationPanelSeeAlso",
        "ActionsPanelCreate",
        "ActionsPanelTools",
        "ActionsPanelReports",
        "FormCommandBarImportant",
        "FormCommandBarCreateBasedOn",
        "FormNavigationPanelGoTo",
        "FormNavigationPanelImportant",
        "FormNavigationPanelSeeAlso",
    ] {
        let dir = fixture(&format!("<Group>{token}</Group>"), "");
        let sheet = read_sheet(&dir, ID);
        let f = property(&sheet, "Group");
        assert_raw(f);
        assert_eq!(f["value"]["text"], token);
        let result = inspect(&dir, ID, "en-US", false);
        assert_eq!(f, property(&result, "Group"));
    }
    for props in [
        "<Group>Catalog.Other</Group>".to_owned(),
        "<Group>CommandGroup.Tools.Attribute.Other</Group>".to_owned(),
        "<Group> CommandGroup.Tools </Group>".to_owned(),
        "<Group t:type='r:MDObjectRef'>CommandGroup.Tools</Group>".to_owned(),
        "<Group custom='1'>CommandGroup.Tools</Group>".to_owned(),
        "<Group xmlns='urn:foreign'>CommandGroup.Tools</Group>".to_owned(),
        format!("<Wrapper>{SELECTOR}</Wrapper>"),
        SELECTOR.repeat(2),
    ] {
        let dir = fixture(&props, "");
        let sheet = read_sheet(&dir, ID);
        for field in sheet["properties"].as_array().unwrap() {
            assert_raw(field);
        }
    }
}

#[test]
fn missing_ambiguous_or_malformed_targets_are_not_navigable() {
    let dir = fixture("<Group>CommandGroup.Absent</Group>", "");
    let sheet = read_sheet(&dir, ID);
    let field = property(&sheet, "Group");
    assert_eq!(field["presentation"]["status"], "missing");
    assert!(field["presentation"].get("target").is_none());
    let dir = fixture(SELECTOR, "<CommandGroup>tools</CommandGroup>");
    let sheet = read_sheet(&dir, ID);
    let field = property(&sheet, "Group");
    assert_eq!(field["presentation"]["status"], "unavailable");
    assert!(field["presentation"].get("target").is_none());
    let dir = fixture(SELECTOR, "");
    fs::write(dir.0.join(GROUP), "<broken").unwrap();
    let sheet = read_sheet(&dir, ID);
    let field = property(&sheet, "Group");
    assert_eq!(field["presentation"]["status"], "unavailable");
    assert!(field["presentation"].get("target").is_none());
}

#[test]
fn extension_is_not_a_verified_configuration_selector() {
    let dir = fixture(SELECTOR, "");
    super::make_extension(&dir);
    assert_raw(property(&read_sheet(&dir, ID), "Group"));
}
