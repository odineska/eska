use super::{TestDir, Value, fixture, fs, json, json_output, output, use_always_fixture_for_kind};
use eska_project_core::project::{metadata_edit::snapshot, source_lock::SourceLease};

const FORM: &str = "document:Sale/form:Card";

pub(super) fn check(root: &TestDir, form: &str, full: &Value) {
    assert!(full.get("projection").is_none());
    let mut expected = json!({"projection":{"version":1,"sections":["nodes"]}});
    for key in [
        "schemaVersion",
        "form",
        "path",
        "snapshot",
        "xmlContext",
        "writable",
        "nodes",
    ] {
        expected[key] = full.get(key).unwrap().clone();
    }
    let bytes = format!("{}\n", json!({"schema_version":1,"result":expected}));
    for lang in ["ru", "en"] {
        let reply = output(
            root,
            lang,
            &["form-schema", "--form", form, "--section", "nodes"],
            None,
        );
        assert_eq!(reply.status.code(), Some(0));
        assert_eq!(reply.stderr, b"");
        assert_eq!(reply.stdout, bytes.as_bytes());
    }
}

#[test]
fn section_is_optional_localized_and_single_valued() {
    let root = fixture();
    use_always_fixture_for_kind(&root, "Document");
    for (lang, help) in [("ru", "Вернуть узлы"), ("en", "Return nodes")] {
        let usage = output(&root, lang, &["form-schema", "--help"], None);
        assert_eq!(usage.status.code(), Some(0));
        assert_eq!(usage.stderr, b"");
        let text = String::from_utf8(usage.stdout).unwrap();
        assert!(text.contains("--section") && text.contains(help) && text.contains("nodes"));
        for flags in [
            &["--section="][..],
            &["--section", "Nodes"],
            &["--section", "typeOptions"],
            &["--section", "nodes", "--section", "nodes"],
        ] {
            let mut args = vec!["form-schema", "--form", FORM];
            args.extend_from_slice(flags);
            let reply = output(&root, lang, &args, None);
            assert_eq!(reply.status.code(), Some(2));
            assert_eq!(reply.stdout, b"");
            assert_ne!(reply.stderr, b"");
        }
        for extra in [&[][..], &["--section=nodes"][..]] {
            let mut args = vec!["form-schema", "--form", FORM];
            args.extend_from_slice(extra);
            let machine = json_output(&root, lang, &args, None, true);
            args.extend(["--format", "human"]);
            let human = output(&root, lang, &args, None);
            assert_eq!(human.status.code(), Some(0));
            assert_eq!(human.stderr, b"");
            let pretty = serde_json::to_string_pretty(&machine["result"]).unwrap();
            assert_eq!(
                String::from_utf8(human.stdout).unwrap(),
                format!("{pretty}\n")
            );
        }
    }
}

#[test]
fn reads_recheck_the_exact_bytes_binding_target_and_permissions() {
    let root = fixture();
    let (owner, path, descriptor, _) = use_always_fixture_for_kind(&root, "Document");
    let xml = r#"<Form xmlns="http://v8.1c.ru/8.3/xcf/logform" version="2.20">
        <Events><Event name="OnOpen">Opened</Event></Events>
        <ChildItems><InputField name="First" id="5"><DataPath>Object.One</DataPath></InputField></ChildItems>
    </Form>"#;
    let read = |body: &str| {
        let reply = json_output(&root, "en", &["form-schema", "--form", FORM], None, true);
        let full = &reply["result"];
        check(&root, FORM, full);
        assert_eq!(fs::read_to_string(&path).unwrap(), body);
        assert_eq!(full["snapshot"], snapshot(body));
        reply
    };
    fs::write(&path, xml).unwrap();
    let first = read(xml);
    let events = &first["result"]["nodes"][0]["properties"][0];
    assert_eq!(events["property"]["key"]["name"], "Events");
    assert_eq!(events["writable"], false);
    let spaced = format!("\u{feff}{}\r\n", xml.replace('\n', "\r\n"));
    fs::write(&path, &spaced).unwrap();
    let next = read(&spaced);
    assert_eq!(first["result"]["nodes"], next["result"]["nodes"]);
    assert_ne!(first["result"]["snapshot"], next["result"]["snapshot"]);
    let changed = xml
        .replace("First", "Replacement")
        .replace("Object.One", "Object.Two");
    fs::write(&path, &changed).unwrap();
    let live = read(&changed);
    let field = &live["result"]["nodes"][1];
    assert_eq!(field["target"], first["result"]["nodes"][1]["target"]);
    assert_eq!(field["name"], "Replacement");
    assert_eq!(
        field["properties"][0]["property"]["value"]["Text"],
        "Object.Two"
    );
    assert_eq!(live["result"]["writable"], true);
    let lease = SourceLease::acquire(&root.0, std::slice::from_ref(&path)).unwrap();
    let leased = read(&changed);
    drop(lease);
    let permissions = fs::metadata(&path).unwrap().permissions();
    let mut locked = permissions.clone();
    locked.set_readonly(true);
    fs::set_permissions(&path, locked).unwrap();
    let protected = read(&changed);
    fs::set_permissions(&path, permissions).unwrap();
    assert_eq!(protected["result"]["writable"], false);
    assert_eq!(leased["result"]["writable"], false);
    assert_eq!(leased["result"]["nodes"], protected["result"]["nodes"]);
    assert_eq!(protected["result"]["snapshot"], live["result"]["snapshot"]);
    for node in protected["result"]["nodes"].as_array().unwrap() {
        assert!(
            node["properties"]
                .as_array()
                .unwrap()
                .iter()
                .all(|row| row["writable"] == false)
        );
    }
    let rules = root.0.join("src/Ext/ParentConfigurations.bin");
    fs::write(&rules, "invalid supplier rules").unwrap();
    let restricted = read(&changed);
    assert_eq!(restricted["result"]["writable"], false);
    assert_eq!(restricted["result"]["nodes"], protected["result"]["nodes"]);
    fs::write(rules, "{6,0,0,0,0,0}").unwrap();
    fs::write(&owner, descriptor.replace("2.20", "2.21")).unwrap();
    let mixed = read(&changed);
    assert_eq!(mixed["result"]["snapshot"], live["result"]["snapshot"]);
    assert_eq!(mixed["result"]["xmlContext"]["mixedXml"], true);
    assert_eq!(
        mixed["result"]["xmlContext"]["formOwnerXml"]["version"],
        "2.21"
    );
    fs::write(
        &owner,
        descriptor.replace("<Name>Sale</Name>", "<Name>Other</Name>"),
    )
    .unwrap();
    check_failure(&root, FORM);
    fs::write(owner, descriptor.replace("<Form>Card</Form>", "")).unwrap();
    check_failure(&root, FORM);
}

fn check_failure(root: &TestDir, form: &str) {
    let full = json_output(root, "ru", &["form-schema", "--form", form], None, false);
    assert!(full.get("result").is_none());
    for lang in ["ru", "en"] {
        let reply = json_output(
            root,
            lang,
            &["form-schema", "--form", form, "--section", "nodes"],
            None,
            false,
        );
        assert_eq!(reply, full);
    }
}

#[test]
fn projection_keeps_form_validation_and_owner_resolution() {
    let root = fixture();
    let (_, path, _, _) = use_always_fixture_for_kind(&root, "Document");
    for form in ["document:Sale", "document:Sale/form:Missing"] {
        check_failure(&root, form);
    }
    for xml in [
        "<broken>",
        "<Form xmlns='http://v8.1c.ru/8.3/xcf/logform'><BaseForm/></Form>",
        "<Form xmlns='http://v8.1c.ru/8.3/xcf/logform'><ChildItems><InputField name='A' id='1'/><InputField name='B' id='1'/></ChildItems></Form>",
    ] {
        fs::write(&path, xml).unwrap();
        check_failure(&root, FORM);
        assert_eq!(fs::read_to_string(&path).unwrap(), xml);
    }
}
