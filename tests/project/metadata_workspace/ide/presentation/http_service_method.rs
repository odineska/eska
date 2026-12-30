//! HTTP handler names resolve through exact service/template/method ownership.
use super::input_by_string::{fixture, write};
use super::{Client, TestDir, assert_raw, context, inspect, json, property, read_sheet};
use std::fs;
const DECL: &str = "<HTTPService>First</HTTPService><HTTPService>Second</HTTPService><CommonModule>Handle</CommonModule>";
const ID: &str = "http-service:First/url-template:Endpoint/method:Get";
const HANDLER: &str = "<Handler>Handle</Handler>";
fn template(name: &str, props: &str) -> String {
    format!(
        "<URLTemplate uuid='33333333-3333-4333-8333-333333333333'><Properties><Name>{name}</Name></Properties><ChildObjects><Method uuid='22222222-2222-4222-8222-222222222222'><Properties><Name>Get</Name>{props}</Properties></Method></ChildObjects></URLTemplate>"
    )
}
fn sample(props: &str, duplicate: bool) -> TestDir {
    let dir = fixture("", "", DECL);
    for (name, fields) in [("First", props), ("Second", HANDLER)] {
        let other = if duplicate && name == "First" {
            "endpoint"
        } else {
            "Other"
        };
        let children = format!(
            "{}{}",
            template("Endpoint", fields),
            template(other, HANDLER)
        );
        write(
            &dir,
            &format!("src/HTTPServices/{name}.xml"),
            "HTTPService",
            name,
            "",
            &children,
        );
        let path = dir
            .0
            .join(format!("src/HTTPServices/{name}/Ext/Module.bsl"));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, format!("// {name}, no handler declaration")).unwrap();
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
fn http_service_method_resolves_own_module_and_template_through_cli_tools_rpc() {
    let dir = sample(HANDLER, false);
    let before = super::super::bytes(&dir.0);
    for lang in ["ru-RU", "en-US"] {
        let mut client = Client::new(lang);
        client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"http-method-module","version":"1"},"locale":lang,"allowPropertyEdits":true}));
        let open = client.open(&dir.0);
        for name in ["First", "Second"] {
            let owner = format!("http-service:{name}");
            let path = format!("HTTPServices/{name}/Ext/Module.bsl");
            for template in ["Endpoint", "Other"] {
                let oid = format!("{owner}/url-template:{template}/method:Get");
                let c = inspect(&dir, &oid, lang, false);
                assert_eq!(inspect(&dir, &oid, lang, true), c);
                let req = || context(&open, json!({"objectId":oid}));
                let r = client.ok("metadata/properties", req());
                let p = property(&r, "Handler");
                assert_eq!(p, property(&c, "Handler"));
                let v = &p["presentation"];
                assert_eq!(v["kind"], "module-reference");
                assert_eq!(v["target"], owner);
                assert_eq!(v["moduleRole"], "module");
                assert_eq!(v["caption"], json!({"ru-RU":"Handle","en-US":"Handle"}));
                let mut expected = context(&open, c["editing"].clone());
                expected["eventSequence"] = json!("0");
                assert_eq!(client.ok("metadata/propertyEditing", req()), expected);
            }
            let reveal = client.ok(
                "metadata/revealSource",
                context(&open, json!({"path":{"encoding":"utf-8","value":path}})),
            );
            assert_eq!(
                reveal["nodes"].as_array().unwrap().last().unwrap()["id"],
                json!({"kind":"module","owner":owner,"role":"module"})
            );
        }
        client.finish();
        assert_eq!(super::super::bytes(&dir.0), before);
    }
}
#[test]
fn http_service_method_rejects_dotted_and_qualified_paths_and_duplicate_template() {
    for props in [
        "<Handler>CommonModule.Handle.Run</Handler>".into(),
        "<Handler>Handle()</Handler>".into(),
        "<Handler>Handle </Handler>".into(),
        "<Handler t:type='r:MDObjectRef'>CommonModule.Handle</Handler>".into(),
        HANDLER.repeat(2),
    ] {
        let dir = sample(&props, false);
        let r = read_sheet(&dir, ID);
        for field in r["properties"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|p| p["key"]["name"] == "Handler")
        {
            assert_raw(field);
        }
        assert_eq!(
            inspect(&dir, ID, "en-US", true)["properties"],
            r["properties"]
        );
    }
    let dir = sample(HANDLER, true);
    let r = read_sheet(&dir, ID);
    assert_raw(property(&r, "Handler"));
}
#[test]
fn http_service_method_rechecks_own_module_after_external_removal() {
    let dir = sample(HANDLER, false);
    let mut client = Client::new("en-US");
    client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"http-freshness","version":"1"},"locale":"en-US"}));
    let open = client.open(&dir.0);
    let req = || context(&open, json!({"objectId":ID}));
    assert_eq!(
        property(&client.ok("metadata/properties", req()), "Handler")["presentation"]["target"],
        "http-service:First"
    );
    fs::remove_file(dir.0.join("src/HTTPServices/First/Ext/Module.bsl")).unwrap();
    assert_raw(property(
        &client.ok("metadata/properties", req()),
        "Handler",
    ));
    client.finish();
}
