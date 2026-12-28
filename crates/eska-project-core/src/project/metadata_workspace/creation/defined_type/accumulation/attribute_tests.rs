//! Keep mode, existing fields, reference targets and insertion point coupled.

use super::*;
use crate::project::{
    metadata_create::{CreateRequest, CreateType, DateFractions, kinds_for_owner},
    metadata_model::ProjectScope,
    metadata_workspace::{MetadataWorkspace, creation::tests::PLANS},
};
use std::{fs, path::PathBuf};

macro_rules! fixture {
    ($file:literal) => {
        include_str!(concat!("../../../../../../../../tests/fixtures/", $file))
    };
}

const AUTOMATIC: &str = fixture!("accumulation-dimension/F_AccumTurnovers.Automatic.xml");
const DATE: &str = fixture!("accumulation-attribute/Turnovers-Automatic-Date.v1.xml");
const TURNOVERS: &str = fixture!("accumulation-attribute/Turnovers-Managed.v1.xml");
const BALANCE: &str = fixture!("accumulation-attribute/Balance-Managed.v1.xml");
const ENUM: &str = "СостоянияПроверки";
const REGISTER: &str = "F_AccumTurnovers";
const NUMBER: CreateType = CreateType::Number {
    digits: 15,
    fraction_digits: 2,
    non_negative: false,
};

fn attribute_profile(xml: &str) -> Option<DefinedTypeProfile> {
    let doc = roxmltree::Document::parse(xml).unwrap();
    let item = one(doc.root_element(), MD, "AccumulationRegister").unwrap();
    let name = scalar(one(one(item, MD, "Properties").unwrap(), MD, "Name").unwrap()).unwrap();
    profile(item, name, CreationKind::Attribute)
}

fn admits(xml: &str) -> bool {
    attribute_profile(xml) == Some(DefinedTypeProfile::AccumulationAttribute220)
}

#[test]
fn accumulation_attribute_enum_only_accepts_the_three_complete_rows() {
    assert!(!admits(fixture!(
        "accumulation-dimension/F_AccumBalance.xml"
    )));
    for xml in [AUTOMATIC, TURNOVERS, BALANCE] {
        assert!(admits(xml));
        let prior = xml.contains("<Name>PriorState</Name>");
        for register in ["Balance", "Turnovers", "BalanceAndTurnovers"] {
            for mode in ["Automatic", "Managed", "ManagedAndAutomatic"] {
                let changed = xml
                    .replace(">Balance</", &format!(">{register}</"))
                    .replace(">Turnovers</", &format!(">{register}</"))
                    .replace(">Automatic</", &format!(">{mode}</"))
                    .replace(">Managed</", &format!(">{mode}</"));
                let allowed = matches!(
                    (register, mode, prior),
                    ("Turnovers", "Automatic", false) | ("Balance" | "Turnovers", "Managed", true)
                );
                assert_eq!(admits(&changed), allowed, "{register}/{mode}/{prior}");
            }
        }
    }
    let attribute = DefinedTypeProfile::AccumulationAttribute220;
    assert_eq!(attribute.direct_reference_kinds(), &[MetadataKind::Enum]);
    assert!(!attribute.has_named_types());
    assert_eq!(
        attribute.same_family_reference_limit(MetadataKind::Enum),
        None
    );
}

#[test]
fn accumulation_attribute_scalars_require_the_exact_prior_date_and_mode() {
    let profile = DefinedTypeProfile::AccumulationPriorDateAttribute220;
    assert!(attribute_profile(DATE) == Some(profile));
    assert_eq!(profile.direct_reference_kinds(), []);
    assert!(!profile.has_named_types());
    for value in [
        CreateType::Date {
            fractions: DateFractions::Date,
        },
        CreateType::Boolean {},
    ] {
        assert!(profile.supports_register_primitive(&value));
        for other in [
            DefinedTypeProfile::AccumulationAttribute220,
            DefinedTypeProfile::AccumulationDimension220,
            DefinedTypeProfile::AccumulationResource220,
        ] {
            assert!(!other.supports_register_primitive(&value));
        }
    }
    for value in [
        CreateType::Date {
            fractions: DateFractions::Time,
        },
        CreateType::Date {
            fractions: DateFractions::DateTime,
        },
        CreateType::Number {
            digits: 10,
            fraction_digits: 0,
            non_negative: false,
        },
        CreateType::String {
            length: 10,
            fixed: false,
        },
        CreateType::Uuid {},
        CreateType::ValueStorage {},
    ] {
        assert!(!profile.supports_register_primitive(&value));
    }
    for output in [
        fixture!("accumulation-attribute/Turnovers-Automatic-Date.v2.xml"),
        fixture!("accumulation-attribute/Turnovers-Automatic-Boolean.v2.xml"),
        fixture!("accumulation-attribute/Turnovers-Automatic-Number.v2.xml"),
    ] {
        assert!(attribute_profile(output).is_none());
    }
    for (from, to) in [
        (
            ">Automatic</DataLockControlMode>",
            ">Managed</DataLockControlMode>",
        ),
        (">Turnovers</RegisterType>", ">Balance</RegisterType>"),
        ("<Name>PriorDate", "<Name>PriorState"),
        ("<Name>PriorDate", "<Name>Other"),
        (
            "<Name>PriorDate",
            "<ObjectBelonging>Adopted</ObjectBelonging><Name>PriorDate",
        ),
        (
            "<UseStandardCommands>",
            "<ExtendedConfigurationObject/><UseStandardCommands>",
        ),
        ("xs:dateTime", "xs:date"),
        ("xs:dateTime", "cfg:dateTime"),
        (
            "<v8:Type>xs:dateTime",
            "<v8:Type xmlns:xs=\"urn:other\">xs:dateTime",
        ),
        (
            "<v8:DateQualifiers>",
            "<v8:Type>xs:boolean</v8:Type><v8:DateQualifiers>",
        ),
        (
            "<v8:DateQualifiers>",
            "<v8:TypeSet>cfg:DefinedType.A</v8:TypeSet><v8:DateQualifiers>",
        ),
        (
            "<v8:DateQualifiers>",
            "<v8:DateQualifiers/><v8:DateQualifiers>",
        ),
        (
            "<v8:DateQualifiers>",
            "<v8:DateQualifiers xmlns:v8=\"urn:other\">",
        ),
        ("<v8:DateFractions>Date</v8:DateFractions>", ""),
        (
            "<v8:DateFractions>",
            "<v8:DateFractions>Date</v8:DateFractions><v8:DateFractions>",
        ),
        (">Date</v8:DateFractions>", ">Time</v8:DateFractions>"),
        (">Date</v8:DateFractions>", ">DateTime</v8:DateFractions>"),
        ("<Indexing>DontIndex", "<Indexing>Index"),
        ("<Indexing>", "<UseInTotals>true</UseInTotals><Indexing>"),
        ("<Indexing>", "<FillValue/><Indexing>"),
    ] {
        let changed = DATE.replacen(from, to, 1);
        assert_ne!(DATE, changed, "{from}");
        assert!(attribute_profile(&changed).is_none(), "{from} -> {to}");
    }
}

#[test]
fn accumulation_attribute_does_not_repair_or_reinterpret_existing_fields() {
    for (from, to) in [
        ("version=\"2.20\"", "version=\"2.22\""),
        (
            "true</EnableTotalsSplitting>",
            "false</EnableTotalsSplitting>",
        ),
        ("true</UseStandardCommands>", "false</UseStandardCommands>"),
        (
            "false</IncludeHelpInContents>",
            "true</IncludeHelpInContents>",
        ),
        ("DontUse</FullTextSearch>", "Use</FullTextSearch>"),
        ("<Name>PriorState", "<Name>Other"),
        ("<Name>ProbeValue", "<Name>probekey"),
        ("<Name>ProbeKey", "<Name>Период"),
        ("<Name>ProbeKey", "<Name>9Bad"),
        (">10</v8:Digits>", ">15</v8:Digits>"),
        (">0</v8:FractionDigits>", ">2</v8:FractionDigits>"),
        (">Any</v8:AllowedSign>", ">Nonnegative</v8:AllowedSign>"),
        ("xs:decimal", "xs:string"),
        ("cfg:EnumRef.", "cfg:CatalogRef."),
        ("cfg:CatalogRef.", "cfg:EnumRef."),
        ("<v8:Type>cfg:", "<v8:Type xmlns:cfg=\"urn:shadow\">cfg:"),
        ("<v8:Type>xs:", "<v8:Type xmlns:xs=\"urn:shadow\">xs:"),
        ("<ChoiceForm/>", "<ChoiceForm xsi:nil=\"true\"/>"),
        ("xsi:nil=\"true\"", "xsi:nil=\"false\""),
        ("<Indexing>", "<UseInTotals>true</UseInTotals><Indexing>"),
        (
            "<Indexing>",
            "<DenyIncompleteValues>false</DenyIncompleteValues><Indexing>",
        ),
        ("DontIndex", "Index"),
        ("<FillChecking>", "<DefaultValue/><FillChecking>"),
        ("</Type>", "<v8:Type>xs:boolean</v8:Type></Type>"),
        (
            "<Name>PriorState",
            "<ExtendedConfigurationObject/><Name>PriorState",
        ),
        (
            "<Name>PriorState",
            "<ObjectBelonging>Adopted</ObjectBelonging><Name>PriorState",
        ),
        (
            "3b58e9b1-ba2d-5c53-aa4d-2f9f3339ca0d",
            "648BECC2-C667-582A-BECD-42C2A4640730",
        ),
    ] {
        let changed = TURNOVERS.replacen(from, to, 1);
        assert_ne!(changed, TURNOVERS);
        assert!(!admits(&changed), "{from} -> {to}");
    }
    let doc = roxmltree::Document::parse(TURNOVERS).unwrap();
    for name in ["Resource", "Dimension", "Attribute"] {
        let range = doc
            .descendants()
            .find(|n| n.has_tag_name((MD, name)))
            .unwrap()
            .range();
        let field = &TURNOVERS[range];
        assert!(!admits(&TURNOVERS.replace(field, "")));
        assert!(!admits(&TURNOVERS.replace(field, &field.repeat(2))));
        let moved = TURNOVERS.replace(field, "");
        let moved = if name == "Resource" {
            moved.replace("</ChildObjects>", &format!("{field}</ChildObjects>"))
        } else {
            moved.replace("<ChildObjects>", &format!("<ChildObjects>{field}"))
        };
        assert!(!admits(&moved));
    }
}

struct Stand(PathBuf);

impl Stand {
    fn new() -> Self {
        let path = PathBuf::from(std::env::var_os("ESKA_TEST_ROOT").unwrap()).join(format!(
            "accumulation-attribute-{}",
            crate::project::metadata_create::allocate_uuid().unwrap()
        ));
        fs::create_dir(&path).unwrap();
        let stand = Self(path);
        fs::write(
            stand.0.join("eska.toml"),
            fixture!("accumulation-dimension/eska.toml"),
        )
        .unwrap();
        for (path, xml) in [
            (
                "Configuration.xml",
                fixture!("accumulation-dimension/Enum.Configuration.xml"),
            ),
            ("AccumulationRegisters/F_AccumTurnovers.xml", TURNOVERS),
            (
                "Documents/F_RecorderOne.xml",
                fixture!("accumulation-dimension/F_RecorderOne.xml"),
            ),
            (
                "Documents/F_RecorderTwo.xml",
                fixture!("accumulation-dimension/F_RecorderTwo.xml"),
            ),
            (
                "Catalogs/F_Buckets.xml",
                fixture!("accumulation-dimension/F_Buckets.xml"),
            ),
            (
                "Catalogs/F_Slices.xml",
                fixture!("accumulation-dimension/F_Slices.xml"),
            ),
            (
                "Enums/СостоянияПроверки.xml",
                fixture!("accumulation-dimension/СостоянияПроверки.xml"),
            ),
            (
                "Languages/Русский.xml",
                fixture!("accumulation-dimension/Русский.xml"),
            ),
        ] {
            stand.write(path, xml);
        }
        stand
    }

    fn write(&self, path: &str, xml: &str) {
        let file = self.0.join("src").join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, xml).unwrap();
    }

    fn discover(&self, kinds: &[CreationKind]) -> (RegisterCreationSchema, u64) {
        let mut workspace = MetadataWorkspace::open(&self.0, &[], false).unwrap();
        let session = workspace.project_mut(&ProjectScope::Standalone).unwrap();
        let owner = ObjectId::from_parts(None, "accumulation-register", REGISTER);
        let item = session.reveal_declared_object(&owner).unwrap();
        let before = session.source_io_stats().xml_reads;
        let (schema, _) = session
            .accumulation_schema(&item, kinds, true, None)
            .unwrap();
        (schema, session.source_io_stats().xml_reads - before)
    }
}

impl Drop for Stand {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn accumulation_attribute_shares_reads_and_skips_dependencies_when_locked() {
    let stand = Stand::new();
    let kinds = kinds_for_owner(MetadataKind::AccumulationRegister);
    let (_, resource) = stand.discover(&[CreationKind::Resource]);
    let (_, dimension) = stand.discover(&[CreationKind::Dimension]);
    let (attribute, reads) = stand.discover(&[CreationKind::Attribute]);
    let (all, total) = stand.discover(kinds);
    assert!(attribute.fields[0].writable);
    assert_eq!(all.fields.len(), 3);
    // Dimension reads both catalogs and the enum. Attribute reads the key,
    // enum and second recorder. The combined schema opens each just once.
    assert_eq!(dimension, resource + 3);
    assert_eq!(reads, resource + 3);
    assert_eq!(total, dimension + 1);
    let uuid = TURNOVERS
        .split_once("<AccumulationRegister uuid=\"")
        .unwrap()
        .1
        .split('"')
        .next()
        .unwrap();
    stand.write(
        "Ext/ParentConfigurations.bin",
        &format!(
            "{{6,0,1,{uuid},0,{uuid},\"1\",\"Vendor\",\"Test\",1,0,0,{uuid},{uuid},0,0,0,1,0,0,0,1,0,1,0,1,1,1,1}}"
        ),
    );
    for xml in [TURNOVERS, DATE] {
        stand.write("AccumulationRegisters/F_AccumTurnovers.xml", xml);
        let (all, blocked) = stand.discover(kinds);
        assert_eq!(all.fields.len(), 2);
        assert!(
            all.fields
                .iter()
                .all(|f| !f.writable && f.references.is_empty())
        );
        for &kind in kinds {
            let (single, reads) = stand.discover(&[kind]);
            assert_eq!(blocked, reads);
            assert!(!single.fields[0].writable && single.fields[0].references.is_empty());
            if kind == CreationKind::Attribute {
                assert!(single.fields[0].capabilities.primitive_types.is_empty());
                assert_eq!(single.fields[0].capabilities.date_fractions, []);
            }
        }
    }
}

#[test]
fn accumulation_attribute_skips_recorder_reads_without_a_pair_of_declarations() {
    let stand = Stand::new();
    let (_, resource) = stand.discover(&[CreationKind::Resource]);
    let config = fixture!("accumulation-dimension/Enum.Configuration.xml");
    let first = "<Document>F_RecorderOne</Document>";
    let extra = fixture!("accumulation-dimension/F_RecorderOne.xml")
        .replace("F_RecorderOne", "Other")
        .replace(">Allow</Posting>", ">Deny</Posting>");
    stand.write("Documents/Other.xml", &extra);
    for replacement in [String::new(), format!("<Document>Other</Document>{first}")] {
        stand.write("Configuration.xml", &config.replace(first, &replacement));
        let (single, reads) = stand.discover(&[CreationKind::Attribute]);
        assert!(!single.fields[0].writable);
        // The clean resource probe reads exactly one document in addition to the common files.
        assert_eq!(reads + 1, resource);
        let (all, _) = stand.discover(kinds_for_owner(MetadataKind::AccumulationRegister));
        assert_eq!(all.fields.len(), 2);
        assert!(all.fields.iter().all(|field| field.writable));
    }
}

fn request(owner: &str, enumeration: &str) -> CreateRequest {
    CreateRequest {
        owner: ObjectId::from_parts(None, "accumulation-register", REGISTER),
        kind: CreationKind::Attribute,
        name: "ProbeState".into(),
        snapshot: snapshot(owner),
        synonyms: Vec::new(),
        comment: String::new(),
        types: vec![CreateType::Reference {
            object: ObjectId::from_parts(None, "enum", enumeration),
        }],
    }
}

#[test]
fn accumulation_attribute_scalars_pin_the_key_and_both_recorders_without_an_enum() {
    for (name, ty, native, uuid) in [
        (
            "ProbeDate",
            CreateType::Date {
                fractions: DateFractions::Date,
            },
            fixture!("accumulation-attribute/Turnovers-Automatic-Date.v2.xml"),
            "0ddcc120-7334-4ba0-be66-01ac024ac850",
        ),
        (
            "ProbeBoolean",
            CreateType::Boolean {},
            fixture!("accumulation-attribute/Turnovers-Automatic-Boolean.v2.xml"),
            "9af22e38-becb-4d43-978d-41f20e06e247",
        ),
        (
            "ProbeNumber",
            NUMBER,
            fixture!("accumulation-attribute/Turnovers-Automatic-Number.v2.xml"),
            "6fd4e158-862c-4e0d-8752-fd379cc3efbd",
        ),
    ] {
        let input = CreateRequest {
            name: name.into(),
            types: vec![ty],
            ..request(DATE, ENUM)
        };
        check_scalar_sources(&input, native, uuid);
    }
}

fn check_scalar_sources(input: &CreateRequest, native: &str, uuid: &str) {
    let stand = Stand::new();
    let path = "AccumulationRegisters/F_AccumTurnovers.xml";
    stand.write(path, DATE);
    let config = fixture!("accumulation-dimension/Enum.Configuration.xml")
        .replace("<Enum>СостоянияПроверки</Enum>", "");
    stand.write("Configuration.xml", &config);
    let (_, resource) = stand.discover(&[CreationKind::Resource]);
    let (schema, reads) = stand.discover(&[CreationKind::Attribute]);
    assert_eq!(reads, resource + 2);
    let field = &schema.fields[0];
    assert!(field.writable && field.references.is_empty());
    assert_eq!(field.capabilities.date_fractions, &[DateFractions::Date]);
    let mut workspace = MetadataWorkspace::open(&stand.0, &[], false).unwrap();
    let session = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let plan = session.preview_create(input).unwrap();
    let expected = native.replace(uuid, &plan.prepared.identity.uuid);
    assert_eq!(plan.output(), expected);
    assert_eq!(plan.prepared.reference_snapshots.len(), 4);
    for (file, from, to) in [
        ("Configuration.xml", "version=\"2.20\"", "version=\"2.22\""),
        (
            "Configuration.xml",
            "<Document>F_RecorderTwo</Document>",
            "",
        ),
        (
            "Configuration.xml",
            "<Document>F_RecorderTwo",
            "<Document>Third</Document><Document>F_RecorderTwo",
        ),
        (
            "Configuration.xml",
            "Managed</DataLockControlMode>",
            "Automatic</DataLockControlMode>",
        ),
        (
            "Configuration.xml",
            "Version8_3_27</CompatibilityMode>",
            "Version8_3_26</CompatibilityMode>",
        ),
        (
            "Catalogs/F_Buckets.xml",
            "false</Hierarchical>",
            "true</Hierarchical>",
        ),
        (
            "Documents/F_RecorderOne.xml",
            "xr:MDObjectRef",
            "xs:MDObjectRef",
        ),
        (
            "Documents/F_RecorderTwo.xml",
            "AccumulationRegister.F_AccumTurnovers",
            "AccumulationRegister.Other",
        ),
    ] {
        let file_path = stand.0.join("src").join(file);
        let original = fs::read_to_string(&file_path).unwrap();
        let changed = original.replace(from, to);
        assert_ne!(original, changed);
        stand.write(file, &changed);
        let (schema, _) = stand.discover(&[CreationKind::Attribute]);
        let field = &schema.fields[0];
        assert!(!field.writable && field.capabilities.primitive_types.is_empty());
        assert_eq!(field.capabilities.number_qualifiers, []);
        assert_eq!(field.capabilities.date_fractions, []);
        assert!(session.preview_create(input).is_err());
        assert!(session.apply_create(&plan.prepared).is_err());
        assert_eq!(fs::read_to_string(&file_path).unwrap(), changed);
        stand.write(file, &original);
    }
    assert_eq!(
        fs::read_to_string(stand.0.join("src").join(path)).unwrap(),
        DATE
    );
    PLANS.set(0);
    let applied = session
        .apply_create_checked(&plan.prepared, |fresh| fresh.output() == expected)
        .unwrap();
    assert_eq!(PLANS.get(), 1);
    assert_eq!(applied.uuid, plan.prepared.identity.uuid);
    assert_eq!(
        fs::read_to_string(stand.0.join("src").join(path)).unwrap(),
        expected
    );
}

#[test]
fn accumulation_attribute_matches_the_prior_type_and_pins_only_the_selected_enum() {
    let stand = Stand::new();
    let config = fixture!("accumulation-dimension/Enum.Configuration.xml")
        .replace("</Enum>", "</Enum><Enum>Other</Enum>");
    stand.write("Configuration.xml", &config);
    let other = fixture!("accumulation-dimension/СостоянияПроверки.xml").replace(ENUM, "Other");
    stand.write("Enums/Other.xml", &other);
    for (owner, count) in [(TURNOVERS, 1), (AUTOMATIC, 2)] {
        stand.write("AccumulationRegisters/F_AccumTurnovers.xml", owner);
        let (schema, _) = stand.discover(&[CreationKind::Attribute]);
        assert_eq!(schema.fields[0].references.len(), count);
        let mut workspace = MetadataWorkspace::open(&stand.0, &[], false).unwrap();
        let session = workspace.project_mut(&ProjectScope::Standalone).unwrap();
        let result = session.preview_create(&request(owner, "Other"));
        if count == 1 {
            assert!(result.is_err());
        } else {
            let plan = result.unwrap();
            let refs = &plan.prepared.reference_snapshots;
            assert_eq!(refs.len(), 5);
            assert_eq!(
                refs[&ObjectId::from_parts(None, "enum", "Other")],
                snapshot(&other)
            );
            assert!(!refs.contains_key(&ObjectId::from_parts(None, "enum", ENUM)));
        }
    }
}

#[test]
fn accumulation_attribute_rejects_rebound_dependency_uuid_collisions() {
    let stand = Stand::new();
    let mut workspace = MetadataWorkspace::open(&stand.0, &[], false).unwrap();
    let session = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let plan = session.preview_create(&request(TURNOVERS, ENUM)).unwrap();
    for (kind, name, path, tag) in [
        (
            "configuration",
            "F_DimensionControl",
            "Configuration.xml",
            "ObjectId",
        ),
        (
            "document",
            "F_RecorderOne",
            "Documents/F_RecorderOne.xml",
            "TypeId",
        ),
        (
            "document",
            "F_RecorderTwo",
            "Documents/F_RecorderTwo.xml",
            "ValueId",
        ),
        ("catalog", "F_Buckets", "Catalogs/F_Buckets.xml", "TypeId"),
    ] {
        let before = fs::read_to_string(stand.0.join("src").join(path)).unwrap();
        let doc = roxmltree::Document::parse(&before).unwrap();
        let existing = doc
            .descendants()
            .find(|n| n.has_tag_name((XR, tag)))
            .and_then(scalar)
            .unwrap();
        let mut rebound = plan.prepared.clone();
        let changed = before.replace(existing, &rebound.identity.uuid.to_ascii_uppercase());
        stand.write(path, &changed);
        rebound
            .reference_snapshots
            .insert(ObjectId::from_parts(None, kind, name), snapshot(&changed));
        assert!(matches!(
            session.apply_create(&rebound),
            Err(CreationError::Invalid {
                field: "identity",
                reason: "collision"
            })
        ));
        stand.write(path, &before);
    }
    assert_eq!(
        fs::read_to_string(stand.0.join("src").join(&plan.path)).unwrap(),
        TURNOVERS
    );
}

#[test]
fn accumulation_attribute_rechecks_recorder_bytes_after_review_under_lease() {
    for (owner, input) in [
        (TURNOVERS, request(TURNOVERS, ENUM)),
        (
            DATE,
            CreateRequest {
                name: "ProbeBoolean".into(),
                types: vec![CreateType::Boolean {}],
                ..request(DATE, ENUM)
            },
        ),
        (
            DATE,
            CreateRequest {
                name: "ProbeNumber".into(),
                types: vec![NUMBER],
                ..request(DATE, ENUM)
            },
        ),
    ] {
        let stand = Stand::new();
        stand.write("AccumulationRegisters/F_AccumTurnovers.xml", owner);
        let mut workspace = MetadataWorkspace::open(&stand.0, &[], false).unwrap();
        let session = workspace.project_mut(&ProjectScope::Standalone).unwrap();
        let plan = session.preview_create(&input).unwrap();
        let recorder = "Documents/F_RecorderTwo.xml";
        let file = stand.0.join("src").join(recorder);
        let changed = format!("{}\n", fs::read_to_string(&file).unwrap());
        // Preserve membership and change only the bytes between reconstruction and leasing.
        let result = session.apply_create_checked(&plan.prepared, |_| {
            stand.write(recorder, &changed);
            true
        });
        assert!(matches!(
            result,
            Err(CreationError::Edit(EditError::Conflict))
        ));
        assert_eq!(fs::read_to_string(file).unwrap(), changed);
        assert_eq!(
            fs::read_to_string(stand.0.join("src").join(&plan.path)).unwrap(),
            owner
        );
    }
}

#[test]
fn accumulation_attribute_reviews_the_selected_enum_and_every_recorder() {
    let stand = Stand::new();
    let mut workspace = MetadataWorkspace::open(&stand.0, &[], false).unwrap();
    let session = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let request = request(TURNOVERS, ENUM);
    let plan = session.preview_create(&request).unwrap();
    assert_eq!(plan.prepared.reference_snapshots.len(), 5);
    let output = fixture!("accumulation-attribute/Turnovers-Managed.v2.xml");
    let expected = output.replace(
        "6fc53958-2fda-406d-8a5e-60598d69e346",
        &plan.prepared.identity.uuid,
    );
    assert_eq!(plan.output(), expected);
    let reviewed = session.preview_prepared_create(&plan.prepared).unwrap();
    assert_eq!(reviewed.output(), plan.output());
    for (path, from, to) in [
        (
            "Configuration.xml",
            "Version8_3_27</CompatibilityMode>",
            "Version8_3_26</CompatibilityMode>",
        ),
        (
            "Configuration.xml",
            "<Document>F_RecorderTwo",
            "<Document>Other</Document><Document>F_RecorderTwo",
        ),
        (
            "Configuration.xml",
            "<Enum>СостоянияПроверки",
            "<Enum>состоянияпроверки</Enum><Enum>СостоянияПроверки",
        ),
        (
            "Catalogs/F_Buckets.xml",
            "CatalogRef.F_Buckets",
            "CatalogRef.Other",
        ),
        (
            "Catalogs/F_Buckets.xml",
            "false</Hierarchical>",
            "true</Hierarchical>",
        ),
        (
            "Documents/F_RecorderOne.xml",
            "xr:MDObjectRef",
            "xs:MDObjectRef",
        ),
        (
            "Documents/F_RecorderTwo.xml",
            "<RegisterRecords>",
            "<RegisterRecords xmlns:xr=\"urn:wrong\">",
        ),
        (
            "Documents/F_RecorderTwo.xml",
            "AccumulationRegister.F_AccumTurnovers",
            "AccumulationRegister.Other",
        ),
        (
            "Enums/СостоянияПроверки.xml",
            "EnumRef.СостоянияПроверки",
            "EnumRef.Other",
        ),
    ] {
        let file = stand.0.join("src").join(path);
        let before = fs::read_to_string(&file).unwrap();
        let changed = before.replace(from, to);
        assert_ne!(before, changed);
        stand.write(path, &changed);
        assert!(session.preview_create(&request).is_err(), "{path} {from}");
        assert!(session.apply_create(&plan.prepared).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), changed);
        stand.write(path, &before);
    }
    assert_eq!(
        fs::read_to_string(stand.0.join("src").join(&plan.path)).unwrap(),
        TURNOVERS
    );
}

#[test]
fn accumulation_attribute_rejects_shadow_properties_and_shared_descriptor_ids() {
    let stand = Stand::new();
    let mut workspace = MetadataWorkspace::open(&stand.0, &[], false).unwrap();
    let session = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let request = request(TURNOVERS, ENUM);
    let plan = session.preview_create(&request).unwrap();
    for (path, from, to) in [
        (
            "Documents/F_RecorderTwo.xml",
            "<Posting>Allow",
            "<v8:Posting>Deny</v8:Posting><Posting>Allow",
        ),
        (
            "Enums/СостоянияПроверки.xml",
            "<Name>Первое",
            "<xr:Name>Other</xr:Name><Name>Первое",
        ),
        (
            "Documents/F_RecorderOne.xml",
            "AccumulationRegister.F_AccumBalance",
            "!!!",
        ),
        (
            "Documents/F_RecorderTwo.xml",
            "cdadabdd-8bbb-55f4-a195-673f92bf7dfe",
            "A24FCE7C-23BA-4A11-AA82-D07E473E7E52",
        ),
        (
            "Catalogs/F_Buckets.xml",
            "f7fe251d-04f1-5636-924e-33ea0b5c382d",
            "1886205e-35d0-50bb-a5f9-51bfc104aca1",
        ),
        (
            "Configuration.xml",
            "9395c7b4-9e01-55f6-a793-3574c252abc7",
            "843763b8-3089-5a6e-91be-6d54bf1275ae",
        ),
    ] {
        let file = stand.0.join("src").join(path);
        let before = fs::read_to_string(&file).unwrap();
        let changed = before.replacen(from, to, 1);
        assert_ne!(before, changed);
        stand.write(path, &changed);
        let (schema, _) = stand.discover(&[CreationKind::Attribute]);
        assert!(
            !schema.fields[0].writable && schema.fields[0].references.is_empty(),
            "{path} {from}"
        );
        assert!(session.preview_create(&request).is_err(), "{path} {from}");
        assert!(session.apply_create(&plan.prepared).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), changed);
        stand.write(path, &before);
    }
    assert_eq!(
        fs::read_to_string(stand.0.join("src").join(&plan.path)).unwrap(),
        TURNOVERS
    );
}
