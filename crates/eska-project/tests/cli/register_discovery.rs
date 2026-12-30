//! Compare the opt-in response against explicit, independently resolved field schemas.

use super::{
    TestDir, Value, declare_codes_register, declare_shared_reference_type, fixture, fs, json,
    json_output, output, periodic_attribute_xml,
};
use eska_project_core::project::metadata_edit::snapshot;

const OWNER: &str = "information-register:Codes";
const ALL: &[&str] = &["create-schema", "--owner", OWNER, "--all-kinds"];

fn discover(root: &TestDir) -> Value {
    let en = json_output(root, "en", ALL, None, true);
    assert_eq!(en, json_output(root, "ru", ALL, None, true));
    let result = &en["result"];
    assert_eq!(result["schemaVersion"], 1);
    assert_eq!(result["defaultKind"], "resource");
    assert_eq!(result["kindRequired"], true);
    assert!(result.get("capabilities").is_none());
    assert!(result.get("references").is_none());
    let mut available = Vec::new();
    for kind in ["resource", "dimension", "attribute"] {
        let query = ["create-schema", "--owner", OWNER, "--kind", kind];
        let separate = json_output(root, "en", &query, None, true);
        let field = &separate["result"];
        for key in ["owner", "snapshot", "languages", "xmlContext"] {
            assert_eq!(field[key], result[key], "{kind}: {key}");
        }
        let (option, set) = choice(result, kind);
        assert_eq!(option["writable"], field["writable"]);
        if field["writable"] == true {
            available.push(kind);
        }
        for key in [
            "primitiveTypes",
            "limits",
            "sameFamilyReferenceCombinations",
            "mixedReferenceCombinations",
            "referenceStringCombination",
            "referenceNumberCombination",
            "numberQualifiers",
            "dateFractions",
            "allowedSign",
            "allowedLength",
            "stringFixedSupported",
        ] {
            assert_eq!(
                set["capabilities"][key], field["capabilities"][key],
                "{kind}: {key}"
            );
        }
        let references: Vec<_> = set["referenceIds"]
            .as_array()
            .unwrap()
            .iter()
            .map(|id| &result["referencesById"][id.as_str().unwrap()])
            .collect();
        assert_eq!(json!(references), field["references"]);
    }
    assert_eq!(result["availableKinds"], json!(available));
    assert_eq!(result["writable"], !available.is_empty());
    result.clone()
}

fn choice<'a>(all: &'a Value, kind: &str) -> (&'a Value, &'a Value) {
    let option = all["kindOptions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|option| option["value"] == kind)
        .unwrap();
    let index = usize::try_from(option["typeSet"].as_u64().unwrap()).unwrap();
    (option, &all["typeSets"][index])
}

#[test]
fn register_discovery_scopes_types_and_does_not_authorize_stale_requests() {
    let root = fixture();
    let owner = declare_codes_register(&root, "");
    let before = fs::read_to_string(&owner).unwrap();
    let legacy = json_output(&root, "ru", &ALL[..3], None, true);
    assert_eq!(
        legacy,
        json_output(&root, "en", super::DIRECT_RESOURCE_SCHEMA, None, true)
    );
    assert_eq!(legacy["result"]["kinds"], json!(["resource"]));
    assert!(legacy["result"].get("availableKinds").is_none());
    let all = discover(&root);
    assert_eq!(all["snapshot"], snapshot(&before));
    assert_eq!(
        all["availableKinds"],
        json!(["resource", "dimension", "attribute"])
    );
    assert_eq!(all["typeSets"].as_array().unwrap().len(), 2);
    assert_eq!(all["referencesById"].as_object().unwrap().len(), 2);
    let (_, resource) = choice(&all, "resource");
    let (_, dimension) = choice(&all, "dimension");
    assert_eq!(dimension["capabilities"]["limits"]["stringLengthMax"], 255);
    let storage = resource["capabilities"]["primitiveTypes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["default"]["kind"] == "valueStorage")
        .unwrap();
    assert_eq!(storage["singleOnly"], true);
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let mut request = json!({"schemaVersion":1,"request":{"owner":OWNER, "snapshot":all["snapshot"],
        "kind":"dimension","name":"Payload","types":[storage["default"]]}});
    let error = json_output(&root, "ru", &preview, Some(&request), false);
    assert_eq!(error["error"]["details"]["reason"], "unsupported_type");
    request["request"]["kind"] = json!("attribute");
    json_output(&root, "en", &preview, Some(&request), true);
    assert_eq!(fs::read_to_string(&owner).unwrap(), before);
    let changed = format!("{before}<!-- revised -->");
    fs::write(&owner, &changed).unwrap();
    let stale = json_output(&root, "ru", &preview, Some(&request), false);
    assert_eq!(stale["error"]["kind"], "property_conflict");
    assert_eq!(fs::read_to_string(&owner).unwrap(), changed);
}

#[test]
fn register_discovery_respects_owner_profiles_versions_and_file_permissions() {
    let root = fixture();
    let owner = declare_codes_register(&root, "");
    let xml = fs::read_to_string(&owner).unwrap();
    let config = root.0.join("src/Configuration.xml");
    let configuration = fs::read_to_string(&config).unwrap();
    for (root_version, owner_version, expected) in [
        ("2.20", "2.21", json!([])),
        ("2.20", "2.22", json!([])),
        ("2.22", "2.22", json!(["resource"])),
        ("2.22", "2.20", json!(["resource"])),
    ] {
        fs::write(&config, configuration.replace("2.20", root_version)).unwrap();
        fs::write(&owner, xml.replace("2.20", owner_version)).unwrap();
        let all = discover(&root);
        assert_eq!(all["xmlContext"]["rootXmlVersion"], root_version);
        assert_eq!(all["xmlContext"]["targetXmlVersion"], owner_version);
        assert_eq!(all["xmlContext"]["mixedXml"], root_version != owner_version);
        assert_eq!(all["availableKinds"], expected);
    }
    fs::write(&config, configuration).unwrap();
    let monthly = periodic_attribute_xml(&xml, "Independent", "Month", [true, false, false]);
    fs::write(&owner, &monthly).unwrap();
    let all = discover(&root);
    let (_, attribute) = choice(&all, "attribute");
    assert_eq!(
        attribute["capabilities"]["numberQualifiers"],
        json!([{"digits":5,"fractionDigits":2,"nonNegative":true}])
    );
    let permissions = fs::metadata(&owner).unwrap().permissions();
    let mut readonly = permissions.clone();
    readonly.set_readonly(true);
    fs::set_permissions(&owner, readonly).unwrap();
    let locked = discover(&root);
    fs::set_permissions(&owner, permissions).unwrap();
    assert_eq!(locked["writable"], false);
    assert_eq!(locked["availableKinds"], json!([]));
    assert_eq!(locked["referencesById"], json!({}));
    assert_eq!(fs::read_to_string(&owner).unwrap(), monthly);
}

#[test]
fn second_named_pair_survives_a_mixed_root_but_requires_every_flag() {
    let root = fixture();
    let owner = declare_codes_register(&root, "");
    let (definition, single) = declare_shared_reference_type(&root, "CatalogRef.Goods");
    super::declare_reference_members(&root, 1);
    let pair = super::append_named_reference_members(&single, &["CatalogRef.Member00"]);
    fs::write(definition, pair).unwrap();
    let xml = periodic_attribute_xml(
        &fs::read_to_string(&owner).unwrap(),
        "Independent",
        "Second",
        [false; 3],
    );
    fs::write(&owner, &xml).unwrap();
    let config = root.0.join("src/Configuration.xml");
    let mixed = fs::read_to_string(&config).unwrap().replace("2.20", "2.22");
    fs::write(config, mixed).unwrap();
    let all = discover(&root);
    let (option, set) = choice(&all, "attribute");
    assert_eq!(option["writable"], true);
    assert_eq!(set["capabilities"]["primitiveTypes"], json!([]));
    assert_eq!(set["referenceIds"], json!(["defined-type:SharedReference"]));

    let missing = xml.replace("<EnableTotalsSliceFirst>false</EnableTotalsSliceFirst>", "");
    assert_ne!(missing, xml);
    fs::write(&owner, &missing).unwrap();
    let blocked = discover(&root);
    assert_eq!(blocked["availableKinds"], json!([]));
    assert_eq!(blocked["referencesById"], json!({}));
    assert_eq!(fs::read_to_string(&owner).unwrap(), missing);
}

#[test]
fn register_discovery_rechecks_named_type_targets() {
    let root = fixture();
    declare_codes_register(&root, "");
    let target = super::declare_properties_reference(&root, "Enum", "Enums");
    declare_shared_reference_type(&root, "EnumRef.Properties");
    let original = discover(&root);
    let id = "defined-type:SharedReference";
    assert_eq!(original["referencesById"][id]["object"], id);
    assert_eq!(original["referencesById"][id]["singleOnly"], true);
    let (_, resource) = choice(&original, "resource");
    let (_, attribute) = choice(&original, "attribute");
    assert_eq!(resource["capabilities"], attribute["capabilities"]);
    assert!(
        resource["referenceIds"]
            .as_array()
            .unwrap()
            .contains(&json!(id))
    );
    assert!(
        !attribute["referenceIds"]
            .as_array()
            .unwrap()
            .contains(&json!(id))
    );
    fs::write(
        &target,
        fs::read_to_string(&target).unwrap().replace("2.20", "2.22"),
    )
    .unwrap();
    let changed = discover(&root);
    assert_eq!(changed["snapshot"], original["snapshot"]);
    assert!(changed["referencesById"].get(id).is_none());
}

#[test]
fn all_kinds_requires_a_register_and_excludes_the_single_selector() {
    let root = fixture();
    for (lang, phrase) in [("ru", "регистра сведений"), ("en", "information register")]
    {
        let help = output(&root, lang, &["create-schema", "--help"], None);
        assert!(help.status.success() && help.stderr.is_empty());
        let text = String::from_utf8(help.stdout)
            .unwrap()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        assert!(text.contains("--all-kinds") && text.contains(phrase));
        for args in [
            &["create-schema", "--all-kinds"][..],
            &[
                "create-schema",
                "--owner",
                OWNER,
                "--kind",
                "attribute",
                "--all-kinds",
            ],
        ] {
            let invalid = output(&root, lang, args, None);
            assert_eq!(invalid.status.code(), Some(2));
            assert!(invalid.stdout.is_empty() && !invalid.stderr.is_empty());
        }
        let error = json_output(
            &root,
            lang,
            &["create-schema", "--owner", "document:Sale", "--all-kinds"],
            None,
            false,
        );
        assert_eq!(error["error"]["kind"], "creation_unsupported_owner");
    }
}
