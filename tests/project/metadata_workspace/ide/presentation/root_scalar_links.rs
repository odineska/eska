//! Root scalar links are exact, canonical selectors on all inspection transports.
use super::input_by_string::{fixture, write};
use super::{Client, TestDir, assert_raw, context, inspect, json, property, read_sheet};
use std::fs;

const REPORT: &str = "report:Summary";
const REPORT_FILE: &str = "src/Reports/Summary.xml";
const STORAGE_FILE: &str = "src/SettingsStorages/Storage.xml";
const SELECTOR: &str = "<VariantsStorage>SettingsStorage.Storage</VariantsStorage>";
const SYNONYM: &str = "<Synonym><v:item><v:lang>ru</v:lang><v:content>Название</v:content></v:item><v:item><v:lang>en</v:lang><v:content>Caption</v:content></v:item></Synonym>";
fn sample(report: &str, extra: &str) -> TestDir {
    let declarations = format!(
        "<Report>Summary</Report><SettingsStorage>Storage</SettingsStorage><Document>Order</Document><DocumentNumerator>Numbering</DocumentNumerator><BusinessProcess>Dispatch</BusinessProcess><Task>Assignment</Task><ChartOfCharacteristicTypes>Types</ChartOfCharacteristicTypes><ChartOfAccounts>Ledger</ChartOfAccounts><AccountingRegister>Entries</AccountingRegister><CommonAttribute>Segment</CommonAttribute><SessionParameter>Scope</SessionParameter><Constant>Switch</Constant><InformationRegister>Addresses</InformationRegister>{extra}"
    );
    let dir = fixture("", "", &declarations);
    for (path, kind, name, props) in [
        (REPORT_FILE, "Report", "Summary", report),
        (STORAGE_FILE, "SettingsStorage", "Storage", SYNONYM),
        (
            "src/Documents/Order.xml",
            "Document",
            "Order",
            "<Numerator>DocumentNumerator.Numbering</Numerator>",
        ),
        (
            "src/DocumentNumerators/Numbering.xml",
            "DocumentNumerator",
            "Numbering",
            SYNONYM,
        ),
        (
            "src/BusinessProcesses/Dispatch.xml",
            "BusinessProcess",
            "Dispatch",
            "<Task>Task.Assignment</Task>",
        ),
        (
            "src/Tasks/Assignment.xml",
            "Task",
            "Assignment",
            "<Addressing>InformationRegister.Addresses</Addressing><CurrentPerformer>SessionParameter.Scope</CurrentPerformer>",
        ),
        (
            "src/ChartsOfCharacteristicTypes/Types.xml",
            "ChartOfCharacteristicTypes",
            "Types",
            "<CharacteristicExtValues>Catalog.Companies</CharacteristicExtValues>",
        ),
        (
            "src/ChartsOfAccounts/Ledger.xml",
            "ChartOfAccounts",
            "Ledger",
            "<ExtDimensionTypes>ChartOfCharacteristicTypes.Types</ExtDimensionTypes>",
        ),
        (
            "src/AccountingRegisters/Entries.xml",
            "AccountingRegister",
            "Entries",
            "<ChartOfAccounts>ChartOfAccounts.Ledger</ChartOfAccounts>",
        ),
        (
            "src/CommonAttributes/Segment.xml",
            "CommonAttribute",
            "Segment",
            "<DataSeparationValue>SessionParameter.Scope</DataSeparationValue><DataSeparationUse>SessionParameter.Scope</DataSeparationUse><ConditionalSeparation>Constant.Switch</ConditionalSeparation>",
        ),
        (
            "src/SessionParameters/Scope.xml",
            "SessionParameter",
            "Scope",
            SYNONYM,
        ),
        ("src/Constants/Switch.xml", "Constant", "Switch", SYNONYM),
        (
            "src/InformationRegisters/Addresses.xml",
            "InformationRegister",
            "Addresses",
            SYNONYM,
        ),
    ] {
        write(&dir, path, kind, name, props, "");
    }
    dir
}

type Field = (&'static str, &'static str, &'static str);
type Case = (&'static str, &'static [Field]);
const CASES: &[Case] = &[
    (
        REPORT,
        &[(
            "VariantsStorage",
            "SettingsStorage.Storage",
            "settings-storage:Storage",
        )],
    ),
    (
        "document:Order",
        &[(
            "Numerator",
            "DocumentNumerator.Numbering",
            "document-numerator:Numbering",
        )],
    ),
    (
        "business-process:Dispatch",
        &[("Task", "Task.Assignment", "task:Assignment")],
    ),
    (
        "task:Assignment",
        &[
            (
                "Addressing",
                "InformationRegister.Addresses",
                "information-register:Addresses",
            ),
            (
                "CurrentPerformer",
                "SessionParameter.Scope",
                "session-parameter:Scope",
            ),
        ],
    ),
    (
        "chart-of-characteristic-types:Types",
        &[(
            "CharacteristicExtValues",
            "Catalog.Companies",
            "catalog:Companies",
        )],
    ),
    (
        "chart-of-accounts:Ledger",
        &[(
            "ExtDimensionTypes",
            "ChartOfCharacteristicTypes.Types",
            "chart-of-characteristic-types:Types",
        )],
    ),
    (
        "accounting-register:Entries",
        &[(
            "ChartOfAccounts",
            "ChartOfAccounts.Ledger",
            "chart-of-accounts:Ledger",
        )],
    ),
    (
        "common-attribute:Segment",
        &[
            (
                "DataSeparationValue",
                "SessionParameter.Scope",
                "session-parameter:Scope",
            ),
            (
                "DataSeparationUse",
                "SessionParameter.Scope",
                "session-parameter:Scope",
            ),
            (
                "ConditionalSeparation",
                "Constant.Switch",
                "constant:Switch",
            ),
        ],
    ),
];

#[test]
fn all_observed_root_scalar_links_match_in_both_locales() {
    let dir = sample(SELECTOR, "");
    let before = super::super::bytes(&dir.0);
    for lang in ["ru-RU", "en-US"] {
        let mut client = Client::new(lang);
        client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"root-scalars","version":"1"},"locale":lang,"allowPropertyEdits":true}));
        let open = client.open(&dir.0);
        for &(id, fields) in CASES {
            let c = inspect(&dir, id, lang, false);
            assert_eq!(inspect(&dir, id, lang, true), c);
            let request = || context(&open, json!({"objectId":id}));
            let r = client.ok("metadata/properties", request());
            for &(name, raw, target) in fields {
                let f = property(&r, name);
                assert_eq!(f, property(&c, name));
                assert_eq!(f["value"]["text"], raw);
                assert_eq!(f["presentation"]["target"], target);
                assert_eq!(f["presentation"]["status"], "resolved");
                if name == "VariantsStorage" {
                    assert_eq!(
                        f["presentation"]["caption"],
                        json!({"ru-RU":"Название","en-US":"Caption"})
                    );
                }
                let reveal = client.ok(
                    "metadata/reveal",
                    context(&open, json!({"objectId":target})),
                );
                assert_eq!(
                    reveal["ancestry"].as_array().unwrap().last().unwrap()["objectId"],
                    target
                );
            }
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
fn malformed_root_selectors_do_not_fall_back_to_generic_links() {
    for props in [
        "<VariantsStorage>Catalog.Other</VariantsStorage>".to_owned(),
        "<VariantsStorage>SettingsStorage.Storage.Attribute.Child</VariantsStorage>".to_owned(),
        "<VariantsStorage> SettingsStorage.Storage </VariantsStorage>".to_owned(),
        "<VariantsStorage t:type='r:MDObjectRef'>SettingsStorage.Storage</VariantsStorage>"
            .to_owned(),
        "<VariantsStorage custom='1'>SettingsStorage.Storage</VariantsStorage>".to_owned(),
        "<VariantsStorage xmlns='urn:foreign'>SettingsStorage.Storage</VariantsStorage>".to_owned(),
        format!("<Wrapper>{SELECTOR}</Wrapper>"),
        SELECTOR.repeat(2),
    ] {
        let dir = sample(&props, "");
        let r = read_sheet(&dir, REPORT);
        for p in r["properties"].as_array().unwrap() {
            assert_raw(p);
        }
        assert_eq!(
            inspect(&dir, REPORT, "en-US", false)["properties"],
            r["properties"]
        );
    }
    let dir = sample(SELECTOR, "");
    super::make_extension(&dir);
    assert_raw(property(&read_sheet(&dir, REPORT), "VariantsStorage"));
}

#[test]
fn scalar_targets_require_registered_exact_and_readable_descriptors() {
    let dir = sample(
        "<VariantsStorage>SettingsStorage.storage</VariantsStorage>",
        "",
    );
    let r = read_sheet(&dir, REPORT);
    assert!(
        property(&r, "VariantsStorage")["presentation"]
            .get("target")
            .is_none()
    );
    let dir = sample(SELECTOR, "<SettingsStorage>storage</SettingsStorage>");
    let r = read_sheet(&dir, REPORT);
    assert_eq!(
        property(&r, "VariantsStorage")["presentation"]["status"],
        "unavailable"
    );
    let dir = sample(SELECTOR, "");
    fs::write(dir.0.join(STORAGE_FILE), "<broken>").unwrap();
    let r = read_sheet(&dir, REPORT);
    assert_eq!(
        property(&r, "VariantsStorage")["presentation"]["status"],
        "unavailable"
    );
    let dir = sample(
        "<VariantsStorage>SettingsStorage.Unregistered</VariantsStorage>",
        "",
    );
    write(
        &dir,
        "src/SettingsStorages/Unregistered.xml",
        "SettingsStorage",
        "Unregistered",
        "",
        "",
    );
    let r = read_sheet(&dir, REPORT);
    assert_eq!(
        property(&r, "VariantsStorage")["presentation"]["status"],
        "missing"
    );
    let dir = sample("<VariantsStorage/>", "");
    let r = read_sheet(&dir, REPORT);
    assert_eq!(
        property(&r, "VariantsStorage")["presentation"]["kind"],
        "empty"
    );
}
