//! Synthetic Designer 2.20 fixture-r1 descriptors from the 8.3.27.2342 migration control.
use serde_json::{Value, json};
use std::{fs, path::Path};

pub const OWNER: &str = "accumulation-register:F_AccumBalance";
pub const TARGET: &str = "catalog:F_Slices";
pub const REGISTER: &str = "src/AccumulationRegisters/F_AccumBalance.xml";
pub const CATALOG: &str = "src/Catalogs/F_Slices.xml";
pub const CONFIG: &str = "src/Configuration.xml";
pub const ONE: &str = "src/Documents/F_RecorderOne.xml";
pub const TWO: &str = "src/Documents/F_RecorderTwo.xml";

const FILES: &[(&str, &[u8])] = &[
    ("eska.toml", b"[project]\ntype = \"configuration\"\n"),
    (CONFIG, include_bytes!("Configuration.xml")),
    (ONE, include_bytes!("F_RecorderOne.xml")),
    (TWO, include_bytes!("F_RecorderTwo.xml")),
    (REGISTER, include_bytes!("F_AccumBalance.xml")),
    (CATALOG, include_bytes!("F_Slices.xml")),
    (
        "src/Catalogs/F_Buckets.xml",
        include_bytes!("F_Buckets.xml"),
    ),
    (
        "src/AccumulationRegisters/F_AccumTurnovers.xml",
        include_bytes!("F_AccumTurnovers.xml"),
    ),
    ("src/Languages/Русский.xml", include_bytes!("Русский.xml")),
    (
        "src/CommonModules/F_DimensionProbe.xml",
        include_bytes!("F_DimensionProbe.xml"),
    ),
    (
        "src/CommonModules/F_DimensionProbe/Ext/Module.bsl",
        b"// neighbor\r\n",
    ),
];

pub fn populate(root: &Path) {
    for (name, bytes) in FILES {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
}

pub fn request(snapshot: &Value) -> Value {
    json!({"schemaVersion":1,"request":{"owner":OWNER,"snapshot":snapshot,
        "kind":"dimension","name":"SliceKey","types":[{"kind":"reference","object":TARGET}]}})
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
    assert_eq!(all["typeSets"][1]["referenceIds"], json!([]));
    assert!(
        !all["availableKinds"]
            .as_array()
            .unwrap()
            .contains(&json!("dimension"))
    );
}

// Exercise the same live project and first preview on every transport. Rebind
// even the expected output so snapshot checks alone cannot pass this test.
pub fn invalid_namespaces(root: &Path, reviewed: &Value, mut check: impl FnMut(&Value)) {
    use eska_project_core::project::metadata_edit::snapshot;
    const CFG: &str = "http://v8.1c.ru/8.1/data/enterprise/current-config";
    for (file, from, to) in [
        (REGISTER, CFG, "urn:foreign"),
        (CONFIG, CFG, "urn:foreign"),
        (CATALOG, CFG, "urn:foreign"),
        (ONE, CFG, "urn:foreign"),
        (REGISTER, "xmlns:cfg=", "xmlns:other="),
        (
            REGISTER,
            "<ChildObjects>",
            "<ChildObjects xmlns:cfg='urn:foreign'>",
        ),
        (
            REGISTER,
            "<v8:Type>cfg:",
            "<v8:Type xmlns:cfg='urn:foreign'>cfg:",
        ),
        (
            REGISTER,
            "<v8:Type>xs:",
            "<v8:Type xmlns:xs='urn:foreign'>xs:",
        ),
        (REGISTER, "cfg:CatalogRef.", "xs:CatalogRef."),
        (
            REGISTER,
            "<v8:Type>cfg:",
            "<v8:Type xmlns:alias='http://v8.1c.ru/8.1/data/enterprise/current-config'>alias:",
        ),
        (CONFIG, "<v8:Value ", "<v8:Value xmlns:app='urn:foreign' "),
        (
            CATALOG,
            "<xr:GeneratedType name=\"CatalogRef.",
            "<xr:GeneratedType xmlns:xr='urn:foreign' name=\"CatalogRef.",
        ),
        (ONE, "<Posting>", "<Posting xmlns='urn:foreign'>"),
        (
            ONE,
            "<RegisterRecords>",
            "<RegisterRecords xmlns='urn:foreign'>",
        ),
        (ONE, "<xr:Item ", "<xr:Item xmlns:xsi='urn:foreign' "),
        (ONE, "xr:MDObjectRef", "xs:MDObjectRef"),
    ] {
        let path = root.join(file);
        let original = fs::read_to_string(&path).unwrap();
        let changed = original.replacen(from, to, 1);
        assert_ne!(original, changed, "{file} {from}");
        fs::write(&path, &changed).unwrap();
        let mut forged = reviewed.clone();
        let digest = json!(snapshot(&changed));
        if file == REGISTER {
            let change = &mut forged["changes"][0];
            let offset = change["range"]["start"].as_u64().unwrap();
            let offset = usize::try_from(offset).unwrap() + to.len() - from.len();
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
        check(&forged);
        assert_eq!(fs::read_to_string(&path).unwrap(), changed);
        fs::write(path, original).unwrap();
        assert_files(root, None);
    }
}

pub fn assert_files(root: &Path, uuid: Option<&str>) {
    for &(name, bytes) in FILES {
        let actual = fs::read(root.join(name)).unwrap();
        if name == REGISTER
            && let Some(uuid) = uuid
        {
            assert_eq!(uuid.len(), 36);
            assert_eq!(uuid.as_bytes()[14], b'4');
            let expected = include_str!("F_AccumBalance.v2.xml").replacen(
                "6423c73f-ec9e-5064-b67d-4ab16795016d",
                uuid,
                1,
            );
            assert_eq!(expected.len(), bytes.len() + 1057);
            assert_eq!(String::from_utf8(actual).unwrap(), expected);
        } else {
            assert!(actual == bytes, "{name}");
        }
    }
}
