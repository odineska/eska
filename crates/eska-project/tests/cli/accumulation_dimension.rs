use super::{TestDir, Value, fs, json, json_output, output};
#[path = "../../../../tests/fixtures/accumulation-dimension/mod.rs"]
mod sample;
use sample::{CATALOG, CONFIG, ONE, OWNER, REGISTER, TARGET, TWO, assert_files, populate, request};

const SINGLE: &[&str] = &["create-schema", "--owner", OWNER, "--kind", "dimension"];
const ALL: &[&str] = &["create-schema", "--owner", OWNER, "--all-kinds"];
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

fn fixture() -> TestDir {
    let stand = TestDir::new();
    populate(&stand.0);
    stand
}

fn plan(stand: &TestDir) -> Value {
    let schema = json_output(stand, "en", SINGLE, None, true);
    json_output(
        stand,
        "ru",
        PREVIEW,
        Some(&request(&schema["result"]["snapshot"])),
        true,
    )
}

#[test]
fn accumulation_dimension_schema_preview_and_exact_native_bytes() {
    let stand = fixture();
    let single = json_output(&stand, "en", SINGLE, None, true);
    assert_eq!(single, json_output(&stand, "ru", SINGLE, None, true));
    let all = json_output(&stand, "ru", ALL, None, true);
    assert_eq!(all, json_output(&stand, "en", ALL, None, true));
    let single = &single["result"];
    let all = &all["result"];
    assert_eq!(single["writable"], true, "{single}");
    assert_eq!(single["snapshot"], all["snapshot"]);
    assert_eq!(single["kinds"], json!(["dimension"]));
    assert_eq!(single["references"].as_array().unwrap().len(), 1);
    assert_eq!(single["references"][0]["object"], TARGET);
    assert_eq!(single["references"][0], all["referencesById"][TARGET]);
    assert_eq!(all["availableKinds"], json!(["resource", "dimension"]));
    assert_eq!(all["defaultKind"], "resource");
    assert_eq!(all["typeSets"][0]["referenceIds"], json!([]));
    assert_eq!(all["typeSets"][1]["referenceIds"], json!([TARGET]));
    assert_eq!(all["kindOptions"][1]["typeSet"], 1);
    assert_eq!(single["requestSchemas"], all["requestSchemas"]);
    assert_eq!(
        single["requestSchemas"]["add"]["properties"]["request"]["properties"]["types"]["items"]["properties"]
            ["object"]["enum"],
        json!([TARGET])
    );
    let default = json_output(
        &stand,
        "ru",
        &["create-schema", "--owner", OWNER],
        None,
        true,
    );
    assert_eq!(default["result"]["kinds"], json!(["resource"]));
    assert_eq!(default["result"]["references"], json!([]));
    for caps in [&single["capabilities"], &all["typeSets"][1]["capabilities"]] {
        for key in [
            "primitiveTypes",
            "allowedLength",
            "allowedSign",
            "dateFractions",
        ] {
            assert_eq!(caps[key], json!([]), "{key}");
        }
        assert!(caps.get("numberQualifiers").is_none());
        assert_eq!(caps["limits"], json!({"nameUtf16Max":80}));
    }
    assert!(
        single["capabilities"]["fieldCaptions"]
            .get("digits")
            .is_none()
    );
    let plan = plan(&stand);
    let explicit = json_output(
        &stand,
        "en",
        &[
            "add",
            "dimension",
            "--owner",
            OWNER,
            "--name",
            "SliceKey",
            "--type",
            "reference",
            "--reference",
            TARGET,
            "--dry-run",
            "--no-input",
            "--format",
            "json",
        ],
        None,
        true,
    );
    let prepared = &plan["result"]["prepared"];
    assert_eq!(
        explicit["result"]["prepared"]["request"],
        prepared["request"]
    );
    let changes = plan["result"]["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0]["range"]["start"], changes[0]["range"]["end"]);
    assert_eq!(changes[0]["replacement"].as_str().unwrap().len(), 1057);
    let snapshots = &prepared["referenceSnapshots"];
    assert_eq!(snapshots.as_object().unwrap().len(), 3);
    for key in [
        TARGET,
        "document:F_RecorderOne",
        "configuration:F_DimensionControl",
    ] {
        assert!(snapshots[key].is_string(), "{snapshots}");
    }
    assert_files(&stand.0, None);
    let applied = json_output(&stand, "ru", APPLY, Some(&plan), true);
    assert_eq!(applied["result"]["uuid"], prepared["identity"]["uuid"]);
    let uuid = applied["result"]["uuid"].as_str();
    assert_files(&stand.0, uuid);
    json_output(&stand, "en", APPLY, Some(&plan), false);
    assert_files(&stand.0, uuid);
}

#[test]
fn accumulation_dimension_missing_or_mismatched_target_is_an_unknown_reference() {
    let stand = fixture();
    let saved = plan(&stand);
    let catalog = stand.0.join(CATALOG);
    let xml = fs::read_to_string(&catalog).unwrap();
    let foreign = xml.replace("<Name>F_Slices<", "<Name>Other<");
    assert_ne!(xml, foreign);
    for bad in [None, Some(foreign)] {
        if let Some(content) = &bad {
            fs::write(&catalog, content).unwrap();
        } else {
            fs::remove_file(&catalog).unwrap();
        }
        let single = json_output(&stand, "en", SINGLE, None, true);
        let all = json_output(&stand, "ru", ALL, None, true);
        sample::assert_blocked(&single["result"], &all["result"]);
        let current = request(&single["result"]["snapshot"]);
        for (args, input) in [(PREVIEW, &current), (APPLY, &saved)] {
            let error = json_output(&stand, "ru", args, Some(input), false);
            assert_eq!(
                error["error"],
                json!({
                    "kind":"creation_invalid","details":{"field":"types","reason":"unknown_reference"}
                })
            );
            assert_eq!(fs::read_to_string(&catalog).ok(), bad);
        }
    }
    fs::write(catalog, xml).unwrap();
    assert_files(&stand.0, None);
}

#[test]
fn accumulation_dimension_uses_decoded_xml_values_and_keeps_the_first_recorder() {
    let stand = fixture();
    for (file, from, to) in [
        (REGISTER, "cfg:CatalogRef.", "cfg&#58;CatalogRef."),
        (
            ONE,
            "AccumulationRegister.F_AccumBalance",
            "AccumulationRegister&#46;F_AccumBalance",
        ),
    ] {
        let path = stand.0.join(file);
        let original = fs::read_to_string(&path).unwrap();
        let changed = original.replacen(from, to, 1);
        assert_ne!(changed, original);
        fs::write(path, changed).unwrap();
    }
    let reviewed = plan(&stand);
    let refs = &reviewed["result"]["prepared"]["referenceSnapshots"];
    assert!(refs["document:F_RecorderOne"].is_string());
    assert!(refs.get("document:F_RecorderTwo").is_none());

    let first = stand.0.join(ONE);
    let xml = fs::read_to_string(&first).unwrap();
    fs::write(first, xml.replace(">Allow</Posting>", ">Deny</Posting>")).unwrap();
    let next = plan(&stand);
    let refs = &next["result"]["prepared"]["referenceSnapshots"];
    assert!(refs["document:F_RecorderTwo"].is_string());
    assert!(refs.get("document:F_RecorderOne").is_none());
}

#[test]
fn accumulation_dimension_namespace_errors_block_current_requests_and_rebound_plans() {
    let stand = fixture();
    let saved = plan(&stand);
    sample::invalid_namespaces(&stand.0, &saved["result"], |forged| {
        let single = json_output(&stand, "en", SINGLE, None, true);
        let all = json_output(&stand, "ru", ALL, None, true);
        sample::assert_blocked(&single["result"], &all["result"]);
        let current = request(&single["result"]["snapshot"]);
        let error = json_output(&stand, "en", PREVIEW, Some(&current), false);
        assert!(matches!(
            error["error"]["kind"].as_str(),
            Some("property_read_only" | "creation_invalid")
        ));
        let direct = ["add", "--input", "-", "--no-input", "--format", "json"];
        assert_eq!(
            json_output(&stand, "ru", &direct, Some(&current), false),
            error
        );
        json_output(&stand, "ru", APPLY, Some(&saved), false);
        let rebound = json!({"schema_version":1,"result":forged});
        assert_eq!(
            json_output(&stand, "en", APPLY, Some(&rebound), false),
            error
        );
    });
}

#[test]
fn accumulation_dimension_rejects_unsupported_profile_and_target_in_both_selectors() {
    let stand = fixture();
    let saved = plan(&stand);
    for &(file, from, to) in UNSUPPORTED {
        let path = stand.0.join(file);
        let original = fs::read_to_string(&path).unwrap();
        let modified = original.replace(from, to);
        assert_ne!(original, modified, "{from}");
        fs::write(&path, &modified).unwrap();
        let schema = json_output(&stand, "en", SINGLE, None, true);
        assert_eq!(schema["result"]["writable"], false, "{file} {to}");
        assert_eq!(schema["result"]["references"], json!([]));
        assert!(schema["result"].get("requestSchemas").is_none());
        let all = json_output(&stand, "ru", ALL, None, true);
        assert_eq!(all["result"]["kindOptions"][1]["writable"], false);
        assert_eq!(all["result"]["referencesById"], json!({}));
        let current = request(&schema["result"]["snapshot"]);
        json_output(&stand, "ru", PREVIEW, Some(&current), false);
        json_output(&stand, "en", APPLY, Some(&saved), false);
        assert_eq!(fs::read_to_string(&path).unwrap(), modified);
        fs::write(&path, original).unwrap();
        assert_files(&stand.0, None);
    }
}

const UNSUPPORTED: &[(&str, &str, &str)] = &[
    (
        REGISTER,
        ">Balance</RegisterType>",
        ">Turnovers</RegisterType>",
    ),
    (
        REGISTER,
        ">Automatic</DataLockControlMode>",
        ">Managed</DataLockControlMode>",
    ),
    (
        REGISTER,
        ">true</EnableTotalsSplitting>",
        ">false</EnableTotalsSplitting>",
    ),
    (
        REGISTER,
        "<EnableTotalsSplitting>true</EnableTotalsSplitting>",
        "",
    ),
    (
        REGISTER,
        ">DontUse</FullTextSearch>",
        ">Use</FullTextSearch>",
    ),
    (
        REGISTER,
        ">true</UseStandardCommands>",
        ">false</UseStandardCommands>",
    ),
    (
        REGISTER,
        ">false</IncludeHelpInContents>",
        ">true</IncludeHelpInContents>",
    ),
    (
        REGISTER,
        "<RegisterType>",
        "<ObjectBelonging>Adopted</ObjectBelonging><RegisterType>",
    ),
    (
        REGISTER,
        "<RegisterType>",
        "<RegisterType>Balance</RegisterType><RegisterType>",
    ),
    (REGISTER, "version=\"2.20\"", "version=\"2.22\""),
    (
        CONFIG,
        ">Managed</DataLockControlMode>",
        ">Automatic</DataLockControlMode>",
    ),
    (
        CONFIG,
        ">Version8_3_27</CompatibilityMode>",
        ">Version8_3_26</CompatibilityMode>",
    ),
    (CONFIG, "version=\"2.20\"", "version=\"2.22\""),
    (CONFIG, "<Catalog>F_Slices</Catalog>", ""),
    (CATALOG, "version=\"2.20\"", "version=\"2.22\""),
    (
        CATALOG,
        "<Hierarchical>",
        "<ObjectBelonging>Adopted</ObjectBelonging><Hierarchical>",
    ),
    (
        CATALOG,
        "<Hierarchical>",
        "<ExtendedConfigurationObject/><Hierarchical>",
    ),
    (CATALOG, ">true</Hierarchical>", ">false</Hierarchical>"),
    (CATALOG, "HierarchyFoldersAndItems", "HierarchyOfItems"),
    (
        CATALOG,
        "<Owners/>",
        "<Owners><xr:Item>Catalog.F_Buckets</xr:Item></Owners>",
    ),
    (CATALOG, "<Owners/>", ""),
    (CATALOG, "<Owners/>", "<Owners/><Owners/>"),
    (CATALOG, "<Owners/>", "<Owners xsi:nil=\"true\"/>"),
    (
        CATALOG,
        "<HierarchyType>",
        "<Hierarchical>true</Hierarchical><HierarchyType>",
    ),
    (
        CONFIG,
        "<CompatibilityMode>",
        "<ExtendedConfigurationObject/><CompatibilityMode>",
    ),
    (
        CONFIG,
        "<DataLockControlMode>",
        "<DataLockControlMode>Managed</DataLockControlMode><DataLockControlMode>",
    ),
    (CATALOG, "CatalogRef.F_Slices", "CatalogRef.F_Buckets"),
    (CATALOG, "category=\"Ref\"", "category=\"Object\""),
    (CATALOG, "category=\"List\"", "category=\"Ref\""),
    (CATALOG, "076cbee5-e859-5abf-9f64-1c7381470481", "bad-uuid"),
    (CATALOG, "<Name>F_Slices", "<Name>Other"),
];

#[test]
fn accumulation_dimension_requires_both_existing_field_groups() {
    let stand = fixture();
    let path = stand.0.join(REGISTER);
    let original = fs::read_to_string(&path).unwrap();
    for tag in ["Resource", "Dimension"] {
        let mut changed = original.clone();
        let start = changed.find(&format!("<{tag} ")).unwrap();
        let end = changed.find(&format!("</{tag}>")).unwrap() + tag.len() + 3;
        changed.replace_range(start..end, "");
        fs::write(&path, &changed).unwrap();
        let all = json_output(&stand, "en", ALL, None, true);
        assert_eq!(all["result"]["availableKinds"], json!(["resource"]));
        let current = request(&all["result"]["snapshot"]);
        json_output(&stand, "ru", PREVIEW, Some(&current), false);
        assert_eq!(fs::read_to_string(&path).unwrap(), changed);
    }
}

#[test]
fn accumulation_dimension_requires_exact_project_and_all_reviewed_sources() {
    let stand = fixture();
    let saved = plan(&stand);
    let foreign = fixture();
    json_output(&foreign, "ru", APPLY, Some(&saved), false);
    assert_files(&foreign.0, None);
    for name in [ONE, CONFIG, REGISTER, CATALOG] {
        let path = stand.0.join(name);
        let original = fs::read_to_string(&path).unwrap();
        let modified = format!("{original}<!-- changed -->");
        fs::write(&path, &modified).unwrap();
        let err = json_output(&stand, "ru", APPLY, Some(&saved), false);
        assert_eq!(err["error"]["kind"], "property_conflict", "{name}");
        assert_eq!(fs::read_to_string(&path).unwrap(), modified);
        fs::write(path, original).unwrap();
    }
    for (from, to) in [
        (">Allow</Posting>", ">Deny</Posting>"),
        ("xr:MDObjectRef", "xr:Other"),
        (
            "AccumulationRegister.F_AccumBalance",
            "AccumulationRegister.Other",
        ),
    ] {
        for name in [ONE, TWO] {
            let path = stand.0.join(name);
            let xml = fs::read_to_string(&path).unwrap();
            fs::write(&path, xml.replace(from, to)).unwrap();
            // A second valid recorder cannot replace the one reviewed earlier.
            json_output(&stand, "en", APPLY, Some(&saved), false);
        }
        assert_eq!(
            json_output(&stand, "ru", ALL, None, true)["result"]["availableKinds"],
            json!([])
        );
        populate(&stand.0);
    }
    for (pointer, value) in [
        ("/result/prepared/projectSnapshot", json!("foreign")),
        (
            "/result/prepared/identity/uuid",
            json!("aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee"),
        ),
        ("/result/prepared/expectedOutputSnapshot", json!("stale")),
        ("/result/prepared/referenceSnapshots", json!({})),
        ("/result/prepared/request/name", json!("Substitute")),
        (
            "/result/prepared/request/types/0/object",
            json!("catalog:F_Buckets"),
        ),
        ("/result/changes/0/replacement", json!("<Dimension/>")),
        ("/result/objectId", json!("document:Other")),
        ("/result/source/value", json!("Configuration.xml")),
        ("/result/changed", json!(false)),
    ] {
        let mut forged = saved.clone();
        *forged.pointer_mut(pointer).unwrap() = value;
        json_output(&stand, "ru", APPLY, Some(&forged), false);
        assert_files(&stand.0, None);
    }
}

#[test]
fn accumulation_dimension_rejects_collisions_unknown_types_overrides_and_implicit_write() {
    let stand = fixture();
    let schema = json_output(&stand, "en", SINGLE, None, true);
    let valid = request(&schema["result"]["snapshot"]);
    for (key, value) in [
        ("name", json!("probeKEY")),
        ("name", json!("ProbeValue")),
        ("name", json!("Period")),
        (
            "types",
            json!([{"kind":"reference","object":"catalog:F_Buckets"}]),
        ),
        (
            "types",
            json!([{"kind":"reference","object":"document:F_RecorderOne"}]),
        ),
        (
            "types",
            json!([{"kind":"reference","object":"catalog:Unknown"}]),
        ),
        ("types", json!([{"kind":"unknown"}])),
        ("types", json!([{"kind":"boolean"}])),
        ("types", json!([{"kind":"uuid"}])),
        (
            "types",
            json!([{"kind":"reference","object":TARGET},{"kind":"reference","object":TARGET}]),
        ),
        (
            "types",
            json!([{"kind":"reference","object":TARGET},{"kind":"boolean"}]),
        ),
        (
            "types",
            json!([{"kind":"reference","object":TARGET,"digits":2}]),
        ),
        ("useInTotals", json!(false)),
        ("indexing", json!("Index")),
        ("choiceParameters", json!([])),
        ("owner", json!("accumulation-register:F_AccumTurnovers")),
    ] {
        let mut invalid = valid.clone();
        invalid["request"][key] = value;
        json_output(&stand, "en", PREVIEW, Some(&invalid), false);
    }
    for (lang, text) in [
        ("ru", "Сначала проверьте"),
        ("en", "Review the new dimension"),
    ] {
        let response = output(
            &stand,
            lang,
            &["add", "--input", "-", "--no-input"],
            Some(&valid),
        );
        assert_eq!(response.status.code(), Some(1));
        assert_eq!(response.stdout, [] as [u8; 0]);
        assert!(String::from_utf8(response.stderr).unwrap().contains(text));
    }
    assert_files(&stand.0, None);
}
