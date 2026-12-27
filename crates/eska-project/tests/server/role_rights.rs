use super::*;
use std::path::PathBuf;

fn role_test_fixture(
    name: &str,
    build: Option<&str>,
) -> (support::TestDir, PathBuf, PathBuf, PathBuf) {
    let dir = support::TestDir::new();
    let root = dir.0.join(name);
    create::create(&root, &ProjectConfig::new(ProjectType::Configuration)).unwrap();
    if let Some(build) = build {
        fs::write(
            root.join("eska.toml"),
            format!("[project]\ntype='configuration'\n[build]\nplatform_version='{build}'\n"),
        )
        .unwrap();
    }
    let source = root.join("src");
    let rights = source.join("Roles/Operator/Ext/Rights.xml");
    fs::create_dir_all(rights.parent().unwrap()).unwrap();
    (dir, root, source, rights)
}

fn refresh_role_review(client: &mut Client, args: &mut Value) {
    args["snapshot"] = client.request("metadata/roleRights", args)["snapshot"].clone();
}

fn capture_role_preview(client: &mut Client, args: &mut Value) {
    args["outputSnapshot"] =
        client.request("metadata/roleRightsPreview", args)["outputSnapshot"].clone();
}

fn assert_only_operator_rights_written(output: &Value) {
    let written = output["paths"].as_array().unwrap();
    assert_eq!(written.len(), 1);
    assert!(
        Path::new(written[0]["value"].as_str().unwrap()).ends_with("Roles/Operator/Ext/Rights.xml")
    );
}

#[test]
fn role_rights_preserve_neighbors_and_review_exact_candidate() {
    for version in ["2.20", "2.22"] {
        let (_dir, root, body, object, object_xml, old) = role_review_fixture(version);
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
            assert!(
                rows.iter()
                    .any(|r| r["name"] == "View" && r["declared"] == true)
            );
            assert!(
                rows.iter().any(|r| r["name"] == "Insert"
                    && r["declared"] == false
                    && r["enabled"] == false)
            );
            args["snapshot"] = state["snapshot"].clone();
            args["changes"] = json!([{"name":"View","enabled":true}]);
            if !writable {
                assert!(client.response("metadata/roleRightsPreview", &args)["error"].is_object());
                client.finish();
                continue;
            }
            assert_restricted_prerequisite_previews(
                &mut client,
                &mut args,
                &body,
                &old,
                &state["snapshot"],
            );
            args["changes"] = json!([{"name":"Insert","enabled":false}]);
            let no_write = client.request("metadata/roleRightsPreview", &args);
            assert_eq!(no_write["changes"], json!([]));
            assert_eq!(no_write["paths"], json!([]));
            args["changes"] = json!([{"name":"Insert","enabled":true}]);
            let add = client.request("metadata/roleRightsPreview", &args);
            assert_eq!(
                add["changes"],
                json!([{"name":"Insert","before":null,"after":true}])
            );
            args["changes"] = json!([{"name":"View","enabled":true}]);
            let plan = client.request("metadata/roleRightsPreview", &args);
            assert_eq!(
                plan["changes"],
                json!([{"name":"View","before":false,"after":true}])
            );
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

fn role_review_fixture(
    version: &str,
) -> (support::TestDir, PathBuf, PathBuf, PathBuf, String, String) {
    let (dir, root, src, body) = role_test_fixture("roles", None);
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
    (dir, root, body, object, object_xml, old)
}

fn assert_restricted_prerequisite_previews(
    client: &mut Client,
    args: &mut Value,
    body: &Path,
    old: &str,
    snapshot: &Value,
) {
    // A restricted ordinary prerequisite cannot support new Edit.
    args["changes"] = json!([{"name":"View","enabled":true},{"name":"Edit","enabled":true}]);
    let blocked = client.response("metadata/roleRightsPreview", args);
    assert_eq!(blocked["error"]["data"]["details"]["right"], "Edit");
    assert_eq!(
        blocked["error"]["data"]["details"]["missing"],
        json!(["Update"])
    );
    assert_eq!(fs::read_to_string(body).unwrap(), old);

    // Preserve a previously granted ordinary right and allow an unrelated grant.
    let existing = old
        .replace(
            "<name>View</name><value>false",
            "<name>View</name><value>true",
        )
        .replacen(
            "</object>",
            "<right><name>Edit</name><value>true</value></right></object>",
            1,
        );
    fs::write(body, &existing).unwrap();
    refresh_role_review(client, args);
    args["changes"] = json!([{"name":"Edit","enabled":true},{"name":"Insert","enabled":true}]);
    let unrelated = client.request("metadata/roleRightsPreview", args);
    assert_eq!(
        unrelated["changes"],
        json!([{"name":"Insert","before":null,"after":true}])
    );
    assert_eq!(fs::read_to_string(body).unwrap(), existing);
    fs::write(body, old).unwrap();
    args["snapshot"] = snapshot.clone();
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
    let restricted = old.replacen("</object>", "<right><name>Update</name><value>true</value><restriction><condition>Secret</condition></restriction></right><right><name>Edit</name><value>false</value></right></object>", 1);
    fs::write(&body, &restricted).unwrap();
    refresh_role_review(&mut client, &mut args);
    args["changes"] = json!([{"name":"Edit","enabled":true}]);
    let blocked = client.response("metadata/roleRightsPreview", &args);
    assert_eq!(
        blocked["error"]["data"]["details"]["missing"],
        json!(["Update"])
    );
    assert_eq!(fs::read_to_string(&body).unwrap(), restricted);
    fs::write(&body, old).unwrap();
    args["snapshot"] = state["snapshot"].clone();
    args["changes"] = json!([{"name":"Insert","enabled":true}]);
    assert!(client.response("metadata/roleRightsPreview", &args)["error"].is_object());
    args["changes"] = json!([{"name":"View","enabled":false}]);
    capture_role_preview(&mut client, &mut args);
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

/// Synthetic declarations exercise the policy checked independently in native Designer.
#[test]
fn deletion_rights_require_the_verified_profile_and_explicit_dependencies() {
    for (prerequisite, advanced) in [
        ("Delete", "InteractiveDelete"),
        ("Delete", "InteractiveDeleteMarked"),
        ("Edit", "InteractiveSetDeletionMark"),
        ("Edit", "InteractiveClearDeletionMark"),
    ] {
        check_deletion_rights(prerequisite, advanced);
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "The dependency grant, stale rejection, revoke ordering and exact restoration share one review session."
)]
fn check_deletion_rights(prerequisite: &str, advanced: &str) {
    for (kind, version, build, modes, defaults, restricted, supported) in
        DELETION_PROFILES.iter().copied()
    {
        let (_dir, root, src, body) = role_test_fixture("rights", build);
        fs::create_dir_all(src.join(format!("{kind}s"))).unwrap();
        let xml = |inner: &str| {
            format!(
                r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="{version}">{inner}</MetaDataObject>"#
            )
        };
        let config = xml(&format!(
            r#"<Configuration uuid="11111111-1111-4111-8111-111111111111"><Properties><Name>Test</Name>{modes}</Properties><ChildObjects><Role>Operator</Role><{kind}>Subject</{kind}></ChildObjects></Configuration>"#
        ));
        fs::write(src.join("Configuration.xml"), &config).unwrap();
        let object_descriptor = src.join(format!("{kind}s/Subject.xml"));
        let posting_fields = if kind == "Document" && version == "2.22" {
            "<Posting>Deny</Posting><RealTimePosting>Allow</RealTimePosting>"
        } else {
            ""
        };
        let descriptor = xml(&format!(
            r#"<{kind} uuid="22222222-2222-4222-8222-222222222222"><Properties><Name>Subject</Name>{posting_fields}</Properties></{kind}>"#
        ));
        fs::write(&object_descriptor, &descriptor).unwrap();
        fs::write(src.join("Roles/Operator.xml"), xml(r#"<Role uuid="33333333-3333-4333-8333-333333333333"><Properties><Name>Operator</Name></Properties></Role>"#)).unwrap();
        let constraint = if restricted {
            "<restriction><condition>Secret</condition></restriction>"
        } else {
            ""
        };
        let right =
            |name, enabled| format!("<right><name>{name}</name><value>{enabled}</value></right>");
        let old = format!(
            "\u{feff}<Rights xmlns='http://v8.1c.ru/8.2/roles' version='{version}'>\r\n<setForNewObjects>{defaults}</setForNewObjects><object><name>{kind}.Subject</name><right><name>Read</name><value>true</value>{constraint}</right>{}{}{}{}{}</object>\r\n<object><name>{kind}.Subject.Attribute.Note</name>{}</object>\r\n<object><name>Configuration.Test</name>{}</object><object><name>Subsystem.Module</name>{}</object>\r\n</Rights>",
            right("Update", true),
            right("View", true),
            right("Edit", prerequisite != "Edit"),
            right("Delete", false),
            right(advanced, false),
            right("Delete", true),
            right("ThinClient", true),
            right("View", true),
        );
        fs::write(&body, &old).unwrap();
        let (mut client, open) = role_proof_open(&root, &json!({"kind":"current"}));
        let project = &open["projects"][0];
        let mut args = json!({"sessionId":open["sessionId"],"projectId":project["projectId"],"generation":project["generation"],
            "objectId":format!("{}:Subject",kind.to_lowercase()),"roleId":"role:Operator"});
        let state = client.request("metadata/roleRights", &args);
        for name in [prerequisite, advanced] {
            let item = state["rights"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["name"] == name)
                .unwrap();
            assert_eq!(
                item["editable"],
                supported || name == "Edit",
                "{kind} {version} {build:?} {defaults} {name}"
            );
            assert_eq!(item["declared"], true);
        }
        if version == "2.22" && supported {
            let without_read =
                ["Read", "Update", "View", "Edit"]
                    .iter()
                    .fold(old.clone(), |text, name| {
                        text.replacen(
                            &format!("<name>{name}</name><value>true"),
                            &format!("<name>{name}</name><value>false"),
                            1,
                        )
                    });
            fs::write(&body, &without_read).unwrap();
            refresh_role_review(&mut client, &mut args);
            args["changes"] = json!([{"name":"Delete","enabled":true}]);
            let blocked = client.response("metadata/roleRightsPreview", &args);
            assert_eq!(blocked["error"]["data"]["details"]["right"], "Delete");
            assert_eq!(
                blocked["error"]["data"]["details"]["missing"],
                json!(["Read"])
            );
            assert_eq!(fs::read_to_string(&body).unwrap(), without_read);
            fs::write(&body, &old).unwrap();
            args["snapshot"] = state["snapshot"].clone();
            if kind == "Document" {
                assert!(
                    !state["rights"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|row| row["name"] == "Posting" && row["editable"] == true)
                );
                args["changes"] = json!([{"name":"Posting","enabled":true}]);
                assert!(client.response("metadata/roleRightsPreview", &args)["error"].is_object());
            }
        }
        args["snapshot"] = state["snapshot"].clone();
        args["changes"] = json!([{"name":advanced,"enabled":true}]);
        let blocked = client.response("metadata/roleRightsPreview", &args);
        assert!(blocked["error"].is_object());
        if supported && !restricted {
            assert_eq!(blocked["error"]["data"]["details"]["right"], advanced);
            assert_eq!(
                blocked["error"]["data"]["details"]["missing"],
                json!([prerequisite])
            );
        }
        args["changes"] =
            json!([{"name":prerequisite,"enabled":true},{"name":advanced,"enabled":true}]);
        if !supported || restricted {
            let blocked = client.response("metadata/roleRightsPreview", &args);
            assert!(blocked["error"].is_object());
            if restricted {
                assert_eq!(blocked["error"]["data"]["details"]["right"], prerequisite);
                assert_eq!(
                    blocked["error"]["data"]["details"]["missing"],
                    json!(["Read"])
                );
            }
            assert_eq!(fs::read_to_string(&body).unwrap(), old);
            client.finish();
            continue;
        }
        let preview = client.request("metadata/roleRightsPreview", &args);
        assert_eq!(
            preview["changes"],
            json!([
                {"name":prerequisite,"before":false,"after":true},{"name":advanced,"before":false,"after":true}
            ])
        );
        assert_eq!(fs::read_to_string(&body).unwrap(), old);
        args["outputSnapshot"] = preview["outputSnapshot"].clone();
        fs::write(&object_descriptor, format!("{descriptor}<!-- stale -->")).unwrap();
        assert!(client.response("metadata/roleRightsApply", &args)["error"].is_object());
        assert_eq!(fs::read_to_string(&body).unwrap(), old);
        fs::write(&object_descriptor, &descriptor).unwrap();
        let result = client.request("metadata/roleRightsApply", &args);
        let edited = old
            .replace(&right(prerequisite, false), &right(prerequisite, true))
            .replace(&right(advanced, false), &right(advanced, true));
        assert_eq!(fs::read_to_string(&body).unwrap(), edited);
        args["generation"] = result["generation"].clone();
        refresh_role_review(&mut client, &mut args);
        args["changes"] = json!([{"name":prerequisite,"enabled":false}]);
        let blocked = client.response("metadata/roleRightsPreview", &args);
        assert_eq!(blocked["error"]["data"]["details"]["right"], advanced);
        assert_eq!(
            blocked["error"]["data"]["details"]["missing"],
            json!([prerequisite])
        );
        assert_eq!(fs::read_to_string(&body).unwrap(), edited);
        args["changes"] =
            json!([{"name":prerequisite,"enabled":false},{"name":advanced,"enabled":false}]);
        capture_role_preview(&mut client, &mut args);
        client.request("metadata/roleRightsApply", &args);
        assert_eq!(fs::read_to_string(&body).unwrap(), old);
        assert_eq!(
            fs::read_to_string(src.join("Configuration.xml")).unwrap(),
            config
        );
        client.finish();
    }
}

type DeletionProfile = (
    &'static str,
    &'static str,
    Option<&'static str>,
    &'static str,
    bool,
    bool,
    bool,
);

const DELETION_PROFILES: &[DeletionProfile] = {
    const MODES_83: &str = "<CompatibilityMode>Version8_3_27</CompatibilityMode>";
    const MODES_85: &str = "<CompatibilityMode>Version8_5_4</CompatibilityMode><ConfigurationExtensionCompatibilityMode>Version8_5_4</ConfigurationExtensionCompatibilityMode><InterfaceCompatibilityMode>Taxi</InterfaceCompatibilityMode>";
    &[
        (
            "Catalog",
            "2.20",
            Some("8.3.27.2342"),
            MODES_83,
            false,
            false,
            true,
        ),
        (
            "Document",
            "2.20",
            Some("8.3.27.2342"),
            MODES_83,
            false,
            false,
            true,
        ),
        (
            "Catalog",
            "2.20",
            Some("8.3.27.2342"),
            MODES_83,
            false,
            true,
            true,
        ),
        (
            "Catalog",
            "2.20",
            Some("8.3.27.2342"),
            MODES_83,
            true,
            false,
            false,
        ),
        (
            "Document",
            "2.22",
            Some("8.3.27.2342"),
            MODES_83,
            false,
            false,
            false,
        ),
        ("Catalog", "2.20", None, MODES_83, false, false, false),
        (
            "Catalog",
            "2.20",
            Some("8.5.4.2072"),
            MODES_85,
            false,
            false,
            false,
        ),
        (
            "Catalog",
            "2.22",
            Some("8.5.4.2072"),
            MODES_85,
            false,
            false,
            true,
        ),
        (
            "Document",
            "2.22",
            Some("8.5.4.2072"),
            MODES_85,
            false,
            false,
            true,
        ),
        (
            "Document",
            "2.22",
            Some("8.5.4.2072"),
            MODES_85,
            false,
            true,
            true,
        ),
        (
            "Document",
            "2.22",
            Some("8.5.4.2072"),
            MODES_85,
            true,
            false,
            false,
        ),
        (
            "Catalog",
            "2.22",
            Some("8.5.4.2072"),
            MODES_83,
            false,
            false,
            false,
        ),
        (
            "Document",
            "2.22",
            Some("8.5.4.2028"),
            MODES_85,
            false,
            false,
            false,
        ),
    ]
};

const POSTING_ALLOWED_POSTING: &str =
    "<Posting>Allow</Posting><RealTimePosting>Allow</RealTimePosting>";
const POSTING_REGULAR_ONLY: &str =
    "<Posting>Allow</Posting><RealTimePosting>Deny</RealTimePosting>";

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Each native posting action keeps its profile change, prerequisite refusal and restoration in one revision flow."
)]
fn posting_rights_are_scoped_to_the_verified_document_and_preserve_explicit_values() {
    let rights = [
        ("Posting", &["Read", "Update"][..]),
        ("UndoPosting", &["Read", "Update"][..]),
        (
            "InteractivePosting",
            &["Read", "Update", "View", "Edit", "Posting"][..],
        ),
        (
            "InteractivePostingRegular",
            &[
                "Read",
                "Update",
                "View",
                "Edit",
                "Posting",
                "InteractivePosting",
            ][..],
        ),
        (
            "InteractiveUndoPosting",
            &["Read", "Update", "View", "Edit", "UndoPosting"][..],
        ),
        (
            "InteractiveChangeOfPosted",
            &["Read", "Update", "View", "Edit"][..],
        ),
    ];
    for (kind, version, build, profile, mode, defaults, supported) in
        POSTING_PROFILES.iter().copied()
    {
        let (_dir, root, src, body) = role_test_fixture("rights", build);
        fs::create_dir_all(src.join(format!("{kind}s"))).unwrap();
        let xml = |inner: &str| {
            format!(
                r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="{version}">{inner}</MetaDataObject>"#
            )
        };
        let config = xml(&format!(
            r#"<Configuration uuid="11111111-1111-4111-8111-111111111111"><Properties><Name>Test</Name>{profile}</Properties><ChildObjects><Role>Operator</Role><{kind}>Subject</{kind}></ChildObjects></Configuration>"#
        ));
        fs::write(src.join("Configuration.xml"), &config).unwrap();
        let object_descriptor = src.join(format!("{kind}s/Subject.xml"));
        let descriptor = xml(&format!(
            r#"<{kind} uuid="22222222-2222-4222-8222-222222222222"><Properties><Name>Subject</Name>{mode}</Properties></{kind}>"#
        ));
        fs::write(&object_descriptor, &descriptor).unwrap();
        fs::write(src.join("Roles/Operator.xml"), xml(r#"<Role uuid="33333333-3333-4333-8333-333333333333"><Properties><Name>Operator</Name></Properties></Role>"#)).unwrap();

        let right =
            |name, enabled| format!("<right><name>{name}</name><value>{enabled}</value></right>");
        let client_rights = ["Read", "Update", "View", "Edit"]
            .into_iter()
            .chain(rights.map(|(name, _)| name))
            .map(|name| right(name, false))
            .collect::<String>();
        let old = format!(
            r#"<Rights xmlns="http://v8.1c.ru/8.2/roles" version="{version}"><setForNewObjects>{defaults}</setForNewObjects><object><name>{kind}.Subject</name>{client_rights}</object><object><name>Configuration.Test</name>{}</object><object><name>{kind}.Subject.Attribute.Note</name>{}</object></Rights>"#,
            right("Output", true),
            right("Read", true)
        );
        fs::write(&body, &old).unwrap();
        let (mut client, open) = role_proof_open(&root, &json!({"kind":"current"}));
        let project = &open["projects"][0];
        let mut args = json!({"sessionId":open["sessionId"],"projectId":project["projectId"],"generation":project["generation"],
            "objectId":format!("{}:Subject",kind.to_lowercase()),"roleId":"role:Operator"});
        for (name, deps) in rights {
            let state = client.request("metadata/roleRights", &args);
            let row = state["rights"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["name"] == name)
                .unwrap();
            assert_eq!(row["editable"], supported, "{kind} {mode} {name}");
            assert_eq!(row["declared"], true);
            args["snapshot"] = state["snapshot"].clone();
            args["changes"] = json!([{"name":name,"enabled":true}]);
            let blocked = client.response("metadata/roleRightsPreview", &args);
            assert!(blocked["error"].is_object());
            assert_eq!(fs::read_to_string(&body).unwrap(), old);
            if !supported {
                continue;
            }
            assert_eq!(blocked["error"]["data"]["details"]["missing"], json!(deps));
            let complete = deps.iter().copied().chain([name]).collect::<Vec<_>>();
            args["changes"] = json!(
                complete
                    .iter()
                    .map(|name| json!({"name":name,"enabled":true}))
                    .collect::<Vec<_>>()
            );
            let preview = client.request("metadata/roleRightsPreview", &args);
            args["outputSnapshot"] = preview["outputSnapshot"].clone();
            let other_mode = if mode == POSTING_ALLOWED_POSTING {
                POSTING_REGULAR_ONLY
            } else {
                POSTING_ALLOWED_POSTING
            };
            fs::write(&object_descriptor, descriptor.replace(mode, other_mode)).unwrap();
            assert!(client.response("metadata/roleRightsApply", &args)["error"].is_object());
            assert_eq!(fs::read_to_string(&body).unwrap(), old);
            fs::write(&object_descriptor, &descriptor).unwrap();
            let applied = client.request("metadata/roleRightsApply", &args);
            let edited = complete.iter().fold(old.clone(), |xml, name| {
                xml.replacen(&right(name, false), &right(name, true), 1)
            });
            assert_eq!(fs::read_to_string(&body).unwrap(), edited);
            args["generation"] = applied["generation"].clone();
            refresh_role_review(&mut client, &mut args);
            let dep = deps.last().unwrap();
            args["changes"] = json!([{"name":dep,"enabled":false}]);
            assert!(client.response("metadata/roleRightsPreview", &args)["error"].is_object());
            assert_eq!(fs::read_to_string(&body).unwrap(), edited);
            args["changes"] = json!(
                complete
                    .iter()
                    .map(|name| json!({"name":name,"enabled":false}))
                    .collect::<Vec<_>>()
            );
            capture_role_preview(&mut client, &mut args);
            let reverted = client.request("metadata/roleRightsApply", &args);
            args["generation"] = reverted["generation"].clone();
            assert_eq!(fs::read_to_string(&body).unwrap(), old);
        }
        if supported {
            let restricted = old.replacen(
                &right("Posting", false),
                "<right><name>Posting</name><value>true</value><restriction><condition>Secret</condition></restriction></right>",
                1,
            );
            let restricted = ["Read", "Update", "View", "Edit"]
                .iter()
                .fold(restricted, |xml, name| {
                    xml.replacen(&right(name, false), &right(name, true), 1)
                });
            fs::write(&body, &restricted).unwrap();
            let state = client.request("metadata/roleRights", &args);
            assert!(
                state["rights"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|row| row["name"] == "Posting"
                        && row["restricted"] == true
                        && row["editable"] == false)
            );
            args["snapshot"] = state["snapshot"].clone();
            args["changes"] = json!([{"name":"InteractivePosting","enabled":true}]);
            let blocked = client.response("metadata/roleRightsPreview", &args);
            assert_eq!(
                blocked["error"]["data"]["details"]["missing"],
                json!(["Posting"])
            );
            assert_eq!(fs::read_to_string(&body).unwrap(), restricted);
        }
        assert_eq!(fs::read_to_string(&object_descriptor).unwrap(), descriptor);
        assert_eq!(
            fs::read_to_string(src.join("Configuration.xml")).unwrap(),
            config
        );
        client.finish();
    }
}

type PostingProfile = (
    &'static str,
    &'static str,
    Option<&'static str>,
    &'static str,
    &'static str,
    bool,
    bool,
);

const POSTING_PROFILES: &[PostingProfile] = {
    const MODES_83: &str = "<CompatibilityMode>Version8_3_27</CompatibilityMode>";
    const MODES_85: &str = "<CompatibilityMode>Version8_5_4</CompatibilityMode><ConfigurationExtensionCompatibilityMode>Version8_5_4</ConfigurationExtensionCompatibilityMode><InterfaceCompatibilityMode>Taxi</InterfaceCompatibilityMode>";
    const DENY_POSTING: &str = "<Posting>Deny</Posting><RealTimePosting>Allow</RealTimePosting>";
    const MISSING_REALTIME: &str = "<Posting>Allow</Posting>";
    const DUPLICATE_POSTING: &str =
        "<Posting>Allow</Posting><Posting>Deny</Posting><RealTimePosting>Allow</RealTimePosting>";
    const WRONG_NAMESPACE: &str =
        "<Posting>Allow</Posting><RealTimePosting xmlns='urn:unknown'>Allow</RealTimePosting>";
    &[
        (
            "Document",
            "2.20",
            Some("8.3.27.2342"),
            MODES_83,
            POSTING_ALLOWED_POSTING,
            false,
            true,
        ),
        (
            "Document",
            "2.20",
            Some("8.3.27.2342"),
            MODES_83,
            POSTING_REGULAR_ONLY,
            false,
            true,
        ),
        (
            "Document",
            "2.20",
            Some("8.3.27.2342"),
            MODES_83,
            POSTING_ALLOWED_POSTING,
            true,
            false,
        ),
        (
            "Document",
            "2.20",
            Some("8.3.27.2342"),
            MODES_83,
            "",
            false,
            false,
        ),
        (
            "Document",
            "2.20",
            Some("8.3.27.2342"),
            MODES_83,
            DENY_POSTING,
            false,
            false,
        ),
        (
            "Document",
            "2.20",
            Some("8.3.27.2342"),
            MODES_83,
            MISSING_REALTIME,
            false,
            false,
        ),
        (
            "Document",
            "2.20",
            Some("8.3.27.2342"),
            MODES_83,
            DUPLICATE_POSTING,
            false,
            false,
        ),
        (
            "Catalog",
            "2.20",
            Some("8.3.27.2342"),
            MODES_83,
            POSTING_ALLOWED_POSTING,
            false,
            false,
        ),
        (
            "Document",
            "2.22",
            Some("8.5.4.2072"),
            MODES_85,
            POSTING_ALLOWED_POSTING,
            false,
            true,
        ),
        (
            "Document",
            "2.22",
            Some("8.5.4.2072"),
            MODES_85,
            POSTING_REGULAR_ONLY,
            false,
            true,
        ),
        (
            "Document",
            "2.22",
            Some("8.5.4.2072"),
            MODES_85,
            POSTING_ALLOWED_POSTING,
            true,
            false,
        ),
        (
            "Document",
            "2.22",
            Some("8.5.4.2072"),
            MODES_85,
            DENY_POSTING,
            false,
            false,
        ),
        (
            "Document",
            "2.22",
            Some("8.5.4.2072"),
            MODES_85,
            MISSING_REALTIME,
            false,
            false,
        ),
        (
            "Document",
            "2.22",
            Some("8.5.4.2072"),
            MODES_85,
            DUPLICATE_POSTING,
            false,
            false,
        ),
        (
            "Document",
            "2.22",
            Some("8.5.4.2072"),
            MODES_85,
            WRONG_NAMESPACE,
            false,
            false,
        ),
        (
            "Document",
            "2.22",
            Some("8.5.4.2072"),
            MODES_83,
            POSTING_ALLOWED_POSTING,
            false,
            false,
        ),
        (
            "Catalog",
            "2.22",
            Some("8.5.4.2072"),
            MODES_85,
            POSTING_ALLOWED_POSTING,
            false,
            false,
        ),
        (
            "Document",
            "2.20",
            Some("8.5.4.2072"),
            MODES_85,
            POSTING_ALLOWED_POSTING,
            false,
            false,
        ),
        (
            "Document",
            "2.22",
            Some("8.5.4.2028"),
            MODES_85,
            POSTING_ALLOWED_POSTING,
            false,
            false,
        ),
        (
            "Document",
            "2.20",
            None,
            MODES_83,
            POSTING_ALLOWED_POSTING,
            false,
            false,
        ),
    ]
};

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The same role session exercises configuration and object scope isolation, aliasing and proof rejection."
)]
fn configuration_rights_do_not_share_the_object_profile() {
    for (version, build, modes, defaults, supported) in configuration_profiles() {
        let (_dir, root, src, body) = role_test_fixture("global", Some(build));
        fs::create_dir_all(src.join("Catalogs")).unwrap();
        let xml = |inner: &str| {
            format!(
                r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="{version}">{inner}</MetaDataObject>"#
            )
        };
        let config = xml(&format!(
            r#"<Configuration uuid="11111111-1111-4111-8111-111111111111"><Properties><Name>Test</Name>{modes}</Properties><ChildObjects><Role>Operator</Role><Catalog>People</Catalog></ChildObjects></Configuration>"#,
        ));
        fs::write(src.join("Configuration.xml"), &config).unwrap();
        fs::write(src.join("Catalogs/People.xml"), xml(r#"<Catalog uuid="22222222-2222-4222-8222-222222222222"><Properties><Name>People</Name></Properties></Catalog>"#)).unwrap();
        fs::write(src.join("Roles/Operator.xml"), xml(r#"<Role uuid="33333333-3333-4333-8333-333333333333"><Properties><Name>Operator</Name></Properties></Role>"#)).unwrap();
        let right =
            |name, enabled| format!("<right><name>{name}</name><value>{enabled}</value></right>");
        let old = format!(
            "\u{feff}<Rights xmlns='http://v8.1c.ru/8.2/roles' version='{version}'>\r\n<setForNewObjects>{defaults}</setForNewObjects><object><name>Configuration.Test</name>{}{}{}{}<right><name>Output</name><value>true</value><restriction><condition>Secret</condition></restriction></right></object>\r\n<object><name>Catalog.People</name>{}</object>\r\n</Rights>",
            right("Administration", false),
            right("DataAdministration", false),
            right("AllFunctionsMode", false),
            right("VendorGlobal", false),
            right("Read", true),
        );
        fs::write(&body, &old).unwrap();
        let (mut client, open) = role_proof_open(&root, &json!({"kind":"current"}));
        let project = &open["projects"][0];
        let mut args = json!({"sessionId":open["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"roleId":"role:Operator"});
        let configuration = project["root"]["objectId"].clone();
        assert!(configuration.as_str().is_some());
        let choices = client.request("metadata/roleRights", &args);
        assert!(
            choices["objects"]
                .as_array()
                .unwrap()
                .iter()
                .any(|entry| entry["id"] == configuration && entry["scope"] == "configuration")
        );
        args["objectId"] = configuration;
        let globals = client.request("metadata/roleRights", &args);
        let rows = globals["rights"].as_array().unwrap();
        assert_eq!(globals["paths"].as_array().unwrap().len(), 3);
        assert_eq!(globals["scope"], "configuration");
        assert_eq!(globals["writable"], supported);
        assert!(rows.iter().any(|row| row["name"] == "Administration"
            && row["category"] == "administration"
            && row["caption"]["ru-RU"] == "Администрирование"));
        assert!(
            !rows
                .iter()
                .any(|row| row["name"] == "TechnicalSpecialistMode")
        );
        assert_eq!(rows.len(), if supported { 25 } else { 5 });
        assert!(!rows.iter().any(|row| row["name"] == "Read"));
        assert!(rows.iter().any(|row| row["name"] == "Output"
            && row["restricted"] == true
            && row["editable"] == false));
        assert!(
            rows.iter()
                .any(|row| row["name"] == "Administration" && row["editable"] == supported)
        );
        assert!(rows.iter().any(|row| row["name"] == "VendorGlobal"
            && row["declared"] == true
            && row["editable"] == false));
        assert!(
            rows.iter()
                .any(|row| row["name"] == "AllFunctionsMode" && row["editable"] == false)
        );
        assert!(
            !rows
                .iter()
                .any(|row| row["name"] == "TechnicalSpecialistMode" && row["editable"] == true)
        );
        if supported {
            let both = old.replace(
                &right("AllFunctionsMode", false),
                &(right("AllFunctionsMode", false) + &right("TechnicalSpecialistMode", true)),
            );
            fs::write(&body, &both).unwrap();
            let observed = client.request("metadata/roleRights", &args);
            let observed = observed["rights"].as_array().unwrap();
            assert!(!observed.iter().any(|row| row["name"] == "AllFunctionsMode"));
            assert!(
                observed
                    .iter()
                    .any(|row| row["name"] == "TechnicalSpecialistMode"
                        && row["declared"] == true
                        && row["enabled"] == true
                        && row["editable"] == false)
            );
            assert_eq!(fs::read_to_string(&body).unwrap(), both);
            fs::write(&body, &old).unwrap();
        }
        args["snapshot"] = globals["snapshot"].clone();
        for name in [
            "Read",
            "VendorGlobal",
            "InteractiveSetDeletionMark",
            "InteractiveClearDeletionMark",
            "InteractiveDeleteMarked",
            "AllFunctionsMode",
            "TechnicalSpecialistMode",
        ] {
            args["changes"] = json!([{"name":name,"enabled":true}]);
            assert!(
                client.response("metadata/roleRightsPreview", &args)["error"].is_object(),
                "{name}"
            );
        }
        args["changes"] = json!([{"name":"Output","enabled":false}]);
        assert!(client.response("metadata/roleRightsPreview", &args)["error"].is_object());
        args["changes"] = json!([{"name":"Administration","enabled":true}]);
        let blocked = client.response("metadata/roleRightsPreview", &args);
        assert!(blocked["error"].is_object());
        assert_eq!(fs::read_to_string(&body).unwrap(), old);
        if !supported {
            client.finish();
            continue;
        }
        assert_eq!(
            blocked["error"]["data"]["details"]["missing"],
            json!(["DataAdministration"])
        );
        args["changes"] = json!([{"name":"ThinClient","enabled":true}]);
        let client_preview = client.request("metadata/roleRightsPreview", &args);
        assert_eq!(
            client_preview["changes"],
            json!([{"name":"ThinClient","before":null,"after":true}])
        );
        args["changes"] = json!([{"name":"Administration","enabled":true},{"name":"DataAdministration","enabled":true}]);
        capture_role_preview(&mut client, &mut args);
        let mut wrong = args.clone();
        wrong["objectId"] = json!("catalog:People");
        wrong["snapshot"] = client.request("metadata/roleRights", &wrong)["snapshot"].clone();
        assert!(client.response("metadata/roleRightsApply", &wrong)["error"].is_object());
        assert_eq!(fs::read_to_string(&body).unwrap(), old);
        if version == "2.22" {
            let object_state = client.request("metadata/roleRights", &wrong);
            assert!(
                object_state["rights"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|row| row["name"] == "Delete" && row["editable"] == true)
            );
            let descriptor = src.join("Configuration.xml");
            fs::write(&descriptor, config.replace(">Taxi<", ">Version8_2<")).unwrap();
            let stale = client.response("metadata/roleRightsApply", &args);
            assert_eq!(
                stale["error"]["data"]["details"]["reason"],
                "role_rights_review_required"
            );
            assert_eq!(fs::read_to_string(&body).unwrap(), old);
            fs::write(&descriptor, &config).unwrap();
        }
        let applied = client.request("metadata/roleRightsApply", &args);
        let updated = old
            .replace(
                &right("Administration", false),
                &right("Administration", true),
            )
            .replace(
                &right("DataAdministration", false),
                &right("DataAdministration", true),
            );
        assert_eq!(fs::read_to_string(&body).unwrap(), updated);
        args["generation"] = applied["generation"].clone();
        refresh_role_review(&mut client, &mut args);
        args["changes"] = json!([{"name":"DataAdministration","enabled":false}]);
        let blocked = client.response("metadata/roleRightsPreview", &args);
        assert_eq!(
            blocked["error"]["data"]["details"]["right"],
            "Administration"
        );
        assert_eq!(
            blocked["error"]["data"]["details"]["missing"],
            json!(["DataAdministration"])
        );
        assert_eq!(fs::read_to_string(&body).unwrap(), updated);
        assert_eq!(
            fs::read_to_string(src.join("Configuration.xml")).unwrap(),
            config
        );
        client.finish();
    }
}

fn configuration_profiles()
-> impl IntoIterator<Item = (&'static str, &'static str, String, bool, bool)> {
    const MODES_83: &str = "<CompatibilityMode>Version8_3_27</CompatibilityMode>";
    const MODES_85: &str = "<CompatibilityMode>Version8_5_4</CompatibilityMode><ConfigurationExtensionCompatibilityMode>Version8_5_4</ConfigurationExtensionCompatibilityMode><InterfaceCompatibilityMode>Taxi</InterfaceCompatibilityMode>";
    [
        ("2.20", "8.3.27.2342", MODES_83.to_owned(), false, true),
        ("2.20", "8.3.27.2342", MODES_83.to_owned(), true, false),
        ("2.22", "8.3.27.2342", MODES_83.to_owned(), false, false),
        ("2.20", "8.5.4.2072", MODES_85.to_owned(), false, false),
        ("2.22", "8.5.4.2072", MODES_85.to_owned(), false, true),
        ("2.22", "8.5.4.2072", MODES_85.to_owned(), true, false),
        ("2.22", "8.5.4.2028", MODES_85.to_owned(), false, false),
        ("2.22", "8.5.4.2072", MODES_83.to_owned(), false, false),
        (
            "2.22",
            "8.5.4.2072",
            MODES_85.replace(
                "Version8_5_4</ConfigurationExtension",
                "Version8_3_27</ConfigurationExtension",
            ),
            false,
            false,
        ),
        (
            "2.22",
            "8.5.4.2072",
            MODES_85.replace(">Taxi<", ">Version8_2<"),
            false,
            false,
        ),
        (
            "2.22",
            "8.5.4.2072",
            MODES_85.replace(
                "<InterfaceCompatibilityMode>Taxi</InterfaceCompatibilityMode>",
                "",
            ),
            false,
            false,
        ),
        (
            "2.22",
            "8.5.4.2072",
            format!(
                "{MODES_85}<InterfaceCompatibilityMode xmlns='urn:unknown'>Taxi</InterfaceCompatibilityMode>"
            ),
            false,
            false,
        ),
    ]
}

const INFORMATION_REGISTER_DAY: &str =
    "<InformationRegisterPeriodicity>Day</InformationRegisterPeriodicity>";
const INFORMATION_REGISTER_NONPERIODICAL: &str =
    "<InformationRegisterPeriodicity>Nonperiodical</InformationRegisterPeriodicity>";
const INFORMATION_REGISTER_NONPERIODICAL_85: &str = "<InformationRegisterPeriodicity>Nonperiodical</InformationRegisterPeriodicity><MainFilterOnPeriod>false</MainFilterOnPeriod>";

#[test]
fn role_rights_distinguish_information_register_profile_from_object_grants() {
    for (mode, period, default_on, build, version, compatibility, supported) in
        INFORMATION_REGISTER_PROFILES.iter().copied()
    {
        let (_dir, root, src, body) = role_test_fixture("rights", Some(build));
        fs::create_dir_all(src.join("InformationRegisters")).unwrap();
        let xml = |inner: &str| {
            format!(
                r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="{version}">{inner}</MetaDataObject>"#
            )
        };
        let config = xml(&format!(
            r#"<Configuration uuid="11111111-1111-4111-8111-111111111111"><Properties><Name>Test</Name>{compatibility}</Properties><ChildObjects><Role>Operator</Role><InformationRegister>Daily</InformationRegister></ChildObjects></Configuration>"#,
        ));
        fs::write(src.join("Configuration.xml"), &config).unwrap();
        fs::write(src.join("Roles/Operator.xml"), xml(r#"<Role uuid="22222222-2222-4222-8222-222222222222"><Properties><Name>Operator</Name></Properties></Role>"#)).unwrap();
        let descriptor_path = src.join("InformationRegisters/Daily.xml");
        let descriptor = xml(&format!(
            r#"<InformationRegister uuid="33333333-3333-4333-8333-333333333333"><Properties><Name>Daily</Name><WriteMode>{mode}</WriteMode>{period}</Properties></InformationRegister>"#
        ));
        fs::write(&descriptor_path, &descriptor).unwrap();
        let old = format!(
            r#"<Rights xmlns="http://v8.1c.ru/8.2/roles" version="{version}"><setForNewObjects>{default_on}</setForNewObjects><object><name>InformationRegister.Daily</name><right><name>Read</name><value>true</value></right><right><name>Update</name><value>false</value></right><right><name>View</name><value>true</value></right><right><name>Insert</name><value>false</value></right><right><name>ReadDataHistory</name><value>false</value></right></object><object><name>Catalog.Daily</name><right><name>Update</name><value>false</value></right></object><object><name>Configuration.Test</name><right><name>Output</name><value>true</value></right></object></Rights>"#
        );
        fs::write(&body, &old).unwrap();
        let (mut client, open) = role_proof_open(&root, &json!({"kind":"current"}));
        let project = &open["projects"][0];
        let mut args = json!({"sessionId":open["sessionId"],"projectId":project["projectId"],"generation":project["generation"],
            "objectId":"information-register:Daily","roleId":"role:Operator"});
        let pair = client.request("metadata/roleRights", &args);
        assert_eq!(pair["objects"][0]["kind"], "InformationRegister");
        assert_eq!(pair["scope"], "object");
        assert_eq!(pair["writable"], supported);
        let rows = pair["rights"].as_array().unwrap();
        for name in ["Read", "Update", "View", "Insert", "ReadDataHistory"] {
            let item = rows.iter().find(|row| row["name"] == name).unwrap();
            assert_eq!(
                item["editable"],
                supported && matches!(name, "Read" | "View" | "Update")
            );
        }
        args["snapshot"] = pair["snapshot"].clone();
        for name in [
            "Insert",
            "Delete",
            "Write",
            "InteractiveInsert",
            "ReadDataHistory",
            "Output",
        ] {
            args["changes"] = json!([{"name":name,"enabled":true}]);
            assert!(client.response("metadata/roleRightsPreview", &args)["error"].is_object());
        }
        args["changes"] = json!([{"name":"Edit","enabled":true}]);
        let blocked = client.response("metadata/roleRightsPreview", &args);
        assert!(blocked["error"].is_object());
        assert_eq!(fs::read_to_string(&body).unwrap(), old);
        if supported {
            assert_eq!(
                blocked["error"]["data"]["details"]["missing"],
                json!(["Update"])
            );
            args["changes"] =
                json!([{"name":"Update","enabled":true},{"name":"Edit","enabled":true}]);
            let preview = client.request("metadata/roleRightsPreview", &args);
            args["outputSnapshot"] = preview["outputSnapshot"].clone();
            let switched = match (period, version) {
                (INFORMATION_REGISTER_DAY, "2.22") => INFORMATION_REGISTER_NONPERIODICAL_85,
                (INFORMATION_REGISTER_DAY, _) => INFORMATION_REGISTER_NONPERIODICAL,
                _ => INFORMATION_REGISTER_DAY,
            };
            fs::write(&descriptor_path, descriptor.replace(period, switched)).unwrap();
            assert!(client.response("metadata/roleRightsApply", &args)["error"].is_object());
            assert_eq!(fs::read_to_string(&body).unwrap(), old);
            fs::write(&descriptor_path, &descriptor).unwrap();
            client.request("metadata/roleRightsApply", &args);
            let updated = fs::read_to_string(&body).unwrap();
            assert!(updated.contains("<name>Edit</name><value>true</value>"));
            assert!(updated.contains("<name>Update</name><value>true</value>"));
            let unaffected = "<object><name>Catalog.Daily</name>";
            assert_eq!(
                updated.split_once(unaffected).unwrap().1,
                old.split_once(unaffected).unwrap().1
            );
        }
        assert_eq!(fs::read_to_string(&descriptor_path).unwrap(), descriptor);
        assert_eq!(
            fs::read_to_string(src.join("Configuration.xml")).unwrap(),
            config
        );
        client.finish();
    }
}

const INFORMATION_REGISTER_PROFILES: &[(&str, &str, bool, &str, &str, &str, bool)] = {
    const NONPERIODICAL_WRONG_FILTER: &str = "<InformationRegisterPeriodicity>Nonperiodical</InformationRegisterPeriodicity><MainFilterOnPeriod>true</MainFilterOnPeriod>";
    const NONPERIODICAL_FOREIGN_FILTER: &str = "<InformationRegisterPeriodicity>Nonperiodical</InformationRegisterPeriodicity><MainFilterOnPeriod xmlns='urn:unknown'>false</MainFilterOnPeriod>";
    const NONPERIODICAL_DUPLICATE_FILTER: &str = "<InformationRegisterPeriodicity>Nonperiodical</InformationRegisterPeriodicity><MainFilterOnPeriod>false</MainFilterOnPeriod><MainFilterOnPeriod>true</MainFilterOnPeriod>";
    const MODES_83: &str = "<CompatibilityMode>Version8_3_27</CompatibilityMode>";
    const MODES_85: &str = "<CompatibilityMode>Version8_5_4</CompatibilityMode><ConfigurationExtensionCompatibilityMode>Version8_5_4</ConfigurationExtensionCompatibilityMode><InterfaceCompatibilityMode>Taxi</InterfaceCompatibilityMode>";
    const DUPLICATE_DAY: &str = concat!(
        "<InformationRegisterPeriodicity>Day</InformationRegisterPeriodicity>",
        "<InformationRegisterPeriodicity>Nonperiodical</InformationRegisterPeriodicity>"
    );
    const MONTH: &str = "<InformationRegisterPeriodicity>Month</InformationRegisterPeriodicity>";
    const FOREIGN: &str =
        "<InformationRegisterPeriodicity xmlns='urn:unknown'>Day</InformationRegisterPeriodicity>";
    &[
        (
            "Independent",
            INFORMATION_REGISTER_DAY,
            false,
            "8.3.27.2342",
            "2.20",
            MODES_83,
            true,
        ),
        (
            "Independent",
            INFORMATION_REGISTER_NONPERIODICAL,
            false,
            "8.3.27.2342",
            "2.20",
            MODES_83,
            true,
        ),
        (
            "Independent",
            INFORMATION_REGISTER_NONPERIODICAL,
            true,
            "8.3.27.2342",
            "2.20",
            MODES_83,
            false,
        ),
        (
            "Independent",
            "",
            false,
            "8.3.27.2342",
            "2.20",
            MODES_83,
            false,
        ),
        (
            "Independent",
            DUPLICATE_DAY,
            false,
            "8.3.27.2342",
            "2.20",
            MODES_83,
            false,
        ),
        (
            "Independent",
            MONTH,
            false,
            "8.3.27.2342",
            "2.20",
            MODES_83,
            false,
        ),
        (
            "RecorderSubordinate",
            INFORMATION_REGISTER_NONPERIODICAL,
            false,
            "8.3.27.2342",
            "2.20",
            MODES_83,
            false,
        ),
        (
            "Independent",
            INFORMATION_REGISTER_NONPERIODICAL,
            false,
            "8.5.4.2072",
            "2.20",
            MODES_83,
            false,
        ),
        (
            "Independent",
            INFORMATION_REGISTER_DAY,
            false,
            "8.5.4.2072",
            "2.22",
            MODES_85,
            true,
        ),
        (
            "Independent",
            INFORMATION_REGISTER_NONPERIODICAL_85,
            false,
            "8.5.4.2072",
            "2.22",
            MODES_85,
            true,
        ),
        (
            "Independent",
            NONPERIODICAL_WRONG_FILTER,
            false,
            "8.5.4.2072",
            "2.22",
            MODES_85,
            false,
        ),
        (
            "Independent",
            NONPERIODICAL_FOREIGN_FILTER,
            false,
            "8.5.4.2072",
            "2.22",
            MODES_85,
            false,
        ),
        (
            "Independent",
            NONPERIODICAL_DUPLICATE_FILTER,
            false,
            "8.5.4.2072",
            "2.22",
            MODES_85,
            false,
        ),
        (
            "RecorderSubordinate",
            INFORMATION_REGISTER_NONPERIODICAL_85,
            false,
            "8.5.4.2072",
            "2.22",
            MODES_85,
            false,
        ),
        (
            "Independent",
            INFORMATION_REGISTER_NONPERIODICAL,
            false,
            "8.5.4.2072",
            "2.22",
            MODES_85,
            false,
        ),
        (
            "RecorderSubordinate",
            INFORMATION_REGISTER_DAY,
            false,
            "8.5.4.2072",
            "2.22",
            MODES_85,
            false,
        ),
        (
            "Independent",
            INFORMATION_REGISTER_DAY,
            true,
            "8.5.4.2072",
            "2.22",
            MODES_85,
            false,
        ),
        (
            "Independent",
            INFORMATION_REGISTER_DAY,
            false,
            "8.5.4.2072",
            "2.22",
            MODES_83,
            false,
        ),
        (
            "Independent",
            INFORMATION_REGISTER_DAY,
            false,
            "8.5.4.2028",
            "2.22",
            MODES_85,
            false,
        ),
        (
            "Independent",
            DUPLICATE_DAY,
            false,
            "8.5.4.2072",
            "2.22",
            MODES_85,
            false,
        ),
        (
            "Independent",
            FOREIGN,
            false,
            "8.5.4.2072",
            "2.22",
            MODES_85,
            false,
        ),
    ]
};

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Switching between admissible register profiles must invalidate the captured review in the same session."
)]
fn accumulation_rights_are_scoped_to_native_balance_and_turnovers() {
    const BALANCE: &str = "<RegisterType>Balance</RegisterType>";
    const TURNOVERS: &str = "<RegisterType>Turnovers</RegisterType>";
    for (register_type, defaults, build, version, compatibility, supported) in
        accumulation_register_profiles(BALANCE, TURNOVERS)
    {
        let (_dir, root, src, body) = role_test_fixture("rights", Some(build));
        fs::create_dir_all(src.join("AccumulationRegisters")).unwrap();
        let xml = |inner: &str| {
            format!(
                r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" xmlns:xr="http://v8.1c.ru/8.3/xcf/readable" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" version="{version}">{inner}</MetaDataObject>"#
            )
        };
        // The positive Windows Turnovers case uses unmodified stock descriptors.
        let native = version == "2.22" && register_type == TURNOVERS && supported;
        let name = if native {
            "ПробаОстатков"
        } else {
            "Stock"
        };
        let recorder_name = if native { "Заявка" } else { "Recorder" };
        let config = xml(&format!(
            r#"<Configuration uuid="11111111-1111-4111-8111-111111111111"><Properties><Name>Test</Name>{compatibility}</Properties><ChildObjects><Role>Operator</Role><AccumulationRegister>{name}</AccumulationRegister><Document>{recorder_name}</Document><Document>Other</Document></ChildObjects></Configuration>"#,
        ));
        fs::write(src.join("Configuration.xml"), &config).unwrap();
        fs::write(src.join("Roles/Operator.xml"), xml(r#"<Role uuid="22222222-2222-4222-8222-222222222222"><Properties><Name>Operator</Name></Properties></Role>"#)).unwrap();
        let docs = src.join("Documents");
        fs::create_dir_all(&docs).unwrap();
        let recorder = if native {
            include_str!("../fixtures/role-rights-turnovers-2.22/Recorder.xml").to_owned()
        } else {
            xml(
                r#"<Document uuid="44444444-4444-4444-8444-444444444444"><Properties><Name>Recorder</Name><RegisterRecords><xr:Item xsi:type="xr:MDObjectRef">AccumulationRegister.Stock</xr:Item></RegisterRecords></Properties></Document>"#,
            )
        };
        let other_doc = xml(
            r#"<Document uuid="55555555-5555-4555-8555-555555555555"><Properties><Name>Other</Name></Properties></Document>"#,
        );
        fs::write(docs.join(format!("{recorder_name}.xml")), &recorder).unwrap();
        fs::write(docs.join("Other.xml"), &other_doc).unwrap();
        let descriptor_path = src.join(format!("AccumulationRegisters/{name}.xml"));
        let descriptor = if native {
            include_str!("../fixtures/role-rights-turnovers-2.22/Register.xml").to_owned()
        } else {
            xml(&format!(
                r#"<AccumulationRegister uuid="33333333-3333-4333-8333-333333333333"><Properties><Name>Stock</Name>{register_type}</Properties></AccumulationRegister>"#
            ))
        };
        fs::write(&descriptor_path, &descriptor).unwrap();
        let old = format!(
            r#"<Rights xmlns="http://v8.1c.ru/8.2/roles" version="{version}"><setForNewObjects>{defaults}</setForNewObjects><object><name>AccumulationRegister.{name}</name><right><name>Read</name><value>true</value></right><right><name>Update</name><value>false</value></right><right><name>View</name><value>true</value></right><right><name>Insert</name><value>false</value></right><right><name>ReadDataHistory</name><value>false</value></right></object><object><name>Catalog.Stock</name><right><name>Update</name><value>false</value></right></object><object><name>Configuration.Test</name><right><name>Output</name><value>true</value></right></object></Rights>"#
        );
        fs::write(&body, &old).unwrap();
        let (mut client, open) = role_proof_open(&root, &json!({"kind":"current"}));
        let project = &open["projects"][0];
        let mut args = json!({"sessionId":open["sessionId"],"projectId":project["projectId"],"generation":project["generation"],
            "objectId":format!("accumulation-register:{name}"),"roleId":"role:Operator"});
        let response = client.response("metadata/roleRights", &args);
        if version == "2.21" {
            assert_eq!(
                response["error"]["data"]["details"]["reason"],
                "unsupported_role_rights"
            );
            assert_eq!(fs::read_to_string(&body).unwrap(), old);
            client.finish();
            continue;
        }
        let pair = &response["result"];
        assert!(
            pair.is_object(),
            "{register_type:?} {defaults} {build} {version}: {response}"
        );
        assert_eq!(pair["objects"][0]["kind"], "AccumulationRegister");
        assert_eq!(pair["scope"], "object");
        assert_eq!(pair["writable"], supported);
        let captured = pair["paths"].as_array().unwrap();
        assert_eq!(captured.len(), 4);
        for expected in [
            src.join("Configuration.xml"),
            descriptor_path.clone(),
            src.join("Roles/Operator.xml"),
            body.clone(),
        ] {
            assert!(
                captured.iter().any(|path| path["value"]
                    .as_str()
                    .is_some_and(|path| std::path::Path::new(path)
                        .ends_with(expected.strip_prefix(&src).unwrap())))
            );
        }
        let rows = pair["rights"].as_array().unwrap();
        for name in ["Read", "Update", "View", "Insert", "ReadDataHistory"] {
            let item = rows.iter().find(|row| row["name"] == name).unwrap();
            assert_eq!(
                item["editable"],
                supported && matches!(name, "Read" | "View" | "Update")
            );
        }
        args["snapshot"] = pair["snapshot"].clone();
        for name in [
            "Insert",
            "Delete",
            "Write",
            "InteractiveInsert",
            "ReadDataHistory",
            "Output",
        ] {
            args["changes"] = json!([{"name":name,"enabled":true}]);
            assert!(client.response("metadata/roleRightsPreview", &args)["error"].is_object());
        }
        args["changes"] = json!([{"name":"Edit","enabled":true}]);
        let blocked = client.response("metadata/roleRightsPreview", &args);
        assert!(blocked["error"].is_object());
        assert_eq!(fs::read_to_string(&body).unwrap(), old);
        if supported {
            assert_eq!(
                blocked["error"]["data"]["details"]["missing"],
                json!(["Update"])
            );
            args["changes"] =
                json!([{"name":"Update","enabled":true},{"name":"Edit","enabled":true}]);
            let preview = client.request("metadata/roleRightsPreview", &args);
            args["outputSnapshot"] = preview["outputSnapshot"].clone();
            let changed_type = if register_type == BALANCE {
                TURNOVERS
            } else {
                BALANCE
            };
            fs::write(&descriptor_path, {
                let changed = descriptor.replace(register_type, changed_type);
                assert_ne!(changed, descriptor);
                changed
            })
            .unwrap();
            assert!(client.response("metadata/roleRightsApply", &args)["error"].is_object());
            assert_eq!(fs::read_to_string(&body).unwrap(), old);
            fs::write(&descriptor_path, &descriptor).unwrap();
            let applied = client.request("metadata/roleRightsApply", &args);
            assert_only_operator_rights_written(&applied);
            let updated = fs::read_to_string(&body).unwrap();
            assert!(updated.contains("<name>Edit</name><value>true</value>"));
            assert!(updated.contains("<name>Update</name><value>true</value>"));
            let unaffected = "<object><name>Catalog.Stock</name>";
            assert_eq!(
                updated.split_once(unaffected).unwrap().1,
                old.split_once(unaffected).unwrap().1
            );
        }
        assert_eq!(
            fs::read_to_string(docs.join(format!("{recorder_name}.xml"))).unwrap(),
            recorder
        );
        assert_eq!(
            fs::read_to_string(docs.join("Other.xml")).unwrap(),
            other_doc
        );
        assert_eq!(fs::read_to_string(&descriptor_path).unwrap(), descriptor);
        assert_eq!(
            fs::read_to_string(src.join("Configuration.xml")).unwrap(),
            config
        );
        client.finish();
    }
}

fn accumulation_register_profiles(
    balance: &'static str,
    turnovers: &'static str,
) -> impl IntoIterator<
    Item = (
        &'static str,
        bool,
        &'static str,
        &'static str,
        &'static str,
        bool,
    ),
> {
    const MODES_83: &str = "<CompatibilityMode>Version8_3_27</CompatibilityMode>";
    const MODES_85: &str = "<CompatibilityMode>Version8_5_4</CompatibilityMode><ConfigurationExtensionCompatibilityMode>Version8_5_4</ConfigurationExtensionCompatibilityMode><InterfaceCompatibilityMode>Taxi</InterfaceCompatibilityMode>";
    const DUPLICATE: &str = concat!(
        "<RegisterType>Balance</RegisterType>",
        "<RegisterType>Turnovers</RegisterType>"
    );
    const FOREIGN: &str = "<RegisterType xmlns='urn:unknown'>Balance</RegisterType>";
    [
        (balance, false, "8.3.27.2342", "2.20", MODES_83, true),
        (balance, true, "8.3.27.2342", "2.20", MODES_83, false),
        (turnovers, false, "8.3.27.2342", "2.20", MODES_83, true),
        (turnovers, true, "8.3.27.2342", "2.20", MODES_83, false),
        (DUPLICATE, false, "8.3.27.2342", "2.20", MODES_83, false),
        (
            "<RegisterType>Unsupported</RegisterType>",
            false,
            "8.3.27.2342",
            "2.20",
            MODES_83,
            false,
        ),
        ("", false, "8.3.27.2342", "2.20", MODES_83, false),
        (balance, false, "8.5.4.2072", "2.20", MODES_85, false),
        (balance, false, "8.5.4.2072", "2.22", MODES_85, true),
        (turnovers, false, "8.5.4.2072", "2.22", MODES_85, true),
        (turnovers, true, "8.5.4.2072", "2.22", MODES_85, false),
        (turnovers, false, "8.5.4.2072", "2.22", MODES_83, false),
        (turnovers, false, "8.5.4.2028", "2.22", MODES_85, false),
        (turnovers, false, "8.5.4.2072", "2.21", MODES_85, false),
        (
            "<RegisterType>Other</RegisterType>",
            false,
            "8.5.4.2072",
            "2.22",
            MODES_85,
            false,
        ),
        ("", false, "8.5.4.2072", "2.22", MODES_85, false),
        (balance, true, "8.5.4.2072", "2.22", MODES_85, false),
        (FOREIGN, false, "8.5.4.2072", "2.22", MODES_85, false),
        (DUPLICATE, false, "8.5.4.2072", "2.22", MODES_85, false),
        (balance, false, "8.5.4.2072", "2.22", MODES_83, false),
        (balance, false, "8.5.4.2028", "2.22", MODES_85, false),
    ]
}

#[test]
fn report_and_processor_roles_distinguish_use_from_object_and_configuration_rights() {
    for (kind, id_kind) in [("Report", "report"), ("DataProcessor", "data-processor")] {
        for (version, build, modes, defaults, supported) in report_usage_profiles() {
            let (_dir, root, src, body) = role_test_fixture("rights", Some(build));
            let (config, descriptor_path, descriptor, old) =
                report_usage_rights_fixture(&src, &body, (kind, version, modes, defaults));
            let (mut client, open) = role_proof_open(&root, &json!({"kind":"current"}));
            let project = &open["projects"][0];
            let mut args = json!({"sessionId":open["sessionId"],"projectId":project["projectId"],"generation":project["generation"],
                "objectId":format!("{id_kind}:Subject"),"roleId":"role:Operator"});
            let pair = client.request("metadata/roleRights", &args);
            assert_report_usage_rows(&pair, kind, supported);
            args["snapshot"] = pair["snapshot"].clone();
            for name in [
                "Read",
                "Update",
                "Run",
                "Open",
                "InteractiveDelete",
                "InteractiveOpenExtReports",
                "InteractiveOpenExtDataProcessors",
            ] {
                args["changes"] = json!([{"name":name,"enabled":true}]);
                assert!(client.response("metadata/roleRightsPreview", &args)["error"].is_object());
            }
            args["changes"] = json!([{"name":"View","enabled":true}]);
            let blocked = client.response("metadata/roleRightsPreview", &args);
            assert!(blocked["error"].is_object());
            assert_eq!(fs::read_to_string(&body).unwrap(), old);
            if supported && version == "2.22" {
                let absent = old.replace(
                    &format!(
                        "<object><name>{kind}.Subject</name>{}{}{}</object>",
                        explicit_role_right("Use", false),
                        explicit_role_right("View", false),
                        explicit_role_right("Read", false)
                    ),
                    "",
                );
                fs::write(&body, &absent).unwrap();
                let state = client.request("metadata/roleRights", &args);
                let choices = state["rights"].as_array().unwrap();
                assert_eq!(choices.len(), 2);
                assert!(
                    choices
                        .iter()
                        .all(|row| row["editable"] == true && row["declared"] == false)
                );
                args["snapshot"] = state["snapshot"].clone();
                args["changes"] = json!([{"name":"View","enabled":false}]);
                let no_write = client.request("metadata/roleRightsPreview", &args);
                assert_eq!(no_write["changes"], json!([]));
                assert_eq!(fs::read_to_string(&body).unwrap(), absent);
                fs::write(&body, &old).unwrap();
                args["snapshot"] = pair["snapshot"].clone();
            }
            if supported {
                assert_eq!(
                    blocked["error"]["data"]["details"]["missing"],
                    json!(["Use"])
                );
                args["changes"] =
                    json!([{"name":"Use","enabled":true},{"name":"View","enabled":true}]);
                let preview = client.request("metadata/roleRightsPreview", &args);
                args["outputSnapshot"] = preview["outputSnapshot"].clone();
                fs::write(
                    &descriptor_path,
                    descriptor.replace(">Subject<", ">Elsewhere<"),
                )
                .unwrap();
                assert!(client.response("metadata/roleRightsApply", &args)["error"].is_object());
                assert_eq!(fs::read_to_string(&body).unwrap(), old);
                fs::write(&descriptor_path, &descriptor).unwrap();
                let applied = client.request("metadata/roleRightsApply", &args);
                let edited = old
                    .replace(
                        &explicit_role_right("Use", false),
                        &explicit_role_right("Use", true),
                    )
                    .replace(
                        &explicit_role_right("View", false),
                        &explicit_role_right("View", true),
                    );
                assert_eq!(fs::read_to_string(&body).unwrap(), edited);
                args["generation"] = applied["generation"].clone();
                refresh_role_review(&mut client, &mut args);
                args["changes"] = json!([{"name":"Use","enabled":false}]);
                let blocked = client.response("metadata/roleRightsPreview", &args);
                assert_eq!(blocked["error"]["data"]["details"]["right"], "View");
                assert_eq!(fs::read_to_string(&body).unwrap(), edited);
            }
            assert_eq!(fs::read_to_string(&descriptor_path).unwrap(), descriptor);
            assert_eq!(
                fs::read_to_string(src.join("Configuration.xml")).unwrap(),
                config
            );
            client.finish();
        }
    }
}

fn assert_report_usage_rows(pair: &Value, kind: &str, supported: bool) {
    assert_eq!(pair["objects"][0]["kind"], kind);
    assert_eq!(pair["scope"], "object");
    assert_eq!(pair["writable"], supported);
    let rows = pair["rights"].as_array().unwrap();
    for name in ["Use", "View", "Read"] {
        let item = rows.iter().find(|row| row["name"] == name).unwrap();
        assert_eq!(item["editable"], supported && name != "Read");
    }
}

fn report_usage_profiles()
-> impl IntoIterator<Item = (&'static str, &'static str, &'static str, bool, bool)> {
    const MODES_83: &str = "<CompatibilityMode>Version8_3_27</CompatibilityMode>";
    const MODES_85: &str = "<CompatibilityMode>Version8_5_4</CompatibilityMode><ConfigurationExtensionCompatibilityMode>Version8_5_4</ConfigurationExtensionCompatibilityMode><InterfaceCompatibilityMode>Taxi</InterfaceCompatibilityMode>";
    [
        ("2.20", "8.3.27.2342", MODES_83, false, true),
        ("2.20", "8.3.27.2342", MODES_83, true, false),
        ("2.20", "8.5.4.2072", MODES_85, false, false),
        ("2.22", "8.3.27.2342", MODES_83, false, false),
        ("2.22", "8.5.4.2072", MODES_85, false, true),
        ("2.22", "8.5.4.2072", MODES_85, true, false),
        ("2.22", "8.5.4.2072", MODES_83, false, false),
        ("2.22", "8.5.4.2028", MODES_85, false, false),
    ]
}

fn explicit_role_right(name: &str, enabled: bool) -> String {
    format!("<right><name>{name}</name><value>{enabled}</value></right>")
}

fn report_usage_rights_fixture(
    src: &Path,
    body: &Path,
    (kind, version, modes, defaults): (&str, &str, &str, bool),
) -> (String, PathBuf, String, String) {
    fs::create_dir_all(src.join(format!("{kind}s"))).unwrap();
    let xml = |inner: &str| {
        format!(
            r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="{version}">{inner}</MetaDataObject>"#
        )
    };
    let config = xml(&format!(
        r#"<Configuration uuid="11111111-1111-4111-8111-111111111111"><Properties><Name>Test</Name>{modes}</Properties><ChildObjects><Role>Operator</Role><{kind}>Subject</{kind}></ChildObjects></Configuration>"#
    ));
    fs::write(src.join("Configuration.xml"), &config).unwrap();
    fs::write(src.join("Roles/Operator.xml"), xml(r#"<Role uuid="22222222-2222-4222-8222-222222222222"><Properties><Name>Operator</Name></Properties></Role>"#)).unwrap();
    let descriptor_path = src.join(format!("{kind}s/Subject.xml"));
    let descriptor = xml(&format!(
        r#"<{kind} uuid="33333333-3333-4333-8333-333333333333"><Properties><Name>Subject</Name></Properties></{kind}>"#
    ));
    fs::write(&descriptor_path, &descriptor).unwrap();
    let old = format!(
        r#"<Rights xmlns="http://v8.1c.ru/8.2/roles" version="{version}"><setForNewObjects>{defaults}</setForNewObjects><object><name>{kind}.Subject</name>{}{}{}</object><object><name>Configuration.Test</name>{}{}</object><object><name>Catalog.People</name>{}</object></Rights>"#,
        explicit_role_right("Use", false),
        explicit_role_right("View", false),
        explicit_role_right("Read", false),
        explicit_role_right("InteractiveOpenExtReports", true),
        explicit_role_right("InteractiveOpenExtDataProcessors", true),
        explicit_role_right("Read", true),
    );
    fs::write(body, &old).unwrap();
    (config, descriptor_path, descriptor, old)
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The shared session compares the captured membership, stale rejection and unchanged member XML."
)]
fn subsystem_visibility_does_not_grant_member_access_or_require_read() {
    const MODES_83: &str = "<CompatibilityMode>Version8_3_27</CompatibilityMode>";
    const MODES_85: &str = "<CompatibilityMode>Version8_5_4</CompatibilityMode><ConfigurationExtensionCompatibilityMode>Version8_5_4</ConfigurationExtensionCompatibilityMode><InterfaceCompatibilityMode>Taxi</InterfaceCompatibilityMode>";
    for (build, version, compatibility, default_on, writable) in [
        ("8.3.27.2342", "2.20", MODES_83, false, true),
        ("8.3.27.2342", "2.20", MODES_83, true, false),
        ("8.5.4.2072", "2.20", MODES_85, false, false),
        ("8.5.4.2072", "2.22", MODES_85, false, true),
        ("8.5.4.2072", "2.22", MODES_85, true, false),
        ("8.5.4.2072", "2.22", MODES_83, false, false),
        ("8.5.4.2028", "2.22", MODES_85, false, false),
    ] {
        let native = version == "2.22";
        let (subsystem_name, catalog_name, document_name) = if native {
            ("Заявки", "Клиенты", "Заявка")
        } else {
            ("Orders", "Clients", "Request")
        };
        let (_dir, root, src, body) = role_test_fixture("rights", Some(build));
        fs::create_dir_all(src.join("Subsystems")).unwrap();
        let xml = |inner: &str| {
            format!(
                r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" xmlns:xr="http://v8.1c.ru/8.3/xcf/readable" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" version="{version}">{inner}</MetaDataObject>"#
            )
        };
        let config = xml(&format!(
            r#"<Configuration uuid="11111111-1111-4111-8111-111111111111"><Properties><Name>Test</Name>{compatibility}</Properties><ChildObjects><Role>Operator</Role><Subsystem>{subsystem_name}</Subsystem><Catalog>{catalog_name}</Catalog><Document>{document_name}</Document></ChildObjects></Configuration>"#,
        ));
        fs::write(src.join("Configuration.xml"), &config).unwrap();
        fs::write(src.join("Roles/Operator.xml"), xml(r#"<Role uuid="22222222-2222-4222-8222-222222222222"><Properties><Name>Operator</Name></Properties></Role>"#)).unwrap();
        let mut members = Vec::new();
        for (kind, name, id) in [
            (
                "Catalog",
                catalog_name,
                "55555555-5555-4555-8555-555555555555",
            ),
            (
                "Document",
                document_name,
                "66666666-6666-4666-8666-666666666666",
            ),
        ] {
            let folder = src.join(format!("{kind}s"));
            fs::create_dir_all(&folder).unwrap();
            let path = folder.join(format!("{name}.xml"));
            let bytes = xml(&format!(
                r#"<{kind} uuid="{id}"><Properties><Name>{name}</Name></Properties></{kind}>"#,
            ));
            fs::write(&path, &bytes).unwrap();
            members.push((path, bytes));
        }
        let descriptor_path = src.join(format!("Subsystems/{subsystem_name}.xml"));
        let descriptor = if native {
            include_str!("../fixtures/role-rights-subsystem-2.22/Subsystem.xml").to_owned()
        } else {
            xml(
                r#"<Subsystem uuid="33333333-3333-4333-8333-333333333333"><Properties><Name>Orders</Name><Content><xr:Item xsi:type="xr:MDObjectRef">Catalog.Clients</xr:Item><xr:Item xsi:type="xr:MDObjectRef">Document.Request</xr:Item></Content></Properties><ChildObjects><Subsystem>Nested</Subsystem></ChildObjects></Subsystem>"#,
            )
        };
        fs::write(&descriptor_path, &descriptor).unwrap();
        if !native {
            fs::create_dir_all(src.join("Subsystems/Orders/Subsystems")).unwrap();
            fs::write(src.join("Subsystems/Orders/Subsystems/Nested.xml"), xml(r#"<Subsystem uuid="44444444-4444-4444-8444-444444444444"><Properties><Name>Nested</Name></Properties></Subsystem>"#)).unwrap();
        }
        let old = format!(
            r#"<Rights xmlns="http://v8.1c.ru/8.2/roles" version="{version}"><setForNewObjects>{default_on}</setForNewObjects><object><name>Subsystem.{subsystem_name}</name><right><name>Read</name><value>false</value></right></object><object><name>Catalog.{catalog_name}</name><right><name>Read</name><value>false</value></right></object><object><name>Configuration.Test</name><right><name>Output</name><value>true</value></right></object></Rights>"#
        );
        fs::write(&body, &old).unwrap();
        let (mut client, open) = role_proof_open(&root, &json!({"kind":"current"}));
        let project = &open["projects"][0];
        let mut args = json!({"sessionId":open["sessionId"],"projectId":project["projectId"],"generation":project["generation"],
            "objectId":format!("subsystem:{subsystem_name}"),"roleId":"role:Operator"});
        let mut directory_args = args.clone();
        directory_args["objectId"] = json!(null);
        let directory = client.request("metadata/roleRights", &directory_args);
        let targets = directory["objects"].as_array().unwrap();
        assert!(
            targets
                .iter()
                .any(|row| row["id"] == format!("catalog:{catalog_name}"))
        );
        assert!(
            targets
                .iter()
                .any(|row| row["id"] == format!("document:{document_name}"))
        );
        assert!(!targets.iter().any(|row| row["name"] == "Nested"));
        let pair = client.request("metadata/roleRights", &args);
        assert_eq!(pair["objects"][0]["kind"], "Subsystem");
        assert_eq!(pair["scope"], "object");
        assert_eq!(pair["writable"], writable);
        let captured = pair["paths"].as_array().unwrap();
        assert_eq!(captured.len(), 4);
        for expected in [
            src.join("Configuration.xml"),
            descriptor_path.clone(),
            src.join("Roles/Operator.xml"),
            body.clone(),
        ] {
            assert!(captured.iter().any(|entry| {
                std::path::Path::new(entry["value"].as_str().unwrap())
                    .ends_with(expected.strip_prefix(&src).unwrap())
            }));
        }
        assert!(
            pair["rights"]
                .as_array()
                .unwrap()
                .iter()
                .any(|row| row["name"] == "Read" && row["editable"] == false)
        );
        args["snapshot"] = pair["snapshot"].clone();
        for name in ["Read", "Use", "Edit", "Output"] {
            args["changes"] = json!([{"name":name,"enabled":true}]);
            assert!(client.response("metadata/roleRightsPreview", &args)["error"].is_object());
        }
        args["changes"] = json!([{"name":"View","enabled":true}]);
        for id in [
            "subsystem:Other".to_owned(),
            format!("subsystem:{subsystem_name}/subsystem:Nested"),
        ] {
            let mut invalid = args.clone();
            invalid["objectId"] = json!(id);
            assert!(client.response("metadata/roleRightsPreview", &invalid)["error"].is_object());
        }
        assert_eq!(fs::read_to_string(&body).unwrap(), old);
        if writable {
            let preview = client.request("metadata/roleRightsPreview", &args);
            assert_eq!(
                preview["changes"],
                json!([{"name":"View","before":null,"after":true}])
            );
            args["outputSnapshot"] = preview["outputSnapshot"].clone();
            let membership =
                format!(r#"<xr:Item xsi:type="xr:MDObjectRef">Document.{document_name}</xr:Item>"#);
            let changed_membership = descriptor.replace(&membership, "");
            assert_ne!(changed_membership, descriptor);
            fs::write(&descriptor_path, changed_membership).unwrap();
            assert!(client.response("metadata/roleRightsApply", &args)["error"].is_object());
            assert_eq!(fs::read_to_string(&body).unwrap(), old);
            fs::write(&descriptor_path, &descriptor).unwrap();
            let applied = client.request("metadata/roleRightsApply", &args);
            assert_only_operator_rights_written(&applied);
            assert_eq!(
                fs::read_to_string(&body).unwrap(),
                old.replacen(
                    "</object>",
                    "<right><name>View</name><value>true</value></right></object>",
                    1
                )
            );
        } else {
            assert!(client.response("metadata/roleRightsPreview", &args)["error"].is_object());
            assert_eq!(fs::read_to_string(&body).unwrap(), old);
        }
        assert_eq!(fs::read_to_string(&descriptor_path).unwrap(), descriptor);
        assert_eq!(
            fs::read_to_string(src.join("Configuration.xml")).unwrap(),
            config
        );
        for (path, original) in members {
            assert_eq!(fs::read_to_string(path).unwrap(), original);
        }
        client.finish();
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The register and chart are intentionally mutated and restored around the same checked review."
)]
fn accounting_and_calculation_rights_require_their_exact_descriptor_and_plan() {
    const ACCOUNT: &str = "<Correspondence>false</Correspondence><ChartOfAccounts>ChartOfAccounts.Plan</ChartOfAccounts>";
    const CALC: &str = "<Periodicity>Month</Periodicity><ActionPeriod>false</ActionPeriod><BasePeriod>false</BasePeriod><Schedule/><ScheduleValue/><ScheduleDate/><ChartOfCalculationTypes>ChartOfCalculationTypes.Plan</ChartOfCalculationTypes>";
    for (kind, id_kind, chart, chart_folder, expected) in [
        (
            "AccountingRegister",
            "accounting-register",
            "ChartOfAccounts",
            "ChartsOfAccounts",
            ACCOUNT,
        ),
        (
            "CalculationRegister",
            "calculation-register",
            "ChartOfCalculationTypes",
            "ChartsOfCalculationTypes",
            CALC,
        ),
    ] {
        for (properties, registered, plan_name, plan_owner, defaults, build, supported) in [
            (
                expected.to_owned(),
                true,
                "Plan",
                "",
                false,
                "8.3.27.2342",
                true,
            ),
            (
                expected.to_owned(),
                false,
                "Plan",
                "",
                false,
                "8.3.27.2342",
                false,
            ),
            (
                expected.to_owned(),
                true,
                "Other",
                "",
                false,
                "8.3.27.2342",
                false,
            ),
            (
                expected.to_owned(),
                true,
                "Plan",
                "<ObjectBelonging>Adopted</ObjectBelonging>",
                false,
                "8.3.27.2342",
                false,
            ),
            (
                expected.to_owned(),
                true,
                "Plan",
                "",
                true,
                "8.3.27.2342",
                false,
            ),
            (
                expected.to_owned(),
                true,
                "Plan",
                "",
                false,
                "8.5.4.2072",
                false,
            ),
            (
                expected.replace(".Plan", ".Unknown"),
                true,
                "Plan",
                "",
                false,
                "8.3.27.2342",
                false,
            ),
            (
                expected.replace(&format!(">{chart}.Plan"), ">ForeignChart.Plan"),
                true,
                "Plan",
                "",
                false,
                "8.3.27.2342",
                false,
            ),
            (
                format!("{expected}<{chart}>{chart}.Plan</{chart}>"),
                true,
                "Plan",
                "",
                false,
                "8.3.27.2342",
                false,
            ),
            (
                expected
                    .replace("<Correspondence>false", "<Correspondence>true")
                    .replace("<ActionPeriod>false", "<ActionPeriod>true"),
                true,
                "Plan",
                "",
                false,
                "8.3.27.2342",
                false,
            ),
            (
                expected
                    .replace("<Correspondence>false", "<Correspondence>malformed")
                    .replace(
                        "<Schedule/>",
                        "<Schedule>InformationRegister.Plan</Schedule>",
                    ),
                true,
                "Plan",
                "",
                false,
                "8.3.27.2342",
                false,
            ),
        ] {
            let (_dir, root, src, body) = role_test_fixture("rights", Some(build));
            fs::create_dir_all(src.join(format!("{kind}s"))).unwrap();
            fs::create_dir_all(src.join(chart_folder)).unwrap();
            let xml = |inner: &str| {
                format!(
                    r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="2.20">{inner}</MetaDataObject>"#
                )
            };
            let chart_registration = if registered {
                format!("<{chart}>Plan</{chart}>")
            } else {
                String::new()
            };
            let config = xml(&format!(
                r#"<Configuration uuid="11111111-1111-4111-8111-111111111111"><Properties><Name>Test</Name><CompatibilityMode>Version8_3_27</CompatibilityMode></Properties><ChildObjects><Role>Operator</Role><{kind}>Stock</{kind}>{chart_registration}</ChildObjects></Configuration>"#,
            ));
            fs::write(src.join("Configuration.xml"), &config).unwrap();
            fs::write(src.join("Roles/Operator.xml"), xml(r#"<Role uuid="22222222-2222-4222-8222-222222222222"><Properties><Name>Operator</Name></Properties></Role>"#)).unwrap();
            let chart_path = src.join(chart_folder).join("Plan.xml");
            let chart_descriptor = xml(&format!(
                r#"<{chart} uuid="44444444-4444-4444-8444-444444444444"><Properties><Name>{plan_name}</Name>{plan_owner}</Properties></{chart}>"#
            ));
            fs::write(&chart_path, &chart_descriptor).unwrap();
            let descriptor_path = src.join(format!("{kind}s/Stock.xml"));
            let descriptor = xml(&format!(
                r#"<{kind} uuid="33333333-3333-4333-8333-333333333333"><Properties><Name>Stock</Name>{properties}</Properties></{kind}>"#
            ));
            fs::write(&descriptor_path, &descriptor).unwrap();
            let old = format!(
                r#"<Rights xmlns="http://v8.1c.ru/8.2/roles" version="2.20"><setForNewObjects>{defaults}</setForNewObjects><object><name>{kind}.Stock</name><right><name>Read</name><value>true</value></right><right><name>Update</name><value>false</value></right><right><name>View</name><value>true</value></right><right><name>Insert</name><value>false</value></right><right><name>ReadDataHistory</name><value>false</value></right></object><object><name>Catalog.Stock</name><right><name>Update</name><value>false</value></right></object><object><name>Configuration.Test</name><right><name>Output</name><value>true</value></right></object></Rights>"#
            );
            fs::write(&body, &old).unwrap();
            let (mut client, open) = role_proof_open(&root, &json!({"kind":"current"}));
            let project = &open["projects"][0];
            let mut args = json!({"sessionId":open["sessionId"],"projectId":project["projectId"],"generation":project["generation"],
            "objectId":format!("{id_kind}:Stock"),"roleId":"role:Operator"});
            let pair = client.request("metadata/roleRights", &args);
            assert_eq!(pair["objects"][0]["kind"], kind);
            assert_eq!(pair["scope"], "object");
            assert_eq!(pair["writable"], supported);
            let rows = pair["rights"].as_array().unwrap();
            for name in ["Read", "Update", "View", "Insert", "ReadDataHistory"] {
                let item = rows.iter().find(|row| row["name"] == name).unwrap();
                assert_eq!(
                    item["editable"],
                    supported && matches!(name, "Read" | "View" | "Update")
                );
            }
            args["snapshot"] = pair["snapshot"].clone();
            for name in [
                "Insert",
                "Delete",
                "Write",
                "InteractiveInsert",
                "ReadDataHistory",
                "Output",
            ] {
                args["changes"] = json!([{"name":name,"enabled":true}]);
                assert!(client.response("metadata/roleRightsPreview", &args)["error"].is_object());
            }
            args["changes"] = json!([{"name":"Edit","enabled":true}]);
            let blocked = client.response("metadata/roleRightsPreview", &args);
            assert!(blocked["error"].is_object());
            assert_eq!(fs::read_to_string(&body).unwrap(), old);
            if supported {
                assert_eq!(
                    blocked["error"]["data"]["details"]["missing"],
                    json!(["Update"])
                );
                args["changes"] =
                    json!([{"name":"Update","enabled":true},{"name":"Edit","enabled":true}]);
                let preview = client.request("metadata/roleRightsPreview", &args);
                args["outputSnapshot"] = preview["outputSnapshot"].clone();
                fs::write(
                    &chart_path,
                    format!("{chart_descriptor}<!-- stale plan -->"),
                )
                .unwrap();
                assert!(client.response("metadata/roleRightsApply", &args)["error"].is_object());
                assert_eq!(fs::read_to_string(&body).unwrap(), old);
                fs::write(&chart_path, &chart_descriptor).unwrap();
                client.request("metadata/roleRightsApply", &args);
                let updated = fs::read_to_string(&body).unwrap();
                assert!(updated.contains("<name>Edit</name><value>true</value>"));
                assert!(updated.contains("<name>Update</name><value>true</value>"));
                let unaffected = "<object><name>Catalog.Stock</name>";
                assert_eq!(
                    updated.split_once(unaffected).unwrap().1,
                    old.split_once(unaffected).unwrap().1
                );
            }
            assert_eq!(fs::read_to_string(&descriptor_path).unwrap(), descriptor);
            assert_eq!(
                fs::read_to_string(src.join("Configuration.xml")).unwrap(),
                config
            );
            client.finish();
        }
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The scenario compares dependency changes, restricted and stale states in one role and chart revision."
)]
fn chart_rights_use_their_own_native_dependencies_and_protect_linked_registers() {
    const MODES_83: &str = "<CompatibilityMode>Version8_3_27</CompatibilityMode>";
    const MODES_85: &str = "<CompatibilityMode>Version8_5_4</CompatibilityMode><ConfigurationExtensionCompatibilityMode>Version8_5_4</ConfigurationExtensionCompatibilityMode><InterfaceCompatibilityMode>Taxi</InterfaceCompatibilityMode>";
    const STOCK_ACCOUNTS: &str = include_str!("../fixtures/role-rights-accounting-2.22/Chart.xml");
    const STOCK_CALCULATION: &str =
        include_str!("../fixtures/role-rights-calculation-2.22/Chart.xml");
    let rules = [
        ("Read", &[][..]),
        ("Update", &["Read"][..]),
        ("View", &["Read"][..]),
        ("Insert", &["Read"][..]),
        ("Delete", &["Read"][..]),
        ("Edit", &["Read", "Update", "View"][..]),
        (
            "InteractiveInsert",
            &["Read", "Insert", "Update", "View", "Edit"][..],
        ),
        (
            "InteractiveDelete",
            &["Read", "Update", "Delete", "View", "Edit"][..],
        ),
        (
            "InteractiveSetDeletionMark",
            &["Read", "Update", "View", "Edit"][..],
        ),
        (
            "InteractiveClearDeletionMark",
            &["Read", "Update", "View", "Edit"][..],
        ),
        (
            "InteractiveDeleteMarked",
            &["Read", "Update", "Delete", "View", "Edit"][..],
        ),
    ];
    for (kind, id_kind, folder, extra, changed) in [
        (
            "ChartOfAccounts",
            "chart-of-accounts",
            "ChartsOfAccounts",
            "<MaxExtDimensionCount>0</MaxExtDimensionCount><ExtDimensionTypes/>",
            "<MaxExtDimensionCount>1</MaxExtDimensionCount><ExtDimensionTypes>ChartOfCharacteristicTypes.Types</ExtDimensionTypes>",
        ),
        (
            "ChartOfCalculationTypes",
            "chart-of-calculation-types",
            "ChartsOfCalculationTypes",
            "<DependenceOnCalculationTypes>DontUse</DependenceOnCalculationTypes><ActionPeriodUse>false</ActionPeriodUse><BaseCalculationTypes/>",
            "<DependenceOnCalculationTypes>DontUse</DependenceOnCalculationTypes><ActionPeriodUse>true</ActionPeriodUse><BaseCalculationTypes/>",
        ),
    ] {
        for (profile, version, build, modes, defaults, supported) in [
            (extra, "2.20", "8.3.27.2342", MODES_83, false, true),
            (changed, "2.20", "8.3.27.2342", MODES_83, false, false),
            (extra, "2.20", "8.3.27.2342", MODES_83, true, false),
            (extra, "2.20", "8.5.4.2072", MODES_85, false, false),
            (extra, "2.22", "8.3.27.2342", MODES_83, false, false),
            (extra, "2.22", "8.5.4.2072", MODES_85, false, true),
            (changed, "2.22", "8.5.4.2072", MODES_85, false, false),
            (extra, "2.22", "8.5.4.2072", MODES_85, true, false),
            (extra, "2.22", "8.5.4.2072", MODES_83, false, false),
            (extra, "2.22", "8.5.4.2028", MODES_85, false, false),
        ] {
            let native = version == "2.22" && profile == extra;
            let (stock_name, stock_chart) = if kind == "ChartOfAccounts" {
                ("ПробаСчетов", STOCK_ACCOUNTS)
            } else {
                ("ПробаВидовРасчета", STOCK_CALCULATION)
            };
            let name = if native { stock_name } else { "Plan" };
            let (_dir, root, src, body) = role_test_fixture("rights", Some(build));
            fs::create_dir_all(src.join(folder)).unwrap();
            let xml = |inner: &str| {
                format!(
                    r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="{version}">{inner}</MetaDataObject>"#
                )
            };
            let config = xml(&format!(
                r#"<Configuration uuid="11111111-1111-4111-8111-111111111111"><Properties><Name>Test</Name>{modes}</Properties><ChildObjects><Role>Operator</Role><{kind}>{name}</{kind}></ChildObjects></Configuration>"#
            ));
            fs::write(src.join("Configuration.xml"), &config).unwrap();
            fs::write(src.join("Roles/Operator.xml"), xml(r#"<Role uuid="22222222-2222-4222-8222-222222222222"><Properties><Name>Operator</Name></Properties></Role>"#)).unwrap();
            let chart_path = src.join(folder).join(format!("{name}.xml"));
            let chart = if native {
                stock_chart.to_owned()
            } else {
                xml(&format!(
                    r#"<{kind} uuid="33333333-3333-4333-8333-333333333333"><Properties><Name>{name}</Name><UseStandardCommands>true</UseStandardCommands>{profile}</Properties></{kind}>"#
                ))
            };
            fs::write(&chart_path, &chart).unwrap();
            let right = |name: &str, enabled| {
                format!("<right><name>{name}</name><value>{enabled}</value></right>")
            };
            let own = rules
                .iter()
                .map(|(name, _)| right(name, false))
                .collect::<String>();
            let sibling_kind = if kind == "ChartOfAccounts" {
                "AccountingRegister"
            } else {
                "CalculationRegister"
            };
            let old = format!(
                r#"<Rights xmlns="http://v8.1c.ru/8.2/roles" version="{version}"><setForNewObjects>{defaults}</setForNewObjects><object><name>{kind}.{name}</name>{own}{}</object><object><name>{sibling_kind}.Linked</name>{}</object><object><name>Configuration.Test</name>{}</object></Rights>"#,
                right("Write", false),
                right("Read", false),
                right("Output", true)
            );
            fs::write(&body, &old).unwrap();
            let (mut client, open) = role_proof_open(&root, &json!({"kind":"current"}));
            let project = &open["projects"][0];
            let mut args = json!({"sessionId":open["sessionId"],"projectId":project["projectId"],"generation":project["generation"],
                "objectId":format!("{id_kind}:{name}"),"roleId":"role:Operator"});
            let initial = client.request("metadata/roleRights", &args);
            assert_eq!(initial["scope"], "object");
            assert_eq!(initial["objects"][0]["kind"], kind);
            assert_eq!(initial["writable"], supported);
            for name in ["Write", "Use", "Output"] {
                args["snapshot"] = initial["snapshot"].clone();
                args["changes"] = json!([{"name":name,"enabled":true}]);
                assert!(client.response("metadata/roleRightsPreview", &args)["error"].is_object());
            }
            for (name, deps) in rules {
                let state = client.request("metadata/roleRights", &args);
                let row = state["rights"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|r| r["name"] == name)
                    .unwrap();
                assert_eq!(row["editable"], supported);
                args["snapshot"] = state["snapshot"].clone();
                args["changes"] = json!([{"name":name,"enabled":true}]);
                if !supported || !deps.is_empty() {
                    let blocked = client.response("metadata/roleRightsPreview", &args);
                    assert!(blocked["error"].is_object());
                    assert_eq!(fs::read_to_string(&body).unwrap(), old);
                    if !supported {
                        continue;
                    }
                    assert_eq!(blocked["error"]["data"]["details"]["missing"], json!(deps));
                }
                let complete = deps.iter().copied().chain([name]).collect::<Vec<_>>();
                args["changes"] = json!(
                    complete
                        .iter()
                        .map(|name| json!({"name":name,"enabled":true}))
                        .collect::<Vec<_>>()
                );
                capture_role_preview(&mut client, &mut args);
                assert_eq!(fs::read_to_string(&body).unwrap(), old);
                fs::write(&chart_path, format!("{chart}<!-- stale chart -->")).unwrap();
                assert!(client.response("metadata/roleRightsApply", &args)["error"].is_object());
                assert_eq!(fs::read_to_string(&body).unwrap(), old);
                fs::write(&chart_path, &chart).unwrap();
                let result = client.request("metadata/roleRightsApply", &args);
                assert_only_operator_rights_written(&result);
                let edited = complete.iter().fold(old.clone(), |text, name| {
                    text.replacen(&right(name, false), &right(name, true), 1)
                });
                assert_eq!(fs::read_to_string(&body).unwrap(), edited);
                args["generation"] = result["generation"].clone();
                refresh_role_review(&mut client, &mut args);
                args["changes"] = json!(
                    complete
                        .iter()
                        .map(|name| json!({"name":name,"enabled":false}))
                        .collect::<Vec<_>>()
                );
                capture_role_preview(&mut client, &mut args);
                args["generation"] =
                    client.request("metadata/roleRightsApply", &args)["generation"].clone();
                assert_eq!(fs::read_to_string(&body).unwrap(), old);
            }
            if supported {
                let rls = old.replacen(
                    &right("Update", false),
                    "<right><name>Update</name><value>true</value><restriction><condition>Secret</condition></restriction></right>",
                    1,
                );
                let rls = ["Read", "Insert", "View", "Edit"]
                    .iter()
                    .fold(rls, |text, name| {
                        text.replacen(&right(name, false), &right(name, true), 1)
                    });
                fs::write(&body, &rls).unwrap();
                refresh_role_review(&mut client, &mut args);
                args["changes"] = json!([{"name":"InteractiveInsert","enabled":true}]);
                let blocked = client.response("metadata/roleRightsPreview", &args);
                assert_eq!(
                    blocked["error"]["data"]["details"]["missing"],
                    json!(["Update"])
                );
                assert_eq!(fs::read_to_string(&body).unwrap(), rls);
                fs::write(&body, &old).unwrap();
                let mut invalid_charts = vec![
                    chart.replace("<UseStandardCommands>true", "<UseStandardCommands>false"),
                    chart.replace("<UseStandardCommands>true</UseStandardCommands>", "<UseStandardCommands xmlns='urn:other'>true</UseStandardCommands>"),
                    chart.replace("<UseStandardCommands>true</UseStandardCommands>", "<UseStandardCommands>true</UseStandardCommands><UseStandardCommands>false</UseStandardCommands>"),
                ];
                if kind == "ChartOfCalculationTypes" {
                    invalid_charts.extend([
                        chart.replace(
                            "<DependenceOnCalculationTypes>DontUse",
                            "<DependenceOnCalculationTypes>DependsOn",
                        ),
                        chart.replace("<BaseCalculationTypes/>", ""),
                    ]);
                }
                for wrong in invalid_charts {
                    assert_ne!(wrong, chart);
                    fs::write(&chart_path, wrong).unwrap();
                    let read = client.request("metadata/roleRights", &args);
                    assert_eq!(read["writable"], false);
                    assert_eq!(fs::read_to_string(&body).unwrap(), old);
                }
                fs::write(&chart_path, &chart).unwrap();
            }
            assert_eq!(fs::read_to_string(&chart_path).unwrap(), chart);
            assert_eq!(
                fs::read_to_string(src.join("Configuration.xml")).unwrap(),
                config
            );
            client.finish();
        }
    }
}

#[test]
fn journal_rights_validate_exact_membership_and_never_grant_document_rights() {
    const MEMBER: &str = r#"<xr:Item xsi:type="xr:MDObjectRef">Document.Member</xr:Item>"#;
    const SECOND: &str = r#"<xr:Item xsi:type="xr:MDObjectRef">Document.Second</xr:Item>"#;
    const BOTH: &str = concat!(
        r#"<xr:Item xsi:type="xr:MDObjectRef">Document.Member</xr:Item>"#,
        r#"<xr:Item xsi:type="xr:MDObjectRef">Document.Second</xr:Item>"#,
    );
    const THREE: &str = concat!(
        r#"<xr:Item xsi:type="xr:MDObjectRef">Document.Member</xr:Item>"#,
        r#"<xr:Item xsi:type="xr:MDObjectRef">Document.Second</xr:Item>"#,
        r#"<xr:Item xsi:type="xr:MDObjectRef">Document.Third</xr:Item>"#,
    );
    for (content, registered, defaults, build, supported) in journal_profiles(MEMBER, BOTH, THREE) {
        let (_dir, root, src, body) = role_test_fixture("rights", Some(build));
        let (config, journal_path, journal, member_path, member, old) =
            journal_rights_fixture(&src, &body, (content, registered, defaults));
        let (mut client, open) = role_proof_open(&root, &json!({"kind":"current"}));
        let project = &open["projects"][0];
        let mut args = json!({"sessionId":open["sessionId"],"projectId":project["projectId"],"generation":project["generation"],
            "objectId":"document-journal:Log","roleId":"role:Operator"});
        let read = client.request("metadata/roleRights", &args);
        assert_eq!(read["writable"], supported);
        assert_eq!(read["scope"], "object");
        assert_eq!(read["objects"][0]["kind"], "DocumentJournal");
        assert_eq!(read["paths"].as_array().unwrap().len(), 4);
        args["snapshot"] = read["snapshot"].clone();
        for name in ["Use", "Update", "Edit", "Insert", "Output"] {
            args["changes"] = json!([{"name":name,"enabled":true}]);
            assert!(client.response("metadata/roleRightsPreview", &args)["error"].is_object());
        }
        args["changes"] = json!([{"name":"View","enabled":true}]);
        let blocked = client.response("metadata/roleRightsPreview", &args);
        assert!(blocked["error"].is_object());
        assert_eq!(fs::read_to_string(&body).unwrap(), old);
        if supported {
            assert_eq!(
                blocked["error"]["data"]["details"]["missing"],
                json!(["Read"])
            );
            args["changes"] =
                json!([{"name":"Read","enabled":true},{"name":"View","enabled":true}]);
            let preview = client.request("metadata/roleRightsPreview", &args);
            args["outputSnapshot"] = preview["outputSnapshot"].clone();
            let switched = if content == THREE {
                THREE.replacen(BOTH, &format!("{SECOND}{MEMBER}"), 1)
            } else if content == BOTH {
                format!("{SECOND}{MEMBER}")
            } else {
                SECOND.to_owned()
            };
            fs::write(&journal_path, journal.replace(content, &switched)).unwrap();
            assert!(client.response("metadata/roleRightsApply", &args)["error"].is_object());
            assert_eq!(fs::read_to_string(&body).unwrap(), old);
            fs::write(&journal_path, &journal).unwrap();
            client.request("metadata/roleRightsApply", &args);
            let edited = old
                .replacen(
                    "</object>",
                    "<right><name>View</name><value>true</value></right></object>",
                    1,
                )
                .replacen(
                    "<name>Read</name><value>false</value>",
                    "<name>Read</name><value>true</value>",
                    1,
                );
            assert_eq!(fs::read_to_string(&body).unwrap(), edited);
        }
        assert_eq!(fs::read_to_string(&journal_path).unwrap(), journal);
        assert_eq!(fs::read_to_string(&member_path).unwrap(), member);
        assert_eq!(
            fs::read_to_string(src.join("Configuration.xml")).unwrap(),
            config
        );
        client.finish();
    }
}

fn journal_profiles(
    member: &'static str,
    both: &'static str,
    three: &'static str,
) -> impl IntoIterator<Item = (&'static str, bool, bool, &'static str, bool)> {
    [
        (member, true, false, "8.3.27.2342", true),
        ("", true, false, "8.3.27.2342", false),
        (both, true, false, "8.3.27.2342", true),
        (
            concat!(
                r#"<xr:Item xsi:type="xr:MDObjectRef">Document.Member</xr:Item>"#,
                r#"<xr:Item xsi:type="xr:MDObjectRef">Document.Member</xr:Item>"#,
            ),
            true,
            false,
            "8.3.27.2342",
            false,
        ),
        (three, true, false, "8.3.27.2342", true),
        (
            r#"<xr:Item xsi:type="xr:MDObjectRef">Document.Member.Document.Nested</xr:Item>"#,
            true,
            false,
            "8.3.27.2342",
            false,
        ),
        (
            r#"<xr:Item xsi:type="xx:MDObjectRef">Document.Member</xr:Item>"#,
            true,
            false,
            "8.3.27.2342",
            false,
        ),
        (
            r#"<xx:Item xsi:type="xr:MDObjectRef">Document.Member</xx:Item>"#,
            true,
            false,
            "8.3.27.2342",
            false,
        ),
        (member, false, false, "8.3.27.2342", false),
        (member, true, true, "8.3.27.2342", false),
        (member, true, false, "8.5.4.2072", false),
    ]
}

fn journal_rights_fixture(
    src: &Path,
    body: &Path,
    (content, registered, defaults): (&str, bool, bool),
) -> (String, PathBuf, String, PathBuf, String, String) {
    for folder in [src.join("DocumentJournals"), src.join("Documents")] {
        fs::create_dir_all(folder).unwrap();
    }
    let xml = |inner: &str| {
        format!(
            r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" xmlns:xr="http://v8.1c.ru/8.3/xcf/readable" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" xmlns:xx="urn:foreign" version="2.20">{inner}</MetaDataObject>"#
        )
    };
    let member_registration = if registered {
        "<Document>Member</Document><Document>Second</Document><Document>Third</Document>"
    } else {
        ""
    };
    let config = xml(&format!(
        r#"<Configuration uuid="11111111-1111-4111-8111-111111111111"><Properties><Name>Test</Name><CompatibilityMode>Version8_3_27</CompatibilityMode></Properties><ChildObjects><Role>Operator</Role><DocumentJournal>Log</DocumentJournal>{member_registration}</ChildObjects></Configuration>"#
    ));
    fs::write(src.join("Configuration.xml"), &config).unwrap();
    fs::write(src.join("Roles/Operator.xml"), xml(r#"<Role uuid="22222222-2222-4222-8222-222222222222"><Properties><Name>Operator</Name></Properties></Role>"#)).unwrap();
    let journal_path = src.join("DocumentJournals/Log.xml");
    let journal = xml(&format!(
        r#"<DocumentJournal uuid="33333333-3333-4333-8333-333333333333"><Properties><Name>Log</Name><UseStandardCommands>true</UseStandardCommands><RegisteredDocuments>{content}</RegisteredDocuments></Properties></DocumentJournal>"#
    ));
    fs::write(&journal_path, &journal).unwrap();
    let member_path = src.join("Documents/Member.xml");
    let member = xml(
        r#"<Document uuid="55555555-5555-4555-8555-555555555555"><Properties><Name>Member</Name></Properties></Document>"#,
    );
    fs::write(&member_path, &member).unwrap();
    fs::write(src.join("Documents/Second.xml"), xml(r#"<Document uuid="66666666-6666-4666-8666-666666666666"><Properties><Name>Second</Name></Properties></Document>"#)).unwrap();
    let old = format!(
        r#"<Rights xmlns="http://v8.1c.ru/8.2/roles" version="2.20"><setForNewObjects>{defaults}</setForNewObjects><object><name>DocumentJournal.Log</name><right><name>Read</name><value>false</value></right><right><name>Use</name><value>false</value></right></object><object><name>Document.Member</name><right><name>Read</name><value>false</value></right></object><object><name>Configuration.Test</name><right><name>Output</name><value>true</value></right></object></Rights>"#
    );
    fs::write(body, &old).unwrap();
    (config, journal_path, journal, member_path, member, old)
}

#[test]
fn exchange_plan_rights_require_exact_captured_content_without_implicit_grants() {
    for (profile, content, defaults, build, supported) in exchange_plan_profiles() {
        let (_dir, root, src, body) = role_test_fixture("rights", Some(build));
        let (config, plan_path, plan, content_path, plan_content, member_path, member, old) =
            exchange_plan_rights_fixture(&src, &body, (profile, content, defaults));
        let (mut client, open) = role_proof_open(&root, &json!({"kind":"current"}));
        let project = &open["projects"][0];
        let mut args = json!({"sessionId":open["sessionId"],"projectId":project["projectId"],"generation":project["generation"],
            "objectId":"exchange-plan:Distribution","roleId":"role:Operator"});
        let read = client.request("metadata/roleRights", &args);
        assert_eq!(read["writable"], supported);
        let prior_interactive = read["rights"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["name"] == "InteractiveDelete")
            .unwrap();
        assert_eq!(prior_interactive["declared"], true);
        assert_eq!(prior_interactive["editable"], false);
        assert_eq!(read["scope"], "object");
        assert_eq!(read["objects"][0]["kind"], "ExchangePlan");
        args["snapshot"] = read["snapshot"].clone();
        for name in ["Use", "ExternalConnection"] {
            args["changes"] = json!([{"name":name,"enabled":true}]);
            assert!(client.response("metadata/roleRightsPreview", &args)["error"].is_object());
        }
        for (name, needs) in [
            ("View", json!(["Read"])),
            ("Insert", json!(["Read"])),
            ("Update", json!(["Read"])),
            ("Delete", json!(["Read"])),
            ("Edit", json!(["Read", "Update", "View"])),
        ] {
            args["changes"] = json!([{"name":name,"enabled":true}]);
            let blocked = client.response("metadata/roleRightsPreview", &args);
            assert!(blocked["error"].is_object());
            if supported {
                assert_eq!(blocked["error"]["data"]["details"]["missing"], needs);
            }
        }
        assert_eq!(fs::read_to_string(&body).unwrap(), old);
        if supported {
            assert_eq!(read["paths"].as_array().unwrap().len(), 5);
            args["changes"] = json!([{"name":"View","enabled":false}]);
            let noop = client.request("metadata/roleRightsPreview", &args);
            assert_eq!(noop["changes"], json!([]));
            assert_eq!(noop["changed"], false);
            args["changes"] =
                json!([{"name":"Read","enabled":true},{"name":"View","enabled":true}]);
            let preview = client.request("metadata/roleRightsPreview", &args);
            args["outputSnapshot"] = preview["outputSnapshot"].clone();
            fs::write(
                &content_path,
                plan_content.replace("Document.Member", "Document.Second"),
            )
            .unwrap();
            assert!(client.response("metadata/roleRightsApply", &args)["error"].is_object());
            assert_eq!(fs::read_to_string(&body).unwrap(), old);
            fs::write(&content_path, &plan_content).unwrap();
            client.request("metadata/roleRightsApply", &args);
            let edited = old
                .replacen(
                    "</object>",
                    "<right><name>View</name><value>true</value></right></object>",
                    1,
                )
                .replacen(
                    "<name>Read</name><value>false</value>",
                    "<name>Read</name><value>true</value>",
                    1,
                );
            assert_eq!(fs::read_to_string(&body).unwrap(), edited);
        }
        assert_eq!(fs::read_to_string(&plan_path).unwrap(), plan);
        assert_eq!(fs::read_to_string(&content_path).unwrap(), plan_content);
        assert_eq!(fs::read_to_string(&member_path).unwrap(), member);
        assert_eq!(
            fs::read_to_string(src.join("Configuration.xml")).unwrap(),
            config
        );
        client.finish();
    }
}

const ROLE_PROOF_BODY: &str = r#"<Rights xmlns="http://v8.1c.ru/8.2/roles" version="2.20"><setForNewObjects>false</setForNewObjects><object><name>Catalog.People</name><right><name>Read</name><value>true</value></right></object></Rights>"#;

fn role_proof_fixture(root: &Path, name: Option<&str>) {
    let extra = name.map_or_else(String::new, |name| format!("name='{name}'\n"));
    fs::create_dir_all(root.join("src/Catalogs")).unwrap();
    fs::create_dir_all(root.join("src/Roles/Operator/Ext")).unwrap();
    fs::write(
        root.join("eska.toml"),
        format!(
            "[project]\ntype='configuration'\n{extra}[build]\nplatform_version='8.3.27.2342'\n"
        ),
    )
    .unwrap();
    fs::write(root.join("src/Configuration.xml"), r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="2.20"><Configuration uuid="11111111-1111-4111-8111-111111111111"><Properties><Name>Test</Name><CompatibilityMode>Version8_3_27</CompatibilityMode></Properties><ChildObjects><Role>Operator</Role><Catalog>People</Catalog></ChildObjects></Configuration></MetaDataObject>"#).unwrap();
    fs::write(root.join("src/Roles/Operator.xml"), r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="2.20"><Role uuid="22222222-2222-4222-8222-222222222222"><Properties><Name>Operator</Name></Properties></Role></MetaDataObject>"#).unwrap();
    fs::write(root.join("src/Catalogs/People.xml"), r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="2.20"><Catalog uuid="33333333-3333-4333-8333-333333333333"><Properties><Name>People</Name></Properties></Catalog></MetaDataObject>"#).unwrap();
    fs::write(
        root.join("src/Roles/Operator/Ext/Rights.xml"),
        ROLE_PROOF_BODY,
    )
    .unwrap();
}

fn role_proof_open(start: &Path, selection: &Value) -> (Client, Value) {
    let mut client = Client::new(start, "ru");
    client.request("initialize", &json!({"apiVersion":{"major":1,"minor":116},"client":{"name":"roles","version":"1"},"allowPropertyEdits":true}));
    let open = client.request("workspace/open", &json!({"start":{"value":start,"encoding":"utf-8"},"selection":selection,"diskCache":false}));
    (client, open)
}

fn role_proof_args(open: &Value, ordinal: usize) -> Value {
    json!({"sessionId":open["sessionId"],"projectId":open["projects"][ordinal]["projectId"],"generation":open["projects"][ordinal]["generation"],
        "objectId":"catalog:People","roleId":"role:Operator","changes":[{"name":"Read","enabled":true}]})
}

fn role_proof_cli(root: &Path, subcommand: &str, path: Option<&Path>) -> Value {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_eska-project"));
    cmd.current_dir(root)
        .args(["metadata", subcommand, "--project-dir"])
        .arg(root);
    if let Some(path) = path {
        cmd.arg(path);
    } else {
        cmd.args(["--role", "role:Operator", "--object", "catalog:People"]);
    }
    let output = cmd.output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    serde_json::from_slice::<Value>(&output.stdout).unwrap()["result"].clone()
}

fn exchange_plan_profiles()
-> impl IntoIterator<Item = (&'static str, &'static str, bool, &'static str, bool)> {
    const MEMBER: &str =
        "<Item><Metadata>Document.Member</Metadata><AutoRecord>Deny</AutoRecord></Item>";
    [
        ("false", MEMBER, false, "8.3.27.2342", true),
        ("true", MEMBER, false, "8.3.27.2342", false),
        ("false", MEMBER, true, "8.3.27.2342", false),
        ("false", MEMBER, false, "8.5.4.2072", false),
        ("false", "", false, "8.3.27.2342", false),
        (
            "false",
            "<Item><Metadata>Document.Unknown</Metadata><AutoRecord>Deny</AutoRecord></Item>",
            false,
            "8.3.27.2342",
            false,
        ),
        (
            "false",
            "<Item><Metadata>Document.Member</Metadata><AutoRecord>Allow</AutoRecord></Item>",
            false,
            "8.3.27.2342",
            false,
        ),
        (
            "false",
            "<Item><Metadata>Document.Member</Metadata><AutoRecord xmlns='urn:foreign'>Deny</AutoRecord></Item>",
            false,
            "8.3.27.2342",
            false,
        ),
        (
            "false",
            "<Item><Metadata>Document.Member</Metadata><AutoRecord>Deny</AutoRecord><AutoRecord>Deny</AutoRecord></Item>",
            false,
            "8.3.27.2342",
            false,
        ),
        (
            "false",
            concat!(
                "<Item><Metadata>Document.Member</Metadata><AutoRecord>Deny</AutoRecord></Item>",
                "<Item><Metadata>Document.Second</Metadata><AutoRecord>Deny</AutoRecord></Item>"
            ),
            false,
            "8.3.27.2342",
            false,
        ),
    ]
}

fn exchange_plan_rights_fixture(
    src: &Path,
    body: &Path,
    (profile, content, defaults): (&str, &str, bool),
) -> (
    String,
    PathBuf,
    String,
    PathBuf,
    String,
    PathBuf,
    String,
    String,
) {
    for folder in [
        src.join("ExchangePlans/Distribution/Ext"),
        src.join("Documents"),
    ] {
        fs::create_dir_all(folder).unwrap();
    }
    let xml = |inner: &str| {
        format!(
            r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="2.20">{inner}</MetaDataObject>"#
        )
    };
    let config = xml(
        r#"<Configuration uuid="11111111-1111-4111-8111-111111111111"><Properties><Name>Test</Name><CompatibilityMode>Version8_3_27</CompatibilityMode></Properties><ChildObjects><Role>Operator</Role><ExchangePlan>Distribution</ExchangePlan><Document>Member</Document><Document>Second</Document></ChildObjects></Configuration>"#,
    );
    fs::write(src.join("Configuration.xml"), &config).unwrap();
    fs::write(src.join("Roles/Operator.xml"), xml(r#"<Role uuid="22222222-2222-4222-8222-222222222222"><Properties><Name>Operator</Name></Properties></Role>"#)).unwrap();
    let plan_path = src.join("ExchangePlans/Distribution.xml");
    let plan = xml(&format!(
        r#"<ExchangePlan uuid="33333333-3333-4333-8333-333333333333"><Properties><Name>Distribution</Name><DistributedInfoBase>{profile}</DistributedInfoBase><IncludeConfigurationExtensions>false</IncludeConfigurationExtensions><UseStandardCommands>false</UseStandardCommands></Properties></ExchangePlan>"#
    ));
    fs::write(&plan_path, &plan).unwrap();
    let content_path = src.join("ExchangePlans/Distribution/Ext/Content.xml");
    let plan_content = format!(
        r#"<ExchangePlanContent xmlns="http://v8.1c.ru/8.3/xcf/extrnprops" version="2.20">{content}</ExchangePlanContent>"#
    );
    fs::write(&content_path, &plan_content).unwrap();
    let member_path = src.join("Documents/Member.xml");
    let member = xml(
        r#"<Document uuid="55555555-5555-4555-8555-555555555555"><Properties><Name>Member</Name></Properties></Document>"#,
    );
    fs::write(&member_path, &member).unwrap();
    fs::write(src.join("Documents/Second.xml"), xml(r#"<Document uuid="66666666-6666-4666-8666-666666666666"><Properties><Name>Second</Name></Properties></Document>"#)).unwrap();
    let old = format!(
        r#"<Rights xmlns="http://v8.1c.ru/8.2/roles" version="2.20"><setForNewObjects>{defaults}</setForNewObjects><object><name>ExchangePlan.Distribution</name><right><name>Read</name><value>false</value></right><right><name>Use</name><value>false</value></right><right><name>InteractiveDelete</name><value>true</value></right></object><object><name>Document.Member</name><right><name>Read</name><value>false</value></right></object><object><name>Configuration.Test</name><right><name>ExternalConnection</name><value>true</value></right></object></Rights>"#
    );
    fs::write(body, &old).unwrap();
    (
        config,
        plan_path,
        plan,
        content_path,
        plan_content,
        member_path,
        member,
        old,
    )
}

#[test]
fn role_rights_proof_interoperates_with_cli_and_rejects_copied_moved_or_legacy_context() {
    let dir = support::TestDir::new();
    let first = dir.0.join("original");
    let copy = dir.0.join("copy");
    role_proof_fixture(&first, None);
    role_proof_fixture(&copy, None);
    let role_file = "src/Roles/Operator/Ext/Rights.xml";
    let (mut client, open) = role_proof_open(&first, &json!({"kind":"current"}));
    let mut args = role_proof_args(&open, 0);
    let cli = role_proof_cli(&first, "role-rights", None);
    let rpc = client.request("metadata/roleRights", &args);
    assert_eq!(cli["snapshot"], rpc["snapshot"]);
    assert!(
        !cli["snapshot"]
            .to_string()
            .contains(&*first.to_string_lossy())
    );
    #[cfg(unix)]
    {
        let alias = dir.0.join("alias");
        std::os::unix::fs::symlink(&first, &alias).unwrap();
        assert_eq!(
            role_proof_cli(&alias, "role-rights", None)["snapshot"],
            cli["snapshot"]
        );
    }
    #[cfg(windows)]
    {
        // canonicalize normalizes ordinary dot-segment aliases without requiring symlink privileges.
        let alias = first.join(".").join("src").join("..");
        assert_eq!(
            role_proof_cli(&alias, "role-rights", None)["snapshot"],
            cli["snapshot"]
        );
    }
    args["snapshot"] = cli["snapshot"].clone();
    let plan_path = dir.0.join("preview.json");
    let mut cli_args = json!({"schemaVersion":1,"objectId":args["objectId"],"roleId":args["roleId"],"changes":args["changes"],"snapshot":args["snapshot"]});
    fs::write(&plan_path, cli_args.to_string()).unwrap();
    let cli_plan = role_proof_cli(&first, "role-rights-preview", Some(&plan_path));
    let rpc_plan = client.request("metadata/roleRightsPreview", &args);
    assert_eq!(cli_plan["outputSnapshot"], rpc_plan["outputSnapshot"]);
    assert_eq!(rpc_plan["changed"], false);
    args["outputSnapshot"] = cli_plan["outputSnapshot"].clone();
    let no_write = client.request("metadata/roleRightsApply", &args);
    assert_eq!(no_write["paths"], json!([]));
    cli_args["outputSnapshot"] = rpc_plan["outputSnapshot"].clone();
    fs::write(&plan_path, cli_args.to_string()).unwrap();
    assert_eq!(
        role_proof_cli(&first, "role-rights-apply", Some(&plan_path))["paths"],
        json!([])
    );
    // Golden for this exact fixture from the old checkout-independent proof (native path separators).
    let (legacy_token, legacy_review) = if cfg!(windows) {
        (
            "cc1507c0cefc01964aa728d13ca1ae3329ee9fd1c5d7b693b85be454f9fdc246",
            "039175394a94fc8a92b2c62e21ad85d46613d63d001ecbbf74121f8dd2994aaa",
        )
    } else {
        (
            "dc082a61b9b7be2d57620ebaa9c8cef19e2067b745616325c197bf422d821b51",
            "1e2773e2a08624ae0fc946868eb62b50dd78f18f9aacbb9cb12160c24ae80aa1",
        )
    };
    for revision in [legacy_token, args["snapshot"].as_str().unwrap()] {
        let mut old = args.clone();
        old["snapshot"] = json!(revision);
        old["outputSnapshot"] = json!(legacy_review);
        let failed = client.response("metadata/roleRightsApply", &old);
        assert_eq!(
            failed["error"]["data"]["details"]["reason"],
            "role_rights_review_required"
        );
    }
    assert_eq!(
        fs::read_to_string(first.join(role_file)).unwrap(),
        ROLE_PROOF_BODY
    );
    client.finish();

    let moved = dir.0.join("moved");
    fs::rename(&first, &moved).unwrap();
    for target in [copy, moved] {
        let (mut client, open) = role_proof_open(&target, &json!({"kind":"current"}));
        let mut current = role_proof_args(&open, 0);
        let state = client.request("metadata/roleRights", &current);
        assert_ne!(state["snapshot"], cli["snapshot"]);
        current["snapshot"] = args["snapshot"].clone();
        current["outputSnapshot"] = args["outputSnapshot"].clone();
        let rejected = client.response("metadata/roleRightsApply", &current);
        assert_eq!(rejected["error"]["data"]["kind"], "property_conflict");
        assert_eq!(
            rejected["error"]["data"]["details"]["reason"],
            "role_rights_review_required"
        );
        assert!(!rejected.to_string().contains(&*target.to_string_lossy()));
        assert_eq!(
            fs::read_to_string(target.join(role_file)).unwrap(),
            ROLE_PROOF_BODY
        );
        client.finish();
    }
}

#[test]
fn role_rights_proof_tracks_workspace_member_identity_without_session_tokens() {
    let dir = support::TestDir::new();
    let left = dir.0.join("left");
    let right = dir.0.join("right");
    role_proof_fixture(&left, Some("left"));
    role_proof_fixture(&right, Some("right"));
    let workspace_manifest = dir.0.join("eska.toml");
    fs::write(&workspace_manifest,"[workspace]\n[workspace.members.left]\nconfiguration='left'\n[workspace.members.right]\nconfiguration='right'\n").unwrap();
    let (mut client, open) = role_proof_open(&dir.0, &json!({"kind":"all"}));
    assert_eq!(open["projects"].as_array().unwrap().len(), 2);
    let left_proof = role_proof_cli(&left, "role-rights", None)["snapshot"].clone();
    let right_proof = role_proof_cli(&right, "role-rights", None)["snapshot"].clone();
    assert_ne!(left_proof, right_proof);
    let mut snapshots = Vec::new();
    for ordinal in 0..2 {
        let args = role_proof_args(&open, ordinal);
        snapshots.push(client.request("metadata/roleRights", &args)["snapshot"].clone());
    }
    assert!(snapshots.contains(&left_proof) && snapshots.contains(&right_proof));
    let left_index = usize::from(snapshots[0] != left_proof);
    let mut origin = role_proof_args(&open, left_index);
    origin["snapshot"] = left_proof.clone();
    let preview = client.request("metadata/roleRightsPreview", &origin);
    let mut sibling = role_proof_args(&open, 1 - left_index);
    sibling["snapshot"] = left_proof.clone();
    sibling["outputSnapshot"] = preview["outputSnapshot"].clone();
    let stale = client.response("metadata/roleRightsApply", &sibling);
    assert_eq!(
        stale["error"]["data"]["details"]["reason"],
        "role_rights_review_required"
    );
    assert_eq!(
        fs::read_to_string(right.join("src/Roles/Operator/Ext/Rights.xml")).unwrap(),
        ROLE_PROOF_BODY
    );

    client.finish();

    // Only the name of the logical member changes; both canonical paths and XML bytes stay fixed.
    let config_file = left.join("eska.toml");
    let edited = fs::read_to_string(&config_file)
        .unwrap()
        .replace("name='left'", "name='renamed'");
    fs::write(&config_file, edited).unwrap();
    fs::write(&workspace_manifest,"[workspace]\n[workspace.members.renamed]\nconfiguration='left'\n[workspace.members.right]\nconfiguration='right'\n").unwrap();
    assert_ne!(
        role_proof_cli(&left, "role-rights", None)["snapshot"],
        left_proof
    );
    assert_eq!(
        role_proof_cli(&right, "role-rights", None)["snapshot"],
        right_proof
    );
}

fn stock_role_project() -> (support::TestDir, std::path::PathBuf) {
    let stand = support::TestDir::new();
    let root = stand.0.join("rights");
    create::create(&root, &ProjectConfig::new(ProjectType::Configuration)).unwrap();
    (stand, root)
}

fn stock_xml_writer(src: &Path) -> impl Fn(&str, &str) -> std::path::PathBuf + '_ {
    move |path, text| {
        let path = src.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        path
    }
}

fn open_stock_role_session(root: &Path, object_id: &str) -> (Client, Value) {
    let mut client = Client::new(root, "ru");
    client.request("initialize", &json!({"apiVersion":{"major":1,"minor":116},"client":{"name":"roles","version":"1"},"allowPropertyEdits":true}));
    let open = client.request("workspace/open", &json!({"start":{"value":root,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
    let project = &open["projects"][0];
    let args = json!({"sessionId":open["sessionId"],"projectId":project["projectId"],"generation":project["generation"],
        "objectId":object_id,"roleId":"role:Operator"});
    (client, args)
}

// Invalid profiles must refuse a fresh preview and leave the role XML byte-exact.
fn assert_stock_profile_read_only(
    client: &mut Client,
    args: &Value,
    rights: &Path,
    original_rights: &str,
    permission: &str,
    (path, old, changed): (&Path, &str, &str),
) {
    assert_ne!(old, changed);
    fs::write(path, changed).unwrap();
    let state = client.request("metadata/roleRights", args);
    assert_eq!(state["writable"], false);
    let mut attempt = args.clone();
    attempt["snapshot"] = state["snapshot"].clone();
    attempt["changes"] = json!([{"name":permission,"enabled":true}]);
    assert!(client.response("metadata/roleRightsPreview", &attempt)["error"].is_object());
    assert_eq!(
        fs::read_to_string(rights).unwrap(),
        if path == rights {
            changed
        } else {
            original_rights
        }
    );
    fs::write(path, old).unwrap();
}

fn assert_stock_role_write_only(receipt: &Value) {
    let written = receipt["paths"].as_array().unwrap();
    assert_eq!(written.len(), 1);
    assert!(
        Path::new(written[0]["value"].as_str().unwrap()).ends_with("Roles/Operator/Ext/Rights.xml")
    );
}

fn assert_stock_profile_paths<P: AsRef<Path>, const N: usize>(
    pair: &Value,
    src: &Path,
    expected: [P; N],
) {
    let paths = pair["paths"].as_array().unwrap();
    assert_eq!(paths.len(), N);
    for expected in expected {
        let expected = expected.as_ref().strip_prefix(src).unwrap();
        assert!(
            paths
                .iter()
                .any(|entry| { Path::new(entry["value"].as_str().unwrap()).ends_with(expected) })
        );
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one native pair ties invalid chart and recorder descriptors to the exact stale-plan and rights-only write proofs"
)]
fn linked_registers_854_validate_the_stock_charts_without_widening_their_rights() {
    for (
        register_tag,
        register_id,
        register_name,
        register_xml,
        chart_tag,
        chart_id,
        chart_name,
        chart_folder,
        chart_xml,
        recorder_xml,
    ) in [
        (
            "AccountingRegister",
            "accounting-register",
            "ПробаБухгалтерии",
            include_str!("../fixtures/role-rights-accounting-2.22/Register.xml"),
            "ChartOfAccounts",
            "chart-of-accounts",
            "ПробаСчетов",
            "ChartsOfAccounts",
            include_str!("../fixtures/role-rights-accounting-2.22/Chart.xml"),
            include_str!("../fixtures/role-rights-accounting-2.22/Recorder.xml"),
        ),
        (
            "CalculationRegister",
            "calculation-register",
            "ПробаРасчета",
            include_str!("../fixtures/role-rights-calculation-2.22/Register.xml"),
            "ChartOfCalculationTypes",
            "chart-of-calculation-types",
            "ПробаВидовРасчета",
            "ChartsOfCalculationTypes",
            include_str!("../fixtures/role-rights-calculation-2.22/Chart.xml"),
            include_str!("../fixtures/role-rights-calculation-2.22/Recorder.xml"),
        ),
    ] {
        let config_xml = &format!(
            r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="2.22"><Configuration uuid="11111111-1111-4111-8111-111111111111"><Properties><Name>Test</Name><CompatibilityMode>Version8_5_4</CompatibilityMode><ConfigurationExtensionCompatibilityMode>Version8_5_4</ConfigurationExtensionCompatibilityMode><InterfaceCompatibilityMode>Taxi</InterfaceCompatibilityMode></Properties><ChildObjects><Role>Operator</Role><{register_tag}>{register_name}</{register_tag}><{chart_tag}>{chart_name}</{chart_tag}><Document>Заявка</Document></ChildObjects></Configuration></MetaDataObject>"#
        )[..];
        let initial = &format!(
            r#"<Rights xmlns="http://v8.1c.ru/8.2/roles" version="2.22"><setForNewObjects>false</setForNewObjects><object><name>{register_tag}.{register_name}</name><right><name>Read</name><value>true</value></right><right><name>View</name><value>true</value></right><right><name>Update</name><value>false</value></right></object><object><name>Configuration.Test</name><right><name>Output</name><value>true</value></right></object></Rights>"#
        )[..];
        let (_stand, root) = stock_role_project();
        let src = root.join("src");
        let write = stock_xml_writer(&src);
        fs::write(
            root.join("eska.toml"),
            "[project]\ntype='configuration'\n[build]\nplatform_version='8.5.4.2072'\n",
        )
        .unwrap();
        let config = write("Configuration.xml", config_xml);
        let descriptor = write(
            &format!("{register_tag}s/{register_name}.xml"),
            register_xml,
        );
        let chart = write(&format!("{chart_folder}/{chart_name}.xml"), chart_xml);
        let doc = write("Documents/Заявка.xml", recorder_xml);
        let body = write("Roles/Operator/Ext/Rights.xml", initial);
        write(
            "Roles/Operator.xml",
            r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="2.22"><Role uuid="22222222-2222-4222-8222-222222222222"><Properties><Name>Operator</Name></Properties></Role></MetaDataObject>"#,
        );
        let (mut client, mut args) =
            open_stock_role_session(&root, &format!("{register_id}:{register_name}"));
        let mut other = args.clone();
        other["objectId"] = json!(format!("{chart_id}:{chart_name}"));
        assert_eq!(
            client.request("metadata/roleRights", &other)["writable"],
            true
        );
        let mut invalid_profiles = vec![
            (
                &descriptor,
                register_xml,
                register_xml.replace(
                    &format!("<{chart_tag}>"),
                    &format!("<{chart_tag} xmlns='urn:unknown'>"),
                ),
            ),
            (
                &config,
                config_xml,
                config_xml.replace(&format!("<{chart_tag}>{chart_name}</{chart_tag}>"), ""),
            ),
            (
                &config,
                config_xml,
                config_xml.replace(
                    "<ConfigurationExtensionCompatibilityMode>Version8_5_4",
                    "<ConfigurationExtensionCompatibilityMode>Version8_3_27",
                ),
            ),
            (
                &chart,
                chart_xml,
                chart_xml.replace(&format!("<Name>{chart_name}"), "<Name>ДругойПлан"),
            ),
            (
                &body,
                initial,
                initial.replace("<setForNewObjects>false", "<setForNewObjects>true"),
            ),
        ];
        let changed_fields = if register_tag == "CalculationRegister" {
            vec![
                ("<Periodicity>Month", "<Periodicity>Quarter"),
                ("<ActionPeriod>false", "<ActionPeriod>true"),
                ("<BasePeriod>false", "<BasePeriod>true"),
                (
                    "<Schedule/>",
                    "<Schedule>InformationRegister.Calendar</Schedule>",
                ),
                ("<ScheduleValue/>", ""),
                (
                    "<ScheduleDate/>",
                    "<ScheduleDate>InformationRegister.Calendar.Date</ScheduleDate>",
                ),
            ]
        } else {
            vec![("<Correspondence>false", "<Correspondence>true")]
        };
        invalid_profiles.extend(
            changed_fields
                .into_iter()
                .map(|(old, new)| (&descriptor, register_xml, register_xml.replace(old, new))),
        );
        for (path, old, changed) in invalid_profiles {
            assert_stock_profile_read_only(
                &mut client,
                &args,
                &body,
                initial,
                "Update",
                (path, old, &changed),
            );
        }
        let pair = client.request("metadata/roleRights", &args);
        assert_eq!(pair["writable"], true);
        assert_stock_profile_paths(
            &pair,
            &src,
            [
                config.as_path(),
                descriptor.as_path(),
                chart.as_path(),
                body.as_path(),
                src.join("Roles/Operator.xml").as_path(),
            ],
        );
        args["snapshot"] = pair["snapshot"].clone();
        args["changes"] = json!([{"name":"Edit","enabled":true}]);
        let blocked = client.response("metadata/roleRightsPreview", &args);
        assert_eq!(
            blocked["error"]["data"]["details"]["missing"],
            json!(["Update"])
        );
        args["changes"] = json!([{"name":"Update","enabled":true},{"name":"Edit","enabled":true}]);
        let plan = client.request("metadata/roleRightsPreview", &args);
        args["outputSnapshot"] = plan["outputSnapshot"].clone();
        fs::write(&chart, format!("{chart_xml}\n")).unwrap();
        assert!(client.response("metadata/roleRightsApply", &args)["error"].is_object());
        assert_eq!(fs::read_to_string(&body).unwrap(), initial);
        fs::write(&chart, chart_xml).unwrap();
        let applied = client.request("metadata/roleRightsApply", &args);
        assert_stock_role_write_only(&applied);
        let rights = fs::read_to_string(&body).unwrap();
        assert!(rights.contains("<name>Edit</name><value>true</value>"));
        assert_eq!(
            rights
                .split_once("<name>Configuration.Test</name>")
                .unwrap()
                .1,
            initial
                .split_once("<name>Configuration.Test</name>")
                .unwrap()
                .1
        );
        for (path, expected) in [
            (config, config_xml),
            (descriptor, register_xml),
            (chart, chart_xml),
            (doc, recorder_xml),
        ] {
            assert_eq!(fs::read_to_string(path).unwrap(), expected);
        }
        client.finish();
    }
}

#[test]
fn journal_854_validates_the_stock_membership_and_changes_rights_only() {
    const JOURNAL: &str = include_str!("../fixtures/role-rights-journal-2.22/ЖурналЗаявок.xml");
    const FIRST: &str = "Document.Заявка";
    const SECOND: &str = "Document.ПробаОбычногоПроведения";
    const CONFIG: &str = r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="2.22"><Configuration uuid="11111111-1111-4111-8111-111111111111"><Properties><Name>Test</Name><CompatibilityMode>Version8_5_4</CompatibilityMode><ConfigurationExtensionCompatibilityMode>Version8_5_4</ConfigurationExtensionCompatibilityMode><InterfaceCompatibilityMode>Taxi</InterfaceCompatibilityMode></Properties><ChildObjects><Role>Operator</Role><DocumentJournal>ЖурналЗаявок</DocumentJournal><Document>Заявка</Document><Document>ПробаОбычногоПроведения</Document></ChildObjects></Configuration></MetaDataObject>"#;
    const INITIAL: &str = r#"<Rights xmlns="http://v8.1c.ru/8.2/roles" version="2.22"><setForNewObjects>false</setForNewObjects><object><name>DocumentJournal.ЖурналЗаявок</name><right><name>Read</name><value>false</value></right></object><object><name>Document.Заявка</name><right><name>Read</name><value>false</value></right></object><object><name>Configuration.Test</name><right><name>Output</name><value>true</value></right></object></Rights>"#;
    let (_stand, root) = stock_role_project();
    let src = root.join("src");
    let write = stock_xml_writer(&src);
    fs::write(
        root.join("eska.toml"),
        "[project]\ntype='configuration'\n[build]\nplatform_version='8.5.4.2072'\n",
    )
    .unwrap();
    let config = write("Configuration.xml", CONFIG);
    let descriptor = write("DocumentJournals/ЖурналЗаявок.xml", JOURNAL);
    let body = write("Roles/Operator/Ext/Rights.xml", INITIAL);
    let role_desc = write(
        "Roles/Operator.xml",
        r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="2.22"><Role uuid="22222222-2222-4222-8222-222222222222"><Properties><Name>Operator</Name></Properties></Role></MetaDataObject>"#,
    );

    // Registry declarations suffice. Member descriptor files are deliberately absent.
    let (mut client, mut args) = open_stock_role_session(&root, "document-journal:ЖурналЗаявок");

    assert_stock_journal_profile_rejections(
        &mut client,
        &args,
        (&config, CONFIG),
        (&descriptor, JOURNAL),
        (&body, INITIAL),
        (FIRST, SECOND),
    );
    let pair = client.request("metadata/roleRights", &args);
    assert_eq!(pair["writable"], true);
    assert_eq!(
        pair["rights"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["name"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["Read", "View"]
    );
    assert_stock_profile_paths(&pair, &src, [&config, &descriptor, &role_desc, &body]);
    args["snapshot"] = pair["snapshot"].clone();
    for right in ["Use", "Update", "Edit", "Insert"] {
        args["changes"] = json!([{"name":right,"enabled":true}]);
        assert!(client.response("metadata/roleRightsPreview", &args)["error"].is_object());
    }
    args["changes"] = json!([{"name":"View","enabled":true}]);
    let blocked = client.response("metadata/roleRightsPreview", &args);
    assert_eq!(
        blocked["error"]["data"]["details"]["missing"],
        json!(["Read"])
    );
    assert_eq!(fs::read_to_string(&body).unwrap(), INITIAL);
    args["changes"] = json!([{"name":"Read","enabled":true},{"name":"View","enabled":true}]);
    let plan = client.request("metadata/roleRightsPreview", &args);
    args["outputSnapshot"] = plan["outputSnapshot"].clone();
    let remove = format!(r#"<xr:Item xsi:type="xr:MDObjectRef">{SECOND}</xr:Item>"#);
    for changed in [
        JOURNAL.replace(&remove, ""),
        JOURNAL
            .replace(FIRST, "Document.Swap")
            .replace(SECOND, FIRST)
            .replace("Document.Swap", SECOND),
    ] {
        assert_ne!(changed, JOURNAL);
        fs::write(&descriptor, changed).unwrap();
        assert!(client.response("metadata/roleRightsApply", &args)["error"].is_object());
        assert_eq!(fs::read_to_string(&body).unwrap(), INITIAL);
    }
    fs::write(&descriptor, JOURNAL).unwrap();
    let applied = client.request("metadata/roleRightsApply", &args);
    assert_stock_role_write_only(&applied);
    let rights = fs::read_to_string(&body).unwrap();
    assert!(rights.contains("<name>View</name><value>true</value>"));
    assert_eq!(
        rights.split_once("<name>Document.Заявка</name>").unwrap().1,
        INITIAL
            .split_once("<name>Document.Заявка</name>")
            .unwrap()
            .1
    );
    assert!(!rights.contains("<name>Document.ПробаОбычногоПроведения</name>"));
    assert!(!src.join("Documents").exists());
    assert_eq!(fs::read_to_string(config).unwrap(), CONFIG);
    assert_eq!(fs::read_to_string(descriptor).unwrap(), JOURNAL);
    client.finish();
}

fn assert_stock_journal_profile_rejections(
    client: &mut Client,
    args: &Value,
    (config, configuration_xml): (&Path, &str),
    (descriptor, journal_xml): (&Path, &str),
    (body, initial): (&Path, &str),
    (first, second): (&str, &str),
) {
    for (path, old, changed) in [
        (
            config,
            configuration_xml,
            configuration_xml.replace("<Document>Заявка</Document>", ""),
        ),
        (
            config,
            configuration_xml,
            configuration_xml.replace(
                "<Document>Заявка</Document>",
                "<Document>Заявка</Document><Document>Заявка</Document>",
            ),
        ),
        (
            config,
            configuration_xml,
            configuration_xml.replace(
                "<InterfaceCompatibilityMode>Taxi",
                "<InterfaceCompatibilityMode>Version8_2",
            ),
        ),
        (descriptor, journal_xml, journal_xml.replace(second, first)),
        (
            descriptor,
            journal_xml,
            journal_xml.replace(second, "Document.Unknown"),
        ),
        (
            descriptor,
            journal_xml,
            journal_xml.replace("xsi:type=\"xr:MDObjectRef\"", "xsi:type=\"xs:string\""),
        ),
        (
            descriptor,
            journal_xml,
            journal_xml.replace("<UseStandardCommands>true", "<UseStandardCommands>false"),
        ),
        (
            body,
            initial,
            initial.replace("<setForNewObjects>false", "<setForNewObjects>true"),
        ),
    ] {
        assert_stock_profile_read_only(client, args, body, initial, "Read", (path, old, &changed));
    }
}

#[test]
fn exchange_verified_profiles_check_dependencies_on_stock_content() {
    check_exchange_stock(
        "2.20",
        "8.3.27.2342",
        "Version8_3_27",
        include_str!("../fixtures/role-rights-exchange-2.20/ExchangePlan.xml"),
        include_str!("../fixtures/role-rights-exchange-2.20/Content.xml"),
    );
    check_exchange_stock(
        "2.22",
        "8.5.4.2072",
        "Version8_5_4",
        include_str!("../fixtures/role-rights-exchange-2.22/ExchangePlan.xml"),
        include_str!("../fixtures/role-rights-exchange-2.22/Content.xml"),
    );
}

#[expect(
    clippy::too_many_lines,
    reason = "explicit dependencies, stale content, successful grant, and restricted rollback share one evolving role snapshot"
)]
fn check_exchange_stock(
    version: &str,
    build: &str,
    compatibility: &str,
    plan_xml: &str,
    content_xml: &str,
) {
    const CONFIG: &str = r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="2.22"><Configuration uuid="11111111-1111-4111-8111-111111111111"><Properties><Name>Test</Name><CompatibilityMode>Version8_5_4</CompatibilityMode><ConfigurationExtensionCompatibilityMode>Version8_5_4</ConfigurationExtensionCompatibilityMode><InterfaceCompatibilityMode>Taxi</InterfaceCompatibilityMode></Properties><ChildObjects><Role>Operator</Role><ExchangePlan>ПробаПлана</ExchangePlan><Document>Заявка</Document><Document>Вторая</Document></ChildObjects></Configuration></MetaDataObject>"#;
    const OLD: &str = r#"<Rights xmlns="http://v8.1c.ru/8.2/roles" version="2.22"><setForNewObjects>false</setForNewObjects><object><name>ExchangePlan.ПробаПлана</name><right><name>Read</name><value>false</value></right><right><name>InteractiveDelete</name><value>false</value></right></object><object><name>Document.Заявка</name><right><name>Read</name><value>false</value></right></object><object><name>Configuration.Test</name><right><name>ExternalConnection</name><value>true</value></right></object></Rights>"#;
    let (_stand, root) = stock_role_project();
    let src = root.join("src");
    let write = stock_xml_writer(&src);
    fs::write(
        root.join("eska.toml"),
        format!("[project]\ntype='configuration'\n[build]\nplatform_version='{build}'\n"),
    )
    .unwrap();
    let config_xml = &CONFIG
        .replace("2.22", version)
        .replace("Version8_5_4", compatibility)[..];
    let initial = &OLD.replace("2.22", version)[..];
    let config = write("Configuration.xml", config_xml);
    let descriptor = write("ExchangePlans/ПробаПлана.xml", plan_xml);
    let content = write("ExchangePlans/ПробаПлана/Ext/Content.xml", content_xml);
    let body = write("Roles/Operator/Ext/Rights.xml", initial);
    let role_desc = write(
        "Roles/Operator.xml",
        &r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="2.22"><Role uuid="22222222-2222-4222-8222-222222222222"><Properties><Name>Operator</Name></Properties></Role></MetaDataObject>"#.replace("2.22", version),
    );
    let (mut client, mut args) = open_stock_role_session(&root, "exchange-plan:ПробаПлана");
    for (path, old, changed) in [
        (&config, config_xml, config_xml.replace("<Document>Заявка</Document>", "")),
        (&descriptor, plan_xml, plan_xml.replace("<DistributedInfoBase>false", "<DistributedInfoBase>true")),
        (&descriptor, plan_xml, plan_xml.replace("<IncludeConfigurationExtensions>false", "<IncludeConfigurationExtensions>true")),
        (&descriptor, plan_xml, plan_xml.replace("<UseStandardCommands>false", "<UseStandardCommands>true")),
        (&content, content_xml, content_xml.replace(&format!("version=\"{version}\""), "version=\"2.21\"")),
        (&content, content_xml, content_xml.replace("<AutoRecord>Deny", "<AutoRecord>Allow")),
        (&content, content_xml, content_xml.replace("<AutoRecord>Deny", "<AutoRecord xmlns='urn:unknown'>Deny")),
        (&content, content_xml, content_xml.replace("</ExchangePlanContent>", "<Item><Metadata>Document.Вторая</Metadata><AutoRecord>Deny</AutoRecord></Item></ExchangePlanContent>")),
        (&content, content_xml, format!("{content_xml}{}", " ".repeat(64 * 1024))),
        (&body, initial, initial.replace("<setForNewObjects>false", "<setForNewObjects>true")),
    ] {
        assert_stock_profile_read_only(&mut client, &args, &body, initial, "Read", (path, old, &changed));
    }
    for changed in [
        config_xml.replace("<InterfaceCompatibilityMode>Taxi", "<InterfaceCompatibilityMode>Version8_2"),
        config_xml.replace(&format!("<ConfigurationExtensionCompatibilityMode>{compatibility}</ConfigurationExtensionCompatibilityMode>"), ""),
        config_xml.replace(&format!("<ConfigurationExtensionCompatibilityMode>{compatibility}"), "<ConfigurationExtensionCompatibilityMode>DontUse"),
    ] {
        assert_ne!(changed, config_xml);
        fs::write(&config, &changed).unwrap();
        let fallback = client.request("metadata/roleRights", &args);
        assert_eq!(fallback["writable"], version == "2.20");
        let row = fallback["rights"].as_array().unwrap().iter().find(|row| row["name"] == "InteractiveDelete").unwrap();
        assert_eq!(row["declared"], true);
        assert_eq!(row["editable"], false);
        assert_eq!(fs::read_to_string(&body).unwrap(), initial);
    }
    fs::write(&config, config_xml).unwrap();
    let pair = client.request("metadata/roleRights", &args);
    assert_eq!(pair["writable"], true);
    let rows = pair["rights"].as_array().unwrap();
    let interactive = rows
        .iter()
        .find(|row| row["name"] == "InteractiveDelete")
        .unwrap();
    assert_eq!(interactive["editable"], true);
    assert_eq!(interactive["declared"], true);
    assert_stock_profile_paths(
        &pair,
        &src,
        [&config, &descriptor, &content, &role_desc, &body],
    );
    args["snapshot"] = pair["snapshot"].clone();
    for right in ["Use", "Write", "Posting"] {
        args["changes"] = json!([{"name":right,"enabled":true}]);
        assert!(client.response("metadata/roleRightsPreview", &args)["error"].is_object());
    }
    for (right, missing) in [
        ("View", json!(["Read"])),
        ("Update", json!(["Read"])),
        ("Insert", json!(["Read"])),
        ("Delete", json!(["Read"])),
        ("Edit", json!(["Read", "Update", "View"])),
        (
            "InteractiveInsert",
            json!(["Read", "Insert", "Update", "View", "Edit"]),
        ),
        (
            "InteractiveDelete",
            json!(["Read", "Update", "Delete", "View", "Edit"]),
        ),
        (
            "InteractiveDeleteMarked",
            json!(["Read", "Update", "Delete", "View", "Edit"]),
        ),
        (
            "InteractiveSetDeletionMark",
            json!(["Read", "Update", "View", "Edit"]),
        ),
        (
            "InteractiveClearDeletionMark",
            json!(["Read", "Update", "View", "Edit"]),
        ),
    ] {
        args["changes"] = json!([{"name":right,"enabled":true}]);
        let blocked = client.response("metadata/roleRightsPreview", &args);
        assert_eq!(blocked["error"]["data"]["details"]["missing"], missing);
    }
    args["changes"] = json!([
        {"name":"Read","enabled":true},
        {"name":"Update","enabled":true},
        {"name":"View","enabled":true},
        {"name":"Edit","enabled":true},
        {"name":"Insert","enabled":false},
        {"name":"InteractiveInsert","enabled":true}
    ]);
    let false_prerequisite = client.response("metadata/roleRightsPreview", &args);
    assert_eq!(
        false_prerequisite["error"]["data"]["details"]["missing"],
        json!(["Insert"])
    );
    assert_eq!(fs::read_to_string(&body).unwrap(), initial);
    let all = [
        "Read",
        "View",
        "Update",
        "Insert",
        "Delete",
        "Edit",
        "InteractiveInsert",
        "InteractiveDelete",
        "InteractiveDeleteMarked",
        "InteractiveSetDeletionMark",
        "InteractiveClearDeletionMark",
    ];
    args["changes"] = json!(all.map(|right| json!({"name":right,"enabled":true})));
    let plan = client.request("metadata/roleRightsPreview", &args);
    assert_eq!(plan["changes"].as_array().unwrap().len(), all.len());
    args["outputSnapshot"] = plan["outputSnapshot"].clone();
    fs::write(
        &content,
        content_xml.replace("Document.Заявка", "Document.Вторая"),
    )
    .unwrap();
    assert!(client.response("metadata/roleRightsApply", &args)["error"].is_object());
    assert_eq!(fs::read_to_string(&body).unwrap(), initial);
    fs::write(&content, content_xml).unwrap();
    let applied = client.request("metadata/roleRightsApply", &args);
    assert_stock_role_write_only(&applied);
    let updated = fs::read_to_string(&body).unwrap();
    for right in all {
        assert!(updated.contains(&format!("<name>{right}</name><value>true</value>")));
    }
    assert!(updated.contains("<right><name>InteractiveDelete</name><value>true</value></right>"));
    assert_eq!(
        updated
            .split_once("<name>Document.Заявка</name>")
            .unwrap()
            .1,
        initial
            .split_once("<name>Document.Заявка</name>")
            .unwrap()
            .1
    );
    args["generation"] = applied["generation"].clone();
    let pair = client.request("metadata/roleRights", &args);
    args["snapshot"] = pair["snapshot"].clone();
    for (prerequisite, dependent) in [
        ("Insert", "InteractiveInsert"),
        ("Delete", "InteractiveDelete"),
        ("Edit", "InteractiveInsert"),
    ] {
        args["changes"] = json!([{"name":prerequisite,"enabled":false}]);
        let blocked = client.response("metadata/roleRightsPreview", &args);
        assert_eq!(blocked["error"]["data"]["details"]["right"], dependent);
        assert_eq!(
            blocked["error"]["data"]["details"]["missing"],
            json!([prerequisite])
        );
        assert_eq!(fs::read_to_string(&body).unwrap(), updated);
    }
    args["changes"] = json!([{"name":"InteractiveDelete","enabled":false}]);
    assert_eq!(
        client.request("metadata/roleRightsPreview", &args)["changes"],
        json!([{"name":"InteractiveDelete","before":true,"after":false}])
    );
    assert_eq!(fs::read_to_string(&body).unwrap(), updated);

    let restricted = updated.replace(
        "<right><name>Edit</name><value>true</value></right>",
        "<right><name>Edit</name><value>true</value><restriction><condition>Secret</condition></restriction></right>",
    ).replace(
        "<right><name>InteractiveClearDeletionMark</name><value>true</value></right>",
        "<right><name>InteractiveClearDeletionMark</name><value>false</value></right>",
    );
    assert_ne!(restricted, updated);
    fs::write(&body, &restricted).unwrap();
    args["snapshot"] = client.request("metadata/roleRights", &args)["snapshot"].clone();
    args["changes"] = json!([{"name":"InteractiveClearDeletionMark","enabled":true}]);
    let blocked = client.response("metadata/roleRightsPreview", &args);
    assert_eq!(
        blocked["error"]["data"]["details"]["missing"],
        json!(["Edit"])
    );
    assert_eq!(fs::read_to_string(&body).unwrap(), restricted);
    fs::write(
        &config,
        config_xml.replace(&format!("version=\"{version}\""), "version=\"2.21\""),
    )
    .unwrap();
    let rejected_version = client.response("metadata/roleRights", &args);
    assert_eq!(
        rejected_version["error"]["data"]["details"]["reason"],
        "unsupported_role_rights"
    );
    assert_eq!(fs::read_to_string(&body).unwrap(), restricted);
    fs::write(&config, config_xml).unwrap();
    assert!(!src.join("Documents").exists());
    for (path, bytes) in [
        (config, config_xml),
        (descriptor, plan_xml),
        (content, content_xml),
    ] {
        assert_eq!(fs::read_to_string(path).unwrap(), bytes);
    }
    client.finish();
}

#[test]
fn recorder_subordinate_native_profiles_preserve_history_and_registrar() {
    check_recorder_subordinate(
        "2.20",
        "8.3.27.2342",
        "Version8_3_27",
        include_str!("../fixtures/role-rights-info-recorder-2.20/Register.xml"),
        include_str!("../fixtures/role-rights-info-recorder-2.20/Recorder.xml"),
    );
    check_recorder_subordinate(
        "2.22",
        "8.5.4.2072",
        "Version8_5_4",
        include_str!("../fixtures/role-rights-info-recorder-2.22/Register.xml"),
        include_str!("../fixtures/role-rights-info-recorder-2.22/Recorder.xml"),
    );
    check_recorder_subordinate(
        "2.22",
        "8.5.4.2072",
        "Version8_5_4",
        include_str!("../fixtures/role-rights-info-recorder-2.22/RegisterDay.xml"),
        include_str!("../fixtures/role-rights-info-recorder-2.22/Recorder.xml"),
    );
}

fn check_recorder_subordinate(
    version: &str,
    build: &str,
    mode: &str,
    register_xml: &str,
    recorder_xml: &str,
) {
    const CONFIG: &str = r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="2.20"><Configuration uuid="11111111-1111-4111-8111-111111111111"><Properties><Name>Test</Name><CompatibilityMode>Version8_3_27</CompatibilityMode><ConfigurationExtensionCompatibilityMode>Version8_3_27</ConfigurationExtensionCompatibilityMode><InterfaceCompatibilityMode>Taxi</InterfaceCompatibilityMode></Properties><ChildObjects><Role>Operator</Role><InformationRegister>ПробаПрав</InformationRegister><Document>Заявка</Document></ChildObjects></Configuration></MetaDataObject>"#;
    const OLD: &str = r#"<Rights xmlns="http://v8.1c.ru/8.2/roles" version="2.20"><setForNewObjects>false</setForNewObjects><object><name>InformationRegister.ПробаПрав</name><right><name>Read</name><value>true</value></right><right><name>View</name><value>true</value></right><right><name>Update</name><value>false</value></right><right><name>ReadDataHistory</name><value>true</value></right></object><object><name>Document.Заявка</name><right><name>Read</name><value>false</value></right></object><object><name>Configuration.Test</name><right><name>Output</name><value>true</value></right></object></Rights>"#;
    let (_stand, root) = stock_role_project();
    let src = root.join("src");
    let write = stock_xml_writer(&src);
    fs::write(
        root.join("eska.toml"),
        format!("[project]\ntype='configuration'\n[build]\nplatform_version='{build}'\n"),
    )
    .unwrap();
    let config_xml = &CONFIG
        .replace("2.20", version)
        .replace("Version8_3_27", mode)[..];
    let initial = &OLD.replace("2.20", version)[..];
    let config = write("Configuration.xml", config_xml);
    let descriptor = write("InformationRegisters/ПробаПрав.xml", register_xml);
    let recorder = write("Documents/Заявка.xml", recorder_xml);
    let body = write("Roles/Operator/Ext/Rights.xml", initial);
    let role_desc = write(
        "Roles/Operator.xml",
        &r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="2.20"><Role uuid="22222222-2222-4222-8222-222222222222"><Properties><Name>Operator</Name></Properties></Role></MetaDataObject>"#.replace("2.20", version),
    );
    let (mut client, mut args) = open_stock_role_session(&root, "information-register:ПробаПрав");
    let period = if register_xml.contains("<InformationRegisterPeriodicity>Day") {
        "Day"
    } else {
        "Nonperiodical"
    };
    let change_period = |new_period: &str| {
        register_xml.replace(
            &format!("<InformationRegisterPeriodicity>{period}<"),
            &format!("<InformationRegisterPeriodicity>{new_period}<"),
        )
    };
    assert_stock_recorder_profile_rejections(
        &mut client,
        &args,
        (&config, config_xml),
        (&descriptor, register_xml),
        (&body, initial),
        (version, mode),
        change_period,
    );
    let pair = client.request("metadata/roleRights", &args);
    assert_eq!(pair["writable"], true);
    let rows = pair["rights"].as_array().unwrap();
    let editable: std::collections::BTreeSet<_> = rows
        .iter()
        .filter(|row| row["editable"] == true)
        .map(|row| row["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        editable,
        ["Read", "View", "Update", "Edit"].into_iter().collect()
    );
    let history = rows
        .iter()
        .find(|row| row["name"] == "ReadDataHistory")
        .unwrap();
    assert_eq!(history["editable"], false);
    assert_eq!(history["declared"], true);
    assert_stock_profile_paths(&pair, &src, [&config, &descriptor, &role_desc, &body]);
    args["snapshot"] = pair["snapshot"].clone();
    for right in ["Insert", "Delete", "Write", "ReadDataHistory"] {
        args["changes"] = json!([{"name":right,"enabled":right != "ReadDataHistory"}]);
        assert!(client.response("metadata/roleRightsPreview", &args)["error"].is_object());
    }
    args["changes"] = json!([{"name":"Edit","enabled":true}]);
    let blocked = client.response("metadata/roleRightsPreview", &args);
    assert_eq!(
        blocked["error"]["data"]["details"]["missing"],
        json!(["Update"])
    );
    args["changes"] = json!([{"name":"Update","enabled":true},{"name":"Edit","enabled":true}]);
    let plan = client.request("metadata/roleRightsPreview", &args);
    args["outputSnapshot"] = plan["outputSnapshot"].clone();
    assert_recorder_stale_plan_rejected(
        &mut client,
        &args,
        (&config, config_xml),
        (&descriptor, register_xml),
        (&body, initial),
        version,
        (period, change_period),
    );
    assert_recorder_write_preserves_history(&mut client, &args, &body, initial);
    for (path, bytes) in [
        (config, config_xml),
        (descriptor, register_xml),
        (recorder, recorder_xml),
    ] {
        assert_eq!(fs::read_to_string(path).unwrap(), bytes);
    }
    client.finish();
}

fn assert_stock_recorder_profile_rejections(
    client: &mut Client,
    args: &Value,
    (config, config_xml): (&Path, &str),
    (descriptor, register_xml): (&Path, &str),
    (body, initial): (&Path, &str),
    (version, mode): (&str, &str),
    change_period: impl Fn(&str) -> String,
) {
    let unsupported_period = if version == "2.20" { "Day" } else { "Month" };
    for (path, old, changed) in [
        (config, config_xml, config_xml.replace(&format!("<CompatibilityMode>{mode}"), "<CompatibilityMode>DontUse")),
        (config, config_xml, config_xml.replace("<InterfaceCompatibilityMode>Taxi", "<InterfaceCompatibilityMode>Version8_2")),
        (config, config_xml, config_xml.replace(&format!("<ConfigurationExtensionCompatibilityMode>{mode}</ConfigurationExtensionCompatibilityMode>"), "")),
        (descriptor, register_xml, change_period(unsupported_period)),
        (descriptor, register_xml, register_xml.replace("<MainFilterOnPeriod>false", "<MainFilterOnPeriod>true")),
        (descriptor, register_xml, register_xml.replace("<DataHistory>DontUse", "<DataHistory>Use")),
        (descriptor, register_xml, register_xml.replace("<UpdateDataHistoryImmediatelyAfterWrite>false", "<UpdateDataHistoryImmediatelyAfterWrite>true")),
        (descriptor, register_xml, register_xml.replace("<ExecuteAfterWriteDataHistoryVersionProcessing>false", "<ExecuteAfterWriteDataHistoryVersionProcessing>true")),
        (descriptor, register_xml, register_xml.replace("<WriteMode>", "<WriteMode xmlns='urn:unknown'>")),
        (body, initial, initial.replace("<setForNewObjects>false", "<setForNewObjects>true")),
    ] {
        assert_stock_profile_read_only(client, args, body, initial, "Update", (path, old, &changed));
    }
}

fn assert_recorder_write_preserves_history(
    client: &mut Client,
    args: &Value,
    body: &Path,
    initial: &str,
) {
    let applied = client.request("metadata/roleRightsApply", args);
    assert_stock_role_write_only(&applied);
    let updated = fs::read_to_string(body).unwrap();
    assert!(updated.contains("<name>Edit</name><value>true</value>"));
    assert!(updated.contains("<name>Update</name><value>true</value>"));
    assert!(updated.contains("<right><name>ReadDataHistory</name><value>true</value></right>"));
    assert_eq!(
        updated
            .split_once("<name>Document.Заявка</name>")
            .unwrap()
            .1,
        initial
            .split_once("<name>Document.Заявка</name>")
            .unwrap()
            .1
    );
}

fn assert_recorder_stale_plan_rejected(
    client: &mut Client,
    args: &Value,
    (config, config_xml): (&Path, &str),
    (descriptor, register_xml): (&Path, &str),
    (body, initial): (&Path, &str),
    version: &str,
    (period, change_period): (&str, impl Fn(&str) -> String),
) {
    fs::write(
        descriptor,
        register_xml.replace("<WriteMode>RecorderSubordinate", "<WriteMode>Independent"),
    )
    .unwrap();
    assert!(client.response("metadata/roleRightsApply", args)["error"].is_object());
    assert_eq!(fs::read_to_string(body).unwrap(), initial);
    fs::write(descriptor, register_xml).unwrap();
    fs::write(
        config,
        config_xml.replace("<InformationRegister>ПробаПрав</InformationRegister>", ""),
    )
    .unwrap();
    assert!(client.response("metadata/roleRightsApply", args)["error"].is_object());
    assert_eq!(fs::read_to_string(body).unwrap(), initial);
    fs::write(config, config_xml).unwrap();
    if version == "2.22" {
        let other_period = if period == "Day" {
            "Nonperiodical"
        } else {
            "Day"
        };
        fs::write(descriptor, change_period(other_period)).unwrap();
        let other = client.request("metadata/roleRights", args);
        assert_eq!(other["writable"], true);
        assert!(client.response("metadata/roleRightsApply", args)["error"].is_object());
        assert_eq!(fs::read_to_string(body).unwrap(), initial);
        fs::write(descriptor, register_xml).unwrap();
    }
}

#[test]
fn characteristic_chart_checks_both_native_platform_profiles_and_all_rights() {
    check_characteristic_chart(
        "2.20",
        "8.3.27.2342",
        "Version8_3_27",
        include_str!("../fixtures/role-rights-characteristics-2.20/Chart.xml"),
    );
    check_characteristic_chart(
        "2.22",
        "8.5.4.2072",
        "Version8_5_4",
        include_str!("../fixtures/role-rights-characteristics-2.22/Chart.xml"),
    );
}

#[expect(
    clippy::too_many_lines,
    reason = "the invalid descriptor matrix and the complete dependency graph share the same exact platform fixture"
)]
fn check_characteristic_chart(version: &str, build: &str, mode: &str, chart_xml: &str) {
    const CONFIG: &str = r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="2.20"><Configuration uuid="11111111-1111-4111-8111-111111111111"><Properties><Name>Test</Name><CompatibilityMode>Version8_3_27</CompatibilityMode><ConfigurationExtensionCompatibilityMode>Version8_3_27</ConfigurationExtensionCompatibilityMode><InterfaceCompatibilityMode>Taxi</InterfaceCompatibilityMode></Properties><ChildObjects><Role>Operator</Role><ChartOfCharacteristicTypes>ПробаХарактеристик</ChartOfCharacteristicTypes></ChildObjects></Configuration></MetaDataObject>"#;
    const OLD: &str = r#"<Rights xmlns="http://v8.1c.ru/8.2/roles" version="2.20"><setForNewObjects>false</setForNewObjects><object><name>ChartOfCharacteristicTypes.ПробаХарактеристик</name><right><name>Read</name><value>false</value></right><right><name>ReadDataHistory</name><value>false</value></right></object><object><name>Catalog.Other</name><right><name>Read</name><value>true</value></right></object><object><name>Configuration.Test</name><right><name>Output</name><value>true</value></right></object></Rights>"#;
    let (_stand, root) = stock_role_project();
    let src = root.join("src");
    let write = stock_xml_writer(&src);
    fs::write(
        root.join("eska.toml"),
        format!("[project]\ntype='configuration'\n[build]\nplatform_version='{build}'\n"),
    )
    .unwrap();
    let config_xml = &CONFIG
        .replace("2.20", version)
        .replace("Version8_3_27", mode)[..];
    let initial = &OLD.replace("2.20", version)[..];
    let config = write("Configuration.xml", config_xml);
    let chart = write(
        "ChartsOfCharacteristicTypes/ПробаХарактеристик.xml",
        chart_xml,
    );
    let body = write("Roles/Operator/Ext/Rights.xml", initial);
    let role_desc = write(
        "Roles/Operator.xml",
        &r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="2.20"><Role uuid="22222222-2222-4222-8222-222222222222"><Properties><Name>Operator</Name></Properties></Role></MetaDataObject>"#.replace("2.20", version),
    );
    let (mut client, mut args) =
        open_stock_role_session(&root, "chart-of-characteristic-types:ПробаХарактеристик");
    for (path, old, changed) in [
        (
            &config,
            config_xml,
            config_xml.replace(
                &format!("<CompatibilityMode>{mode}"),
                "<CompatibilityMode>DontUse",
            ),
        ),
        (
            &config,
            config_xml,
            config_xml.replace(
                "<InterfaceCompatibilityMode>Taxi",
                "<InterfaceCompatibilityMode>Version8_2",
            ),
        ),
        (
            &config,
            config_xml,
            config_xml.replace(
                &format!("<ConfigurationExtensionCompatibilityMode>{mode}"),
                "<ConfigurationExtensionCompatibilityMode>DontUse",
            ),
        ),
        (
            &chart,
            chart_xml,
            chart_xml.replace("<Hierarchical>false", "<Hierarchical>true"),
        ),
        (
            &chart,
            chart_xml,
            chart_xml.replace("<UseStandardCommands>true", "<UseStandardCommands>false"),
        ),
        (
            &chart,
            chart_xml,
            chart_xml.replace(
                "<CharacteristicExtValues/>",
                "<CharacteristicExtValues>Catalog.Other</CharacteristicExtValues>",
            ),
        ),
        (
            &chart,
            chart_xml,
            chart_xml.replace(
                "<Characteristics/>",
                "<Characteristics><Type/></Characteristics>",
            ),
        ),
        (
            &chart,
            chart_xml,
            chart_xml.replace(
                "<ChildObjects/>",
                "<ChildObjects><Form>Other</Form></ChildObjects>",
            ),
        ),
        (
            &chart,
            chart_xml,
            chart_xml.replace("<v8:Length>0", "<v8:Length>1"),
        ),
        (
            &chart,
            chart_xml,
            chart_xml.replace("<v8:AllowedLength>Variable", "<v8:AllowedLength>Fixed"),
        ),
        (
            &chart,
            chart_xml,
            chart_xml.replace(
                "<v8:Type>xs:string",
                "<v8:Type xmlns:xs='urn:unknown'>xs:string",
            ),
        ),
        (
            &chart,
            chart_xml,
            chart_xml.replace("<DataHistory>DontUse", "<DataHistory>Use"),
        ),
        (
            &chart,
            chart_xml,
            chart_xml.replace(
                "<UpdateDataHistoryImmediatelyAfterWrite>false",
                "<UpdateDataHistoryImmediatelyAfterWrite>true",
            ),
        ),
        (
            &chart,
            chart_xml,
            chart_xml.replace(
                "<ExecuteAfterWriteDataHistoryVersionProcessing>false",
                "<ExecuteAfterWriteDataHistoryVersionProcessing>true",
            ),
        ),
        (
            &body,
            initial,
            initial.replace("<setForNewObjects>false", "<setForNewObjects>true"),
        ),
    ] {
        assert_stock_profile_read_only(
            &mut client,
            &args,
            &body,
            initial,
            "Read",
            (path, old, &changed),
        );
    }

    let pair = client.request("metadata/roleRights", &args);
    assert_eq!(pair["writable"], true);
    assert_eq!(pair["scope"], "object");
    assert_eq!(pair["objects"][0]["kind"], "ChartOfCharacteristicTypes");
    assert_stock_profile_paths(&pair, &src, [&config, &chart, &role_desc, &body]);
    args["snapshot"] = pair["snapshot"].clone();
    for right in ["Use", "Write", "Posting", "ReadDataHistory"] {
        args["changes"] = json!([{"name":right,"enabled":true}]);
        assert!(client.response("metadata/roleRightsPreview", &args)["error"].is_object());
    }
    for (right, missing) in [
        ("View", json!(["Read"])),
        ("Update", json!(["Read"])),
        ("Insert", json!(["Read"])),
        ("Delete", json!(["Read"])),
        ("Edit", json!(["Read", "Update", "View"])),
        (
            "InteractiveInsert",
            json!(["Read", "Insert", "Update", "View", "Edit"]),
        ),
        (
            "InteractiveDelete",
            json!(["Read", "Update", "Delete", "View", "Edit"]),
        ),
        (
            "InteractiveDeleteMarked",
            json!(["Read", "Update", "Delete", "View", "Edit"]),
        ),
        (
            "InteractiveSetDeletionMark",
            json!(["Read", "Update", "View", "Edit"]),
        ),
        (
            "InteractiveClearDeletionMark",
            json!(["Read", "Update", "View", "Edit"]),
        ),
    ] {
        args["changes"] = json!([{"name":right,"enabled":true}]);
        let blocked = client.response("metadata/roleRightsPreview", &args);
        assert_eq!(blocked["error"]["data"]["details"]["missing"], missing);
    }
    let all = [
        "Read",
        "View",
        "Update",
        "Insert",
        "Delete",
        "Edit",
        "InteractiveInsert",
        "InteractiveDelete",
        "InteractiveDeleteMarked",
        "InteractiveSetDeletionMark",
        "InteractiveClearDeletionMark",
    ];
    args["changes"] = json!(all.map(|right| json!({"name":right,"enabled":true})));
    let plan = client.request("metadata/roleRightsPreview", &args);
    assert_eq!(plan["changes"].as_array().unwrap().len(), all.len());
    args["outputSnapshot"] = plan["outputSnapshot"].clone();
    fs::write(
        &chart,
        chart_xml.replace(
            "<Comment/>",
            "<Comment>Правка после предпросмотра</Comment>",
        ),
    )
    .unwrap();
    assert!(client.response("metadata/roleRightsApply", &args)["error"].is_object());
    assert_eq!(fs::read_to_string(&body).unwrap(), initial);
    fs::write(&chart, chart_xml).unwrap();
    let applied = client.request("metadata/roleRightsApply", &args);
    assert_stock_role_write_only(&applied);
    let updated = fs::read_to_string(&body).unwrap();
    for right in all {
        assert!(updated.contains(&format!("<name>{right}</name><value>true</value>")));
    }
    assert!(updated.contains("<name>ReadDataHistory</name><value>false</value>"));
    assert_eq!(
        updated.split_once("<name>Catalog.Other</name>").unwrap().1,
        initial.split_once("<name>Catalog.Other</name>").unwrap().1
    );
    assert_eq!(fs::read_to_string(chart).unwrap(), chart_xml);
    assert_eq!(fs::read_to_string(config).unwrap(), config_xml);
    client.finish();
}

#[test]
fn workflow_native_profiles_check_links_and_separate_start_from_task_execution() {
    check_workflow_profile(
        "2.20",
        "8.3.27.2342",
        "Version8_3_27",
        include_str!("../fixtures/role-rights-workflow-2.20/BusinessProcess.xml"),
        include_str!("../fixtures/role-rights-workflow-2.20/Task.xml"),
    );
    check_workflow_profile(
        "2.22",
        "8.5.4.2072",
        "Version8_5_4",
        include_str!("../fixtures/role-rights-workflow-2.22/BusinessProcess.xml"),
        include_str!("../fixtures/role-rights-workflow-2.22/Task.xml"),
    );
}

#[expect(
    clippy::too_many_lines,
    reason = "linked and independent process/task cases must compare both role scopes before and after the same atomic write"
)]
fn check_workflow_profile(
    version: &str,
    build: &str,
    mode: &str,
    process_xml: &str,
    task_xml: &str,
) {
    for process in [true, false] {
        let (kind, name, id, action, interactive, other_action, other_interactive) = if process {
            (
                "BusinessProcess",
                "ПробаПроцесса",
                "business-process",
                "Start",
                "InteractiveStart",
                "Execute",
                "InteractiveExecute",
            )
        } else {
            (
                "Task",
                "ПробаЗадачи",
                "task",
                "Execute",
                "InteractiveExecute",
                "Start",
                "InteractiveStart",
            )
        };
        let (_stand, root) = stock_role_project();
        let src = root.join("src");
        let write = stock_xml_writer(&src);
        fs::write(
            root.join("eska.toml"),
            format!("[project]\ntype='configuration'\n[build]\nplatform_version='{build}'\n"),
        )
        .unwrap();
        let process_registration = if process {
            "<BusinessProcess>ПробаПроцесса</BusinessProcess>"
        } else {
            ""
        };
        let config_xml = format!(
            r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="{version}"><Configuration uuid="11111111-1111-4111-8111-111111111111"><Properties><Name>Test</Name><CompatibilityMode>{mode}</CompatibilityMode><ConfigurationExtensionCompatibilityMode>{mode}</ConfigurationExtensionCompatibilityMode><InterfaceCompatibilityMode>Taxi</InterfaceCompatibilityMode></Properties><ChildObjects><Role>Operator</Role>{process_registration}<Task>ПробаЗадачи</Task></ChildObjects></Configuration></MetaDataObject>"#
        );
        let other_entry = if process {
            "<object><name>Task.ПробаЗадачи</name><right><name>Execute</name><value>false</value></right></object>"
        } else {
            ""
        };
        let initial = format!(
            r#"<Rights xmlns="http://v8.1c.ru/8.2/roles" version="{version}"><setForNewObjects>false</setForNewObjects><object><name>{kind}.{name}</name><right><name>Read</name><value>false</value></right></object>{other_entry}<object><name>Configuration.Test</name><right><name>Output</name><value>true</value></right></object></Rights>"#
        );
        let config = write("Configuration.xml", &config_xml);
        let task = write("Tasks/ПробаЗадачи.xml", task_xml);
        let bp = process.then(|| write("BusinessProcesses/ПробаПроцесса.xml", process_xml));
        let body = write("Roles/Operator/Ext/Rights.xml", &initial);
        let role_desc = write(
            "Roles/Operator.xml",
            &format!(
                r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="{version}"><Role uuid="22222222-2222-4222-8222-222222222222"><Properties><Name>Operator</Name></Properties></Role></MetaDataObject>"#
            ),
        );
        let (mut client, mut args) = open_stock_role_session(&root, &format!("{id}:{name}"));
        let mut invalid_profiles = vec![
            (
                &config,
                config_xml.as_str(),
                config_xml.replace(
                    &format!("<CompatibilityMode>{mode}"),
                    "<CompatibilityMode>DontUse",
                ),
            ),
            (
                &config,
                config_xml.as_str(),
                config_xml.replace(
                    "<InterfaceCompatibilityMode>Taxi",
                    "<InterfaceCompatibilityMode>Version8_2",
                ),
            ),
            (
                &config,
                config_xml.as_str(),
                config_xml.replace(
                    &format!("<ConfigurationExtensionCompatibilityMode>{mode}"),
                    "<ConfigurationExtensionCompatibilityMode>DontUse",
                ),
            ),
            (
                &task,
                task_xml,
                task_xml.replace(
                    "<Addressing/>",
                    "<Addressing>InformationRegister.People</Addressing>",
                ),
            ),
            (
                &task,
                task_xml,
                task_xml.replace("<DataHistory>DontUse", "<DataHistory>Use"),
            ),
            (
                &body,
                initial.as_str(),
                initial.replace("<setForNewObjects>false", "<setForNewObjects>true"),
            ),
        ];
        if let Some(bp) = &bp {
            invalid_profiles.extend([
                (
                    &config,
                    config_xml.as_str(),
                    config_xml.replace("<Task>ПробаЗадачи</Task>", ""),
                ),
                (
                    bp,
                    process_xml,
                    process_xml.replace("<Task>Task.", "<Task>Catalog."),
                ),
                (
                    bp,
                    process_xml,
                    process_xml.replace("<Task>", "<Task xmlns='urn:unknown'>"),
                ),
                (
                    bp,
                    process_xml,
                    process_xml.replace("<Task>Task.ПробаЗадачи", "<Task>Task.Отсутствует"),
                ),
                (
                    bp,
                    process_xml,
                    process_xml.replace(
                        "<CreateTaskInPrivilegedMode>true",
                        "<CreateTaskInPrivilegedMode>false",
                    ),
                ),
                (
                    &task,
                    task_xml,
                    task_xml.replace("<Name>ПробаЗадачи", "<Name>ДругаяЗадача"),
                ),
            ]);
        }
        for (path, old, changed) in invalid_profiles {
            assert_stock_profile_read_only(
                &mut client,
                &args,
                &body,
                initial.as_str(),
                "Read",
                (path, old, &changed),
            );
        }
        let pair = client.request("metadata/roleRights", &args);
        assert_eq!(pair["writable"], true);
        assert_eq!(pair["objects"][0]["kind"], kind);
        let paths = pair["paths"].as_array().unwrap();
        assert_eq!(paths.len(), if process { 5 } else { 4 });
        for expected in [&config, &task, &role_desc, &body]
            .into_iter()
            .chain(bp.as_ref())
        {
            assert!(paths.iter().any(|entry| {
                std::path::Path::new(entry["value"].as_str().unwrap())
                    .ends_with(expected.strip_prefix(&src).unwrap())
            }));
        }
        args["snapshot"] = pair["snapshot"].clone();
        for right in [other_action, other_interactive, "Use", "Write", "Posting"] {
            args["changes"] = json!([{"name":right,"enabled":true}]);
            assert!(client.response("metadata/roleRightsPreview", &args)["error"].is_object());
        }
        for (right, missing) in [
            (action, json!(["Read", "Update"])),
            (interactive, json!(["Read", "Update", action])),
        ] {
            args["changes"] = json!([{"name":right,"enabled":true}]);
            let blocked = client.response("metadata/roleRightsPreview", &args);
            assert_eq!(blocked["error"]["data"]["details"]["missing"], missing);
        }
        args["changes"] = json!([{"name":"Read","enabled":true},{"name":"Update","enabled":true},{"name":action,"enabled":false},{"name":interactive,"enabled":true}]);
        let blocked = client.response("metadata/roleRightsPreview", &args);
        assert_eq!(
            blocked["error"]["data"]["details"]["missing"],
            json!([action])
        );
        let all = [
            "Read",
            "Update",
            "View",
            "Insert",
            "Delete",
            "Edit",
            "InteractiveInsert",
            "InteractiveDelete",
            "InteractiveDeleteMarked",
            "InteractiveSetDeletionMark",
            "InteractiveClearDeletionMark",
            action,
            interactive,
        ];
        args["changes"] = json!(all.map(|right| json!({"name":right,"enabled":true})));
        let plan = client.request("metadata/roleRightsPreview", &args);
        assert_eq!(plan["changes"].as_array().unwrap().len(), all.len());
        args["outputSnapshot"] = plan["outputSnapshot"].clone();
        fs::write(
            &task,
            task_xml.replace("<Comment/>", "<Comment>Снимок устарел</Comment>"),
        )
        .unwrap();
        assert!(client.response("metadata/roleRightsApply", &args)["error"].is_object());
        assert_eq!(fs::read_to_string(&body).unwrap(), initial);
        fs::write(&task, task_xml).unwrap();
        if let Some(bp) = &bp {
            fs::write(bp, process_xml.replace("<Task>Task.", "<Task>Catalog.")).unwrap();
            assert!(client.response("metadata/roleRightsApply", &args)["error"].is_object());
            assert_eq!(fs::read_to_string(&body).unwrap(), initial);
            fs::write(bp, process_xml).unwrap();
        }
        let applied = client.request("metadata/roleRightsApply", &args);
        assert_eq!(applied["paths"].as_array().unwrap().len(), 1);
        assert!(
            std::path::Path::new(applied["paths"][0]["value"].as_str().unwrap())
                .ends_with("Roles/Operator/Ext/Rights.xml")
        );
        let updated = fs::read_to_string(&body).unwrap();
        for right in all {
            assert!(updated.contains(&format!("<name>{right}</name><value>true</value>")));
        }
        assert!(!updated.contains(&format!("<name>{other_action}</name><value>true")));
        assert!(!updated.contains(&format!("<name>{other_interactive}</name>")));
        if process {
            assert!(updated.contains(other_entry));
        } else {
            assert!(!src.join("BusinessProcesses").exists());
        }
        assert_eq!(fs::read_to_string(&task).unwrap(), task_xml);
        if let Some(bp) = bp {
            assert_eq!(fs::read_to_string(bp).unwrap(), process_xml);
        }
        assert_eq!(fs::read_to_string(config).unwrap(), config_xml);

        args["generation"] = applied["generation"].clone();
        args["snapshot"] = client.request("metadata/roleRights", &args)["snapshot"].clone();
        args["changes"] = json!([{"name":action,"enabled":false}]);
        let blocked = client.response("metadata/roleRightsPreview", &args);
        assert_eq!(blocked["error"]["data"]["details"]["right"], interactive);
        assert_eq!(
            blocked["error"]["data"]["details"]["missing"],
            json!([action])
        );
        assert_eq!(fs::read_to_string(&body).unwrap(), updated);
        let restricted = updated.replace(
            "<right><name>Update</name><value>true</value></right>",
            "<right><name>Update</name><value>true</value><restriction><condition>Secret</condition></restriction></right>",
        ).replace(&format!("<right><name>{interactive}</name><value>true</value></right>"), "");
        fs::write(&body, &restricted).unwrap();
        args["snapshot"] = client.request("metadata/roleRights", &args)["snapshot"].clone();
        args["changes"] = json!([{"name":interactive,"enabled":true}]);
        let blocked = client.response("metadata/roleRightsPreview", &args);
        assert_eq!(
            blocked["error"]["data"]["details"]["missing"],
            json!(["Update"])
        );
        assert_eq!(fs::read_to_string(&body).unwrap(), restricted);
        client.finish();
    }
}

#[test]
fn constant_and_common_form_8327_are_independently_scoped() {
    constant_and_common_form_are_independently_scoped(
        "2.20",
        "8.3.27.2342",
        "Version8_3_27",
        (
            include_str!("../fixtures/role-rights-constant-form-2.20/Constant.xml"),
            include_str!("../fixtures/role-rights-constant-form-2.20/CommonForm.xml"),
            include_str!("../fixtures/role-rights-constant-form-2.20/Form.xml"),
        ),
    );
}

#[test]
fn constant_and_common_form_854_are_independently_scoped() {
    constant_and_common_form_are_independently_scoped(
        "2.22",
        "8.5.4.2072",
        "Version8_5_4",
        (
            include_str!("../fixtures/role-rights-constant-form-2.22/Constant.xml"),
            include_str!("../fixtures/role-rights-constant-form-2.22/CommonForm.xml"),
            include_str!("../fixtures/role-rights-constant-form-2.22/Form.xml"),
        ),
    );
}

#[expect(
    clippy::too_many_lines,
    reason = "the two paired scopes share snapshots; isolation is asserted after each invalid-profile, stale-plan and write transition"
)]
fn constant_and_common_form_are_independently_scoped(
    version: &str,
    build: &str,
    compatibility: &str,
    (constant_xml, common_xml, form_xml): (&str, &str, &str),
) {
    let config_xml = format!(
        r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="{version}"><Configuration uuid="11111111-1111-4111-8111-111111111111"><Properties><Name>Test</Name><CompatibilityMode>{compatibility}</CompatibilityMode><ConfigurationExtensionCompatibilityMode>{compatibility}</ConfigurationExtensionCompatibilityMode><InterfaceCompatibilityMode>Taxi</InterfaceCompatibilityMode></Properties><ChildObjects><Role>Operator</Role><Constant>ПробаКонстанты</Constant><CommonForm>ПробаОбщейФормы</CommonForm></ChildObjects></Configuration></MetaDataObject>"#
    );
    let old_rights = format!(
        r#"<Rights xmlns="http://v8.1c.ru/8.2/roles" version="{version}"><setForNewObjects>false</setForNewObjects><object><name>Constant.ПробаКонстанты</name><right><name>Read</name><value>false</value></right><right><name>Update</name><value>false</value></right><right><name>ReadDataHistory</name><value>false</value></right></object><object><name>CommonForm.ПробаОбщейФормы</name><right><name>View</name><value>false</value></right></object><object><name>Configuration.Test</name><right><name>Output</name><value>true</value></right></object></Rights>"#
    );
    let (_stand, root) = stock_role_project();
    let src = root.join("src");
    let write = stock_xml_writer(&src);
    fs::write(
        root.join("eska.toml"),
        format!("[project]\ntype='configuration'\n[build]\nplatform_version='{build}'\n"),
    )
    .unwrap();
    let config = write("Configuration.xml", &config_xml);
    let constant = write("Constants/ПробаКонстанты.xml", constant_xml);
    let common = write("CommonForms/ПробаОбщейФормы.xml", common_xml);
    let form = write("CommonForms/ПробаОбщейФормы/Ext/Form.xml", form_xml);
    let body = write("Roles/Operator/Ext/Rights.xml", &old_rights);
    let role_desc_xml = format!(
        r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="{version}"><Role uuid="22222222-2222-4222-8222-222222222222"><Properties><Name>Operator</Name></Properties></Role></MetaDataObject>"#
    );
    let role_desc = write("Roles/Operator.xml", &role_desc_xml);
    let (mut client, mut args) = open_stock_role_session(&root, "constant:ПробаКонстанты");
    let mut nested = args.clone();
    nested["objectId"] = json!("catalog:Other/form:ПробаОбщейФормы");
    assert!(client.response("metadata/roleRights", &nested)["error"].is_object());

    let mut rights = old_rights;
    for (id, tag, allowed) in [
        (
            "constant:ПробаКонстанты",
            "Constant",
            &["Read", "Update", "View", "Edit"][..],
        ),
        ("common-form:ПробаОбщейФормы", "CommonForm", &["View"][..]),
    ] {
        args["objectId"] = json!(id);
        let is_form = tag == "CommonForm";
        let target = if is_form { &common } else { &constant };
        let mut invalid_profiles = vec![
            (
                &config,
                config_xml.as_str(),
                config_xml.replace(
                    "<InterfaceCompatibilityMode>Taxi",
                    "<InterfaceCompatibilityMode>Version8_2",
                ),
            ),
            (
                &config,
                config_xml.as_str(),
                config_xml.replace(
                    &format!("<ConfigurationExtensionCompatibilityMode>{compatibility}"),
                    "<ConfigurationExtensionCompatibilityMode>DontUse",
                ),
            ),
            (
                &body,
                rights.as_str(),
                rights.replace("<setForNewObjects>false", "<setForNewObjects>true"),
            ),
        ];
        if is_form {
            if version == "2.22" {
                const MODE: &str =
                    "<UseInInterfaceCompatibilityMode>Any</UseInInterfaceCompatibilityMode>";
                invalid_profiles.extend([
                    (&common, common_xml, common_xml.replace(MODE, "")),
                    (
                        &common,
                        common_xml,
                        common_xml.replace(MODE, &MODE.replace("Any", "Taxi")),
                    ),
                    (
                        &common,
                        common_xml,
                        common_xml.replace(
                            MODE,
                            &MODE
                                .replace(
                                    "UseInInterfaceCompatibilityMode",
                                    "f:UseInInterfaceCompatibilityMode",
                                )
                                .replace(
                                    "<f:UseInInterfaceCompatibilityMode>",
                                    "<f:UseInInterfaceCompatibilityMode xmlns:f=\"urn:foreign\">",
                                ),
                        ),
                    ),
                ]);
            }
            invalid_profiles.extend([
                (
                    &common,
                    common_xml,
                    common_xml.replace("<FormType>Managed", "<FormType>Ordinary"),
                ),
                (
                    &common,
                    common_xml,
                    common_xml.replace("MobilePlatformApplication", "Unknown"),
                ),
                (
                    &form,
                    form_xml,
                    form_xml.replace("xcf/logform", "xcf/other"),
                ),
                (
                    &form,
                    form_xml,
                    format!("{form_xml}{}", " ".repeat(64 * 1024)),
                ),
                (
                    &form,
                    form_xml,
                    form_xml.replace(&format!("version=\"{version}\""), "version=\"2.21\""),
                ),
            ]);
        } else {
            invalid_profiles.extend([
                (
                    &constant,
                    constant_xml,
                    constant_xml.replace("<v8:Type>xs:string", "<v8:Type>xs:decimal"),
                ),
                (
                    &constant,
                    constant_xml,
                    constant_xml.replace(
                        "<DefaultForm/>",
                        "<DefaultForm>CommonForm.Форма</DefaultForm>",
                    ),
                ),
                (
                    &constant,
                    constant_xml,
                    constant_xml.replace("<PasswordMode>false", "<PasswordMode>true"),
                ),
                (
                    &constant,
                    constant_xml,
                    constant_xml.replace("<DataHistory>DontUse", "<DataHistory>Use"),
                ),
            ]);
        }
        for (path, old, changed) in invalid_profiles {
            assert_stock_profile_read_only(
                &mut client,
                &args,
                &body,
                rights.as_str(),
                "View",
                (path, old, &changed),
            );
        }
        let pair = client.request("metadata/roleRights", &args);
        assert_eq!(pair["writable"], true);
        assert_eq!(pair["objects"][0]["kind"], tag);
        let editable: std::collections::BTreeSet<_> = pair["rights"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|row| row["editable"] == true)
            .map(|row| row["name"].as_str().unwrap())
            .collect();
        assert_eq!(editable, allowed.iter().copied().collect());
        let paths = pair["paths"].as_array().unwrap();
        let captured = [&config, target, &role_desc, &body]
            .into_iter()
            .chain(is_form.then_some(&form));
        assert_eq!(paths.len(), if is_form { 5 } else { 4 });
        for expected in captured {
            assert!(paths.iter().any(|entry| {
                std::path::Path::new(entry["value"].as_str().unwrap())
                    .ends_with(expected.strip_prefix(&src).unwrap())
            }));
        }
        args["snapshot"] = pair["snapshot"].clone();
        for right in [
            "Insert",
            "Delete",
            "Use",
            "Write",
            "ReadDataHistory",
            "Output",
        ] {
            args["changes"] = json!([{"name":right,"enabled":true}]);
            assert!(client.response("metadata/roleRightsPreview", &args)["error"].is_object());
        }
        if is_form {
            for right in ["Read", "Update", "Edit"] {
                args["changes"] = json!([{"name":right,"enabled":true}]);
                assert!(client.response("metadata/roleRightsPreview", &args)["error"].is_object());
            }
        } else {
            for (right, needed) in [
                ("Update", json!(["Read"])),
                ("View", json!(["Read"])),
                ("Edit", json!(["Read", "Update", "View"])),
            ] {
                args["changes"] = json!([{"name":right,"enabled":true}]);
                let blocked = client.response("metadata/roleRightsPreview", &args);
                assert_eq!(blocked["error"]["data"]["details"]["missing"], needed);
            }
            let mut inconsistent = [
                json!({"name":"View","enabled":true}),
                json!({"name":"Read","enabled":false}),
            ];
            for _ in 0..2 {
                args["changes"] = json!(inconsistent);
                let blocked = client.response("metadata/roleRightsPreview", &args);
                assert_eq!(
                    blocked["error"]["data"]["details"]["missing"],
                    json!(["Read"])
                );
                inconsistent.reverse();
            }
        }
        args["changes"] = json!(
            allowed
                .iter()
                .map(|name| json!({"name":name,"enabled":true}))
                .collect::<Vec<_>>()
        );
        let plan = client.request("metadata/roleRightsPreview", &args);
        args["outputSnapshot"] = plan["outputSnapshot"].clone();
        let target_xml = if is_form { common_xml } else { constant_xml };
        for (stale_path, stale_text) in
            std::iter::once((target, target_xml)).chain(is_form.then_some((&form, form_xml)))
        {
            fs::write(stale_path, format!("{stale_text}\n")).unwrap();
            assert!(client.response("metadata/roleRightsApply", &args)["error"].is_object());
            assert_eq!(fs::read_to_string(&body).unwrap(), rights);
            fs::write(stale_path, stale_text).unwrap();
        }
        let applied = client.request("metadata/roleRightsApply", &args);
        assert_stock_role_write_only(&applied);
        let updated = fs::read_to_string(&body).unwrap();
        let (left, metadata) = if is_form {
            (
                "<name>Constant.ПробаКонстанты</name>",
                "<name>CommonForm.ПробаОбщейФормы</name>",
            )
        } else {
            (
                "<name>CommonForm.ПробаОбщейФормы</name>",
                "<name>Configuration.Test</name>",
            )
        };
        let unaffected = |text: &str| {
            text.split_once(left)
                .unwrap()
                .1
                .split_once(metadata)
                .unwrap()
                .0
                .to_owned()
        };
        assert_eq!(unaffected(&updated), unaffected(&rights));
        assert!(updated.ends_with("<name>Configuration.Test</name><right><name>Output</name><value>true</value></right></object></Rights>"));
        rights = updated;
        args["generation"] = applied["generation"].clone();
    }
    assert!(rights.contains("<name>ReadDataHistory</name><value>false</value>"));
    assert!(!form.parent().unwrap().join("Form/Module.bsl").exists());
    for (path, original) in [
        (config, config_xml.as_str()),
        (common, common_xml),
        (constant, constant_xml),
        (form, form_xml),
    ] {
        assert_eq!(fs::read_to_string(path).unwrap(), original);
    }
    client.finish();
}

#[test]
fn role_rights_monthly_information_register_requires_the_native_profile() {
    const REGISTER: &str =
        include_str!("../fixtures/role-rights-info-independent-month-2.22/InformationRegister.xml");
    const OBJECT: &str = "ПробаПрав";
    const PERIOD: &str = "<InformationRegisterPeriodicity>Month</InformationRegisterPeriodicity>";
    const FILTER: &str = "<MainFilterOnPeriod>true</MainFilterOnPeriod>";
    const HISTORY: &str = "<DataHistory>DontUse</DataHistory>";
    const CONFIG: &str = r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="2.22"><Configuration uuid="11111111-1111-4111-8111-111111111111"><Properties><Name>Test</Name><CompatibilityMode>Version8_5_4</CompatibilityMode><ConfigurationExtensionCompatibilityMode>Version8_5_4</ConfigurationExtensionCompatibilityMode><InterfaceCompatibilityMode>Taxi</InterfaceCompatibilityMode></Properties><ChildObjects><Role>Operator</Role><InformationRegister>ПробаПрав</InformationRegister></ChildObjects></Configuration></MetaDataObject>"#;
    const ROLE: &str = r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="2.22"><Role uuid="22222222-2222-4222-8222-222222222222"><Properties><Name>Operator</Name></Properties></Role></MetaDataObject>"#;
    const OLD: &str = r#"<Rights xmlns="http://v8.1c.ru/8.2/roles" version="2.22"><setForNewObjects>false</setForNewObjects><object><name>InformationRegister.ПробаПрав</name><right><name>Update</name><value>false</value></right><right><name>ReadDataHistory</name><value>true</value></right></object><object><name>Configuration.Test</name><right><name>Output</name><value>true</value></right></object></Rights>"#;
    let (_stand, root) = stock_role_project();
    fs::write(
        root.join("eska.toml"),
        "[project]\ntype='configuration'\n[build]\nplatform_version='8.5.4.2072'\n",
    )
    .unwrap();
    let src = root.join("src");
    let write = stock_xml_writer(&src);
    let config = write("Configuration.xml", CONFIG);
    let role = write("Roles/Operator.xml", ROLE);
    let descriptor = write("InformationRegisters/ПробаПрав.xml", REGISTER);
    let body = write("Roles/Operator/Ext/Rights.xml", OLD);

    let (mut client, mut args) =
        open_stock_role_session(&root, &format!("information-register:{OBJECT}"));
    assert_monthly_register_profile_rejections(
        &mut client,
        &args,
        (&config, CONFIG),
        (&descriptor, REGISTER),
        (&body, OLD),
        (FILTER, HISTORY),
    );
    let pair = client.request("metadata/roleRights", &args);
    assert_eq!(pair["writable"], true);
    assert_eq!(pair["paths"].as_array().unwrap().len(), 4);
    let edited: std::collections::BTreeSet<_> = pair["rights"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["editable"] == true)
        .map(|row| row["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        edited,
        ["Read", "Update", "View", "Edit"].into_iter().collect()
    );
    args["snapshot"] = pair["snapshot"].clone();
    for right in ["Insert", "Delete", "Write", "ReadDataHistory"] {
        args["changes"] = json!([{"name":right,"enabled":true}]);
        assert!(client.response("metadata/roleRightsPreview", &args)["error"].is_object());
    }
    args["changes"] = json!([{"name":"Read","enabled":true},{"name":"View","enabled":true},{"name":"Edit","enabled":true}]);
    let blocked = client.response("metadata/roleRightsPreview", &args);
    assert_eq!(
        blocked["error"]["data"]["details"]["missing"],
        json!(["Update"])
    );
    assert_eq!(fs::read_to_string(&body).unwrap(), OLD);
    args["changes"] =
        json!(["Read", "View", "Update", "Edit"].map(|name| json!({"name":name,"enabled":true})));
    let plan = client.request("metadata/roleRightsPreview", &args);
    args["outputSnapshot"] = plan["outputSnapshot"].clone();
    let day = REGISTER.replace(PERIOD, &PERIOD.replace("Month", "Day"));
    assert_ne!(day, REGISTER);
    fs::write(&descriptor, day).unwrap();
    assert_eq!(
        client.request("metadata/roleRights", &args)["writable"],
        true
    );
    assert!(client.response("metadata/roleRightsApply", &args)["error"].is_object());
    assert_eq!(fs::read_to_string(&body).unwrap(), OLD);
    fs::write(&descriptor, REGISTER).unwrap();
    let applied = client.request("metadata/roleRightsApply", &args);
    assert_stock_role_write_only(&applied);
    let new = fs::read_to_string(&body).unwrap();
    for name in edited {
        assert!(new.contains(&format!("<name>{name}</name><value>true</value>")));
    }
    let boundary = "<object><name>Configuration.Test";
    assert_eq!(
        new.split_once(boundary).unwrap().1,
        OLD.split_once(boundary).unwrap().1
    );
    assert!(new.contains("<name>ReadDataHistory</name><value>true</value>"));
    for (path, old) in [(config, CONFIG), (role, ROLE), (descriptor, REGISTER)] {
        assert_eq!(fs::read_to_string(path).unwrap(), old);
    }
    client.finish();
}

fn assert_monthly_register_profile_rejections(
    client: &mut Client,
    args: &Value,
    (config, configuration_xml): (&Path, &str),
    (descriptor, register_xml): (&Path, &str),
    (body, initial): (&Path, &str),
    (filter, history): (&str, &str),
) {
    for (path, old, changed) in [
        (descriptor, register_xml, register_xml.replace(filter, "")),
        (
            descriptor,
            register_xml,
            register_xml.replace(filter, &filter.replace("true", "false")),
        ),
        (
            descriptor,
            register_xml,
            register_xml.replace(filter, &format!("{filter}{filter}")),
        ),
        (
            descriptor,
            register_xml,
            register_xml.replace(
                filter,
                &filter.replace(
                    "<MainFilterOnPeriod>",
                    "<MainFilterOnPeriod xmlns='urn:unknown'>",
                ),
            ),
        ),
        (
            descriptor,
            register_xml,
            register_xml.replace(history, &history.replace("DontUse", "Use")),
        ),
        (
            descriptor,
            register_xml,
            register_xml.replace("<WriteMode>Independent", "<WriteMode>RecorderSubordinate"),
        ),
        (
            descriptor,
            register_xml,
            register_xml.replace(
                "<UpdateDataHistoryImmediatelyAfterWrite>false",
                "<UpdateDataHistoryImmediatelyAfterWrite>true",
            ),
        ),
        (
            descriptor,
            register_xml,
            register_xml.replace(
                "<ExecuteAfterWriteDataHistoryVersionProcessing>false",
                "<ExecuteAfterWriteDataHistoryVersionProcessing>true",
            ),
        ),
        (
            config,
            configuration_xml,
            configuration_xml.replace(
                "<ConfigurationExtensionCompatibilityMode>Version8_5_4",
                "<ConfigurationExtensionCompatibilityMode>Version8_3_27",
            ),
        ),
        (
            config,
            configuration_xml,
            configuration_xml.replace(
                "<InterfaceCompatibilityMode>Taxi",
                "<InterfaceCompatibilityMode>Version8_2",
            ),
        ),
        (
            body,
            initial,
            initial.replace("<setForNewObjects>false", "<setForNewObjects>true"),
        ),
    ] {
        assert_stock_profile_read_only(client, args, body, initial, "Read", (path, old, &changed));
    }
}

#[test]
fn role_rights_external_source_only_edits_use_on_empty_native_root() {
    check_external_source_rights(
        "2.20",
        "8.3.27.2342",
        "Version8_3_27",
        include_str!("../fixtures/role-rights-external-root-2.20/Remote.xml"),
    );
}

#[test]
fn role_rights_external_source_854_only_edits_use_on_empty_native_root() {
    check_external_source_rights(
        "2.22",
        "8.5.4.2072",
        "Version8_5_4",
        include_str!("../fixtures/role-rights-external-root-2.22/Remote.xml"),
    );
}

// Check both granting and explicitly clearing without changing neighboring declarations.
fn apply_stock_role_roundtrip(
    client: &mut Client,
    args: &mut Value,
    body: &Path,
    old_rights: &str,
    name: &str,
    added: &str,
) -> String {
    let granted = client.request("metadata/roleRightsApply", args);
    assert_stock_role_write_only(&granted);
    assert_eq!(
        fs::read_to_string(body).unwrap(),
        old_rights.replace("</Rights>", &format!("{added}</Rights>"))
    );
    args["generation"] = granted["generation"].clone();
    args["snapshot"] = client.request("metadata/roleRights", args)["snapshot"].clone();
    args["changes"] = json!([{"name":name,"enabled":false}]);
    let plan = client.request("metadata/roleRightsPreview", args);
    args["outputSnapshot"] = plan["outputSnapshot"].clone();
    client.request("metadata/roleRightsApply", args);
    let cleared = old_rights.replace(
        "</Rights>",
        &format!("{}</Rights>", added.replace("<value>true", "<value>false")),
    );
    assert_eq!(fs::read_to_string(body).unwrap(), cleared);
    cleared
}

fn stock_single_right_snapshot(
    client: &mut Client,
    args: &Value,
    name: &str,
    require_absent: bool,
) -> Value {
    let pair = client.request("metadata/roleRights", args);
    assert_eq!(pair["writable"], true);
    assert_eq!(pair["paths"].as_array().unwrap().len(), 4);
    let rows = pair["rights"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["name"], name);
    assert_eq!(rows[0]["editable"], true);
    if require_absent {
        assert_eq!(rows[0]["declared"], false);
    }
    pair["snapshot"].clone()
}

fn check_external_source_rights(version: &str, build: &str, compatibility: &str, source_xml: &str) {
    let config_xml = format!(
        r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="{version}"><Configuration uuid="11111111-1111-4111-8111-111111111111"><Properties><Name>Test</Name><CompatibilityMode>{compatibility}</CompatibilityMode><ConfigurationExtensionCompatibilityMode>{compatibility}</ConfigurationExtensionCompatibilityMode><InterfaceCompatibilityMode>Taxi</InterfaceCompatibilityMode></Properties><ChildObjects><Role>Operator</Role><ExternalDataSource>Remote</ExternalDataSource></ChildObjects></Configuration></MetaDataObject>"#
    );
    let role_xml = format!(
        r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="{version}"><Role uuid="22222222-2222-4222-8222-222222222222"><Properties><Name>Operator</Name></Properties></Role></MetaDataObject>"#
    );
    let old_rights = format!(
        r#"<Rights xmlns="http://v8.1c.ru/8.2/roles" version="{version}"><setForNewObjects>false</setForNewObjects><object><name>Configuration.Test</name><right><name>Output</name><value>true</value></right></object><object><name>Catalog.Other</name><right><name>Read</name><value>true</value></right></object></Rights>"#
    );
    let (_stand, root) = stock_role_project();
    fs::write(
        root.join("eska.toml"),
        format!("[project]\ntype='configuration'\n[build]\nplatform_version='{build}'\n"),
    )
    .unwrap();
    let src = root.join("src");
    let write = stock_xml_writer(&src);
    let config = write("Configuration.xml", config_xml.as_str());
    let role = write("Roles/Operator.xml", role_xml.as_str());
    let source = write("ExternalDataSources/Remote.xml", source_xml);
    let body = write("Roles/Operator/Ext/Rights.xml", old_rights.as_str());

    let (mut client, mut args) = open_stock_role_session(&root, "external-data-source:Remote");
    let mut directory_args = args.clone();
    directory_args.as_object_mut().unwrap().remove("objectId");
    let directory = client.request("metadata/roleRights", &directory_args);
    assert!(
        directory["objects"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["id"] == "external-data-source:Remote"
                && entry["kind"] == "ExternalDataSource"
                && entry["scope"] == "object")
    );
    let mut nested = args.clone();
    nested["objectId"] = json!("external-data-source:Remote/external-data-table:Nested");
    assert!(client.response("metadata/roleRights", &nested)["error"].is_object());
    assert_stock_source_profile_rejections(
        &mut client,
        &args,
        (&config, &config_xml),
        (&source, source_xml),
        (&body, &old_rights),
        version,
        compatibility,
    );
    args["snapshot"] = stock_single_right_snapshot(&mut client, &args, "Use", true);
    for right in ["Read", "View", "Edit", "Write", "Output"] {
        args["changes"] = json!([{"name":right,"enabled":true}]);
        assert!(client.response("metadata/roleRightsPreview", &args)["error"].is_object());
    }
    args["changes"] = json!([{"name":"Use","enabled":true}]);
    let plan = client.request("metadata/roleRightsPreview", &args);
    args["outputSnapshot"] = plan["outputSnapshot"].clone();
    let source_dir = source.with_extension("");
    fs::create_dir(&source_dir).unwrap();
    assert_eq!(
        client.request("metadata/roleRights", &args)["writable"],
        false
    );
    assert!(client.response("metadata/roleRightsApply", &args)["error"].is_object());
    assert_eq!(fs::read_to_string(&body).unwrap(), old_rights.as_str());
    fs::remove_dir(&source_dir).unwrap();
    fs::write(&source, format!("{source_xml}\n")).unwrap();
    assert!(client.response("metadata/roleRightsApply", &args)["error"].is_object());
    assert_eq!(fs::read_to_string(&body).unwrap(), old_rights.as_str());
    fs::write(&source, source_xml).unwrap();
    apply_stock_role_roundtrip(
        &mut client,
        &mut args,
        &body,
        &old_rights,
        "Use",
        "<object><name>ExternalDataSource.Remote</name><right><name>Use</name><value>true</value></right></object>",
    );
    for (path, old) in [
        (config, config_xml.as_str()),
        (role, role_xml.as_str()),
        (source, source_xml),
    ] {
        assert_eq!(fs::read_to_string(path).unwrap(), old);
    }
    assert!(!source_dir.exists());
    client.finish();
}

fn assert_stock_source_profile_rejections(
    client: &mut Client,
    args: &Value,
    (config, config_xml): (&Path, &str),
    (source, source_xml): (&Path, &str),
    (body, initial): (&Path, &str),
    version: &str,
    compatibility: &str,
) {
    for (path, old, changed) in [
        (
            source,
            source_xml,
            source_xml.replace(
                "<ChildObjects/>",
                "<ChildObjects><Table>Nested</Table></ChildObjects>",
            ),
        ),
        (
            source,
            source_xml,
            source_xml.replace("<ChildObjects/>", "<ChildObjects/><ChildObjects/>"),
        ),
        (
            source,
            source_xml,
            source_xml.replace("<Comment/>", "<ConnectionString/>"),
        ),
        (
            source,
            source_xml,
            source_xml.replace("<Comment/>", "<Other xmlns='urn:unknown'/>"),
        ),
        (
            source,
            source_xml,
            source_xml.replace(
                "<DataLockControlMode>Automatic",
                "<DataLockControlMode>Managed",
            ),
        ),
        (
            config,
            config_xml,
            config_xml.replace(
                &format!("<ConfigurationExtensionCompatibilityMode>{compatibility}"),
                "<ConfigurationExtensionCompatibilityMode>DontUse",
            ),
        ),
        (
            config,
            config_xml,
            config_xml.replace(
                "<InterfaceCompatibilityMode>Taxi",
                "<InterfaceCompatibilityMode>Version8_2",
            ),
        ),
        (
            body,
            initial,
            initial.replace("<setForNewObjects>false", "<setForNewObjects>true"),
        ),
    ] {
        assert_stock_profile_read_only(client, args, body, initial, "Use", (path, old, &changed));
    }
    let mixed = source_xml.replace(&format!("version=\"{version}\""), "version=\"2.21\"");
    assert_ne!(mixed, source_xml);
    fs::write(source, mixed).unwrap();
    assert!(client.response("metadata/roleRights", args)["error"].is_object());
    assert_eq!(fs::read_to_string(body).unwrap(), initial);
    fs::write(source, source_xml).unwrap();
}

#[test]
fn role_rights_common_command_only_edits_view_in_the_native_8327_scope() {
    check_common_command_rights(
        "2.20",
        "8.3.27.2342",
        "Version8_3_27",
        include_str!("../fixtures/role-rights-common-command-2.20/ProbeCommand.xml"),
    );
}

#[test]
fn role_rights_common_command_only_edits_view_in_the_native_854_scope() {
    check_common_command_rights(
        "2.22",
        "8.5.4.2072",
        "Version8_5_4",
        include_str!("../fixtures/role-rights-common-command-2.22/ProbeCommand.xml"),
    );
}

fn assert_stock_mixed_role_session_refuses(
    root: &Path,
    init: &Value,
    open_args: &Value,
    identity: impl Fn(&Value) -> Value,
    body: &Path,
    cleared: &str,
) {
    let mut mixed = Client::new(root, "ru");
    mixed.request("initialize", init);
    let open = mixed.request("workspace/open", open_args);
    assert!(mixed.response("metadata/roleRights", &identity(&open))["error"].is_object());
    assert_eq!(fs::read_to_string(body).unwrap(), cleared);
    mixed.finish();
}

fn check_common_command_rights(version: &str, build: &str, compatibility: &str, command_xml: &str) {
    let config_xml = format!(
        r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="{version}"><Configuration uuid="11111111-1111-4111-8111-111111111111"><Properties><Name>Test</Name><CompatibilityMode>{compatibility}</CompatibilityMode><ConfigurationExtensionCompatibilityMode>{compatibility}</ConfigurationExtensionCompatibilityMode><InterfaceCompatibilityMode>Taxi</InterfaceCompatibilityMode></Properties><ChildObjects><Role>Operator</Role><CommonCommand>ProbeCommand</CommonCommand></ChildObjects></Configuration></MetaDataObject>"#
    );
    let role_xml = format!(
        r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="{version}"><Role uuid="22222222-2222-4222-8222-222222222222"><Properties><Name>Operator</Name></Properties></Role></MetaDataObject>"#
    );
    let old_rights = format!(
        r#"<Rights xmlns="http://v8.1c.ru/8.2/roles" version="{version}"><setForNewObjects>false</setForNewObjects><object><name>Configuration.Test</name><right><name>Output</name><value>true</value></right></object><object><name>CommonForm.Other</name><right><name>View</name><value>true</value></right></object></Rights>"#
    );
    let (_stand, root) = stock_role_project();
    let settings = root.join("eska.toml");
    let src = root.join("src");
    let write = stock_xml_writer(&src);
    fs::write(
        &settings,
        format!("[project]\ntype='configuration'\n[build]\nplatform_version='{build}'\n"),
    )
    .unwrap();
    let config = write("Configuration.xml", config_xml.as_str());
    let role = write("Roles/Operator.xml", role_xml.as_str());
    let command = write("CommonCommands/ProbeCommand.xml", command_xml);
    let module = write(
        "CommonCommands/ProbeCommand/Ext/CommandModule.bsl",
        "// Не исполняется\n",
    );
    let body = write("Roles/Operator/Ext/Rights.xml", old_rights.as_str());

    let mut client = Client::new(&root, "ru");
    let init = json!({"apiVersion":{"major":1,"minor":116},"client":{"name":"roles","version":"1"},"allowPropertyEdits":true});
    client.request("initialize", &init);
    let open_args = json!({"start":{"value":root,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false});
    let open = client.request("workspace/open", &open_args);
    let identity = |open: &serde_json::Value| {
        let p = &open["projects"][0];
        json!({"sessionId":open["sessionId"],"projectId":p["projectId"],"generation":p["generation"],
            "objectId":"common-command:ProbeCommand","roleId":"role:Operator"})
    };
    let mut args = identity(&open);
    let mut directory_args = args.clone();
    directory_args.as_object_mut().unwrap().remove("objectId");
    let directory = client.request("metadata/roleRights", &directory_args);
    assert!(
        directory["objects"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["id"] == "common-command:ProbeCommand"
                && entry["kind"] == "CommonCommand"
                && entry["scope"] == "object")
    );
    let mut nested = args.clone();
    nested["objectId"] = json!("catalog:Other/command:ProbeCommand");
    assert!(client.response("metadata/roleRights", &nested)["error"].is_object());
    assert_stock_command_profile_rejections(
        &mut client,
        &args,
        (&config, &config_xml),
        (&command, command_xml),
        (&body, &old_rights),
        compatibility,
    );
    args["snapshot"] = stock_single_right_snapshot(&mut client, &args, "View", false);
    for right in ["Use", "Read", "Execute", "Output"] {
        args["changes"] = json!([{"name":right,"enabled":true}]);
        assert!(client.response("metadata/roleRightsPreview", &args)["error"].is_object());
    }
    args["changes"] = json!([{"name":"View","enabled":true}]);
    let plan = client.request("metadata/roleRightsPreview", &args);
    args["outputSnapshot"] = plan["outputSnapshot"].clone();
    fs::write(&command, format!("{command_xml}\n")).unwrap();
    assert!(client.response("metadata/roleRightsApply", &args)["error"].is_object());
    assert_eq!(fs::read_to_string(&body).unwrap(), old_rights.as_str());
    fs::write(&command, command_xml).unwrap();

    let module_text = "// Изменение модуля не относится к сохранению прав\n";
    fs::write(&module, module_text).unwrap();
    let cleared = apply_stock_role_roundtrip(
        &mut client,
        &mut args,
        &body,
        &old_rights,
        "View",
        "<object><name>CommonCommand.ProbeCommand</name><right><name>View</name><value>true</value></right></object>",
    );
    for (path, old) in [
        (&config, config_xml.as_str()),
        (&role, role_xml.as_str()),
        (&command, command_xml),
        (&module, module_text),
    ] {
        assert_eq!(fs::read_to_string(path).unwrap(), old);
    }
    client.finish();

    fs::write(
        &command,
        command_xml.replace(&format!("version=\"{version}\""), "version=\"2.21\""),
    )
    .unwrap();
    assert_stock_mixed_role_session_refuses(&root, &init, &open_args, identity, &body, &cleared);
}

fn assert_stock_command_profile_rejections(
    client: &mut Client,
    args: &Value,
    (config, config_xml): (&Path, &str),
    (command, command_xml): (&Path, &str),
    (body, initial): (&Path, &str),
    compatibility: &str,
) {
    for (path, old, changed) in [
        (
            command,
            command_xml,
            command_xml.replace(
                "<CommandParameterType/>",
                "<CommandParameterType>String</CommandParameterType>",
            ),
        ),
        (
            command,
            command_xml,
            command_xml.replace(
                "<CommandParameterType/>",
                "<CommandParameterType/><CommandParameterType/>",
            ),
        ),
        (
            command,
            command_xml,
            command_xml.replace(
                "<Group>FormCommandBarImportant",
                "<Group>NavigationPanelImportant",
            ),
        ),
        (
            command,
            command_xml,
            command_xml.replace("<Representation>Auto", "<Representation>Picture"),
        ),
        (
            command,
            command_xml,
            command_xml.replace("<ModifiesData>false", "<ModifiesData>true"),
        ),
        (
            command,
            command_xml,
            command_xml.replace(
                "<ParameterUseMode>Single",
                "<ParameterUseMode xmlns='urn:unknown'>Single",
            ),
        ),
        (
            config,
            config_xml,
            config_xml.replace(
                &format!("<CompatibilityMode>{compatibility}"),
                "<CompatibilityMode>DontUse",
            ),
        ),
        (
            config,
            config_xml,
            config_xml.replace(
                &format!("<ConfigurationExtensionCompatibilityMode>{compatibility}"),
                "<ConfigurationExtensionCompatibilityMode>DontUse",
            ),
        ),
        (
            config,
            config_xml,
            config_xml.replace(
                "<InterfaceCompatibilityMode>Taxi",
                "<InterfaceCompatibilityMode>Version8_2",
            ),
        ),
        (
            body,
            initial,
            initial.replace("<setForNewObjects>false", "<setForNewObjects>true"),
        ),
    ] {
        assert_stock_profile_read_only(client, args, body, initial, "View", (path, old, &changed));
    }
    fs::write(command, format!("{command_xml}{}", " ".repeat(64 * 1024))).unwrap();
    assert!(client.response("metadata/roleRights", args)["error"].is_object());
    fs::write(command, command_xml).unwrap();
}

#[test]
fn role_rights_catalog_input_by_string_requires_the_native_8327_profile() {
    check_catalog_input_by_string(
        "2.20",
        "8.3.27.2342",
        "Version8_3_27",
        include_str!("../fixtures/role-rights-catalog-input-string-2.20/Клиенты.xml"),
    );
}

#[test]
fn role_rights_catalog_input_by_string_requires_the_native_854_profile() {
    check_catalog_input_by_string(
        "2.22",
        "8.5.4.2072",
        "Version8_5_4",
        include_str!("../fixtures/role-rights-catalog-input-string-2.22/Клиенты.xml"),
    );
}

#[expect(
    clippy::too_many_lines,
    reason = "the fallback profiles preserve their existing declarations and then the original role is restored for the exact apply and undo proof"
)]
fn check_catalog_input_by_string(
    version: &str,
    build: &str,
    compatibility: &str,
    catalog_xml: &str,
) {
    const DEFAULT_OFF: &str = "<setForNewObjects>false</setForNewObjects>";
    let config_xml = format!(
        r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="{version}"><Configuration uuid="11111111-1111-4111-8111-111111111111"><Properties><Name>Test</Name><CompatibilityMode>{compatibility}</CompatibilityMode><ConfigurationExtensionCompatibilityMode>{compatibility}</ConfigurationExtensionCompatibilityMode><InterfaceCompatibilityMode>Taxi</InterfaceCompatibilityMode></Properties><ChildObjects><Role>Operator</Role><Catalog>Клиенты</Catalog><Document>Other</Document></ChildObjects></Configuration></MetaDataObject>"#
    );
    let role_xml = format!(
        r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="{version}"><Role uuid="22222222-2222-4222-8222-222222222222"><Properties><Name>Operator</Name></Properties></Role></MetaDataObject>"#
    );
    let document_xml = format!(
        r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="{version}"><Document uuid="33333333-3333-4333-8333-333333333333"><Properties><Name>Other</Name><Posting>Allow</Posting><RealTimePosting>Deny</RealTimePosting></Properties></Document></MetaDataObject>"#
    );
    let old_rights = format!(
        r#"<Rights xmlns="http://v8.1c.ru/8.2/roles" version="{version}"><setForNewObjects>false</setForNewObjects><object><name>Catalog.Клиенты</name><right><name>InputByString</name><value>false</value></right></object><object><name>Document.Other</name><right><name>InputByString</name><value>false</value></right></object><object><name>Configuration.Test</name><right><name>Output</name><value>true</value></right></object></Rights>"#
    );
    let (_stand, root) = stock_role_project();
    let settings = root.join("eska.toml");
    let src = root.join("src");
    let write = stock_xml_writer(&src);
    fs::write(
        &settings,
        format!("[project]\ntype='configuration'\n[build]\nplatform_version='{build}'\n"),
    )
    .unwrap();
    let config = write("Configuration.xml", config_xml.as_str());
    let role = write("Roles/Operator.xml", role_xml.as_str());
    let catalog = write("Catalogs/Клиенты.xml", catalog_xml);
    let document = write("Documents/Other.xml", document_xml.as_str());
    let body = write("Roles/Operator/Ext/Rights.xml", old_rights.as_str());

    let mut client = Client::new(&root, "ru");
    let init = json!({"apiVersion":{"major":1,"minor":116},"client":{"name":"roles","version":"1"},"allowPropertyEdits":true});
    let open_args = json!({"start":{"value":root,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false});
    client.request("initialize", &init);
    let open = client.request("workspace/open", &open_args);
    let identity = |open: &serde_json::Value| {
        let p = &open["projects"][0];
        json!({"sessionId":open["sessionId"],"projectId":p["projectId"],"generation":p["generation"],
            "objectId":"catalog:Клиенты","roleId":"role:Operator"})
    };
    let mut args = identity(&open);
    let view = |state: &serde_json::Value, name: &str| {
        state["rights"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["name"] == name)
            .unwrap()["editable"]
            .clone()
    };
    let mut doc_args = args.clone();
    doc_args["objectId"] = json!("document:Other");
    let doc_pair = client.request("metadata/roleRights", &doc_args);
    assert_eq!(view(&doc_pair, "InputByString"), false);
    assert_eq!(view(&doc_pair, "Posting"), true);
    for (path, old, changed, deletion_editable) in [
        (
            &catalog,
            catalog_xml,
            catalog_xml.replace("StandardAttribute.Description", "StandardAttribute.Code"),
            true,
        ),
        (
            &catalog,
            catalog_xml,
            catalog_xml.replace(
                "Catalog.Клиенты.StandardAttribute.Code",
                "Catalog.Other.StandardAttribute.Code",
            ),
            true,
        ),
        (
            &catalog,
            catalog_xml,
            catalog_xml.replace("<xr:Field>", "<xr:Field xmlns:xr='urn:unknown'>"),
            true,
        ),
        (
            &catalog,
            catalog_xml,
            catalog_xml.replace("OnInputByString>Begin", "OnInputByString>AnyPart"),
            true,
        ),
        (
            &catalog,
            catalog_xml,
            catalog_xml.replace("OnInputByString>DontUse", "OnInputByString>Use"),
            true,
        ),
        (
            &catalog,
            catalog_xml,
            catalog_xml.replace("OnInputByString>Directly", "OnInputByString>Background"),
            true,
        ),
        (
            &catalog,
            catalog_xml,
            format!("{catalog_xml}{}", " ".repeat(64 * 1024)),
            true,
        ),
        (
            &config,
            config_xml.as_str(),
            config_xml.replace(
                &format!("<CompatibilityMode>{compatibility}"),
                "<CompatibilityMode>DontUse",
            ),
            false,
        ),
        (
            &config,
            config_xml.as_str(),
            config_xml.replace(
                &format!("<ConfigurationExtensionCompatibilityMode>{compatibility}"),
                "<ConfigurationExtensionCompatibilityMode>DontUse",
            ),
            version == "2.20",
        ),
        (
            &config,
            config_xml.as_str(),
            config_xml.replace(
                "<InterfaceCompatibilityMode>Taxi",
                "<InterfaceCompatibilityMode>Version8_2",
            ),
            version == "2.20",
        ),
        (
            &body,
            old_rights.as_str(),
            old_rights.replace("<setForNewObjects>false", "<setForNewObjects>true"),
            false,
        ),
    ] {
        assert_ne!(old, changed);
        fs::write(path, &changed).unwrap();
        let state = client.request("metadata/roleRights", &args);
        assert_eq!(view(&state, "InputByString"), false);
        assert_eq!(
            state["rights"]
                .as_array()
                .unwrap()
                .iter()
                .any(|row| row["name"] == "Delete" && row["editable"] == true),
            deletion_editable
        );
        let mut attempt = args.clone();
        attempt["snapshot"] = state["snapshot"].clone();
        attempt["changes"] = json!([{"name":"InputByString","enabled":true}]);
        assert!(client.response("metadata/roleRightsPreview", &attempt)["error"].is_object());
        assert_eq!(
            fs::read_to_string(&body).unwrap(),
            if path == &body {
                changed.as_str()
            } else {
                old_rights.as_str()
            }
        );
        fs::write(path, old).unwrap();
    }

    let with_legacy = old_rights.replacen(
        "<name>Catalog.Клиенты</name>",
        "<name>Catalog.Клиенты</name><right><name>Read</name><value>true</value></right>",
        1,
    );
    for malformed in [
        r#"<setForNewObjects audit="synthetic">false</setForNewObjects>"#,
        r#"<setForNewObjects>false</setForNewObjects><x:setForNewObjects xmlns:x="urn:foreign">true</x:setForNewObjects>"#,
        r#"<x:setForNewObjects xmlns:x="urn:foreign">false</x:setForNewObjects>"#,
        "",
    ] {
        let changed = with_legacy.replace(DEFAULT_OFF, malformed);
        fs::write(&body, &changed).unwrap();
        let state = client.request("metadata/roleRights", &args);
        assert_eq!(view(&state, "InputByString"), false);
        assert_eq!(view(&state, "Read"), true);
        assert!(
            state["rights"]
                .as_array()
                .unwrap()
                .iter()
                .all(|row| row["name"] != "View")
        );
        let mut attempt = args.clone();
        attempt["snapshot"] = state["snapshot"].clone();
        attempt["changes"] = json!([{"name":"View","enabled":true}]);
        assert!(client.response("metadata/roleRightsPreview", &attempt)["error"].is_object());
        attempt["changes"] = json!([{"name":"InputByString","enabled":true}]);
        assert!(client.response("metadata/roleRightsPreview", &attempt)["error"].is_object());
        assert_eq!(fs::read_to_string(&body).unwrap(), changed);
        // Existing legacy Read can still be previewed; this is not a new grant.
        attempt["changes"] = json!([{"name":"Read","enabled":false}]);
        let unchanged = client.request("metadata/roleRightsPreview", &attempt);
        assert_eq!(unchanged["changed"], true);
        assert_eq!(fs::read_to_string(&body).unwrap(), changed);
    }
    for malformed in [
        "<setForNewObjects>false</setForNewObjects><setForNewObjects>true</setForNewObjects>",
        "<setForNewObjects><child/>false</setForNewObjects>",
    ] {
        let changed = old_rights.replace(DEFAULT_OFF, malformed);
        fs::write(&body, &changed).unwrap();
        assert!(client.response("metadata/roleRights", &args)["error"].is_object());
        assert_eq!(fs::read_to_string(&body).unwrap(), changed);
    }
    fs::write(&body, &old_rights).unwrap();
    let pair = client.request("metadata/roleRights", &args);
    assert_eq!(pair["paths"].as_array().unwrap().len(), 4);
    assert_eq!(view(&pair, "InputByString"), true);
    args["snapshot"] = pair["snapshot"].clone();
    args["changes"] = json!([{"name":"InputByString","enabled":true}]);
    let reject = client.response("metadata/roleRightsPreview", &args);
    assert_eq!(
        reject["error"]["data"]["details"]["missing"],
        json!(["Read", "View"])
    );
    for prerequisite in ["Read", "View"] {
        let enabled_other = if prerequisite == "Read" {
            "View"
        } else {
            "Read"
        };
        let mut changes = [
            json!({"name":"InputByString","enabled":true}),
            json!({"name":prerequisite,"enabled":false}),
            json!({"name":enabled_other,"enabled":true}),
        ];
        for _ in 0..2 {
            args["changes"] = json!(changes);
            assert!(client.response("metadata/roleRightsPreview", &args)["error"].is_object());
            changes.reverse();
        }
    }
    assert_eq!(fs::read_to_string(&body).unwrap(), old_rights.as_str());
    args["changes"] =
        json!(["Read", "View", "InputByString"].map(|name| json!({"name":name,"enabled":true})));
    let plan = client.request("metadata/roleRightsPreview", &args);
    args["outputSnapshot"] = plan["outputSnapshot"].clone();
    let malformed = old_rights.replace(
        DEFAULT_OFF,
        r#"<setForNewObjects audit="synthetic">false</setForNewObjects>"#,
    );
    fs::write(&body, &malformed).unwrap();
    assert!(client.response("metadata/roleRightsApply", &args)["error"].is_object());
    assert_eq!(fs::read_to_string(&body).unwrap(), malformed);
    fs::write(&body, &old_rights).unwrap();
    fs::write(&catalog, format!("{catalog_xml}\n")).unwrap();
    assert!(client.response("metadata/roleRightsApply", &args)["error"].is_object());
    assert_eq!(fs::read_to_string(&body).unwrap(), old_rights.as_str());
    fs::write(&catalog, catalog_xml).unwrap();
    let granted = client.request("metadata/roleRightsApply", &args);
    assert_stock_role_write_only(&granted);
    let updated = fs::read_to_string(&body).unwrap();
    let marker = "<object><name>Document.Other";
    assert_eq!(
        updated.split_once(marker).unwrap().1,
        old_rights.split_once(marker).unwrap().1
    );
    args["generation"] = granted["generation"].clone();
    args["snapshot"] = client.request("metadata/roleRights", &args)["snapshot"].clone();
    for changes in [
        json!([{"name":"View","enabled":false}]),
        json!([{"name":"Read","enabled":false},{"name":"View","enabled":false}]),
    ] {
        args["changes"] = changes;
        let blocked = client.response("metadata/roleRightsPreview", &args);
        assert_eq!(
            blocked["error"]["data"]["details"]["right"],
            "InputByString"
        );
    }
    assert_eq!(fs::read_to_string(&body).unwrap(), updated);
    for (path, old) in [
        (&config, config_xml.as_str()),
        (&role, role_xml.as_str()),
        (&catalog, catalog_xml),
        (&document, document_xml.as_str()),
    ] {
        assert_eq!(fs::read_to_string(path).unwrap(), old);
    }
    args["changes"] = json!([{"name":"InputByString","enabled":false}]);
    let plan = client.request("metadata/roleRightsPreview", &args);
    args["outputSnapshot"] = plan["outputSnapshot"].clone();
    client.request("metadata/roleRightsApply", &args);
    let cleared = updated.replacen(
        "<name>InputByString</name><value>true",
        "<name>InputByString</name><value>false",
        1,
    );
    assert_ne!(cleared, updated);
    assert_eq!(fs::read_to_string(&body).unwrap(), cleared);
    client.finish();

    fs::write(
        &catalog,
        catalog_xml.replace(&format!("version=\"{version}\""), "version=\"2.21\""),
    )
    .unwrap();
    assert_stock_mixed_role_session_refuses(&root, &init, &open_args, identity, &body, &cleared);
}

#[test]
fn role_rights_document_input_by_string_preserves_the_native_posting_profile() {
    check_document_input_by_string(
        "2.20",
        "8.3.27.2342",
        "Version8_3_27",
        "Заявка",
        include_str!("../fixtures/role-rights-document-input-string-2.20/Заявка.xml"),
    );
}

#[test]
fn role_rights_document_input_by_string_854_preserves_the_native_posting_profile() {
    check_document_input_by_string(
        "2.22",
        "8.5.4.2072",
        "Version8_5_4",
        "ПробаОбычногоПроведения",
        include_str!(
            "../fixtures/role-rights-document-input-string-2.22/ПробаОбычногоПроведения.xml"
        ),
    );
}

struct NativeRoleProfile {
    _stand: support::TestDir,
    root: std::path::PathBuf,
    config: std::path::PathBuf,
    config_xml: String,
    role: std::path::PathBuf,
    role_xml: String,
    body: std::path::PathBuf,
    old_rights: String,
}

type DeniedProfile<'a> = (&'a Path, &'a str, String, bool);

impl NativeRoleProfile {
    fn new(
        version: &str,
        build: &str,
        compatibility: &str,
        registered: &str,
        old_rights: String,
    ) -> Self {
        let config_xml = format!(
            r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="{version}"><Configuration uuid="11111111-1111-4111-8111-111111111111"><Properties><Name>Test</Name><CompatibilityMode>{compatibility}</CompatibilityMode><ConfigurationExtensionCompatibilityMode>{compatibility}</ConfigurationExtensionCompatibilityMode><InterfaceCompatibilityMode>Taxi</InterfaceCompatibilityMode></Properties><ChildObjects><Role>Operator</Role>{registered}</ChildObjects></Configuration></MetaDataObject>"#
        );
        let role_xml = format!(
            r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="{version}"><Role uuid="22222222-2222-4222-8222-222222222222"><Properties><Name>Operator</Name></Properties></Role></MetaDataObject>"#
        );
        let stand = support::TestDir::new();
        let root = stand.0.join("rights");
        create::create(&root, &ProjectConfig::new(ProjectType::Configuration)).unwrap();
        fs::write(
            root.join("eska.toml"),
            format!("[project]\ntype='configuration'\n[build]\nplatform_version='{build}'\n"),
        )
        .unwrap();
        let config = write_role_profile_file(&root, "Configuration.xml", &config_xml);
        let role = write_role_profile_file(&root, "Roles/Operator.xml", &role_xml);
        let body = root.join("src/Roles/Operator/Ext/Rights.xml");
        Self {
            _stand: stand,
            root,
            config,
            config_xml,
            role,
            role_xml,
            body,
            old_rights,
        }
    }

    fn open(&self, object_id: &str) -> (Client, Value) {
        let mut client = Client::new(&self.root, "ru");
        client.request(
            "initialize",
            &json!({"apiVersion":{"major":1,"minor":116},"client":{"name":"roles","version":"1"},"allowPropertyEdits":true}),
        );
        let open = client.request(
            "workspace/open",
            &json!({"start":{"value":self.root,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}),
        );
        let p = &open["projects"][0];
        let args = json!({"sessionId":open["sessionId"],"projectId":p["projectId"],"generation":p["generation"],
            "objectId":object_id,"roleId":"role:Operator"});
        (client, args)
    }

    fn write_rights(&self) {
        write_role_profile_file(
            &self.root,
            "Roles/Operator/Ext/Rights.xml",
            &self.old_rights,
        );
    }

    fn deny_config_profiles(&self, version: &str, compatibility: &str) -> [DeniedProfile<'_>; 4] {
        let config = self.config.as_path();
        let xml = self.config_xml.as_str();
        let rights = self.old_rights.as_str();
        [
            (
                config,
                xml,
                xml.replace(
                    &format!("<CompatibilityMode>{compatibility}"),
                    "<CompatibilityMode>DontUse",
                ),
                false,
            ),
            (
                config,
                xml,
                xml.replace(
                    &format!("<ConfigurationExtensionCompatibilityMode>{compatibility}"),
                    "<ConfigurationExtensionCompatibilityMode>DontUse",
                ),
                version == "2.20",
            ),
            (
                config,
                xml,
                xml.replace(
                    "<InterfaceCompatibilityMode>Taxi",
                    "<InterfaceCompatibilityMode>Version8_2",
                ),
                version == "2.20",
            ),
            (
                self.body.as_path(),
                rights,
                rights.replace("<setForNewObjects>false", "<setForNewObjects>true"),
                false,
            ),
        ]
    }

    fn assert_descriptors(&self, descriptors: &[(&Path, &str)]) {
        for &(path, old) in [
            (self.config.as_path(), self.config_xml.as_str()),
            (self.role.as_path(), self.role_xml.as_str()),
        ]
        .iter()
        .chain(descriptors)
        {
            assert_eq!(fs::read_to_string(path).unwrap(), old);
        }
    }

    fn assert_mixed_version_denied(
        &self,
        (path, xml, version): (&Path, &str, &str),
        object_id: &str,
        expected_rights: &str,
    ) {
        fs::write(
            path,
            xml.replace(&format!("version=\"{version}\""), "version=\"2.21\""),
        )
        .unwrap();
        let (mut client, args) = self.open(object_id);
        assert!(client.response("metadata/roleRights", &args)["error"].is_object());
        assert_eq!(fs::read_to_string(&self.body).unwrap(), expected_rights);
        client.finish();
    }
}

fn write_role_profile_file(root: &Path, path: &str, data: &str) -> std::path::PathBuf {
    let path = root.join("src").join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, data).unwrap();
    path
}

fn assert_denied_native_profiles<'a>(
    fixture: &NativeRoleProfile,
    client: &mut Client,
    args: &Value,
    target_right: &str,
    cases: impl IntoIterator<Item = DeniedProfile<'a>>,
    assert_editability: impl Fn(&Value, bool),
) {
    for (path, old, changed, ordinary_retained) in cases {
        assert_ne!(old, changed);
        fs::write(path, &changed).unwrap();
        let state = client.request("metadata/roleRights", args);
        assert_editability(&state, ordinary_retained);
        let mut attempt = args.clone();
        attempt["snapshot"] = state["snapshot"].clone();
        attempt["changes"] = json!([{"name":target_right,"enabled":true}]);
        assert!(client.response("metadata/roleRightsPreview", &attempt)["error"].is_object());
        assert_eq!(
            fs::read_to_string(&fixture.body).unwrap(),
            if path == fixture.body.as_path() {
                changed.as_str()
            } else {
                fixture.old_rights.as_str()
            }
        );
        fs::write(path, old).unwrap();
    }
}

fn is_native_right_editable(state: &Value, name: &str) -> bool {
    state["rights"]
        .as_array()
        .unwrap()
        .iter()
        .any(|row| row["name"] == name && row["editable"] == true)
}

fn editable_native_rights(state: &Value) -> std::collections::BTreeSet<String> {
    state["rights"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["editable"] == true)
        .map(|row| row["name"].as_str().unwrap().to_owned())
        .collect()
}

fn ordinary_register_rights() -> std::collections::BTreeSet<String> {
    ["Read", "Update", "View", "Edit"].map(str::to_owned).into()
}

fn assert_no_register_totals(
    state: &Value,
    ordinary: &std::collections::BTreeSet<String>,
    retained: bool,
) {
    let editable = editable_native_rights(state);
    assert!(!editable.contains("TotalsControl"));
    assert_eq!(&editable == ordinary, retained);
}

fn assert_independent_totals_preview(client: &mut Client, args: &mut Value) {
    for changes in [
        json!([{"name":"TotalsControl","enabled":true}]),
        json!([{"name":"TotalsControl","enabled":true},{"name":"Read","enabled":false}]),
        json!([{"name":"Read","enabled":false},{"name":"TotalsControl","enabled":true}]),
    ] {
        args["changes"] = changes;
        let plan = client.request("metadata/roleRightsPreview", args);
        assert_eq!(
            plan["changes"],
            json!([{"name":"TotalsControl","before":false,"after":true}])
        );
    }
}

fn prepare_native_right_change(client: &mut Client, args: &mut Value, name: &str, enabled: bool) {
    args["changes"] = json!([{"name":name,"enabled":enabled}]);
    let plan = client.request("metadata/roleRightsPreview", args);
    args["outputSnapshot"] = plan["outputSnapshot"].clone();
}

fn assert_native_rights_only(granted: &Value) {
    let paths = granted["paths"].as_array().unwrap();
    assert_eq!(paths.len(), 1);
    assert!(
        Path::new(paths[0]["value"].as_str().unwrap()).ends_with("Roles/Operator/Ext/Rights.xml")
    );
}

fn revoke_native_totals(
    fixture: &NativeRoleProfile,
    client: &mut Client,
    args: &mut Value,
    granted: &Value,
) -> Value {
    args["generation"] = granted["generation"].clone();
    args["snapshot"] = client.request("metadata/roleRights", args)["snapshot"].clone();
    prepare_native_right_change(client, args, "TotalsControl", false);
    let revoked = client.request("metadata/roleRightsApply", args);
    assert_eq!(
        fs::read_to_string(&fixture.body).unwrap(),
        fixture.old_rights
    );
    revoked
}

fn check_document_input_by_string(
    version: &str,
    build: &str,
    compatibility: &str,
    name: &str,
    document_xml: &str,
) {
    let old_rights = format!(
        r#"<Rights xmlns="http://v8.1c.ru/8.2/roles" version="{version}"><setForNewObjects>false</setForNewObjects><object><name>Document.{name}</name><right><name>InputByString</name><value>false</value></right><right><name>Read</name><value>true</value></right><right><name>Update</name><value>true</value></right><right><name>Posting</name><value>true</value></right></object><object><name>Configuration.Test</name><right><name>Output</name><value>true</value></right></object></Rights>"#
    );
    let fixture = NativeRoleProfile::new(
        version,
        build,
        compatibility,
        &format!("<Document>{name}</Document>"),
        old_rights,
    );
    let document = write_role_profile_file(
        &fixture.root,
        &format!("Documents/{name}.xml"),
        document_xml,
    );
    fixture.write_rights();
    let object_id = format!("document:{name}");
    let (mut client, mut args) = fixture.open(&object_id);
    let cases = denied_document_input_descriptors(document_xml, name)
        .map(|(changed, retained)| (document.as_path(), document_xml, changed, retained))
        .into_iter()
        .chain(fixture.deny_config_profiles(version, compatibility));
    assert_denied_native_profiles(
        &fixture,
        &mut client,
        &args,
        "InputByString",
        cases,
        |state, retained| {
            assert!(!is_native_right_editable(state, "InputByString"));
            assert_eq!(is_native_right_editable(state, "Posting"), retained);
        },
    );
    let cleared =
        assert_native_input_grants(&fixture, &mut client, &mut args, (&document, document_xml));
    client.finish();
    fixture.assert_mixed_version_denied((&document, document_xml, version), &object_id, &cleared);
}

fn denied_document_input_descriptors(xml: &str, name: &str) -> [(String, bool); 9] {
    [
        (
            xml.replace("<RealTimePosting>Deny", "<RealTimePosting>Allow"),
            true,
        ),
        (
            xml.replace("<CreateOnInput>Use", "<CreateOnInput>DontUse"),
            true,
        ),
        (
            xml.replace(
                &format!("Document.{name}.StandardAttribute.Number"),
                "Document.Other.StandardAttribute.Number",
            ),
            true,
        ),
        (
            xml.replace(
                &format!("Document.{name}.StandardAttribute.Number"),
                &format!("Document.{name}.StandardAttribute.Date"),
            ),
            true,
        ),
        (
            xml.replace("<xr:Field>", "<xr:Field xmlns:xr='urn:unknown'>"),
            true,
        ),
        (
            xml.replace(
                "<SearchStringModeOnInputByString>Begin",
                "<SearchStringModeOnInputByString>AnyPart",
            ),
            true,
        ),
        (
            xml.replace(
                "<FullTextSearchOnInputByString>DontUse",
                "<FullTextSearchOnInputByString>Use",
            ),
            true,
        ),
        (
            xml.replace(
                "<ChoiceDataGetModeOnInputByString>Directly",
                "<ChoiceDataGetModeOnInputByString>Background",
            ),
            true,
        ),
        (format!("{xml}{}", " ".repeat(64 * 1024)), true),
    ]
}

fn assert_native_input_grants(
    fixture: &NativeRoleProfile,
    client: &mut Client,
    args: &mut Value,
    (document, document_xml): (&Path, &str),
) -> String {
    let pair = client.request("metadata/roleRights", args);
    assert_eq!(pair["paths"].as_array().unwrap().len(), 4);
    for right in [
        "InputByString",
        "Posting",
        "UndoPosting",
        "InteractivePosting",
        "InteractivePostingRegular",
        "InteractiveUndoPosting",
        "InteractiveChangeOfPosted",
        "Delete",
    ] {
        assert!(is_native_right_editable(&pair, right), "missing {right}");
    }
    args["snapshot"] = pair["snapshot"].clone();
    args["changes"] = json!([{"name":"InputByString","enabled":true}]);
    let reject = client.response("metadata/roleRightsPreview", args);
    assert_eq!(
        reject["error"]["data"]["details"]["missing"],
        json!(["View"])
    );
    for prerequisite in ["Read", "View"] {
        let enabled_other = if prerequisite == "Read" {
            "View"
        } else {
            "Read"
        };
        let mut changes = [
            json!({"name":"InputByString","enabled":true}),
            json!({"name":prerequisite,"enabled":false}),
            json!({"name":enabled_other,"enabled":true}),
        ];
        for _ in 0..2 {
            args["changes"] = json!(changes);
            assert!(client.response("metadata/roleRightsPreview", args)["error"].is_object());
            changes.reverse();
        }
    }
    assert_eq!(
        fs::read_to_string(&fixture.body).unwrap(),
        fixture.old_rights.as_str()
    );
    args["changes"] =
        json!(["View", "InputByString"].map(|name| json!({"name":name,"enabled":true})));
    let plan = client.request("metadata/roleRightsPreview", args);
    args["outputSnapshot"] = plan["outputSnapshot"].clone();
    fs::write(document, format!("{document_xml}\n")).unwrap();
    assert!(client.response("metadata/roleRightsApply", args)["error"].is_object());
    assert_eq!(
        fs::read_to_string(&fixture.body).unwrap(),
        fixture.old_rights.as_str()
    );
    fs::write(document, document_xml).unwrap();
    let granted = client.request("metadata/roleRightsApply", args);
    assert_native_rights_only(&granted);
    let updated = fs::read_to_string(&fixture.body).unwrap();
    let neighbor = "<object><name>Configuration.Test";
    assert_eq!(
        updated.split_once(neighbor).unwrap().1,
        fixture.old_rights.split_once(neighbor).unwrap().1
    );

    for right in ["Read", "View", "InputByString", "Posting"] {
        assert!(updated.contains(&format!("<name>{right}</name><value>true</value>")));
    }
    args["generation"] = granted["generation"].clone();
    args["snapshot"] = client.request("metadata/roleRights", args)["snapshot"].clone();
    args["changes"] = json!([{"name":"View","enabled":false}]);
    let blocked = client.response("metadata/roleRightsPreview", args);
    assert_eq!(
        blocked["error"]["data"]["details"]["right"],
        "InputByString"
    );
    args["changes"] = json!([{"name":"Posting","enabled":false}]);
    assert_eq!(
        client.request("metadata/roleRightsPreview", args)["changed"],
        true
    );
    assert_eq!(fs::read_to_string(&fixture.body).unwrap(), updated);
    args["changes"] = json!([{"name":"InputByString","enabled":false}]);
    let plan = client.request("metadata/roleRightsPreview", args);
    args["outputSnapshot"] = plan["outputSnapshot"].clone();
    client.request("metadata/roleRightsApply", args);
    let cleared = updated.replacen(
        "<name>InputByString</name><value>true",
        "<name>InputByString</name><value>false",
        1,
    );
    assert_eq!(fs::read_to_string(&fixture.body).unwrap(), cleared);
    fixture.assert_descriptors(&[(document, document_xml)]);
    cleared
}

#[test]
fn role_rights_accumulation_totals_is_independent_in_the_native_8327_balance_profile() {
    check_accumulation_totals(
        "2.20",
        "8.3.27.2342",
        "Version8_3_27",
        include_str!("../fixtures/role-rights-accum-totals-2.20/ПробаОстатков.xml"),
        include_str!("../fixtures/role-rights-accum-totals-2.20/Заявка.xml"),
        include_str!("../fixtures/role-rights-turnovers-totals-2.20/ПробаОстатков.xml"),
    );
}

#[test]
fn role_rights_accumulation_totals_is_independent_in_the_native_8327_turnovers_profile() {
    check_accumulation_totals(
        "2.20",
        "8.3.27.2342",
        "Version8_3_27",
        include_str!("../fixtures/role-rights-turnovers-totals-2.20/ПробаОстатков.xml"),
        include_str!("../fixtures/role-rights-accum-totals-2.20/Заявка.xml"),
        include_str!("../fixtures/role-rights-accum-totals-2.20/ПробаОстатков.xml"),
    );
}

#[test]
fn role_rights_accumulation_totals_is_independent_in_the_native_854_balance_profile() {
    check_accumulation_totals(
        "2.22",
        "8.5.4.2072",
        "Version8_5_4",
        include_str!("../fixtures/role-rights-accum-totals-2.22/ПробаОстатков.xml"),
        include_str!("../fixtures/role-rights-turnovers-2.22/Recorder.xml"),
        include_str!("../fixtures/role-rights-turnovers-2.22/Register.xml"),
    );
}

#[test]
fn role_rights_accumulation_totals_is_independent_in_the_native_854_turnovers_profile() {
    check_accumulation_totals(
        "2.22",
        "8.5.4.2072",
        "Version8_5_4",
        include_str!("../fixtures/role-rights-turnovers-2.22/Register.xml"),
        include_str!("../fixtures/role-rights-turnovers-2.22/Recorder.xml"),
        include_str!("../fixtures/role-rights-accum-totals-2.22/ПробаОстатков.xml"),
    );
}

fn check_accumulation_totals(
    version: &str,
    build: &str,
    compatibility: &str,
    register_xml: &str,
    recorder_xml: &str,
    other_verified_register_type: &str,
) {
    let old_rights = format!(
        r#"<Rights xmlns="http://v8.1c.ru/8.2/roles" version="{version}"><setForNewObjects>false</setForNewObjects><object><name>AccumulationRegister.ПробаОстатков</name><right><name>Read</name><value>false</value></right><right><name>TotalsControl</name><value>false</value></right></object><object><name>Document.Заявка</name><right><name>Read</name><value>false</value></right></object><object><name>Configuration.Test</name><right><name>Output</name><value>true</value></right></object></Rights>"#
    );
    let fixture = NativeRoleProfile::new(
        version,
        build,
        compatibility,
        "<AccumulationRegister>ПробаОстатков</AccumulationRegister><Document>Заявка</Document>",
        old_rights,
    );
    let register = write_role_profile_file(
        &fixture.root,
        "AccumulationRegisters/ПробаОстатков.xml",
        register_xml,
    );
    let document = write_role_profile_file(&fixture.root, "Documents/Заявка.xml", recorder_xml);
    fixture.write_rights();
    let object_id = "accumulation-register:ПробаОстатков";
    let (mut client, mut args) = fixture.open(object_id);
    let ordinary = ordinary_register_rights();
    let cases = denied_accumulation_totals_descriptors(register_xml)
        .map(|(changed, retained)| (register.as_path(), register_xml, changed, retained))
        .into_iter()
        .chain(fixture.deny_config_profiles(version, compatibility));
    assert_denied_native_profiles(
        &fixture,
        &mut client,
        &args,
        "TotalsControl",
        cases,
        |state, retained| {
            assert_no_register_totals(state, &ordinary, retained);
        },
    );
    let mut extended = ordinary;
    extended.insert("TotalsControl".to_owned());
    let pair = client.request("metadata/roleRights", &args);
    assert_eq!(pair["paths"].as_array().unwrap().len(), 4);
    assert_eq!(editable_native_rights(&pair), extended);
    args["snapshot"] = pair["snapshot"].clone();
    assert_independent_totals_preview(&mut client, &mut args);
    assert_eq!(
        fs::read_to_string(&fixture.body).unwrap(),
        fixture.old_rights
    );
    prepare_native_right_change(&mut client, &mut args, "TotalsControl", true);
    // Even a switch to an independently editable profile invalidates the plan.
    assert_ne!(other_verified_register_type, register_xml);
    fs::write(&register, other_verified_register_type).unwrap();
    assert_eq!(
        editable_native_rights(&client.request("metadata/roleRights", &args)),
        extended
    );
    assert!(client.response("metadata/roleRightsApply", &args)["error"].is_object());
    assert_eq!(
        fs::read_to_string(&fixture.body).unwrap(),
        fixture.old_rights
    );
    fs::write(&register, register_xml).unwrap();

    let touched_document = format!("{recorder_xml}\n");
    fs::write(&document, &touched_document).unwrap();
    let granted = client.request("metadata/roleRightsApply", &args);
    assert_native_rights_only(&granted);
    let updated = fixture.old_rights.replace(
        "<name>TotalsControl</name><value>false",
        "<name>TotalsControl</name><value>true",
    );
    assert_eq!(fs::read_to_string(&fixture.body).unwrap(), updated);
    assert_eq!(fs::read_to_string(&document).unwrap(), touched_document);
    fs::write(&document, recorder_xml).unwrap();
    revoke_native_totals(&fixture, &mut client, &mut args, &granted);
    fixture.assert_descriptors(&[(&register, register_xml), (&document, recorder_xml)]);
    client.finish();
    fixture.assert_mixed_version_denied(
        (&register, register_xml, version),
        object_id,
        &fixture.old_rights,
    );
}

fn denied_accumulation_totals_descriptors(xml: &str) -> [(String, bool); 6] {
    [
        (
            xml.replace("<RegisterType>Balance", "<RegisterType>Unsupported")
                .replace("<RegisterType>Turnovers", "<RegisterType>Unsupported"),
            false,
        ),
        (
            xml.replace(
                "<EnableTotalsSplitting>true",
                "<EnableTotalsSplitting>false",
            ),
            true,
        ),
        (
            xml.replace(
                "<EnableTotalsSplitting>true",
                "<EnableTotalsSplitting xmlns='urn:unknown'>true",
            ),
            true,
        ),
        (
            xml.replace(
                "<DataLockControlMode>Managed",
                "<DataLockControlMode>Automatic",
            ),
            true,
        ),
        (
            xml.replace("<UseStandardCommands>true", "<UseStandardCommands>false"),
            true,
        ),
        (format!("{xml}{}", " ".repeat(64 * 1024)), true),
    ]
}

#[test]
fn role_rights_information_register_slice_totals_are_independent_in_four_8327_profiles() {
    check_information_register_slice_totals(
        "2.20",
        "8.3.27.2342",
        "Version8_3_27",
        &[
            include_str!("../fixtures/role-rights-info-slice-totals-2.20/SliceLastOff.xml"),
            include_str!("../fixtures/role-rights-info-slice-totals-2.20/SliceLastOn.xml"),
            include_str!("../fixtures/role-rights-info-slice-totals-2.20/SliceFirstOn.xml"),
            include_str!("../fixtures/role-rights-info-slice-totals-2.20/SliceBothOn.xml"),
        ],
    );
}

#[test]
fn role_rights_information_register_slice_totals_are_independent_in_four_854_profiles() {
    check_information_register_slice_totals(
        "2.22",
        "8.5.4.2072",
        "Version8_5_4",
        &[
            include_str!("../fixtures/role-rights-info-slice-totals-2.22/SliceLastOff.xml"),
            include_str!("../fixtures/role-rights-info-slice-totals-2.22/SliceLastOn.xml"),
            include_str!("../fixtures/role-rights-info-slice-totals-2.22/SliceFirstOn.xml"),
            include_str!("../fixtures/role-rights-info-slice-totals-2.22/SliceBothOn.xml"),
        ],
    );
}

fn check_information_register_slice_totals(
    version: &str,
    build: &str,
    compatibility: &str,
    profiles: &[&str],
) {
    let off_xml = profiles[0];
    let old_rights = format!(
        r#"<Rights xmlns="http://v8.1c.ru/8.2/roles" version="{version}"><setForNewObjects>false</setForNewObjects><object><name>InformationRegister.ПробаПрав</name><right><name>Read</name><value>false</value></right><right><name>TotalsControl</name><value>false</value></right><right><name>ReadDataHistory</name><value>false</value></right></object><object><name>Configuration.Test</name><right><name>Output</name><value>true</value></right></object></Rights>"#
    );
    let fixture = NativeRoleProfile::new(
        version,
        build,
        compatibility,
        "<InformationRegister>ПробаПрав</InformationRegister>",
        old_rights,
    );
    let register =
        write_role_profile_file(&fixture.root, "InformationRegisters/ПробаПрав.xml", off_xml);
    fixture.write_rights();
    let object_id = "information-register:ПробаПрав";
    let (mut client, mut args) = fixture.open(object_id);
    let ordinary = ordinary_register_rights();
    let cases = denied_slice_totals_descriptors(off_xml, version)
        .map(|(changed, retained)| (register.as_path(), off_xml, changed, retained))
        .into_iter()
        .chain(fixture.deny_config_profiles(version, compatibility));
    assert_denied_native_profiles(
        &fixture,
        &mut client,
        &args,
        "TotalsControl",
        cases,
        |state, retained| {
            assert_no_register_totals(state, &ordinary, retained);
        },
    );
    let mut extended = ordinary;
    extended.insert("TotalsControl".to_owned());
    for (i, &selected) in profiles.iter().enumerate() {
        let alternate = profiles[(i + 1) % profiles.len()];
        fs::write(&register, selected).unwrap();
        let pair = client.request("metadata/roleRights", &args);
        assert_eq!(pair["paths"].as_array().unwrap().len(), 4);
        assert_eq!(editable_native_rights(&pair), extended);
        args["snapshot"] = pair["snapshot"].clone();
        assert_independent_totals_preview(&mut client, &mut args);
        prepare_native_right_change(&mut client, &mut args, "TotalsControl", true);
        fs::write(&register, alternate).unwrap();
        assert_eq!(
            editable_native_rights(&client.request("metadata/roleRights", &args)),
            extended
        );
        assert!(client.response("metadata/roleRightsApply", &args)["error"].is_object());
        assert_eq!(
            fs::read_to_string(&fixture.body).unwrap(),
            fixture.old_rights
        );
        fs::write(&register, selected).unwrap();
        let granted = client.request("metadata/roleRightsApply", &args);
        assert_native_rights_only(&granted);
        let updated = fixture.old_rights.replace(
            "<name>TotalsControl</name><value>false",
            "<name>TotalsControl</name><value>true",
        );
        assert_eq!(fs::read_to_string(&fixture.body).unwrap(), updated);
        let revoked = revoke_native_totals(&fixture, &mut client, &mut args, &granted);
        args["generation"] = revoked["generation"].clone();
        assert_eq!(fs::read_to_string(&register).unwrap(), selected);
    }
    fixture.assert_descriptors(&[]);
    client.finish();
    fixture.assert_mixed_version_denied(
        (&register, profiles[1], version),
        object_id,
        &fixture.old_rights,
    );
}

fn denied_slice_totals_descriptors(xml: &str, version: &str) -> [(String, bool); 12] {
    const FIRST: &str = "<EnableTotalsSliceFirst>false</EnableTotalsSliceFirst>";
    const LAST: &str = "<EnableTotalsSliceLast>false</EnableTotalsSliceLast>";
    [
        (xml.replace(FIRST, &FIRST.replace("false", "1")), true),
        (xml.replace(FIRST, ""), true),
        (xml.replace(FIRST, &format!("{FIRST}{FIRST}")), true),
        (
            xml.replace(
                FIRST,
                &FIRST.replace(
                    "<EnableTotalsSliceFirst>",
                    "<EnableTotalsSliceFirst xmlns='urn:unknown'>",
                ),
            ),
            true,
        ),
        (xml.replace(LAST, ""), true),
        (xml.replace(LAST, &format!("{LAST}{LAST}")), true),
        (
            xml.replace(
                LAST,
                &LAST.replace(
                    "<EnableTotalsSliceLast>",
                    "<EnableTotalsSliceLast xmlns='urn:unknown'>",
                ),
            ),
            true,
        ),
        (
            xml.replace(
                "<InformationRegisterPeriodicity>Day",
                "<InformationRegisterPeriodicity>Nonperiodical",
            ),
            version == "2.20",
        ),
        (
            xml.replace(
                "<InformationRegisterPeriodicity>Day",
                "<InformationRegisterPeriodicity>Month",
            ),
            version == "2.22",
        ),
        (
            xml.replace("<WriteMode>Independent", "<WriteMode>RecorderSubordinate"),
            false,
        ),
        (
            xml.replace("<MainFilterOnPeriod>true", "<MainFilterOnPeriod>false"),
            true,
        ),
        (
            xml.replace("<DataHistory>DontUse", "<DataHistory>Use"),
            true,
        ),
    ]
}

#[test]
fn role_rights_accounting_totals_use_the_native_8327_register_and_its_own_plan() {
    check_accounting_totals(
        "2.20",
        "8.3.27.2342",
        "Version8_3_27",
        (
            include_str!("../fixtures/role-rights-accounting-totals-2.20/Register.xml"),
            include_str!("../fixtures/role-rights-accounting-totals-2.20/Chart.xml"),
            include_str!("../fixtures/role-rights-accounting-totals-2.20/Recorder.xml"),
        ),
    );
}

#[test]
fn role_rights_accounting_totals_use_the_native_854_register_and_its_own_plan() {
    check_accounting_totals(
        "2.22",
        "8.5.4.2072",
        "Version8_5_4",
        (
            include_str!("../fixtures/role-rights-accounting-2.22/Register.xml"),
            include_str!("../fixtures/role-rights-accounting-2.22/Chart.xml"),
            include_str!("../fixtures/role-rights-accounting-2.22/Recorder.xml"),
        ),
    );
}

fn check_accounting_totals(
    version: &str,
    build: &str,
    compatibility: &str,
    (register_xml, chart_xml, recorder_xml): (&str, &str, &str),
) {
    let old_rights = format!(
        r#"<Rights xmlns="http://v8.1c.ru/8.2/roles" version="{version}"><setForNewObjects>false</setForNewObjects><object><name>AccountingRegister.ПробаБухгалтерии</name><right><name>Read</name><value>false</value></right><right><name>TotalsControl</name><value>false</value></right></object><object><name>ChartOfAccounts.ПробаСчетов</name><right><name>TotalsControl</name><value>false</value></right></object><object><name>Document.Заявка</name><right><name>Read</name><value>true</value></right></object></Rights>"#
    );
    let fixture = NativeRoleProfile::new(
        version,
        build,
        compatibility,
        "<AccountingRegister>ПробаБухгалтерии</AccountingRegister><ChartOfAccounts>ПробаСчетов</ChartOfAccounts><Document>Заявка</Document>",
        old_rights,
    );
    let register = write_role_profile_file(
        &fixture.root,
        "AccountingRegisters/ПробаБухгалтерии.xml",
        register_xml,
    );
    let chart =
        write_role_profile_file(&fixture.root, "ChartsOfAccounts/ПробаСчетов.xml", chart_xml);
    let recorder = write_role_profile_file(&fixture.root, "Documents/Заявка.xml", recorder_xml);
    fixture.write_rights();
    let object_id = "accounting-register:ПробаБухгалтерии";
    let (mut client, mut args) = fixture.open(object_id);
    let ordinary = ordinary_register_rights();
    let cases = denied_accounting_totals_descriptors(register_xml)
        .map(|(changed, retained)| (register.as_path(), register_xml, changed, retained))
        .into_iter()
        .chain([(
            fixture.config.as_path(),
            fixture.config_xml.as_str(),
            fixture
                .config_xml
                .replace("<ChartOfAccounts>ПробаСчетов</ChartOfAccounts>", ""),
            false,
        )])
        .chain(fixture.deny_config_profiles(version, compatibility));
    assert_denied_native_profiles(
        &fixture,
        &mut client,
        &args,
        "TotalsControl",
        cases,
        |state, retained| {
            assert_no_register_totals(state, &ordinary, retained);
        },
    );
    let mut chart_args = args.clone();
    chart_args["objectId"] = json!("chart-of-accounts:ПробаСчетов");
    assert!(
        !editable_native_rights(&client.request("metadata/roleRights", &chart_args))
            .contains("TotalsControl")
    );
    let pair = client.request("metadata/roleRights", &args);
    assert_eq!(pair["paths"].as_array().unwrap().len(), 5);
    let mut extended = ordinary;
    extended.insert("TotalsControl".to_owned());
    assert_eq!(editable_native_rights(&pair), extended);
    args["snapshot"] = pair["snapshot"].clone();
    assert_independent_totals_preview(&mut client, &mut args);
    prepare_native_right_change(&mut client, &mut args, "TotalsControl", true);
    for (path, old) in [(&register, register_xml), (&chart, chart_xml)] {
        fs::write(path, format!("{old}\n")).unwrap();
        assert!(client.response("metadata/roleRightsApply", &args)["error"].is_object());
        assert_eq!(
            fs::read_to_string(&fixture.body).unwrap(),
            fixture.old_rights
        );
        fs::write(path, old).unwrap();
    }
    let touched_recorder = format!("{recorder_xml}\n");
    fs::write(&recorder, &touched_recorder).unwrap();
    let granted = client.request("metadata/roleRightsApply", &args);
    assert_native_rights_only(&granted);
    let updated = fixture.old_rights.replacen(
        "<name>TotalsControl</name><value>false",
        "<name>TotalsControl</name><value>true",
        1,
    );
    assert_eq!(fs::read_to_string(&fixture.body).unwrap(), updated);
    assert_eq!(fs::read_to_string(&recorder).unwrap(), touched_recorder);
    fs::write(&recorder, recorder_xml).unwrap();
    revoke_native_totals(&fixture, &mut client, &mut args, &granted);
    fixture.assert_descriptors(&[
        (&register, register_xml),
        (&chart, chart_xml),
        (&recorder, recorder_xml),
    ]);
    client.finish();
    fixture.assert_mixed_version_denied(
        (&register, register_xml, version),
        object_id,
        &fixture.old_rights,
    );
}

fn denied_accounting_totals_descriptors(xml: &str) -> [(String, bool); 6] {
    [
        (
            xml.replace("<Correspondence>false", "<Correspondence>true"),
            false,
        ),
        (
            xml.replace(
                "<EnableTotalsSplitting>false",
                "<EnableTotalsSplitting>true",
            ),
            true,
        ),
        (
            xml.replace("<UseStandardCommands>true", "<UseStandardCommands>false"),
            true,
        ),
        (
            xml.replace(
                "<DataLockControlMode>Managed",
                "<DataLockControlMode>Automatic",
            ),
            true,
        ),
        (
            xml.replace(
                "<ChartOfAccounts>ChartOfAccounts.",
                "<ChartOfAccounts xmlns='urn:unknown'>ChartOfAccounts.",
            ),
            false,
        ),
        (
            xml.replace("ChartOfAccounts.ПробаСчетов", "ChartOfAccounts.Отсутствует"),
            false,
        ),
    ]
}

fn open_restriction_session(root: &Path, minor: u32, writable: bool) -> (Client, Value) {
    let mut client = Client::new(root, "ru");
    let hello = client.request(
        "initialize",
        &json!({
            "apiVersion":{"major":1,"minor":minor},
            "client":{"name":"restrictions","version":"1"}, "allowPropertyEdits":writable
        }),
    );
    assert_eq!(
        hello["capabilities"]["roleRestrictionsRead"] == true,
        minor >= 117
    );
    assert_eq!(
        hello["capabilities"]["roleRestrictionEditing"] == true,
        minor >= 118 && writable
    );
    let open = client.request("workspace/open", &json!({
        "start":{"value":root,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false
    }));
    let p = &open["projects"][0];
    (
        client,
        json!({"sessionId":open["sessionId"],"projectId":p["projectId"],"generation":p["generation"],
        "objectId":"document:Заявка","roleId":"role:Operator"}),
    )
}

#[test]
fn role_restrictions_preserve_native_declarations_and_check_old_contract() {
    let mut fixture = NativeRoleProfile::new(
        "2.20",
        "8.3.27.2342",
        "Version8_3_27",
        "<Document>Заявка</Document>",
        String::new(),
    );
    let descriptor = include_str!("../fixtures/role-rights-document-input-string-2.20/Заявка.xml");
    let doc = write_role_profile_file(&fixture.root, "Documents/Заявка.xml", descriptor);
    let fields = include_str!("../fixtures/role-restrictions-2.20/two-fields.xml");
    fixture.old_rights = fields.to_owned();
    fixture.write_rights();
    let (mut old, mut args) = open_restriction_session(&fixture.root, 116, false);
    assert!(
        !old.request("metadata/roleRights", &args)
            .as_object()
            .unwrap()
            .contains_key("restrictions")
    );
    args["includeRestrictions"] = json!(true);
    assert_eq!(
        old.response("metadata/roleRights", &args)["error"]["code"],
        -32601
    );
    old.finish();
    let (mut client, mut args) = open_restriction_session(&fixture.root, 117, false);
    let baseline = client.request("metadata/roleRights", &args);
    args["includeRestrictions"] = json!(true);
    let mut extra = client.request("metadata/roleRights", &args);
    let restrictions = extra
        .as_object_mut()
        .unwrap()
        .remove("restrictions")
        .unwrap();
    assert_eq!(extra, baseline);
    assert_eq!(restrictions["writable"], false);
    assert_eq!(
        restrictions["rights"][0]["blocks"][0]["fields"],
        json!(["Number", "Ref"])
    );
    assert_restriction_cases(&fixture, &mut client, &args);
    assert_restriction_opaque(&fixture, &mut client, &args, fields);
    assert_restriction_profile_denied(&fixture, &mut client, &args, fields);
    assert_eq!(fs::read_to_string(doc).unwrap(), descriptor);
    assert_eq!(
        fs::read_to_string(&fixture.config).unwrap(),
        fixture.config_xml
    );
    assert_eq!(fs::read_to_string(&fixture.role).unwrap(), fixture.role_xml);
    client.finish();
}

fn assert_restriction_cases(fixture: &NativeRoleProfile, client: &mut Client, args: &Value) {
    for (xml, enabled, fields, provenance) in [
        (
            include_str!("../fixtures/role-restrictions-2.20/two-blocks.xml"),
            true,
            vec![json!([]), json!(["Ref"])],
            None,
        ),
        (
            include_str!("../fixtures/role-restrictions-2.20/fieldless.xml"),
            true,
            vec![json!([])],
            None,
        ),
        (
            include_str!("../fixtures/role-restrictions-2.20/explicit-false.xml"),
            false,
            vec![json!(["Number", "Ref"])],
            None,
        ),
        (
            include_str!("../fixtures/role-restrictions-2.20/local-template.xml"),
            true,
            vec![json!([])],
            Some("localDefinition"),
        ),
        (
            include_str!("../fixtures/role-restrictions-2.20/missing.xml"),
            true,
            vec![json!([])],
            Some("noLocalDefinition"),
        ),
    ] {
        fs::write(&fixture.body, xml).unwrap();
        let state = client.request("metadata/roleRights", args);
        let right = state["rights"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["name"] == "Read")
            .unwrap();
        assert_eq!(right["enabled"], enabled);
        assert_eq!(right["declared"], true);
        assert_eq!(right["editable"], false);
        assert_eq!(right["restricted"], true);
        let rls = &state["restrictions"];
        let blocks = rls["rights"][0]["blocks"].as_array().unwrap();
        assert_eq!(
            blocks
                .iter()
                .map(|b| b["fields"].clone())
                .collect::<Vec<_>>(),
            fields
        );
        assert_eq!(
            blocks[0]["templateReference"]["provenance"].as_str(),
            provenance
        );
        if blocks.len() == 2 {
            assert_eq!(blocks[0]["condition"], "ГДЕ ИСТИНА");
            assert_eq!(blocks[1]["condition"], "ГДЕ ЛОЖЬ");
        }
        if provenance == Some("localDefinition") {
            assert_eq!(
                rls["templates"],
                json!([{"name":"ProbeRule","condition":"ГДЕ ИСТИНА","unmodeledXml":false}])
            );
        }
        assert_eq!(fs::read_to_string(&fixture.body).unwrap(), xml);
    }
}

fn assert_restriction_opaque(
    fixture: &NativeRoleProfile,
    client: &mut Client,
    args: &Value,
    fields: &str,
) {
    let source = fields.replace("<field>Number</field>", "<field>Ref</field><vendor:extra xmlns:vendor='urn:fixture'/>")
        .replace("<field>Ref</field>\r\n\t\t\t\t<condition>", "<field>Number</field>\r\n\t\t\t\t<condition>")
        .replace("ГДЕ ИСТИНА", "#МойШаблон()")
        .replace("</Rights>", "<restrictionTemplate><name>МойШаблон</name><condition>ГДЕ ИСТИНА</condition></restrictionTemplate><restrictionTemplate><name>МойШаблон</name><condition>ГДЕ ЛОЖЬ</condition></restrictionTemplate></Rights>");
    for (xml, provenance) in [
        (
            source.clone(),
            json!({"name":"МойШаблон","provenance":"ambiguousLocalDefinition"}),
        ),
        (source.replace("#МойШаблон()", "#МойШаблон(1)"), Value::Null),
    ] {
        fs::write(&fixture.body, &xml).unwrap();
        let state = client.request("metadata/roleRights", args);
        let block = &state["restrictions"]["rights"][0]["blocks"][0];
        assert_eq!(block["fields"], json!(["Ref", "Number"]));
        assert_eq!(block["templateReference"], provenance);
        assert_eq!(block["unmodeledXml"], true);
        assert_eq!(
            state["restrictions"]["templates"].as_array().unwrap().len(),
            2
        );
        let read = state["rights"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["name"] == "Read")
            .unwrap();
        assert_eq!(read["editable"], false);
        assert_eq!(fs::read_to_string(&fixture.body).unwrap(), xml);
    }
    let missing_call = include_str!("../fixtures/role-restrictions-2.20/missing-call.xml");
    fs::write(&fixture.body, missing_call).unwrap();
    let state = client.request("metadata/roleRights", args);
    assert_eq!(
        state["restrictions"]["rights"][0]["blocks"][0]["templateReference"]["provenance"],
        "noLocalDefinition"
    );
    assert_eq!(fs::read_to_string(&fixture.body).unwrap(), missing_call);
}

fn assert_restriction_profile_denied(
    fixture: &NativeRoleProfile,
    client: &mut Client,
    args: &Value,
    fields: &str,
) {
    let mut missing = args.clone();
    missing.as_object_mut().unwrap().remove("objectId");
    assert!(
        client
            .response("metadata/roleRights", &missing)
            .get("error")
            .is_some()
    );
    let unexpected = fields.replace("setForNewObjects>false", "setForNewObjects>true");
    fs::write(&fixture.body, &unexpected).unwrap();
    assert!(
        client
            .response("metadata/roleRights", args)
            .get("error")
            .is_some()
    );
    assert_eq!(fs::read_to_string(&fixture.body).unwrap(), unexpected);
    fs::write(&fixture.body, fields).unwrap();
    let alternate = fixture.config_xml.replace(
        "InterfaceCompatibilityMode>Taxi",
        "InterfaceCompatibilityMode>Version8_2",
    );
    fs::write(&fixture.config, &alternate).unwrap();
    assert!(
        client
            .response("metadata/roleRights", args)
            .get("error")
            .is_some()
    );
    assert_eq!(fs::read_to_string(&fixture.body).unwrap(), fields);
    assert_eq!(fs::read_to_string(&fixture.config).unwrap(), alternate);
    fs::write(&fixture.config, &fixture.config_xml).unwrap();
}

#[test]
fn role_restriction_writes_only_the_reviewed_native_literal() {
    check_restriction_write(
        include_str!("../fixtures/role-restrictions-2.20/write-fieldless-before.xml"),
        include_str!("../fixtures/role-restrictions-2.20/write-fieldless-after.xml"),
        json!({"blockIndex":0,"before":"ГДЕ ИСТИНА","condition":"ГДЕ ЛОЖЬ"}),
        &json!([]),
    );
    check_restriction_write(
        include_str!("../fixtures/role-restrictions-2.20/write-two-fields-before.xml"),
        include_str!("../fixtures/role-restrictions-2.20/write-two-fields-after.xml"),
        json!({"blockIndex":1,"before":"ГДЕ ЛОЖЬ","condition":"ГДЕ ИСТИНА"}),
        &json!(["Number", "Ref"]),
    );
}

fn check_restriction_write(old: &str, expected: &str, change: Value, fields: &Value) {
    let fixture = NativeRoleProfile::new(
        "2.20",
        "8.3.27.2342",
        "Version8_3_27",
        "<Document>Заявка</Document>",
        old.to_owned(),
    );
    let descriptor = include_str!("../fixtures/role-rights-document-input-string-2.20/Заявка.xml");
    let doc = write_role_profile_file(&fixture.root, "Documents/Заявка.xml", descriptor);
    fixture.write_rights();
    for (minor, enabled) in [(117, true), (118, false)] {
        let (mut client, mut args) = open_restriction_session(&fixture.root, minor, enabled);
        refresh_role_review(&mut client, &mut args);
        args["change"] = change.clone();
        let err = client.response("metadata/roleRestrictionPreview", &args);
        assert!(err.get("error").is_some(), "{err}");
        if minor < 118 {
            assert_eq!(err["error"]["code"], -32601);
        }
        client.finish();
    }
    let (mut client, mut args) = open_restriction_session(&fixture.root, 118, true);
    refresh_role_review(&mut client, &mut args);
    args["change"] = change;
    assert_restriction_forgery_denied(&fixture, &mut client, &args);
    let planned = client.request("metadata/roleRestrictionPreview", &args);
    assert_eq!(planned["right"], "Read");
    assert_eq!(planned.get("fields"), Some(fields));
    assert_eq!(planned["blockIndex"], args["change"]["blockIndex"]);
    assert_eq!(planned["before"], args["change"]["before"]);
    assert_eq!(planned["after"], args["change"]["condition"]);
    assert_only_operator_rights_written(&planned);
    assert_eq!(fs::read_to_string(&fixture.body).unwrap(), old);
    assert!(
        client
            .response("metadata/roleRestrictionApply", &args)
            .get("error")
            .is_some()
    );
    args["outputSnapshot"] = planned["outputSnapshot"].clone();
    assert_restriction_stale_denied(&fixture, &mut client, &args);
    let applied = client.request("metadata/roleRestrictionApply", &args);
    for key in [
        "snapshot",
        "outputSnapshot",
        "right",
        "blockIndex",
        "fields",
        "before",
        "after",
        "paths",
    ] {
        assert_eq!(applied[key], planned[key], "{key}");
    }
    assert_ne!(applied["generation"], planned["generation"]);
    assert_eq!(fs::read_to_string(&fixture.body).unwrap(), expected);
    assert_eq!(fs::read_to_string(doc).unwrap(), descriptor);
    assert_eq!(
        fs::read_to_string(&fixture.config).unwrap(),
        fixture.config_xml
    );
    assert_eq!(fs::read_to_string(&fixture.role).unwrap(), fixture.role_xml);
    client.finish();
}

fn assert_restriction_forgery_denied(
    fixture: &NativeRoleProfile,
    client: &mut Client,
    args: &Value,
) {
    for (key, value) in [
        ("condition", json!("")),
        ("condition", json!("#ProbeRule()")),
        ("condition", json!("ГДЕ ИМЯ = 1")),
        ("condition", args["change"]["before"].clone()),
        ("blockIndex", json!(99)),
        ("right", json!("Update")),
    ] {
        let mut bad = args.clone();
        bad["change"][key] = value;
        assert!(
            client
                .response("metadata/roleRestrictionPreview", &bad)
                .get("error")
                .is_some()
        );
    }
    let mut bad = args.clone();
    bad["objectId"] = json!("document:Another");
    assert!(
        client
            .response("metadata/roleRestrictionPreview", &bad)
            .get("error")
            .is_some()
    );
    let mut legacy = args.clone();
    legacy["changes"] = json!([{"name":"Read","enabled":false}]);
    assert!(
        client
            .response("metadata/roleRightsPreview", &legacy)
            .get("error")
            .is_some()
    );
    assert_eq!(
        fs::read_to_string(&fixture.body).unwrap(),
        fixture.old_rights
    );
}

fn assert_restriction_stale_denied(fixture: &NativeRoleProfile, client: &mut Client, args: &Value) {
    let base = fixture.old_rights.as_str();
    let mut output_forged = args.clone();
    output_forged["outputSnapshot"] = json!("forged");
    assert!(
        client
            .response("metadata/roleRestrictionApply", &output_forged)
            .get("error")
            .is_some()
    );
    let config_edit = fixture.config_xml.replace(
        "InterfaceCompatibilityMode>Taxi",
        "InterfaceCompatibilityMode>Version8_2",
    );
    fs::write(&fixture.config, &config_edit).unwrap();
    assert!(
        client
            .response("metadata/roleRestrictionApply", args)
            .get("error")
            .is_some()
    );
    assert_eq!(fs::read_to_string(&fixture.config).unwrap(), config_edit);
    assert_eq!(fs::read_to_string(&fixture.body).unwrap(), base);
    fs::write(&fixture.config, &fixture.config_xml).unwrap();
    for xml in [
        base.replace("ГДЕ 1 = 1", "ГДЕ 2 = 2"),
        base.replace("<condition>ГДЕ", "<condition xmlns='urn:unknown'>ГДЕ"),
        base.replace("ГДЕ 1 = 1", "#ProbeRule()"),
        base.replace("setForNewObjects>false", "setForNewObjects>true"),
        base.replace(
            "<value>true</value>\r\n\t\t\t<restrictionByCondition>",
            "<value>false</value>\r\n\t\t\t<restrictionByCondition>",
        ),
        base.replace(
            "<condition>ГДЕ 1 = 1</condition>",
            "<condition>ГДЕ 1 = 1</condition><extension/>",
        ),
    ] {
        assert_ne!(xml, base);
        fs::write(&fixture.body, &xml).unwrap();
        assert!(
            client
                .response("metadata/roleRestrictionApply", args)
                .get("error")
                .is_some()
        );
        let mut fresh = args.clone();
        refresh_role_review(client, &mut fresh);
        assert!(
            client
                .response("metadata/roleRestrictionPreview", &fresh)
                .get("error")
                .is_some()
        );
        assert_eq!(fs::read_to_string(&fixture.body).unwrap(), xml);
    }
    fs::write(&fixture.body, base).unwrap();
}

#[test]
fn role_restrictions_reads_windows_854_but_never_enables_its_writer() {
    let source = include_str!("../fixtures/role-restrictions-2.22/two-blocks.xml");
    let fixture = NativeRoleProfile::new(
        "2.22",
        "8.5.4.2072",
        "Version8_5_4",
        "<Document>Заявка</Document>",
        source.to_owned(),
    );
    let descriptor = include_str!("../fixtures/role-restrictions-2.22/Заявка.xml");
    let doc = write_role_profile_file(&fixture.root, "Documents/Заявка.xml", descriptor);
    fixture.write_rights();
    let (mut client, mut args) = open_restriction_session(&fixture.root, 118, true);
    let ordinary = client.request("metadata/roleRights", &args);
    args["includeRestrictions"] = json!(true);
    let mut result = client.request("metadata/roleRights", &args);
    let detail = result
        .as_object_mut()
        .unwrap()
        .remove("restrictions")
        .unwrap();
    assert_eq!(ordinary, result);
    assert_eq!(detail["writable"], false);
    assert_eq!(
        detail["rights"][0]["blocks"],
        json!([
            {"fields":[],"condition":"ГДЕ ИСТИНА","unmodeledXml":false},
            {"fields":["Ref"],"condition":"ГДЕ ЛОЖЬ","unmodeledXml":false}
        ])
    );
    assert_windows_restriction_records(&fixture, &mut client, &args);
    assert_windows_restriction_boundaries(&fixture, &mut client, &args, (&doc, descriptor));
    client.finish();
}

fn assert_windows_restriction_records(
    fixture: &NativeRoleProfile,
    client: &mut Client,
    args: &Value,
) {
    for (xml, enabled, fields, provenance) in [
        (
            include_str!("../fixtures/role-restrictions-2.22/two-fields.xml"),
            true,
            json!(["Number", "Ref"]),
            None,
        ),
        (
            include_str!("../fixtures/role-restrictions-2.22/fieldless.xml"),
            true,
            json!([]),
            None,
        ),
        (
            include_str!("../fixtures/role-restrictions-2.22/explicit-false.xml"),
            false,
            json!(["Number", "Ref"]),
            None,
        ),
        (
            include_str!("../fixtures/role-restrictions-2.22/local-template-call.xml"),
            true,
            json!([]),
            Some("localDefinition"),
        ),
        (
            include_str!("../fixtures/role-restrictions-2.22/missing-call.xml"),
            true,
            json!([]),
            Some("noLocalDefinition"),
        ),
        (
            include_str!("../fixtures/role-restrictions-2.22/missing.xml"),
            true,
            json!([]),
            Some("noLocalDefinition"),
        ),
    ] {
        fs::write(&fixture.body, xml).unwrap();
        let data = client.request("metadata/roleRights", args);
        let read = data["rights"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["name"] == "Read")
            .unwrap();
        assert_eq!(read["declared"], true);
        assert_eq!(read["enabled"], enabled);
        assert_eq!(read["editable"], false);
        assert_eq!(read["restricted"], true);
        let block = &data["restrictions"]["rights"][0]["blocks"][0];
        assert_eq!(block["fields"], fields);
        assert_eq!(
            block["templateReference"]["provenance"].as_str(),
            provenance
        );
        if provenance == Some("localDefinition") {
            assert_eq!(data["restrictions"]["templates"][0]["name"], "ProbeRule");
        }
        assert_eq!(fs::read_to_string(&fixture.body).unwrap(), xml);
    }
}

fn assert_windows_restriction_boundaries(
    fixture: &NativeRoleProfile,
    client: &mut Client,
    args: &Value,
    (doc, descriptor): (&Path, &str),
) {
    // Match the exact structural writer gate from 2.20, so that the test can only reject
    // because of the authoring-version check, not an unmatched sibling condition.
    let write_shaped = fixture.old_rights.replace("ГДЕ ЛОЖЬ", "ГДЕ 1 = 1");
    assert_ne!(write_shaped, fixture.old_rights);
    for xml in [&fixture.old_rights, &write_shaped] {
        fs::write(&fixture.body, xml).unwrap();
        let read = client.request("metadata/roleRights", args);
        let mut edit = args.clone();
        edit["snapshot"] = read["snapshot"].clone();
        edit["change"] = json!({"blockIndex":0,"before":"ГДЕ ИСТИНА","condition":"ГДЕ ЛОЖЬ"});
        let preview = client.response("metadata/roleRestrictionPreview", &edit);
        assert_eq!(
            preview["error"]["data"]["details"]["reason"], "unsupported_role_restrictions_edit",
            "{preview}"
        );
        edit["outputSnapshot"] = json!("invalid");
        let applied = client.response("metadata/roleRestrictionApply", &edit);
        assert_eq!(
            applied["error"]["data"]["details"]["reason"], "unsupported_role_restrictions_edit",
            "{applied}"
        );
        assert_eq!(fs::read_to_string(&fixture.body).unwrap(), *xml);
    }
    for (path, old, updated) in [
        (
            fixture.body.as_path(),
            write_shaped.as_str(),
            write_shaped.replace("setForNewObjects>false", "setForNewObjects>true"),
        ),
        (
            fixture.config.as_path(),
            fixture.config_xml.as_str(),
            fixture.config_xml.replace(
                "ConfigurationExtensionCompatibilityMode>Version8_5_4",
                "ConfigurationExtensionCompatibilityMode>DontUse",
            ),
        ),
        (
            doc,
            descriptor,
            descriptor.replace(
                "<Name>Заявка</Name>",
                "<Name>Заявка</Name><ObjectBelonging>Adopted</ObjectBelonging>",
            ),
        ),
    ] {
        assert_ne!(old, updated);
        fs::write(path, &updated).unwrap();
        assert!(
            client
                .response("metadata/roleRights", args)
                .get("error")
                .is_some()
        );
        assert_eq!(fs::read_to_string(path).unwrap(), updated);
        fs::write(path, old).unwrap();
    }
    assert_eq!(fs::read_to_string(&fixture.body).unwrap(), write_shaped);
}

#[test]
fn role_direct_relations_filter_declared_pairs_and_reports_incomplete() {
    check_direct_relations("2.20", "8.3.27.2342", "Version8_3_27");
    check_direct_relations("2.22", "8.5.4.2072", "Version8_5_4");
}

fn direct_relations_fixture(version: &str, build: &str, compatibility: &str) -> NativeRoleProfile {
    let rights = |body: &str| {
        format!(
            r#"<Rights xmlns="http://v8.1c.ru/8.2/roles" version="{version}"><setForNewObjects>true</setForNewObjects>{body}</Rights>"#
        )
    };
    let primary = rights(
        r"<object><name>Configuration.Test</name><right><name>ThinClient</name><value>false</value></right></object>
        <object><name>Catalog.People</name><right><name>Read</name><value>false</value><restrictionByCondition><condition>ГДЕ ИСТИНА</condition></restrictionByCondition></right></object>
        <object><name>Catalog.Nothing</name><right><name>Posting</name><value>true</value></right><right><name>FutureRight</name><value>true</value></right></object>
        <object><name>Catalog.Nothing.Attribute.Tag</name><right><name>View</name><value>true</value></right></object>",
    );
    let fixture = NativeRoleProfile::new(
        version,
        build,
        compatibility,
        "<Catalog>People</Catalog><Catalog>Nothing</Catalog><Role>Reader</Role><Role>Default</Role><Role>Unknown</Role><Role>Broken</Role><Role>Missing</Role><Role>Ambiguous</Role><Role>Ambiguous</Role><Role>NoDescriptor</Role><Role>TooLarge</Role>",
        primary,
    );
    let descriptor = |kind, name, suffix: u8| {
        format!(
            r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="{version}"><{kind} uuid="22222222-2222-4222-8222-2222222222{suffix:02}"><Properties><Name>{name}</Name></Properties></{kind}></MetaDataObject>"#
        )
    };
    for (i, name) in ["People", "Nothing"].iter().enumerate() {
        write_role_profile_file(
            &fixture.root,
            &format!("Catalogs/{name}.xml"),
            &descriptor("Catalog", name, u8::try_from(i + 10).unwrap()),
        );
    }
    for (i, name) in [
        "Reader",
        "Default",
        "Unknown",
        "Broken",
        "Missing",
        "Ambiguous",
        "TooLarge",
    ]
    .iter()
    .enumerate()
    {
        write_role_profile_file(
            &fixture.root,
            &format!("Roles/{name}.xml"),
            &descriptor("Role", name, u8::try_from(i + 20).unwrap()),
        );
    }
    for (name, body) in [
        (
            "Reader",
            rights(
                r"<object><name>Catalog.People</name><right><name>Read</name><value>true</value></right></object>",
            ),
        ),
        ("Default", rights("")),
        (
            "Unknown",
            rights(
                r"<object><name>Catalog.People</name><right><name>FutureRight</name><value>true</value></right></object><object><name>Catalog.People.Attribute.Sub</name><right><name>Read</name><value>true</value></right></object>",
            ),
        ),
        ("Broken", "<broken>".to_owned()),
        ("Ambiguous", rights("")),
    ] {
        write_role_profile_file(
            &fixture.root,
            &format!("Roles/{name}/Ext/Rights.xml"),
            &body,
        );
    }
    let large = write_role_profile_file(&fixture.root, "Roles/TooLarge/Ext/Rights.xml", "");
    fs::OpenOptions::new()
        .write(true)
        .open(large)
        .unwrap()
        .set_len(8 * 1024 * 1024 + 1)
        .unwrap();
    fixture.write_rights();
    fixture
}

fn direct_relation_context(root: &Path, minor: u32) -> (Client, Value) {
    let mut client = Client::new(root, "ru");
    let hello = client.request(
        "initialize",
        &json!({
            "apiVersion":{"major":1,"minor":minor},"allowPropertyEdits":false,
            "client":{"name":"direct-role-relations","version":"1"}
        }),
    );
    assert_eq!(
        hello["capabilities"]["roleDirectRelations"] == true,
        minor >= 119
    );
    let open = client.request("workspace/open", &json!({
        "start":{"value":root,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false
    }));
    let project = &open["projects"][0];
    let args = json!({"sessionId":open["sessionId"],"projectId":project["projectId"],"generation":project["generation"]});
    (client, args)
}

fn relation_ids(result: &Value, key: &str) -> Vec<String> {
    result[key]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value["id"].as_str().unwrap().to_owned())
        .collect()
}

fn check_direct_relations(version: &str, build: &str, compatibility: &str) {
    let fixture = direct_relations_fixture(version, build, compatibility);
    let (mut client, args) = direct_relation_context(&fixture.root, 119);
    let mut role = args.clone();
    role["roleId"] = json!("role:Operator");
    let result = client.request("metadata/roleDirectRelations", &role);
    assert_eq!(result["complete"], true);
    assert_eq!(
        relation_ids(&result, "matches"),
        ["catalog:People", "configuration:Test"]
    );
    assert_eq!(result["matches"][1]["scope"], "configuration");
    assert_eq!(result["truncated"], false);
    let mut object = args.clone();
    object["objectId"] = json!("catalog:People");
    let result = client.request("metadata/roleDirectRelations", &object);
    assert_eq!(result["complete"], false);
    assert_eq!(result["truncated"], false);
    assert_eq!(
        relation_ids(&result, "matches"),
        ["role:Operator", "role:Reader"]
    );
    let faults: Vec<_> = result["incomplete"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| (row["id"].as_str().unwrap(), row["reason"].as_str().unwrap()))
        .collect();
    assert_eq!(
        faults,
        [
            ("role:Ambiguous", "registryAmbiguous"),
            ("role:Broken", "rightsInvalid"),
            ("role:Missing", "rightsUnavailable"),
            ("role:NoDescriptor", "descriptorUnavailable"),
            ("role:TooLarge", "rightsUnavailable")
        ]
    );
    assert_role_relation_freshness(&fixture, &mut client, &object, &role);
    assert!(
        client
            .response("metadata/roleDirectRelations", &args)
            .get("error")
            .is_some()
    );
    object["roleId"] = json!("role:Reader");
    assert!(
        client
            .response("metadata/roleDirectRelations", &object)
            .get("error")
            .is_some()
    );
    assert_eq!(
        fs::read_to_string(&fixture.body).unwrap(),
        fixture.old_rights
    );
    client.finish();

    let (mut legacy, mut old) = direct_relation_context(&fixture.root, 118);
    old["roleId"] = json!("role:Operator");
    assert_eq!(
        legacy.response("metadata/roleDirectRelations", &old)["error"]["code"],
        -32601
    );
    let plain = legacy.request("metadata/roleRights", &old);
    assert!(plain["roles"].is_array() && plain.get("matches").is_none());
    legacy.finish();
}

fn assert_role_relation_freshness(
    fixture: &NativeRoleProfile,
    client: &mut Client,
    object: &Value,
    role: &Value,
) {
    let reader = fixture
        .body
        .ancestors()
        .nth(3)
        .unwrap()
        .join("Reader/Ext/Rights.xml");
    let raw = fs::read_to_string(&reader).unwrap();
    let changed = raw.replace("Catalog.People", "Catalog.Nothing");
    fs::write(&reader, &changed).unwrap();
    let fresh = client.request("metadata/roleDirectRelations", object);
    assert_eq!(relation_ids(&fresh, "matches"), ["role:Operator"]);
    let mut nothing = object.clone();
    nothing["objectId"] = json!("catalog:Nothing");
    let added = client.request("metadata/roleDirectRelations", &nothing);
    assert_eq!(relation_ids(&added, "matches"), ["role:Reader"]);
    let mut broken = role.clone();
    broken["roleId"] = json!("role:Broken");
    let failure = client.request("metadata/roleDirectRelations", &broken);
    assert_eq!(failure["complete"], false);
    assert_eq!(failure["matches"], json!([]));
    assert_eq!(failure["incomplete"][0]["reason"], "rightsInvalid");
    assert_eq!(fs::read_to_string(&reader).unwrap(), changed);
}
#[test]
fn extension_creation_rpc_registers_a_role_without_assigning_any_rights() {
    assert_extension_creation_rpc("Customization");
    assert_extension_creation_rpc("AddOn");
}

fn assert_extension_creation_rpc(purpose: &str) {
    let stand = support::TestDir::new();
    let source = stand.0.join("src");
    fs::create_dir_all(&source).unwrap();
    fs::write(
        stand.0.join("eska.toml"),
        "[project]\ntype='extension'\n[build]\nplatform_version='8.3.27.2342'\n",
    )
    .unwrap();
    let file = source.join("Configuration.xml");
    let xml = r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="2.20"><Configuration uuid="11111111-1111-4111-8111-111111111111"><Properties><Name>Demo</Name><ConfigurationExtensionPurpose>Customization</ConfigurationExtensionPurpose><ConfigurationExtensionCompatibilityMode>Version8_3_27</ConfigurationExtensionCompatibilityMode><NamePrefix>F_</NamePrefix></Properties><ChildObjects/></Configuration></MetaDataObject>"#;
    let xml = xml.replace(">Customization<", &format!(">{purpose}<"));
    fs::write(&file, &xml).unwrap();
    let mut client = Client::new(&stand.0, "ru");
    client.request("initialize",&json!({"apiVersion":{"major":1,"minor":120},"client":{"name":"roles","version":"1"},"allowPropertyEdits":true}));
    let open = client.request("workspace/open",&json!({"start":{"value":stand.0,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
    let project = &open["projects"][0];
    let mut ctx = json!({"sessionId":open["sessionId"],"projectId":project["projectId"],"generation":project["generation"]});
    let schema = client.request("metadata/objectSchema", &ctx);
    assert!(schema["kinds"].as_array().unwrap().contains(&json!("Role")));
    assert_eq!(schema["namePrefix"], "F_");
    let mut request = ctx.clone();
    request["request"] = json!({"operation":"create","kind":"Role","name":"F_Review"});
    let preview = client.request("metadata/previewObject", &request);
    assert_eq!(preview["objectId"], "role:F_Review");
    assert_eq!(preview["files"].as_array().unwrap().len(), 3);
    assert_eq!(fs::read_to_string(&file).unwrap(), xml);
    let payload = source.join("Roles/F_Review/Ext/Rights.xml");
    assert!(!payload.exists());
    ctx["prepared"] = preview["prepared"].clone();
    let mut forged = ctx.clone();
    forged["prepared"]["expectedOutputSnapshot"] = "wrong".into();
    assert!(client.response("metadata/applyObject", &forged)["error"].is_object());
    assert!(!payload.exists());
    let applied = client.request("metadata/applyObject", &ctx);
    assert_eq!(applied["objectId"], "role:F_Review");
    let rights = fs::read_to_string(payload).unwrap();
    assert!(rights.contains("<setForNewObjects>false</setForNewObjects>"));
    assert!(!rights.contains("<object>") && !rights.contains("<right>"));
    assert!(
        fs::read_to_string(file)
            .unwrap()
            .contains("<Role>F_Review</Role>")
    );
    assert!(client.response("metadata/applyObject", &ctx)["error"].is_object());
    client.finish();
}

fn legacy_role_session(root: &Path, locale: &str) -> (Client, Value) {
    let mut client = Client::new(root, locale);
    let hello = client.request(
        "initialize",
        &json!({
            "apiVersion":{"major":1,"minor":86},
            "client":{"name":"legacy-role-client","version":"1"},
            "allowPropertyEdits":true
        }),
    );
    assert_eq!(hello["capabilities"]["roleRightsEditor"], true);
    let open = client.request(
        "workspace/open",
        &json!({
            "start":{"value":root,"encoding":"utf-8"},
            "selection":{"kind":"current"},"diskCache":false
        }),
    );
    let project = &open["projects"][0];
    let request = json!({
        "sessionId":open["sessionId"],"projectId":project["projectId"],
        "generation":project["generation"],"objectId":"catalog:People","roleId":"role:Operator"
    });
    (client, request)
}

#[test]
fn role_rights_rpc_keeps_legacy_contract_for_old_clients_and_ignores_cli_negotiation() {
    for locale in ["ru", "en"] {
        let (_dir, root, rights, _object, _xml, initial) = role_review_fixture("2.22");
        let (mut client, mut request) = legacy_role_session(&root, locale);
        let old = client.request("metadata/roleRights", &request);
        assert!(old.get("discovery").is_none());
        assert!(old["paths"].is_array());
        assert!(old["rights"].as_array().unwrap().iter().all(|row| {
            row.get("requires").is_none() && row.get("enabledDependents").is_none()
        }));
        request["discoveryVersion"] = json!(1);
        assert_eq!(client.request("metadata/roleRights", &request), old);
        request["snapshot"] = old["snapshot"].clone();
        request["changes"] = json!([{"name":"View","enabled":true},{"name":"Edit","enabled":true}]);
        let error = client.response("metadata/roleRightsPreview", &request);
        assert_eq!(error["error"]["data"]["kind"], "object_invalid");
        assert_eq!(
            error["error"]["data"]["details"],
            json!({
                "field":"rights","reason":"role_right_dependencies","right":"Edit","missing":["Update"]
            })
        );
        assert_eq!(fs::read_to_string(&rights).unwrap(), initial);
        client.finish();
    }
}

#[test]
fn legacy_role_rights_rpc_keeps_short_source_errors() {
    for locale in ["ru", "en"] {
        for missing in [true, false] {
            let (_dir, root, rights, _, _, initial) = role_review_fixture("2.20");
            let descriptor = root.join("src/Roles/Operator.xml");
            let mut role = fs::read_to_string(&descriptor).unwrap();
            if missing {
                fs::remove_file(&rights).unwrap();
            } else {
                role = role.replace("2.20", "2.22");
                fs::write(&descriptor, &role).unwrap();
            }
            let (mut client, request) = legacy_role_session(&root, locale);
            let reply = client.response("metadata/roleRights", &request);
            assert_eq!(
                reply["error"],
                json!({
                    "code":-32000,"message":"Request failed",
                    "data":{
                        "sessionId":request["sessionId"],"projectId":request["projectId"],
                        "generation":request["generation"],"kind":"object_invalid",
                        "details":{"field":"rights","reason":"unsupported_role_rights"}
                    }
                })
            );
            client.finish();
            assert_eq!(fs::read_to_string(descriptor).unwrap(), role);
            if missing {
                assert!(!rights.exists());
            } else {
                assert_eq!(fs::read_to_string(rights).unwrap(), initial);
            }
        }
    }
}

#[test]
fn legacy_role_rights_rpc_matches_frozen_audit_read_and_short_error_data() {
    for locale in ["ru", "en"] {
        let stand = support::TestDir::new();
        legacy_rpc_bodies(
            &stand.0,
            locale,
            Path::new(env!("CARGO_BIN_EXE_eska-project")),
        );
    }
}

#[test]
#[ignore = "requires the independently verified project binary from the discovery audit"]
fn legacy_rpc_binary_matrix_matches_original_bodies_on_the_same_checkout() {
    let baseline = PathBuf::from(std::env::var_os("ESKA_BASELINE_PROJECT").unwrap());
    let current = Path::new(env!("CARGO_BIN_EXE_eska-project"));
    for locale in ["ru", "en"] {
        let stand = support::TestDir::new();
        let old = legacy_rpc_bodies(&stand.0, locale, &baseline);
        let new = legacy_rpc_bodies(&stand.0, locale, current);
        assert_eq!(old, new);
    }
}

fn legacy_rpc_bodies(root: &Path, locale: &str, binary: &Path) -> [Vec<u8>; 3] {
    let files: Value = serde_json::from_str(include_str!(
        "../../../../tests/fixtures/role-rights-discovery/synthetic.json"
    ))
    .unwrap();
    let frozen: Value = serde_json::from_str(include_str!(
        "../../../../tests/fixtures/role-rights-discovery/legacy-responses.json"
    ))
    .unwrap();
    let old_read: Value =
        serde_json::from_str(frozen["rights.read"]["stdout"].as_str().unwrap()).unwrap();
    let old_error: Value =
        serde_json::from_str(frozen["rights.updateOnly"]["stdout"].as_str().unwrap()).unwrap();
    for (path, content) in files.as_object().unwrap() {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content.as_str().unwrap()).unwrap();
    }
    let (send, received) = mpsc::channel();
    let mut client = Client::launch(root, locale, None, binary, Some(send));
    // The reader sends the raw body first. Ignore notifications and earlier replies.
    let body = |id: u32| {
        received
            .try_iter()
            .find(|bytes| {
                let value: Value = serde_json::from_slice(bytes).unwrap();
                value["id"] == id && value.get("method").is_none()
            })
            .unwrap()
    };
    client.request(
        "initialize",
        &json!({
            "apiVersion":{"major":1,"minor":86},
            "client":{"name":"frozen-legacy-role-client","version":"1"},
            "allowPropertyEdits":true
        }),
    );
    let open = client.request(
        "workspace/open",
        &json!({
            "start":{"value":root,"encoding":"utf-8"},
            "selection":{"kind":"current"},"diskCache":false
        }),
    );
    let project = &open["projects"][0];
    let mut request = json!({
        "sessionId":open["sessionId"],"projectId":project["projectId"],
        "generation":project["generation"],"objectId":"catalog:Items","roleId":"role:Operator"
    });
    let read = client.request("metadata/roleRights", &request);
    let mut expected = old_read["result"].clone();
    expected["snapshot"] = read["snapshot"].clone();
    // RPC uses its existing typed path DTO instead of the CLI's path strings.
    expected["paths"] = json!(
        old_read["result"]["paths"]
            .as_array()
            .unwrap()
            .iter()
            .map(|path| {
                let path = match path.as_str().unwrap() {
                    "Catalogs/Items.xml" => Path::new("Catalogs").join("Items.xml"),
                    "Roles/Operator.xml" => Path::new("Roles").join("Operator.xml"),
                    "Roles/Operator/Ext/Rights.xml" => {
                        Path::new("Roles").join("Operator").join("Ext/Rights.xml")
                    }
                    other => PathBuf::from(other),
                };
                json!({"encoding":"utf-8","value":path})
            })
            .collect::<Vec<_>>()
    );
    // RPC adds the current session envelope to the legacy CLI payload.
    for key in ["sessionId", "projectId", "generation"] {
        expected[key] = request[key].clone();
    }
    expected["eventSequence"] = project["eventSequence"].clone();
    let read_body = body(client.serial);
    let envelope = json!({"id":client.serial,"jsonrpc":"2.0","result":expected});
    assert_eq!(read_body, serde_json::to_vec(&envelope).unwrap());
    request["snapshot"] = read["snapshot"].clone();
    request["changes"] = json!([{"name":"Update","enabled":false}]);
    let error = client.response("metadata/roleRightsPreview", &request);
    let error_body = body(client.serial);
    check_legacy_rpc_error(client.serial, &request, &old_error, &error, &error_body);
    for (path, content) in files.as_object().unwrap() {
        assert_eq!(
            fs::read(root.join(path)).unwrap(),
            content.as_str().unwrap().as_bytes()
        );
    }
    request["changes"] = json!([{"name":"Update","enabled":false},{"name":"Edit","enabled":false}]);
    let preview = client.response("metadata/roleRightsPreview", &request);
    assert_eq!(preview["result"]["changed"], true);
    let preview_body = body(client.serial);
    assert_eq!(preview_body, serde_json::to_vec(&preview).unwrap());
    client.finish();
    [read_body, error_body, preview_body]
}

fn check_legacy_rpc_error(
    serial: u32,
    request: &Value,
    old_error: &Value,
    error: &Value,
    error_body: &[u8],
) {
    let mut data = old_error["error"].clone();
    for key in ["sessionId", "projectId", "generation"] {
        data[key] = request[key].clone();
    }
    let envelope = json!({
        "id":serial, "jsonrpc":"2.0",
        "error":{"code":-32000, "message":"Request failed", "data":data}
    });
    assert_eq!(error_body, serde_json::to_vec(&envelope).unwrap());
    let mut domain = error["error"]["data"].clone();
    for key in ["sessionId", "projectId", "generation"] {
        assert_eq!(
            domain.as_object_mut().unwrap().remove(key).as_ref(),
            Some(&request[key])
        );
    }
    let actual = serde_json::to_vec(&domain).unwrap();
    assert_eq!(actual, serde_json::to_vec(&old_error["error"]).unwrap());
    assert_eq!(actual, b"{\"details\":{\"field\":\"rights\",\"reason\":\"role_right_dependencies\"},\"kind\":\"object_invalid\"}");
}
