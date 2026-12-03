//! Explorer's isolated form projection accepts a JSON string without a workspace.
use serde_json::Value;
use std::{
    io::Write,
    process::{Command, Stdio},
};

fn snapshot(body: &str) -> Option<Value> {
    let xml = format!("\u{feff}<Form xmlns='http://v8.1c.ru/8.3/xcf/logform'>{body}</Form>");
    let mut child = Command::new(env!("CARGO_BIN_EXE_eska-project"))
        .arg("__form-snapshot")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(&serde_json::to_vec(&xml).unwrap())
        .unwrap();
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
fn opaque_edits_and_mapped_extension_edits_remain_distinguishable() {
    for (before, after) in [
        ("<ChildItems custom='one'/>", "<ChildItems custom='two'/>"),
        (
            "<Attributes><ConditionalAppearance>A</ConditionalAppearance></Attributes>",
            "<Attributes><ConditionalAppearance>B</ConditionalAppearance></Attributes>",
        ),
        ("<!--one-->", "<!--two-->"),
        ("<BaseForm/>", "<BaseForm><Title>base</Title></BaseForm>"),
    ] {
        assert_ne!(
            snapshot(before).unwrap()["unmapped"],
            snapshot(after).unwrap()["unmapped"]
        );
    }
    let old = snapshot("<BaseForm/><ChildItems><Button id='1' name='Old'/></ChildItems>").unwrap();
    let new = snapshot("<BaseForm/><ChildItems><Button id='1' name='New'/></ChildItems>").unwrap();
    assert_eq!(old["unmapped"], new["unmapped"]);
    assert_eq!(old["root"]["children"][0]["name"], "Old");
    assert_eq!(new["root"]["children"][0]["name"], "New");
    assert!(snapshot("<ChildItems><Button id='1'/><Button id='1'/></ChildItems>").is_none());
    assert!(snapshot("<Broken>").is_none());
}
