use super::{TestDir, command, fs, success};
use serde_json::{Value, json};

const ID: &str = "ws-reference:Example";
const WSDL: &str = "http://schemas.xmlsoap.org/wsdl/";

fn contract(operations: &[&str]) -> String {
    use std::fmt::Write as _;
    let mut rendered = String::new();
    for op in operations {
        write!(rendered, "<w:operation name='{op}'/>").unwrap();
    }
    format!(
        "<w:definitions xmlns:w='{WSDL}' xmlns:s='http://schemas.xmlsoap.org/wsdl/soap/' xmlns:tns='urn:test' targetNamespace='urn:test'><w:portType name='T'>{rendered}</w:portType><w:binding name='B' type='tns:T'>{rendered}</w:binding><w:service name='S'><w:port name='P' binding='tns:B'><s:address location='https://invalid.example/ws'/></w:port></w:service></w:definitions>"
    )
}

#[test]
fn ws_reference_cli_roundtrip_validates_preview_and_preserves_descriptor() {
    for version in ["2.20", "2.22"] {
        let (stand, source) = ws_stand(version);
        let root = source.join("Configuration.xml");
        let descriptor = source.join("WSReferences/Example.xml");
        let body = source.join("WSReferences/Example/Ext/WSDefinition.xml");
        create_reference(&stand.0, &descriptor, &body);
        let root_before = fs::read(&root).unwrap();
        let desc_before = fs::read_to_string(&descriptor).unwrap();
        let empty = fs::read_to_string(&body).unwrap();
        assert!(desc_before.contains(&format!("version=\"{version}\"")));
        assert!(desc_before.contains("<LocationURL/>"));
        assert!(desc_before.contains("WSReferenceManager.Example"));
        assert!(empty.starts_with('\u{feff}') && empty.contains(WSDL) && !empty.contains(version));
        let state = || {
            success(
                &command(&stand.0, "ru")
                    .args(["metadata", "ws-reference", "--object", ID])
                    .output()
                    .unwrap(),
            )["result"]
                .clone()
        };
        let start = state();
        assert_eq!(start["contract"]["ports"], json!([]));
        assert_eq!(start["writable"], true);
        let request_path = stand.0.join("request.json");
        let wsdl = stand.0.join("contract.wsdl");
        let mut request = json!({"schemaVersion":1,"objectId":ID,"snapshot":start["snapshot"]});
        let run = |op: &str, request: &Value| {
            fs::write(&request_path, request.to_string()).unwrap();
            command(&stand.0, "en")
                .args(["metadata", op])
                .arg(&request_path)
                .arg("--wsdl")
                .arg(&wsdl)
                .output()
                .unwrap()
        };
        let v1 = contract(&["Echo"]);
        let v2 = contract(&["Check", "Echo"]);
        verify_rejected_contracts(&wsdl, &v1, &body, &empty, || {
            run("ws-reference-preview", &request)
        });
        fs::write(&wsdl, &v1).unwrap();
        let preview = success(&run("ws-reference-preview", &request));
        assert_eq!(
            preview["result"]["after"]["ports"][0]["operations"],
            json!(["Echo"])
        );
        assert_eq!(fs::read_to_string(&body).unwrap(), empty);
        request["outputSnapshot"] = preview["result"]["outputSnapshot"].clone();
        fs::write(&wsdl, &v2).unwrap();
        assert!(!run("ws-reference-apply", &request).status.success());
        fs::write(&wsdl, &v1).unwrap();
        let companion = body.with_file_name("1.xsd");
        fs::write(&companion, "neighbor").unwrap();
        assert!(!run("ws-reference-apply", &request).status.success());
        assert_eq!(fs::read_to_string(&companion).unwrap(), "neighbor");
        fs::remove_file(companion).unwrap();
        // A newly observed snapshot does not authorize an earlier review.
        fs::write(&body, format!("{empty}\n")).unwrap();
        let mut stale_review = request.clone();
        stale_review["snapshot"] = state()["snapshot"].clone();
        assert_ne!(stale_review["snapshot"], request["snapshot"]);
        assert!(!run("ws-reference-apply", &stale_review).status.success());
        assert_eq!(fs::read_to_string(&body).unwrap(), format!("{empty}\n"));
        fs::write(&body, &empty).unwrap();
        success(&run("ws-reference-apply", &request));
        assert_eq!(fs::read_to_string(&body).unwrap(), v1);
        assert!(!run("ws-reference-apply", &request).status.success());
        request["snapshot"] = state()["snapshot"].clone();
        fs::write(&wsdl, &v2).unwrap();
        let preview = success(&run("ws-reference-preview", &request));
        assert_eq!(
            preview["result"]["before"]["ports"][0]["operations"],
            json!(["Echo"])
        );
        assert_eq!(
            preview["result"]["after"]["ports"][0]["operations"],
            json!(["Check", "Echo"])
        );
        assert_eq!(
            preview["result"]["addedOperations"][0]["operation"],
            "Check"
        );
        assert_eq!(preview["result"]["removedOperations"], json!([]));
        request["outputSnapshot"] = preview["result"]["outputSnapshot"].clone();
        success(&run("ws-reference-apply", &request));
        assert_eq!(fs::read_to_string(&body).unwrap(), v2);
        assert_eq!(fs::read_to_string(&descriptor).unwrap(), desc_before);
        assert_eq!(fs::read(&root).unwrap(), root_before);
        if version == "2.20" {
            verify_native_contract(&stand.0, &wsdl, &request_path, &body, &descriptor, &root);
        }
    }
}

fn ws_stand(version: &str) -> (TestDir, std::path::PathBuf) {
    let stand = TestDir::new();
    let source = stand.0.join("src");
    fs::create_dir_all(&source).unwrap();
    fs::write(
        stand.0.join("eska.toml"),
        "[project]\ntype='configuration'\n",
    )
    .unwrap();
    let root = source.join("Configuration.xml");
    fs::write(&root, format!("<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses' version='{version}'><Configuration uuid='11111111-1111-4111-8111-111111111111'><Properties><Name>Demo</Name></Properties><ChildObjects/></Configuration></MetaDataObject>")).unwrap();
    (stand, source)
}

fn verify_native_contract(
    project: &std::path::Path,
    wsdl: &std::path::Path,
    request: &std::path::Path,
    body: &std::path::Path,
    descriptor: &std::path::Path,
    configuration: &std::path::Path,
) {
    // Actual 8.3.27.2342 re-export, with line endings normalized in the fixture.
    const NATIVE: &str =
        include_str!("../../../../tests/fixtures/ws-reference/native-8327-document-literal.wsdl");
    let state = || {
        success(
            &command(project, "ru")
                .args(["metadata", "ws-reference", "--object", ID])
                .output()
                .unwrap(),
        )["result"]
            .clone()
    };
    let run = |operation: &str| {
        success(
            &command(project, "ru")
                .args(["metadata", operation])
                .arg(request)
                .arg("--wsdl")
                .arg(wsdl)
                .output()
                .unwrap(),
        )["result"]
            .clone()
    };
    let before = [body, descriptor, configuration].map(|p| fs::read(p).unwrap());
    fs::write(wsdl, NATIVE).unwrap();
    let mut plan = json!({"schemaVersion":1,"objectId":ID,"snapshot":state()["snapshot"]});
    fs::write(request, plan.to_string()).unwrap();
    let preview = run("ws-reference-preview");
    assert_eq!(preview["after"]["namespace"], "urn:eska:offline");
    assert_eq!(
        preview["after"]["ports"],
        json!([{"service":"ProbeService","port":"ProbePort","operations":["Echo","Probe"]}])
    );
    assert_eq!(
        [body, descriptor, configuration].map(|p| fs::read(p).unwrap()),
        before
    );
    plan["outputSnapshot"] = preview["outputSnapshot"].clone();
    fs::write(request, plan.to_string()).unwrap();
    run("ws-reference-apply");
    assert_eq!(fs::read(body).unwrap(), NATIVE.as_bytes());
    assert_eq!(fs::read(descriptor).unwrap(), before[1]);
    assert_eq!(fs::read(configuration).unwrap(), before[2]);
    assert_eq!(state()["contract"], preview["after"]);
}

fn verify_rejected_contracts(
    wsdl: &std::path::Path,
    valid: &str,
    body: &std::path::Path,
    unchanged: &str,
    preview: impl Fn() -> std::process::Output,
) {
    for invalid in [
        "<broken>".to_owned(),
        valid.replace(
            "<w:binding",
            "<w:import namespace='urn:remote' location='external.wsdl'/><w:binding",
        ),
        valid.replace("binding='tns:B'", "binding='w:B'"),
        format!("<!DOCTYPE a>{valid}"),
    ] {
        fs::write(wsdl, invalid).unwrap();
        assert!(!preview().status.success());
        assert_eq!(fs::read_to_string(body).unwrap(), unchanged);
    }
}

fn create_reference(root: &std::path::Path, descriptor: &std::path::Path, body: &std::path::Path) {
    let create = || {
        let mut cmd = command(root, "ru");
        cmd.args([
            "metadata",
            "create",
            "--kind",
            "ws-reference",
            "--name",
            "Example",
            "--format",
            "json",
            "--no-input",
        ]);
        cmd
    };
    let dry = success(&create().arg("--dry-run").output().unwrap());
    assert_eq!(dry["result"]["files"].as_array().unwrap().len(), 3);
    assert!(!descriptor.exists() && !body.exists());
    success(&create().output().unwrap());
}
