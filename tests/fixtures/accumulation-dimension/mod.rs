//! Byte-exact synthetic Designer 2.20 controls from 8.3.27.2342.
use eska_project_core::project::metadata_edit::{snapshot, snapshot_bytes};
use serde_json::{Value, json};
use std::{fs, path::Path};

const TURNOVERS: &str = "src/AccumulationRegisters/F_AccumTurnovers.xml";
pub const TARGET: &str = "catalog:F_Slices";
pub const REGISTER: &str = "src/AccumulationRegisters/F_AccumBalance.xml";
pub const CATALOG: &str = "src/Catalogs/F_Slices.xml";
pub const CONFIG: &str = "src/Configuration.xml";
pub const ONE: &str = "src/Documents/F_RecorderOne.xml";
pub const TWO: &str = "src/Documents/F_RecorderTwo.xml";

pub struct Profile {
    pub owner: &'static str,
    pub register: &'static str,
    balance: &'static [u8],
    turnovers: &'static [u8],
    probe: &'static [u8],
    native_v2: &'static str,
    pub native_uuid: &'static str,
}

pub const BALANCE_AUTOMATIC: Profile = Profile {
    owner: "accumulation-register:F_AccumBalance",
    register: REGISTER,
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

impl Profile {
    const fn files(&self) -> [(&'static str, &'static [u8]); 12] {
        [
            ("eska.toml", include_bytes!("eska.toml")),
            (CONFIG, include_bytes!("Configuration.xml")),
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
        ]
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
            "kind":"dimension","name":"SliceKey","types":[{"kind":"reference","object":TARGET}]}})
    }

    // Derive the sole permitted byte difference from the first preview, before apply.
    pub fn expected_output(&self, root: &Path, plan: &Value) -> String {
        self.assert_files(root, None);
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
        assert_eq!(self.native_v2.matches(self.native_uuid).count(), 1);
        let expected = self.native_v2.replacen(self.native_uuid, uuid, 1);
        let mut before = fs::read_to_string(root.join(self.register)).unwrap();
        assert_eq!(expected.len(), before.len() + 1057);
        assert_eq!(plan["snapshot"], snapshot(&before));
        assert_eq!(prepared["request"]["snapshot"], plan["snapshot"]);
        assert_eq!(prepared["request"]["owner"], self.owner);
        assert_eq!(prepared["request"]["kind"], "dimension");
        assert_eq!(
            prepared["request"]["types"],
            json!([{"kind":"reference","object":TARGET}])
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
            (TARGET, CATALOG),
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
        let offset = before.find("</Dimension>").unwrap() + "</Dimension>".len();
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
            assert_eq!(file_count(&root.join("src")), 11);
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
