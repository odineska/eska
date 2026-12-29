//! Named inline command groups and pictures share canonical owner validation.
use super::input_by_string::{fixture, write};
use super::{Client, TestDir, assert_raw, context, inspect, json, property, read_sheet};
const OWNER: &str = "catalog:Companies/command:Run";
const GROUP: &str = "command-group:Tools";
const LOGO: &str = "common-picture:Logo";
const RAW: &str = "CommandGroup.Tools";
fn group(raw: &str) -> String {
    format!("<Group>{raw}</Group>")
}
fn command(props: &str) -> String {
    format!(
        "<Command uuid='11111111-1111-4111-8111-222222222222'><Properties><Name>Run</Name>{props}</Properties></Command>"
    )
}
fn sample(props: &str) -> TestDir {
    let dir = fixture(
        "",
        &command(props),
        "<Report>Report</Report><CommonCommand>Run</CommonCommand><CommandGroup>Tools</CommandGroup><CommonPicture>Logo</CommonPicture>",
    );
    write(
        &dir,
        "src/Reports/Report.xml",
        "Report",
        "Report",
        "",
        &command(props),
    );
    write(
        &dir,
        "src/CommonCommands/Run.xml",
        "CommonCommand",
        "Run",
        props,
        "",
    );
    write(
        &dir,
        "src/CommandGroups/Tools.xml",
        "CommandGroup",
        "Tools",
        "<Synonym><v:item><v:lang>ru</v:lang><v:content>Инструменты</v:content></v:item><v:item><v:lang>en</v:lang><v:content>Tools</v:content></v:item></Synonym>",
        "",
    );
    write(
        &dir,
        "src/CommonPictures/Logo.xml",
        "CommonPicture",
        "Logo",
        "",
        "",
    );
    dir
}
const PICTURE: &str = "<Picture><r:Ref>CommonPicture.Logo</r:Ref><r:LoadTransparent>true</r:LoadTransparent></Picture>";
#[test]
fn named_group_in_inline_and_common_commands_matches_three_transports() {
    let dir = sample(&format!("{}{PICTURE}", group(RAW)));
    let before = super::super::bytes(&dir.0);
    for lang in ["ru-RU", "en-US"] {
        let mut client = Client::new(lang);
        client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"inline-command-group","version":"1"},"locale":lang,"allowPropertyEdits":true}));
        let open = client.open(&dir.0);
        for id in [OWNER, "report:Report/command:Run", "common-command:Run"] {
            let c = inspect(&dir, id, lang, false);
            assert_eq!(inspect(&dir, id, lang, true), c);
            let request = || context(&open, json!({"objectId":id}));
            let r = client.ok("metadata/properties", request());
            let g = property(&r, "Group");
            assert_eq!(g, property(&c, "Group"));
            assert_eq!(g["value"]["text"], RAW);
            assert_eq!(g["presentation"]["target"], GROUP);
            assert_eq!(
                g["presentation"]["caption"],
                json!({"ru-RU":"Инструменты","en-US":"Tools"})
            );
            let p = property(&r, "Picture");
            assert_eq!(p, property(&c, "Picture"));
            assert_eq!(p["value"]["fields"][0]["presentation"]["target"], LOGO);
            for target in [GROUP, LOGO] {
                let reveal = client.ok(
                    "metadata/reveal",
                    context(&open, json!({"objectId":target})),
                );
                assert_eq!(
                    reveal["ancestry"].as_array().unwrap().last().unwrap()["objectId"],
                    target
                );
            }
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
fn malformed_group_owner_and_native_values_do_not_gain_targets() {
    let valid = group(RAW);
    for props in [
        group("Catalog.Companies"),
        group("CommandGroup.Tools "),
        valid.replace("<Group>", "<Group extra='1'>"),
        valid.repeat(2),
        group("NavigationPanelOrdinary"),
        group("FormCommandBarImportant"),
    ] {
        let dir = sample(&format!("{props}{PICTURE}"));
        let r = read_sheet(&dir, OWNER);
        let c = inspect(&dir, OWNER, "en-US", false);
        assert_eq!(r["properties"], c["properties"]);
        for g in r["properties"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|p| p["key"]["name"] == "Group")
        {
            assert_raw(g);
        }
        assert_eq!(
            property(&r, "Picture")["value"]["fields"][0]["presentation"]["target"],
            LOGO
        );
    }
    let dir = sample(&valid);
    super::make_extension(&dir);
    assert_raw(property(&inspect(&dir, OWNER, "en-US", false), "Group"));
    let dir = sample(&group("CommandGroup.Absent"));
    let r = read_sheet(&dir, OWNER);
    assert_eq!(property(&r, "Group")["presentation"]["status"], "missing");
    assert!(
        property(&r, "Group")["presentation"]
            .get("target")
            .is_none()
    );
}
#[test]
fn combined_warm_selector_source_validation_avoids_duplicate_reads() {
    use crate::backend::project::{
        metadata_model::{ObjectId, ProjectScope},
        metadata_workspace::MetadataWorkspace,
    };
    let dir = sample(&format!("{}{PICTURE}", group(RAW)));
    let mut ws = MetadataWorkspace::open(&dir.0, &[], false).unwrap();
    let session = ws.project_mut(&ProjectScope::Standalone).unwrap();
    let id: ObjectId = serde_json::from_value(json!(OWNER)).unwrap();
    let props = session.properties(&id).unwrap();
    let collect = |member: crate::backend::project::metadata_workspace::ListMember<'_>| {
        assert!(member.path.is_ok());
    };
    session.saved_selector_members(&id, &props, |_, m| collect(m));
    let before = session.source_io_stats().xml_reads;
    let mut count = 0;
    session.saved_selector_members(&id, &props, |_, m| {
        collect(m);
        count += 1;
    });
    assert_eq!(count, 2);
    let combined = session.source_io_stats().xml_reads - before;
    let before = session.source_io_stats().xml_reads;
    count = 0;
    for name in ["Group", "Picture"] {
        let prop = props.iter().find(|x| x.property.key.name == name).unwrap();
        session.saved_selector_members(&id, std::slice::from_ref(prop), |_, m| {
            collect(m);
            count += 1;
        });
    }
    assert_eq!(count, 2);
    let separate = session.source_io_stats().xml_reads - before;
    assert!(
        combined < separate,
        "combined {combined}, separate {separate}"
    );
}
