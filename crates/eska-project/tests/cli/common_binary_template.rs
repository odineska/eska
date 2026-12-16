use super::{TestDir, command, fs, success};
use serde_json::{Value, json};
use std::{path::Path, process::Output};

const OBJECT: &str = "common-template:Макет";
const ORIGINAL: &[u8] = b"\0\xff\xf0opaque\r\n";
const REPLACEMENT: &[u8] = b"PK\x03\x04\xff\0not-unpacked";

struct Stand {
    dir: TestDir,
    root_xml: std::path::PathBuf,
    descriptor: std::path::PathBuf,
    payload: std::path::PathBuf,
    candidate: std::path::PathBuf,
}

impl Stand {
    fn new() -> Self {
        let dir = TestDir::new();
        let root_xml = dir.0.join("src/Configuration.xml");
        let descriptor = dir.0.join("src/CommonTemplates/Макет.xml");
        let payload = dir.0.join("src/CommonTemplates/Макет/Ext/Template.bin");
        let candidate = dir.0.join("next.dat");
        fs::create_dir_all(payload.parent().unwrap()).unwrap();
        fs::write(dir.0.join("eska.toml"), "[project]\ntype='configuration'\n").unwrap();
        fs::write(&root_xml, r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="2.20"><Configuration uuid="11111111-1111-4111-8111-111111111111"><Properties><Name>Demo</Name></Properties><ChildObjects><CommonTemplate>Макет</CommonTemplate></ChildObjects></Configuration></MetaDataObject>"#).unwrap();
        fs::write(&descriptor, r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="2.20"><CommonTemplate uuid="22222222-2222-4222-8222-222222222222"><Properties><Name>Макет</Name><TemplateType>BinaryData</TemplateType></Properties></CommonTemplate></MetaDataObject>"#).unwrap();
        fs::write(&payload, ORIGINAL).unwrap();
        fs::write(&candidate, REPLACEMENT).unwrap();
        Self {
            dir,
            root_xml,
            descriptor,
            payload,
            candidate,
        }
    }

    fn inspect(&self, locale: &str) -> Output {
        command(&self.dir.0, locale)
            .args(["metadata", "common-binary-template", "--object", OBJECT])
            .output()
            .unwrap()
    }

    fn call(&self, operation: &str, request: &Value) -> Output {
        let input = self.dir.0.join("request.json");
        fs::write(&input, serde_json::to_vec(request).unwrap()).unwrap();
        command(&self.dir.0, "en")
            .args(["metadata", operation])
            .arg(&input)
            .arg("--file")
            .arg(&self.candidate)
            .output()
            .unwrap()
    }

    fn request(&self) -> Value {
        let state = success(&self.inspect("en"))["result"].clone();
        json!({"schemaVersion":1,"objectId":OBJECT,"snapshot":state["snapshot"]})
    }
}

#[test]
fn binary_preview_and_apply_bind_source_and_exact_candidate_without_decoding() {
    let stand = Stand::new();
    let state = success(&stand.inspect("en"))["result"].clone();
    assert_eq!(state, success(&stand.inspect("ru"))["result"]);
    assert_eq!(state["payload"]["byteLength"], ORIGINAL.len());
    assert_eq!(state["payload"]["sha256"].as_str().unwrap().len(), 64);
    assert_eq!(
        Path::new(state["path"].as_str().unwrap()),
        Path::new("CommonTemplates/Макет/Ext/Template.bin")
    );
    let mut request = stand.request();
    let preview =
        success(&stand.call("common-binary-template-preview", &request))["result"].clone();
    assert_eq!(preview["before"], state["payload"]);
    assert_eq!(preview["after"]["byteLength"], REPLACEMENT.len());
    assert_eq!(preview["paths"], json!([state["path"]]));
    assert_eq!(fs::read(&stand.payload).unwrap(), ORIGINAL);
    assert!(
        !stand
            .call("common-binary-template-apply", &request)
            .status
            .success()
    );
    request["outputSnapshot"] = preview["outputSnapshot"].clone();
    fs::write(&stand.candidate, b"changed").unwrap();
    assert!(
        !stand
            .call("common-binary-template-apply", &request)
            .status
            .success()
    );
    fs::write(&stand.candidate, REPLACEMENT).unwrap();

    let descriptor = fs::read(&stand.descriptor).unwrap();
    let root_xml = fs::read(&stand.root_xml).unwrap();
    fs::write(&stand.descriptor, [descriptor.as_slice(), b"\n"].concat()).unwrap();
    assert!(
        !stand
            .call("common-binary-template-apply", &request)
            .status
            .success()
    );
    let mut refreshed = stand.request();
    refreshed["outputSnapshot"] = request["outputSnapshot"].clone();
    assert!(
        !stand
            .call("common-binary-template-apply", &refreshed)
            .status
            .success()
    );
    fs::write(&stand.descriptor, &descriptor).unwrap();

    assert_eq!(fs::read(&stand.payload).unwrap(), ORIGINAL);
    success(&stand.call("common-binary-template-apply", &request));
    assert_eq!(fs::read(&stand.payload).unwrap(), REPLACEMENT);
    assert_eq!(fs::read(&stand.descriptor).unwrap(), descriptor);
    assert_eq!(fs::read(&stand.root_xml).unwrap(), root_xml);
    assert_eq!(stand.request()["snapshot"], preview["resultSnapshot"]);
    assert!(
        !stand
            .call("common-binary-template-apply", &request)
            .status
            .success()
    );
    let unchanged = success(&stand.call("common-binary-template-preview", &stand.request()));
    assert_eq!(unchanged["result"]["changed"], false);
    assert_eq!(unchanged["result"]["paths"], json!([]));
}

#[test]
fn binary_replacement_refuses_addin_wrong_version_extra_files_and_invalid_size() {
    let stand = Stand::new();
    let request = stand.request();
    let descriptor = fs::read_to_string(&stand.descriptor).unwrap();
    let root_xml = fs::read_to_string(&stand.root_xml).unwrap();
    fs::write(&stand.descriptor, descriptor.replace("BinaryData", "AddIn")).unwrap();
    assert!(!stand.inspect("en").status.success());
    fs::write(&stand.root_xml, root_xml.replace("2.20", "2.22")).unwrap();
    fs::write(&stand.descriptor, descriptor.replace("2.20", "2.21")).unwrap();
    assert!(!stand.inspect("en").status.success());
    fs::write(&stand.root_xml, root_xml.replace("2.20", "2.23")).unwrap();
    fs::write(&stand.descriptor, descriptor.replace("2.20", "2.23")).unwrap();
    assert!(!stand.inspect("en").status.success());
    fs::write(&stand.root_xml, root_xml).unwrap();
    fs::write(&stand.descriptor, descriptor).unwrap();
    let extra = stand.payload.with_file_name("unexpected.dat");
    fs::write(&extra, b"separate resource").unwrap();
    assert!(!stand.inspect("en").status.success());
    fs::remove_file(extra).unwrap();
    for size in [0, 4 * 1024 * 1024 + 1] {
        let file = fs::File::create(&stand.candidate).unwrap();
        file.set_len(size).unwrap();
        assert!(
            !stand
                .call("common-binary-template-preview", &request)
                .status
                .success()
        );
    }
    assert_eq!(fs::read(&stand.payload).unwrap(), ORIGINAL);
}

#[test]
fn binary_creation_is_reviewed_and_atomic_and_produces_an_inspectable_template() {
    for version in ["2.20", "2.21", "2.22"] {
        check_binary_creation(version);
    }
}

fn check_binary_creation(version: &str) {
    let stand = Stand::new();
    for path in [&stand.root_xml, &stand.descriptor] {
        let original = fs::read_to_string(path).unwrap();
        fs::write(
            path,
            original.replace("version=\"2.20\"", &format!("version=\"{version}\"")),
        )
        .unwrap();
    }
    let before = fs::read(&stand.root_xml).unwrap();
    let descriptor = fs::read(&stand.descriptor).unwrap();
    let preview = || {
        stand.call(
            "common-binary-template-create-preview",
            &json!({"schemaVersion":1,"name":"Новый"}),
        )
    };
    let apply = |plan| stand.call("common-binary-template-create-apply", plan);
    let owner = stand.descriptor.with_file_name("Новый");
    let payload = owner.join("Ext/Template.bin");
    let prospective_descriptor = owner.with_extension("xml");
    let plan = success(&preview());
    let changes = plan["result"]["files"].as_array().unwrap();
    assert_eq!(changes.len(), 3);
    let body = changes
        .iter()
        .find(|f| f["path"]["value"] == "CommonTemplates/Новый/Ext/Template.bin")
        .unwrap();
    assert_eq!(body["after"]["bytes"], REPLACEMENT.len());
    assert_eq!(body["after"]["snapshot"].as_str().unwrap().len(), 64);
    assert!(!owner.exists());
    assert!(!prospective_descriptor.exists());
    assert_eq!(fs::read(&stand.root_xml).unwrap(), before);

    fs::write(&stand.candidate, [b'X'; REPLACEMENT.len()]).unwrap();
    assert!(!apply(&plan).status.success());
    fs::write(&stand.candidate, REPLACEMENT).unwrap();
    fs::write(&stand.root_xml, [before.as_slice(), b"\n"].concat()).unwrap();
    assert!(!apply(&plan).status.success());
    fs::write(&stand.root_xml, &before).unwrap();

    fs::create_dir(&owner).unwrap();
    let unrelated = owner.join("do-not-overwrite.bin");
    fs::write(&unrelated, ORIGINAL).unwrap();
    assert!(!apply(&plan).status.success());
    assert_eq!(fs::read(&unrelated).unwrap(), ORIGINAL);
    fs::remove_file(unrelated).unwrap();
    fs::remove_dir(&owner).unwrap();
    assert!(!prospective_descriptor.exists());
    assert_eq!(fs::read(&stand.root_xml).unwrap(), before);

    success(&apply(&plan));
    let created = fs::read_to_string(&prospective_descriptor).unwrap();
    assert!(created.contains("<TemplateType>BinaryData</TemplateType>"));
    assert!(created.contains(&format!("version=\"{version}\"")));
    assert!(
        fs::read_to_string(&stand.root_xml)
            .unwrap()
            .contains("<CommonTemplate>Новый</CommonTemplate>")
    );
    assert_eq!(fs::read(&payload).unwrap(), REPLACEMENT);
    assert_eq!(fs::read(&stand.descriptor).unwrap(), descriptor);
    assert_eq!(fs::read(&stand.payload).unwrap(), ORIGINAL);
    let output = command(&stand.dir.0, "en")
        .args([
            "metadata",
            "common-binary-template",
            "--object",
            "common-template:Новый",
        ])
        .output()
        .unwrap();
    assert_eq!(
        success(&output)["result"]["payload"]["sha256"],
        body["after"]["snapshot"]
    );
    assert!(!apply(&plan).status.success());

    fs::write(&stand.candidate, ORIGINAL).unwrap();
    let mut replace = json!({"schemaVersion":1,"objectId":"common-template:Новый","snapshot":success(&output)["result"]["snapshot"]});
    let preview = success(&stand.call("common-binary-template-preview", &replace));
    assert_eq!(
        preview["result"]["paths"],
        json!(["CommonTemplates/Новый/Ext/Template.bin"])
    );
    replace["outputSnapshot"] = preview["result"]["outputSnapshot"].clone();
    success(&stand.call("common-binary-template-apply", &replace));
    assert_eq!(fs::read(payload).unwrap(), ORIGINAL);
    assert_eq!(fs::read_to_string(prospective_descriptor).unwrap(), created);
}

#[test]
fn binary_creation_rejects_unconfirmed_profiles_and_empty_payload() {
    let stand = Stand::new();
    let before = fs::read_to_string(&stand.root_xml).unwrap();
    let request = json!({"schemaVersion":1,"name":"Новый"});
    for version in ["2.19", "2.23"] {
        fs::write(&stand.root_xml, before.replace("2.20", version)).unwrap();
        assert!(
            !stand
                .call("common-binary-template-create-preview", &request)
                .status
                .success()
        );
    }
    fs::write(&stand.root_xml, &before).unwrap();
    fs::write(&stand.candidate, []).unwrap();
    assert!(
        !stand
            .call("common-binary-template-create-preview", &request)
            .status
            .success()
    );
    assert_eq!(fs::read_to_string(&stand.root_xml).unwrap(), before);
}
