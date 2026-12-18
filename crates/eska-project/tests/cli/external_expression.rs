use super::{TestDir, command, fs, success};
use serde_json::{Value, json};
use std::path::Path;

const SOURCE: &str =
    include_str!("../../../../tests/fixtures/native-external-expression/source.xml");
const TABLE: &str = include_str!("../../../../tests/fixtures/native-external-expression/table.xml");
const OWNER_ID: &str = "external-data-source:ESKAOfflineExternal";
const MD: &str = "http://v8.1c.ru/8.3/MDClasses";
const XS: &str = "http://www.w3.org/2001/XMLSchema";

#[test]
fn external_expression_cli_edits_native_8327_export_without_changing_neighbor() {
    let fixture = TestDir::new();
    let source = fixture.0.join("src");
    let owner = source.join("ExternalDataSources/ESKAOfflineExternal.xml");
    let table = owner.with_extension("").join("Tables/ByRegion.xml");
    fs::create_dir_all(table.parent().unwrap()).unwrap();
    fs::write(
        fixture.0.join("eska.toml"),
        "[project]\ntype='configuration'\n[build]\nplatform_version='8.3.27.2342'\n",
    )
    .unwrap();
    fs::write(source.join("Configuration.xml"), format!("<MetaDataObject xmlns='{MD}' version='2.20'><Configuration uuid='11111111-1111-4111-8111-111111111111'><Properties><Name>Demo</Name></Properties><ChildObjects><ExternalDataSource>ESKAOfflineExternal</ExternalDataSource></ChildObjects></Configuration></MetaDataObject>")).unwrap();
    fs::write(&owner, SOURCE).unwrap();
    fs::write(&table, TABLE).unwrap();
    let field = format!("{OWNER_ID}/external-data-table:ByRegion/external-data-field:Amount");
    let function = format!("{OWNER_ID}/external-data-function:Total");
    for object in [&field, &function] {
        let editing = read(&fixture.0, object);
        assert!(editing["fields"].as_array().unwrap().iter().any(|f| {
            f["schema"]["kind"] == "types"
                && f["schema"]["keys"] == json!([{"namespace":XS,"name":"decimal"}])
        }));
    }

    change(
        &fixture.0,
        &function,
        "Type",
        &json!({"kind":"types","keys":[]}),
        &owner,
    );
    assert!(
        !fs::read_to_string(&owner)
            .unwrap()
            .contains("<ReturnValue>true</ReturnValue>")
    );
    assert_eq!(fs::read_to_string(&table).unwrap(), TABLE);

    let owner_after = fs::read(&owner).unwrap();
    let object = format!("{OWNER_ID}/external-data-table:ByRegion");
    change(
        &fixture.0,
        &object,
        "ExpressionInDataSource",
        &json!({"kind":"text","value":"public.orders_by_region_v2(&1{, &2}, &3[])"}),
        &table,
    );
    let actual = fs::read_to_string(&table).unwrap();
    assert_eq!(
        actual,
        TABLE.replace(
            "public.orders_by_region(&amp;1)",
            "public.orders_by_region_v2(&amp;1{, &amp;2}, &amp;3[])"
        )
    );
    assert_eq!(fs::read(&owner).unwrap(), owner_after);
}

fn read(root: &Path, object: &str) -> Value {
    let output = command(root, "en")
        .args(["metadata", "inspect", "--object", object])
        .output()
        .unwrap();
    success(&output)["result"]["editing"].clone()
}

fn change(root: &Path, object: &str, field: &str, change: &Value, resource: &Path) {
    let editing = read(root, object);
    let property = editing["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| {
            v["path"]
                .as_array()
                .is_some_and(|p| p.len() == 1 && p[0]["key"]["name"] == field)
        })
        .unwrap();
    let request = root.join("apply.json");
    fs::write(&request,json!({"schemaVersion":1,"objectId":object,"snapshot":editing["snapshot"],"contextSnapshot":editing["contextSnapshot"],"path":property["path"],"change":change}).to_string()).unwrap();
    let run = |verb| {
        command(root, "en")
            .args(["metadata", verb])
            .arg(&request)
            .output()
            .unwrap()
    };
    let original = fs::read(resource).unwrap();
    success(&run("check"));
    assert_eq!(fs::read(resource).unwrap(), original);
    success(&run("apply"));
    let applied = fs::read(resource).unwrap();
    assert_ne!(applied, original);
    assert!(!run("apply").status.success());
    assert_eq!(fs::read(resource).unwrap(), applied);
}

#[test]
fn cube_resource_create_requires_an_external_name() {
    let fixture = TestDir::new();
    let root = fixture.0.join("src");
    fs::create_dir_all(&root).unwrap();
    fs::write(
        fixture.0.join("eska.toml"),
        "[project]\ntype='configuration'\n",
    )
    .unwrap();
    fs::write(root.join("Configuration.xml"),format!("<MetaDataObject xmlns='{MD}' version='2.20'><Configuration uuid='11111111-1111-4111-8111-111111111111'><Properties><Name>Demo</Name></Properties><ChildObjects/></Configuration></MetaDataObject>")).unwrap();
    let create = |args: &[&str]| {
        command(&fixture.0, "en")
            .args(["metadata", "create", "--no-input", "--format", "json"])
            .args(args)
            .output()
            .unwrap()
    };
    success(&create(&[
        "--kind",
        "external-data-source",
        "--name",
        "Remote",
    ]));
    success(&create(&[
        "--kind",
        "external-data-cube",
        "--name",
        "Sales",
        "--parent",
        "external-data-source:Remote",
        "--set",
        "NameInDataSource=sales",
    ]));
    let descriptor = root.join("ExternalDataSources/Remote/Cubes/Sales.xml");
    let before = fs::read(&descriptor).unwrap();
    let args = [
        "--kind",
        "resource",
        "--name",
        "Amount",
        "--parent",
        "external-data-source:Remote/external-data-cube:Sales",
        "--type",
        "Type=xs:decimal",
    ];
    assert!(!create(&args).status.success());
    assert_eq!(fs::read(&descriptor).unwrap(), before);
    for value in ["NameInDataSource= ", "NameInDataSource=  "] {
        let mut invalid = args.to_vec();
        invalid.extend(["--set", value]);
        assert!(!create(&invalid).status.success());
        assert_eq!(fs::read(&descriptor).unwrap(), before);
    }
    let mut valid = args.to_vec();
    valid.extend(["--set", "NameInDataSource=actual_amount"]);
    success(&create(&valid));
    assert!(
        fs::read_to_string(&descriptor)
            .unwrap()
            .contains("<NameInDataSource>actual_amount</NameInDataSource>")
    );
    let editing = read(
        &fixture.0,
        "external-data-source:Remote/external-data-cube:Sales/resource:Amount",
    );
    assert!(
        editing["fields"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["schema"]["domain"] == "externalDataPhysicalName"
                && f["value"] == "actual_amount")
    );
}
