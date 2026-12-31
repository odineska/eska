//! A report's main DCS selector proves only its registered local template descriptor.
use super::input_by_string::{fixture, write};
use super::{Client, TestDir, assert_raw, context, inspect, json, property, read_sheet};
const REPORT: &str = "report:Report";
const TARGET: &str = "report:Report/template:Main";
const FILE: &str = "src/Reports/Report/Templates/Main.xml";
const SELECTOR: &str =
    "<MainDataCompositionSchema>Report.Report.Template.Main</MainDataCompositionSchema>";
const TYPED: &str = "<TemplateType>DataCompositionSchema</TemplateType>";
fn sample(selector: &str, kind: &str, decl: &str) -> TestDir {
    let dir = fixture("", "", "<Report>Report</Report><Report>Other</Report>");
    write(
        &dir,
        "src/Reports/Report.xml",
        "Report",
        "Report",
        selector,
        decl,
    );
    write(
        &dir,
        FILE,
        "Template",
        "Main",
        &format!(
            "{kind}<Synonym><v:item><v:lang>ru</v:lang><v:content>Схема</v:content></v:item><v:item><v:lang>en</v:lang><v:content>Schema</v:content></v:item></Synonym>"
        ),
        "",
    );
    write(
        &dir,
        "src/Reports/Other.xml",
        "Report",
        "Other",
        "",
        "<Template>Main</Template>",
    );
    write(
        &dir,
        "src/Reports/Other/Templates/Main.xml",
        "Template",
        "Main",
        TYPED,
        "",
    );
    dir
}
#[test]
fn main_template_descriptor_matches_cli_tools_rpc_without_payload() {
    let dir = sample(SELECTOR, TYPED, "<Template>Main</Template>");
    let before = super::super::bytes(&dir.0);
    for lang in ["ru-RU", "en-US"] {
        let c = inspect(&dir, REPORT, lang, false);
        assert_eq!(inspect(&dir, REPORT, lang, true), c);
        let mut client = Client::new(lang);
        client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"report-main-template","version":"1"},"locale":lang,"allowPropertyEdits":true}));
        let open = client.open(&dir.0);
        let req = || context(&open, json!({"objectId":REPORT}));
        let r = client.ok("metadata/properties", req());
        let f = property(&r, "MainDataCompositionSchema");
        assert_eq!(f, property(&c, "MainDataCompositionSchema"));
        assert_eq!(f["presentation"]["target"], TARGET);
        assert_eq!(
            f["presentation"]["caption"],
            json!({"ru-RU":"Схема","en-US":"Schema"})
        );
        let reveal = client.ok(
            "metadata/reveal",
            context(&open, json!({"objectId":TARGET})),
        );
        assert_eq!(
            reveal["ancestry"].as_array().unwrap().last().unwrap()["objectId"],
            TARGET
        );
        let mut expected = context(&open, c["editing"].clone());
        expected["eventSequence"] = json!("0");
        assert_eq!(client.ok("metadata/propertyEditing", req()), expected);
        client.finish();
        assert_eq!(super::super::bytes(&dir.0), before);
    }
}
#[test]
fn main_template_selector_rejects_foreign_report_and_malformed_source() {
    for malformed in [
        SELECTOR.replace("Report.Report.", "Report.Other."),
        SELECTOR.repeat(2),
        SELECTOR.replace(
            "<MainDataCompositionSchema>",
            "<MainDataCompositionSchema extra='1'>",
        ),
        SELECTOR.replace("Template.Main", "Template.Main "),
    ] {
        let dir = sample(&malformed, TYPED, "<Template>Main</Template>");
        let r = read_sheet(&dir, REPORT);
        for f in r["properties"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|f| f["key"]["name"] == "MainDataCompositionSchema")
        {
            assert_raw(f);
        }
        assert_eq!(
            inspect(&dir, REPORT, "en-US", true)["properties"],
            r["properties"]
        );
    }
    for (kind, decl) in [
        (
            "<TemplateType>SpreadsheetDocument</TemplateType>",
            "<Template>Main</Template>",
        ),
        (
            "<TemplateType extra='1'>DataCompositionSchema</TemplateType>",
            "<Template>Main</Template>",
        ),
        (
            "<TemplateType>DataCompositionSchema</TemplateType><TemplateType>DataCompositionSchema</TemplateType>",
            "<Template>Main</Template>",
        ),
        (TYPED, ""),
        (TYPED, "<Template>Main</Template><Template>main</Template>"),
    ] {
        let dir = sample(SELECTOR, kind, decl);
        let r = read_sheet(&dir, REPORT);
        assert!(
            property(&r, "MainDataCompositionSchema")["presentation"]
                .get("target")
                .is_none()
        );
        assert_eq!(
            inspect(&dir, REPORT, "en-US", false)["properties"],
            r["properties"]
        );
    }
}
#[test]
fn main_template_rechecks_type_after_external_descriptor_change() {
    let dir = sample(SELECTOR, TYPED, "<Template>Main</Template>");
    let mut client = Client::new("en-US");
    client.initialize("en-US");
    let open = client.open(&dir.0);
    let request = || context(&open, json!({"objectId":REPORT}));
    let r = client.ok("metadata/properties", request());
    assert_eq!(
        property(&r, "MainDataCompositionSchema")["presentation"]["target"],
        TARGET
    );
    write(
        &dir,
        FILE,
        "Template",
        "Main",
        "<TemplateType>SpreadsheetDocument</TemplateType>",
        "",
    );
    let r = client.ok("metadata/properties", request());
    assert!(
        property(&r, "MainDataCompositionSchema")["presentation"]
            .get("target")
            .is_none()
    );
    client.finish();
    let r = read_sheet(&dir, REPORT);
    assert!(
        property(&r, "MainDataCompositionSchema")["presentation"]
            .get("target")
            .is_none()
    );
}

/// One real report often names a DCS descriptor, variants storage and multiple common forms.
#[test]
fn combined_report_selectors_keep_exact_targets_and_check_root_changes() {
    let dir = sample(SELECTOR, TYPED, "<Template>Main</Template>");
    write(
        &dir,
        "src/Configuration.xml",
        "Configuration",
        "Sample",
        "",
        "<Report>Report</Report><Report>Other</Report><CommonForm>Shared</CommonForm><SettingsStorage>Variants</SettingsStorage>",
    );
    write(
        &dir,
        "src/CommonForms/Shared.xml",
        "CommonForm",
        "Shared",
        "",
        "",
    );
    write(
        &dir,
        "src/SettingsStorages/Variants.xml",
        "SettingsStorage",
        "Variants",
        "",
        "",
    );
    let fields = format!(
        "{SELECTOR}<VariantsStorage>SettingsStorage.Variants</VariantsStorage><DefaultForm>CommonForm.Shared</DefaultForm><DefaultSettingsForm>CommonForm.Shared</DefaultSettingsForm>"
    );
    write(
        &dir,
        "src/Reports/Report.xml",
        "Report",
        "Report",
        &fields,
        "<Template>Main</Template>",
    );
    let before = super::super::bytes(&dir.0);
    let mut client = Client::new("en-US");
    client.initialize("en-US");
    let open = client.open(&dir.0);
    let request = || context(&open, json!({"objectId":REPORT}));
    let sheet = client.ok("metadata/properties", request());
    let cli = inspect(&dir, REPORT, "en-US", false);
    assert_eq!(cli, inspect(&dir, REPORT, "en-US", true));
    for (name, target) in [
        ("MainDataCompositionSchema", TARGET),
        ("VariantsStorage", "settings-storage:Variants"),
        ("DefaultForm", "common-form:Shared"),
        ("DefaultSettingsForm", "common-form:Shared"),
    ] {
        assert_eq!(property(&sheet, name), property(&cli, name));
        assert_eq!(property(&sheet, name)["presentation"]["target"], target);
    }
    assert_eq!(super::super::bytes(&dir.0), before);
    // Root declarations cannot become stale even if all the target descriptors still exist.
    write(
        &dir,
        "src/Configuration.xml",
        "Configuration",
        "Sample",
        "",
        "<Report>Report</Report><Report>Other</Report><SettingsStorage>Variants</SettingsStorage>",
    );
    let changed = client.ok("metadata/properties", request());
    for name in [
        "MainDataCompositionSchema",
        "VariantsStorage",
        "DefaultForm",
        "DefaultSettingsForm",
    ] {
        assert!(
            property(&changed, name)["presentation"]
                .get("target")
                .is_none()
        );
    }
    client.finish();
}
