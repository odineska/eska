use std::{fs, path::Path};

pub const OWNER: &str = "accumulation-register:Turnovers";
pub const TARGET: &str = "src/AccumulationRegisters/Turnovers.xml";
pub const PROFILES: [(&str, &str); 4] = [
    ("Turnovers", "Managed"),
    ("Balance", "Managed"),
    ("Balance", "Automatic"),
    ("Turnovers", "Automatic"),
];

fn descriptor(kind: &str, name: &str, id: u8, properties: &str, children: &str) -> String {
    format!(
        "<MetaDataObject xmlns=\"http://v8.1c.ru/8.3/MDClasses\" xmlns:v8=\"http://v8.1c.ru/8.1/data/core\" xmlns:xs=\"http://www.w3.org/2001/XMLSchema\" xmlns:xr=\"http://v8.1c.ru/8.3/xcf/readable\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" version=\"2.20\"><{kind} uuid=\"11111111-1111-4111-8111-{id:012}\"><Properties><Name>{name}</Name>{properties}</Properties><ChildObjects>{children}</ChildObjects></{kind}></MetaDataObject>"
    )
}

// Keep the same object ID and recorder binding when only the owner profile changes.
pub fn populate(root: &Path, register_type: &str, owner_lock: &str) {
    fs::write(root.join("eska.toml"), "[project]\ntype='configuration'\n").unwrap();
    for folder in ["AccumulationRegisters", "Documents"] {
        fs::create_dir_all(root.join("src").join(folder)).unwrap();
    }
    fs::write(root.join("src/Configuration.xml"), descriptor("Configuration", "Demo", 1,
        "<CompatibilityMode>Version8_3_27</CompatibilityMode><DataLockControlMode>Managed</DataLockControlMode>",
        "<AccumulationRegister>Turnovers</AccumulationRegister><Document>Recorder</Document>")).unwrap();
    fs::write(root.join("src/Documents/Recorder.xml"), descriptor("Document", "Recorder", 2,
        "<Posting>Allow</Posting><RegisterRecords><xr:Item xsi:type=\"xr:MDObjectRef\">AccumulationRegister.Turnovers</xr:Item></RegisterRecords>", "")).unwrap();
    fs::write(root.join(TARGET), descriptor("AccumulationRegister", "Turnovers", 3,
        &format!("<RegisterType>{register_type}</RegisterType><DataLockControlMode>{owner_lock}</DataLockControlMode><EnableTotalsSplitting>true</EnableTotalsSplitting><FullTextSearch>DontUse</FullTextSearch>"),
        "<Resource uuid=\"11111111-1111-4111-8111-000000000004\"><Properties><Name>ProbeValue</Name><Type><v8:Type>xs:decimal</v8:Type><v8:NumberQualifiers><v8:Digits>10</v8:Digits><v8:FractionDigits>0</v8:FractionDigits><v8:AllowedSign>Any</v8:AllowedSign></v8:NumberQualifiers></Type><FillChecking>DontCheck</FillChecking></Properties></Resource><Dimension uuid=\"11111111-1111-4111-8111-000000000005\"><Properties><Name>ProbeKey</Name><Type><v8:Type>xs:boolean</v8:Type></Type><Indexing>DontIndex</Indexing><UseInTotals>true</UseInTotals></Properties></Dimension>")).unwrap();
}

pub fn request(snapshot: &serde_json::Value) -> serde_json::Value {
    serde_json::json!({"schemaVersion":1,"request":{"owner":OWNER,"snapshot":snapshot,
        "kind":"resource","name":"NewAmount","types":[{"kind":"number","digits":15,
        "fractionDigits":2,"nonNegative":false}]}})
}

// Mutate one dependency after preview. Check all three files before restoring the fixture.
pub fn with_direct_markers(root: &Path, mut check: impl FnMut()) {
    let paths = [
        TARGET,
        "src/Configuration.xml",
        "src/Documents/Recorder.xml",
    ]
    .map(|relative| root.join(relative));
    let read = || paths.each_ref().map(|path| fs::read(path).unwrap());
    for path in &paths {
        let original = fs::read_to_string(path).unwrap();
        for marker in [
            "<ObjectBelonging>Adopted</ObjectBelonging>",
            r#"<m:ExtendedConfigurationObject xmlns:m="http://v8.1c.ru/8.3/MDClasses"/>"#,
        ] {
            let marked = original.replacen("<Properties>", &format!("{marker}<Properties>"), 1);
            assert_ne!(marked, original);
            fs::write(path, marked).unwrap();
            let before = read();
            check();
            assert_eq!(read(), before, "{} {marker}", path.display());
        }
        fs::write(path, original).unwrap();
    }
}
