//! Saved task addressing links must not navigate outside their declared owner/register.
use super::input_by_string::{fixture, write};
use super::{Client, TestDir, assert_raw, context, inspect, json, property, read_sheet};
const TASK: &str = "task:Job";
const ATTR: &str = "task:Job/addressing-attribute:Executor";
const DIM: &str = "information-register:Executors/dimension:Executor";
const ROOT: &str = "information-register:Executors";
const TASK_FILE: &str = "src/Tasks/Job.xml";
const REGISTER_FILE: &str = "src/InformationRegisters/Executors.xml";
const ADDRESSING: &str = "<Addressing>InformationRegister.Executors</Addressing>";
const MAIN: &str =
    "<MainAddressingAttribute>Task.Job.AddressingAttribute.Executor</MainAddressingAttribute>";
const DIMENSION: &str =
    "<AddressingDimension>InformationRegister.Executors.Dimension.Executor</AddressingDimension>";
const SYNONYMS: &str = "<Synonym><v:item><v:lang>ru</v:lang><v:content>Исполнитель</v:content></v:item><v:item><v:lang>en</v:lang><v:content>Executor</v:content></v:item></Synonym>";
fn child(kind: &str, name: &str, props: &str) -> String {
    format!(
        "<{kind} uuid='22222222-2222-4222-8222-222222222222'><Properties><Name>{name}</Name>{SYNONYMS}{props}</Properties></{kind}>"
    )
}
fn sample(addressing: &str, main: &str, dimension: &str) -> TestDir {
    let dir = fixture(
        "",
        "",
        "<Task>Job</Task><Task>Other</Task><InformationRegister>Executors</InformationRegister><InformationRegister>Other</InformationRegister>",
    );
    write(
        &dir,
        TASK_FILE,
        "Task",
        "Job",
        &format!("{addressing}{main}"),
        &child("AddressingAttribute", "Executor", dimension),
    );
    write(
        &dir,
        "src/Tasks/Other.xml",
        "Task",
        "Other",
        "",
        &child("AddressingAttribute", "Executor", ""),
    );
    for name in ["Executors", "Other"] {
        write(
            &dir,
            &format!("src/InformationRegisters/{name}.xml"),
            "InformationRegister",
            name,
            "",
            &child("Dimension", "Executor", ""),
        );
    }
    dir
}

#[test]
fn task_addressing_links_match_cli_tools_and_rpc_and_reveal_exact_targets() {
    let dir = sample(ADDRESSING, MAIN, DIMENSION);
    let before = super::super::bytes(&dir.0);
    for lang in ["ru-RU", "en-US"] {
        let mut client = Client::new(lang);
        client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"task-addressing","version":"1"},"locale":lang,"allowPropertyEdits":true}));
        let open = client.open(&dir.0);
        for (id, names, targets) in [
            (
                TASK,
                vec!["Addressing", "MainAddressingAttribute"],
                vec![ROOT, ATTR],
            ),
            (ATTR, vec!["AddressingDimension"], vec![DIM]),
        ] {
            let c = inspect(&dir, id, lang, false);
            assert_eq!(inspect(&dir, id, lang, true), c);
            let request = || context(&open, json!({"objectId":id}));
            let r = client.ok("metadata/properties", request());
            for (name, target) in names.into_iter().zip(targets) {
                let value = property(&r, name);
                assert_eq!(value, property(&c, name));
                assert_eq!(value["presentation"]["target"], target);
                if target != ROOT {
                    assert_eq!(
                        value["presentation"]["caption"],
                        json!({"ru-RU":"Исполнитель","en-US":"Executor"})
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
            let mut expected = context(&open, c["editing"].clone());
            expected["eventSequence"] = json!("0");
            assert_eq!(client.ok("metadata/propertyEditing", request()), expected);
        }
        client.finish();
        assert_eq!(super::super::bytes(&dir.0), before);
    }
}

#[test]
fn task_addressing_rejects_other_owner_register_and_ambiguous_saved_fields() {
    for main in [
        MAIN.replace("Task.Job.", "Task.Other."),
        MAIN.repeat(2),
        MAIN.replace(
            "<MainAddressingAttribute>",
            "<MainAddressingAttribute extra='1'>",
        ),
    ] {
        let dir = sample(ADDRESSING, &main, DIMENSION);
        let sheet = read_sheet(&dir, TASK);
        assert_eq!(
            property(&sheet, "Addressing")["presentation"]["target"],
            ROOT
        );
        for p in sheet["properties"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|p| p["key"]["name"] == "MainAddressingAttribute")
        {
            assert_raw(p);
        }
        assert_eq!(
            inspect(&dir, TASK, "en-US", false)["properties"],
            sheet["properties"]
        );
    }
    for (addressing, dimension) in [
        (
            ADDRESSING.to_owned(),
            DIMENSION.replace(
                "InformationRegister.Executors.",
                "InformationRegister.Other.",
            ),
        ),
        (ADDRESSING.repeat(2), DIMENSION.to_owned()),
        (
            ADDRESSING.replace("Executors", "Other"),
            DIMENSION.to_owned(),
        ),
        (
            ADDRESSING.replace("<Addressing>", "<Addressing extra='1'>"),
            DIMENSION.to_owned(),
        ),
        (ADDRESSING.to_owned(), DIMENSION.repeat(2)),
        (
            ADDRESSING.to_owned(),
            DIMENSION.replace("<AddressingDimension>", "<AddressingDimension extra='1'>"),
        ),
    ] {
        let dir = sample(&addressing, MAIN, &dimension);
        let sheet = read_sheet(&dir, ATTR);
        for p in sheet["properties"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|p| p["key"]["name"] == "AddressingDimension")
        {
            assert_raw(p);
        }
        assert_eq!(
            inspect(&dir, ATTR, "en-US", true)["properties"],
            sheet["properties"]
        );
    }
}

#[test]
fn task_addressing_requires_live_canonical_source_and_target() {
    let dir = sample(ADDRESSING, MAIN, DIMENSION);
    let mut client = Client::new("en-US");
    client.initialize("en-US");
    let open = client.open(&dir.0);
    let request = || context(&open, json!({"objectId":ATTR}));
    let sheet = client.ok("metadata/properties", request());
    assert_eq!(
        property(&sheet, "AddressingDimension")["presentation"]["target"],
        DIM
    );
    // The same cached project must not keep an old target after the selected register changes.
    write(
        &dir,
        TASK_FILE,
        "Task",
        "Job",
        &format!("{}{}", ADDRESSING.replace("Executors", "Other"), MAIN),
        &child("AddressingAttribute", "Executor", DIMENSION),
    );
    let changed = client.request("metadata/properties", request());
    assert_eq!(changed["error"]["data"]["kind"], "source_changed");
    assert!(changed.get("result").is_none());
    client.finish();
    let sheet = read_sheet(&dir, ATTR);
    assert_raw(property(&sheet, "AddressingDimension"));
    let dir = sample(ADDRESSING, MAIN, DIMENSION);
    write(
        &dir,
        REGISTER_FILE,
        "InformationRegister",
        "Executors",
        "",
        &format!(
            "{}{}",
            child("Dimension", "Executor", ""),
            child("Dimension", "executor", "")
        ),
    );
    let sheet = read_sheet(&dir, ATTR);
    assert!(
        property(&sheet, "AddressingDimension")["presentation"]
            .get("target")
            .is_none()
    );
    let dir = sample(ADDRESSING, MAIN, DIMENSION);
    write(
        &dir,
        TASK_FILE,
        "Task",
        "Job",
        &format!("{ADDRESSING}{MAIN}"),
        &format!(
            "{}{}",
            child("AddressingAttribute", "Executor", DIMENSION),
            child("AddressingAttribute", "executor", "")
        ),
    );
    let sheet = read_sheet(&dir, TASK);
    assert!(
        property(&sheet, "MainAddressingAttribute")["presentation"]
            .get("target")
            .is_none()
    );
}
