//! Subsystem contents contain explicit references, not inherited membership or rights.
use super::{
    Client, TestDir, assert_raw, context, descriptor, inspect, json, property, read_sheet,
};
use std::fs;

const ROOT: &str = "subsystem:Root";
const CHILD: &str = "subsystem:Root/subsystem:Child";
const ROOT_FILE: &str = "src/Subsystems/Root.xml";
const CHILD_FILE: &str = "src/Subsystems/Root/Subsystems/Child.xml";

fn row(raw: &str) -> String {
    format!("<r:Item t:type='r:MDObjectRef'>{raw}</r:Item>")
}
fn write(dir: &TestDir, path: &str, xml: &str) {
    let path = dir.0.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(
        path,
        xml.replacen("<MetaDataObject ", "<MetaDataObject version='2.20' ", 1),
    )
    .unwrap();
}
fn fixture(root: &str, child: &str, declares: &str) -> TestDir {
    let dir = TestDir::new();
    fs::write(
        dir.0.join("eska.toml"),
        "[project]\ntype='configuration'\n[build]\nplatform_version='8.3.27.2342'\n",
    )
    .unwrap();
    write(
        &dir,
        "src/Configuration.xml",
        &descriptor(
            "Configuration",
            "Sample",
            "",
            "<Subsystem>Root</Subsystem><Subsystem>Other</Subsystem><Catalog>Companies</Catalog><CommonModule>Work</CommonModule><Constant>Flag</Constant>",
        ),
    );
    write(
        &dir,
        ROOT_FILE,
        &descriptor("Subsystem", "Root", root, declares),
    );
    write(
        &dir,
        CHILD_FILE,
        &descriptor("Subsystem", "Child", child, ""),
    );
    write(
        &dir,
        "src/Subsystems/Other.xml",
        &descriptor("Subsystem", "Other", "", "<Subsystem>Child</Subsystem>"),
    );
    write(
        &dir,
        "src/Subsystems/Other/Subsystems/Child.xml",
        &descriptor("Subsystem", "Child", "", ""),
    );
    write(
        &dir,
        "src/Catalogs/Companies.xml",
        &descriptor(
            "Catalog",
            "Companies",
            "<Synonym><v:item><v:lang>ru</v:lang><v:content>Организации</v:content></v:item><v:item><v:lang>en</v:lang><v:content>Companies</v:content></v:item></Synonym>",
            "<Attribute uuid='22222222-2222-4222-8222-222222222222'><Properties><Name>Code</Name></Properties></Attribute>",
        ),
    );
    write(
        &dir,
        "src/CommonModules/Work.xml",
        &descriptor("CommonModule", "Work", "", ""),
    );
    write(
        &dir,
        "src/Constants/Flag.xml",
        &descriptor("Constant", "Flag", "", ""),
    );
    dir
}

#[test]
fn root_and_child_content_match_cli_tools_and_rpc() {
    let list = format!(
        "<Content>{}{}{}{}{}{}{}</Content>",
        row("Catalog.Companies"),
        row("CommonModule.Work"),
        row("Constant.Flag"),
        row("Subsystem.Other.Subsystem.Child"),
        row("Catalog.Absent"),
        row("Catalog.Companies.Attribute.Code"),
        row("c50631a7-acbc-41c8-a326-ded51da35c92")
    );
    let dir = fixture(&list, &list, "<Subsystem>Child</Subsystem>");
    let before = super::super::bytes(&dir.0);
    for lang in ["ru-RU", "en-US"] {
        let mut client = Client::new(lang);
        client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"subsystem-content","version":"1"},"locale":lang,"allowPropertyEdits":true}));
        let open = client.open(&dir.0);
        for (id, file) in [(ROOT, ROOT_FILE), (CHILD, CHILD_FILE)] {
            let result = inspect(&dir, id, lang, false);
            assert_eq!(inspect(&dir, id, lang, true), result);
            let request = || context(&open, json!({"objectId":id}));
            let sheet = client.ok("metadata/properties", request());
            let value = property(&sheet, "Content");
            assert_eq!(value, property(&result, "Content"));
            let range: std::ops::Range<usize> =
                serde_json::from_value(value["range"].clone()).unwrap();
            assert_eq!(&fs::read_to_string(dir.0.join(file)).unwrap()[range], list);
            let rows = value["value"]["fields"].as_array().unwrap();
            for (row, target) in rows.iter().zip([
                "catalog:Companies",
                "common-module:Work",
                "constant:Flag",
                "subsystem:Other/subsystem:Child",
            ]) {
                assert_eq!(row["presentation"]["target"], target);
                assert_eq!(row["presentation"]["status"], "resolved");
                let reveal = client.ok(
                    "metadata/reveal",
                    context(&open, json!({"objectId":target})),
                );
                assert_eq!(
                    reveal["ancestry"].as_array().unwrap().last().unwrap()["objectId"],
                    target
                );
            }
            assert_eq!(
                rows[0]["presentation"]["caption"],
                json!({"ru-RU":"Организации","en-US":"Companies"})
            );
            assert_eq!(rows[4]["presentation"]["status"], "missing");
            assert_raw(&rows[5]);
            assert_raw(&rows[6]);
            let editing = client.ok("metadata/propertyEditing", request());
            let mut expected = context(&open, result["editing"].clone());
            expected["eventSequence"] = json!("0");
            assert_eq!(editing, expected);
        }
        client.finish();
        assert_eq!(super::super::bytes(&dir.0), before);
    }
}

#[test]
fn malformed_duplicate_and_opaque_content_stays_raw() {
    let r = row("Catalog.Companies");
    for list in [
        format!("<Content>{r}{r}</Content>"),
        format!("<Content>{r}{}</Content>", row("Catalog.companies")),
        format!("<Content>{r}</Content><Content/>"),
        format!("<Content extra='1'>{r}</Content>"),
        format!("<Content xmlns='urn:foreign'>{r}</Content>"),
        format!("<Wrapper><Content>{r}</Content></Wrapper>"),
        format!("<Content>{}</Content>", r.replace("r:Item", "r:Object")),
        format!(
            "<Content>{}</Content>",
            r.replace("r:MDObjectRef", " r:MDObjectRef ")
        ),
        format!("<Content>{r}{}</Content>", "<r:Item/>".repeat(4096)),
    ] {
        let dir = fixture(&list, &list, "<Subsystem>Child</Subsystem>");
        for id in [ROOT, CHILD] {
            for p in read_sheet(&dir, id)["properties"].as_array().unwrap() {
                assert_raw(p);
            }
        }
    }
}

#[test]
fn subsystem_has_separate_bounded_large_content_limit() {
    let list = format!(
        "<Content>{}{}</Content>",
        row("Catalog.Companies"),
        "<r:Item/>".repeat(2406)
    );
    let dir = fixture(&list, &list, "<Subsystem>Child</Subsystem>");
    for id in [ROOT, CHILD] {
        let sheet = read_sheet(&dir, id);
        let content = property(&sheet, "Content");
        let rows = content["value"]["fields"].as_array().unwrap();
        assert_eq!(rows.len(), 2407);
        assert_eq!(rows[0]["presentation"]["target"], "catalog:Companies");
        assert_raw(&rows[2406]);
    }
}

#[test]
fn child_target_with_case_collision_is_not_a_link() {
    let list = format!(
        "<Content>{}</Content>",
        row("Subsystem.Root.Subsystem.Child")
    );
    let dir = fixture(
        &list,
        &list,
        "<Subsystem>Child</Subsystem><Subsystem>child</Subsystem>",
    );
    let sheet = read_sheet(&dir, ROOT);
    let r = &property(&sheet, "Content")["value"]["fields"][0];
    assert_ne!(r["presentation"]["status"], "resolved");
    assert!(r["presentation"].get("target").is_none());
}
