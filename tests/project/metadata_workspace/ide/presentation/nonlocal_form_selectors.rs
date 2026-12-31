//! Non-local selectors retain the exact registered form and original property.
use super::input_by_string::{fixture, write};
use super::{Client, TestDir, assert_raw, context, inspect, json, property, read_sheet};
const COMMON: &str = "CommonForm.Main";
const REPORT: &str = "report:Report";
const TARGET: &str = "common-form:Main";
const JOURNAL: &str = "document-journal:Journal/form:List";
fn field(name: &str, raw: &str) -> String {
    format!("<{name}>{raw}</{name}>")
}
fn sample(report: &str) -> TestDir {
    let dir = fixture("", "", "");
    write(
        &dir,
        "src/Configuration.xml",
        "Configuration",
        "Sample",
        &format!(
            "{}{}{}",
            field("DefaultReportForm", COMMON),
            field("DefaultReportVariantForm", COMMON),
            field("DefaultReportSettingsForm", COMMON)
        ),
        "<Catalog>Companies</Catalog><Catalog>Other</Catalog><Report>Report</Report><CommonForm>Main</CommonForm><Constant>Settings</Constant><Document>Order</Document><DocumentJournal>Journal</DocumentJournal>",
    );
    write(
        &dir,
        "src/Reports/Report.xml",
        "Report",
        "Report",
        report,
        "<Form>Local</Form>",
    );
    write(
        &dir,
        "src/Reports/Report/Forms/Local.xml",
        "Form",
        "Local",
        "",
        "",
    );
    write(
        &dir,
        "src/CommonForms/Main.xml",
        "CommonForm",
        "Main",
        "<Synonym><v:item><v:lang>ru</v:lang><v:content>Общая форма</v:content></v:item><v:item><v:lang>en</v:lang><v:content>Common form</v:content></v:item></Synonym>",
        "",
    );
    write(
        &dir,
        "src/Constants/Settings.xml",
        "Constant",
        "Settings",
        &field("DefaultForm", COMMON),
        "",
    );
    write(
        &dir,
        "src/Documents/Order.xml",
        "Document",
        "Order",
        &field("DefaultChoiceForm", "DocumentJournal.Journal.Form.List"),
        "",
    );
    write(
        &dir,
        "src/DocumentJournals/Journal.xml",
        "DocumentJournal",
        "Journal",
        "",
        "<Form>List</Form>",
    );
    write(
        &dir,
        "src/DocumentJournals/Journal/Forms/List.xml",
        "Form",
        "List",
        "",
        "",
    );
    dir
}
#[test]
fn common_forms_and_journal_choice_match_cli_tools_and_rpc() {
    let props = format!(
        "{}{}{}",
        field("DefaultForm", COMMON),
        field("DefaultSettingsForm", COMMON),
        field("DefaultVariantForm", COMMON)
    );
    let dir = sample(&props);
    let before = super::super::bytes(&dir.0);
    for lang in ["ru-RU", "en-US"] {
        let mut client = Client::new(lang);
        client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"nonlocal-forms","version":"1"},"locale":lang,"allowPropertyEdits":true}));
        let open = client.open(&dir.0);
        for (id, names, target) in [
            (
                "configuration:Sample",
                vec![
                    "DefaultReportForm",
                    "DefaultReportVariantForm",
                    "DefaultReportSettingsForm",
                ],
                TARGET,
            ),
            (
                REPORT,
                vec!["DefaultForm", "DefaultSettingsForm", "DefaultVariantForm"],
                TARGET,
            ),
            ("constant:Settings", vec!["DefaultForm"], TARGET),
            ("document:Order", vec!["DefaultChoiceForm"], JOURNAL),
        ] {
            let c = inspect(&dir, id, lang, false);
            assert_eq!(inspect(&dir, id, lang, true), c);
            let request = || context(&open, json!({"objectId":id}));
            let r = client.ok("metadata/properties", request());
            for name in names {
                let f = property(&r, name);
                assert_eq!(f, property(&c, name));
                assert_eq!(f["presentation"]["target"], target);
                if target == TARGET {
                    assert_eq!(
                        f["presentation"]["caption"],
                        json!({"ru-RU":"Общая форма","en-US":"Common form"})
                    );
                }
            }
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
        client.finish();
        assert_eq!(super::super::bytes(&dir.0), before);
    }
}
#[test]
fn duplicate_bad_and_nonlocal_target_do_not_mask_local_forms() {
    let local = field("DefaultForm", "Report.Report.Form.Local");
    let common = field("DefaultSettingsForm", COMMON);
    for malformed in [
        common.repeat(2),
        field("DefaultSettingsForm", "CommonForm.Main "),
        common.replace("<DefaultSettingsForm>", "<DefaultSettingsForm extra='1'>"),
        field("DefaultSettingsForm", "Catalog.Other"),
        field("DefaultSettingsForm", "Report.Other.Form.Local"),
    ] {
        let dir = sample(&format!("{local}{malformed}"));
        let r = read_sheet(&dir, REPORT);
        assert_eq!(
            property(&r, "DefaultForm")["presentation"]["target"],
            "report:Report/form:Local"
        );
        for p in r["properties"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|p| p["key"]["name"] == "DefaultSettingsForm")
        {
            assert_raw(p);
        }
        let c = inspect(&dir, REPORT, "en-US", false);
        assert_eq!(r["properties"], c["properties"]);
    }
}
#[test]
fn missing_or_changed_common_form_has_no_actionable_target() {
    let dir = sample(&field("DefaultForm", "CommonForm.Missing"));
    let r = read_sheet(&dir, REPORT);
    assert_eq!(
        property(&r, "DefaultForm")["presentation"]["status"],
        "missing"
    );
    assert!(
        property(&r, "DefaultForm")["presentation"]
            .get("target")
            .is_none()
    );
    let dir = sample(&field("DefaultForm", COMMON));
    let mut client = Client::new("en-US");
    client.initialize("en-US");
    let open = client.open(&dir.0);
    let request = || context(&open, json!({"objectId":REPORT}));
    let r = client.ok("metadata/properties", request());
    assert_eq!(
        property(&r, "DefaultForm")["presentation"]["target"],
        TARGET
    );
    write(
        &dir,
        "src/CommonForms/Main.xml",
        "CommonForm",
        "Changed",
        "",
        "",
    );
    let r = client.ok("metadata/properties", request());
    assert!(
        property(&r, "DefaultForm")["presentation"]
            .get("target")
            .is_none()
    );
    client.finish();
}
