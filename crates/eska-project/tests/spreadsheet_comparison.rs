//! Captured comparison transport must remain bounded and read-only.
use serde_json::{Value, json};
use std::{
    io::Write,
    process::{Command, Stdio},
};
const BODY: &str = r#"<document xmlns="http://v8.1c.ru/8.2/data/spreadsheet" xmlns:v8="http://v8.1c.ru/8.1/data/core"><columns><size>3</size></columns><rowsItem><index>0</index><row><c><c><tl><v8:item><v8:lang>ru</v8:lang><v8:content>Сумма</v8:content></v8:item></tl></c></c></row></rowsItem></document>"#;
fn compare(input: &[u8]) -> Option<Value> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_eska-project"))
        .arg("__spreadsheet-compare")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.stderr, [] as [u8; 0]);
    if output.status.success() {
        Some(serde_json::from_slice(&output.stdout).unwrap())
    } else {
        assert_eq!(output.stdout, [] as [u8; 0]);
        None
    }
}
#[test]
fn exact_visual_projection_and_summary_share_the_same_changes() {
    let after = BODY.replace("Сумма", "Итого");
    let request = json!({"before":BODY,"after":after,"includeLayouts":true});
    let visual = compare(&serde_json::to_vec(&request).unwrap()).unwrap();
    let summary =
        compare(&serde_json::to_vec(&json!({"before":BODY,"after":after})).unwrap()).unwrap();
    assert_eq!(visual["comparison"], summary);
    assert_eq!(
        summary["cells"][0],
        json!({"row":0,"column":0,"kind":"changed","contentChanged":true,"formatChanged":false})
    );
    assert_eq!(
        visual["before"]["rows"][0]["cells"][0]["editableLanguages"],
        json!([])
    );
    assert_eq!(
        visual["after"]["rows"][0]["cells"][0]["texts"]["ru"],
        "Итого"
    );
}
#[test]
fn invalid_or_ambiguous_captures_never_emit_a_partial_success() {
    assert!(compare(br#"{"before":null,"after":null}"#).is_none());
    assert!(compare(br#"{"before":"<invalid/>","after":null}"#).is_none());
    assert!(compare(br#"{"before":null,"before":null,"after":null}"#).is_none());
    assert!(
        compare(
            &serde_json::to_vec(
                &json!({"before":BODY,"after":null,"includeLayouts":true,"file":"forbidden"})
            )
            .unwrap()
        )
        .is_none()
    );
}
