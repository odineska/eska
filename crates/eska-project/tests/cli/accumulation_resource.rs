use super::{TestDir, fs, json, json_output};

#[path = "../../../../tests/fixtures/accumulation-resource/mod.rs"]
mod sample;

#[path = "../../../../tests/fixtures/accumulation-resource/insertion.rs"]
mod insertion;

const SCHEMA: &[&str] = &["create-schema", "--owner", sample::OWNER];
const PREVIEW: &[&str] = &[
    "add",
    "--input",
    "-",
    "--dry-run",
    "--no-input",
    "--format",
    "json",
];
const APPLY: &[&str] = &["add", "--plan", "-", "--no-input", "--format", "json"];

fn fixture(register_type: &str, owner_lock: &str) -> TestDir {
    let root = TestDir::new();
    sample::populate(&root.0, register_type, owner_lock);
    root
}

#[test]
fn accumulation_resource_discovery_direct_preview_and_apply_share_exact_profile() {
    for (register_type, owner_lock) in sample::PROFILES {
        check_creation(register_type, owner_lock);
    }
}

fn check_creation(register_type: &str, owner_lock: &str) {
    let root = fixture(register_type, owner_lock);
    let owner = root.0.join(sample::TARGET);
    let before = fs::read_to_string(&owner).unwrap();
    let config = fs::read(root.0.join("src/Configuration.xml")).unwrap();
    let recorder = fs::read(root.0.join("src/Documents/Recorder.xml")).unwrap();
    let schema = json_output(&root, "en", SCHEMA, None, true);
    assert_eq!(schema, json_output(&root, "ru", SCHEMA, None, true));
    assert_eq!(schema["result"]["writable"], true);
    assert_eq!(schema["result"]["references"], json!([]));
    assert_eq!(
        schema["result"]["capabilities"]["numberQualifiers"],
        json!([{"digits":15,"fractionDigits":2,"nonNegative":false}])
    );
    let all = json_output(
        &root,
        "en",
        &["create-schema", "--owner", sample::OWNER, "--all-kinds"],
        None,
        true,
    );
    assert_eq!(
        all,
        json_output(
            &root,
            "ru",
            &["create-schema", "--owner", sample::OWNER, "--all-kinds"],
            None,
            true
        )
    );
    assert_eq!(all["result"]["availableKinds"], json!(["resource"]));
    assert_eq!(all["result"]["kindOptions"].as_array().unwrap().len(), 2);
    assert_eq!(all["result"]["kindOptions"][1]["value"], "dimension");
    assert_eq!(all["result"]["kindOptions"][1]["writable"], false);
    let types = &all["result"]["typeSets"][0]["capabilities"];
    assert_eq!(types["allowedLength"], json!([]));
    assert_eq!(types["dateFractions"], json!([]));
    assert_eq!(types["allowedSign"].as_array().unwrap().len(), 1);
    assert_eq!(types["allowedSign"][0]["value"], false);
    assert_eq!(
        types["limits"],
        json!({"nameUtf16Max":80, "numberDigitsMin":15, "numberDigitsMax":15})
    );
    assert!(all["result"]["fieldCaptions"].get("length").is_none());
    assert_eq!(all["result"]["snapshot"], schema["result"]["snapshot"]);
    let direct = json_output(
        &root,
        "ru",
        &[
            "add",
            "resource",
            "--owner",
            sample::OWNER,
            "--name",
            "NewAmount",
            "--type",
            "number",
            "--digits",
            "15",
            "--fraction-digits",
            "2",
            "--dry-run",
            "--no-input",
            "--format",
            "json",
        ],
        None,
        true,
    );
    let request = sample::request(&schema["result"]["snapshot"]);
    let plan = json_output(&root, "en", PREVIEW, Some(&request), true);
    assert_eq!(
        direct["result"]["prepared"]["request"],
        plan["result"]["prepared"]["request"]
    );
    assert_eq!(fs::read_to_string(&owner).unwrap(), before);
    json_output(&root, "ru", APPLY, Some(&plan), true);
    let after = fs::read_to_string(&owner).unwrap();
    insertion::assert_insertion(
        &before,
        &after,
        plan["result"]["prepared"]["identity"]["uuid"]
            .as_str()
            .unwrap(),
    );
    let replay = json_output(&root, "en", APPLY, Some(&plan), false);
    assert_eq!(replay["error"]["kind"], "property_conflict");
    assert_eq!(fs::read_to_string(&owner).unwrap(), after);
    assert_eq!(
        fs::read(root.0.join("src/Configuration.xml")).unwrap(),
        config
    );
    assert_eq!(
        fs::read(root.0.join("src/Documents/Recorder.xml")).unwrap(),
        recorder
    );
}

#[test]
fn accumulation_resource_uses_schema_default_after_last_resource_before_attributes() {
    let root = fixture("Turnovers", "Managed");
    let path = root.0.join(sample::TARGET);
    let before = fs::read_to_string(&path).unwrap().replace("<Dimension ", concat!(
        r#"<Resource uuid="11111111-1111-4111-8111-000000000006"><Properties><Name>Second</Name>"#,
        "<Type><v8:Type>xs:decimal</v8:Type></Type></Properties></Resource>",
        r#"<Attribute uuid="11111111-1111-4111-8111-000000000007"><Properties><Name>Note</Name>"#,
        "<Type><v8:Type>xs:string</v8:Type></Type></Properties></Attribute><Dimension "
    ));
    fs::write(&path, &before).unwrap();
    let plan = json_output(
        &root,
        "en",
        &[
            "add",
            "resource",
            "--owner",
            sample::OWNER,
            "--name",
            "NewAmount",
            "--type",
            "number",
            "--dry-run",
            "--no-input",
            "--format",
            "json",
        ],
        None,
        true,
    );
    let result = json_output(&root, "ru", APPLY, Some(&plan), true);
    let after = fs::read_to_string(&path).unwrap();
    insertion::assert_insertion(&before, &after, result["result"]["uuid"].as_str().unwrap());
    assert!(after.find("<Name>Second</Name>") < after.find("<Name>NewAmount</Name>"));
    assert!(after.find("<Name>NewAmount</Name>") < after.find("<Name>Note</Name>"));
}

#[test]
fn accumulation_resource_rejects_request_bypasses_and_stale_or_forged_plans_without_writing() {
    for (register_type, owner_lock) in sample::PROFILES {
        check_invalid_requests(register_type, owner_lock);
    }
}

fn check_invalid_requests(register_type: &str, owner_lock: &str) {
    let root = fixture(register_type, owner_lock);
    let owner = root.0.join(sample::TARGET);
    let before = fs::read_to_string(&owner).unwrap();
    let schema = json_output(&root, "en", SCHEMA, None, true);
    let request = sample::request(&schema["result"]["snapshot"]);
    let plan = json_output(&root, "en", PREVIEW, Some(&request), true);
    for (key, value) in [
        ("kind", json!("dimension")),
        ("kind", json!("attribute")),
        (
            "types",
            json!([{"kind":"number","digits":15,"fractionDigits":3,"nonNegative":false}]),
        ),
        (
            "types",
            json!([{"kind":"number","digits":15,"fractionDigits":2,"nonNegative":true}]),
        ),
        ("types", json!([{"kind":"boolean"}])),
        (
            "types",
            json!([{"kind":"number","digits":15,"fractionDigits":2,"nonNegative":false},{"kind":"boolean"}]),
        ),
        (
            "types",
            json!([{"kind":"reference","object":"document:Recorder"}]),
        ),
        ("indexing", json!("DontIndex")),
        ("fillChecking", json!("ShowError")),
        ("name", json!("ProbeKey")),
        ("name", json!("Регистратор")),
    ] {
        let mut invalid = request.clone();
        invalid["request"][key] = value;
        json_output(&root, "ru", PREVIEW, Some(&invalid), false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
    }
    let mut forged = plan.clone();
    forged["result"]["snapshot"] = json!("0".repeat(64));
    json_output(&root, "en", APPLY, Some(&forged), false);
    let mut forged = plan.clone();
    forged["result"]["prepared"]["request"]["types"][0]["digits"] = json!(10);
    json_output(&root, "en", APPLY, Some(&forged), false);
    let permissions = fs::metadata(&owner).unwrap().permissions();
    let mut readonly = permissions.clone();
    readonly.set_readonly(true);
    fs::set_permissions(&owner, readonly).unwrap();
    let blocked = json_output(&root, "ru", SCHEMA, None, true);
    assert_eq!(blocked["result"]["writable"], false);
    json_output(&root, "en", APPLY, Some(&plan), false);
    fs::set_permissions(&owner, permissions).unwrap();
    assert_eq!(fs::read_to_string(&owner).unwrap(), before);
    let changed = format!("{before}<!-- stale -->");
    fs::write(&owner, &changed).unwrap();
    json_output(&root, "ru", APPLY, Some(&plan), false);
    assert_eq!(fs::read_to_string(&owner).unwrap(), changed);
}

#[test]
fn accumulation_resource_rejects_stale_plans_between_supported_profiles() {
    let root = fixture("Turnovers", "Managed");
    let owner = root.0.join(sample::TARGET);
    let before = fs::read_to_string(&owner).unwrap();
    let schema = json_output(&root, "en", SCHEMA, None, true);
    let request = sample::request(&schema["result"]["snapshot"]);
    let plan = json_output(&root, "en", PREVIEW, Some(&request), true);
    for changed in [
        before.replace(">Turnovers</RegisterType>", ">Balance</RegisterType>"),
        before.replace(
            ">Managed</DataLockControlMode>",
            ">Automatic</DataLockControlMode>",
        ),
    ] {
        fs::write(&owner, &changed).unwrap();
        let current = json_output(&root, "ru", SCHEMA, None, true);
        assert_eq!(current["result"]["writable"], true);
        assert_ne!(current["result"]["snapshot"], schema["result"]["snapshot"]);
        let stale = json_output(&root, "en", PREVIEW, Some(&request), false);
        assert_eq!(stale["error"]["kind"], "property_conflict");
        let rejected = json_output(&root, "ru", APPLY, Some(&plan), false);
        assert_eq!(rejected["error"]["kind"], "property_conflict");
        assert_eq!(fs::read_to_string(&owner).unwrap(), changed);
    }
}

#[test]
fn accumulation_resource_rechecks_owner_root_and_recorder_before_apply() {
    for (register_type, owner_lock) in sample::PROFILES {
        check_profile_dependencies(register_type, owner_lock);
    }
}

fn check_profile_dependencies(register_type: &str, owner_lock: &str) {
    let root = fixture(register_type, owner_lock);
    let owner = root.0.join(sample::TARGET);
    let before = fs::read_to_string(&owner).unwrap();
    let schema = json_output(&root, "en", SCHEMA, None, true);
    let request = sample::request(&schema["result"]["snapshot"]);
    let plan = json_output(&root, "en", PREVIEW, Some(&request), true);
    sample::with_direct_markers(&root.0, || {
        let blocked = json_output(&root, "ru", SCHEMA, None, true);
        assert_eq!(blocked["result"]["writable"], false);
        let current = sample::request(&blocked["result"]["snapshot"]);
        let error = json_output(&root, "en", PREVIEW, Some(&current), false);
        assert_eq!(error["error"]["kind"], "property_read_only");
        let stale = json_output(&root, "ru", APPLY, Some(&plan), false);
        assert_eq!(stale["error"]["kind"], "property_read_only");
    });
    for (relative, from, to) in [
        (
            sample::TARGET,
            "<RegisterType>",
            "<ObjectBelonging>Adopted</ObjectBelonging><RegisterType>",
        ),
        (
            sample::TARGET,
            "<EnableTotalsSplitting>true</EnableTotalsSplitting>",
            "",
        ),
        (
            sample::TARGET,
            ">true</EnableTotalsSplitting>",
            ">false</EnableTotalsSplitting>",
        ),
        (
            sample::TARGET,
            ">DontUse</FullTextSearch>",
            ">Use</FullTextSearch>",
        ),
        (sample::TARGET, "version=\"2.20\"", "version=\"2.22\""),
        (
            "src/Configuration.xml",
            ">Managed</DataLockControlMode>",
            ">Automatic</DataLockControlMode>",
        ),
        (
            "src/Configuration.xml",
            ">Managed</DataLockControlMode>",
            ">ManagedAndAutomatic</DataLockControlMode>",
        ),
        (
            "src/Configuration.xml",
            "version=\"2.20\"",
            "version=\"2.22\"",
        ),
        (
            "src/Configuration.xml",
            "version=\"2.20\"",
            "version=\"2.21\"",
        ),
        (
            "src/Documents/Recorder.xml",
            ">Allow</Posting>",
            ">Deny</Posting>",
        ),
    ] {
        let path = root.0.join(relative);
        let original = fs::read_to_string(&path).unwrap();
        let changed = original.replace(from, to);
        assert_ne!(original, changed);
        fs::write(&path, &changed).unwrap();
        let mut args = SCHEMA.to_vec();
        args.push("--all-kinds");
        let blocked = json_output(&root, "ru", &args, None, true);
        assert_eq!(blocked["result"]["availableKinds"], json!([]));
        assert_eq!(blocked["result"]["kindOptions"][0]["writable"], false);
        let current = sample::request(&blocked["result"]["snapshot"]);
        let denied = json_output(&root, "en", PREVIEW, Some(&current), false);
        assert_eq!(
            denied["error"]["kind"], "property_read_only",
            "{relative}: {to}"
        );
        if current != request {
            json_output(&root, "en", PREVIEW, Some(&request), false);
        }
        json_output(&root, "ru", APPLY, Some(&plan), false);
        assert_eq!(fs::read_to_string(&path).unwrap(), changed);
        fs::write(&path, original).unwrap();
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
    }
}

#[test]
fn accumulation_resource_ignores_foreign_markers_and_uses_the_next_owned_recorder() {
    let root = fixture("Balance", "Automatic");
    let config = root.0.join("src/Configuration.xml");
    let recorder = root.0.join("src/Documents/Recorder.xml");
    let owner = root.0.join(sample::TARGET);
    let vendor = concat!(
        r#"<ObjectBelonging xmlns="urn:vendor">Adopted</ObjectBelonging>"#,
        r#"<ExtendedConfigurationObject xmlns="urn:vendor"/>"#,
    );
    for path in [&owner, &config, &recorder] {
        let xml = fs::read_to_string(path).unwrap();
        let marked = xml.replacen("<Properties>", &format!("{vendor}<Properties>{vendor}"), 1);
        fs::write(path, marked).unwrap();
    }
    let schema = json_output(&root, "en", SCHEMA, None, true);
    assert_eq!(schema["result"]["writable"], true);
    let request = sample::request(&schema["result"]["snapshot"]);
    let plan = json_output(&root, "ru", PREVIEW, Some(&request), true);
    let first = fs::read_to_string(&recorder)
        .unwrap()
        .replace(">Recorder<", ">Other<")
        .replace("-000000000002", "-000000000008")
        .replace("<Properties>", "<ExtendedConfigurationObject/><Properties>");
    fs::write(root.0.join("src/Documents/Other.xml"), first).unwrap();
    let declarations = fs::read_to_string(&config).unwrap().replace(
        "<Document>Recorder",
        "<Document>Other</Document><Document>Recorder",
    );
    fs::write(config, declarations).unwrap();
    let before = fs::read_to_string(&owner).unwrap();
    let result = json_output(&root, "en", APPLY, Some(&plan), true);
    assert_eq!(
        result["result"]["uuid"],
        plan["result"]["prepared"]["identity"]["uuid"]
    );
    insertion::assert_insertion(
        &before,
        &fs::read_to_string(owner).unwrap(),
        result["result"]["uuid"].as_str().unwrap(),
    );
}

#[test]
fn accumulation_resource_rejects_a_consistent_extension_descriptor() {
    let root = fixture("Turnovers", "Managed");
    let config = root.0.join("src/Configuration.xml");
    let before = fs::read(root.0.join(sample::TARGET)).unwrap();
    let schema = json_output(&root, "en", SCHEMA, None, true);
    let request = sample::request(&schema["result"]["snapshot"]);
    let plan = json_output(&root, "en", PREVIEW, Some(&request), true);
    fs::write(root.0.join("eska.toml"), "[project]\ntype='extension'\n").unwrap();
    let extension = fs::read_to_string(&config).unwrap().replace(
        "<Properties>",
        "<Properties><ConfigurationExtensionPurpose>Customization</ConfigurationExtensionPurpose>",
    );
    fs::write(config, extension).unwrap();
    json_output(&root, "ru", SCHEMA, None, false);
    json_output(&root, "en", APPLY, Some(&plan), false);
    assert_eq!(fs::read(root.0.join(sample::TARGET)).unwrap(), before);
}
