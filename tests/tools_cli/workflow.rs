use super::call;
use serde_json::{Value, json};
use std::path::Path;

const PAIRS: [(&str, &str, &str, &str); 3] = [
    (
        "metadata.create_preview",
        "metadata.create_apply",
        "metadata.object_schema",
        "/result/requestSchemas/create",
    ),
    (
        "metadata.form_preview",
        "metadata.form_apply",
        "metadata.form_schema",
        "/result/requestSchemas/form-edit",
    ),
    (
        "metadata.property_preview",
        "metadata.property_apply",
        "metadata.inspect",
        "/result/editing/requestSchemas/change",
    ),
];

fn discovery(lang: &str) -> Value {
    call(
        Path::new("not-a-project"),
        &["list", "--lang", lang],
        None,
        true,
    )
}

fn tool<'a>(list: &'a Value, name: &str) -> &'a Value {
    list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["name"] == name)
        .unwrap()
}

/// Interpret only the advertised ordered outcome rules, without invoking any operation.
fn outcome<'a>(descriptor: &'a Value, reply: &Value) -> &'a Value {
    let outcomes = &descriptor["outcomes"];
    outcomes["errors"]
        .as_array()
        .unwrap()
        .iter()
        .find(|rule| {
            rule["when"]
                .as_object()
                .unwrap()
                .iter()
                .all(|(pointer, expected)| reply.pointer(pointer) == Some(expected))
        })
        .unwrap_or_else(|| &outcomes["fallback"])
}

#[test]
fn workflow_discovery_is_locale_independent_and_limited_to_existing_pairs() {
    let list = discovery("en");
    assert_eq!(list, discovery("ru"));
    for descriptor in list["result"]["tools"].as_array().unwrap() {
        let paired = PAIRS.iter().any(|(preview, apply, _, _)| {
            descriptor["name"] == *preview || descriptor["name"] == *apply
        });
        assert_eq!(descriptor.get("workflow").is_some(), paired);
    }
    for (preview, apply, source, pointer) in PAIRS {
        for (name, writes) in [(preview, false), (apply, true)] {
            let descriptor = tool(&list, name);
            let workflow = &descriptor["workflow"];
            assert_eq!(workflow["previewTool"], preview);
            assert_eq!(workflow["applyTool"], apply);
            assert_eq!(workflow["sameProject"], true);
            assert_eq!(workflow["backendNegotiated"], false);
            assert_eq!(
                workflow["previewInput"]["schemaFrom"],
                json!({"tool":source,"pointer":pointer})
            );
            assert_eq!(workflow["previewInput"]["field"], "request");
            assert_eq!(workflow["version"], 1);
            for schema in ["outputSchema", "errorSchema"] {
                assert_eq!(
                    descriptor[schema]["$schema"],
                    "https://json-schema.org/draft/2020-12/schema"
                );
            }
            assert_eq!(descriptor["requiresAllowWrite"], writes);
            assert_eq!(
                workflow["applyGuard"],
                json!({"flag":"--allow-write","approval":"callerRequired"})
            );
            let property = apply == "metadata.property_apply";
            if property {
                assert_eq!(
                    workflow["previewInput"]["fieldsFrom"],
                    "/result/editing/fields"
                );
            }
            let (field, source, pointer) = if property {
                ("request", "originalPreviewInput", "/request")
            } else {
                ("plan", "fullPreviewResponse", "")
            };
            assert_eq!(
                workflow["applyInput"],
                json!({"field":field,"source":source,"pointer":pointer})
            );
            let limits = &descriptor["limits"];
            assert_eq!(limits["stdinBytes"], 8 * 1024 * 1024);
            assert_eq!(limits["backendOutputBytesPerStream"], 8 * 1024 * 1024);
            assert_eq!(limits["backendTimeoutSeconds"], 120);
            assert_eq!(limits["backendCancellationGraceSeconds"], 2);
            assert_eq!(
                limits["backendInputBytes"],
                if writes && !property {
                    64 * 1024 * 1024
                } else {
                    1024 * 1024
                }
            );
            assert_eq!(
                limits["backendInputField"],
                if writes { field } else { "request" }
            );
            assert_eq!(descriptor["outcomes"]["automaticRetry"], false);
        }
    }
}

/// Exercise the actual transport with an isolated component that only drains stdin.
#[cfg(unix)]
#[test]
fn missing_backend_response_is_unknown_only_for_a_write() {
    use std::{fs, os::unix::fs::PermissionsExt, process::Command};

    let dir = super::support::TestDir::new();
    let stub = dir.0.join("empty-response");
    fs::write(&stub, "#!/bin/sh\ncat >/dev/null\n").unwrap();
    fs::set_permissions(&stub, fs::Permissions::from_mode(0o700)).unwrap();
    let list = discovery("en");
    for (name, write) in [
        ("metadata.property_preview", false),
        ("metadata.property_apply", true),
    ] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_eska"));
        command
            .current_dir(&dir.0)
            .env("ESKA_PROJECT_BINARY", &stub)
            .args(["tools", "call", name]);
        if write {
            command.arg("--allow-write");
        }
        let reply = super::invoke(&mut command, Some(&json!({"request":{}})), false);
        assert_eq!(reply["error"]["kind"], "invalid_backend_response");
        assert_eq!(reply["error"]["details"]["writeOutcomeUnknown"], write);
        assert_eq!(
            outcome(tool(&list, name), &reply)["nextAction"],
            if write { "inspectState" } else { "stop" }
        );
    }
}

#[test]
fn snapshot_dependencies_keep_their_direction_and_conditional_context() {
    let list = discovery("en");
    for (preview, apply, _, _) in PAIRS {
        let expected = match preview {
            "metadata.form_preview" => json!([
                {"from":"/result/snapshot","to":"/request/snapshot"}
            ]),
            "metadata.property_preview" => json!([
                {"from":"/result/editing/snapshot","to":"/snapshot"},
                {"from":"/result/editing/contextSnapshot","to":"/contextSnapshot",
                 "requiredWhenField":"/discovery/contextSnapshotRequired"}
            ]),
            _ => json!([]),
        };
        for name in [preview, apply] {
            assert_eq!(
                tool(&list, name)["workflow"]["previewInput"]["snapshots"],
                expected
            );
        }
    }
}

#[test]
fn outcome_rules_preserve_unknown_before_family_specific_commit_and_fallback() {
    let list = discovery("en");
    let committed_errors = [
        "object_committed_refresh_required",
        "form_committed_refresh_required",
        "property_committed_refresh_required",
    ];
    for ((preview, apply, _, _), committed) in PAIRS.into_iter().zip(committed_errors) {
        let descriptor = tool(&list, apply);
        let mut reply = json!({"schema_version":1,"error":{"kind":committed,"details":{}}});
        assert_eq!(outcome(descriptor, &reply)["writeOutcome"], "committed");
        assert_eq!(outcome(descriptor, &reply)["nextAction"], "refreshState");
        reply["error"]["details"]["writeOutcomeUnknown"] = json!(true);
        assert_eq!(outcome(descriptor, &reply)["writeOutcome"], "unknown");
        assert_eq!(outcome(descriptor, &reply)["nextAction"], "inspectState");
        for foreign in committed_errors
            .into_iter()
            .filter(|kind| *kind != committed)
        {
            let reply = json!({"error":{"kind":foreign,"details":{}}});
            assert_eq!(outcome(descriptor, &reply)["writeOutcome"], "unknown");
        }
        for lost_or_unrecognized in [
            Value::Null,
            json!({"schema_version":1,"error":{"kind":"future_error","details":{}}}),
        ] {
            assert_eq!(
                outcome(descriptor, &lost_or_unrecognized),
                &json!({"writeOutcome":"unknown","nextAction":"inspectState"})
            );
            assert_eq!(
                outcome(tool(&list, preview), &lost_or_unrecognized),
                &json!({"writeOutcome":"notWritten","nextAction":"stop"})
            );
        }
    }
}

/// The fixture approves only the exact preview just checked by the test.
pub fn apply_reviewed(
    root: &Path,
    list: &Value,
    preview: &str,
    args: &Value,
    reply: &Value,
) -> Value {
    let workflow = &tool(list, preview)["workflow"];
    let name = workflow["applyTool"].as_str().unwrap();
    let apply = tool(list, name);
    assert_eq!(apply["workflow"], *workflow);
    assert_eq!(apply["requiresAllowWrite"], true);
    assert_eq!(reply["result"]["valid"], true);
    let input = &workflow["applyInput"];
    let source = match input["source"].as_str().unwrap() {
        "fullPreviewResponse" => reply,
        "originalPreviewInput" => args,
        other => panic!("Unknown source {other}"),
    };
    let value = source.pointer(input["pointer"].as_str().unwrap()).unwrap();
    let field = input["field"].as_str().unwrap();
    let payload = json!({field:value});
    let blocked = call(root, &["call", name], Some(&payload), false);
    assert_eq!(blocked["error"]["kind"], "write_flag_required");
    assert_eq!(outcome(apply, &blocked)["nextAction"], "obtainApproval");
    let flag = workflow["applyGuard"]["flag"].as_str().unwrap();
    assert_eq!(flag, "--allow-write");
    let command = ["call", name, flag];
    let mut bad = payload.clone();
    if field == "plan" {
        let wrong = if preview == "metadata.create_preview" {
            "metadata.form_apply"
        } else {
            "metadata.create_apply"
        };
        let rejected = call(root, &["call", wrong, flag], Some(&payload), false);
        assert_eq!(rejected["error"]["kind"], "object_input_invalid");
        assert_eq!(rejected["error"]["details"]["reason"], "invalid_result");
        assert_eq!(
            outcome(tool(list, wrong), &rejected)["nextAction"],
            "discardPlan"
        );
        let prepared = &mut bad[field]["result"]["prepared"];
        prepared.as_object_mut().unwrap().remove("sourceSnapshot");
        let missing = call(root, &command, Some(&bad), false);
        assert_eq!(
            missing["error"]["details"]["reason"],
            "invalid_prepared_request"
        );
        bad[field]["result"]["prepared"]["sourceSnapshot"] = json!("stale");
    } else {
        let wrong = call(root, &command, Some(&json!({field:reply})), false);
        assert_eq!(wrong["error"]["kind"], "invalid_request");
        bad[field].as_object_mut().unwrap().remove("snapshot");
        let missing = call(root, &command, Some(&bad), false);
        assert_eq!(missing["error"]["kind"], "invalid_request");
        bad[field]["snapshot"] = json!("stale");
    }
    let stale = call(root, &command, Some(&bad), false);
    assert_eq!(stale["error"]["kind"], "property_conflict");
    assert_eq!(outcome(apply, &stale)["nextAction"], "refreshAndReview");
    call(root, &command, Some(&payload), true)
}
