use super::{TestDir, command, fs, success};
use serde_json::json;

#[test]
fn xdto_edit_resolves_reviewed_payload_and_does_not_touch_descriptor() {
    verify_xdto_payload_edit("2.20");
    verify_xdto_payload_edit("2.22");
}

fn verify_xdto_payload_edit(version: &str) {
    let stand = TestDir::new();
    let source = stand.0.join("src");
    let payload = source.join("XDTOPackages/Requests/Ext/Package.bin");
    fs::create_dir_all(payload.parent().unwrap()).unwrap();
    fs::write(
        stand.0.join("eska.toml"),
        "[project]\ntype='configuration'\n",
    )
    .unwrap();
    let root = source.join("Configuration.xml");
    fs::write(&root, format!(r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="{version}"><Configuration uuid="11111111-1111-4111-8111-111111111111"><Properties><Name>Demo</Name></Properties><ChildObjects><XDTOPackage>Requests</XDTOPackage></ChildObjects></Configuration></MetaDataObject>"#)).unwrap();
    let descriptor = source.join("XDTOPackages/Requests.xml");
    fs::write(&descriptor, format!(r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="{version}"><XDTOPackage uuid="22222222-2222-4222-8222-222222222222"><Properties><Name>Requests</Name><Namespace>urn:requests</Namespace></Properties></XDTOPackage></MetaDataObject>"#)).unwrap();
    let before_root = fs::read(&root).unwrap();
    let before_descriptor = fs::read(&descriptor).unwrap();
    let before = "\u{feff}<package xmlns=\"http://v8.1c.ru/8.1/xdto\" targetNamespace=\"urn:requests\">\r\n</package>\r\n";
    fs::write(&payload, before).unwrap();
    let id = "xdto-package:Requests";
    let state = success(
        &command(&stand.0, "ru")
            .args(["metadata", "xdto-types", "--object", id])
            .output()
            .unwrap(),
    );
    assert_eq!(state["result"]["writable"], true);
    let mut request = json!({"schemaVersion":1,"objectId":id,"snapshot":state["result"]["snapshot"],
        "operation":{"op":"add-value","name":"Код","base":"string"}});
    let path = stand.0.join("request.json");
    fs::write(&path, request.to_string()).unwrap();
    let preview = success(
        &command(&stand.0, "en")
            .args(["metadata", "xdto-type-preview"])
            .arg(&path)
            .output()
            .unwrap(),
    );
    assert_eq!(fs::read_to_string(&payload).unwrap(), before);
    request["outputSnapshot"] = preview["result"]["outputSnapshot"].clone();
    assert!(request["outputSnapshot"].is_string());
    fs::write(&path, request.to_string()).unwrap();
    let apply = || {
        command(&stand.0, "ru")
            .args(["metadata", "xdto-type-apply"])
            .arg(&path)
            .output()
            .unwrap()
    };
    fs::write(&root, [before_root.as_slice(), b"\n"].concat()).unwrap();
    let live = success(
        &command(&stand.0, "ru")
            .args(["metadata", "xdto-types", "--object", id])
            .output()
            .unwrap(),
    );
    let mut stale_review = request.clone();
    stale_review["snapshot"] = live["result"]["snapshot"].clone();
    assert_ne!(stale_review["snapshot"], request["snapshot"]);
    fs::write(&path, stale_review.to_string()).unwrap();
    assert!(!apply().status.success());
    assert_eq!(fs::read_to_string(&payload).unwrap(), before);
    fs::write(&path, request.to_string()).unwrap();
    fs::write(&root, &before_root).unwrap();
    success(&apply());
    let after = fs::read_to_string(&payload).unwrap();
    assert!(after.contains("name=\"Код\" base=\"xs:string\""));
    assert!(after.starts_with('\u{feff}') && after.ends_with("</package>\r\n"));
    assert_eq!(fs::read(&descriptor).unwrap(), before_descriptor);
    assert_eq!(fs::read(&root).unwrap(), before_root);
    assert!(!apply().status.success());
    assert_eq!(fs::read_to_string(&payload).unwrap(), after);
}
