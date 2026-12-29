//! Synthetic direct-rights transport acceptance. No platform, infobase or user ACL is involved.
use super::{invoke, invoke_bytes, property_sample, support::TestDir};
use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};

const READ: &str = "metadata.role_rights";
const PREVIEW: &str = "metadata.role_rights_preview";
const APPLY: &str = "metadata.role_rights_apply";
const RIGHTS: &str = "src/Roles/Operator/Ext/Rights.xml";

fn fixture() -> TestDir {
    let dir = TestDir::new();
    write_fixture(&dir.0);
    dir
}

fn write_fixture(root: &Path) {
    let files: Value = serde_json::from_str(include_str!(
        "../fixtures/role-rights-discovery/synthetic.json"
    ))
    .unwrap();
    for (path, content) in files.as_object().unwrap() {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content.as_str().unwrap()).unwrap();
    }
}

fn source_files(root: &Path) -> Vec<(std::path::PathBuf, Vec<u8>)> {
    property_sample::files(root)
        .into_iter()
        .filter(|(path, _)| path.starts_with("src") || path == Path::new("eska.toml"))
        .collect()
}

fn read(root: &Path, object: &str, lang: &str) -> Value {
    call(
        root,
        &["call", READ, "--lang", lang],
        Some(&json!({"objectId":object,"roleId":"role:Operator"})),
        true,
    )
}

fn request(read: &Value, changes: Value) -> Value {
    let mut input = json!({"request":{
        "schemaVersion":1,"objectId":read["result"]["objectId"],
        "roleId":read["result"]["roleId"],"snapshot":read["result"]["snapshot"]
    }});
    input["request"]["changes"] = changes;
    input
}

fn right<'a>(read: &'a Value, name: &str) -> &'a Value {
    read["result"]["rights"]
        .as_array()
        .unwrap()
        .iter()
        .find(|right| right["name"] == name)
        .unwrap()
}

fn project_binary() -> std::path::PathBuf {
    Path::new(env!("CARGO_BIN_EXE_eska"))
        .with_file_name(format!("eska-project{}", std::env::consts::EXE_SUFFIX))
}

fn call(root: &Path, args: &[&str], input: Option<&Value>, success: bool) -> Value {
    let mut command = Command::new(env!("CARGO_BIN_EXE_eska"));
    command
        .env("ESKA_PROJECT_BINARY", project_binary())
        .arg("--project-dir")
        .arg(root)
        .arg("tools")
        .args(args);
    invoke(&mut command, input, success)
}

fn command(root: &Path, tool: &str, lang: &str) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_eska"));
    command
        .env("ESKA_PROJECT_BINARY", project_binary())
        .arg("--project-dir")
        .arg(root)
        .args(["--lang", lang, "tools", "call", tool]);
    command
}

fn reviewed_apply(root: &Path, input: &Value, preview: &Value) -> Value {
    let list = call(root, &["list"], None, true);
    let descriptor = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["name"] == PREVIEW)
        .unwrap();
    let workflow = &descriptor["workflow"];
    assert_eq!(preview["result"]["changed"], true);
    assert_eq!(workflow["version"], 2);
    let mapping = &workflow["applyInput"];
    assert_eq!(mapping["source"], "originalPreviewInput");
    let mut body = input
        .pointer(mapping["pointer"].as_str().unwrap())
        .unwrap()
        .clone();
    for copy in mapping["copyFromPreviewResponse"].as_array().unwrap() {
        let target = copy["to"].as_str().unwrap().strip_prefix('/').unwrap();
        body[target] = preview
            .pointer(copy["from"].as_str().unwrap())
            .unwrap()
            .clone();
    }
    let field = mapping["field"].as_str().unwrap();
    let mut result = json!({field:body});
    if let Some(project) = input.get("project") {
        result["project"] = project.clone();
    }
    result
}

// Keep the original audit bytes for the legacy executable. Update only the three
// descriptions and the two disjoint prepared shapes for typed add.
fn expected_pre_role_tools() -> (String, Value) {
    let mut expected =
        include_str!("../fixtures/role-rights-discovery/legacy-tools.json").to_owned();
    for (old, new) in [
        (
            "When requestSchemas.add is present, use metadata.add_preview for the accumulation dimension.",
            "For accumulation fields use metadata.add_preview with requestSchemas.add for an explicit kind. With allKinds use add for a dimension and addAttribute for an attribute. For a catalog, document or its existing tabular section, pass kind=attribute and check requestSchemas.add for qualified strings and numbers.",
        ),
        (
            "Preview a new accumulation register dimension without writing. Pass the complete schemaVersion 1 envelope from metadata.create_schema requestSchemas.add. Choose one reference ID offered by that dimension's schema.",
            "Preview an accumulation register dimension or attribute (one reference, date with fractions=date, boolean without qualifiers, or number with digits=15, fractionDigits=2 and nonNegative=false as offered by the schema), or a qualified string or number in a catalog or document owned by the configuration, including a column in an existing tabular section. Pass the full schemaVersion 1 envelope from metadata.create_schema for the explicit kind. Follow requestSchemas.add and supply every qualifier.",
        ),
        (
            "Add an accumulation register dimension in the same project",
            "Add the reviewed field in the same project",
        ),
        (
            r#""kind":{"const":"dimension"}"#,
            r#""kind":{"enum":["dimension","attribute"]}"#,
        ),
    ] {
        assert_eq!(expected.matches(old).count(), 1);
        expected = expected.replace(old, new);
    }
    let mut catalog: Value = serde_json::from_str(&expected).unwrap();
    let preview = catalog["result"]["tools"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|tool| tool["name"] == "metadata.add_preview")
        .unwrap();
    let prepared = &mut preview["outputSchema"]["properties"]["result"]["properties"]["prepared"];
    let original = prepared.to_string();
    assert_eq!(expected.matches(&original).count(), 1);
    let mut register = prepared.take();
    register["properties"]["request"]["properties"]["owner"]["pattern"] =
        json!("^accumulation-register:[^/]+$");
    let primitive: Value = serde_json::from_str(include_str!(
        "../fixtures/qualified-attribute-prepared.json"
    ))
    .unwrap();
    *prepared = json!({"oneOf":[register,primitive]});
    (
        expected.replacen(&original, &prepared.to_string(), 1),
        catalog,
    )
}

#[test]
fn discovery_preserves_legacy_fields_and_publishes_the_contract_in_both_locales() {
    let root = Path::new("not-a-project");
    let (mut baseline, mut legacy) = expected_pre_role_tools();
    // The frozen proposal adds the actual common object publication error to apply outcomes.
    let contract: Value = serde_json::from_str(include_str!(
        "../fixtures/role-rights-discovery/contract.json"
    ))
    .unwrap();
    let current = call(root, &["list", "--lang", "en-US"], None, true);
    assert_eq!(
        current,
        call(root, &["list", "--lang", "ru-RU"], None, true)
    );
    // Сравниваем весь префикс побайтно, включая отдельный эталон для обеих команд формы.
    let split: Value =
        serde_json::from_str(include_str!("../fixtures/form-split-discovery.json")).unwrap();
    for name in ["metadata.form_preview", "metadata.form_apply"] {
        let descriptor = legacy["result"]["tools"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|tool| tool["name"] == name)
            .unwrap();
        let original = descriptor.to_string();
        assert_eq!(baseline.matches(&original).count(), 1);
        descriptor["workflow"]["previewInput"]["splitDiscovery"] = split.clone();
        baseline = baseline.replacen(&original, &descriptor.to_string(), 1);
    }
    // Keep the audited bytes intact. Overlay the two independently pinned readouts.
    let standalone: Value =
        serde_json::from_str(include_str!("../fixtures/project-new.json")).unwrap();
    let project = &mut legacy["result"]["tools"][0];
    assert_eq!(project["name"], "project.new");
    let original = project.to_string();
    for field in ["description", "outputSchema", "errorSchema", "outcomes"] {
        project[field] = standalone[field].clone();
    }
    let baseline = baseline.replacen(&original, &project.to_string(), 1);
    let form = legacy["result"]["tools"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|tool| tool["name"] == "metadata.form_schema")
        .unwrap();
    let original = form.to_string();
    *form = serde_json::from_str(include_str!("../fixtures/form-schema.json")).unwrap();
    let baseline = baseline.replacen(&original, &form.to_string(), 1);
    // The inspect extension is independently pinned; every other legacy descriptor
    // and byte of the original prefix remains covered by the frozen fixture.
    let inspect = legacy["result"]["tools"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|tool| tool["name"] == "metadata.inspect")
        .unwrap();
    let original = inspect.to_string();
    assert_eq!(baseline.matches(&original).count(), 1);
    inspect["description"] = json!(
        "Read properties, per-field change discovery and requestSchemas of an object. Set omitChildren:true to omit the children member without enumerating it; page child objects separately with metadata.list. Use the exact objectId returned by metadata.list. Stop if editing.fields[].discovery is unavailable; do not infer change kinds from editor kinds."
    );
    inspect["inputSchema"]["properties"]["omitChildren"] =
        json!({"type":"boolean","default":false});
    let baseline = baseline.replacen(&original, &inspect.to_string(), 1);
    let (prefix, suffix) = baseline.rsplit_once("],\"transport\"").unwrap();
    for locale in ["ru-RU", "en-US"] {
        let output = Command::new(env!("CARGO_BIN_EXE_eska"))
            .args(["--lang", locale, "tools", "list"])
            .output()
            .unwrap();
        assert!(output.status.success() && output.stderr.is_empty());
        assert!(output.stdout.starts_with(prefix.as_bytes()));
        assert_eq!(output.stdout[prefix.len()], b',');
        assert!(
            output
                .stdout
                .ends_with(format!("],\"transport\"{suffix}").as_bytes())
        );
    }
    assert_eq!(current["result"]["transport"], "json-stdin-stdout");
    assert_eq!(current["result"]["inputLimitBytes"], 8 * 1024 * 1024);
    let tools = current["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 20);
    for old in legacy["result"]["tools"].as_array().unwrap() {
        let new = tools
            .iter()
            .find(|tool| tool["name"] == old["name"])
            .unwrap();
        // serde_json preserves the deterministic map order used by the CLI serializer.
        assert_eq!(
            serde_json::to_vec(new).unwrap(),
            serde_json::to_vec(old).unwrap()
        );
    }
    for expected in contract["toolDescriptors"].as_array().unwrap() {
        assert_eq!(
            tools
                .iter()
                .find(|tool| tool["name"] == expected["name"])
                .unwrap(),
            expected
        );
    }
}

fn source_failure(reason: &str) -> Value {
    json!({"schema_version":1,"error":{
        "kind":"object_invalid","details":{"field":"rights","reason":reason}
    }})
}

fn assert_source_refusal(root: &Path, input: &Value, apply: &Value, expected: &Value) {
    let before = source_files(root);
    let select = json!({"objectId":"catalog:Items","roleId":"role:Operator"});
    for lang in ["ru-RU", "en-US"] {
        for (tool, body) in [(READ, &select), (PREVIEW, input), (APPLY, apply)] {
            let mut cmd = command(root, tool, lang);
            if tool == APPLY {
                cmd.arg("--allow-write");
            }
            assert_eq!(invoke(&mut cmd, Some(body), false), *expected);
            assert_eq!(source_files(root), before);
        }
    }
}

#[test]
fn fresh_configuration_role_is_discoverable_but_has_no_rights_source() {
    let dir = TestDir::new();
    let root = &dir.0;
    fs::write(root.join("eska.toml"), "[project]\ntype='configuration'\n").unwrap();
    fs::create_dir(root.join("src")).unwrap();
    for (kind, name) in [
        ("Configuration", "Sample"),
        ("Catalog", "Items"),
        ("Role", "Operator"),
    ] {
        let request = json!({"request":{"schemaVersion":1,"request":{
            "operation":"create","kind":kind,"name":name
        }}});
        let plan = call(
            root,
            &["call", "metadata.create_preview"],
            Some(&request),
            true,
        );
        if kind == "Role" {
            assert_eq!(plan["result"]["objectId"], "role:Operator");
            assert_eq!(plan["result"]["files"].as_array().unwrap().len(), 2);
            assert!(!root.join("src/Roles/Operator.xml").exists());
        }
        call(
            root,
            &["call", "metadata.create_apply", "--allow-write"],
            Some(&json!({"plan":plan})),
            true,
        );
    }
    let roles = call(
        root,
        &["call", "metadata.list"],
        Some(&json!({"kind":"role","search":"Operator"})),
        true,
    );
    assert_eq!(
        roles["result"]["objects"][0]["id"]["objectId"],
        "role:Operator"
    );
    assert!(root.join("src/Roles/Operator.xml").is_file());
    assert!(!root.join("src/Roles/Operator").exists());
    // Even syntactically valid requests with invented proofs cannot create the file.
    assert_source_refusal(
        root,
        &stub_input(false),
        &stub_input(true),
        &source_failure("role_rights_source_missing"),
    );
    assert!(!root.join("src/Roles/Operator").exists());
}

#[test]
fn reviewed_edits_do_not_recreate_lost_rights_or_bypass_version_checks() {
    let dir = fixture();
    let root = &dir.0;
    let state = read(root, "catalog:Items", "en-US");
    let input = request(&state, json!([{"name":"Edit","enabled":false}]));
    let preview = call(root, &["call", PREVIEW], Some(&input), true);
    let apply = reviewed_apply(root, &input, &preview);
    let rights = root.join(RIGHTS);
    let initial = fs::read_to_string(&rights).unwrap();
    fs::remove_file(&rights).unwrap();
    assert_source_refusal(
        root,
        &input,
        &apply,
        &source_failure("role_rights_source_missing"),
    );
    assert!(!rights.exists());
    fs::write(&rights, &initial).unwrap();
    let descriptor = root.join("src/Roles/Operator.xml");
    let role = fs::read_to_string(&descriptor).unwrap();
    fs::write(&descriptor, role.replace("2.20", "2.22")).unwrap();
    assert_source_refusal(
        root,
        &input,
        &apply,
        &source_failure("role_rights_descriptor_version_mismatch"),
    );

    fs::write(&descriptor, role).unwrap();
    for (xml, expected) in [
        (
            initial.replace("2.20", "2.22"),
            source_failure("role_rights_source_version_mismatch"),
        ),
        (
            "<Rights>".to_owned(),
            json!({"schema_version":1,"error":{"kind":"xml_invalid","details":{}}}),
        ),
    ] {
        fs::write(&rights, xml).unwrap();
        let before = source_files(root);
        let select = json!({"objectId":"catalog:Items","roleId":"role:Operator"});
        for lang in ["ru-RU", "en-US"] {
            assert_eq!(
                invoke(&mut command(root, READ, lang), Some(&select), false),
                expected
            );
        }
        // A changed payload invalidates a real proof before the edit path parses it.
        let failed = call(root, &["call", APPLY, "--allow-write"], Some(&apply), false);
        assert_eq!(failed["error"]["kind"], "property_conflict");
        assert_eq!(
            failed["error"]["details"]["reason"],
            "role_rights_review_required"
        );
        assert_eq!(source_files(root), before);
    }
}

#[test]
fn one_pair_read_explains_the_dependency_and_scopes_both_request_schemas() {
    let dir = fixture();
    let before = source_files(&dir.0);
    let state = read(&dir.0, "catalog:Items", "en-US");
    assert_eq!(state, read(&dir.0, "catalog:Items", "ru-RU"));
    let result = &state["result"];
    assert_eq!(result["scope"], "object");
    assert_eq!(result["writable"], true);
    assert_eq!(result["discovery"]["version"], 1);
    assert_eq!(result["discovery"]["directOnly"], true);
    assert_eq!(result["discovery"]["unmodeledEnabled"], false);
    assert!(result.get("restrictions").is_none());
    assert_eq!(right(&state, "Update")["requires"], json!(["Read"]));
    assert_eq!(
        right(&state, "Update")["enabledDependents"],
        json!(["Edit"])
    );
    assert_eq!(
        right(&state, "Edit")["requires"],
        json!(["Read", "View", "Update"])
    );
    assert_eq!(right(&state, "Delete")["declared"], true);
    assert_eq!(right(&state, "Delete")["enabled"], false);
    assert_eq!(right(&state, "Insert")["declared"], false);
    for mode in ["preview", "apply"] {
        let schema = &result["discovery"]["requestSchemas"][mode];
        assert_eq!(
            schema["$schema"],
            "https://json-schema.org/draft/2020-12/schema"
        );
        assert_eq!(schema["additionalProperties"], false);
        for field in ["objectId", "roleId", "snapshot"] {
            assert_eq!(schema["properties"][field]["const"], result[field]);
        }
        assert_eq!(schema["properties"]["changes"]["minItems"], 1);
        let editable = result["rights"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|right| right["editable"] == true)
            .count();
        assert_eq!(schema["properties"]["changes"]["maxItems"], editable);
        assert_eq!(
            schema["properties"]["changes"]["items"]["additionalProperties"],
            false
        );
        assert_eq!(
            schema["properties"]["changes"]["items"]["properties"]["enabled"]["type"],
            "boolean"
        );
        let required = schema["required"].as_array().unwrap();
        assert_eq!(required.contains(&json!("outputSnapshot")), mode == "apply");
        assert_eq!(
            schema["properties"].get("outputSnapshot").is_some(),
            mode == "apply"
        );
    }
    let input = request(&state, json!([{"name":"Update","enabled":false}]));
    let error = call(&dir.0, &["call", PREVIEW], Some(&input), false);
    assert_eq!(
        error,
        call(
            &dir.0,
            &["call", PREVIEW, "--lang", "ru-RU"],
            Some(&input),
            false
        )
    );
    assert_eq!(error["error"]["kind"], "object_invalid");
    assert_eq!(
        error["error"]["details"],
        json!({
            "field":"rights","reason":"role_right_dependencies","right":"Edit",
            "missing":["Update"],"blockers":[{"prerequisite":"Update","state":"disabled"}]
        })
    );
    assert_eq!(source_files(&dir.0), before);
}

#[test]
fn approved_two_right_delta_changes_exactly_one_xml_and_preserves_neighbor_rls() {
    for lang in ["en-US", "ru-RU"] {
        let dir = fixture();
        let before = source_files(&dir.0);
        let state = read(&dir.0, "catalog:Items", lang);
        let input = request(
            &state,
            json!([
                {"name":"Update","enabled":false},{"name":"Edit","enabled":false}
            ]),
        );
        let preview = call(
            &dir.0,
            &["call", PREVIEW, "--lang", lang],
            Some(&input),
            true,
        );
        assert_eq!(preview["result"]["snapshot"], state["result"]["snapshot"]);
        assert_eq!(preview["result"]["changed"], true);
        let paths = preview["result"]["paths"].as_array().unwrap();
        assert_eq!(paths.len(), 1);
        assert_eq!(
            paths[0].as_str().unwrap().replace('\\', "/"),
            "Roles/Operator/Ext/Rights.xml"
        );
        assert_eq!(
            preview["result"]["changes"],
            json!([
                {"name":"Edit","before":true,"after":false},
                {"name":"Update","before":true,"after":false}
            ])
        );
        let mut reverse = input.clone();
        reverse["request"]["changes"]
            .as_array_mut()
            .unwrap()
            .reverse();
        assert_eq!(
            preview,
            call(&dir.0, &["call", PREVIEW], Some(&reverse), true)
        );
        assert_eq!(source_files(&dir.0), before);
        let apply = reviewed_apply(&dir.0, &input, &preview);
        assert_eq!(
            call(&dir.0, &["call", APPLY], Some(&apply), false)["error"]["kind"],
            "write_flag_required"
        );
        assert_eq!(
            call(
                &dir.0,
                &["call", APPLY, "--allow-write", "--lang", lang],
                Some(&apply),
                true
            ),
            preview
        );
        let mut expected = before;
        let xml = &mut expected
            .iter_mut()
            .find(|(path, _)| path == Path::new(RIGHTS))
            .unwrap()
            .1;
        *xml = String::from_utf8(xml.clone())
            .unwrap()
            .replace(
                "<name>Update</name><value>true</value>",
                "<name>Update</name><value>false</value>",
            )
            .replace(
                "<name>Edit</name><value>true</value>",
                "<name>Edit</name><value>false</value>",
            )
            .into_bytes();
        assert_eq!(source_files(&dir.0), expected);
        let after = read(&dir.0, "catalog:Items", lang);
        assert_ne!(after["result"]["snapshot"], state["result"]["snapshot"]);
        for name in ["Read", "View", "Delete"] {
            assert_eq!(
                right(&after, name)["enabled"],
                right(&state, name)["enabled"]
            );
            assert_eq!(
                right(&after, name)["declared"],
                right(&state, name)["declared"]
            );
        }
        assert_eq!(right(&after, "Edit")["enabled"], false);
        assert_eq!(right(&after, "Update")["enabled"], false);
        assert_eq!(
            call(
                &dir.0,
                &["call", APPLY, "--allow-write"],
                Some(&apply),
                false
            )["error"]["kind"],
            "property_conflict"
        );
        assert_eq!(source_files(&dir.0), expected);
    }
}

#[test]
fn no_op_and_single_edit_have_no_implicit_changes() {
    let dir = fixture();
    let state = read(&dir.0, "catalog:Items", "en-US");
    let before = source_files(&dir.0);
    let noop = request(&state, json!([{"name":"Insert","enabled":false}]));
    let preview = call(&dir.0, &["call", PREVIEW], Some(&noop), true);
    assert_eq!(preview["result"]["changed"], false);
    assert_eq!(preview["result"]["changes"], json!([]));
    let mut apply = noop;
    apply["request"]["outputSnapshot"] = preview["result"]["outputSnapshot"].clone();
    let rejected = call(
        &dir.0,
        &["call", APPLY, "--allow-write"],
        Some(&apply),
        false,
    );
    assert_eq!(
        rejected["error"]["details"]["reason"],
        "role_rights_no_changes"
    );
    let edit = request(&state, json!([{"name":"Edit","enabled":false}]));
    let preview = call(&dir.0, &["call", PREVIEW], Some(&edit), true);
    assert_eq!(
        preview["result"]["changes"],
        json!([{"name":"Edit","before":true,"after":false}])
    );
    assert_eq!(source_files(&dir.0), before);
}

#[test]
fn explicit_grant_creates_one_absent_row_without_touching_neighboring_conditions() {
    let dir = fixture();
    let state = read(&dir.0, "catalog:Items", "en-US");
    let input = request(&state, json!([{"name":"Insert","enabled":true}]));
    let path = dir.0.join(RIGHTS);
    let original = fs::read_to_string(&path).unwrap();
    let preview = call(&dir.0, &["call", PREVIEW], Some(&input), true);
    assert_eq!(
        preview["result"]["changes"],
        json!([
            {"name":"Insert","before":null,"after":true}
        ])
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), original);
    let apply = reviewed_apply(&dir.0, &input, &preview);
    assert_eq!(
        call(
            &dir.0,
            &["call", APPLY, "--allow-write"],
            Some(&apply),
            true
        ),
        preview
    );
    let expected = original.replacen(
        "</object>",
        "<right><name>Insert</name><value>true</value></right></object>",
        1,
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), expected);
    let after = read(&dir.0, "catalog:Items", "ru-RU");
    assert_eq!(right(&after, "Insert")["declared"], true);
    assert_eq!(right(&after, "Insert")["enabled"], true);
}

#[test]
fn configuration_rights_use_only_the_current_verified_profile() {
    let dir = fixture();
    let state = read(&dir.0, "configuration:Sample", "en-US");
    assert_eq!(state["result"]["scope"], "configuration");
    assert_eq!(state["result"]["rights"].as_array().unwrap().len(), 24);
    assert_eq!(
        right(&state, "Administration")["requires"],
        json!(["DataAdministration"])
    );
    assert!(right(&state, "Administration").get("caption").is_none());
    let input = request(&state, json!([{"name":"Administration","enabled":true}]));
    let error = call(&dir.0, &["call", PREVIEW], Some(&input), false);
    assert_eq!(
        error["error"]["details"]["blockers"],
        json!([
            {"prerequisite":"DataAdministration","state":"absent"}
        ])
    );
    fs::write(dir.0.join("eska.toml"), "[project]\ntype='configuration'\n").unwrap();
    let before = source_files(&dir.0);
    let state = read(&dir.0, "configuration:Sample", "ru-RU");
    assert_eq!(state["result"]["writable"], false);
    assert_eq!(
        state["result"]["discovery"]["requestSchemas"],
        json!({
            "preview":{"not":{}}, "apply":{"not":{}}
        })
    );
    call(&dir.0, &["call", PREVIEW], Some(&input), false);
    assert_eq!(source_files(&dir.0), before);
}

#[test]
fn strict_outer_and_inner_inputs_are_rejected_without_changing_sources_in_both_locales() {
    let dir = fixture();
    let state = read(&dir.0, "catalog:Items", "en-US");
    let valid = request(&state, json!([{"name":"Edit","enabled":false}]));
    let before = source_files(&dir.0);
    for lang in ["en-US", "ru-RU"] {
        for input in [
            json!({}),
            json!({"objectId":"catalog:Items"}),
            json!({"roleId":"role:Operator"}),
            json!({"objectId":false,"roleId":"role:Operator"}),
            json!({"objectId":"","roleId":"role:Operator"}),
            json!({"objectId":"/outside/Rights.xml","roleId":"role:Operator"}),
            json!({"objectId":"catalog:Items","roleId":"catalog:Items"}),
            json!({"objectId":"catalog:Items\0","roleId":"role:Operator"}),
            json!({"objectId":"catalog:Items","roleId":"role:Operator","restrictions":true}),
            json!({"objectId":"catalog:Items","roleId":"role:Operator","query":{}}),
            json!({"objectId":"catalog:Items","roleId":"role:Operator","project":false}),
        ] {
            call(&dir.0, &["call", READ, "--lang", lang], Some(&input), false);
        }
        for input in [
            json!({}),
            json!({"request":[]}),
            json!({"request":{},"argv":["--help"]}),
        ] {
            call(
                &dir.0,
                &["call", PREVIEW, "--lang", lang],
                Some(&input),
                false,
            );
        }
        for field in ["schemaVersion", "objectId", "roleId", "snapshot", "changes"] {
            let mut missing = valid.clone();
            missing["request"].as_object_mut().unwrap().remove(field);
            assert_eq!(
                call(
                    &dir.0,
                    &["call", PREVIEW, "--lang", lang],
                    Some(&missing),
                    false
                )["error"]["kind"],
                "invalid_request"
            );
        }
        for (field, value) in [
            ("schemaVersion", json!(2)),
            ("schemaVersion", json!("1")),
            ("snapshot", json!(null)),
            ("snapshot", json!("")),
            ("changes", json!([])),
            ("changes", json!({})),
            ("changes", json!([{"name":"Edit","enabled":"false"}])),
            (
                "changes",
                json!([{"name":"Edit","enabled":false,"before":true}]),
            ),
            (
                "changes",
                json!([{"name":"Edit","enabled":false},{"name":"Edit","enabled":true}]),
            ),
            ("changes", json!([{"name":"Invented","enabled":false}])),
            ("changes", json!([{"name":"Edit"}])),
            ("changes", json!([{"enabled":false}])),
            ("change", json!({"right":"Read","condition":"ГДЕ ЛОЖЬ"})),
            ("outputSnapshot", json!("not-allowed-in-preview")),
            ("path", json!("Roles/Operator/Ext/Rights.xml")),
        ] {
            let mut invalid = valid.clone();
            invalid["request"][field] = value;
            call(
                &dir.0,
                &["call", PREVIEW, "--lang", lang],
                Some(&invalid),
                false,
            );
        }
        for raw in [
            r#"{"objectId":"catalog:Items","objectId":"catalog:Other","roleId":"role:Operator"}"#,
            r#"{"request":{},"request":{}}"#,
            r#"{"request":{"changes":[{"name":"Edit","enabled":false,"\u0065nabled":true}]}}"#,
            r#"{"request":{"changes":[],"changes":[]}}"#,
            r#"{"request":{"changes":[{"name":"Edit","name":"Update","enabled":false}]}}"#,
            r#"{"request":{"unexpected":{"nested":[{"x":1,"x":2}]}}}"#,
        ] {
            let tool = if raw.contains("request") {
                PREVIEW
            } else {
                READ
            };
            let error = invoke_bytes(
                &mut command(&dir.0, tool, lang),
                Some(raw.as_bytes()),
                false,
            );
            assert_eq!(error["error"]["kind"], "invalid_json");
        }
    }
    assert_eq!(source_files(&dir.0), before);
}

#[test]
fn proof_is_required_and_bound_to_pair_source_and_output() {
    let dir = fixture();
    let state = read(&dir.0, "catalog:Items", "en-US");
    let input = request(&state, json!([{"name":"Edit","enabled":false}]));
    let preview = call(&dir.0, &["call", PREVIEW], Some(&input), true);
    let apply = reviewed_apply(&dir.0, &input, &preview);
    let before = source_files(&dir.0);
    for field in ["outputSnapshot", "snapshot"] {
        let mut missing = apply.clone();
        missing["request"].as_object_mut().unwrap().remove(field);
        call(
            &dir.0,
            &["call", APPLY, "--allow-write"],
            Some(&missing),
            false,
        );
    }
    for (field, value) in [
        ("outputSnapshot", json!("wrong")),
        ("snapshot", json!("stale")),
        ("objectId", json!("document:Order")),
        ("roleId", json!("role:Missing")),
        (
            "changes",
            json!([{"name":"Update","enabled":false},{"name":"Edit","enabled":false}]),
        ),
    ] {
        let mut wrong = apply.clone();
        wrong["request"][field] = value;
        call(
            &dir.0,
            &["call", APPLY, "--allow-write"],
            Some(&wrong),
            false,
        );
        assert_eq!(source_files(&dir.0), before);
    }
    let copy = fixture();
    let copy_before = source_files(&copy.0);
    call(
        &copy.0,
        &["call", APPLY, "--allow-write"],
        Some(&apply),
        false,
    );
    assert_eq!(source_files(&copy.0), copy_before);
    // A legitimate edit of the neighboring RLS block invalidates the already reviewed proof.
    let path = dir.0.join(RIGHTS);
    let xml = fs::read_to_string(&path)
        .unwrap()
        .replace("ГДЕ ИСТИНА", "ГДЕ ЛОЖЬ");
    fs::write(&path, &xml).unwrap();
    let externally_changed = source_files(&dir.0);
    let conflict = call(
        &dir.0,
        &["call", APPLY, "--allow-write"],
        Some(&apply),
        false,
    );
    assert_eq!(conflict["error"]["kind"], "property_conflict");
    assert_eq!(source_files(&dir.0), externally_changed);
}

#[test]
fn selected_member_is_preserved_and_a_different_member_cannot_use_the_same_proof() {
    let dir = TestDir::new();
    for name in ["first", "second"] {
        let root = dir.0.join(name);
        write_fixture(&root);
        fs::write(
            root.join("eska.toml"),
            format!("[project]\nname='{name}'\ntype='configuration'\n"),
        )
        .unwrap();
    }
    fs::write(
        dir.0.join("eska.toml"),
        "[workspace]\n[workspace.members.first]\nconfiguration='first'\n[workspace.members.second]\nconfiguration='second'\n",
    )
    .unwrap();
    let first = dir.0.join("first");
    let second = dir.0.join("second");
    let before = [source_files(&first), source_files(&second)];
    let select = json!({"project":"first","objectId":"catalog:Items","roleId":"role:Operator"});
    let state = call(&dir.0, &["call", READ], Some(&select), true);
    let mut input = request(&state, json!([{"name":"Edit","enabled":false}]));
    input["project"] = select["project"].clone();
    let preview = call(&dir.0, &["call", PREVIEW], Some(&input), true);
    let mut apply = reviewed_apply(&dir.0, &input, &preview);
    assert_eq!(apply["project"], "first");
    apply["project"] = json!("second");
    let error = call(
        &dir.0,
        &["call", APPLY, "--allow-write"],
        Some(&apply),
        false,
    );
    assert_eq!(error["error"]["kind"], "property_conflict");
    assert_eq!([source_files(&first), source_files(&second)], before);
    apply["project"] = select["project"].clone();
    assert_eq!(
        call(
            &dir.0,
            &["call", APPLY, "--allow-write"],
            Some(&apply),
            true
        ),
        preview
    );
    assert_ne!(source_files(&first), before[0]);
    assert_eq!(source_files(&second), before[1]);
}

#[test]
fn an_unreadable_supplier_policy_blocks_a_previously_reviewed_write() {
    let dir = fixture();
    let state = read(&dir.0, "catalog:Items", "en-US");
    let input = request(&state, json!([{"name":"Edit","enabled":false}]));
    let preview = call(&dir.0, &["call", PREVIEW], Some(&input), true);
    let apply = reviewed_apply(&dir.0, &input, &preview);
    fs::create_dir_all(dir.0.join("src/Ext")).unwrap();
    fs::write(
        dir.0.join("src/Ext/ParentConfigurations.bin"),
        [0xff, 0xfe, 0xff],
    )
    .unwrap();
    let before = source_files(&dir.0);
    let current = read(&dir.0, "catalog:Items", "ru-RU");
    assert_eq!(current["result"]["writable"], false);
    assert_eq!(
        current["result"]["discovery"]["requestSchemas"],
        json!({
            "preview":{"not":{}}, "apply":{"not":{}}
        })
    );
    call(
        &dir.0,
        &["call", APPLY, "--allow-write"],
        Some(&apply),
        false,
    );
    assert_eq!(source_files(&dir.0), before);
}

#[cfg(unix)]
#[test]
fn inaccessible_rights_path_preserves_io_failure_instead_of_reporting_absence() {
    let dir = fixture();
    let path = dir.0.join(RIGHTS);
    let ext = path.parent().unwrap();
    fs::rename(ext, ext.with_file_name("Saved")).unwrap();
    // A regular file in the parent path forces ENOTDIR even for privileged users.
    fs::write(ext, b"blocked").unwrap();
    let expected = json!({"schema_version":1,"error":{"kind":"object_io","details":{
        "reason":"NotADirectory","path":{"value":"Roles/Operator/Ext/Rights.xml","encoding":"utf-8"}
    }}});
    assert_source_refusal(&dir.0, &stub_input(false), &stub_input(true), &expected);
}

#[cfg(unix)]
#[test]
fn selected_files_cannot_be_supplied_through_aliases_even_with_identical_bytes() {
    for name in ["src/Catalogs/Items.xml", "src/Roles/Operator.xml", RIGHTS] {
        let dir = fixture();
        let state = read(&dir.0, "catalog:Items", "en-US");
        let input = request(&state, json!([{"name":"Edit","enabled":false}]));
        let preview = call(&dir.0, &["call", PREVIEW], Some(&input), true);
        let apply = reviewed_apply(&dir.0, &input, &preview);
        let path = dir.0.join(name);
        let target = dir.0.join("src/alias.xml");
        fs::rename(&path, &target).unwrap();
        std::os::unix::fs::symlink(&target, &path).unwrap();
        let original = fs::read(&target).unwrap();
        let select = json!({"objectId":"catalog:Items","roleId":"role:Operator"});
        call(&dir.0, &["call", READ], Some(&select), false);
        call(
            &dir.0,
            &["call", APPLY, "--allow-write"],
            Some(&apply),
            false,
        );
        assert_eq!(fs::read(target).unwrap(), original);
        assert!(path.is_symlink());
    }
}

#[test]
fn restricted_and_unknown_enabled_rights_do_not_invite_implicit_grants_or_rls_edits() {
    let dir = fixture();
    let state = read(&dir.0, "document:Order", "en-US");
    let before = source_files(&dir.0);
    assert_eq!(right(&state, "Read")["restricted"], true);
    assert_eq!(right(&state, "Read")["editable"], false);
    let encoded = state.to_string();
    assert!(!encoded.contains("ГДЕ") && !encoded.contains("restrictionByCondition"));
    let view = request(&state, json!([{"name":"View","enabled":true}]));
    let rejected = call(&dir.0, &["call", PREVIEW], Some(&view), false);
    assert_eq!(rejected["error"]["details"]["right"], "View");
    assert_eq!(rejected["error"]["details"]["missing"], json!(["Read"]));
    assert_eq!(
        rejected["error"]["details"]["blockers"],
        json!([{"prerequisite":"Read","state":"restricted"}])
    );
    let restricted = request(&state, json!([{"name":"Read","enabled":false}]));
    call(&dir.0, &["call", PREVIEW], Some(&restricted), false);
    assert_eq!(source_files(&dir.0), before);
    let path = dir.0.join(RIGHTS);
    let xml = fs::read_to_string(&path).unwrap().replace(
        "<name>Catalog.Items</name>",
        "<name>Catalog.Items</name><right><name>FutureEnabled</name><value>true</value></right>",
    );
    fs::write(&path, xml).unwrap();
    let state = read(&dir.0, "catalog:Items", "en-US");
    assert_eq!(state["result"]["discovery"]["unmodeledEnabled"], true);
    assert_eq!(right(&state, "FutureEnabled")["requires"], Value::Null);
    assert_eq!(right(&state, "FutureEnabled")["editable"], false);
    let before = source_files(&dir.0);
    let input = request(
        &state,
        json!([{"name":"Update","enabled":false},{"name":"Edit","enabled":false}]),
    );
    let rejected = call(&dir.0, &["call", PREVIEW], Some(&input), false);
    assert_eq!(
        rejected["error"]["details"]["reason"],
        "role_right_dependencies_unknown"
    );
    assert!(rejected["error"]["details"].get("right").is_none());
    assert_eq!(source_files(&dir.0), before);
}

#[test]
fn no_editable_rows_yield_closed_schemas_even_on_a_writable_source() {
    let dir = fixture();
    let path = dir.0.join(RIGHTS);
    let xml = fs::read_to_string(&path).unwrap().replace(
        "<setForNewObjects>false</setForNewObjects>",
        "<setForNewObjects>true</setForNewObjects>",
    );
    fs::write(&path, &xml).unwrap();
    let state = read(&dir.0, "document:Order", "ru-RU");
    assert_eq!(state["result"]["writable"], true);
    assert_eq!(state["result"]["rights"].as_array().unwrap().len(), 1);
    assert_eq!(right(&state, "Read")["editable"], false);
    assert_eq!(
        state["result"]["discovery"]["requestSchemas"],
        json!({
            "preview":{"not":{}}, "apply":{"not":{}}
        })
    );
    let grant = request(&state, json!([{"name":"View","enabled":true}]));
    call(&dir.0, &["call", PREVIEW], Some(&grant), false);
    assert_eq!(fs::read_to_string(path).unwrap(), xml);
}

#[test]
fn tools_input_limits_and_write_gate_precede_project_or_backend_access() {
    let root = Path::new("not-a-project");
    for lang in ["en-US", "ru-RU"] {
        let error = invoke_bytes(&mut command(root, APPLY, lang), Some(b"broken-json"), false);
        assert_eq!(error["error"]["kind"], "write_flag_required");
        let bytes = vec![b' '; 8 * 1024 * 1024 + 1];
        let error = invoke_bytes(&mut command(root, PREVIEW, lang), Some(&bytes), false);
        assert_eq!(error["error"]["kind"], "input_too_large");
        let oversized = json!({"request":{"padding":"x".repeat(1024 * 1024)}});
        let error = invoke(&mut command(root, PREVIEW, lang), Some(&oversized), false);
        assert_eq!(error["error"]["kind"], "input_too_large");
    }
}

#[cfg(unix)]
fn backend_stub(dir: &TestDir, body: &str) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let stub = dir.0.join("rights-backend");
    fs::write(&stub, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(&stub, fs::Permissions::from_mode(0o700)).unwrap();
    stub
}

#[cfg(unix)]
#[test]
fn new_adapters_send_only_fixed_argv_and_never_retry_an_old_backend() {
    let dir = TestDir::new();
    let stub = backend_stub(
        &dir,
        "printf 'call\\n' >> calls\nprintf '%s\\n' \"$@\" > argv\ncat > stdin\nexit 2",
    );
    for (tool, input, action, write) in [
        (
            READ,
            json!({"objectId":"catalog:Items","roleId":"role:Operator"}),
            "role-rights",
            false,
        ),
        (PREVIEW, stub_input(false), "role-rights-preview", false),
        (APPLY, stub_input(true), "role-rights-apply", true),
    ] {
        let _ = fs::remove_file(dir.0.join("calls"));
        let mut command = command(&dir.0, tool, "en-US");
        command
            .current_dir(&dir.0)
            .env("ESKA_PROJECT_BINARY", &stub);
        if write {
            command.arg("--allow-write");
        }
        invoke(&mut command, Some(&input), false);
        assert_eq!(fs::read_to_string(dir.0.join("calls")).unwrap(), "call\n");
        let argv = fs::read_to_string(dir.0.join("argv")).unwrap();
        let argv: Vec<_> = argv.lines().collect();
        assert!(argv.contains(&action));
        assert!(
            argv.contains(&"--discovery-version=1")
                || argv
                    .windows(2)
                    .any(|pair| pair == ["--discovery-version", "1"])
        );
        assert!(
            argv.contains(&"--format=json")
                || argv.windows(2).any(|pair| pair == ["--format", "json"])
        );
        if tool == READ {
            assert!(
                argv.contains(&"--object=catalog:Items")
                    || argv
                        .windows(2)
                        .any(|pair| pair == ["--object", "catalog:Items"])
            );
            assert!(
                argv.contains(&"--role=role:Operator")
                    || argv
                        .windows(2)
                        .any(|pair| pair == ["--role", "role:Operator"])
            );
        } else {
            assert_eq!(
                fs::read(dir.0.join("stdin")).unwrap(),
                serde_json::to_vec(&input["request"]).unwrap()
            );
        }
    }
}

#[cfg(unix)]
#[test]
fn lost_or_legacy_backend_response_cannot_be_reported_as_success() {
    let dir = TestDir::new();
    for body in [
        "cat >/dev/null",
        "cat >/dev/null\nprintf '%s\\n' '{\"schema_version\":1,\"result\":{\"rights\":[]}}'",
    ] {
        let stub = backend_stub(&dir, body);
        for (tool, write, input) in [
            (
                READ,
                false,
                json!({"objectId":"catalog:Items","roleId":"role:Operator"}),
            ),
            (PREVIEW, false, stub_input(false)),
            (APPLY, true, stub_input(true)),
        ] {
            let mut command = command(&dir.0, tool, "en-US");
            command.env("ESKA_PROJECT_BINARY", &stub);
            if write {
                command.arg("--allow-write");
            }
            let error = invoke(&mut command, Some(&input), false);
            assert_eq!(error["error"]["kind"], "invalid_backend_response");
            assert_eq!(error["error"]["details"]["writeOutcomeUnknown"], write);
        }
    }
}

fn stub_input(apply: bool) -> Value {
    let mut input = json!({"request":{
        "schemaVersion":1,"objectId":"catalog:Items","roleId":"role:Operator",
        "snapshot":"opaque","changes":[{"name":"Edit","enabled":false}]
    }});
    if apply {
        input["request"]["outputSnapshot"] = json!("proof");
    }
    input
}

#[test]
fn readonly_rights_file_disables_both_schemas_and_rejects_an_existing_proof() {
    let dir = fixture();
    let state = read(&dir.0, "catalog:Items", "en-US");
    let input = request(&state, json!([{"name":"Edit","enabled":false}]));
    let preview = call(&dir.0, &["call", PREVIEW], Some(&input), true);
    let apply = reviewed_apply(&dir.0, &input, &preview);
    let path = dir.0.join(RIGHTS);
    let original_permissions = fs::metadata(&path).unwrap().permissions();
    let mut permissions = original_permissions.clone();
    permissions.set_readonly(true);
    fs::set_permissions(&path, permissions).unwrap();
    let state = read(&dir.0, "catalog:Items", "en-US");
    assert_eq!(state["result"]["writable"], false);
    assert_eq!(
        state["result"]["discovery"]["requestSchemas"],
        json!({
            "preview":{"not":{}},"apply":{"not":{}}
        })
    );
    let before = source_files(&dir.0);
    let input = request(&state, json!([{"name":"Edit","enabled":false}]));
    call(&dir.0, &["call", PREVIEW], Some(&input), false);
    call(
        &dir.0,
        &["call", APPLY, "--allow-write"],
        Some(&apply),
        false,
    );
    fs::set_permissions(path, original_permissions).unwrap();
    assert_eq!(source_files(&dir.0), before);
}

#[test]
fn write_gate_returns_while_stdin_remains_open_and_empty() {
    use std::{
        process::Stdio,
        time::{Duration, Instant},
    };
    for lang in ["en-US", "ru-RU"] {
        let mut child = command(Path::new("not-a-project"), APPLY, lang)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take().unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if child.try_wait().unwrap().is_some() {
                break;
            }
            if Instant::now() >= deadline {
                child.kill().unwrap();
                let _ = child.wait();
                panic!("write gate waited for stdin instead of returning immediately");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        drop(stdin);
        let output = child.wait_with_output().unwrap();
        assert_eq!(output.status.code(), Some(1));
        assert_eq!(output.stderr, [] as [u8; 0]);
        let error: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(error["error"]["kind"], "write_flag_required");
    }
}

#[test]
fn main_metadata_route_and_tools_use_the_same_opt_in_json_contract() {
    let dir = fixture();
    let state = read(&dir.0, "catalog:Items", "en-US");
    let input = request(&state, json!([{"name":"Update","enabled":false}]));
    let before = source_files(&dir.0);
    for lang in ["en-US", "ru-RU"] {
        let mut direct = Command::new(env!("CARGO_BIN_EXE_eska"));
        direct
            .env("ESKA_PROJECT_BINARY", project_binary())
            .arg("--project-dir")
            .arg(&dir.0)
            .args([
                "--lang",
                lang,
                "metadata",
                "role-rights",
                "--object",
                "catalog:Items",
                "--role",
                "role:Operator",
                "--discovery-version",
                "1",
                "--format",
                "json",
            ]);
        assert_eq!(invoke(&mut direct, None, true), state);
        let mut direct = Command::new(env!("CARGO_BIN_EXE_eska"));
        direct
            .env("ESKA_PROJECT_BINARY", project_binary())
            .arg("--project-dir")
            .arg(&dir.0)
            .args([
                "--lang",
                lang,
                "metadata",
                "role-rights-preview",
                "-",
                "--discovery-version",
                "1",
                "--format",
                "json",
            ]);
        assert_eq!(
            invoke(&mut direct, Some(&input["request"]), false),
            call(
                &dir.0,
                &["call", PREVIEW, "--lang", lang],
                Some(&input),
                false
            )
        );
    }
    assert_eq!(source_files(&dir.0), before);
}

#[test]
fn byte_limits_accept_the_exact_boundary_and_reject_one_byte_more() {
    let root = Path::new("not-a-project");
    for lang in ["en-US", "ru-RU"] {
        let exact_outer = vec![b' '; 8 * 1024 * 1024];
        let error = invoke_bytes(&mut command(root, PREVIEW, lang), Some(&exact_outer), false);
        assert_eq!(error["error"]["kind"], "invalid_json");
        let mut inner = json!({"padding":""});
        let overhead = serde_json::to_vec(&inner).unwrap().len();
        inner["padding"] = json!("x".repeat(1024 * 1024 - overhead));
        let input = json!({"request":inner});
        let error = invoke(&mut command(root, PREVIEW, lang), Some(&input), false);
        assert_eq!(error["error"]["kind"], "invalid_request");
        let mut over = input;
        let padding = over["request"]["padding"].as_str().unwrap().to_owned() + "x";
        over["request"]["padding"] = json!(padding);
        let error = invoke(&mut command(root, PREVIEW, lang), Some(&over), false);
        assert_eq!(error["error"]["kind"], "input_too_large");
    }
}

#[test]
fn new_workflow_outcomes_never_retry_and_unknown_write_takes_priority() {
    let list = call(Path::new("not-a-project"), &["list"], None, true);
    for (tool, write) in [(READ, false), (PREVIEW, false), (APPLY, true)] {
        let descriptor = list["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|descriptor| descriptor["name"] == tool)
            .unwrap();
        let outcomes = &descriptor["outcomes"];
        assert_eq!(outcomes["automaticRetry"], false);
        let outcome = |response: &Value| {
            outcomes["errors"]
                .as_array()
                .unwrap()
                .iter()
                .find(|rule| {
                    rule["when"]
                        .as_object()
                        .unwrap()
                        .iter()
                        .all(|(pointer, expected)| response.pointer(pointer) == Some(expected))
                })
                .unwrap_or_else(|| &outcomes["fallback"])
                .clone()
        };
        let schema = &descriptor["errorSchema"]["properties"]["error"];
        let details = &schema["oneOf"][0]["properties"]["details"];
        assert_eq!(details["type"], "object");
        assert_ne!(details["additionalProperties"], false);
        assert_eq!(
            schema["allOf"][0]["if"]["properties"]["details"]["properties"]["reason"]["const"],
            "role_right_dependencies"
        );
        for reason in [
            "unsupported_role_rights",
            "role_rights_source_missing",
            "role_rights_descriptor_version_mismatch",
            "role_rights_source_version_mismatch",
        ] {
            let failure = source_failure(reason);
            assert_eq!(outcome(&failure)["nextAction"], "stop");
            assert_eq!(
                outcome(&failure)["writeOutcome"],
                if write { "rejected" } else { "notWritten" }
            );
        }
        let unknown = json!({"schema_version":1,"error":{
            "kind":"property_conflict","details":{"writeOutcomeUnknown":true}
        }});
        assert_eq!(
            outcome(&unknown)["writeOutcome"],
            if write { "unknown" } else { "notWritten" }
        );
        assert_eq!(
            outcome(&unknown)["nextAction"],
            if write {
                "inspectState"
            } else {
                "refreshAndReview"
            }
        );
        for response in [
            Value::Null,
            json!({"error":{"kind":"future_error","details":{}}}),
        ] {
            assert_eq!(
                outcome(&response)["writeOutcome"],
                if write { "unknown" } else { "notWritten" }
            );
            assert_eq!(
                outcome(&response)["nextAction"],
                if write { "inspectState" } else { "stop" }
            );
        }
    }
}

#[cfg(unix)]
fn stub_response(
    dir: &TestDir,
    tool: &str,
    input: &Value,
    raw: &str,
    backend_success: bool,
    success: bool,
) -> Value {
    let status = i32::from(!backend_success);
    let stub = backend_stub(
        dir,
        &format!(
            "printf 'call\\n' >> \"$0.calls\"\nprintf '%s\\n' \"$@\" > \"$0.argv\"\ncat > \"$0.stdin\"\ncat \"$0.response\"\nexit {status}"
        ),
    );
    let response = stub.with_file_name("rights-backend.response");
    fs::write(response, raw).unwrap();
    let calls = stub.with_file_name("rights-backend.calls");
    let _ = fs::remove_file(&calls);
    let mut command = command(&dir.0, tool, "en-US");
    command.env("ESKA_PROJECT_BINARY", &stub);
    if tool == APPLY {
        command.arg("--allow-write");
    }
    let reply = invoke(&mut command, Some(input), success);
    assert_eq!(fs::read_to_string(calls).unwrap(), "call\n");
    reply
}

#[cfg(unix)]
fn examples() -> Value {
    let contract: Value = serde_json::from_str(include_str!(
        "../fixtures/role-rights-discovery/contract.json"
    ))
    .unwrap();
    contract["examples"].clone()
}

#[cfg(unix)]
fn assert_bad_response(
    dir: &TestDir,
    tool: &str,
    input: &Value,
    response: &Value,
    backend_success: bool,
) {
    let raw = serde_json::to_string(response).unwrap();
    let error = stub_response(dir, tool, input, &raw, backend_success, false);
    assert_eq!(error["error"]["kind"], "invalid_backend_response");
    assert_eq!(
        error["error"]["details"]["writeOutcomeUnknown"],
        tool == APPLY
    );
}

#[cfg(unix)]
#[test]
fn backend_discovery_requires_complete_schemas_bound_to_the_returned_pair_and_snapshot() {
    let dir = TestDir::new();
    let example = examples();
    let input = &example["readInput"];
    let valid = &example["readResponse"];
    assert_eq!(
        stub_response(
            &dir,
            READ,
            input,
            &serde_json::to_string(valid).unwrap(),
            true,
            true
        ),
        *valid
    );
    for pointer in [
        "/result/discovery/requestSchemas",
        "/result/discovery/requestSchemas/preview",
        "/result/discovery/requestSchemas/apply",
        "/result/discovery/requestSchemas/preview/properties/snapshot/const",
        "/result/discovery/requestSchemas/apply/properties/objectId/const",
        "/result/discovery/requestSchemas/apply/properties/roleId/const",
    ] {
        let mut malformed = valid.clone();
        let (parent, key) = pointer.rsplit_once('/').unwrap();
        malformed
            .pointer_mut(parent)
            .unwrap()
            .as_object_mut()
            .unwrap()
            .remove(key);
        assert_bad_response(&dir, READ, input, &malformed, true);
    }
    for (pointer, value) in [
        ("/result/snapshot", json!("different-state")),
        ("/result/objectId", json!("document:Order")),
        ("/result/scope", json!("configuration")),
        ("/result/discovery/version", json!(2)),
        (
            "/result/discovery/requestSchemas/preview/properties/snapshot/const",
            json!("foreign-state"),
        ),
        (
            "/result/discovery/requestSchemas/apply/properties/roleId/const",
            json!("role:Other"),
        ),
        (
            "/result/discovery/requestSchemas/preview/additionalProperties",
            json!(true),
        ),
        (
            "/result/discovery/requestSchemas/apply/required",
            json!(["schemaVersion"]),
        ),
    ] {
        let mut malformed = valid.clone();
        *malformed.pointer_mut(pointer).unwrap() = value;
        assert_bad_response(&dir, READ, input, &malformed, true);
    }
}

#[cfg(unix)]
#[test]
fn malformed_dependency_details_and_duplicate_backend_json_keys_are_rejected() {
    let dir = TestDir::new();
    let example = examples();
    let input = &example["rejectedInput"];
    let valid = &example["rejectedResponse"];
    assert_eq!(
        stub_response(
            &dir,
            PREVIEW,
            input,
            &serde_json::to_string(valid).unwrap(),
            false,
            false
        ),
        *valid
    );
    for (pointer, value) in [
        ("/error/kind", json!("property_invalid")),
        ("/error/details/field", json!("condition")),
        ("/error/details/right", json!("")),
        ("/error/details/missing", json!([])),
        ("/error/details/missing", json!(["Update", "Update"])),
        ("/error/details/blockers", json!([])),
        ("/error/details/blockers/0/prerequisite", json!("Read")),
        ("/error/details/blockers/0/state", json!("invented")),
    ] {
        let mut malformed = valid.clone();
        *malformed.pointer_mut(pointer).unwrap() = value;
        assert_bad_response(&dir, PREVIEW, input, &malformed, false);
    }
    let mut malformed = valid.clone();
    malformed["error"]["details"]
        .as_object_mut()
        .unwrap()
        .remove("blockers");
    assert_bad_response(&dir, PREVIEW, input, &malformed, false);
    let mut malformed = valid.clone();
    malformed["error"]["details"]["writeOutcomeUnknown"] = json!("true");
    assert_bad_response(&dir, PREVIEW, input, &malformed, false);
    for raw in [
        r#"{"schema_version":1,"schema_version":1,"error":{"kind":"future_error","details":{}}}"#,
        r#"{"schema_version":1,"error":{"kind":"future_error","details":{"x":1,"x":2}}}"#,
        r#"{"schema_version":1,"error":{"kind":"future_error","details":{"nested":[{"x":1,"\u0078":2}]}}}"#,
    ] {
        for tool in [PREVIEW, APPLY] {
            let input = stub_input(tool == APPLY);
            let error = stub_response(&dir, tool, &input, raw, false, false);
            assert_eq!(error["error"]["kind"], "invalid_backend_response");
            assert_eq!(
                error["error"]["details"]["writeOutcomeUnknown"],
                tool == APPLY
            );
        }
    }
}

#[cfg(unix)]
#[test]
fn backend_edit_responses_cannot_substitute_delta_path_source_or_apply_proof() {
    let dir = TestDir::new();
    let example = examples();
    for (tool, input_key, response_key) in [
        (PREVIEW, "previewInput", "previewResponse"),
        (APPLY, "applyInput", "applyResponse"),
    ] {
        let input = &example[input_key];
        let valid = &example[response_key];
        assert_eq!(
            stub_response(
                &dir,
                tool,
                input,
                &serde_json::to_string(valid).unwrap(),
                true,
                true
            ),
            *valid
        );
        for (pointer, value) in [
            ("/result/snapshot", json!("foreign-source")),
            ("/result/outputSnapshot", json!("")),
            ("/result/changed", json!(false)),
            ("/result/paths", json!([])),
            ("/result/paths", json!(["Roles/Other/Ext/Rights.xml"])),
            ("/result/paths", json!(["Roles/Operator/Ext/Other.xml"])),
            ("/result/paths", json!(["../Roles/Operator/Ext/Rights.xml"])),
            (
                "/result/paths",
                json!([
                    "Roles/Operator/Ext/Rights.xml",
                    "Roles/Other/Ext/Rights.xml"
                ]),
            ),
            ("/result/changes", json!([])),
            ("/result/changes/0/name", json!("Read")),
            ("/result/changes/0/after", json!(true)),
            ("/result/changes/0/before", json!(false)),
        ] {
            let mut malformed = valid.clone();
            *malformed.pointer_mut(pointer).unwrap() = value;
            assert_bad_response(&dir, tool, input, &malformed, true);
        }
        let mut duplicate = valid.clone();
        let row = duplicate["result"]["changes"][0].clone();
        duplicate["result"]["changes"]
            .as_array_mut()
            .unwrap()
            .push(row);
        assert_bad_response(&dir, tool, input, &duplicate, true);
        if tool == APPLY {
            let mut wrong = valid.clone();
            wrong["result"]["outputSnapshot"] = json!("foreign-result-proof");
            assert_bad_response(&dir, tool, input, &wrong, true);
        }
    }
}

#[cfg(unix)]
#[test]
fn explicit_unknown_write_outcome_is_preserved_without_retry_and_project_selection_is_forwarded() {
    let dir = TestDir::new();
    let mut input = stub_input(true);
    input["project"] = json!("MemberOne");
    let response = json!({"schema_version":1,"error":{
        "kind":"property_conflict","details":{"writeOutcomeUnknown":true}
    }});
    assert_eq!(
        stub_response(
            &dir,
            APPLY,
            &input,
            &serde_json::to_string(&response).unwrap(),
            false,
            false
        ),
        response
    );
    let argv = fs::read_to_string(dir.0.join("rights-backend.argv")).unwrap();
    assert!(argv.lines().any(|arg| arg == "--project=MemberOne"));
    let location = format!("--project-dir={}", dir.0.display());
    assert!(argv.lines().any(|arg| arg == location));
    let expected = serde_json::to_vec(&input["request"]).unwrap();
    assert_eq!(
        fs::read(dir.0.join("rights-backend.stdin")).unwrap(),
        expected
    );
}

fn legacy_metadata(
    cli: &Path,
    backend: &Path,
    root: &Path,
    lang: &str,
    input: Option<&Value>,
) -> std::process::Output {
    let mut command = Command::new(cli);
    command
        .current_dir(root)
        .env("ESKA_PROJECT_BINARY", backend)
        .arg("--project-dir")
        .arg(root)
        .args(["--lang", lang, "metadata"]);
    if let Some(body) = input {
        let path = root.join("legacy-request.json");
        fs::write(&path, serde_json::to_vec(body).unwrap()).unwrap();
        command.args(["role-rights-preview", "-"]);
        command.stdin(fs::File::open(path).unwrap());
    } else {
        command.args([
            "role-rights",
            "--object",
            "catalog:Items",
            "--role",
            "role:Operator",
        ]);
    }
    command.arg("--format=json").output().unwrap()
}

fn assert_legacy_pair(cli: &Path, backend: &Path, root: &Path, expected: &[u8]) {
    for lang in ["en-US", "ru-RU"] {
        let read = legacy_metadata(cli, backend, root, lang, None);
        assert_eq!(read.status.code(), Some(0));
        assert_eq!(read.stderr, [] as [u8; 0]);
        assert_eq!(read.stdout, expected);
        let state: Value = serde_json::from_slice(&read.stdout).unwrap();
        // Legacy reads carry selectors on the rows, not on the result envelope.
        let input = json!({
            "schemaVersion":1,"objectId":"catalog:Items","roleId":"role:Operator",
            "snapshot":state["result"]["snapshot"],"changes":[{"name":"Update","enabled":false}]
        });
        let error = legacy_metadata(cli, backend, root, lang, Some(&input));
        assert_eq!(error.status.code(), Some(1));
        assert_eq!(error.stderr, [] as [u8; 0]);
        assert_eq!(
            error.stdout,
            b"{\"error\":{\"details\":{\"field\":\"rights\",\"reason\":\"role_right_dependencies\"},\"kind\":\"object_invalid\"},\"schema_version\":1}\n"
        );
    }
}

#[test]
fn no_flag_cli_forwards_legacy_backend_bytes_including_the_short_error() {
    let dir = fixture();
    let before = source_files(&dir.0);
    let cli = Path::new(env!("CARGO_BIN_EXE_eska"));
    let backend = project_binary();
    let read = legacy_metadata(&backend, &backend, &dir.0, "en-US", None);
    assert!(read.status.success());
    assert_legacy_pair(cli, &backend, &dir.0, &read.stdout);
    assert_eq!(source_files(&dir.0), before);
}

#[test]
#[ignore = "requires the two independently verified baseline binaries from the discovery audit"]
fn legacy_binary_matrix_preserves_bytes_and_cannot_downgrade_new_tools() {
    let old_cli = std::path::PathBuf::from(std::env::var_os("ESKA_BASELINE_CLI").unwrap());
    let old_backend = std::path::PathBuf::from(std::env::var_os("ESKA_BASELINE_PROJECT").unwrap());
    let cli = Path::new(env!("CARGO_BIN_EXE_eska"));
    let backend = project_binary();
    let dir = fixture();
    let before = source_files(&dir.0);
    let old = legacy_metadata(&old_cli, &old_backend, &dir.0, "en-US", None);
    assert!(old.status.success() && old.stderr.is_empty());
    for (client, project) in [
        (old_cli.as_path(), old_backend.as_path()),
        (old_cli.as_path(), backend.as_path()),
        (cli, old_backend.as_path()),
        (cli, backend.as_path()),
    ] {
        assert_legacy_pair(client, project, &dir.0, &old.stdout);
    }
    let mut list = Command::new(&old_cli);
    list.current_dir(&dir.0)
        .env("ESKA_PROJECT_BINARY", &backend)
        .args(["tools", "list"]);
    let output = list.output().unwrap();
    assert!(output.status.success() && output.stderr.is_empty());
    assert_eq!(
        output.stdout,
        include_bytes!("../fixtures/role-rights-discovery/legacy-tools.json").as_slice()
    );
    let read_input = json!({"objectId":"catalog:Items","roleId":"role:Operator"});
    let state = read(&dir.0, "catalog:Items", "en-US");
    let input = request(&state, json!([{"name":"Edit","enabled":false}]));
    let preview = call(&dir.0, &["call", PREVIEW], Some(&input), true);
    let reviewed = reviewed_apply(&dir.0, &input, &preview);
    for lang in ["en-US", "ru-RU"] {
        for (tool, body) in [(READ, &read_input), (PREVIEW, &input), (APPLY, &reviewed)] {
            let mut client = command(&dir.0, tool, lang);
            client.env("ESKA_PROJECT_BINARY", &old_backend);
            if tool == APPLY {
                client.arg("--allow-write");
            }
            let error = invoke(&mut client, Some(body), false);
            assert!(error.get("result").is_none());
            assert_eq!(source_files(&dir.0), before);
        }
    }
}
