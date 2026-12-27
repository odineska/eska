#[path = "accumulation_dimension/enum_reference.rs"]
mod enum_reference;

use super::{TestDir, Value, fs, json, json_output, output};
#[path = "../../../../tests/fixtures/accumulation-dimension/mod.rs"]
mod sample;
use sample::{
    BALANCE_AUTOMATIC as BASE, CATALOG, CONFIG, ENUM_PROFILES, ONE, PROFILES, Profile, REGISTER,
    TARGET, TWO,
};

pub(super) const PREVIEW: &[&str] = &[
    "add",
    "--input",
    "-",
    "--dry-run",
    "--no-input",
    "--format",
    "json",
];
pub(super) const DIRECT: &[&str] = &["add", "--input", "-", "--no-input", "--format", "json"];
pub(super) const REVIEW: &[&str] = &[
    "add",
    "--plan",
    "-",
    "--dry-run",
    "--no-input",
    "--format",
    "json",
];
pub(super) const APPLY: &[&str] = &["add", "--plan", "-", "--no-input", "--format", "json"];

impl Profile {
    fn fixture(&self) -> TestDir {
        let stand = TestDir::new();
        self.populate(&stand.0);
        stand
    }

    const fn single(&self) -> [&'static str; 5] {
        [
            "create-schema",
            "--owner",
            self.owner,
            "--kind",
            "dimension",
        ]
    }

    const fn all(&self) -> [&'static str; 4] {
        ["create-schema", "--owner", self.owner, "--all-kinds"]
    }

    fn plan(&self, stand: &TestDir) -> Value {
        let schema = json_output(stand, "en", &self.single(), None, true);
        json_output(
            stand,
            "ru",
            PREVIEW,
            Some(&self.request(&schema["result"]["snapshot"])),
            true,
        )
    }
}

#[test]
fn accumulation_dimension_schema_preview_and_exact_native_bytes() {
    for profile in PROFILES.iter().chain(&ENUM_PROFILES) {
        check_creation(profile);
    }
}

fn check_creation(profile: &Profile) {
    let stand = profile.fixture();
    let owner = profile.owner;
    let single_args = &profile.single();
    let all_args = &profile.all();
    let single = json_output(&stand, "en", single_args, None, true);
    assert_eq!(single, json_output(&stand, "ru", single_args, None, true));
    let all = json_output(&stand, "ru", all_args, None, true);
    assert_eq!(all, json_output(&stand, "en", all_args, None, true));
    let single = &single["result"];
    let all = &all["result"];
    assert_eq!(single["writable"], true, "{single}");
    profile.assert_schema(single, all);
    check_default_resource(&stand, owner);
    check_dimensions(single, all);
    let input = profile.request(&single["snapshot"]);
    let plan = json_output(&stand, "ru", PREVIEW, Some(&input), true);
    let expected = profile.expected_output(&stand.0, &plan["result"]);
    let explicit_stand = profile.fixture();
    let explicit = json_output(
        &explicit_stand,
        "en",
        &[
            "add",
            "dimension",
            "--owner",
            owner,
            "--name",
            "SliceKey",
            "--type",
            "reference",
            "--reference",
            profile.target,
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
    profile.expected_output(&explicit_stand.0, &explicit["result"]);
    let structural = json!({"schemaVersion":1,"request":{
        "operation":"create","kind":"Dimension","name":"SliceKey","parent":owner
    }});
    let create = &[
        "create",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let rejected = json_output(&stand, "en", create, Some(&structural), false);
    assert!(rejected["error"]["kind"].is_string());
    assert_eq!(
        rejected,
        json_output(&stand, "ru", create, Some(&structural), false)
    );
    if profile.target != TARGET {
        check_implicit_write(&stand, &input);
    }
    let reviewed = json_output(&stand, "en", REVIEW, Some(&plan), true);
    assert_eq!(reviewed, plan);
    profile.assert_files(&stand.0, None);
    let applied = json_output(&stand, "ru", APPLY, Some(&plan), true);
    assert_eq!(applied["result"]["uuid"], prepared["identity"]["uuid"]);
    profile.assert_files(&stand.0, Some(&expected));
    let replay = json_output(&stand, "en", APPLY, Some(&plan), false);
    assert_eq!(replay["error"]["kind"], "property_conflict");
    profile.assert_files(&stand.0, Some(&expected));
}

pub(super) fn check_default_resource(stand: &TestDir, owner: &str) {
    let default = json_output(
        stand,
        "ru",
        &["create-schema", "--owner", owner],
        None,
        true,
    );
    let resource = json_output(
        stand,
        "en",
        &["create-schema", "--owner", owner, "--kind", "resource"],
        None,
        true,
    );
    assert_eq!(default, resource);
    assert_eq!(default["result"]["kinds"], json!(["resource"]));
    assert_eq!(
        default["result"]["capabilities"]["numberQualifiers"],
        json!([{"digits":15,"fractionDigits":2,"nonNegative":false}])
    );
    assert_eq!(default["result"]["references"], json!([]));
}

fn check_dimensions(single: &Value, all: &Value) {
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
}

#[test]
fn accumulation_dimension_missing_or_mismatched_target_is_an_unknown_reference() {
    for profile in &PROFILES {
        check_missing_target(profile);
    }
}

fn check_missing_target(profile: &Profile) {
    let stand = profile.fixture();
    let saved = profile.plan(&stand);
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
        let single = json_output(&stand, "en", &profile.single(), None, true);
        let all = json_output(&stand, "ru", &profile.all(), None, true);
        sample::assert_blocked(&single["result"], &all["result"]);
        let current = profile.request(&single["result"]["snapshot"]);
        for (args, input) in [(PREVIEW, &current), (DIRECT, &current), (APPLY, &saved)] {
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
    profile.assert_files(&stand.0, None);
}

#[test]
fn accumulation_dimension_uses_decoded_xml_values_and_keeps_the_first_recorder() {
    let stand = BASE.fixture();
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
    let reviewed = BASE.plan(&stand);
    let refs = &reviewed["result"]["prepared"]["referenceSnapshots"];
    assert!(refs["document:F_RecorderOne"].is_string());
    assert!(refs.get("document:F_RecorderTwo").is_none());

    let first = stand.0.join(ONE);
    let xml = fs::read_to_string(&first).unwrap();
    fs::write(first, xml.replace(">Allow</Posting>", ">Deny</Posting>")).unwrap();
    let next = BASE.plan(&stand);
    let refs = &next["result"]["prepared"]["referenceSnapshots"];
    assert!(refs["document:F_RecorderTwo"].is_string());
    assert!(refs.get("document:F_RecorderOne").is_none());
}

// Retain every original control and exercise the shared guards with both
// reference families present, without repeating the full matrix per mutation.
fn guard_profiles() -> impl Iterator<Item = &'static Profile> {
    PROFILES.iter().chain(ENUM_PROFILES.iter().take(1))
}

#[test]
fn accumulation_dimension_namespace_errors_block_current_requests_and_rebound_plans() {
    for profile in guard_profiles() {
        let stand = profile.fixture();
        let saved = profile.plan(&stand);
        sample::invalid_namespaces(profile, &stand.0, &saved["result"], |forged, kind| {
            let single = json_output(&stand, "en", &profile.single(), None, true);
            let all = json_output(&stand, "ru", &profile.all(), None, true);
            sample::assert_blocked(&single["result"], &all["result"]);
            assert_eq!(all["result"]["availableKinds"], json!(["resource"]));
            let current = profile.request(&single["result"]["snapshot"]);
            let error = json_output(&stand, "en", PREVIEW, Some(&current), false);
            assert_eq!(error["error"]["kind"], kind);
            assert_eq!(
                json_output(&stand, "ru", DIRECT, Some(&current), false),
                error
            );
            let stale = json_output(&stand, "ru", APPLY, Some(&saved), false);
            assert_eq!(stale["error"]["kind"], kind);
            let rebound = json!({"schema_version":1,"result":forged});
            assert_eq!(
                json_output(&stand, "en", APPLY, Some(&rebound), false),
                error
            );
        });
    }
}

#[test]
fn accumulation_dimension_rejects_unsupported_profile_and_target_in_both_selectors() {
    for profile in guard_profiles() {
        check_unsupported(profile);
    }
}

fn check_unsupported(profile: &Profile) {
    let stand = profile.fixture();
    let saved = profile.plan(&stand);
    let reject = |file: &str, from: &str, to: &str| {
        let path = stand.0.join(file);
        let original = fs::read_to_string(&path).unwrap();
        let modified = original.replace(from, to);
        assert_ne!(original, modified, "{from}");
        fs::write(&path, &modified).unwrap();
        let schema = json_output(&stand, "en", &profile.single(), None, true);
        assert_eq!(schema["result"]["writable"], false, "{file} {to}");
        let all = json_output(&stand, "ru", &profile.all(), None, true);
        sample::assert_blocked(&schema["result"], &all["result"]);
        let current = profile.request(&schema["result"]["snapshot"]);
        let rejected = json_output(&stand, "ru", PREVIEW, Some(&current), false);
        assert_eq!(
            json_output(&stand, "en", DIRECT, Some(&current), false),
            rejected
        );
        json_output(&stand, "en", APPLY, Some(&saved), false);
        assert_eq!(fs::read_to_string(&path).unwrap(), modified);
        fs::write(&path, original).unwrap();
        profile.assert_files(&stand.0, None);
    };
    let xml = fs::read_to_string(stand.0.join(profile.register)).unwrap();
    for (name, invalid) in [
        ("RegisterType", "BalanceAndTurnovers"),
        ("DataLockControlMode", "ManagedAndAutomatic"),
        ("EnableTotalsSplitting", "false"),
        ("FullTextSearch", "Use"),
    ] {
        let start = xml.find(&format!("<{name}>")).unwrap();
        let end = xml.find(&format!("</{name}>")).unwrap() + name.len() + 3;
        let field = &xml[start..end];
        for replacement in [
            String::new(),
            field.repeat(2),
            format!("<{name}>{invalid}</{name}>"),
        ] {
            reject(profile.register, field, &replacement);
        }
    }
    for &(file, from, to) in UNSUPPORTED {
        reject(
            if file == REGISTER {
                profile.register
            } else {
                file
            },
            from,
            to,
        );
    }
    if profile.target == TARGET {
        for &(file, from, to) in UNSUPPORTED_CATALOG {
            reject(file, from, to);
        }
    }
}

#[test]
fn accumulation_dimension_changed_supported_profile_still_invalidates_the_plan() {
    let stand = BASE.fixture();
    let saved = BASE.plan(&stand);
    let path = stand.0.join(REGISTER);
    let original = fs::read_to_string(&path).unwrap();
    let stale = BASE.request(&saved["result"]["snapshot"]);
    // The second owner in the original r1 project is now eligible with its own snapshot.
    let turnovers = "accumulation-register:F_AccumTurnovers";
    let selector = &["create-schema", "--owner", turnovers, "--kind", "dimension"];
    let schema = json_output(&stand, "ru", selector, None, true);
    let mut input = BASE.request(&schema["result"]["snapshot"]);
    input["request"]["owner"] = json!(turnovers);
    json_output(&stand, "en", PREVIEW, Some(&input), true);
    let direct = json_output(&stand, "ru", DIRECT, Some(&input), false);
    assert_eq!(direct["error"]["kind"], "creation_plan_required");
    BASE.assert_files(&stand.0, None);
    for changed in [
        original.replace(">Balance</RegisterType>", ">Turnovers</RegisterType>"),
        original.replace(
            ">Automatic</DataLockControlMode>",
            ">Managed</DataLockControlMode>",
        ),
    ] {
        fs::write(&path, &changed).unwrap();
        let current = json_output(&stand, "en", &BASE.single(), None, true);
        assert_eq!(current["result"]["writable"], true);
        let input = BASE.request(&current["result"]["snapshot"]);
        json_output(&stand, "en", PREVIEW, Some(&input), true);
        let direct = json_output(&stand, "ru", DIRECT, Some(&input), false);
        assert_eq!(direct["error"]["kind"], "creation_plan_required");
        for (args, value) in [(PREVIEW, &stale), (REVIEW, &saved), (APPLY, &saved)] {
            let err = json_output(&stand, "ru", args, Some(value), false);
            assert_eq!(err["error"]["kind"], "property_conflict");
        }
        assert_eq!(fs::read_to_string(&path).unwrap(), changed);
    }
    fs::write(path, original).unwrap();
    BASE.assert_files(&stand.0, None);
}

const UNSUPPORTED: &[(&str, &str, &str)] = &[
    (CONFIG, "app:ApplicationUsePurpose", "xs:string"),
    (
        ONE,
        "<RegisterRecords>",
        r#"<RegisterRecords><xr:Item xsi:type="xr:MDObjectRef">AccumulationRegister.Other</xr:Item></RegisterRecords><RegisterRecords>"#,
    ),
    (
        ONE,
        "<RegisterRecords>",
        r#"<RegisterRecords xsi:nil="true">"#,
    ),
    (
        ONE,
        "<Document uuid=",
        r#"<Document xsi:type="xs:string" uuid="#,
    ),
    (REGISTER, "version=\"2.20\"", "version=\"2.21\""),
    (CONFIG, "version=\"2.20\"", "version=\"2.21\""),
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
];

const UNSUPPORTED_CATALOG: &[(&str, &str, &str)] = &[
    (CONFIG, "<Catalog>F_Slices</Catalog>", ""),
    (CATALOG, "version=\"2.20\"", "version=\"2.22\""),
    (
        CATALOG,
        "<Properties>",
        "<Properties><ObjectBelonging>Adopted</ObjectBelonging>",
    ),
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
    (CATALOG, "CatalogRef.F_Slices", "CatalogRef.F_Buckets"),
    (CATALOG, "category=\"Ref\"", "category=\"Object\""),
    (CATALOG, "category=\"List\"", "category=\"Ref\""),
    (CATALOG, "076cbee5-e859-5abf-9f64-1c7381470481", "bad-uuid"),
    (CATALOG, "<Name>F_Slices", "<Name>Other"),
];

#[test]
fn accumulation_dimension_requires_both_existing_field_groups() {
    for profile in guard_profiles() {
        check_peers(profile);
    }
}

fn check_peers(profile: &Profile) {
    let stand = profile.fixture();
    let path = stand.0.join(profile.register);
    let original = fs::read_to_string(&path).unwrap();
    for tag in ["Resource", "Dimension"] {
        let mut changed = original.clone();
        let start = changed.find(&format!("<{tag} ")).unwrap();
        let end = changed.find(&format!("</{tag}>")).unwrap() + tag.len() + 3;
        changed.replace_range(start..end, "");
        fs::write(&path, &changed).unwrap();
        let all = json_output(&stand, "en", &profile.all(), None, true);
        assert_eq!(all["result"]["availableKinds"], json!(["resource"]));
        let current = profile.request(&all["result"]["snapshot"]);
        json_output(&stand, "ru", PREVIEW, Some(&current), false);
        assert_eq!(fs::read_to_string(&path).unwrap(), changed);
    }
}

#[cfg(unix)]
#[test]
fn accumulation_dimension_disallows_aliased_sources_before_preview() {
    let profile = &ENUM_PROFILES[0];
    let stand = profile.fixture();
    let saved = profile.plan(&stand);
    let input = profile.request(&saved["result"]["snapshot"]);
    for file in [profile.register, CONFIG, ONE] {
        let path = stand.0.join(file);
        let other = path.with_extension("other");
        let before = fs::read(&path).unwrap();
        fs::rename(&path, &other).unwrap();
        std::os::unix::fs::symlink(&other, &path).unwrap();
        let single = json_output(&stand, "en", &profile.single(), None, true);
        let all = json_output(&stand, "ru", &profile.all(), None, true);
        sample::assert_blocked(&single["result"], &all["result"]);
        for (args, value) in [(PREVIEW, &input), (APPLY, &saved)] {
            json_output(&stand, "ru", args, Some(value), false);
            assert!(path.is_symlink());
            assert_eq!(fs::read(&other).unwrap(), before);
        }
        fs::remove_file(&path).unwrap();
        fs::rename(other, path).unwrap();
        profile.assert_files(&stand.0, None);
    }
}

#[test]
fn accumulation_dimension_requires_exact_project_and_all_reviewed_sources() {
    for profile in guard_profiles() {
        check_sources(profile);
    }
}

fn check_sources(profile: &Profile) {
    let stand = profile.fixture();
    let saved = profile.plan(&stand);
    let foreign = profile.fixture();
    json_output(&foreign, "ru", APPLY, Some(&saved), false);
    profile.assert_files(&foreign.0, None);
    for name in [ONE, CONFIG, profile.register, profile.target_file] {
        let path = stand.0.join(name);
        let original = fs::read_to_string(&path).unwrap();
        for suffix in ["<!-- changed -->", "\r\n"] {
            let modified = format!("{original}{suffix}");
            fs::write(&path, &modified).unwrap();
            for args in [REVIEW, APPLY] {
                let err = json_output(&stand, "ru", args, Some(&saved), false);
                assert_eq!(err["error"]["kind"], "property_conflict", "{name}");
            }
            assert_eq!(fs::read_to_string(&path).unwrap(), modified);
        }
        fs::write(path, original).unwrap();
    }
    let register = fs::read(stand.0.join(profile.register)).unwrap();
    let name = profile.owner.split_once(':').unwrap().1;
    let target = format!("AccumulationRegister.{name}");
    let link = format!(r#"<xr:Item xsi:type="xr:MDObjectRef">{target}</xr:Item>"#);
    for (from, to) in [
        (">Allow</Posting>", ">Deny</Posting>"),
        (link.as_str(), ""),
        ("xr:MDObjectRef", "xr:Other"),
        (target.as_str(), "AccumulationRegister.Other"),
    ] {
        for name in [ONE, TWO] {
            let path = stand.0.join(name);
            let xml = fs::read_to_string(&path).unwrap();
            let modified = xml.replace(from, to);
            assert_ne!(modified, xml);
            fs::write(&path, &modified).unwrap();
            // A second valid recorder cannot replace the one reviewed earlier.
            json_output(&stand, "en", APPLY, Some(&saved), false);
            assert_eq!(fs::read_to_string(path).unwrap(), modified);
        }
        let single = json_output(&stand, "en", &profile.single(), None, true);
        let all = json_output(&stand, "ru", &profile.all(), None, true);
        sample::assert_blocked(&single["result"], &all["result"]);
        assert_eq!(all["result"]["availableKinds"], json!([]));
        let input = profile.request(&saved["result"]["snapshot"]);
        for args in [PREVIEW, DIRECT] {
            let error = json_output(&stand, "ru", args, Some(&input), false);
            assert_eq!(error["error"]["kind"], "property_read_only");
        }
        assert_eq!(fs::read(stand.0.join(profile.register)).unwrap(), register);
        profile.populate(&stand.0);
    }
}

#[test]
fn accumulation_dimension_rejects_changed_target_identity_and_forged_plans() {
    for profile in guard_profiles() {
        check_forged_plans(profile);
    }
}

fn check_forged_plans(profile: &Profile) {
    let stand = profile.fixture();
    let saved = profile.plan(&stand);
    let target = stand.0.join(profile.target_file);
    let original = fs::read_to_string(&target).unwrap();
    let uuid = original
        .split_once("uuid=\"")
        .unwrap()
        .1
        .split('"')
        .next()
        .unwrap();
    let changed = original.replacen(uuid, "c460dfc8-e812-46a7-b9a5-9545b16466c2", 1);
    assert_ne!(changed, original);
    fs::write(&target, &changed).unwrap();
    for args in [REVIEW, APPLY] {
        let err = json_output(&stand, "en", args, Some(&saved), false);
        assert_eq!(err["error"]["kind"], "property_conflict");
        assert_eq!(fs::read_to_string(&target).unwrap(), changed);
    }
    fs::write(target, original).unwrap();
    profile.assert_files(&stand.0, None);
    let mut forged = saved.clone();
    forged["result"]["prepared"]["identity"]["uuid"] = json!(profile.native_uuid);
    for args in [REVIEW, APPLY] {
        let error = json_output(&stand, "ru", args, Some(&forged), false);
        assert_eq!(error["error"]["kind"], "creation_invalid");
        profile.assert_files(&stand.0, None);
    }
    let mut forged = saved.clone();
    forged["result"]["prepared"]
        .as_object_mut()
        .unwrap()
        .remove("referenceSnapshots");
    reject_plan(profile, &stand, &forged);
    let mut forged = saved.clone();
    forged["result"]["prepared"]["request"]["useInTotals"] = json!(false);
    reject_plan(profile, &stand, &forged);
    for id in [
        profile.target,
        "document:F_RecorderOne",
        "configuration:F_DimensionControl",
    ] {
        let mut forged = saved.clone();
        forged["result"]["prepared"]["referenceSnapshots"][id] = json!("0".repeat(64));
        reject_plan(profile, &stand, &forged);
        forged["result"]["prepared"]["referenceSnapshots"]
            .as_object_mut()
            .unwrap()
            .remove(id);
        reject_plan(profile, &stand, &forged);
    }
    for (pointer, value) in [
        ("/result/prepared/projectSnapshot", json!("foreign")),
        (
            "/result/prepared/identity/uuid",
            json!("aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee"),
        ),
        ("/result/prepared/expectedOutputSnapshot", json!("stale")),
        (
            "/result/prepared/expectedOutputSnapshot",
            json!("0".repeat(64)),
        ),
        ("/result/prepared/referenceSnapshots", json!({})),
        ("/result/prepared/request/name", json!("Substitute")),
        (
            "/result/prepared/request/types/0/object",
            json!("catalog:F_Buckets"),
        ),
        ("/result/changes/0/replacement", json!("<Dimension/>")),
        ("/result/changes/0/range/start", json!(0)),
        ("/result/objectId", json!("document:Other")),
        ("/result/source/value", json!("Configuration.xml")),
        ("/result/changed", json!(false)),
    ] {
        let mut forged = saved.clone();
        *forged.pointer_mut(pointer).unwrap() = value;
        reject_plan(profile, &stand, &forged);
    }
}

#[test]
fn accumulation_dimension_rejects_collisions_unknown_types_overrides_and_implicit_write() {
    for profile in &PROFILES {
        check_invalid_requests(profile);
    }
}

fn check_invalid_requests(profile: &Profile) {
    let stand = profile.fixture();
    let schema = json_output(&stand, "en", &profile.single(), None, true);
    let valid = profile.request(&schema["result"]["snapshot"]);
    for (key, value) in [
        ("name", json!("ProbeKey")),
        ("name", json!("probekey")),
        ("name", json!("probeKEY")),
        ("name", json!("Регистратор")),
        ("kind", json!("attribute")),
        (
            "types",
            json!([{"kind":"number","digits":15,"fractionDigits":2,"nonNegative":false}]),
        ),
        (
            "types",
            json!([{"kind":"string","length":10,"fixed":false}]),
        ),
        (
            "types",
            json!([{"kind":"reference","object":"defined-type:F_Slices"}]),
        ),
        ("types", json!([{"kind":"typeSet","object":TARGET}])),
        (
            "types",
            json!([{"kind":"reference","object":TARGET},{"kind":"reference","object":"catalog:F_Buckets"}]),
        ),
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
        (
            "types",
            json!([{"kind":"reference","object":"catalog:Absent"}]),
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
        ("denyIncompleteValues", json!(true)),
        ("indexing", json!("DontIndex")),
        ("fullTextSearch", json!("DontUse")),
        ("fillChecking", json!("ShowError")),
        ("choiceFoldersAndItems", json!("Folders")),
        ("indexing", json!("Index")),
        ("choiceParameters", json!([])),
        // The other owner cannot reuse this register's snapshot.
        (
            "owner",
            json!(if profile.register == REGISTER {
                "accumulation-register:F_AccumTurnovers"
            } else {
                BASE.owner
            }),
        ),
    ] {
        let mut invalid = valid.clone();
        invalid["request"][key] = value;
        let error = json_output(&stand, "en", PREVIEW, Some(&invalid), false);
        assert_eq!(
            json_output(&stand, "ru", DIRECT, Some(&invalid), false),
            error
        );
        profile.assert_files(&stand.0, None);
    }
    check_implicit_write(&stand, &valid);
    profile.assert_files(&stand.0, None);
}

fn check_implicit_write(stand: &TestDir, valid: &Value) {
    for (lang, text) in [
        ("ru", "Сначала проверьте"),
        ("en", "Review the new dimension"),
    ] {
        let response = output(
            stand,
            lang,
            &["add", "--input", "-", "--no-input"],
            Some(valid),
        );
        assert_eq!(response.status.code(), Some(1));
        assert_eq!(response.stdout, [] as [u8; 0]);
        assert!(String::from_utf8(response.stderr).unwrap().contains(text));
    }
}

fn reject_plan(profile: &Profile, stand: &TestDir, plan: &Value) {
    for args in [REVIEW, APPLY] {
        json_output(stand, "ru", args, Some(plan), false);
        profile.assert_files(&stand.0, None);
    }
}

#[test]
fn accumulation_dimension_rechecks_permissions_and_leases_on_every_profile() {
    use eska_project_core::project::{
        source_lock::SourceLease,
        support::{Reason, State, Support},
    };

    for profile in guard_profiles() {
        let stand = profile.fixture();
        let root = &stand.0;
        let path = root.join(profile.register);
        let saved = profile.plan(&stand);
        let input = profile.request(&saved["result"]["snapshot"]);
        let blocked = || {
            let single = json_output(&stand, "ru", &profile.single(), None, true);
            let all = json_output(&stand, "en", &profile.all(), None, true);
            sample::assert_blocked(&single["result"], &all["result"]);
            assert_eq!(all["result"]["availableKinds"], json!([]));
            for (args, request) in [(PREVIEW, &input), (DIRECT, &input), (APPLY, &saved)] {
                let error = json_output(&stand, "ru", args, Some(request), false);
                assert_eq!(error["error"]["kind"], "property_read_only");
                profile.assert_files(root, None);
            }
        };

        let permissions = fs::metadata(&path).unwrap().permissions();
        let mut readonly = permissions.clone();
        readonly.set_readonly(true);
        fs::set_permissions(&path, readonly).unwrap();
        blocked();
        fs::set_permissions(&path, permissions).unwrap();

        let lease = SourceLease::acquire(root, std::slice::from_ref(&path)).unwrap();
        blocked();
        drop(lease);
        for dependency in [CONFIG, ONE, profile.target_file] {
            let _lease = SourceLease::acquire(root, &[root.join(dependency)]).unwrap();
            let error = json_output(&stand, "en", APPLY, Some(&saved), false);
            assert_eq!(error["error"]["kind"], "property_edit_busy");
            profile.assert_files(root, None);
        }

        let xml = fs::read_to_string(&path).unwrap();
        let uuid = xml
            .split_once("<AccumulationRegister uuid=\"")
            .unwrap()
            .1
            .split('"')
            .next()
            .unwrap();
        let policy = format!(
            "{{6,0,1,{uuid},0,{uuid},\"1\",\"Vendor\",\"Test\",1,0,0,{uuid},{uuid},0,0,0,1,0,0,0,1,0,1,0,1,1,1,1}}"
        );
        assert_eq!(
            Support::parse(&policy).unwrap().object(uuid),
            (State::Locked, Reason::VendorLocked)
        );
        let file = root.join("src/Ext/ParentConfigurations.bin");
        fs::write(&file, &policy).unwrap();
        blocked();
        assert_eq!(fs::read_to_string(file).unwrap(), policy);
    }
}

#[test]
fn accumulation_dimension_rejects_extensions_adopted_roots_and_other_owners() {
    for profile in guard_profiles() {
        check_ownership(profile);
    }
}

fn check_ownership(profile: &Profile) {
    use eska_project_core::project::metadata_edit::snapshot_bytes;

    let stand = profile.fixture();
    let saved = profile.plan(&stand);
    let input = profile.request(&saved["result"]["snapshot"]);
    let mut wrong_owner = input.clone();
    wrong_owner["request"]["owner"] = json!("document:F_RecorderOne");
    wrong_owner["request"]["snapshot"] =
        json!(snapshot_bytes(&fs::read(stand.0.join(ONE)).unwrap()));
    for args in [PREVIEW, DIRECT] {
        let error = json_output(&stand, "en", args, Some(&wrong_owner), false);
        assert_eq!(error["error"]["kind"], "creation_unsupported_owner");
    }
    profile.assert_files(&stand.0, None);

    let config = stand.0.join(CONFIG);
    let base = fs::read_to_string(&config).unwrap();
    let toml = stand.0.join("eska.toml");
    let project = fs::read_to_string(&toml).unwrap();
    for (marker, reason) in [
        (
            "<ObjectBelonging>Adopted</ObjectBelonging>",
            "source_invalid",
        ),
        (
            "<ConfigurationExtensionPurpose>Customization</ConfigurationExtensionPurpose>",
            "creation_unsupported_owner",
        ),
    ] {
        let changed = base.replacen("<Properties>", &format!("<Properties>{marker}"), 1);
        fs::write(&config, &changed).unwrap();
        let settings = if reason == "source_invalid" {
            project.clone()
        } else {
            project.replace("\"configuration\"", "\"extension\"")
        };
        fs::write(&toml, &settings).unwrap();
        for (args, body) in [
            (&profile.single()[..], None),
            (&profile.all()[..], None),
            (PREVIEW, Some(&input)),
            (DIRECT, Some(&input)),
            (APPLY, Some(&saved)),
        ] {
            let error = json_output(&stand, "ru", args, body, false);
            assert_eq!(error["error"]["kind"], reason);
            if reason == "source_invalid" {
                assert_eq!(error["error"]["details"]["reason"], "invalid_identity");
            }
            assert_eq!(fs::read_to_string(&config).unwrap(), changed);
            assert_eq!(fs::read_to_string(&toml).unwrap(), settings);
        }
    }
    fs::write(config, base).unwrap();
    fs::write(toml, project).unwrap();
    profile.assert_files(&stand.0, None);
}
