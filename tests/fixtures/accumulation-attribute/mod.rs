//! Byte-exact accumulation attribute controls from Designer 8.3.27.2342, XML 2.20.
use eska_project_core::project::metadata_edit::{snapshot, snapshot_bytes};
use serde_json::{Value, json};
use std::{fs, path::Path};

pub const ENUM: &str = "enum:СостоянияПроверки";
pub const ENUM_FILE: &str = "src/Enums/СостоянияПроверки.xml";
pub const CATALOG: &str = "src/Catalogs/F_Buckets.xml";
pub const CONFIG: &str = "src/Configuration.xml";
pub const ONE: &str = "src/Documents/F_RecorderOne.xml";
pub const TWO: &str = "src/Documents/F_RecorderTwo.xml";
const CONFIG_CLASS: &str = "e3687481-0a87-462c-a166-9f34594f9bba";
const ENUM_COLLISIONS: [&str; 3] = [
    "a24fce7c-23ba-4a11-aa82-d07e473e7e52",
    "8a102450-1a12-41d0-af30-025bfe063881",
    "b19378f4-1672-4f33-94f8-b9dca337e606",
];
const BALANCE: &str = "src/AccumulationRegisters/F_AccumBalance.xml";
const TURNOVERS: &str = "src/AccumulationRegisters/F_AccumTurnovers.xml";

#[derive(Clone, Copy, PartialEq, Eq)]
enum AttributeType {
    Reference,
    Date,
    Boolean,
    Number,
}

pub struct Profile {
    pub owner: &'static str,
    pub register: &'static str,
    pub native_uuid: &'static str,
    pub offset: usize,
    attribute_type: AttributeType,
    balance: &'static [u8],
    turnovers: &'static [u8],
    probe: &'static [u8],
    native_v2: &'static str,
}

pub const PROFILES: [Profile; 6] = [
    Profile {
        owner: "accumulation-register:F_AccumTurnovers",
        register: TURNOVERS,
        native_uuid: "6fc53958-2fda-406d-8a5e-60598d69e346",
        offset: 5153,
        attribute_type: AttributeType::Reference,
        balance: include_bytes!("../accumulation-dimension/F_AccumBalance.xml"),
        turnovers: include_bytes!("Turnovers-Managed.v1.xml"),
        probe: include_bytes!("Turnovers-Managed.Probe.bsl"),
        native_v2: include_str!("Turnovers-Managed.v2.xml"),
    },
    Profile {
        owner: "accumulation-register:F_AccumTurnovers",
        register: TURNOVERS,
        native_uuid: "d4538c5f-2f57-4d4a-813c-b7d7454ae57e",
        offset: 4168,
        attribute_type: AttributeType::Reference,
        balance: include_bytes!("../accumulation-dimension/F_AccumBalance.xml"),
        turnovers: include_bytes!("../accumulation-dimension/F_AccumTurnovers.Automatic.xml"),
        probe: include_bytes!("Turnovers-Automatic.Probe.bsl"),
        native_v2: include_str!("Turnovers-Automatic.v2.xml"),
    },
    Profile {
        owner: "accumulation-register:F_AccumBalance",
        register: BALANCE,
        native_uuid: "331f9297-638f-4fac-b0ee-ed6643314b6d",
        offset: 5137,
        attribute_type: AttributeType::Reference,
        balance: include_bytes!("Balance-Managed.v1.xml"),
        turnovers: include_bytes!("../accumulation-dimension/F_AccumTurnovers.xml"),
        probe: include_bytes!("Balance-Managed.Probe.bsl"),
        native_v2: include_str!("Balance-Managed.v2.xml"),
    },
    Profile {
        owner: "accumulation-register:F_AccumTurnovers",
        register: TURNOVERS,
        native_uuid: "0ddcc120-7334-4ba0-be66-01ac024ac850",
        offset: 5224,
        attribute_type: AttributeType::Date,
        balance: include_bytes!("../accumulation-dimension/F_AccumBalance.xml"),
        turnovers: include_bytes!("Turnovers-Automatic-Date.v1.xml"),
        probe: include_bytes!("Turnovers-Automatic-Date.Probe.bsl"),
        native_v2: include_str!("Turnovers-Automatic-Date.v2.xml"),
    },
    Profile {
        owner: "accumulation-register:F_AccumTurnovers",
        register: TURNOVERS,
        native_uuid: "9af22e38-becb-4d43-978d-41f20e06e247",
        offset: 5224,
        attribute_type: AttributeType::Boolean,
        balance: include_bytes!("../accumulation-dimension/F_AccumBalance.xml"),
        turnovers: include_bytes!("Turnovers-Automatic-Date.v1.xml"),
        probe: include_bytes!("Turnovers-Automatic-Boolean.Probe.bsl"),
        native_v2: include_str!("Turnovers-Automatic-Boolean.v2.xml"),
    },
    Profile {
        owner: "accumulation-register:F_AccumTurnovers",
        register: TURNOVERS,
        native_uuid: "6fd4e158-862c-4e0d-8752-fd379cc3efbd",
        offset: 5224,
        attribute_type: AttributeType::Number,
        balance: include_bytes!("../accumulation-dimension/F_AccumBalance.xml"),
        turnovers: include_bytes!("Turnovers-Automatic-Date.v1.xml"),
        probe: include_bytes!("Turnovers-Automatic-Number.Probe.bsl"),
        native_v2: include_str!("Turnovers-Automatic-Number.v2.xml"),
    },
];

fn number() -> Value {
    json!({"kind":"number","digits":15,"fractionDigits":2,"nonNegative":false})
}

impl Profile {
    pub fn is_primitive(&self) -> bool {
        self.attribute_type != AttributeType::Reference
    }

    pub fn is_date(&self) -> bool {
        self.attribute_type == AttributeType::Date
    }

    pub fn is_boolean(&self) -> bool {
        self.attribute_type == AttributeType::Boolean
    }

    pub fn is_number(&self) -> bool {
        self.attribute_type == AttributeType::Number
    }

    pub const fn name(&self) -> &'static str {
        match self.attribute_type {
            AttributeType::Reference => "ProbeState",
            AttributeType::Date => "ProbeDate",
            AttributeType::Boolean => "ProbeBoolean",
            AttributeType::Number => "ProbeNumber",
        }
    }

    pub fn dependencies(&self) -> impl Iterator<Item = (&'static str, &'static str)> {
        [
            ("configuration:F_DimensionControl", CONFIG),
            ("document:F_RecorderOne", ONE),
            ("document:F_RecorderTwo", TWO),
            ("catalog:F_Buckets", CATALOG),
        ]
        .into_iter()
        .chain((!self.is_primitive()).then_some((ENUM, ENUM_FILE)))
    }

    pub fn invalid_types(&self) -> Vec<Value> {
        let mut invalid = vec![
            json!([]),
            json!([{"kind":"reference","object":"catalog:F_Slices"}]),
            json!([{"kind":"reference","object":"document:F_RecorderOne"}]),
            json!([{"kind":"reference","object":ENUM},{"kind":"reference","object":ENUM}]),
            json!([{"kind":"reference","object":ENUM},{"kind":"boolean"}]),
            json!([{"kind":"typeSet","object":ENUM}]),
            json!([{"kind":"reference","object":"enum:состоянияПроверки"}]),
            json!([{"kind":"date"}]),
            json!([{"kind":"date","fractions":"time"}]),
            json!([{"kind":"date","fractions":"dateTime"}]),
            json!([{"kind":"date","fractions":"date"},{"kind":"date","fractions":"date"}]),
            json!([{"kind":"date","fractions":"date"},{"kind":"reference","object":ENUM}]),
            json!([{"kind":"boolean","fractions":"date"}]),
            json!([{"kind":"boolean","object":ENUM}]),
            json!([{"kind":"boolean","digits":10}]),
            json!([{"kind":"boolean","fractionDigits":0}]),
            json!([{"kind":"boolean","length":10}]),
            json!([{"kind":"boolean","allowedSign":"any"}]),
            json!([{"kind":"boolean"},{"kind":"boolean"}]),
            json!([{"kind":"date","fractions":"date"},{"kind":"boolean"}]),
        ];
        if self.is_number() {
            for key in ["digits", "fractionDigits", "nonNegative"] {
                let mut missing = number();
                missing.as_object_mut().unwrap().remove(key);
                invalid.push(json!([missing]));
            }
            for (key, value) in [
                ("digits", json!(14)),
                ("digits", json!(16)),
                ("fractionDigits", json!(1)),
                ("fractionDigits", json!(3)),
                ("nonNegative", json!(true)),
                ("allowedSign", json!("Any")),
            ] {
                let mut changed = number();
                changed[key] = value;
                invalid.push(json!([changed]));
            }
            invalid.push(json!([number(), {"kind":"boolean"}]));
            invalid.push(json!([number(), number()]));
        }
        if self.is_primitive() {
            invalid.push(json!([{"kind":"reference","object":ENUM}]));
        } else {
            invalid.push(json!([{"kind":"date","fractions":"date"}]));
            invalid.push(json!([{"kind":"boolean"}]));
            invalid.push(json!([number()]));
        }
        invalid
    }

    const fn files(&self) -> [(&'static str, &'static [u8]); 13] {
        [
            (
                "eska.toml",
                include_bytes!("../accumulation-dimension/eska.toml"),
            ),
            (
                CONFIG,
                include_bytes!("../accumulation-dimension/Enum.Configuration.xml"),
            ),
            (
                ONE,
                include_bytes!("../accumulation-dimension/F_RecorderOne.xml"),
            ),
            (
                TWO,
                include_bytes!("../accumulation-dimension/F_RecorderTwo.xml"),
            ),
            (BALANCE, self.balance),
            (TURNOVERS, self.turnovers),
            (
                "src/Catalogs/F_Slices.xml",
                include_bytes!("../accumulation-dimension/F_Slices.xml"),
            ),
            (
                CATALOG,
                include_bytes!("../accumulation-dimension/F_Buckets.xml"),
            ),
            (
                ENUM_FILE,
                include_bytes!("../accumulation-dimension/СостоянияПроверки.xml"),
            ),
            (
                "src/Languages/Русский.xml",
                include_bytes!("../accumulation-dimension/Русский.xml"),
            ),
            (
                "src/CommonModules/F_DimensionProbe.xml",
                include_bytes!("../accumulation-dimension/F_DimensionProbe.xml"),
            ),
            (
                "src/CommonModules/F_DimensionProbe/Ext/Module.bsl",
                self.probe,
            ),
            (
                "src/Ext/ManagedApplicationModule.bsl",
                include_bytes!("Turnovers-Managed.ManagedApplicationModule.bsl"),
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

    pub fn request(&self, owner_snapshot: &Value) -> Value {
        let member = match self.attribute_type {
            AttributeType::Reference => json!({"kind":"reference","object":ENUM}),
            AttributeType::Date => json!({"kind":"date","fractions":"date"}),
            AttributeType::Boolean => json!({"kind":"boolean"}),
            AttributeType::Number => number(),
        };
        json!({"schemaVersion":1,"request":{"owner":self.owner,"snapshot":owner_snapshot,
            "kind":"attribute","name":self.name(),"types":[member]}})
    }

    fn assert_capabilities(&self, caps: &Value) {
        assert_eq!(caps["allowedLength"], json!([]));
        if !self.is_primitive() {
            assert_eq!(caps["allowedSign"], json!([]));
            assert_eq!(caps["limits"], json!({"nameUtf16Max":80}));
            assert!(caps.get("numberQualifiers").is_none());
            assert_eq!(caps["primitiveTypes"], json!([]));
            assert_eq!(caps["dateFractions"], json!([]));
            return;
        }
        let primitive = caps["primitiveTypes"].as_array().unwrap();
        assert_eq!(primitive.len(), 3);
        assert_eq!(
            primitive[0]["key"],
            json!({"namespace":"http://www.w3.org/2001/XMLSchema","name":"dateTime"})
        );
        assert_eq!(
            primitive[0]["default"],
            json!({"kind":"date","fractions":"date"})
        );
        assert_eq!(
            primitive[1]["key"],
            json!({"namespace":"http://www.w3.org/2001/XMLSchema","name":"boolean"})
        );
        assert_eq!(primitive[1]["default"], json!({"kind":"boolean"}));
        assert_eq!(
            primitive[2]["key"],
            json!({"namespace":"http://www.w3.org/2001/XMLSchema","name":"decimal"})
        );
        assert_eq!(primitive[2]["default"], number());
        assert_eq!(
            caps["numberQualifiers"],
            json!([{"digits":15,"fractionDigits":2,"nonNegative":false}])
        );
        assert_eq!(
            caps["limits"],
            json!({"nameUtf16Max":80,"numberDigitsMin":15,"numberDigitsMax":15})
        );
        assert_eq!(caps["allowedSign"].as_array().unwrap().len(), 1);
        assert_eq!(caps["allowedSign"][0]["value"], false);
        let fractions = caps["dateFractions"].as_array().unwrap();
        assert_eq!(fractions.len(), 1);
        assert_eq!(fractions[0]["value"], "date");
        for lang in ["ru-RU", "en-US"] {
            assert_ne!(
                caps["allowedSign"][0]["caption"][lang].as_str().unwrap(),
                ""
            );
            assert_ne!(fractions[0]["caption"][lang].as_str().unwrap(), "");
            for row in primitive {
                assert_ne!(row["caption"][lang].as_str().unwrap(), "");
            }
        }
    }

    pub fn assert_schema(&self, single: &Value, all: &Value, writable: bool) {
        assert_eq!(single["owner"], self.owner);
        for key in [
            "schemaVersion",
            "owner",
            "snapshot",
            "languages",
            "xmlContext",
        ] {
            assert_eq!(single[key], all[key], "{key}");
        }
        assert_eq!(single["kinds"], json!(["attribute"]));
        assert_eq!(single["writable"], writable);
        assert_eq!(all["defaultKind"], "resource");
        assert_eq!(all["kindRequired"], true);
        let options = all["kindOptions"].as_array().unwrap();
        assert_eq!(
            options
                .iter()
                .map(|kind| kind["value"].as_str().unwrap())
                .collect::<Vec<_>>(),
            ["resource", "dimension", "attribute"]
        );
        let attribute = &options[2];
        assert_eq!(attribute["writable"], writable);
        let index = usize::try_from(attribute["typeSet"].as_u64().unwrap()).unwrap();
        let types = &all["typeSets"][index];
        if self.is_primitive() {
            assert_eq!(types["referenceIds"], json!([]));
            assert_eq!(single["references"], json!([]));
        } else {
            assert_eq!(types["referenceIds"], json!([ENUM]));
            assert_eq!(single["references"].as_array().unwrap().len(), 1);
            assert_eq!(single["references"][0]["object"], ENUM);
            assert_eq!(single["references"][0]["kind"], "Enum");
            assert_eq!(single["references"][0], all["referencesById"][ENUM]);
        }
        let dimension_index = usize::try_from(options[1]["typeSet"].as_u64().unwrap()).unwrap();
        assert_eq!(
            all["typeSets"][dimension_index]["referenceIds"],
            json!(["catalog:F_Slices", ENUM])
        );
        for caps in [&single["capabilities"], &types["capabilities"]] {
            self.assert_capabilities(caps);
        }
        let captions = &single["capabilities"]["fieldCaptions"];
        for key in ["digits", "fractionDigits", "nonNegative"] {
            assert_eq!(captions.get(key).is_some(), self.is_primitive());
            if self.is_primitive() {
                assert_eq!(captions[key], all["fieldCaptions"][key]);
            }
        }
        assert_eq!(captions.get("fractions").is_some(), self.is_primitive());
        assert_eq!(
            captions.get("fractions"),
            all["fieldCaptions"].get("fractions")
        );
        for option in &options[..2] {
            let index = usize::try_from(option["typeSet"].as_u64().unwrap()).unwrap();
            assert_eq!(
                all["typeSets"][index]["capabilities"]["dateFractions"],
                json!([])
            );
        }
        if writable {
            assert_eq!(
                all["availableKinds"],
                json!(["resource", "dimension", "attribute"])
            );
            let add = &single["requestSchemas"]["add"];
            assert_eq!(add, &all["requestSchemas"]["addAttribute"]);
            let request = &add["properties"]["request"]["properties"];
            assert_eq!(request["kind"]["const"], "attribute");
            let dimension = &all["requestSchemas"]["add"]["properties"]["request"]["properties"];
            assert_eq!(dimension["kind"]["const"], "dimension");
            let types = &request["types"];
            assert_eq!(types["minItems"], 1);
            assert_eq!(types["maxItems"], 1);
            if self.is_primitive() {
                Self::assert_scalar_items(&types["items"]);
            } else {
                assert_eq!(
                    types["items"]["properties"]["object"]["enum"],
                    json!([ENUM])
                );
            }
        } else {
            assert_eq!(all["availableKinds"], json!([]));
            assert!(single.get("requestSchemas").is_none());
            assert!(all.get("requestSchemas").is_none());
        }
    }

    fn assert_scalar_items(items: &Value) {
        assert_eq!(
            items,
            &json!({"oneOf":[
                {"type":"object","additionalProperties":false,"required":["kind","fractions"],
                    "properties":{"kind":{"const":"date"},"fractions":{"const":"date"}}},
                {"type":"object","additionalProperties":false,"required":["kind"],
                    "properties":{"kind":{"const":"boolean"}}},
                {"type":"object","additionalProperties":false,
                    "required":["kind","digits","fractionDigits","nonNegative"],
                    "properties":{"kind":{"const":"number"},"digits":{"const":15},
                        "fractionDigits":{"const":2},"nonNegative":{"const":false}}}
            ]})
        );
    }

    const fn fragment_len(&self) -> usize {
        match self.attribute_type {
            AttributeType::Reference => 987,
            AttributeType::Date => 1056,
            AttributeType::Boolean => 953,
            AttributeType::Number => 1139,
        }
    }

    pub fn native_output(&self, uuid: &str) -> String {
        assert_eq!(self.native_v2.matches(self.native_uuid).count(), 1);
        self.native_v2.replacen(self.native_uuid, uuid, 1)
    }

    pub fn expected_output(&self, root: &Path, plan: &Value) -> String {
        self.assert_files(root, None);
        let prepared = &plan["prepared"];
        let uuid = prepared["identity"]["uuid"].as_str().unwrap();
        assert_eq!(uuid.len(), 36);
        assert_ne!(uuid, self.native_uuid);
        assert_eq!(uuid.as_bytes()[14], b'4');
        assert!(matches!(uuid.as_bytes()[19], b'8' | b'9' | b'a' | b'b'));
        let expected = self.native_output(uuid);
        let mut before = fs::read_to_string(root.join(self.register)).unwrap();
        assert_eq!(expected.len(), before.len() + self.fragment_len());
        assert_eq!(plan["snapshot"], snapshot(&before));
        let mut request = self.request(&plan["snapshot"])["request"].clone();
        request["synonyms"] = json!([]);
        request["comment"] = json!("");
        assert_eq!(prepared["request"], request);
        let source = fs::canonicalize(root.join("src")).unwrap();
        assert_eq!(
            prepared["projectSnapshot"],
            snapshot_bytes(source.as_os_str().as_encoded_bytes())
        );
        assert_eq!(
            plan["objectId"],
            format!("{}/attribute:{}", self.owner, self.name())
        );
        assert_eq!(
            Path::new(plan["source"]["value"].as_str().unwrap()),
            Path::new(self.register).strip_prefix("src").unwrap()
        );
        let refs = &prepared["referenceSnapshots"];
        assert_eq!(refs.as_object().unwrap().len(), self.dependencies().count());
        for (key, file) in self.dependencies() {
            assert_eq!(
                refs[key],
                snapshot_bytes(&fs::read(root.join(file)).unwrap())
            );
        }
        if self.is_primitive() {
            assert!(refs.get(ENUM).is_none());
            let prior = before.find("<Name>PriorDate</Name>").unwrap();
            let dimension = before.find("<Dimension ").unwrap();
            assert!(prior < self.offset && self.offset < dimension);
            assert!(before.find("<Resource ").unwrap() < prior);
        }
        let changes = plan["changes"].as_array().unwrap();
        assert_eq!(changes.len(), 1);
        assert_eq!(
            changes[0]["range"],
            json!({"start":self.offset,"end":self.offset})
        );
        let fragment = changes[0]["replacement"].as_str().unwrap();
        assert_eq!(fragment.len(), self.fragment_len());
        assert_eq!(
            fragment.matches("\r\n").count(),
            match self.attribute_type {
                AttributeType::Date => 34,
                AttributeType::Number => 36,
                _ => 31,
            }
        );
        assert_eq!(
            fragment
                .matches("<FillChecking>DontCheck</FillChecking>")
                .count(),
            1
        );
        assert!(fragment.contains(concat!(
            "<ChoiceHistoryOnInput>Auto</ChoiceHistoryOnInput>\r\n",
            "\t\t\t\t\t<Indexing>DontIndex</Indexing>\r\n",
            "\t\t\t\t\t<FullTextSearch>Use</FullTextSearch>"
        )));
        if self.is_boolean() {
            assert!(fragment.contains("<v8:Type>xs:boolean</v8:Type>"));
            assert!(!fragment.contains("Qualifiers"));
        }
        assert_eq!(fragment.contains("NumberQualifiers"), self.is_number());
        for forbidden in [
            "DenyIncompleteValues",
            "UseInTotals",
            "DefaultValue",
            "FillValue",
        ] {
            assert!(!fragment.contains(forbidden));
        }
        before.insert_str(self.offset, fragment);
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
                assert_eq!(actual, expected.as_bytes());
            } else {
                assert_eq!(actual, bytes, "{name}");
            }
        }
        assert!(!root.join("src/ConfigDumpInfo.xml").exists());
        assert_eq!(file_count(&root.join("src")), self.files().len() - 1);
    }
}

/// Malformed requests are rejected before checking the owner's type matrix.
pub fn invalid_wire_types(types: &Value) -> bool {
    let first = &types[0];
    first["kind"] == "typeSet"
        || (first["kind"] == "number" && first.as_object().is_some_and(|fields| fields.len() != 4))
        || (first["kind"] == "boolean" && first.as_object().is_some_and(|fields| fields.len() > 1))
}

/// Reuse the first plan on every transport; never generate a replacement identity.
pub fn stale_sources(profile: &Profile, root: &Path, mut reject: impl FnMut()) {
    for file in
        std::iter::once(profile.register).chain(profile.dependencies().map(|(_, file)| file))
    {
        let path = root.join(file);
        let original = fs::read(&path).unwrap();
        let mut changed = original.clone();
        changed.extend_from_slice(b"<!-- changed -->");
        fs::write(&path, &changed).unwrap();
        reject();
        assert_eq!(fs::read(&path).unwrap(), changed);
        fs::write(path, original).unwrap();
        profile.assert_files(root, None);
    }
}

/// Primitive eligibility and reviewed plans do not depend on an unrelated enum file.
pub fn without_enum(profile: &Profile, root: &Path, mut check: impl FnMut()) {
    if !profile.is_primitive() {
        return;
    }
    let path = root.join(ENUM_FILE);
    let original = fs::read(&path).unwrap();
    fs::remove_file(&path).unwrap();
    check();
    assert!(!path.exists());
    fs::write(path, original).unwrap();
    profile.assert_files(root, None);
}

/// Mutate the selected enum only. A one-value enum remains a dimension choice.
pub fn single_value_enum(profile: &Profile, root: &Path, mut reject: impl FnMut()) {
    if profile.is_primitive() {
        return;
    }
    let path = root.join(ENUM_FILE);
    let original = fs::read_to_string(&path).unwrap();
    let start = original.rfind("<EnumValue ").unwrap();
    let end = original.rfind("</EnumValue>").unwrap() + "</EnumValue>".len();
    let mut changed = original.clone();
    changed.replace_range(start..end, "");
    fs::write(&path, &changed).unwrap();
    reject();
    assert_eq!(fs::read_to_string(&path).unwrap(), changed);
    fs::write(path, original).unwrap();
    profile.assert_files(root, None);
}

pub fn forged_plans(profile: &Profile, plan: &Value, mut reject: impl FnMut(&Value)) {
    let uuid = plan["prepared"]["identity"]["uuid"].as_str().unwrap();
    let fragment = plan["changes"][0]["replacement"].as_str().unwrap();
    // Enum identities are only reviewed for a reference. The root is always pinned.
    let collisions: &[&str] = if profile.is_primitive() {
        &[CONFIG_CLASS]
    } else {
        &ENUM_COLLISIONS
    };
    for &collision in collisions {
        let mut forged = plan.clone();
        forged["prepared"]["identity"]["uuid"] = json!(collision);
        forged["prepared"]["expectedOutputSnapshot"] =
            json!(snapshot(&profile.native_output(collision)));
        forged["changes"][0]["replacement"] = json!(fragment.replace(uuid, collision));
        reject(&forged);
    }
    for key in ["projectSnapshot", "referenceSnapshots"] {
        let mut old_wire = plan.clone();
        old_wire["prepared"].as_object_mut().unwrap().remove(key);
        reject(&old_wire);
    }
    for (key, _) in profile.dependencies() {
        let mut missing = plan.clone();
        missing["prepared"]["referenceSnapshots"]
            .as_object_mut()
            .unwrap()
            .remove(key);
        reject(&missing);
        let mut changed = plan.clone();
        changed["prepared"]["referenceSnapshots"][key] = json!("0".repeat(64));
        reject(&changed);
    }
    if profile.is_primitive() {
        let mut forged = plan.clone();
        forged["prepared"]["request"]["types"] = if profile.is_date() {
            json!([{"kind":"boolean"}])
        } else {
            json!([{"kind":"date","fractions":"date"}])
        };
        reject(&forged);
        if profile.is_date() {
            forged = plan.clone();
            forged["prepared"]["request"]["types"][0]["fractions"] = json!("dateTime");
            reject(&forged);
        }
        if profile.is_number() {
            for key in ["digits", "fractionDigits", "nonNegative"] {
                let mut missing = plan.clone();
                missing["prepared"]["request"]["types"][0]
                    .as_object_mut()
                    .unwrap()
                    .remove(key);
                reject(&missing);
            }
            for (key, value) in [
                ("digits", json!(16)),
                ("fractionDigits", json!(3)),
                ("nonNegative", json!(true)),
            ] {
                let mut altered = plan.clone();
                altered["prepared"]["request"]["types"][0][key] = value;
                reject(&altered);
            }
        }
    }
    for (pointer, value) in [
        ("/prepared/projectSnapshot", json!("foreign")),
        ("/prepared/expectedOutputSnapshot", json!("0".repeat(64))),
        (
            "/prepared/identity/uuid",
            json!("aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee"),
        ),
        ("/prepared/request/name", json!("Other")),
        if profile.is_primitive() {
            ("/prepared/request/types/0/kind", json!("reference"))
        } else {
            (
                "/prepared/request/types/0/object",
                json!("catalog:F_Slices"),
            )
        },
        ("/changes/0/replacement", json!("<Attribute/>")),
        ("/changes/0/range/start", json!(0)),
        ("/source/value", json!("Configuration.xml")),
        ("/objectId", json!("document:Other")),
    ] {
        let mut forged = plan.clone();
        *forged.pointer_mut(pointer).unwrap() = value;
        reject(&forged);
    }
}

pub fn assert_collision_error(plan: &Value, error: &Value) {
    if plan["prepared"]["identity"]["uuid"]
        .as_str()
        .is_some_and(|uuid| uuid == CONFIG_CLASS || ENUM_COLLISIONS.contains(&uuid))
    {
        assert_eq!(error["kind"], "creation_invalid");
        assert_eq!(error["details"]["field"], "identity");
        assert_eq!(error["details"]["reason"], "collision");
    }
}

fn file_count(path: &Path) -> usize {
    fs::read_dir(path)
        .unwrap()
        .map(|entry| {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_dir() {
                file_count(&entry.path())
            } else {
                assert!(entry.file_type().unwrap().is_file());
                1
            }
        })
        .sum()
}
