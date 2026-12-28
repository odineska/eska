//! Compare the actual files independently of the configured platform and UI language.

use super::{TestDir, Value, fixture, fs, json, json_output, output, use_always_fixture_for_kind};

fn context(root: &TestDir, args: &[&str]) -> Value {
    let ru = json_output(root, "ru", args, None, true);
    let en = json_output(root, "en", args, None, true);
    assert_eq!(ru["result"]["xmlContext"], en["result"]["xmlContext"]);
    if let ["form-schema", "--form", form] = args {
        super::form_projection::check(root, form, &en["result"]);
    }
    en["result"]["xmlContext"].clone()
}

fn configure(root: &TestDir, platform: &str) {
    fs::write(
        root.0.join("eska.toml"),
        format!("[project]\ntype='configuration'\n[build]\nplatform_version='{platform}'\n"),
    )
    .unwrap();
}

#[test]
fn xml_context_distinguishes_root_owner_form_and_build() {
    let root = fixture();
    configure(&root, "8.5.4.2072");
    let config = root.0.join("src/Configuration.xml");
    let xml = fs::read_to_string(&config).unwrap().replace(
        "<DefaultLanguage>",
        "<CompatibilityMode>Version8_3_27</CompatibilityMode><DefaultLanguage>",
    );
    fs::write(&config, &xml).unwrap();
    let (desc, path, owner, form) = use_always_fixture_for_kind(&root, "Document");
    fs::write(&desc, owner.replace("2.20", "2.21")).unwrap();
    fs::write(&path, form.replace("2.20", "2.22")).unwrap();

    let parent = context(&root, &["object-schema", "--parent", "document:Sale"]);
    assert_eq!(
        parent,
        json!({
            "sourceFormat":"designer-xml",
            "rootXmlVersion":"2.20", "rootXmlStatus":"known",
            "targetKind":"objectDescriptor", "targetXmlVersion":"2.21", "targetXmlStatus":"known",
            "mixedXml":true, "compatibilityMode":"Version8_3_27", "compatibilityModeStatus":"observed",
            "configuredPlatformVersion":"8.5.4.2072","editingProfile":"8.5.4","profileOrigin":"configured"
        })
    );
    assert_eq!(
        parent,
        context(&root, &["create-schema", "--owner", "document:Sale"])
    );
    let payload = context(&root, &["form-schema", "--form", "document:Sale/form:Card"]);
    assert_eq!(payload["targetKind"], "formPayload");
    assert_eq!(payload["targetXmlVersion"], "2.22");
    assert_eq!(
        payload["formOwnerXml"],
        json!({"status":"known","version":"2.21"})
    );
    assert_eq!(
        payload["formDescriptorXml"],
        json!({"status":"known","version":"2.20"})
    );
    assert_eq!(payload["mixedXml"], true);
    assert_eq!(payload["rootXmlVersion"], "2.20");
    assert_eq!(payload["configuredPlatformVersion"], "8.5.4.2072");

    let args = ["object-schema", "--kind", "queue"];
    let rejected = json_output(&root, "en", &args, None, false);
    assert_eq!(rejected["error"]["kind"], "object_unsupported");
    assert_eq!(
        rejected["error"]["details"]["xmlContext"],
        context(&root, &["object-schema"])
    );
    assert_eq!(fs::read_to_string(&config).unwrap(), xml);
    fs::write(&config, xml.replace("2.20", "2.22")).unwrap();
    let incompatible = json_output(&root, "en", &args, None, false);
    assert_eq!(
        incompatible["error"]["details"]["xmlContext"]["rootXmlVersion"],
        "2.22"
    );
    fs::write(
        &config,
        xml.replace("2.20", "2.22")
            .replace("Version8_3_27", "DontUse"),
    )
    .unwrap();
    let allowed = context(&root, &args);
    assert_eq!(allowed["compatibilityMode"], "DontUse");
    assert_eq!(allowed["targetXmlStatus"], "unavailable");
    assert_eq!(allowed["targetXmlVersion"], Value::Null);
    assert_eq!(allowed["mixedXml"], Value::Null);
}

#[test]
fn xml_context_distinguishes_fallback_from_an_explicit_base_series() {
    let root = fixture();
    let args = [
        "create-schema",
        "--owner",
        "document:Sale",
        "--kind",
        "attribute",
    ];
    let missing = context(&root, &args);
    assert_eq!(missing["profileOrigin"], "fallbackMissing");
    assert_eq!(missing["editingProfile"], "8.3.27");
    assert_eq!(missing["configuredPlatformVersion"], Value::Null);
    assert_eq!(missing["compatibilityMode"], Value::Null);
    assert_eq!(missing["compatibilityModeStatus"], "missing");
    assert_eq!(missing["mixedXml"], false);
    for (version, profile, origin) in [
        ("8.9.1.1", "8.3.27", "fallbackUnknown"),
        ("8.3.27.2342", "8.3.27", "configured"),
        ("8.5.1", "8.5.1", "configured"),
        ("8.5.4", "8.5.4", "configured"),
    ] {
        configure(&root, version);
        let observed = context(&root, &args);
        assert_eq!(observed["configuredPlatformVersion"], version);
        assert_eq!(observed["editingProfile"], profile);
        assert_eq!(observed["profileOrigin"], origin);
        assert_eq!(observed["targetXmlVersion"], "2.20");
    }
    configure(&root, "invalid");
    let static_schema = context(&root, &["create-schema"]);
    assert_eq!(static_schema["profileOrigin"], "unavailable");
    assert_eq!(static_schema["editingProfile"], Value::Null);
    assert_eq!(static_schema["rootXmlStatus"], "unavailable");
    assert_eq!(static_schema["compatibilityModeStatus"], "unavailable");
    assert!(json_output(&root, "ru", &args, None, false)["error"].is_object());
}

#[test]
fn xml_context_requires_one_native_compatibility_value() {
    let root = fixture();
    let path = root.0.join("src/Configuration.xml");
    let original = fs::read_to_string(&path).unwrap();
    for (properties, status, mode) in [
        (
            "<CompatibilityMode xmlns='urn:other'>DontUse</CompatibilityMode>",
            "missing",
            Value::Null,
        ),
        (
            "<CompatibilityMode>FutureMode</CompatibilityMode>",
            "observed",
            json!("FutureMode"),
        ),
        (
            "<CompatibilityMode>DontUse</CompatibilityMode><CompatibilityMode>Version8_5_4</CompatibilityMode>",
            "unavailable",
            Value::Null,
        ),
        (
            "<CompatibilityMode><Unknown/></CompatibilityMode>",
            "unavailable",
            Value::Null,
        ),
    ] {
        fs::write(
            &path,
            original.replace("</Properties>", &format!("{properties}</Properties>")),
        )
        .unwrap();
        for args in [
            &["object-schema"][..],
            &["create-schema", "--owner", "document:Sale"],
        ] {
            let result = json_output(&root, "en", args, None, true);
            let facts = &result["result"]["xmlContext"];
            assert_eq!(facts["compatibilityModeStatus"], status);
            assert_eq!(facts["compatibilityMode"], mode);
        }
    }
}

#[test]
fn xml_context_never_guesses_missing_malformed_or_unsupported_versions() {
    let root = fixture();
    let (desc, path, owner, form) = use_always_fixture_for_kind(&root, "Document");
    let config = root.0.join("src/Configuration.xml");
    let xml = fs::read_to_string(&config).unwrap();
    let object_args = ["create-schema", "--owner", "document:Sale"];
    let form_args = ["form-schema", "--form", "document:Sale/form:Card"];
    for (attribute, status, expected) in [
        ("", "missing", Value::Null),
        ("version='bad'", "malformed", Value::Null),
        ("version='9.99'", "unsupported", json!("9.99")),
    ] {
        for (file, original) in [(&config, &xml), (&desc, &owner), (&path, &form)] {
            fs::write(file, original.replace("version=\"2.20\"", attribute)).unwrap();
        }
        for args in [object_args, form_args] {
            let observed = context(&root, &args);
            assert_eq!(observed["rootXmlStatus"], status);
            assert_eq!(observed["targetXmlStatus"], status);
            assert_eq!(observed["rootXmlVersion"], expected);
            assert_eq!(observed["targetXmlVersion"], expected);
            assert_eq!(
                observed["mixedXml"],
                if expected.is_null() {
                    Value::Null
                } else {
                    json!(args == form_args)
                }
            );
        }
    }

    for (file, args, malformed, missing) in [
        (&path, form_args, "form_invalid_xml", "form_invalid"),
        (&desc, object_args, "xml_invalid", "source_missing"),
        (
            &config,
            ["object-schema", "--kind", "catalog"],
            "source_invalid",
            "source_missing",
        ),
    ] {
        fs::write(file, "<broken>").unwrap();
        for lang in ["ru", "en"] {
            let result = output(&root, lang, &args, None);
            assert_eq!(result.status.code(), Some(1));
            assert_eq!(result.stderr, b"");
            let value: Value = serde_json::from_slice(&result.stdout).unwrap();
            assert!(value.get("result").is_none());
            assert_eq!(value["error"]["kind"], malformed);
        }
        fs::remove_file(file).unwrap();
        assert_eq!(
            json_output(&root, "en", &args, None, false)["error"]["kind"],
            missing
        );
    }
}

#[test]
fn document_form_wizard_is_bound_to_the_owner_and_live_xml_context() {
    let root = fixture();
    configure(&root, "8.5.4.2072");
    let path = root.0.join("src/Documents/Sale.xml");
    let owner = fs::read_to_string(&path).unwrap().replace("2.20", "2.21");
    fs::write(&path, &owner).unwrap();
    let args = [
        "object-schema",
        "--parent",
        "document:Sale",
        "--kind",
        "form",
    ];
    let schema = json_output(&root, "ru", &args, None, true);
    assert_eq!(schema, json_output(&root, "en", &args, None, true));
    let result = &schema["result"];
    assert_eq!(result["xmlContext"]["mixedXml"], true);
    assert_eq!(result["xmlContext"]["editingProfile"], "8.5.4");
    let wizard = &result["documentFormWizard"];
    assert_eq!(wizard["owner"], result["parent"]);
    let schemas = &result["requestSchemas"];
    assert_eq!(
        schemas["create"]["properties"]["request"]["properties"]["operation"]["const"],
        "create"
    );
    let contract = &schemas["create-document-form"]["properties"]["request"];
    assert_eq!(contract["properties"]["owner"]["const"], wizard["owner"]);
    assert_eq!(contract["additionalProperties"], false);
    assert_eq!(contract["properties"]["fields"]["uniqueItems"], true);
    let presets = wizard["presets"].as_array().unwrap();
    assert_eq!(presets.len(), 2);
    for preset in presets {
        let fields: Vec<_> = preset["fields"]
            .as_array()
            .unwrap()
            .iter()
            .map(|field| &field["key"])
            .collect();
        let branch = contract["oneOf"]
            .as_array()
            .unwrap()
            .iter()
            .find(|branch| branch["properties"]["preset"]["const"] == preset["preset"])
            .unwrap();
        assert_eq!(
            branch["properties"]["fields"]["items"]["enum"],
            json!(fields)
        );
        let mut input = json!({"schemaVersion":1, "request":{
            "operation":"create-document-form", "owner":wizard["owner"], "name":preset["defaultName"],
            "preset":preset["preset"], "fields":fields, "makeDefault":true,
            "expectedDefault":preset["defaultForm"]
        }});
        let preview = [
            "create",
            "--dry-run",
            "--no-input",
            "--format=json",
            "--input=-",
        ];
        let plan = json_output(&root, "en", &preview, Some(&input), true);
        assert_eq!(plan["result"]["prepared"]["request"], input["request"]);
        input["request"]["expectedDefault"] = json!("Document.Sale.Form.Stale");
        let rejected = json_output(&root, "ru", &preview, Some(&input), false);
        assert_eq!(rejected["error"]["kind"], "property_conflict");
    }
    assert_eq!(fs::read_to_string(&path).unwrap(), owner);
    assert!(!root.0.join("src/Documents/Sale/Forms").exists());

    fs::write(&path, owner.replace("2.21", "9.99")).unwrap();
    for query in [
        &args[..],
        &[
            "object-schema",
            "--parent",
            "catalog:Goods",
            "--kind",
            "form",
        ],
        &["object-schema", "--parent", "document:Sale"],
        &["object-schema"],
    ] {
        let reply = json_output(&root, "en", query, None, true);
        let result = &reply["result"];
        assert!(result.get("documentFormWizard").is_none());
        assert!(
            result["requestSchemas"]
                .get("create-document-form")
                .is_none()
        );
        assert!(
            !result["operations"]
                .as_array()
                .unwrap()
                .contains(&json!("create-document-form"))
        );
    }
}
