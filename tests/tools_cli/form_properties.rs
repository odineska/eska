use std::{path::Path, process::Command};

use serde_json::{Value, json};

use super::{call, invoke_bytes};

const TOOL: &str = "metadata.form_properties";

#[test]
fn discovery_binds_a_read_to_existing_nodes_and_edit_syntax() {
    let list = call(Path::new("."), &["list"], None, true);
    let tool = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == TOOL)
        .unwrap();
    assert_eq!(tool["effect"], "read");
    assert_eq!(tool["requiresAllowWrite"], false);
    let info = &tool["discovery"];
    assert_eq!(info["version"], 1);
    assert_eq!(info["writableIsAuthorization"], false);
    assert_eq!(info["targetsFrom"]["sections"], json!(["nodes"]));
    assert_eq!(
        info["editRequestSchemaFrom"],
        json!({
            "tool":"metadata.object_schema","copyIfPresent":["project"],
            "pointer":"/result/requestSchemas/form-edit"
        })
    );
    let kinds = &tool["inputSchema"]["$defs"]["nodeKind"]["enum"];
    assert_eq!(kinds.as_array().unwrap().len(), 42);
    assert_eq!(kinds, &tool["outputSchema"]["$defs"]["nodeKind"]["enum"]);
    for schema in ["inputSchema", "outputSchema", "errorSchema"] {
        assert_eq!(
            tool[schema]["$schema"],
            "https://json-schema.org/draft/2020-12/schema"
        );
    }
}

#[test]
fn invalid_selectors_fail_before_backend_resolution_in_both_locales() {
    let invoke = |lang: &str, bytes: &[u8]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_eska"));
        command
            .env("ESKA_PROJECT_BINARY", "no-such-component")
            .args(["--lang", lang, "tools", "call", TOOL]);
        invoke_bytes(&mut command, Some(bytes), false)
    };
    for tail in [
        r#""target":null"#,
        r#""nodeKind":"inputfield""#,
        r#""nodeKind":"Table","target":{"kind":"root"}"#,
        r#""target":{"kind":"element","id":1.0}"#,
        r#""target":{"kind":"element","id":1e1}"#,
        r#""target":{"kind":"element","id":9223372036854775808}"#,
        r#""target":{"kind":"element","id":-9223372036854775809}"#,
        r#""target":{"kind":"root","id":0}"#,
        r#""target":{"kind":"attribute","name":""}"#,
        r#""nodeKind":"Table","property":null"#,
        r#""nodeKind":"Table","property":{"source":"property","name":"A\u0000B"}"#,
        r#""nodeKind":"Table","property":{"source":"Property","name":"Visible"}"#,
        r#""nodeKind":"Table","property":{"source":"property","name":"Visible","id":"Visible"}"#,
        r#""nodeKind":"Table","project":null"#,
        r#""nodeKind":"Table","sections":["nodes"]"#,
        r#""nodeKind":"Table","includeTypes":true"#,
        r#""nodeKind":"Table","request":{}"#,
    ] {
        let input = format!(r#"{{"formId":"document:Sale/form:Card",{tail}}}"#);
        let error = invoke("ru", input.as_bytes());
        assert_eq!(error, invoke("en", input.as_bytes()));
        assert!(
            matches!(
                error["error"]["kind"].as_str(),
                Some("invalid_field" | "unknown_field" | "missing_field")
            ),
            "{input}: {error}"
        );
    }
    for body in [
        &b"\xff"[..],
        br#"{"formId":"a","formId":"b","nodeKind":"Table"}"#,
        br#"{"formId":"a","target":{"kind":"element","id":1,"\u0069d":2}}"#,
        br#"{"formId":"a","nodeKind":"Table","property":{"source":"name","name":"a","name":"b"}}"#,
    ] {
        assert_eq!(invoke("en", body)["error"]["kind"], "invalid_json");
    }
}

pub fn check_table(root: &Path, form: &str, full: &Value, table: &Value) {
    let request = json!({"formId":form,"target":table["target"],"property":{"source":"property","name":"TitleLocation"}});
    let read = |lang| call(root, &["call", TOOL, "--lang", lang], Some(&request), true);
    let ru = read("ru");
    assert_eq!(ru, read("en"));
    let state = &ru["result"];
    assert_eq!(&state["node"], table);
    assert_eq!(state["snapshot"], full["snapshot"]);
    assert_eq!(state["catalog"][0]["values"].as_array().unwrap().len(), 5);
    assert!(
        state["choiceCaptions"]["TitleLocation"]
            .get("Auto")
            .is_none()
    );
    assert!(state.get("typeOptions").is_none() && state.get("requestSchemas").is_none());
    let missing = json!({"formId":form,"target":{"kind":"element","id":i64::MAX}});
    let failure = call(root, &["call", TOOL], Some(&missing), false);
    assert_eq!(
        failure["error"],
        json!({"kind":"form_target_missing","details":{"target":missing["target"]}})
    );
}
