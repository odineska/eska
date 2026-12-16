use super::{TestDir, command, fs, success};
use serde_json::json;

#[test]
fn cli_role_rights_requires_review_preserves_files_and_never_materializes_missing_roles() {
    let stand = TestDir::new();
    let root = &stand.0;
    let src = root.join("src");
    let rights = src.join("Roles/F_Role/Ext/Rights.xml");
    fs::create_dir_all(rights.parent().unwrap()).unwrap();
    fs::create_dir_all(src.join("Catalogs")).unwrap();
    fs::write(root.join("eska.toml"), "[project]\ntype='extension'\n").unwrap();
    let xml = |inner: &str| {
        format!(
            r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="2.20">{inner}</MetaDataObject>"#
        )
    };
    let config = xml(
        r#"<Configuration uuid="11111111-1111-4111-8111-111111111111"><Properties><Name>Fixed</Name><ConfigurationExtensionPurpose>AddOn</ConfigurationExtensionPurpose><ConfigurationExtensionCompatibilityMode>Version8_3_27</ConfigurationExtensionCompatibilityMode><NamePrefix>F_</NamePrefix></Properties><ChildObjects><Role>F_Role</Role><Catalog>F_Catalog</Catalog></ChildObjects></Configuration>"#,
    );
    fs::write(src.join("Configuration.xml"), &config).unwrap();
    fs::write(src.join("Catalogs/F_Catalog.xml"), xml(r#"<Catalog uuid="33333333-3333-4333-8333-333333333333"><Properties><Name>F_Catalog</Name></Properties></Catalog>"#)).unwrap();
    fs::write(src.join("Roles/F_Role.xml"), xml(r#"<Role uuid="22222222-2222-4222-8222-222222222222"><Properties><Name>F_Role</Name></Properties></Role>"#)).unwrap();
    let read = || {
        command(root, "en")
            .args([
                "metadata",
                "role-rights",
                "--object",
                "catalog:F_Catalog",
                "--role",
                "role:F_Role",
            ])
            .output()
            .unwrap()
    };
    assert!(!read().status.success());
    assert!(!rights.exists());
    let old = r#"<Rights xmlns="http://v8.1c.ru/8.2/roles" version="2.20"><setForNewObjects>false</setForNewObjects><object><name>Catalog.F_Catalog</name><right><name>Read</name><value>true</value></right><right><name>View</name><value>true</value></right></object></Rights>"#;
    fs::write(&rights, old).unwrap();
    let state = success(&read());
    assert_eq!(state["result"]["rights"].as_array().unwrap().len(), 2);
    let mut args = json!({"schemaVersion":1,"objectId":"catalog:F_Catalog","roleId":"role:F_Role","snapshot":state["result"]["snapshot"],"changes":[{"name":"View","enabled":false}]});
    let path = root.join("request.json");
    let run = |op, input: &serde_json::Value| {
        fs::write(&path, input.to_string()).unwrap();
        command(root, "ru")
            .args(["metadata", op])
            .arg(&path)
            .output()
            .unwrap()
    };
    assert!(!run("role-rights-apply", &args).status.success());
    let verified = success(&run("role-rights-preview", &args));
    assert_eq!(fs::read_to_string(&rights).unwrap(), old);
    let paths = verified["result"]["paths"].as_array().unwrap();
    assert_eq!(paths.len(), 1);
    assert_eq!(
        paths[0].as_str().unwrap().replace('\\', "/"),
        "Roles/F_Role/Ext/Rights.xml"
    );
    args["outputSnapshot"] = verified["result"]["outputSnapshot"].clone();
    let mut forged = args.clone();
    forged["changes"][0]["name"] = json!("Insert");
    assert!(!run("role-rights-apply", &forged).status.success());
    assert_eq!(fs::read_to_string(&rights).unwrap(), old);
    success(&run("role-rights-apply", &args));
    assert!(!run("role-rights-apply", &args).status.success());
    assert_eq!(
        fs::read_to_string(&rights).unwrap(),
        old.replace(
            "<name>View</name><value>true",
            "<name>View</name><value>false"
        )
    );
    assert_eq!(
        fs::read_to_string(src.join("Configuration.xml")).unwrap(),
        config
    );
}
