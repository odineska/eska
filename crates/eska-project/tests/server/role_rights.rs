use super::*;

#[test]
fn role_rights_preserve_neighbors_and_review_exact_candidate() {
    for version in ["2.20", "2.22"] {
        let dir = support::TestDir::new();
        let root = dir.0.join("roles");
        create::create(&root, &ProjectConfig::new(ProjectType::Configuration)).unwrap();
        let src = root.join("src");
        let body = src.join("Roles/Operator/Ext/Rights.xml");
        fs::create_dir_all(body.parent().unwrap()).unwrap();
        fs::create_dir_all(src.join("Catalogs")).unwrap();
        let root_xml = format!(
            "<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses' version='{version}'><Configuration uuid='11111111-1111-4111-8111-111111111111'><Properties><Name>Test</Name></Properties><ChildObjects><Role>Operator</Role><Catalog>People</Catalog></ChildObjects></Configuration></MetaDataObject>"
        );
        fs::write(src.join("Configuration.xml"), &root_xml).unwrap();
        let descriptor = |kind: &str, name: &str, id: &str| {
            format!(
                "<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses' version='{version}'><{kind} uuid='{id}'><Properties><Name>{name}</Name></Properties></{kind}></MetaDataObject>"
            )
        };
        fs::write(
            src.join("Roles/Operator.xml"),
            descriptor("Role", "Operator", "22222222-2222-4222-8222-222222222222"),
        )
        .unwrap();
        let object = src.join("Catalogs/People.xml");
        let object_xml = descriptor("Catalog", "People", "33333333-3333-4333-8333-333333333333");
        fs::write(&object, &object_xml).unwrap();
        let old = format!(
            "\u{feff}<Rights xmlns='http://v8.1c.ru/8.2/roles' version='{version}'>\r\n<setForNewObjects>false</setForNewObjects><object><name>Catalog.People</name><right><name>Read</name><value>true</value></right><right><name>View</name><value>false</value></right><right><name>Update</name><value>true</value><restriction><condition>Secret</condition></restriction></right></object>\r\n<!-- preserve -->\r\n</Rights>"
        );
        fs::write(&body, &old).unwrap();
        for (minor, writable) in [(85, true), (86, false), (86, true)] {
            let mut client = Client::new(&root, "ru");
            let hello=client.request("initialize",&json!({"apiVersion":{"major":1,"minor":minor},"client":{"name":"roles","version":"1"},"allowPropertyEdits":writable}));
            assert_eq!(
                hello["capabilities"]["roleRightsEditor"] == true,
                minor >= 86 && writable
            );
            let open=client.request("workspace/open",&json!({"start":{"value":root,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
            let project = &open["projects"][0];
            let mut args = json!({"sessionId":open["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"objectId":"catalog:People","roleId":"role:Operator"});
            if minor < 86 {
                assert_eq!(
                    client.response("metadata/roleRights", &args)["error"]["code"],
                    -32601
                );
                client.finish();
                continue;
            }
            let state = client.request("metadata/roleRights", &args);
            assert_eq!(state["writable"], writable);
            assert_eq!(state["paths"].as_array().unwrap().len(), 4);
            let rows = state["rights"].as_array().unwrap();
            assert!(rows.iter().any(|r| r["name"] == "Update"
                && r["restricted"] == true
                && r["editable"] == false));
            assert!(
                rows.iter()
                    .any(|r| r["name"] == "View" && r["enabled"] == false)
            );
            args["snapshot"] = state["snapshot"].clone();
            args["changes"] = json!([{"name":"View","enabled":true}]);
            if !writable {
                assert!(client.response("metadata/roleRightsPreview", &args)["error"].is_object());
                client.finish();
                continue;
            }
            let plan = client.request("metadata/roleRightsPreview", &args);
            assert_eq!(plan["changed"], true);
            assert_eq!(fs::read_to_string(&body).unwrap(), old);
            args["outputSnapshot"] = plan["outputSnapshot"].clone();
            args["changes"] = json!([{"name":"Insert","enabled":true}]);
            assert!(client.response("metadata/roleRightsApply", &args)["error"].is_object());
            args["changes"] = json!([{"name":"View","enabled":true}]);
            fs::write(
                &object,
                format!("{object_xml}<!-- same object, stale source -->"),
            )
            .unwrap();
            assert!(client.response("metadata/roleRightsApply", &args)["error"].is_object());
            assert_eq!(fs::read_to_string(&body).unwrap(), old);
            fs::write(&object, &object_xml).unwrap();
            let result = client.request("metadata/roleRightsApply", &args);
            assert_eq!(result["outputSnapshot"], plan["outputSnapshot"]);
            assert_ne!(result["generation"], args["generation"]);
            assert_eq!(
                fs::read_to_string(&body).unwrap(),
                old.replace(
                    "<name>View</name><value>false",
                    "<name>View</name><value>true"
                )
            );
            assert!(client.response("metadata/roleRightsApply", &args)["error"].is_object());
            client.finish();
        }
    }
}

#[test]
fn extension_220_role_only_edits_explicit_own_catalog_rights() {
    let dir = support::TestDir::new();
    let root = dir.0.join("extension");
    let src = root.join("src");
    let body = src.join("Roles/F_Role/Ext/Rights.xml");
    fs::create_dir_all(body.parent().unwrap()).unwrap();
    fs::create_dir_all(src.join("Catalogs")).unwrap();
    fs::write(root.join("eska.toml"), "[project]\ntype='extension'\n").unwrap();
    let xml = |inner: &str| {
        format!(
            r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="2.20">{inner}</MetaDataObject>"#
        )
    };
    fs::write(src.join("Configuration.xml"), xml(r#"<Configuration uuid="11111111-1111-4111-8111-111111111111"><Properties><Name>Fixed</Name><ConfigurationExtensionPurpose>AddOn</ConfigurationExtensionPurpose><ConfigurationExtensionCompatibilityMode>Version8_3_27</ConfigurationExtensionCompatibilityMode><NamePrefix>F_</NamePrefix></Properties><ChildObjects><Role>F_Role</Role><Catalog>F_Catalog</Catalog></ChildObjects></Configuration>"#)).unwrap();
    let target = src.join("Catalogs/F_Catalog.xml");
    let own = xml(
        r#"<Catalog uuid="33333333-3333-4333-8333-333333333333"><Properties><Name>F_Catalog</Name></Properties></Catalog>"#,
    );
    fs::write(&target, &own).unwrap();
    fs::write(src.join("Roles/F_Role.xml"), xml(r#"<Role uuid="22222222-2222-4222-8222-222222222222"><Properties><Name>F_Role</Name></Properties></Role>"#)).unwrap();
    let old = r#"<Rights xmlns="http://v8.1c.ru/8.2/roles" version="2.20"><setForNewObjects>false</setForNewObjects><object><name>Catalog.F_Catalog</name><right><name>Read</name><value>true</value></right><right><name>View</name><value>true</value></right></object></Rights>"#;
    fs::write(&body, old).unwrap();
    let mut client = Client::new(&root, "ru");
    client.request("initialize",&json!({"apiVersion":{"major":1,"minor":113},"client":{"name":"roles","version":"1"},"allowPropertyEdits":true}));
    let open = client.request("workspace/open",&json!({"start":{"value":root,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
    let project = &open["projects"][0];
    let mut args = json!({"sessionId":open["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"objectId":"catalog:F_Catalog","roleId":"role:F_Role"});
    let state = client.request("metadata/roleRights", &args);
    assert_eq!(state["writable"], true);
    assert_eq!(state["rights"].as_array().unwrap().len(), 2);
    args["snapshot"] = state["snapshot"].clone();
    args["changes"] = json!([{"name":"Insert","enabled":true}]);
    assert!(client.response("metadata/roleRightsPreview", &args)["error"].is_object());
    args["changes"] = json!([{"name":"View","enabled":false}]);
    args["outputSnapshot"] =
        client.request("metadata/roleRightsPreview", &args)["outputSnapshot"].clone();
    fs::write(
        &target,
        own.replace(
            "<Properties>",
            "<Properties><ObjectBelonging>Adopted</ObjectBelonging>",
        ),
    )
    .unwrap();
    assert!(client.response("metadata/roleRightsApply", &args)["error"].is_object());
    assert_eq!(fs::read_to_string(&body).unwrap(), old);
    fs::write(&target, own).unwrap();
    client.request("metadata/roleRightsApply", &args);
    assert_eq!(
        fs::read_to_string(&body).unwrap(),
        old.replace(
            "<name>View</name><value>true",
            "<name>View</name><value>false"
        )
    );
    client.finish();
}
