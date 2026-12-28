//! Byte-exact synthetic Designer 2.20 controls from 8.3.27.2342.
use eska_project_core::project::metadata_edit::{snapshot, snapshot_bytes};
use serde_json::{Value, json};
use std::{fs, path::Path};

const TURNOVERS: &str = "src/AccumulationRegisters/F_AccumTurnovers.xml";
pub const ENUM_TARGET: &str = "enum:СостоянияПроверки";
pub const ENUM_FILE: &str = "src/Enums/СостоянияПроверки.xml";
pub const TARGET: &str = "catalog:F_Slices";
pub const REGISTER: &str = "src/AccumulationRegisters/F_AccumBalance.xml";
pub const CATALOG: &str = "src/Catalogs/F_Slices.xml";
pub const CONFIG: &str = "src/Configuration.xml";
pub const ONE: &str = "src/Documents/F_RecorderOne.xml";
pub const TWO: &str = "src/Documents/F_RecorderTwo.xml";

pub struct Profile {
    pub owner: &'static str,
    pub register: &'static str,
    pub target: &'static str,
    pub target_file: &'static str,
    configuration: &'static [u8],
    native_offset: Option<usize>,
    balance: &'static [u8],
    turnovers: &'static [u8],
    probe: &'static [u8],
    native_v2: &'static str,
    pub native_uuid: &'static str,
}

pub const BALANCE_AUTOMATIC: Profile = Profile {
    owner: "accumulation-register:F_AccumBalance",
    register: REGISTER,
    target: TARGET,
    target_file: CATALOG,
    configuration: include_bytes!("Configuration.xml"),
    native_offset: None,
    balance: include_bytes!("F_AccumBalance.xml"),
    turnovers: include_bytes!("F_AccumTurnovers.xml"),
    probe: include_bytes!("F_DimensionProbe.Balance.bsl"),
    native_v2: include_str!("F_AccumBalance.v2.xml"),
    native_uuid: "6423c73f-ec9e-5064-b67d-4ab16795016d",
};

const TURNOVERS_MANAGED: Profile = Profile {
    owner: "accumulation-register:F_AccumTurnovers",
    register: TURNOVERS,
    probe: include_bytes!("F_DimensionProbe.Turnovers.bsl"),
    native_v2: include_str!("F_AccumTurnovers.v2.xml"),
    native_uuid: "d66f1268-5c83-55fa-a183-b987e01bfb55",
    ..BALANCE_AUTOMATIC
};

pub const PROFILES: [Profile; 4] = [
    BALANCE_AUTOMATIC,
    Profile {
        balance: include_bytes!("F_AccumBalance.Managed.xml"),
        native_v2: include_str!("F_AccumBalance.Managed.v2.xml"),
        ..BALANCE_AUTOMATIC
    },
    TURNOVERS_MANAGED,
    Profile {
        turnovers: include_bytes!("F_AccumTurnovers.Automatic.xml"),
        native_v2: include_str!("F_AccumTurnovers.Automatic.v2.xml"),
        ..TURNOVERS_MANAGED
    },
];

const ENUM_BALANCE_AUTOMATIC: Profile = Profile {
    target: ENUM_TARGET,
    target_file: ENUM_FILE,
    configuration: include_bytes!("Enum.Configuration.xml"),
    probe: include_bytes!("Enum.F_DimensionProbe.Balance.bsl"),
    native_v2: include_str!("Enum.Balance-Automatic.v2.xml"),
    native_uuid: "7138aa29-cad8-5106-8ad9-479ae6a755d9",
    native_offset: Some(5210),
    ..BALANCE_AUTOMATIC
};

const ENUM_TURNOVERS_MANAGED: Profile = Profile {
    owner: "accumulation-register:F_AccumTurnovers",
    register: TURNOVERS,
    probe: include_bytes!("Enum.F_DimensionProbe.Turnovers.bsl"),
    native_v2: include_str!("Enum.Turnovers-Managed.v2.xml"),
    native_uuid: "6855394e-61fd-56b3-827e-cc5def339c06",
    native_offset: Some(5224),
    ..ENUM_BALANCE_AUTOMATIC
};

pub const ENUM_PROFILES: [Profile; 4] = [
    ENUM_BALANCE_AUTOMATIC,
    Profile {
        turnovers: include_bytes!("F_AccumTurnovers.Automatic.xml"),
        native_v2: include_str!("Enum.Turnovers-Automatic.v2.xml"),
        native_offset: Some(5226),
        ..ENUM_TURNOVERS_MANAGED
    },
    Profile {
        balance: include_bytes!("F_AccumBalance.Managed.xml"),
        native_v2: include_str!("Enum.Balance-Managed.v2.xml"),
        native_offset: Some(5208),
        ..ENUM_BALANCE_AUTOMATIC
    },
    ENUM_TURNOVERS_MANAGED,
];

impl Profile {
    fn files(&self) -> impl Iterator<Item = (&'static str, &'static [u8])> {
        let common: [(&str, &[u8]); 12] = [
            ("eska.toml", include_bytes!("eska.toml")),
            (CONFIG, self.configuration),
            (ONE, include_bytes!("F_RecorderOne.xml")),
            (TWO, include_bytes!("F_RecorderTwo.xml")),
            (REGISTER, self.balance),
            (TURNOVERS, self.turnovers),
            (CATALOG, include_bytes!("F_Slices.xml")),
            (
                "src/Catalogs/F_Buckets.xml",
                include_bytes!("F_Buckets.xml"),
            ),
            ("src/Languages/Русский.xml", include_bytes!("Русский.xml")),
            (
                "src/CommonModules/F_DimensionProbe.xml",
                include_bytes!("F_DimensionProbe.xml"),
            ),
            (
                "src/CommonModules/F_DimensionProbe/Ext/Module.bsl",
                self.probe,
            ),
            (
                "src/Ext/ManagedApplicationModule.bsl",
                include_bytes!("ManagedApplicationModule.bsl"),
            ),
        ];
        let enumeration = (self.target == ENUM_TARGET).then_some((
            ENUM_FILE,
            include_bytes!("СостоянияПроверки.xml").as_slice(),
        ));
        common.into_iter().chain(enumeration)
    }

    pub fn assert_schema(&self, single: &Value, all: &Value) {
        let ids: &[&str] = if self.target == ENUM_TARGET {
            &[TARGET, ENUM_TARGET]
        } else {
            &[TARGET]
        };
        assert_references(single, all, ids);
        if single["writable"] == true {
            let attribute = self.target == ENUM_TARGET
                && self.register == TURNOVERS
                && self.turnovers == include_bytes!("F_AccumTurnovers.Automatic.xml");
            assert_eq!(
                all["requestSchemas"].get("addAttribute").is_some(),
                attribute
            );
            assert_eq!(
                all["availableKinds"],
                if attribute {
                    json!(["resource", "dimension", "attribute"])
                } else {
                    json!(["resource", "dimension"])
                }
            );
        }
    }

    pub fn populate(&self, root: &Path) {
        for (name, bytes) in self.files() {
            let path = root.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, bytes).unwrap();
        }
    }

    pub fn request(&self, snapshot: &Value) -> Value {
        json!({"schemaVersion":1,"request":{"owner":self.owner,"snapshot":snapshot,
            "kind":"dimension","name":"SliceKey","types":[{"kind":"reference","object":self.target}]}})
    }

    pub fn native_output(&self, uuid: &str) -> String {
        assert_eq!(self.native_v2.matches(self.native_uuid).count(), 1);
        self.native_v2.replacen(self.native_uuid, uuid, 1)
    }

    // Derive the sole permitted byte difference from the first preview, before apply.
    pub fn expected_output(&self, root: &Path, plan: &Value) -> String {
        self.assert_files(root, None);
        assert_eq!(file_count(&root.join("src")), self.files().count() - 1);
        assert_eq!(
            Path::new(plan["source"]["value"].as_str().unwrap()),
            Path::new(self.register).strip_prefix("src").unwrap()
        );
        let prepared = &plan["prepared"];
        let uuid = prepared["identity"]["uuid"].as_str().unwrap();
        assert_eq!(uuid.len(), 36);
        assert_eq!(uuid.as_bytes()[14], b'4');
        assert!(matches!(uuid.as_bytes()[19], b'8' | b'9' | b'a' | b'b'));
        assert!(uuid.bytes().enumerate().all(|(i, byte)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                byte == b'-'
            } else {
                byte.is_ascii_hexdigit()
            }
        }));
        let expected = self.native_output(uuid);
        let mut before = fs::read_to_string(root.join(self.register)).unwrap();
        let insertion_size = if self.target == ENUM_TARGET {
            1080
        } else {
            1057
        };
        assert_eq!(expected.len(), before.len() + insertion_size);
        assert_eq!(plan["snapshot"], snapshot(&before));
        assert_eq!(prepared["request"]["snapshot"], plan["snapshot"]);
        assert_eq!(prepared["request"]["owner"], self.owner);
        assert_eq!(prepared["request"]["kind"], "dimension");
        assert_eq!(
            prepared["request"]["types"],
            json!([{"kind":"reference","object":self.target}])
        );
        let source = fs::canonicalize(root.join("src")).unwrap();
        assert_eq!(
            prepared["projectSnapshot"],
            snapshot_bytes(source.as_os_str().as_encoded_bytes())
        );
        assert_eq!(
            plan["objectId"],
            format!("{}/dimension:SliceKey", self.owner)
        );
        let refs = &prepared["referenceSnapshots"];
        assert_eq!(refs.as_object().unwrap().len(), 3);
        for (key, file) in [
            (self.target, self.target_file),
            ("document:F_RecorderOne", ONE),
            ("configuration:F_DimensionControl", CONFIG),
        ] {
            assert_eq!(
                refs[key],
                snapshot_bytes(&fs::read(root.join(file)).unwrap())
            );
        }
        let changes = plan["changes"].as_array().unwrap();
        assert_eq!(changes.len(), 1);
        let offset = before.rfind("</Dimension>").unwrap() + "</Dimension>".len();
        if let Some(native_offset) = self.native_offset {
            assert_eq!(offset, native_offset);
            let replacement = changes[0]["replacement"].as_str().unwrap();
            assert_eq!(replacement.len(), 1080);
            assert_eq!(replacement.matches("\r\n").count(), 33);
            assert!(replacement.starts_with("\r\n\t\t\t<Dimension "));
            assert_eq!(replacement.matches("<v8:Type>").count(), 1);
        }
        assert_eq!(changes[0]["range"], json!({"start":offset,"end":offset}));
        before.insert_str(offset, changes[0]["replacement"].as_str().unwrap());
        assert_eq!(before, expected);
        assert_eq!(prepared["expectedOutputSnapshot"], snapshot(&expected));
        expected
    }

    pub fn assert_files(&self, root: &Path, output: Option<&str>) {
        for (name, bytes) in self.files() {
            let actual = fs::read(root.join(name)).unwrap();
            if name == self.register
                && let Some(expected) = output
            {
                assert_eq!(String::from_utf8(actual).unwrap(), expected);
            } else {
                assert!(actual == bytes, "{name}");
            }
        }
        assert!(!root.join("src/ConfigDumpInfo.xml").exists());
        if output.is_some() {
            assert_eq!(file_count(&root.join("src")), self.files().count() - 1);
        }
    }
}

fn file_count(dir: &Path) -> usize {
    fs::read_dir(dir)
        .unwrap()
        .map(|entry| {
            let entry = entry.unwrap();
            let kind = entry.file_type().unwrap();
            if kind.is_dir() {
                file_count(&entry.path())
            } else {
                assert!(kind.is_file());
                1
            }
        })
        .sum()
}

/// Compare explicit and aggregate dimension discovery, including read-only RPC.
pub fn assert_references(single: &Value, all: &Value, ids: &[&str]) {
    assert_ne!(ids, &[] as &[&str]);
    assert!(ids.windows(2).all(|pair| pair[0] < pair[1]));
    for key in [
        "schemaVersion",
        "owner",
        "snapshot",
        "languages",
        "xmlContext",
    ] {
        assert_eq!(single[key], all[key], "{key}");
    }
    assert_eq!(single["kinds"], json!(["dimension"]));
    assert_eq!(all["defaultKind"], "resource");
    assert_eq!(all["kindRequired"], true);
    assert_eq!(single["writable"], all["writable"]);
    assert_eq!(all["kindOptions"][1]["value"], "dimension");
    assert_eq!(all["kindOptions"][1]["writable"], single["writable"]);
    assert_eq!(all["kindOptions"][1]["typeSet"], 1);
    assert_eq!(all["typeSets"][0]["referenceIds"], json!([]));
    assert_eq!(all["typeSets"][1]["referenceIds"], json!(ids));
    assert_eq!(single["references"].as_array().unwrap().len(), ids.len());
    assert_eq!(all["referencesById"].as_object().unwrap().len(), ids.len());
    for (reference, id) in single["references"].as_array().unwrap().iter().zip(ids) {
        assert_eq!(reference["object"], *id);
        assert_eq!(reference, &all["referencesById"][*id]);
        let (family, name) = id.split_once(':').unwrap();
        let kind = match family {
            "catalog" => "Catalog",
            "enum" => "Enum",
            _ => unreachable!(),
        };
        assert_eq!(reference["kind"], kind);
        assert_eq!(reference["name"], name);
        for locale in ["ru-RU", "en-US"] {
            assert!(
                reference["caption"][locale]
                    .as_str()
                    .is_some_and(|text| !text.is_empty())
            );
        }
        assert_eq!(
            reference["key"],
            json!({"namespace":"http://v8.1c.ru/8.1/data/enterprise/current-config",
                "name":format!("{kind}Ref.{name}")})
        );
    }
    let mut capabilities = single["capabilities"].as_object().unwrap().clone();
    for key in [
        "ownerKinds",
        "kinds",
        "kindOptions",
        "ownerOptions",
        "fieldCaptions",
    ] {
        capabilities.remove(key);
    }
    assert_eq!(json!(capabilities), all["typeSets"][1]["capabilities"]);
    let mut schemas = all.get("requestSchemas").cloned();
    if let Some(schemas) = &mut schemas {
        schemas.as_object_mut().unwrap().remove("addAttribute");
    }
    assert_eq!(single.get("requestSchemas"), schemas.as_ref());
    if single["writable"] == true {
        let expected = if all["requestSchemas"].get("addAttribute").is_some() {
            json!(["resource", "dimension", "attribute"])
        } else {
            json!(["resource", "dimension"])
        };
        assert_eq!(all["availableKinds"], expected);
        let types =
            &single["requestSchemas"]["add"]["properties"]["request"]["properties"]["types"];
        assert_eq!(types["minItems"], 1);
        assert_eq!(types["maxItems"], 1);
        assert_eq!(types["items"]["properties"]["kind"]["const"], "reference");
        assert_eq!(types["items"]["properties"]["object"]["enum"], json!(ids));
    } else {
        assert_eq!(single["writable"], false);
        assert_eq!(all["availableKinds"], json!([]));
        assert!(single.get("requestSchemas").is_none());
        assert!(all.get("requestSchemas").is_none());
    }
}

pub fn assert_blocked(single: &Value, all: &Value) {
    assert_eq!(single["writable"], false);
    assert_eq!(single["snapshot"], all["snapshot"]);
    assert_eq!(single["references"], json!([]));
    assert!(single.get("requestSchemas").is_none());
    assert!(all.get("requestSchemas").is_none());
    assert_eq!(all["kindOptions"][1]["value"], "dimension");
    assert_eq!(all["kindOptions"][1]["writable"], false);
    assert_eq!(all["referencesById"], json!({}));
    // Fully disabled fields can share a single empty type set.
    let index = usize::try_from(all["kindOptions"][1]["typeSet"].as_u64().unwrap()).unwrap();
    assert_eq!(all["typeSets"][index]["referenceIds"], json!([]));
    assert!(
        !all["availableKinds"]
            .as_array()
            .unwrap()
            .contains(&json!("dimension"))
    );
}

const fn namespace_probes(
    register: &'static str,
) -> [(&'static str, &'static str, &'static str); 20] {
    const CFG: &str = "http://v8.1c.ru/8.1/data/enterprise/current-config";
    [
        (register, CFG, "urn:foreign"),
        (CONFIG, CFG, "urn:foreign"),
        (CATALOG, CFG, "urn:foreign"),
        (ONE, CFG, "urn:foreign"),
        (
            register,
            r#" xmlns:cfg="http://v8.1c.ru/8.1/data/enterprise/current-config""#,
            "",
        ),
        (
            register,
            "<ChildObjects>",
            r#"<ChildObjects xmlns:cfg="urn:foreign">"#,
        ),
        (
            register,
            "<v8:Type>cfg:",
            r#"<v8:Type xmlns:cfg="urn:foreign">cfg:"#,
        ),
        (
            register,
            "<v8:Type>xs:",
            r#"<v8:Type xmlns:xs="urn:foreign">xs:"#,
        ),
        (register, "cfg:CatalogRef.", "xs:CatalogRef."),
        (
            register,
            "<v8:Type>cfg:",
            r#"<v8:Type xmlns:other="http://v8.1c.ru/8.1/data/enterprise/current-config">other:"#,
        ),
        (
            CONFIG,
            "<v8:Value ",
            r#"<v8:Value xmlns:app="urn:foreign" "#,
        ),
        (
            CATALOG,
            "<xr:GeneratedType name=\"CatalogRef.",
            r#"<xr:GeneratedType xmlns:xr="urn:foreign" name="CatalogRef."#,
        ),
        (ONE, "<Posting>", r#"<Posting xmlns="urn:foreign">"#),
        (
            ONE,
            "<RegisterRecords>",
            r#"<RegisterRecords xmlns="urn:foreign">"#,
        ),
        (ONE, "<xr:Item ", r#"<xr:Item xmlns:xsi="urn:foreign" "#),
        (ONE, "xr:MDObjectRef", "xs:MDObjectRef"),
        (register, "xmlns:cfg=", "xmlns:other="),
        (ONE, "<xr:Item ", r#"<xr:Item xmlns:xr="urn:foreign" "#),
        (
            register,
            "<ChildObjects>",
            r#"<ChildObjects xmlns:xsi="urn:foreign">"#,
        ),
        (register, "cfg:CatalogRef.", "bad:CatalogRef."),
    ]
}

// Exercise the same live project and first preview on every transport. Rebind
// even the expected output so snapshot checks alone cannot pass this test.
pub fn invalid_namespaces(
    profile: &Profile,
    root: &Path,
    reviewed: &Value,
    mut check: impl FnMut(&Value, &str),
) {
    let register = profile.register;
    for (file, from, to) in namespace_probes(register) {
        if file == CATALOG && profile.target != TARGET {
            // A malformed alternative does not block a valid enum request.
            continue;
        }
        let path = root.join(file);
        let original = fs::read_to_string(&path).unwrap();
        // RegisterRecords lists Balance first and Turnovers last.
        let pos = if file == ONE && register == TURNOVERS {
            original.rfind(from)
        } else {
            original.find(from)
        }
        .unwrap();
        let mut changed = original.clone();
        changed.replace_range(pos..pos + from.len(), to);
        assert_ne!(original, changed, "{file} {from}");
        fs::write(&path, &changed).unwrap();
        let mut forged = reviewed.clone();
        let digest = json!(snapshot(&changed));
        if file == register {
            let change = &mut forged["changes"][0];
            let offset = change["range"]["start"].as_u64().unwrap();
            let offset = usize::try_from(offset).unwrap();
            assert!(pos + from.len() <= offset);
            let offset = offset - from.len() + to.len();
            change["range"] = json!({"start":offset,"end":offset});
            let mut output = changed.clone();
            output.insert_str(offset, change["replacement"].as_str().unwrap());
            forged["prepared"]["expectedOutputSnapshot"] = json!(snapshot(&output));
            forged["prepared"]["request"]["snapshot"] = digest.clone();
            forged["snapshot"] = digest;
        } else {
            let key = match file {
                CONFIG => "configuration:F_DimensionControl",
                ONE => "document:F_RecorderOne",
                CATALOG => TARGET,
                _ => unreachable!(),
            };
            forged["prepared"]["referenceSnapshots"][key] = digest;
        }
        let refusal = if file == CATALOG {
            "creation_invalid"
        } else {
            "property_read_only"
        };
        check(&forged, refusal);
        assert_eq!(fs::read_to_string(&path).unwrap(), changed);
        fs::write(path, original).unwrap();
        profile.assert_files(root, None);
    }
}
