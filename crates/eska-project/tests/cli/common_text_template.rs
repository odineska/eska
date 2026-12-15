use super::{TestDir, command, fs, success};
use serde_json::{Value, json};
use std::{path::Path, process::Output};

const NS: &str = "http://v8.1c.ru/8.3/MDClasses";
const OBJECT: &str = "common-template:Пример";
const BEFORE: &[u8] = "\u{feff}<Значение>До</Значение>\r\nСтрока".as_bytes();
const AFTER: &[u8] = "<Значение>После\r\nбез закрывающего тега\n\n".as_bytes();

#[test]
fn template_text_replacement_pins_both_sides_and_preserves_non_target_files() {
    for version in ["2.20", "2.21", "2.22"] {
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
        let mismatched = if version == "2.21" { "2.22" } else { "2.21" };
        fs::write(&descriptor, original.replace(version, mismatched)).unwrap();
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
    for version in ["2.20", "2.21", "2.22"] {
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
    let (config, _, _, _) = setup(root, "2.23");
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

const HTML_NS: &str = "http://v8.1c.ru/8.3/xcf/extrnprops";

fn html_manifest(pages: &str) -> String {
    format!(
        "\u{feff}<?xml version='1.0' encoding='UTF-8'?><Help xmlns='{HTML_NS}' version='2.20'>{pages}</Help>"
    )
}

fn html_fixture(root: &Path, version: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let (_, descriptor, text, _) = setup(root, version);
    let ext = text.parent().unwrap();
    fs::remove_file(&text).unwrap();
    let xml = fs::read_to_string(&descriptor)
        .unwrap()
        .replace("TextDocument", "HTMLDocument");
    fs::write(&descriptor, xml).unwrap();
    let manifest = ext.join("Template.xml");
    let pages = ext.join("Template");
    fs::create_dir(&pages).unwrap();
    fs::write(
        &manifest,
        html_manifest("<Page>ru</Page><Page>en</Page>")
            .replace("version='2.20'", &format!("version='{version}'")),
    )
    .unwrap();
    fs::write(pages.join("ru.html"), "\u{feff}<p>Соседняя страница</p>").unwrap();
    fs::write(pages.join("en.html"), "<p>Before</p>\r\n").unwrap();
    (manifest, pages)
}

fn html_inspect(root: &Path, language: &str) -> Output {
    command(root, "en")
        .args([
            "metadata",
            "common-html-template",
            "--object",
            OBJECT,
            "--language",
            language,
        ])
        .output()
        .unwrap()
}

fn html_edit(root: &Path, action: &str, request: &Value) -> Output {
    let path = root.join("html-request.json");
    fs::write(&path, request.to_string()).unwrap();
    command(root, "ru")
        .args(["metadata", &format!("common-html-template-{action}")])
        .arg(path)
        .arg("--html")
        .arg(root.join("input.html"))
        .output()
        .unwrap()
}

const ENGLISH: &str = "language:АнглийскийПечать";
const RUSSIAN: &str = "language:Русский";

fn append_languages(
    root: &Path,
    config: &Path,
    version: &str,
) -> (std::path::PathBuf, std::path::PathBuf) {
    let source = root.join("src/Languages");
    fs::create_dir_all(&source).unwrap();
    let register = fs::read_to_string(config).unwrap().replace(
        "</ChildObjects>",
        "<Language>Русский</Language><Language>АнглийскийПечать</Language></ChildObjects>",
    );
    fs::write(config, register).unwrap();
    let put = |name, code, id| {
        let path = source.join(format!("{name}.xml"));
        fs::write(&path, format!("<MetaDataObject xmlns='{NS}' version='{version}'><Language uuid='{id}'><Properties><Name>{name}</Name><LanguageCode>{code}</LanguageCode></Properties></Language></MetaDataObject>")).unwrap();
        path
    };
    (
        put(
            "АнглийскийПечать",
            "en",
            "44444444-4444-4444-8444-444444444444",
        ),
        put("Русский", "ru", "55555555-5555-4555-8555-555555555555"),
    )
}

#[test]
fn html_creation_binds_language_descriptors_and_publishes_one_complete_plan() {
    for version in ["2.20", "2.21"] {
        html_creation_binds_language_descriptors_and_publishes_one_complete_plan_for(version);
    }
}

fn html_creation_binds_language_descriptors_and_publishes_one_complete_plan_for(version: &str) {
    let stand = TestDir::new();
    let root = stand.0.as_path();
    let (config, _, _, neighbor) = setup(root, version);
    let (english, russian) = append_languages(root, &config, version);
    let registration = fs::read_to_string(&config).unwrap();
    let en = fs::read_to_string(&english).unwrap();
    let ru = fs::read_to_string(&russian).unwrap();
    let input = root.join("input.html");
    let html = "\u{feff}<!DOCTYPE html>\r\n<p>Печать</p>".as_bytes();
    fs::write(&input, html).unwrap();
    let request = json!({"schemaVersion":1,"name":"Новый","languageObject":ENGLISH});
    let plan = success(&html_edit(root, "create-preview", &request));
    let reviewed = &plan["result"];
    assert_eq!(reviewed["objectId"], "common-template:Новый");
    assert_eq!(reviewed["languageObject"], ENGLISH);
    assert_eq!(reviewed["files"].as_array().unwrap().len(), 4);
    assert!(reviewed["inputs"].as_array().unwrap().iter().any(|path| {
        path["value"]
            .as_str()
            .unwrap()
            .ends_with("АнглийскийПечать.xml")
    }));
    assert!(!reviewed["files"].as_array().unwrap().iter().any(|file| {
        file["path"]["value"]
            .as_str()
            .unwrap()
            .ends_with("АнглийскийПечать.xml")
    }));
    let dir = root.join("src/CommonTemplates/Новый");
    let descriptor = dir.with_extension("xml");
    let page = dir.join("Ext/Template/en.html");
    let manifest = dir.join("Ext/Template.xml");

    // Change only a Language descriptor, leaving Configuration.xml byte-identical.
    for modified in [en.replace(">en<", ">de<"), format!("{en}\n")] {
        fs::write(&english, modified).unwrap();
        assert!(!html_edit(root, "create-apply", &plan).status.success());
        assert_eq!(fs::read_to_string(&config).unwrap(), registration);
        assert!(!dir.exists() && !descriptor.exists());
    }
    fs::write(&english, &en).unwrap();
    let mut switched = plan.clone();
    switched["result"]["languageObject"] = json!(RUSSIAN);
    assert!(!html_edit(root, "create-apply", &switched).status.success());
    fs::write(&input, b"other valid HTML").unwrap();
    assert!(!html_edit(root, "create-apply", &plan).status.success());
    fs::write(&input, html).unwrap();
    fs::create_dir_all(page.parent().unwrap()).unwrap();
    fs::write(&page, b"orphan").unwrap();
    assert!(!html_edit(root, "create-apply", &plan).status.success());
    assert_eq!(fs::read(&page).unwrap(), b"orphan");
    fs::remove_dir_all(&dir).unwrap();
    assert_eq!(fs::read_to_string(&config).unwrap(), registration);

    let result = success(&html_edit(root, "create-apply", &plan));
    assert_eq!(result["result"]["objectId"], reviewed["objectId"]);
    assert_eq!(
        result["result"]["snapshot"],
        reviewed["prepared"]["expectedOutputSnapshot"]
    );
    assert!(
        fs::read_to_string(&config)
            .unwrap()
            .contains("<CommonTemplate>Новый</CommonTemplate>")
    );
    let owner = fs::read_to_string(&descriptor).unwrap();
    assert!(
        owner.contains(&format!("version=\"{version}\""))
            && owner.contains("<TemplateType>HTMLDocument</TemplateType>")
    );
    assert!(
        owner.contains(
            reviewed["prepared"]["identities"]["object"]
                .as_str()
                .unwrap()
        )
    );
    assert!(
        fs::read_to_string(&manifest)
            .unwrap()
            .contains(&format!("version=\"{version}\">\n\t<Page>en</Page>"))
    );
    assert_eq!(fs::read(&page).unwrap(), html);
    assert!(!page.with_file_name("ru.html").exists());
    assert_eq!(fs::read_to_string(&english).unwrap(), en);
    assert_eq!(fs::read_to_string(&russian).unwrap(), ru);
    assert_eq!(fs::read(&neighbor).unwrap(), b"neighbor");
    assert!(!html_edit(root, "create-apply", &plan).status.success());
}

#[test]
fn html_creation_rejects_unregistered_and_ambiguous_languages() {
    for version in ["2.20", "2.21", "2.22"] {
        let stand = TestDir::new();
        let root = stand.0.as_path();
        let (config, _, _, _) = setup(root, version);
        let incoming = root.join("input.html");
        fs::write(incoming, b"<p>Sample</p>").unwrap();
        let request = json!({"schemaVersion":1,"name":"Новый","languageObject":ENGLISH});
        assert!(!html_edit(root, "create-preview", &request).status.success());
        let (english, russian) = append_languages(root, &config, version);
        let registration = fs::read_to_string(&config).unwrap();
        fs::write(
            &config,
            registration.replace("<Language>АнглийскийПечать</Language>", ""),
        )
        .unwrap();
        assert!(!html_edit(root, "create-preview", &request).status.success());
        fs::write(&config, &registration).unwrap();
        let original = fs::read_to_string(&english).unwrap();
        fs::write(&english, original.replace(">en<", ">../en<")).unwrap();
        assert!(!html_edit(root, "create-preview", &request).status.success());
        fs::write(&english, original).unwrap();
        let russian_source = fs::read_to_string(&russian).unwrap();
        fs::write(&russian, russian_source.replace(">ru<", ">EN<")).unwrap();
        assert!(!html_edit(root, "create-preview", &request).status.success());
        fs::write(&russian, russian_source).unwrap();
        assert_eq!(
            html_edit(root, "create-preview", &request).status.success(),
            version != "2.22"
        );
    }
}

#[test]
fn html_template_replaces_only_the_reviewed_language_and_preserves_exact_bytes() {
    for version in ["2.20", "2.21"] {
        html_template_replaces_only_the_reviewed_language_and_preserves_exact_bytes_for(version);
    }
}

fn html_template_replaces_only_the_reviewed_language_and_preserves_exact_bytes_for(version: &str) {
    let stand = TestDir::new();
    let root = stand.0.as_path();
    let (manifest, pages) = html_fixture(root, version);
    let manifest_bytes = fs::read(&manifest).unwrap();
    let english = pages.join("en.html");
    let russian = pages.join("ru.html");
    let retained = fs::read(&russian).unwrap();
    let original = fs::read(&english).unwrap();
    let state = success(&html_inspect(root, "en"))["result"].clone();
    assert_eq!(state["languages"], json!(["ru", "en"]));
    assert_eq!(state["language"], "en");
    assert_eq!(state["writable"], true);
    assert_eq!(
        Path::new(state["path"].as_str().unwrap()),
        Path::new("CommonTemplates/Пример/Ext/Template/en.html")
    );
    assert!(!html_inspect(root, "EN").status.success());

    // These are literal source bytes, not a document to render or transcode.
    let candidate = format!(
        "\u{feff}<!DOCTYPE html>\r\n<link href='v8help://service_book/service_style'><img src='data:image/png;base64,{}'>\n<p>__STYLE__: Обновлено</p>",
        "A".repeat(32_000)
    );
    let input = root.join("input.html");
    fs::write(&input, &candidate).unwrap();
    let mut request =
        json!({"schemaVersion":1,"objectId":OBJECT,"language":"en","snapshot":state["snapshot"]});
    let preview = success(&html_edit(root, "preview", &request))["result"].clone();
    assert_eq!(preview["language"], "en");
    assert_eq!(preview["paths"], json!([state["path"]]));
    assert_eq!(preview["after"]["bom"], true);
    assert_eq!(preview["after"]["lineEndings"]["crLf"], 1);
    assert_eq!(fs::read(&english).unwrap(), original);
    request["outputSnapshot"] = preview["outputSnapshot"].clone();

    let mut wrong = request.clone();
    wrong["language"] = json!("ru");
    wrong["snapshot"] = success(&html_inspect(root, "ru"))["result"]["snapshot"].clone();
    assert!(!html_edit(root, "apply", &wrong).status.success());
    assert_eq!(fs::read(&russian).unwrap(), retained);

    let mut edited_manifest = manifest_bytes.clone();
    edited_manifest.push(b'\n');
    fs::write(&manifest, &edited_manifest).unwrap();
    assert!(!html_edit(root, "apply", &request).status.success());
    assert_eq!(fs::read(&manifest).unwrap(), edited_manifest);
    fs::write(&manifest, &manifest_bytes).unwrap();

    let other = if version == "2.21" { "2.20" } else { "2.21" };
    fs::write(
        &manifest,
        String::from_utf8_lossy(&manifest_bytes).replace(
            &format!("version='{version}'"),
            &format!("version='{other}'"),
        ),
    )
    .unwrap();
    assert!(!html_inspect(root, "en").status.success());
    assert!(!html_edit(root, "apply", &request).status.success());
    assert_eq!(fs::read(&english).unwrap(), original);
    fs::write(&manifest, &manifest_bytes).unwrap();

    let extra = pages.join("de.html");
    fs::write(&extra, "unlisted").unwrap();
    assert!(!html_edit(root, "apply", &request).status.success());
    assert_eq!(fs::read(&extra).unwrap(), b"unlisted");
    fs::remove_file(&extra).unwrap();

    fs::write(&input, b"changed").unwrap();
    assert!(!html_edit(root, "apply", &request).status.success());
    fs::write(&input, &candidate).unwrap();
    let saved = success(&html_edit(root, "apply", &request))["result"].clone();
    assert_eq!(saved["resultSnapshot"], preview["resultSnapshot"]);
    assert_eq!(
        success(&html_inspect(root, "en"))["result"]["snapshot"],
        saved["resultSnapshot"]
    );
    assert_eq!(fs::read(&english).unwrap(), candidate.as_bytes());
    assert_eq!(fs::read(&russian).unwrap(), retained);
    assert_eq!(fs::read(&manifest).unwrap(), manifest_bytes);
    assert!(!html_edit(root, "apply", &request).status.success());

    let mut restore = json!({"schemaVersion":1,"objectId":OBJECT,"language":"en","snapshot":saved["resultSnapshot"]});
    fs::write(&input, &original).unwrap();
    let old = success(&html_edit(root, "preview", &restore))["result"].clone();
    restore["outputSnapshot"] = old["outputSnapshot"].clone();
    success(&html_edit(root, "apply", &restore));
    assert_eq!(fs::read(&english).unwrap(), original);
}

#[test]
fn html_template_rejects_ambiguous_or_unverified_layouts() {
    let stand = TestDir::new();
    let root = stand.0.as_path();
    let (manifest, pages) = html_fixture(root, "2.20");
    for invalid in [
        "",
        "<Page>en</Page><Page>en</Page>",
        "<Page>en</Page><Page>EN</Page>",
        "<Page>en</Page><Page>../ru</Page>",
        "<Page>en</Page><Page>con</Page>",
        "<Page>en</Page><Page>ru.html</Page>",
        "<Page xmlns='urn:unknown'>en</Page><Page>ru</Page>",
        "<Page>en<i/></Page><Page>ru</Page>",
        "<Page>en</Page><Page>de</Page>",
    ] {
        fs::write(&manifest, html_manifest(invalid)).unwrap();
        assert!(!html_inspect(root, "en").status.success(), "{invalid}");
    }
    fs::write(
        &manifest,
        html_manifest("<Page>en</Page><Page>ru</Page>").replace(HTML_NS, "urn:unknown"),
    )
    .unwrap();
    assert!(!html_inspect(root, "en").status.success());
    fs::write(&manifest, html_manifest("<Page>en</Page><Page>ru</Page>")).unwrap();
    fs::remove_file(pages.join("ru.html")).unwrap();
    assert!(!html_inspect(root, "en").status.success());

    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(pages.join("en.html"), pages.join("ru.html")).unwrap();
        assert!(!html_inspect(root, "en").status.success());
    }
    let unsupported = TestDir::new();
    html_fixture(&unsupported.0, "2.22");
    assert!(!html_inspect(&unsupported.0, "en").status.success());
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

#[test]
fn document_template_replacement_pins_owner_registration_and_only_writes_the_payload() {
    check_document_template_replacement(
        "text",
        "TextDocument",
        "txt",
        "--text",
        "HTMLDocument",
        BEFORE,
        AFTER,
    );
    check_document_template_replacement(
        "binary",
        "BinaryData",
        "bin",
        "--file",
        "AddIn",
        b"\0\xffold",
        b"\xff\0new",
    );
}

fn check_document_template_replacement(
    resource: &str,
    kind: &str,
    suffix: &str,
    flag: &str,
    forbidden: &str,
    before: &[u8],
    after: &[u8],
) {
    for version in document_test_versions(resource) {
        let inspect = format!("document-{resource}-template");
        let [preview, apply] = ["preview", "apply"].map(|op| format!("{inspect}-{op}"));
        let common_apply = format!("common-{resource}-template-apply");
        let stand = TestDir::new();
        let root = stand.0.as_path();
        let (config, _, _, neighbor) = setup(root, version);
        let source = root.join("src");
        let xml = fs::read_to_string(&config).unwrap().replace(
            "</ChildObjects>",
            "<Document>Owner</Document></ChildObjects>",
        );
        fs::write(&config, &xml).unwrap();
        let owner = source.join("Documents/Owner.xml");
        let owner_xml = format!(
            "<MetaDataObject xmlns='{NS}' version='{version}'><Document uuid='44444444-4444-4444-8444-444444444444'><Properties><Name>Owner</Name></Properties><ChildObjects><Template>Probe</Template></ChildObjects></Document></MetaDataObject>"
        );
        let desc = source.join("Documents/Owner/Templates/Probe.xml");
        let desc_xml = format!(
            "<MetaDataObject xmlns='{NS}' version='{version}'><Template uuid='55555555-5555-4555-8555-555555555555'><Properties><Name>Probe</Name><TemplateType>{kind}</TemplateType></Properties></Template></MetaDataObject>"
        );
        let relative = format!("Documents/Owner/Templates/Probe/Ext/Template.{suffix}");
        let body = source.join(&relative);
        fs::create_dir_all(body.parent().unwrap()).unwrap();
        fs::write(&owner, &owner_xml).unwrap();
        fs::write(&desc, &desc_xml).unwrap();
        fs::write(&body, before).unwrap();
        let object = "document:Owner/template:Probe";
        let info = || {
            command(root, "ru")
                .args(["metadata", &inspect, "--object", object])
                .output()
                .unwrap()
        };
        let input = root.join("new.txt");
        let request = root.join("request.json");
        let run = |op: &str, data: &Value| {
            fs::write(&request, data.to_string()).unwrap();
            command(root, "ru")
                .args(["metadata", op])
                .arg(&request)
                .arg(flag)
                .arg(&input)
                .output()
                .unwrap()
        };
        let initial = success(&info());
        assert_eq!(initial["result"]["path"], relative);
        fs::write(&input, after).unwrap();
        let mut data =
            json!({"schemaVersion":1,"objectId":object,"snapshot":initial["result"]["snapshot"]});
        let reviewed = success(&run(&preview, &data));
        assert_eq!(reviewed["result"]["paths"], json!([relative]));
        assert_eq!(fs::read(&body).unwrap(), before);
        data["outputSnapshot"] = reviewed["result"]["outputSnapshot"].clone();
        for invalid_owner in [
            owner_xml.replace(version, if version == "2.20" { "2.21" } else { "2.20" }),
            owner_xml.replace("<Template>Probe</Template>", ""),
            format!("{owner_xml}\n"),
        ] {
            fs::write(&owner, invalid_owner).unwrap();
            assert!(!run(&apply, &data).status.success());
            assert_eq!(fs::read(&body).unwrap(), before);
        }
        fs::write(&owner, &owner_xml).unwrap();
        for invalid_desc in [
            desc_xml.replace(version, "2.23"),
            desc_xml.replace(kind, forbidden),
        ] {
            fs::write(&desc, invalid_desc).unwrap();
            assert!(!info().status.success());
            assert!(!run(&apply, &data).status.success());
            assert_eq!(fs::read(&body).unwrap(), before);
        }
        fs::write(&desc, &desc_xml).unwrap();
        assert!(!run(&common_apply, &data).status.success());
        let saved = success(&run(&apply, &data));
        assert_eq!(fs::read(&body).unwrap(), after);
        assert_eq!(fs::read_to_string(&owner).unwrap(), owner_xml);
        assert_eq!(fs::read_to_string(&desc).unwrap(), desc_xml);
        assert_eq!(fs::read_to_string(&config).unwrap(), xml);
        assert_eq!(fs::read(&neighbor).unwrap(), b"neighbor");
        fs::write(&input, before).unwrap();
        data["snapshot"] = saved["result"]["resultSnapshot"].clone();
        data.as_object_mut().unwrap().remove("outputSnapshot");
        let restore = success(&run(&preview, &data));
        data["outputSnapshot"] = restore["result"]["outputSnapshot"].clone();
        success(&run(&apply, &data));
        assert_eq!(fs::read(&body).unwrap(), before);

        check_document_template_creation(
            &run,
            &source,
            &inspect,
            (kind, version),
            suffix,
            &owner_xml,
            before,
        );
    }
}

fn check_document_template_creation(
    run: &impl Fn(&str, &Value) -> Output,
    source: &Path,
    inspect: &str,
    (kind, version): (&str, &str),
    suffix: &str,
    owner_xml: &str,
    payload: &[u8],
) {
    let owner = source.join("Documents/Owner.xml");
    let create_preview = format!("{inspect}-create-preview");
    let create_apply = format!("{inspect}-create-apply");
    let creation = json!({"schemaVersion":1,"document":"document:Owner","name":"Created"});
    let planned = success(&run(&create_preview, &creation));
    let created_descriptor = source.join("Documents/Owner/Templates/Created.xml");
    let created_payload = source.join(format!(
        "Documents/Owner/Templates/Created/Ext/Template.{suffix}"
    ));
    assert!(!created_descriptor.exists());
    fs::write(&owner, format!("{owner_xml}\n")).unwrap();
    assert!(!run(&create_apply, &planned).status.success());
    assert!(!created_descriptor.exists());
    assert!(!created_payload.exists());
    fs::write(&owner, owner_xml).unwrap();
    success(&run(&create_apply, &planned));
    let created_xml = fs::read_to_string(&created_descriptor).unwrap();
    assert!(created_xml.contains(&format!("version=\"{version}\"")));
    assert!(created_xml.contains(&format!("<TemplateType>{kind}</TemplateType>")));
    assert_eq!(fs::read(&created_payload).unwrap(), payload);
    assert!(!run(&create_preview, &creation).status.success());
}

fn document_test_versions(resource: &str) -> impl Iterator<Item = &'static str> {
    ["2.20", "2.21", "2.22"]
        .into_iter()
        .take(if resource == "binary" { 3 } else { 2 })
}
