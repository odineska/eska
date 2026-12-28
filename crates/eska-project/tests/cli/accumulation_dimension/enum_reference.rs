use super::{
    APPLY, CATALOG, CONFIG, DIRECT, PREVIEW, REVIEW, TARGET, fs, json, json_output, sample,
};
use sample::{ENUM_FILE, ENUM_PROFILES, ENUM_TARGET};

const DECLARATION: &str = "<Enum>СостоянияПроверки</Enum>";

#[test]
fn enum_dimension_filters_invalid_targets_without_hiding_the_catalog() {
    let profile = &ENUM_PROFILES[0];
    let stand = profile.fixture();
    let saved = profile.plan(&stand);
    let path = stand.0.join(ENUM_FILE);
    let original = fs::read_to_string(&path).unwrap();
    let first = enum_value(&original, 0);
    let second = enum_value(&original, 1);
    let probes = [
        original.replace("EnumRef.СостоянияПроверки", "EnumRef.Other"),
        original.replace(first, "").replace(second, ""),
        original.replace("<ChildObjects>", "<ChildObjects xsi:nil=\"true\">"),
        original.replacen("<EnumValue ", "<EnumValue xsi:nil=\"true\" ", 1),
        original.replace("<InternalInfo>", "<InternalInfo xsi:type=\"xs:string\">"),
        original.replace("<Name>Второе</Name>", "<Name>Первое</Name>"),
        original.replace("<xr:TypeId>", "<xr:TypeId xmlns:xr=\"urn:foreign\">"),
    ];
    for changed in probes {
        assert_ne!(changed, original);
        fs::write(&path, &changed).unwrap();
        reject_hidden_enum(profile, &stand, &saved, TARGET);
        assert_eq!(fs::read_to_string(&path).unwrap(), changed);
        fs::write(&path, &original).unwrap();
        profile.assert_files(&stand.0, None);
    }
    fs::remove_file(&path).unwrap();
    reject_hidden_enum(profile, &stand, &saved, TARGET);
    assert!(!path.exists());
    fs::write(path, original).unwrap();
    profile.assert_files(&stand.0, None);
}

fn enum_value(xml: &str, index: usize) -> &str {
    let start = xml.match_indices("<EnumValue ").nth(index).unwrap().0;
    let end = start + xml[start..].find("</EnumValue>").unwrap() + "</EnumValue>".len();
    &xml[start..end]
}

fn reject_hidden_enum(
    profile: &sample::Profile,
    stand: &super::TestDir,
    saved: &super::Value,
    catalog: &str,
) {
    use eska_project_core::project::metadata_edit::snapshot_bytes;

    let single = json_output(stand, "en", &profile.single(), None, true);
    let all = json_output(stand, "ru", &profile.all(), None, true);
    sample::assert_references(&single["result"], &all["result"], &[catalog]);
    let current = profile.request(&single["result"]["snapshot"]);
    for (args, input) in [(PREVIEW, &current), (DIRECT, &current), (APPLY, saved)] {
        let error = json_output(stand, "en", args, Some(input), false);
        assert_eq!(
            error["error"],
            json!({
                "kind":"creation_invalid",
                "details":{"field":"types","reason":"unknown_reference"}
            })
        );
    }
    if let Ok(bytes) = fs::read(stand.0.join(ENUM_FILE)) {
        let mut rebound = saved.clone();
        rebound["result"]["prepared"]["referenceSnapshots"][ENUM_TARGET] =
            json!(snapshot_bytes(&bytes));
        let error = json_output(stand, "ru", APPLY, Some(&rebound), false);
        assert_eq!(error["error"]["kind"], "creation_invalid");
    }
}

#[test]
fn enum_dimension_requires_an_unambiguous_exact_declaration_of_its_own_kind() {
    let profile = &ENUM_PROFILES[0];
    let stand = profile.fixture();
    let saved = profile.plan(&stand);
    let path = stand.0.join(CONFIG);
    let original = fs::read_to_string(&path).unwrap();
    for replacement in [
        String::new(),
        "<Enum>состоянияПроверки</Enum>".into(),
        format!("{DECLARATION}{DECLARATION}"),
        format!("{DECLARATION}<Enum>состоянияПроверки</Enum>"),
        "<Catalog>СостоянияПроверки</Catalog>".into(),
        format!("<Nested>{DECLARATION}</Nested>"),
    ] {
        let changed = original.replace(DECLARATION, &replacement);
        assert_ne!(original, changed);
        fs::write(&path, &changed).unwrap();
        reject_hidden_enum(profile, &stand, &saved, TARGET);
        assert_eq!(fs::read_to_string(&path).unwrap(), changed);
    }
    // Both targets are eligible independently, even with identical names.
    let catalog = stand.0.join(CATALOG);
    let catalog_xml = fs::read_to_string(&catalog).unwrap();
    let same_name = stand.0.join("src/Catalogs/СостоянияПроверки.xml");
    let same_name_xml = catalog_xml.replace("F_Slices", "СостоянияПроверки");
    let same_id = "catalog:СостоянияПроверки";
    fs::remove_file(&catalog).unwrap();
    fs::write(&same_name, &same_name_xml).unwrap();
    let changed = original.replace(
        "<Catalog>F_Slices</Catalog>",
        "<Catalog>СостоянияПроверки</Catalog>",
    );
    fs::write(&path, &changed).unwrap();
    let single = json_output(&stand, "en", &profile.single(), None, true);
    let all = json_output(&stand, "ru", &profile.all(), None, true);
    sample::assert_references(&single["result"], &all["result"], &[same_id, ENUM_TARGET]);
    let missing_enum = changed.replace(DECLARATION, "");
    fs::write(&path, &missing_enum).unwrap();
    reject_hidden_enum(profile, &stand, &saved, same_id);
    assert_eq!(fs::read_to_string(&path).unwrap(), missing_enum);
    assert_eq!(fs::read_to_string(&same_name).unwrap(), same_name_xml);
    fs::remove_file(same_name).unwrap();
    fs::write(catalog, catalog_xml).unwrap();
    fs::write(path, original).unwrap();
    profile.assert_files(&stand.0, None);
}

#[cfg(unix)]
#[test]
fn enum_dimension_requires_the_declared_file_even_for_identical_bytes() {
    let profile = &ENUM_PROFILES[0];
    let stand = profile.fixture();
    let saved = profile.plan(&stand);
    let path = stand.0.join(ENUM_FILE);
    let other = stand.0.join("src/Enums/Other.xml");
    fs::rename(&path, &other).unwrap();
    std::os::unix::fs::symlink(&other, &path).unwrap();
    reject_hidden_enum(profile, &stand, &saved, TARGET);
    assert!(path.is_symlink());
    fs::remove_file(&path).unwrap();
    fs::rename(other, path).unwrap();
    profile.assert_files(&stand.0, None);
}

#[test]
fn enum_dimension_hides_only_the_invalid_target_and_disables_when_neither_remains() {
    let profile = &ENUM_PROFILES[0];
    let stand = profile.fixture();
    let saved = profile.plan(&stand);
    let expected = profile.expected_output(&stand.0, &saved["result"]);
    let catalog = stand.0.join(CATALOG);
    let original = fs::read_to_string(&catalog).unwrap();
    let changed = original.replace(">true</Hierarchical>", ">false</Hierarchical>");
    assert_ne!(original, changed);
    fs::write(&catalog, &changed).unwrap();
    let single = json_output(&stand, "en", &profile.single(), None, true);
    let all = json_output(&stand, "ru", &profile.all(), None, true);
    sample::assert_references(&single["result"], &all["result"], &[ENUM_TARGET]);
    let path = stand.0.join(ENUM_FILE);
    let bytes = fs::read(&path).unwrap();
    fs::remove_file(&path).unwrap();
    let single = json_output(&stand, "en", &profile.single(), None, true);
    let all = json_output(&stand, "ru", &profile.all(), None, true);
    sample::assert_blocked(&single["result"], &all["result"]);
    assert_eq!(all["result"]["availableKinds"], json!(["resource"]));
    let input = profile.request(&single["result"]["snapshot"]);
    json_output(&stand, "ru", PREVIEW, Some(&input), false);
    assert_eq!(fs::read_to_string(&catalog).unwrap(), changed);
    assert!(!path.exists());
    fs::write(path, bytes).unwrap();
    // An unrelated catalog is not a dependency of the reviewed enum request.
    json_output(&stand, "en", APPLY, Some(&saved), true);
    assert_eq!(fs::read_to_string(&catalog).unwrap(), changed);
    fs::write(catalog, original).unwrap();
    profile.assert_files(&stand.0, Some(&expected));
}

#[test]
fn enum_dimension_rejects_two_individually_valid_enums() {
    let profile = &ENUM_PROFILES[0];
    let stand = profile.fixture();
    let config = stand.0.join(CONFIG);
    let original = fs::read_to_string(&config).unwrap();
    let changed = original.replace(DECLARATION, &format!("{DECLARATION}<Enum>Other</Enum>"));
    let other = stand.0.join("src/Enums/Other.xml");
    let source = fs::read_to_string(stand.0.join(ENUM_FILE)).unwrap();
    let mut copy = source.replace("СостоянияПроверки", "Other");
    let uuids = source
        .split(['"', '<', '>'])
        .filter(|part| part.len() == 36 && part.matches('-').count() == 4);
    for (i, uuid) in uuids.enumerate() {
        copy = copy.replace(uuid, &format!("11111111-1111-4111-8111-{i:012}"));
    }
    fs::write(&config, &changed).unwrap();
    fs::write(&other, &copy).unwrap();
    let single = json_output(&stand, "en", &profile.single(), None, true);
    let all = json_output(&stand, "ru", &profile.all(), None, true);
    sample::assert_references(
        &single["result"],
        &all["result"],
        &[TARGET, "enum:Other", ENUM_TARGET],
    );
    let mut input = profile.request(&single["result"]["snapshot"]);
    input["request"]["types"]
        .as_array_mut()
        .unwrap()
        .push(json!({"kind":"reference","object":"enum:Other"}));
    for args in [PREVIEW, DIRECT] {
        let error = json_output(&stand, "en", args, Some(&input), false);
        assert_eq!(error["error"]["kind"], "creation_invalid");
    }
    assert_eq!(fs::read_to_string(&config).unwrap(), changed);
    assert_eq!(fs::read_to_string(&other).unwrap(), copy);
    fs::remove_file(other).unwrap();
    fs::write(config, original).unwrap();
    profile.assert_files(&stand.0, None);
}

#[test]
fn enum_dimension_rejects_composite_and_wrong_reference_kinds() {
    for profile in &ENUM_PROFILES {
        let stand = profile.fixture();
        let schema = json_output(&stand, "en", &profile.single(), None, true);
        let valid = profile.request(&schema["result"]["snapshot"]);
        for types in [
            json!([
                {"kind":"reference","object":ENUM_TARGET},
                {"kind":"reference","object":ENUM_TARGET}
            ]),
            json!([
                {"kind":"reference","object":ENUM_TARGET},
                {"kind":"reference","object":TARGET}
            ]),
            json!([{"kind":"reference","object":"enum:состоянияПроверки"}]),
            json!([{"kind":"reference","object":"enum:Absent"}]),
            json!([{"kind":"reference","object":"catalog:СостоянияПроверки"}]),
            json!([{"kind":"reference","object":"document:F_RecorderOne"}]),
            json!([{"kind":"typeSet","object":ENUM_TARGET}]),
            json!([{"kind":"reference","object":"defined-type:СостоянияПроверки"}]),
            json!([{"kind":"boolean"}]),
        ] {
            let mut input = valid.clone();
            input["request"]["types"] = types;
            let error = json_output(&stand, "en", PREVIEW, Some(&input), false);
            assert_eq!(
                error,
                json_output(&stand, "ru", DIRECT, Some(&input), false)
            );
            profile.assert_files(&stand.0, None);
        }
    }
}

#[test]
fn enum_dimension_cannot_reuse_a_dependency_uuid_even_with_a_recomputed_output() {
    use eska_project_core::project::metadata_edit::snapshot;

    let profile = &ENUM_PROFILES[0];
    let stand = profile.fixture();
    // The manual root and recorder carry v5 UUIDs. Use valid v4 identities
    // to exercise collisions independently of the new field's version check.
    let root_id = "7af2c337-b335-4f4e-b388-7a959d931e55";
    let document_id = "889f9708-bb67-485c-a3b0-2137870b3802";
    let files = [
        (CONFIG, "7af2c337-b335-5f4e-b388-7a959d931e55", root_id),
        (
            sample::ONE,
            "889f9708-bb67-585c-a3b0-2137870b3802",
            document_id,
        ),
    ]
    .map(|(file, old, new)| {
        let path = stand.0.join(file);
        let xml = fs::read_to_string(&path).unwrap();
        assert!(xml.contains(old));
        let changed = xml.replace(old, new);
        fs::write(&path, &changed).unwrap();
        (path, xml, changed)
    });
    let saved = profile.plan(&stand);
    let plan = &saved["result"];
    let before = fs::read(stand.0.join(profile.register)).unwrap();
    let uuid = plan["prepared"]["identity"]["uuid"].as_str().unwrap();
    let original = profile.native_output(uuid);
    assert_eq!(
        plan["prepared"]["expectedOutputSnapshot"],
        snapshot(&original)
    );
    let fragment = plan["changes"][0]["replacement"].as_str().unwrap();
    for collision in [
        root_id,
        document_id,
        "a24fce7c-23ba-4a11-aa82-d07e473e7e52",
        "8a102450-1a12-41d0-af30-025bfe063881",
        "b19378f4-1672-4f33-94f8-b9dca337e606",
    ] {
        assert!([CONFIG, sample::ONE, ENUM_FILE].iter().any(|file| {
            fs::read_to_string(stand.0.join(file))
                .unwrap()
                .contains(collision)
        }));
        let mut forged = saved.clone();
        forged["result"]["prepared"]["identity"]["uuid"] = json!(collision);
        forged["result"]["prepared"]["expectedOutputSnapshot"] =
            json!(snapshot(&original.replace(uuid, collision)));
        forged["result"]["changes"][0]["replacement"] = json!(fragment.replace(uuid, collision));
        for args in [REVIEW, APPLY] {
            let error = json_output(&stand, "en", args, Some(&forged), false);
            assert_eq!(error["error"]["kind"], "creation_invalid");
            assert_eq!(error["error"]["details"]["field"], "identity");
            assert_eq!(error["error"]["details"]["reason"], "collision");
            for (path, _, changed) in &files {
                assert_eq!(&fs::read_to_string(path).unwrap(), changed);
            }
            assert_eq!(fs::read(stand.0.join(profile.register)).unwrap(), before);
        }
    }
    for (path, xml, _) in files {
        fs::write(path, xml).unwrap();
    }
    profile.assert_files(&stand.0, None);
}

#[test]
fn enum_dimension_rejects_changed_value_text_and_order() {
    for profile in &ENUM_PROFILES {
        let stand = profile.fixture();
        let saved = profile.plan(&stand);
        let path = stand.0.join(ENUM_FILE);
        let original = fs::read_to_string(&path).unwrap();
        let first = enum_value(&original, 0);
        let second = enum_value(&original, 1);
        let swapped = original
            .replacen(first, "<!-- first value -->", 1)
            .replacen(second, first, 1)
            .replacen("<!-- first value -->", second, 1);
        let changed_text = original.replace(
            first,
            &first.replace("<Comment/>", "<Comment>changed</Comment>"),
        );
        for changed in [changed_text, swapped] {
            assert_ne!(original, changed);
            fs::write(&path, &changed).unwrap();
            for args in [REVIEW, APPLY] {
                let error = json_output(&stand, "en", args, Some(&saved), false);
                assert_eq!(error["error"]["kind"], "property_conflict");
                assert_eq!(fs::read_to_string(&path).unwrap(), changed);
            }
            fs::write(&path, &original).unwrap();
            profile.assert_files(&stand.0, None);
        }
    }
}
