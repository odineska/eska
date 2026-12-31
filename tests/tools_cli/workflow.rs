use super::call;
use serde_json::{Value, json};
use std::path::Path;

const PAIRS: [(&str, &str, &str, &str); 4] = [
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
    (
        "metadata.add_preview",
        "metadata.add_apply",
        "metadata.create_schema",
        "/result/requestSchemas/add",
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

pub fn tool<'a>(list: &'a Value, name: &str) -> &'a Value {
    list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["name"] == name)
        .unwrap()
}

#[test]
fn split_discovery_leaves_both_legacy_form_descriptors_intact() {
    let legacy: Value = serde_json::from_str(include_str!(
        "../fixtures/role-rights-discovery/legacy-tools.json"
    ))
    .unwrap();
    let preview = "metadata.form_preview";
    let apply = "metadata.form_apply";
    for lang in ["ru-RU", "en-US"] {
        let list = discovery(lang);
        let tools = list["result"]["tools"].as_array().unwrap();
        let names: std::collections::BTreeSet<_> = tools
            .iter()
            .map(|tool| tool["name"].as_str().unwrap())
            .collect();
        assert_eq!(names.len(), tools.len());
        let workflow = &tool(&list, preview)["workflow"];
        assert_eq!(workflow, &tool(&list, apply)["workflow"]);
        for descriptor in tools {
            let name = descriptor["name"].as_str().unwrap();
            if name == preview || name == apply {
                let mut original = descriptor.clone();
                let input = original["workflow"]["previewInput"]
                    .as_object_mut()
                    .unwrap();
                assert_eq!(input.remove("splitDiscovery").unwrap()["version"], 1);
                assert_eq!(&original, tool(&legacy, name));
            } else {
                assert!(
                    descriptor
                        .pointer("/workflow/previewInput/splitDiscovery")
                        .is_none(),
                    "{name}"
                );
            }
        }
    }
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
        let paired = matches!(
            descriptor["name"].as_str(),
            Some(
                "metadata.role_rights_preview"
                    | "metadata.role_rights_apply"
                    | "metadata.spreadsheet_preview"
                    | "metadata.spreadsheet_apply"
                    | "metadata.spreadsheet_create_preview"
                    | "metadata.spreadsheet_create_apply"
            )
        ) || PAIRS.iter().any(|(preview, apply, _, _)| {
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
                if writes && !property && name != "metadata.add_apply" {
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
            "metadata.add_preview" | "metadata.form_preview" => json!([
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
        "creation_committed_refresh_required",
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

#[test]
fn property_diagnostic_details_preserve_schema_and_conservative_outcomes() {
    let list = discovery("en");
    assert_eq!(list, discovery("ru"));
    for (name, writes) in [
        ("metadata.property_preview", false),
        ("metadata.property_apply", true),
    ] {
        let descriptor = tool(&list, name);
        assert_eq!(descriptor["outcomes"]["automaticRetry"], false);
        let schema = &descriptor["errorSchema"];
        let details_schema = &schema["properties"]["error"]["oneOf"][0]["properties"]["details"];
        assert_eq!(details_schema["type"], "object");
        assert_ne!(details_schema["additionalProperties"], false);
        assert!(details_schema.get("required").is_none());
        for (kind, reason, action) in [
            ("property_invalid", "unsupported_type_key", "checkInput"),
            ("property_invalid", "duplicate_type_key", "checkInput"),
            (
                "property_conflict",
                "source_snapshot_mismatch",
                "refreshAndReview",
            ),
        ] {
            let legacy = json!({"schema_version":1,"error":{"kind":kind,"details":{}}});
            let mut enriched = legacy.clone();
            enriched["error"]["details"] = json!({"reason":reason,"futureField":true});
            assert_eq!(outcome(descriptor, &enriched), outcome(descriptor, &legacy));
            assert_eq!(outcome(descriptor, &enriched)["nextAction"], action);
            assert_eq!(
                outcome(descriptor, &enriched)["writeOutcome"],
                if writes { "rejected" } else { "notWritten" }
            );
            if writes {
                enriched["error"]["details"]["writeOutcomeUnknown"] = json!(true);
                assert_eq!(outcome(descriptor, &enriched)["writeOutcome"], "unknown");
                assert_eq!(outcome(descriptor, &enriched)["nextAction"], "inspectState");
            }
        }
        for (kind, action, result) in [
            (
                "property_committed_refresh_required",
                "refreshState",
                "committed",
            ),
            ("property_recovery_required", "inspectRecovery", "unknown"),
            ("future_error", "inspectState", "unknown"),
        ] {
            let reply = json!({"schema_version":1,"error":{"kind":kind,"details":{
                "reason":"source_snapshot_mismatch"
            }}});
            assert_eq!(
                outcome(descriptor, &reply)["nextAction"],
                if writes { action } else { "stop" }
            );
            assert_eq!(
                outcome(descriptor, &reply)["writeOutcome"],
                if writes { result } else { "notWritten" }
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
        let snapshot = if preview == "metadata.add_preview" {
            "expectedOutputSnapshot"
        } else {
            "sourceSnapshot"
        };
        prepared.as_object_mut().unwrap().remove(snapshot);
        let missing = call(root, &command, Some(&bad), false);
        assert_eq!(
            missing["error"]["details"]["reason"],
            "invalid_prepared_request"
        );
        bad[field]["result"]["prepared"][snapshot] = json!("stale");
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

#[test]
fn module_creation_uses_the_owners_discovery_and_only_the_reviewed_plan() {
    let dir = super::property_sample::fixture();
    let root = &dir.0;
    let before = super::property_sample::files(root);
    let list = discovery("en");
    let name = "metadata.create_preview";
    let preview = tool(&list, name);
    let source = &preview["workflow"]["previewInput"]["schemaFromByOperation"]["create-module"];
    assert_eq!(
        source,
        &json!({"tool":"metadata.object_schema","pointer":"/result/requestSchemas/create-module"})
    );
    assert_eq!(
        preview["inputSchemaFromByOperation"]["create-module"],
        "metadata.object_schema:result.requestSchemas.create-module"
    );
    assert_eq!(
        preview["discoveryFromByOperation"]["create-module"],
        "metadata.object_schema:result.moduleRoles"
    );
    let schema_args = json!({"parent":"document:Sale"});
    let schema = || {
        call(
            root,
            &["call", source["tool"].as_str().unwrap()],
            Some(&schema_args),
            true,
        )
    };
    let live = schema();
    let contract = &live.pointer(source["pointer"].as_str().unwrap()).unwrap()["properties"];
    let role = &live["result"]["moduleRoles"][0];
    assert_eq!(role, "object");
    let input = json!({"request":{
        "schemaVersion":contract["schemaVersion"]["const"],
        "request":{"operation":contract["request"]["properties"]["operation"]["const"],
                   "owner":schema_args["parent"],"role":role}
    }});
    let plan = call(root, &["call", name], Some(&input), true);
    assert_eq!(plan["result"]["operation"], "create-module");
    assert_eq!(plan["result"]["objectId"], schema_args["parent"]);
    assert_eq!(
        plan["result"]["prepared"]["request"],
        input["request"]["request"]
    );
    assert_eq!(plan["result"]["prepared"]["identities"], json!({}));
    let variants = &preview["outputSchema"]["properties"]["result"]["properties"]["prepared"]["properties"]
        ["request"]["oneOf"];
    assert!(variants.as_array().unwrap().contains(&contract["request"]));
    assert_eq!(super::property_sample::files(root), before);
    let applied = apply_reviewed(root, &list, name, &input, &plan);
    assert_eq!(applied["result"]["objectId"], schema_args["parent"]);
    assert_eq!(
        applied["result"]["snapshot"],
        plan["result"]["prepared"]["expectedOutputSnapshot"]
    );
    assert_eq!(schema()["result"]["moduleRoles"], json!(["manager"]));
    let after = super::property_sample::files(root);
    let mut expected = before;
    expected.push(("src/Documents/Sale/Ext/ObjectModule.bsl".into(), Vec::new()));
    expected.sort();
    assert!(
        after
            .iter()
            .filter(|(path, _)| !path.starts_with(".eska"))
            .eq(&expected)
    );
    let replay = call(
        root,
        &["call", "metadata.create_apply", "--allow-write"],
        Some(&json!({"plan":plan})),
        false,
    );
    assert_eq!(replay["error"]["details"]["reason"], "module_unavailable");
    assert_eq!(super::property_sample::files(root), after);
}

#[test]
fn module_creation_rejects_wrong_owners_roles_and_stale_plans() {
    let dir = super::property_sample::fixture();
    let root = &dir.0;
    let src = root.join("src");
    let before = super::property_sample::files(root);
    let request = json!({"request":{"schemaVersion":1,"request":{
        "operation":"create-module","owner":"document:Sale","role":"object"
    }}});
    let preview = ["call", "metadata.create_preview"];
    let plan = call(root, &preview, Some(&request), true);
    for (field, value, kind) in [
        ("owner", "document:Missing", "unknown_object"),
        ("role", "record-set", "object_invalid"),
        ("role", "arbitrary", "object_input_invalid"),
        ("name", "Sale", "object_input_invalid"),
        ("snapshot", "extra", "object_input_invalid"),
    ] {
        let mut wrong = request.clone();
        wrong["request"]["request"][field] = json!(value);
        let error = call(root, &preview, Some(&wrong), false);
        assert_eq!(error["error"]["kind"], kind, "{error}");
    }
    assert_eq!(super::property_sample::files(root), before);
    let reject = |plan: &Value| {
        let original = super::property_sample::files(&src);
        let error = call(
            root,
            &["call", "metadata.create_apply", "--allow-write"],
            Some(&json!({"plan":plan})),
            false,
        );
        assert_eq!(super::property_sample::files(&src), original);
        error
    };
    for (pointer, value, kind) in [
        ("/result/operation", "create", "object_input_invalid"),
        (
            "/result/prepared/request/operation",
            "create",
            "object_input_invalid",
        ),
        ("/result/objectId", "document:Other", "object_input_invalid"),
        (
            "/result/prepared/request/owner",
            "document:Other",
            "object_input_invalid",
        ),
        (
            "/result/prepared/request/role",
            "manager",
            "property_conflict",
        ),
        (
            "/result/prepared/request/role",
            "record-set",
            "object_invalid",
        ),
        (
            "/result/prepared/expectedOutputSnapshot",
            "wrong",
            "property_conflict",
        ),
    ] {
        let mut changed = plan.clone();
        *changed.pointer_mut(pointer).unwrap() = json!(value);
        assert_eq!(reject(&changed)["error"]["kind"], kind, "{pointer}");
    }
    let path = src.join("Documents/Sale.xml");
    let mut bytes = std::fs::read(&path).unwrap();
    bytes.push(b'\n');
    std::fs::write(&path, bytes).unwrap();
    assert_eq!(reject(&plan)["error"]["kind"], "property_conflict");
    assert!(!src.join("Documents/Sale").exists());
}
