//! Bare procedure names must resolve to the operation's own service module.
use super::input_by_string::{fixture, write};
use super::{Client, TestDir, assert_raw, context, inspect, json, property, read_sheet};
use std::fs;
const DECL: &str = "<WebService>First</WebService><WebService>Second</WebService><CommonModule>Handle</CommonModule>";
const ID: &str = "web-service:First/operation:Run";
const PROC: &str = "<ProcedureName>Handle</ProcedureName>";
fn operation(props: &str) -> String {
    format!(
        "<Operation uuid='22222222-2222-4222-8222-222222222222'><Properties><Name>Run</Name>{props}</Properties></Operation>"
    )
}
fn sample(props: &str) -> TestDir {
    let dir = fixture("", "", DECL);
    for (name, fields) in [("First", props), ("Second", PROC)] {
        write(
            &dir,
            &format!("src/WebServices/{name}.xml"),
            "WebService",
            name,
            "",
            &operation(fields),
        );
        let path = dir.0.join(format!("src/WebServices/{name}/Ext/Module.bsl"));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        // The file must exist; the saved name is NOT evidence of a routine declaration.
        fs::write(path, format!("// {name}, no declared procedure")).unwrap();
    }
    write(
        &dir,
        "src/CommonModules/Handle.xml",
        "CommonModule",
        "Handle",
        "",
        "",
    );
    dir
}
#[test]
fn web_service_operation_owns_exact_module_for_same_named_routines() {
    let dir = sample(PROC);
    let before = super::super::bytes(&dir.0);
    for lang in ["ru-RU", "en-US"] {
        let mut client = Client::new(lang);
        client.ok("initialize", json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"operation-module","version":"1"},"locale":lang,"allowPropertyEdits":true}));
        let open = client.open(&dir.0);
        for name in ["First", "Second"] {
            let owner = format!("web-service:{name}");
            let oid = format!("{owner}/operation:Run");
            let path = format!("WebServices/{name}/Ext/Module.bsl");
            let c = inspect(&dir, &oid, lang, false);
            assert_eq!(inspect(&dir, &oid, lang, true), c);
            let req = || context(&open, json!({"objectId":oid}));
            let r = client.ok("metadata/properties", req());
            let p = property(&r, "ProcedureName");
            assert_eq!(p, property(&c, "ProcedureName"));
            let v = &p["presentation"];
            assert_eq!(v["kind"], "module-reference");
            assert_eq!(v["target"], owner);
            assert_eq!(v["moduleRole"], "module");
            assert_eq!(v["caption"], json!({"ru-RU":"Handle","en-US":"Handle"}));
            let reveal = client.ok(
                "metadata/revealSource",
                context(&open, json!({"path":{"encoding":"utf-8","value":path}})),
            );
            assert_eq!(
                reveal["nodes"].as_array().unwrap().last().unwrap()["id"],
                json!({"kind":"module","owner":owner,"role":"module"})
            );
            let mut expected = context(&open, c["editing"].clone());
            expected["eventSequence"] = json!("0");
            assert_eq!(client.ok("metadata/propertyEditing", req()), expected);
        }
        client.finish();
        assert_eq!(super::super::bytes(&dir.0), before);
    }
}
#[test]
fn web_service_operation_rejects_dotted_qualified_and_ambiguous_names() {
    for props in [
        "<ProcedureName>CommonModule.Handle.Run</ProcedureName>".into(),
        "<ProcedureName>Handle()</ProcedureName>".into(),
        "<ProcedureName>Handle </ProcedureName>".into(),
        "<ProcedureName t:type='r:MDObjectRef'>CommonModule.Handle</ProcedureName>".into(),
        PROC.repeat(2),
    ] {
        let dir = sample(&props);
        let r = read_sheet(&dir, ID);
        for field in r["properties"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|p| p["key"]["name"] == "ProcedureName")
        {
            assert_raw(field);
        }
        assert_eq!(
            inspect(&dir, ID, "en-US", true)["properties"],
            r["properties"]
        );
    }
}
#[test]
fn web_service_operation_rechecks_own_module_after_external_removal() {
    let dir = sample(PROC);
    let mut client = Client::new("en-US");
    client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"operation-freshness","version":"1"},"locale":"en-US"}));
    let open = client.open(&dir.0);
    let req = || context(&open, json!({"objectId":ID}));
    assert_eq!(
        property(&client.ok("metadata/properties", req()), "ProcedureName")["presentation"]["target"],
        "web-service:First"
    );
    fs::remove_file(dir.0.join("src/WebServices/First/Ext/Module.bsl")).unwrap();
    assert_raw(property(
        &client.ok("metadata/properties", req()),
        "ProcedureName",
    ));
    client.finish();
    assert_raw(property(
        &inspect(&dir, ID, "en-US", false),
        "ProcedureName",
    ));
}
