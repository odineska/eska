use super::{TestDir, command, fs, success};
use serde_json::{Value, json};
use std::{path::Path, process::Output};

const NS: &str = "http://v8.1c.ru/8.3/MDClasses";
const OBJECT: &str = "common-template:Пример";
const BEFORE: &[u8] = "\u{feff}<Значение>До</Значение>\r\nСтрока".as_bytes();
const AFTER: &[u8] = "<Значение>После\r\nбез закрывающего тега\n\n".as_bytes();

#[test]
fn template_text_replacement_pins_both_sides_and_preserves_non_target_files() {
    for version in ["2.20", "2.22"] {
        let stand = TestDir::new();
        let root = stand.0.as_path();
        let (configuration, descriptor, body, neighbor) = setup(root, version);

        let start = state(root);
        assert_eq!(start["writable"], true);
        assert_eq!(start["text"]["bom"], true);
        assert_eq!(start["text"]["byteLength"], BEFORE.len());
        assert_eq!(
            Path::new(start["path"].as_str().unwrap()),
            Path::new("CommonTemplates/Пример/Ext/Template.txt")
        );
        let mut request = json!({"schemaVersion":1,"objectId":OBJECT,"snapshot":start["snapshot"]});
        let file = root.join("input.txt");
        for invalid in [&b"\xff"[..], b"foo\0bar", b"\xef\xbb\xbf", b""] {
            fs::write(&file, invalid).unwrap();
            assert!(!run(root, "preview", &request).status.success());
        }
        fs::write(&file, vec![b'a'; 4 * 1024 * 1024 + 1]).unwrap();
        assert!(!run(root, "preview", &request).status.success());

        fs::write(&file, AFTER).unwrap();
        let preview = success(&run(root, "preview", &request))["result"].clone();
        assert_eq!(preview["paths"], json!([start["path"]]));
        assert_eq!(preview["before"], start["text"]);
        assert_eq!(preview["after"]["bom"], false);
        assert_eq!(fs::read(&body).unwrap(), BEFORE);
        request["outputSnapshot"] = preview["outputSnapshot"].clone();

        fs::write(&file, b"Candidate changed").unwrap();
        assert!(!run(root, "apply", &request).status.success());
        fs::write(&file, AFTER).unwrap();
        fs::write(&body, b"Target changed").unwrap();
        assert!(!run(root, "apply", &request).status.success());
        assert_eq!(fs::read(&body).unwrap(), b"Target changed");
        fs::write(&body, BEFORE).unwrap();

        let extra = body.with_file_name("Template.xml");
        fs::write(&extra, b"<untouched/>").unwrap();
        assert!(!run(root, "apply", &request).status.success());
        assert_eq!(fs::read(&extra).unwrap(), b"<untouched/>");
        fs::remove_file(&extra).unwrap();

        check_protection(root, &body, &neighbor, &request);

        let original = fs::read_to_string(&descriptor).unwrap();
        fs::write(
            &descriptor,
            original.replace("TextDocument", "HTMLDocument"),
        )
        .unwrap();
        assert!(!inspect(root).status.success());
        fs::write(
            &descriptor,
            original.replace("TextDocument", "SpreadsheetDocument"),
        )
        .unwrap();
        assert!(!inspect(root).status.success());
        fs::write(
            &descriptor,
            original.replace("TextDocument", "DataCompositionSchema"),
        )
        .unwrap();
        assert!(!inspect(root).status.success());
        fs::write(&descriptor, format!("{original}\n")).unwrap();
        assert!(!run(root, "apply", &request).status.success());
        fs::write(&descriptor, &original).unwrap();

        let registration = fs::read_to_string(&configuration).unwrap();
        fs::write(
            &configuration,
            registration.replace("<CommonTemplate>Пример</CommonTemplate>", ""),
        )
        .unwrap();
        assert!(!run(root, "apply", &request).status.success());
        fs::write(&configuration, &registration).unwrap();

        success(&run(root, "apply", &request));
        assert_eq!(fs::read(&body).unwrap(), AFTER);
        assert_eq!(state(root)["text"], preview["after"]);
        assert!(!run(root, "apply", &request).status.success());

        request["snapshot"] = state(root)["snapshot"].clone();
        let no_op = success(&run(root, "preview", &request))["result"].clone();
        assert_eq!(no_op["changed"], false);
        assert_eq!(no_op["paths"], json!([]));
        assert_eq!(no_op["resultSnapshot"], request["snapshot"]);
        request["outputSnapshot"] = no_op["outputSnapshot"].clone();
        success(&run(root, "apply", &request));

        fs::write(&file, BEFORE).unwrap();
        request["outputSnapshot"] =
            success(&run(root, "preview", &request))["result"]["outputSnapshot"].clone();
        success(&run(root, "apply", &request));
        assert_eq!(state(root), start);
        assert_eq!(fs::read(&body).unwrap(), BEFORE);
        assert_eq!(fs::read(&descriptor).unwrap(), original.as_bytes());
        assert_eq!(fs::read(&configuration).unwrap(), registration.as_bytes());
        assert_eq!(fs::read(&neighbor).unwrap(), b"neighbor");
    }
}

#[test]
fn template_byte_only_changes_have_distinct_preview_facts_and_reversible_bytes() {
    let stand = TestDir::new();
    let root = stand.0.as_path();
    let (_, _, body, _) = setup(root, "2.22");
    let initial = state(root);
    let input = root.join("input.txt");
    let cases = [
        (
            BEFORE.strip_prefix(b"\xef\xbb\xbf").unwrap().to_vec(),
            false,
            json!({"lf":0,"crLf":1,"cr":0,"finalEol":"none"}),
        ),
        (
            "\u{feff}<Значение>До</Значение>\nСтрока"
                .as_bytes()
                .to_vec(),
            true,
            json!({"lf":1,"crLf":0,"cr":0,"finalEol":"none"}),
        ),
        (
            [BEFORE, b"\n"].concat(),
            true,
            json!({"lf":1,"crLf":1,"cr":0,"finalEol":"lf"}),
        ),
        (
            "\u{feff}<Значение>До</Значение>\rСтрока\r"
                .as_bytes()
                .to_vec(),
            true,
            json!({"lf":0,"crLf":0,"cr":2,"finalEol":"cr"}),
        ),
        (
            [BEFORE, b"\r\n"].concat(),
            true,
            json!({"lf":0,"crLf":2,"cr":0,"finalEol":"crLf"}),
        ),
    ];
    assert_eq!(
        initial["text"]["lineEndings"],
        json!({"lf":0,"crLf":1,"cr":0,"finalEol":"none"})
    );
    for (candidate, bom, endings) in cases {
        let replace = |expected: &Value, data: &[u8]| {
            fs::write(&input, data).unwrap();
            let mut request =
                json!({"schemaVersion":1,"objectId":OBJECT,"snapshot":expected["snapshot"]});
            let preview = success(&run(root, "preview", &request))["result"].clone();
            assert_eq!(preview["changed"], true);
            assert_ne!(preview["before"]["snapshot"], preview["after"]["snapshot"]);
            request["outputSnapshot"] = preview["outputSnapshot"].clone();
            let applied = success(&run(root, "apply", &request));
            assert_eq!(
                preview["resultSnapshot"],
                applied["result"]["resultSnapshot"]
            );
            assert_eq!(preview["resultSnapshot"], state(root)["snapshot"]);
            assert_eq!(fs::read(&body).unwrap(), data);
            preview
        };
        let edit = replace(&initial, &candidate);
        assert_eq!(edit["after"]["bom"], bom);
        assert_eq!(edit["after"]["lineEndings"], endings);
        replace(&state(root), BEFORE);
        assert_eq!(state(root), initial);
    }
}

#[test]
fn template_creation_publishes_all_three_files_only_after_review() {
    for version in ["2.20", "2.22"] {
        let stand = TestDir::new();
        let root = stand.0.as_path();
        let (config, _, _, neighbor) = setup(root, version);
        let source = root.join("src");
        let body = source.join("CommonTemplates/Новый/Ext/Template.txt");
        let descriptor = source.join("CommonTemplates/Новый.xml");
        let incoming = root.join("input.txt");
        let request = json!({"schemaVersion":1,"name":"Новый"});
        let registration = fs::read_to_string(&config).unwrap();

        fs::write(&incoming, b"").unwrap();
        assert!(!run(root, "create-preview", &request).status.success());
        fs::write(&incoming, BEFORE).unwrap();
        let plan = success(&run(root, "create-preview", &request));
        assert_eq!(plan["result"]["objectId"], "common-template:Новый");
        let files = plan["result"]["files"].as_array().unwrap();
        assert_eq!(files.len(), 3);
        assert!(files.iter().any(|file| file["action"] == "update"));
        assert!(!descriptor.exists() && !body.exists());
        assert_eq!(fs::read_to_string(&config).unwrap(), registration);

        fs::write(&incoming, AFTER).unwrap();
        assert!(!run(root, "create-apply", &plan).status.success());
        fs::write(&incoming, BEFORE).unwrap();
        fs::write(&config, format!("{registration}\n")).unwrap();
        assert!(!run(root, "create-apply", &plan).status.success());
        fs::write(&config, &registration).unwrap();

        fs::create_dir_all(body.parent().unwrap()).unwrap();
        fs::write(&body, b"orphan").unwrap();
        assert!(!run(root, "create-apply", &plan).status.success());
        assert_eq!(fs::read(&body).unwrap(), b"orphan");
        fs::remove_dir_all(source.join("CommonTemplates/Новый")).unwrap();

        assert!(!descriptor.exists() && !body.exists());
        assert_eq!(fs::read_to_string(&config).unwrap(), registration);
        assert_eq!(fs::read(&neighbor).unwrap(), b"neighbor");

        success(&run(root, "create-apply", &plan));
        let manifest = fs::read_to_string(&config).unwrap();
        assert_eq!(
            manifest
                .matches("<CommonTemplate>Новый</CommonTemplate>")
                .count(),
            1
        );
        let xml = fs::read_to_string(&descriptor).unwrap();
        assert!(xml.contains(&format!("version=\"{version}\"")));
        assert!(xml.contains("<TemplateType>TextDocument</TemplateType>"));
        assert!(
            xml.contains(
                plan["result"]["prepared"]["identities"]["object"]
                    .as_str()
                    .unwrap()
            )
        );
        assert_eq!(fs::read(&body).unwrap(), BEFORE);

        let state = success(
            &command(root, "ru")
                .args([
                    "metadata",
                    "common-text-template",
                    "--object",
                    "common-template:Новый",
                ])
                .output()
                .unwrap(),
        );
        assert_eq!(state["result"]["writable"], true);
        assert_eq!(state["result"]["text"]["bom"], true);
        assert!(!run(root, "create-apply", &plan).status.success());
        assert!(
            !run(
                root,
                "create-preview",
                &json!({"schemaVersion":1,"name":"новый"})
            )
            .status
            .success()
        );
    }
}

#[test]
fn template_creation_rejects_unverified_profile() {
    let stand = TestDir::new();
    let root = stand.0.as_path();
    let (config, _, _, _) = setup(root, "2.21");
    let before = fs::read(&config).unwrap();
    fs::write(root.join("input.txt"), BEFORE).unwrap();
    assert!(
        !run(
            root,
            "create-preview",
            &json!({"schemaVersion":1,"name":"Новый"})
        )
        .status
        .success()
    );
    assert_eq!(fs::read(&config).unwrap(), before);
}

fn check_protection(root: &Path, body: &Path, neighbor: &Path, request: &Value) {
    #[cfg(unix)]
    {
        fs::remove_file(body).unwrap();
        std::os::unix::fs::symlink(neighbor, body).unwrap();
        assert!(!inspect(root).status.success());
        assert!(!run(root, "apply", request).status.success());
        fs::remove_file(body).unwrap();
        fs::write(body, BEFORE).unwrap();
    }

    let permissions = fs::metadata(body).unwrap().permissions();
    let mut read_only = permissions.clone();
    read_only.set_readonly(true);
    fs::set_permissions(body, read_only).unwrap();
    assert_eq!(state(root)["writable"], false);
    assert!(!run(root, "apply", request).status.success());
    fs::set_permissions(body, permissions).unwrap();
    assert_eq!(fs::read(neighbor).unwrap(), b"neighbor");
}

fn setup(
    root: &Path,
    version: &str,
) -> (
    std::path::PathBuf,
    std::path::PathBuf,
    std::path::PathBuf,
    std::path::PathBuf,
) {
    let source = root.join("src");
    let configuration = source.join("Configuration.xml");
    let descriptor = source.join("CommonTemplates/Пример.xml");
    let body = source.join("CommonTemplates/Пример/Ext/Template.txt");
    let neighbor = source.join("CommonTemplates/Соседний/Ext/Template.txt");
    for path in [&body, &neighbor] {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
    }
    fs::write(root.join("eska.toml"), "[project]\ntype='configuration'\n").unwrap();
    fs::write(&configuration, format!("<MetaDataObject xmlns='{NS}' version='{version}'><Configuration uuid='11111111-1111-4111-8111-111111111111'><Properties><Name>Demo</Name></Properties><ChildObjects><CommonTemplate>Пример</CommonTemplate><CommonTemplate>Соседний</CommonTemplate></ChildObjects></Configuration></MetaDataObject>")).unwrap();
    let template = |name, uuid| {
        format!(
            "<MetaDataObject xmlns='{NS}' version='{version}'><CommonTemplate uuid='{uuid}'><Properties><Name>{name}</Name><TemplateType>TextDocument</TemplateType></Properties></CommonTemplate></MetaDataObject>"
        )
    };
    fs::write(
        &descriptor,
        template("Пример", "22222222-2222-4222-8222-222222222222"),
    )
    .unwrap();
    fs::write(
        source.join("CommonTemplates/Соседний.xml"),
        template("Соседний", "33333333-3333-4333-8333-333333333333"),
    )
    .unwrap();
    fs::write(&body, BEFORE).unwrap();
    fs::write(&neighbor, b"neighbor").unwrap();
    (configuration, descriptor, body, neighbor)
}

fn inspect(root: &Path) -> Output {
    command(root, "ru")
        .args(["metadata", "common-text-template", "--object", OBJECT])
        .output()
        .unwrap()
}

fn state(root: &Path) -> Value {
    success(&inspect(root))["result"].clone()
}

fn run(root: &Path, action: &str, request: &Value) -> Output {
    let path = root.join("request.json");
    fs::write(&path, request.to_string()).unwrap();
    command(root, "en")
        .args(["metadata", &format!("common-text-template-{action}")])
        .arg(path)
        .arg("--text")
        .arg(root.join("input.txt"))
        .output()
        .unwrap()
}
