//! Saved configuration preferences, not effective user roles or rights.
use super::input_by_string::{fixture, write};
use super::{Client, TestDir, assert_raw, context, inspect, json, property, read_sheet};

const ROOT: &str = "configuration:Sample";
const FILE: &str = "src/Configuration.xml";
const LANGUAGE: &str = "<DefaultLanguage>Language.Russian</DefaultLanguage>";
const STYLE: &str = "<DefaultStyle>Style.Dark</DefaultStyle>";
const STORAGE: &str = "<ReportsVariantsStorage>SettingsStorage.Reports</ReportsVariantsStorage>";
const DECLARATIONS: &str = "<Language>Russian</Language><Style>Dark</Style><SettingsStorage>Reports</SettingsStorage><Role>Admin</Role><Role>User</Role>";
const ROLES: &str = "<DefaultRoles><r:Item t:type='r:MDObjectRef'>Role.Admin</r:Item><r:Item t:type='r:MDObjectRef'>Role.User</r:Item></DefaultRoles>";
fn sample(props: &str, declarations: &str) -> TestDir {
    let dir = fixture("", "", "");
    write(&dir, FILE, "Configuration", "Sample", props, declarations);
    for (folder, kind, name) in [
        ("Languages", "Language", "Russian"),
        ("Styles", "Style", "Dark"),
        ("SettingsStorages", "SettingsStorage", "Reports"),
        ("Roles", "Role", "Admin"),
        ("Roles", "Role", "User"),
    ] {
        write(
            &dir,
            &format!("src/{folder}/{name}.xml"),
            kind,
            name,
            "<Synonym><v:item><v:lang>ru</v:lang><v:content>Объект</v:content></v:item><v:item><v:lang>en</v:lang><v:content>Object</v:content></v:item></Synonym>",
            "",
        );
    }
    dir
}
#[test]
fn configuration_selectors_match_cli_tools_rpc_without_rights() {
    let dir = sample(&format!("{LANGUAGE}{STYLE}{STORAGE}{ROLES}"), DECLARATIONS);
    let before = super::super::bytes(&dir.0);
    for lang in ["ru-RU", "en-US"] {
        let mut client = Client::new(lang);
        client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"configuration-selectors","version":"1"},"locale":lang,"allowPropertyEdits":true}));
        let open = client.open(&dir.0);
        let req = || context(&open, json!({"objectId":ROOT}));
        let cli = inspect(&dir, ROOT, lang, false);
        assert_eq!(inspect(&dir, ROOT, lang, true), cli);
        let rpc = client.ok("metadata/properties", req());
        assert_eq!(rpc["properties"], cli["properties"]);
        for (name, target) in [
            ("DefaultLanguage", "language:Russian"),
            ("DefaultStyle", "style:Dark"),
            ("ReportsVariantsStorage", "settings-storage:Reports"),
        ] {
            assert_eq!(property(&rpc, name)["presentation"]["target"], target);
        }
        let roles = &property(&rpc, "DefaultRoles")["value"]["fields"];
        for (i, target) in ["role:Admin", "role:User"].into_iter().enumerate() {
            assert_eq!(roles[i]["presentation"]["target"], target);
        }
        for target in [
            "language:Russian",
            "style:Dark",
            "settings-storage:Reports",
            "role:Admin",
            "role:User",
        ] {
            let reveal = client.ok(
                "metadata/reveal",
                context(&open, json!({"objectId":target})),
            );
            assert_eq!(
                reveal["ancestry"].as_array().unwrap().last().unwrap()["objectId"],
                target
            );
        }
        let mut expected = context(&open, cli["editing"].clone());
        expected["eventSequence"] = json!("0");
        assert_eq!(client.ok("metadata/propertyEditing", req()), expected);
        client.finish();
        assert_eq!(super::super::bytes(&dir.0), before);
    }
}
#[test]
fn configuration_selectors_reject_wrong_kind_duplicate_and_undeclared() {
    for language in [
        LANGUAGE.replace("Language.Russian", "Role.Admin"),
        LANGUAGE.repeat(2),
        LANGUAGE.replace("<DefaultLanguage>", "<DefaultLanguage extra='1'>"),
    ] {
        let dir = sample(&format!("{language}{STYLE}{ROLES}"), DECLARATIONS);
        let sheet = read_sheet(&dir, ROOT);
        for prop in sheet["properties"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|p| p["key"]["name"] == "DefaultLanguage")
        {
            assert_raw(prop);
        }
        assert_eq!(
            property(&sheet, "DefaultStyle")["presentation"]["target"],
            "style:Dark"
        );
    }
    for roles in [
        ROLES.replace("Role.User", "Language.Russian"),
        ROLES.replace("Role.User", "Role.Admin"),
        ROLES.replace("Role.User", "Role.admin"),
        ROLES.replace("r:MDObjectRef", "r:DesignTimeRef"),
    ] {
        let dir = sample(&roles, DECLARATIONS);
        let sheet = read_sheet(&dir, ROOT);
        assert_raw(&property(&sheet, "DefaultRoles")["value"]["fields"][1]);
    }
    let dir = sample(
        &format!("{LANGUAGE}{ROLES}"),
        &DECLARATIONS
            .replace("<Language>Russian</Language>", "")
            .replace("<Role>Admin</Role>", ""),
    );
    let sheet = read_sheet(&dir, ROOT);
    assert!(
        property(&sheet, "DefaultLanguage")["presentation"]
            .get("target")
            .is_none()
    );
    assert!(
        property(&sheet, "DefaultRoles")["value"]["fields"][0]["presentation"]
            .get("target")
            .is_none()
    );
    assert_eq!(
        property(&sheet, "DefaultRoles")["value"]["fields"][1]["presentation"]["target"],
        "role:User"
    );
}
#[test]
fn configuration_selectors_reject_stale_and_duplicate_wrappers() {
    let dir = sample(&format!("{LANGUAGE}{ROLES}"), DECLARATIONS);
    let mut client = Client::new("en-US");
    client.initialize("en-US");
    let open = client.open(&dir.0);
    let req = || context(&open, json!({"objectId":ROOT}));
    assert_eq!(
        property(&client.ok("metadata/properties", req()), "DefaultLanguage")["presentation"]["target"],
        "language:Russian"
    );
    write(
        &dir,
        FILE,
        "Configuration",
        "Sample",
        &format!(
            "{}{ROLES}",
            LANGUAGE.replace("Language.Russian", "Role.Admin")
        ),
        DECLARATIONS,
    );
    assert_eq!(
        client.request("metadata/properties", req())["error"]["data"]["kind"],
        "source_changed"
    );
    client.finish();
    let dir = sample(&ROLES.repeat(2), DECLARATIONS);
    let sheet = read_sheet(&dir, ROOT);
    for prop in sheet["properties"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["key"]["name"] == "DefaultRoles")
    {
        assert_raw(prop);
    }
}
