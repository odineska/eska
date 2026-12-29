use super::accumulation_dimension::{APPLY, DIRECT, PREVIEW, REVIEW, check_default_resource};
use super::{TestDir, Value, fs, json, json_output, output};
#[path = "../../../../tests/fixtures/accumulation-attribute/mod.rs"]
mod sample;
use sample::{ENUM, ENUM_FILE, ONE, PROFILES, Profile, TWO};

fn fixture(profile: &Profile) -> TestDir {
    let stand = TestDir::new();
    profile.populate(&stand.0);
    stand
}

const fn single(profile: &Profile) -> [&str; 5] {
    [
        "create-schema",
        "--owner",
        profile.owner,
        "--kind",
        "attribute",
    ]
}

const fn all(profile: &Profile) -> [&str; 4] {
    ["create-schema", "--owner", profile.owner, "--all-kinds"]
}

fn first_plan(profile: &Profile, stand: &TestDir) -> Value {
    let schema = json_output(stand, "en", &single(profile), None, true);
    json_output(
        stand,
        "ru",
        PREVIEW,
        Some(&profile.request(&schema["result"]["snapshot"])),
        true,
    )
}

#[test]
fn accumulation_attribute_preserves_the_first_plan_and_exact_native_bytes_on_all_profiles() {
    for profile in &PROFILES {
        let stand = fixture(profile);
        let narrow = json_output(&stand, "en", &single(profile), None, true);
        let full = json_output(&stand, "ru", &all(profile), None, true);
        assert_eq!(
            narrow,
            json_output(&stand, "ru", &single(profile), None, true)
        );
        assert_eq!(full, json_output(&stand, "en", &all(profile), None, true));
        profile.assert_schema(&narrow["result"], &full["result"], true);
        let selected = &narrow["result"]["kindOptions"][0];
        assert!(selected.get("requestSchemaPointer").is_none());
        check_default_resource(&stand, profile.owner);
        let input = profile.request(&narrow["result"]["snapshot"]);
        let saved = json_output(&stand, "ru", PREVIEW, Some(&input), true);
        let expected = profile.expected_output(&stand.0, &saved["result"]);
        sample::without_enum(profile, &stand.0, || {
            let schema = json_output(&stand, "en", &single(profile), None, true);
            assert_eq!(schema["result"]["writable"], true);
            assert_eq!(schema["result"]["references"], json!([]));
            assert_eq!(saved, json_output(&stand, "en", REVIEW, Some(&saved), true));
        });
        let refused = json_output(&stand, "en", DIRECT, Some(&input), false);
        assert_eq!(refused["error"]["kind"], "creation_plan_required");
        assert_eq!(
            refused,
            json_output(&stand, "ru", DIRECT, Some(&input), false)
        );
        for (locale, text) in [
            ("ru", "Сначала проверьте добавление реквизита"),
            ("en", "Review the new attribute"),
        ] {
            let response = output(
                &stand,
                locale,
                &["add", "--input", "-", "--no-input"],
                Some(&input),
            );
            assert_eq!(response.status.code(), Some(1));
            assert_eq!(response.stdout, [] as [u8; 0]);
            assert!(String::from_utf8(response.stderr).unwrap().contains(text));
            profile.assert_files(&stand.0, None);
        }
        let explicit = fixture(profile);
        let mut flags = vec![
            "add",
            "attribute",
            "--owner",
            profile.owner,
            "--name",
            profile.name(),
            "--type",
        ];
        if profile.is_number() {
            flags.extend(["number", "--digits", "15", "--fraction-digits", "2"]);
        } else if profile.is_boolean() {
            flags.push("boolean");
        } else if profile.is_date() {
            flags.extend(["date", "--date-fractions", "date"]);
        } else {
            flags.extend(["reference", "--reference", ENUM]);
        }
        flags.extend(["--dry-run", "--no-input", "--format", "json"]);
        let plan = json_output(&explicit, "en", &flags, None, true);
        assert_eq!(
            plan["result"]["prepared"]["request"],
            saved["result"]["prepared"]["request"]
        );
        profile.expected_output(&explicit.0, &plan["result"]);
        assert_eq!(saved, json_output(&stand, "en", REVIEW, Some(&saved), true));
        profile.assert_files(&stand.0, None);
        let applied = json_output(&stand, "ru", APPLY, Some(&saved), true);
        assert_eq!(
            applied["result"]["uuid"],
            saved["result"]["prepared"]["identity"]["uuid"]
        );
        profile.assert_files(&stand.0, Some(&expected));
        if profile.is_primitive() {
            let schema = json_output(&stand, "en", &all(profile), None, true);
            assert!(
                !schema["result"]["availableKinds"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("attribute"))
            );
            assert!(
                schema["result"]["requestSchemas"]
                    .get("addAttribute")
                    .is_none()
            );
        }
        let replay = json_output(&stand, "en", APPLY, Some(&saved), false);
        assert_eq!(replay["error"]["kind"], "property_conflict");
        profile.assert_files(&stand.0, Some(&expected));
    }
}

#[test]
fn accumulation_attribute_rejects_stale_sources_old_wire_and_forged_plans_without_writing() {
    for profile in &PROFILES {
        let stand = fixture(profile);
        let saved = first_plan(profile, &stand);
        sample::stale_sources(profile, &stand.0, || {
            for args in [REVIEW, APPLY] {
                let error = json_output(&stand, "en", args, Some(&saved), false);
                assert_eq!(error["error"]["kind"], "property_conflict");
                assert_eq!(error, json_output(&stand, "ru", args, Some(&saved), false));
            }
        });
        sample::forged_plans(profile, &saved["result"], |plan| {
            let forged = json!({"schema_version":1,"result":plan});
            for args in [REVIEW, APPLY] {
                let error = json_output(&stand, "en", args, Some(&forged), false);
                sample::assert_collision_error(plan, &error["error"]);
                if plan["prepared"] == saved["result"]["prepared"] {
                    assert_eq!(error["error"]["kind"], "creation_input_invalid");
                    assert_eq!(error["error"]["details"]["field"], "plan");
                    assert_eq!(error["error"]["details"]["reason"], "invalid_result");
                }
                assert_eq!(error, json_output(&stand, "ru", args, Some(&forged), false));
                profile.assert_files(&stand.0, None);
            }
        });
        let foreign = fixture(profile);
        json_output(&foreign, "ru", APPLY, Some(&saved), false);
        profile.assert_files(&foreign.0, None);
        assert_eq!(saved, json_output(&stand, "en", REVIEW, Some(&saved), true));
    }
}

#[test]
fn accumulation_attribute_accepts_only_the_offered_type_and_no_unreviewed_settings() {
    for profile in &PROFILES {
        let stand = fixture(profile);
        let saved = first_plan(profile, &stand);
        let input = profile.request(&saved["result"]["snapshot"]);
        for types in profile.invalid_types() {
            let mut invalid = input.clone();
            invalid["request"]["types"] = types;
            for args in [PREVIEW, DIRECT] {
                let error = json_output(&stand, "en", args, Some(&invalid), false);
                if sample::invalid_wire_types(&invalid["request"]["types"]) {
                    assert_eq!(error["error"]["kind"], "creation_input_invalid");
                    assert_eq!(error["error"]["details"]["reason"], "invalid_request");
                } else {
                    assert_eq!(error["error"]["kind"], "creation_invalid");
                }
                assert_eq!(
                    error,
                    json_output(&stand, "ru", args, Some(&invalid), false)
                );
                profile.assert_files(&stand.0, None);
            }
        }
        for (key, value) in [
            ("indexing", json!("Index")),
            ("fillChecking", json!("ShowError")),
            ("useInTotals", json!(false)),
            ("denyIncompleteValues", json!(true)),
        ] {
            let mut invalid = input.clone();
            invalid["request"][key] = value;
            json_output(&stand, "en", PREVIEW, Some(&invalid), false);
            profile.assert_files(&stand.0, None);
        }
        for name in ["ProbeKey", "ProbeValue"] {
            let mut invalid = input.clone();
            invalid["request"]["name"] = json!(name);
            let error = json_output(&stand, "en", PREVIEW, Some(&invalid), false);
            assert_eq!(error["error"]["kind"], "creation_collision");
        }
        let mut structural = vec![json!({
            "operation":"create","kind":"Attribute","name":profile.name(),"parent":profile.owner
        })];
        if profile.offset != 4168 {
            structural.push(json!({
                "operation":"copy","name":profile.name(),"parent":profile.owner,
                "source":format!("{}/attribute:{}", profile.owner, if profile.is_primitive() { "PriorDate" } else { "PriorState" })
            }));
        }
        for request in structural {
            let input = json!({"schemaVersion":1,"request":request});
            json_output(
                &stand,
                "ru",
                &[
                    "create",
                    "--input",
                    "-",
                    "--dry-run",
                    "--no-input",
                    "--format",
                    "json",
                ],
                Some(&input),
                false,
            );
            profile.assert_files(&stand.0, None);
        }
    }
}

#[test]
fn accumulation_date_attribute_needs_prior_date_and_defaults_to_date_only() {
    let profile = &PROFILES[3];
    let stand = fixture(profile);
    let flags = [
        "add",
        "attribute",
        "--owner",
        profile.owner,
        "--name",
        profile.name(),
        "--type",
        "date",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let saved = json_output(&stand, "ru", &flags, None, true);
    profile.expected_output(&stand.0, &saved["result"]);
    for fraction in ["time", "date-time"] {
        let mut args = flags.to_vec();
        args.extend(["--date-fractions", fraction]);
        let refusal = json_output(&stand, "en", &args, None, false);
        assert_eq!(refusal["error"]["kind"], "creation_invalid");
        assert_eq!(refusal, json_output(&stand, "ru", &args, None, false));
        profile.assert_files(&stand.0, None);
    }

    // Without PriorDate the original first EnumRef row remains available.
    let owner = stand.0.join(profile.register);
    let before = fs::read_to_string(&owner).unwrap();
    let start = before.find("\r\n\t\t\t<Attribute ").unwrap();
    let mut changed = before;
    changed.replace_range(start..profile.offset, "");
    fs::write(&owner, &changed).unwrap();
    let schema = json_output(&stand, "en", &single(profile), None, true);
    let result = &schema["result"];
    assert_eq!(result["writable"], true);
    assert_eq!(result["references"][0]["object"], ENUM);
    assert_eq!(result["capabilities"]["primitiveTypes"], json!([]));
    let current = profile.request(&result["snapshot"]);
    json_output(&stand, "ru", PREVIEW, Some(&current), false);
    json_output(&stand, "en", APPLY, Some(&saved), false);
    assert_eq!(fs::read_to_string(&owner).unwrap(), changed);
}

fn unsupported_owners(original: &str) -> Vec<String> {
    let mut probes = vec![original.replace(
        ">true</EnableTotalsSplitting>",
        ">false</EnableTotalsSplitting>",
    )];
    probes.push(original.replace("version=\"2.20\"", "version=\"2.22\""));
    if original.contains(">Automatic</DataLockControlMode>") {
        probes.push(original.replace(">Turnovers</RegisterType>", ">Balance</RegisterType>"));
        probes.push(original.replace(
            ">Automatic</DataLockControlMode>",
            ">Managed</DataLockControlMode>",
        ));
    } else {
        probes.push(original.replace(
            ">Managed</DataLockControlMode>",
            ">Automatic</DataLockControlMode>",
        ));
        let start = original.find("\r\n\t\t\t<Attribute ").unwrap();
        let end = original[start..].find("</Attribute>").unwrap() + start + "</Attribute>".len();
        let mut first_attribute = original.to_owned();
        first_attribute.replace_range(start..end, "");
        probes.push(first_attribute);
    }
    if original.contains("<Name>PriorDate</Name>") {
        probes.push(original.replace(
            "<v8:DateFractions>Date</v8:DateFractions>",
            "<v8:DateFractions>Time</v8:DateFractions>",
        ));
    }
    probes
}

#[test]
fn accumulation_attribute_does_not_cross_native_profile_boundaries_or_replace_recorders() {
    for profile in &PROFILES {
        let stand = fixture(profile);
        let saved = first_plan(profile, &stand);
        let owner = stand.0.join(profile.register);
        let original = fs::read_to_string(&owner).unwrap();
        for changed in unsupported_owners(&original) {
            assert_ne!(original, changed);
            fs::write(&owner, &changed).unwrap();
            let schema = json_output(&stand, "en", &all(profile), None, true);
            assert!(
                !schema["result"]["availableKinds"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("attribute"))
            );
            let result = &schema["result"];
            let options = result["kindOptions"].as_array().unwrap();
            assert_eq!(options.len(), 2);
            assert!(result["requestSchemas"].get("addAttribute").is_none());
            for row in options {
                assert!(row.get("requestSchemaPointer").is_none());
            }
            let current = profile.request(&schema["result"]["snapshot"]);
            let error = json_output(&stand, "ru", PREVIEW, Some(&current), false);
            assert_eq!(error["error"]["kind"], "creation_invalid");
            assert_eq!(error["error"]["details"]["field"], "owner");
            json_output(&stand, "en", APPLY, Some(&saved), false);
            assert_eq!(fs::read_to_string(&owner).unwrap(), changed);
        }
        fs::write(&owner, original).unwrap();
        for file in [ONE, TWO] {
            let path = stand.0.join(file);
            let original = fs::read_to_string(&path).unwrap();
            let changed = original.replace(">Allow</Posting>", ">Deny</Posting>");
            assert_ne!(original, changed);
            fs::write(&path, &changed).unwrap();
            let schema = json_output(&stand, "en", &all(profile), None, true);
            assert!(
                !schema["result"]["availableKinds"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("attribute"))
            );
            json_output(&stand, "en", APPLY, Some(&saved), false);
            assert_eq!(fs::read_to_string(&path).unwrap(), changed);
            fs::write(path, original).unwrap();
        }
        sample::single_value_enum(profile, &stand.0, || {
            let schema = json_output(&stand, "en", &all(profile), None, true);
            let schema = &schema["result"];
            assert_eq!(schema["availableKinds"], json!(["resource", "dimension"]));
            assert_eq!(
                schema["typeSets"][1]["referenceIds"],
                json!(["catalog:F_Slices", ENUM])
            );
            let input = profile.request(&schema["snapshot"]);
            let error = json_output(&stand, "en", PREVIEW, Some(&input), false);
            assert_eq!(
                error["error"]["details"]["reason"],
                "accumulation_attribute_reference"
            );
            json_output(&stand, "ru", APPLY, Some(&saved), false);
        });
        if !profile.is_primitive() {
            // Value text is part of the reviewed target bytes.
            let path = stand.0.join(ENUM_FILE);
            let original = fs::read_to_string(&path).unwrap();
            let changed = original.replace("<Name>Второе</Name>", "<Name>Третье</Name>");
            fs::write(&path, &changed).unwrap();
            let error = json_output(&stand, "en", APPLY, Some(&saved), false);
            assert_eq!(error["error"]["kind"], "property_conflict");
            fs::write(path, original).unwrap();
        }
        profile.assert_files(&stand.0, None);
        assert_eq!(saved, json_output(&stand, "ru", REVIEW, Some(&saved), true));
    }
}

#[test]
fn accumulation_attribute_rechecks_each_dependency_lease_and_owner_permissions() {
    use eska_project_core::project::source_lock::SourceLease;
    for profile in [&PROFILES[0], &PROFILES[3], &PROFILES[4], &PROFILES[5]] {
        let stand = fixture(profile);
        let saved = first_plan(profile, &stand);
        for (_, file) in profile.dependencies() {
            let lease = SourceLease::acquire(&stand.0, &[stand.0.join(file)]).unwrap();
            let error = json_output(&stand, "en", APPLY, Some(&saved), false);
            assert_eq!(error["error"]["kind"], "property_edit_busy");
            profile.assert_files(&stand.0, None);
            drop(lease);
        }
        let path = stand.0.join(profile.register);
        let permissions = fs::metadata(&path).unwrap().permissions();
        let mut readonly = permissions.clone();
        readonly.set_readonly(true);
        fs::set_permissions(&path, readonly).unwrap();
        let result = output(&stand, "en", APPLY, Some(&saved));
        fs::set_permissions(&path, permissions).unwrap();
        assert!(!result.status.success());
        profile.assert_files(&stand.0, None);
        assert_eq!(saved, json_output(&stand, "ru", REVIEW, Some(&saved), true));
    }
}

#[cfg(unix)]
#[test]
fn accumulation_attribute_requires_original_paths_even_for_identical_bytes() {
    for profile in [&PROFILES[0], &PROFILES[3], &PROFILES[4], &PROFILES[5]] {
        let stand = fixture(profile);
        let saved = first_plan(profile, &stand);
        let input = profile.request(&saved["result"]["snapshot"]);
        let paths =
            std::iter::once(profile.register).chain(profile.dependencies().map(|(_, file)| file));
        for file in paths {
            let path = stand.0.join(file);
            let original = path.with_extension("original");
            let bytes = fs::read(&path).unwrap();
            fs::rename(&path, &original).unwrap();
            std::os::unix::fs::symlink(&original, &path).unwrap();
            let schema = json_output(&stand, "en", &single(profile), None, true);
            assert_eq!(schema["result"]["writable"], false, "{file}");
            assert_eq!(schema["result"]["references"], json!([]));
            for (args, data) in [(PREVIEW, &input), (REVIEW, &saved), (APPLY, &saved)] {
                json_output(&stand, "ru", args, Some(data), false);
                assert!(path.is_symlink());
                assert_eq!(fs::read(&original).unwrap(), bytes);
            }
            fs::remove_file(&path).unwrap();
            fs::rename(original, path).unwrap();
            profile.assert_files(&stand.0, None);
        }
    }
}
