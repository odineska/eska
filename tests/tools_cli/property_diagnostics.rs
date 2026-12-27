use super::{call, property_sample};
use serde_json::json;

#[cfg(unix)]
#[test]
fn tools_pass_through_old_and_detailed_errors_with_one_backend_invocation() {
    use std::{fs, os::unix::fs::PermissionsExt, process::Command};

    let dir = super::support::TestDir::new();
    let stub = dir.0.join("property-component");
    fs::write(
        &stub,
        "#!/bin/sh\nprintf 'call\\n' >> calls\ncat > request.json\ncat response.json\nexit 1\n",
    )
    .unwrap();
    fs::set_permissions(&stub, fs::Permissions::from_mode(0o700)).unwrap();
    for (kind, reason) in [
        ("property_invalid", None),
        ("property_conflict", None),
        ("property_invalid", Some("unsupported_type_key")),
        ("property_invalid", Some("duplicate_type_key")),
        ("property_conflict", Some("source_snapshot_mismatch")),
    ] {
        let details = reason.map_or_else(|| json!({}), |reason| json!({"reason":reason}));
        let expected = json!({"schema_version":1,"error":{"kind":kind,"details":details}});
        fs::write(
            dir.0.join("response.json"),
            serde_json::to_vec(&expected).unwrap(),
        )
        .unwrap();
        for (tool, lang) in [
            ("metadata.property_preview", "en"),
            ("metadata.property_apply", "ru"),
        ] {
            fs::write(dir.0.join("calls"), "").unwrap();
            let mut command = Command::new(env!("CARGO_BIN_EXE_eska"));
            command
                .current_dir(&dir.0)
                .env("ESKA_PROJECT_BINARY", &stub)
                .args(["tools", "call", tool, "--lang", lang]);
            if tool == "metadata.property_apply" {
                command.arg("--allow-write");
            }
            let request = json!({"request":{"schemaVersion":1,"objectId":"document:Sale"}});
            assert_eq!(super::invoke(&mut command, Some(&request), false), expected);
            assert_eq!(fs::read_to_string(dir.0.join("calls")).unwrap(), "call\n");
            let forwarded: serde_json::Value =
                serde_json::from_slice(&fs::read(dir.0.join("request.json")).unwrap()).unwrap();
            assert_eq!(forwarded, request["request"]);
        }
    }
}

fn check_rejection(root: &std::path::Path, request: &serde_json::Value) -> serde_json::Value {
    let preview = "metadata.property_preview";
    let apply = "metadata.property_apply";
    let error = call(
        root,
        &["call", preview, "--lang", "en"],
        Some(request),
        false,
    );
    assert_eq!(
        call(
            root,
            &["call", preview, "--lang", "ru"],
            Some(request),
            false
        ),
        error
    );
    let denied = call(root, &["call", apply], Some(request), false);
    assert_eq!(denied["error"]["kind"], "write_flag_required");
    for lang in ["en", "ru"] {
        let applied = call(
            root,
            &["call", apply, "--allow-write", "--lang", lang],
            Some(request),
            false,
        );
        assert_eq!(applied, error);
    }
    error
}

#[test]
fn property_diagnostics_reconstruct_only_the_discovered_read_without_writing() {
    let dir = property_sample::fixture();
    let service = dir.0.join(".eska/metadata");
    std::fs::create_dir_all(&service).unwrap();
    std::fs::write(service.join("write.lock"), []).unwrap();
    let before = property_sample::files(&dir.0);
    let id = "document:Sale/attribute:Target";
    let inspect = call(
        &dir.0,
        &["call", "metadata.inspect"],
        Some(&json!({"objectId":id})),
        true,
    );
    let editing = &inspect["result"]["editing"];
    let discovery = &editing["discovery"];
    let field = editing["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|field| {
            field["discovery"]["changeKind"] == "dataType"
                && field["schema"]["key"]["name"] == "boolean"
        })
        .unwrap();
    assert_eq!(discovery["preview"]["tool"], "metadata.property_preview");
    let types = discovery["sources"]["types"]["tool"].as_str().unwrap();
    for (key, reason) in [
        (
            json!({"namespace":"http://www.w3.org/2001/XMLSchema","name":"PRIVATE_KEY\n<xml>"}),
            "unsupported_type_key",
        ),
        (
            json!({"namespace":"http://v8.1c.ru/8.1/data/enterprise/current-config","name":"DocumentRef.Sale"}),
            "duplicate_type_key",
        ),
    ] {
        let request = json!({"request":{
            "schemaVersion":discovery["schemaVersion"],"objectId":id,"path":field["path"],
            "snapshot":editing["snapshot"],"change":{"kind":"dataType","key":key}
        }});
        let error = check_rejection(&dir.0, &request);
        assert!(!error.to_string().contains("PRIVATE_KEY"));
        assert_eq!(error["error"]["kind"], "property_invalid");
        let details = &error["error"]["details"];
        assert_eq!(
            details,
            &json!({
                "reason":reason,"objectId":id,"path":field["path"],"schemaVersion":1,
                "source":types,"inputPointer":"/change/key"
            })
        );
        let query = json!({"request":{
            "schemaVersion":details["schemaVersion"],"objectId":details["objectId"],"path":details["path"]
        }});
        let choices = call(&dir.0, &["call", types], Some(&query), true);
        let offered = choices["result"]["choices"].as_array().unwrap();
        assert!(
            offered
                .iter()
                .any(|row| row["key"] == field["schema"]["key"])
        );
        assert!(offered.iter().all(|row| row["key"] != key));
        let mut stale = request;
        stale["request"]["snapshot"] = json!("0".repeat(64));
        let conflict = check_rejection(&dir.0, &stale);
        assert_eq!(conflict["error"]["kind"], "property_conflict");
        assert_eq!(
            conflict["error"]["details"],
            json!({
                "reason":"source_snapshot_mismatch","objectId":id,"path":field["path"],
                "expectedSnapshot":"0".repeat(64),"actualSnapshot":editing["snapshot"]
            })
        );
        let refresh = call(
            &dir.0,
            &["call", "metadata.inspect"],
            Some(&json!({
                "objectId":conflict["error"]["details"]["objectId"]
            })),
            true,
        );
        assert_eq!(refresh, inspect);
    }
    assert_eq!(property_sample::files(&dir.0), before);
}
