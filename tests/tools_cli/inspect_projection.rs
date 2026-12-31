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

fn sorted_children(full: &serde_json::Value, kind: &str) -> Vec<serde_json::Value> {
    let mut expected = full["result"]["children"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|node| node["metadataKind"] == kind && node["id"]["objectId"].is_string())
        .cloned()
        .collect::<Vec<_>>();
    expected.sort_unstable_by(|a, b| {
        a["id"]["objectId"]
            .as_str()
            .cmp(&b["id"]["objectId"].as_str())
    });
    expected
}

#[test]
fn bounded_page_projection_matches_full_sorted_objects_and_all_cursors() {
    let dir = property_sample::fixture();
    let path = dir.0.join("src/Configuration.xml");
    let source = fs::read_to_string(&path).unwrap();
    let mut declarations = String::new();
    // The registry order is deliberately not the machine cursor order.
    for i in (0..1_103).rev() {
        let prefix = if i % 3 == 0 { "Анализ" } else { "Module" };
        write!(declarations, "<CommonModule>{prefix}{i:04}</CommonModule>").unwrap();
    }
    fs::write(
        &path,
        source.replace("</ChildObjects>", &format!("{declarations}</ChildObjects>")),
    )
    .unwrap();
    let before = property_sample::files(&dir.0);
    let root_id = "configuration:Discovery";
    for lang in ["ru-RU", "en-US"] {
        let full = cli(&dir.0, root_id, lang, false);
        let expected = sorted_children(&full, "common-module");
        assert!(expected.len() >= 1_103);
        for (search, limit) in [(None, 500), (Some("АНАЛИЗ"), 137), (Some("missing"), 1)] {
            let expected = expected
                .iter()
                .filter(|node| {
                    search.is_none_or(|s| {
                        node["id"]["objectId"]
                            .as_str()
                            .unwrap()
                            .to_lowercase()
                            .contains(&s.to_lowercase())
                    })
                })
                .cloned()
                .collect::<Vec<_>>();
            let mut after = None;
            let mut all = Vec::new();
            loop {
                let mut request = json!({"parent":root_id,"kind":"common-module","limit":limit});
                if let Some(s) = search {
                    request["search"] = json!(s);
                }
                if let Some(cursor) = &after {
                    request["after"] = json!(cursor);
                }
                let page = call(
                    &dir.0,
                    &["call", "metadata.list", "--lang", lang],
                    Some(&request),
                    true,
                );
                let objects = page["result"]["objects"].as_array().unwrap();
                let end = (all.len() + limit).min(expected.len());
                assert_eq!(objects, &expected[all.len()..end]);
                all.extend(objects.iter().cloned());
                if page["result"]["nextAfter"].is_null() {
                    break;
                }
                assert_eq!(objects.len(), limit);
                let cursor = page["result"]["nextAfter"].as_str().unwrap().to_owned();
                assert_eq!(objects.last().unwrap()["id"]["objectId"], cursor);
                after = Some(cursor);
            }
            assert_eq!(all, expected);
        }
        let last = expected.last().unwrap()["id"]["objectId"].as_str().unwrap();
        let empty = call(
            &dir.0,
            &["call", "metadata.list", "--lang", lang],
            Some(&json!({"parent":root_id,"kind":"common-module","limit":1,"after":last})),
            true,
        );
        assert_eq!(empty["result"]["objects"], json!([]));
        assert_eq!(empty["result"]["nextAfter"], json!(null));
        let full = cli(&dir.0, "document:Sale", lang, false);
        let expected = sorted_children(&full, "attribute");
        let actual = call(
            &dir.0,
            &["call", "metadata.list", "--lang", lang],
            Some(&json!({"parent":"document:Sale","kind":"attribute","limit":500})),
            true,
        );
        assert_eq!(actual["result"]["objects"], json!(expected));
        assert_eq!(actual["result"]["nextAfter"], json!(null));
    }
    assert_eq!(property_sample::files(&dir.0), before);
}
