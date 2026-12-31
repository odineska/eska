//! The saved method name is a label for a verified common-module descriptor, not proof of execution.
use super::input_by_string::{fixture, write};
use super::{Client, TestDir, assert_raw, context, inspect, json, property, read_sheet};
const EVENT: &str = "event-subscription:OnWrite";
const JOB: &str = "scheduled-job:Nightly";
const MODULE: &str = "common-module:Actions";
const SUB: &str = "src/EventSubscriptions/OnWrite.xml";
const SOURCE: &str = "<Source><v:Type>c:CatalogObject.Companies</v:Type></Source>";
const HANDLER: &str = "<Handler>CommonModule.Actions.AfterWrite</Handler>";
const METHOD: &str = "<MethodName>CommonModule.Actions.RunNightly</MethodName>";
const DECLARATIONS: &str = "<CommonModule>Actions</CommonModule><EventSubscription>OnWrite</EventSubscription><ScheduledJob>Nightly</ScheduledJob>";
fn sample(handler: &str, method: &str, declarations: &str) -> TestDir {
    let dir = fixture("", "", declarations);
    write(
        &dir,
        SUB,
        "EventSubscription",
        "OnWrite",
        &format!("{SOURCE}{handler}"),
        "",
    );
    write(
        &dir,
        "src/ScheduledJobs/Nightly.xml",
        "ScheduledJob",
        "Nightly",
        method,
        "",
    );
    write(
        &dir,
        "src/CommonModules/Actions.xml",
        "CommonModule",
        "Actions",
        "<Synonym><v:item><v:lang>ru</v:lang><v:content>Действия</v:content></v:item><v:item><v:lang>en</v:lang><v:content>Actions</v:content></v:item></Synonym>",
        "",
    );
    dir
}
#[test]
fn module_method_selectors_match_cli_tools_rpc_without_bsl() {
    let long = "Метод".repeat(21);
    let method = METHOD.replace("RunNightly", &long);
    let dir = sample(HANDLER, &method, DECLARATIONS);
    let before = super::super::bytes(&dir.0);
    for lang in ["ru-RU", "en-US"] {
        let mut client = Client::new(lang);
        client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"method-selectors","version":"1"},"locale":lang,"allowPropertyEdits":true}));
        let open = client.open(&dir.0);
        for (id, key, name) in [
            (EVENT, "Handler", "AfterWrite"),
            (JOB, "MethodName", long.as_str()),
        ] {
            let req = || context(&open, json!({"objectId":id}));
            let cli = inspect(&dir, id, lang, false);
            assert_eq!(inspect(&dir, id, lang, true), cli);
            let rpc = client.ok("metadata/properties", req());
            let p = property(&rpc, key);
            assert_eq!(p, property(&cli, key));
            assert_eq!(p["presentation"]["target"], MODULE);
            assert_eq!(
                p["presentation"]["caption"],
                json!({"ru-RU":name,"en-US":name})
            );
            assert_eq!(
                p["presentation"]["detail"],
                json!({"ru-RU":"Действия","en-US":"Actions"})
            );
            if id == EVENT {
                assert_eq!(
                    property(&rpc, "Source")["presentation"]["items"][0]["target"],
                    "catalog:Companies"
                );
                assert_eq!(property(&rpc, "Source"), property(&cli, "Source"));
            }
            let mut expected = context(&open, cli["editing"].clone());
            expected["eventSequence"] = json!("0");
            assert_eq!(client.ok("metadata/propertyEditing", req()), expected);
        }
        let reveal = client.ok(
            "metadata/reveal",
            context(&open, json!({"objectId":MODULE})),
        );
        assert_eq!(
            reveal["ancestry"].as_array().unwrap().last().unwrap()["objectId"],
            MODULE
        );
        client.finish();
        assert_eq!(super::super::bytes(&dir.0), before);
    }
}
#[test]
fn module_method_selectors_reject_wrong_kind_shape_and_duplicate_without_losing_sources() {
    for handler in [
        HANDLER.replace("CommonModule.Actions", "Catalog.Companies"),
        HANDLER.replace("AfterWrite", "AfterWrite()"),
        HANDLER.replace("AfterWrite", "9Method"),
        HANDLER.replace("AfterWrite", "After Write"),
        HANDLER.repeat(2),
        HANDLER.replace("<Handler>", "<Handler extra='1'>"),
    ] {
        let dir = sample(&handler, METHOD, DECLARATIONS);
        let result = read_sheet(&dir, EVENT);
        for p in result["properties"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|p| p["key"]["name"] == "Handler")
        {
            assert_raw(p);
        }
        assert_eq!(
            property(&result, "Source")["presentation"]["items"][0]["target"],
            "catalog:Companies"
        );
        assert_eq!(
            result["properties"],
            inspect(&dir, EVENT, "en-US", true)["properties"]
        );
    }
    let dir = sample(
        HANDLER,
        METHOD,
        &DECLARATIONS.replace("<CommonModule>Actions</CommonModule>", ""),
    );
    assert!(
        property(&read_sheet(&dir, EVENT), "Handler")["presentation"]
            .get("target")
            .is_none()
    );
    assert!(
        property(&read_sheet(&dir, JOB), "MethodName")["presentation"]
            .get("target")
            .is_none()
    );
    let dir = sample(
        HANDLER,
        METHOD,
        &format!("{DECLARATIONS}<CommonModule>actions</CommonModule>"),
    );
    write(
        &dir,
        "src/CommonModules/actions.xml",
        "CommonModule",
        "actions",
        "",
        "",
    );
    assert!(
        property(&read_sheet(&dir, EVENT), "Handler")["presentation"]
            .get("target")
            .is_none()
    );
}
#[test]
fn module_method_selectors_recheck_source_and_target() {
    let dir = sample(HANDLER, METHOD, DECLARATIONS);
    let mut client = Client::new("en-US");
    client.initialize("en-US");
    let open = client.open(&dir.0);
    let req = || context(&open, json!({"objectId":EVENT}));
    assert_eq!(
        property(&client.ok("metadata/properties", req()), "Handler")["presentation"]["target"],
        MODULE
    );
    write(
        &dir,
        SUB,
        "EventSubscription",
        "OnWrite",
        "<Handler>CommonModule.Actions.OtherMethod</Handler>",
        "",
    );
    assert_eq!(
        client.request("metadata/properties", req())["error"]["data"]["kind"],
        "source_changed"
    );
    client.finish();
    let dir = sample(HANDLER, METHOD, DECLARATIONS);
    let mut client = Client::new("en-US");
    client.initialize("en-US");
    let open = client.open(&dir.0);
    let req = || context(&open, json!({"objectId":JOB}));
    assert_eq!(
        property(&client.ok("metadata/properties", req()), "MethodName")["presentation"]["target"],
        MODULE
    );
    write(
        &dir,
        "src/CommonModules/Actions.xml",
        "CommonModule",
        "Different",
        "",
        "",
    );
    let sheet = client.ok("metadata/properties", req());
    assert!(
        property(&sheet, "MethodName")["presentation"]
            .get("target")
            .is_none()
    );
    client.finish();
}
