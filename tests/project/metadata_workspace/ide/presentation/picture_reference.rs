//! Saved common-picture references preserve exact targets and original neighboring values.
use super::input_by_string::{fixture, write};
use super::{Client, TestDir, assert_raw, context, inspect, json, property, read_sheet};
use serde_json::Value;
const ROOT: &str = "subsystem:Root";
const TARGET: &str = "common-picture:Logo";
const RAW: &str = "CommonPicture.Logo";
const PIXEL: &str = "<r:TransparentPixel x='1' y='2'/>";
fn picture(raw: &str) -> String {
    format!(
        "<Picture><r:Ref>{raw}</r:Ref><r:LoadTransparent>true</r:LoadTransparent>{PIXEL}</Picture>"
    )
}
fn sample(properties: &str) -> TestDir {
    let dir = fixture(
        "",
        &format!(
            "<Command uuid='22222222-2222-4222-8222-222222222222'><Properties><Name>Run</Name>{properties}</Properties></Command>"
        ),
        "<Subsystem>Root</Subsystem><CommandGroup>Group</CommandGroup><CommonCommand>Run</CommonCommand><CommonPicture>Logo</CommonPicture>",
    );
    write(
        &dir,
        "src/Subsystems/Root.xml",
        "Subsystem",
        "Root",
        properties,
        "<Subsystem>Child</Subsystem>",
    );
    write(
        &dir,
        "src/Subsystems/Root/Subsystems/Child.xml",
        "Subsystem",
        "Child",
        properties,
        "<Subsystem>Leaf</Subsystem>",
    );
    write(
        &dir,
        "src/Subsystems/Root/Subsystems/Child/Subsystems/Leaf.xml",
        "Subsystem",
        "Leaf",
        properties,
        "",
    );
    write(
        &dir,
        "src/CommandGroups/Group.xml",
        "CommandGroup",
        "Group",
        properties,
        "",
    );
    write(
        &dir,
        "src/CommonCommands/Run.xml",
        "CommonCommand",
        "Run",
        properties,
        "",
    );
    write(
        &dir,
        "src/CommonPictures/Logo.xml",
        "CommonPicture",
        "Logo",
        "<Synonym><v:item><v:lang>ru</v:lang><v:content>Логотип</v:content></v:item><v:item><v:lang>en</v:lang><v:content>Logo</v:content></v:item></Synonym>",
        "",
    );
    dir
}
fn reference(v: &Value) -> &Value {
    &property(v, "Picture")["value"]["fields"][0]
}
#[test]
fn exact_root_inline_and_nested_pictures_match_cli_tools_and_rpc() {
    let dir = sample(&picture(RAW));
    let before = super::super::bytes(&dir.0);
    for lang in ["ru-RU", "en-US"] {
        let mut client = Client::new(lang);
        client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"picture-reference","version":"1"},"locale":lang,"allowPropertyEdits":true}));
        let open = client.open(&dir.0);
        for id in [
            ROOT,
            "subsystem:Root/subsystem:Child",
            "subsystem:Root/subsystem:Child/subsystem:Leaf",
            "catalog:Companies/command:Run",
            "common-command:Run",
            "command-group:Group",
        ] {
            let c = inspect(&dir, id, lang, false);
            assert_eq!(inspect(&dir, id, lang, true), c);
            let request = || context(&open, json!({"objectId":id}));
            let r = client.ok("metadata/properties", request());
            assert_eq!(property(&r, "Picture"), property(&c, "Picture"));
            let p = reference(&r);
            assert_eq!(p["value"]["text"], RAW);
            assert_eq!(p["presentation"]["target"], TARGET);
            assert_eq!(
                p["presentation"]["caption"],
                json!({"ru-RU":"Логотип","en-US":"Logo"})
            );
            let reveal = client.ok(
                "metadata/reveal",
                context(&open, json!({"objectId":TARGET})),
            );
            assert_eq!(
                reveal["ancestry"].as_array().unwrap().last().unwrap()["objectId"],
                TARGET
            );
            let fields = property(&r, "Picture")["value"]["fields"]
                .as_array()
                .unwrap();
            assert_eq!(fields[1]["value"]["text"], "true");
            assert_raw(&fields[1]);
            assert_raw(&fields[2]);
            let edit = client.ok("metadata/propertyEditing", request());
            let mut expected = context(&open, c["editing"].clone());
            expected["eventSequence"] = json!("0");
            assert_eq!(edit, expected);
        }
        client.finish();
        assert_eq!(super::super::bytes(&dir.0), before);
    }
}
#[test]
fn other_image_types_and_malformed_picture_wrappers_remain_raw() {
    let valid = picture(RAW);
    for p in [
        picture("StdPicture.Refresh"),
        picture("0"),
        picture("Catalog.Companies"),
        picture("CommonPicture.Logo "),
        valid.replace("<Picture>", "<Picture extra='1'>"),
        valid.replace("<r:Ref>", "<r:Ref extra='1'>"),
        valid.replace("<r:Ref>", "<r:Ref xmlns:r='urn:wrong'>"),
        valid.replace("</r:Ref>", "</r:Ref><r:Ref>CommonPicture.Logo</r:Ref>"),
        valid.repeat(2),
    ] {
        let dir = sample(&p);
        let r = read_sheet(&dir, ROOT);
        for f in r["properties"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|f| f["key"]["name"] == "Picture")
        {
            assert_raw(f);
        }
        let c = inspect(&dir, ROOT, "en-US", false);
        assert_eq!(r["properties"], c["properties"]);
    }
    let dir = sample(&valid);
    super::make_extension(&dir);
    assert_raw(property(&inspect(&dir, ROOT, "en-US", false), "Picture"));
}
#[test]
fn missing_and_changed_picture_descriptor_never_retains_link() {
    let dir = sample(&picture("CommonPicture.Absent"));
    let r = read_sheet(&dir, ROOT);
    assert_eq!(reference(&r)["presentation"]["status"], "missing");
    assert!(reference(&r)["presentation"].get("target").is_none());
    let dir = sample(&picture(RAW));
    let mut client = Client::new("en-US");
    client.initialize("en-US");
    let open = client.open(&dir.0);
    let request = || context(&open, json!({"objectId":ROOT}));
    let r = client.ok("metadata/properties", request());
    assert_eq!(reference(&r)["presentation"]["target"], TARGET);
    write(
        &dir,
        "src/CommonPictures/Logo.xml",
        "CommonPicture",
        "Other",
        "",
        "",
    );
    let r = client.ok("metadata/properties", request());
    assert!(reference(&r)["presentation"].get("target").is_none());
    client.finish();
}
