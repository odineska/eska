use super::{call, invoke, json, property_sample};
use std::{fmt::Write as _, fs, path::Path, process::Command};

fn cli(root: &Path, id: &str, locale: &str, omit: bool) -> serde_json::Value {
    let mut command = Command::new(env!("CARGO_BIN_EXE_eska"));
    command
        .current_dir(root)
        .args(["--lang", locale, "metadata", "inspect", "--object", id]);
    if omit {
        command.arg("--omit-children");
    }
    invoke(&mut command, None, true)
}

#[test]
fn omit_children_is_discoverable_and_preserves_properties_and_editing() {
    let dir = property_sample::fixture();
    let before = property_sample::files(&dir.0);
    let list = call(&dir.0, &["list"], None, true);
    let inspect = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["name"] == "metadata.inspect")
        .unwrap();
    assert_eq!(
        inspect["inputSchema"]["properties"]["omitChildren"],
        json!({"type":"boolean","default":false})
    );
    assert_eq!(inspect["inputSchema"]["required"], json!(["objectId"]));
    for lang in ["ru-RU", "en-US"] {
        for id in ["configuration:Discovery", "document:Sale"] {
            let full = cli(&dir.0, id, lang, false);
            assert!(full["result"]["children"].is_array());
            let legacy = call(
                &dir.0,
                &["call", "metadata.inspect", "--lang", lang],
                Some(&json!({"objectId":id})),
                true,
            );
            assert_eq!(legacy, full);
            assert_eq!(
                call(
                    &dir.0,
                    &["call", "metadata.inspect", "--lang", lang],
                    Some(&json!({"objectId":id,"omitChildren":false})),
                    true,
                ),
                full
            );
            let mut expected = full;
            expected["result"]
                .as_object_mut()
                .unwrap()
                .remove("children");
            assert_eq!(cli(&dir.0, id, lang, true), expected);
            assert_eq!(
                call(
                    &dir.0,
                    &["call", "metadata.inspect", "--lang", lang],
                    Some(&json!({"objectId":id,"omitChildren":true})),
                    true,
                ),
                expected
            );
        }
    }
    let invalid = call(
        &dir.0,
        &["call", "metadata.inspect"],
        Some(&json!({"objectId":"configuration:Discovery","omitChildren":"true"})),
        false,
    );
    assert_eq!(invalid["error"]["kind"], "invalid_field");
    assert_eq!(invalid["error"]["details"]["field"], "omitChildren");
    assert_eq!(property_sample::files(&dir.0), before);
}

#[test]
fn omit_children_keeps_the_tools_bound_and_allows_large_root_editing_discovery() {
    let dir = property_sample::fixture();
    let path = dir.0.join("src/Configuration.xml");
    let source = fs::read_to_string(&path).unwrap();
    let mut declarations = String::new();
    for index in 0..19_000 {
        write!(
            declarations,
            "<CommonModule>МодульДляПроверкиПостраничногоЧтенияБольшойКонфигурации{index:05}</CommonModule>"
        )
        .unwrap();
    }
    fs::write(
        &path,
        source.replace("</ChildObjects>", &format!("{declarations}</ChildObjects>")),
    )
    .unwrap();
    let before = property_sample::files(&dir.0);
    let id = "configuration:Discovery";
    let full = cli(&dir.0, id, "en-US", false);
    assert_eq!(full["result"]["children"].as_array().unwrap().len(), 19_004);
    let full_bytes = serde_json::to_vec(&full).unwrap().len();
    assert!(full_bytes > 8 * 1024 * 1024, "{full_bytes} bytes");
    let legacy = call(
        &dir.0,
        &["call", "metadata.inspect"],
        Some(&json!({"objectId":id})),
        false,
    );
    assert_eq!(legacy["error"]["kind"], "component_output_too_large");
    let compact = call(
        &dir.0,
        &["call", "metadata.inspect"],
        Some(&json!({"objectId":id,"omitChildren":true})),
        true,
    );
    let mut expected = full;
    expected["result"]
        .as_object_mut()
        .unwrap()
        .remove("children");
    assert_eq!(compact, expected);
    assert_eq!(compact, cli(&dir.0, id, "en-US", true));
    assert!(serde_json::to_vec(&compact).unwrap().len() < 1024 * 1024);
    let page = call(
        &dir.0,
        &["call", "metadata.list"],
        Some(&json!({"parent":id,"kind":"common-module","limit":2})),
        true,
    );
    assert_eq!(page["result"]["objects"].as_array().unwrap().len(), 2);
    let after = page["result"]["nextAfter"].as_str().unwrap();
    let next = call(
        &dir.0,
        &["call", "metadata.list"],
        Some(&json!({"parent":id,"kind":"common-module","limit":2,"after":after})),
        true,
    );
    assert_eq!(next["result"]["objects"].as_array().unwrap().len(), 2);
    assert_ne!(page["result"]["objects"], next["result"]["objects"]);
    assert_eq!(property_sample::files(&dir.0), before);
}
