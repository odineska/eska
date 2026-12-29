//! Explicit common-attribute content rows expose metadata, not effective usage or separation.
use super::{
    Client, TestDir, assert_raw, context, descriptor, inspect, json, property, read_sheet,
};
use std::fs;

const ID: &str = "common-attribute:Shared";
const OWNER: &str = "src/CommonAttributes/Shared.xml";
const TARGETS: &[(&str, &str, &str)] = &[
    ("Catalog", "Catalogs", "catalog"),
    (
        "InformationRegister",
        "InformationRegisters",
        "information-register",
    ),
    ("Constant", "Constants", "constant"),
    ("ScheduledJob", "ScheduledJobs", "scheduled-job"),
    (
        "ChartOfCharacteristicTypes",
        "ChartsOfCharacteristicTypes",
        "chart-of-characteristic-types",
    ),
    ("ExchangePlan", "ExchangePlans", "exchange-plan"),
    (
        "IntegrationService",
        "IntegrationServices",
        "integration-service",
    ),
];

fn row(raw: &str, usage: &str) -> String {
    format!(
        "<r:Item><r:Metadata>{raw}</r:Metadata><r:Use>{usage}</r:Use><r:ConditionalSeparation/></r:Item>"
    )
}
fn fixture(props: &str, extra: &str) -> TestDir {
    let dir = TestDir::new();
    fs::write(
        dir.0.join("eska.toml"),
        "[project]\ntype='configuration'\n[build]\nplatform_version='8.3.27.2342'\n",
    )
    .unwrap();
    let declarations = TARGETS.iter().fold(
        format!("<CommonAttribute>Shared</CommonAttribute>{extra}"),
        |mut s, (kind, _, _)| {
            use std::fmt::Write;
            write!(s, "<{kind}>Probe</{kind}>").unwrap();
            s
        },
    );
    let syn = "<Synonym><v:item><v:lang>ru</v:lang><v:content>Проверка</v:content></v:item><v:item><v:lang>en</v:lang><v:content>Probe caption</v:content></v:item></Synonym>";
    let mut files = vec![
        (
            "src/Configuration.xml".to_owned(),
            descriptor("Configuration", "Sample", "", &declarations),
        ),
        (
            OWNER.to_owned(),
            descriptor("CommonAttribute", "Shared", props, ""),
        ),
    ];
    for (kind, folder, _) in TARGETS {
        files.push((
            format!("src/{folder}/Probe.xml"),
            descriptor(kind, "Probe", syn, ""),
        ));
    }
    for (name, xml) in files {
        let path = dir.0.join(name);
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
fn exact_metadata_fields_match_cli_tools_rpc_and_keep_usage() {
    let mut content = String::from("<Content>");
    for (i, (kind, _, _)) in TARGETS.iter().enumerate() {
        content.push_str(&row(
            &format!("{kind}.Probe"),
            if i % 2 == 0 { "Use" } else { "DontUse" },
        ));
    }
    content.push_str(&row("Catalog.Absent", "Auto"));
    content.push_str("</Content>");
    let dir = fixture(&content, "");
    let before = super::super::bytes(&dir.0);
    let xml = fs::read_to_string(dir.0.join(OWNER)).unwrap();
    for locale in ["ru-RU", "en-US"] {
        let result = inspect(&dir, ID, locale, false);
        assert_eq!(inspect(&dir, ID, locale, true), result);
        let mut client = Client::new(locale);
        client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"common-attribute","version":"1"},"locale":locale,"allowPropertyEdits":true}));
        let open = client.open(&dir.0);
        let request = || context(&open, json!({"objectId":ID}));
        let sheet = client.ok("metadata/properties", request());
        let value = property(&sheet, "Content");
        let cli = property(&result, "Content");
        let range: std::ops::Range<usize> = serde_json::from_value(value["range"].clone()).unwrap();
        assert_eq!(&xml[range], content);
        let rows = value["value"]["fields"].as_array().unwrap();
        let cli_rows = cli["value"]["fields"].as_array().unwrap();
        for (i, (_, _, kind)) in TARGETS.iter().enumerate() {
            let fields = rows[i]["value"]["fields"].as_array().unwrap();
            let target = format!("{kind}:Probe");
            assert_eq!(fields[0], cli_rows[i]["value"]["fields"][0]);
            assert_eq!(fields[0]["presentation"]["target"], target);
            assert_eq!(fields[0]["presentation"]["status"], "resolved");
            assert_eq!(
                fields[0]["presentation"]["caption"],
                json!({"ru-RU":"Проверка","en-US":"Probe caption"})
            );
            assert_eq!(
                fields[1]["value"]["text"],
                if i % 2 == 0 { "Use" } else { "DontUse" }
            );
            assert_raw(&fields[1]);
            assert_eq!(fields[2]["value"]["text"], "");
            assert_eq!(fields[2]["presentation"]["kind"], "empty");
            assert_eq!(fields[2], cli_rows[i]["value"]["fields"][2]);
            let reveal = client.ok(
                "metadata/reveal",
                context(&open, json!({"objectId":target})),
            );
            assert_eq!(
                reveal["ancestry"].as_array().unwrap().last().unwrap()["objectId"],
                target
            );
        }
        let missing = &rows[TARGETS.len()]["value"]["fields"][0];
        assert_eq!(missing["presentation"]["status"], "missing");
        assert!(missing["presentation"].get("target").is_none());
        let editing = client.ok("metadata/propertyEditing", request());
        let mut expected = context(&open, result["editing"].clone());
        expected["eventSequence"] = json!("0");
        assert_eq!(editing, expected);
        client.finish();
        assert_eq!(super::super::bytes(&dir.0), before);
    }
}

#[test]
fn duplicates_and_unverified_shapes_do_not_get_links() {
    let valid = row("Catalog.Probe", "Use");
    for props in [
        format!(
            "<Content>{valid}{}</Content>",
            row("Catalog.Probe", "DontUse")
        ),
        format!("<Content>{valid}</Content><Content/>"),
        format!("<Wrapper><Content>{valid}</Content></Wrapper>"),
        format!("<Content custom='1'>{valid}</Content>"),
        format!(
            "<Content>{}</Content>",
            row("Catalog.Probe.Attribute.Other", "Use")
        ),
        format!(
            "<Content>{}</Content>",
            valid.replace("<r:Item>", "<r:Item custom='1'>")
        ),
        format!(
            "<Content>{}</Content>",
            valid.replace("<r:Metadata>", "<r:Metadata custom='1'>")
        ),
        format!(
            "<Content>{}</Content>",
            valid.replace(
                "<r:ConditionalSeparation/>",
                "<r:ConditionalSeparation>Constant.Probe</r:ConditionalSeparation>"
            )
        ),
        format!(
            "<Content>{}</Content>",
            valid.replace("<r:Use>Use", "<r:Use>Invalid")
        ),
        format!(
            "<Content>{}</Content>",
            valid.replace("<r:Use>Use</r:Use>", "")
        ),
        format!("<Content>{valid}{}</Content>", "<r:Item/>".repeat(1024)),
    ] {
        let dir = fixture(&props, "");
        for p in read_sheet(&dir, ID)["properties"].as_array().unwrap() {
            assert_raw(p);
        }
        let cli = inspect(&dir, ID, "en-US", false);
        assert_eq!(inspect(&dir, ID, "en-US", true), cli);
    }
}

#[test]
fn ambiguous_missing_or_broken_targets_and_extensions_do_not_navigate() {
    let content = format!("<Content>{}</Content>", row("Catalog.Probe", "Use"));
    let dir = fixture(&content, "<Catalog>probe</Catalog>");
    let sheet = read_sheet(&dir, ID);
    let value = &property(&sheet, "Content")["value"]["fields"][0]["value"]["fields"][0];
    assert_eq!(value["presentation"]["status"], "unavailable");
    assert!(value["presentation"].get("target").is_none());
    let dir = fixture(&content, "");
    fs::write(dir.0.join("src/Catalogs/Probe.xml"), "<broken").unwrap();
    let sheet = read_sheet(&dir, ID);
    let value = &property(&sheet, "Content")["value"]["fields"][0]["value"]["fields"][0];
    assert_eq!(value["presentation"]["status"], "unavailable");
    assert!(value["presentation"].get("target").is_none());
    let dir = fixture(&content, "");
    super::make_extension(&dir);
    assert_raw(property(&read_sheet(&dir, ID), "Content"));
}
