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
    assert!(
        state["result"]["rights"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["declared"] == true)
    );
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
    assert_eq!(
        verified["result"]["changes"],
        json!([{"name":"View","before":true,"after":false}])
    );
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

#[test]
fn cli_role_rights_keeps_absent_deletion_distinct_from_explicit_false() {
    check_absent_deletion(
        "2.20",
        "8.3.27.2342",
        "<CompatibilityMode>Version8_3_27</CompatibilityMode>",
    );
    check_absent_deletion(
        "2.22",
        "8.5.4.2072",
        "<CompatibilityMode>Version8_5_4</CompatibilityMode><ConfigurationExtensionCompatibilityMode>Version8_5_4</ConfigurationExtensionCompatibilityMode><InterfaceCompatibilityMode>Taxi</InterfaceCompatibilityMode>",
    );
}

fn check_absent_deletion(version: &str, build: &str, modes: &str) {
    let stand = TestDir::new();
    let root = &stand.0;
    let src = root.join("src");
    let rights = src.join("Roles/Operator/Ext/Rights.xml");
    fs::create_dir_all(rights.parent().unwrap()).unwrap();
    fs::create_dir_all(src.join("Catalogs")).unwrap();
    fs::write(
        root.join("eska.toml"),
        format!(
            "[project]\ntype='configuration'
[build]\nplatform_version='{build}'\n"
        ),
    )
    .unwrap();
    let xml = |inner: &str| {
        format!(
            r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="{version}">{inner}</MetaDataObject>"#
        )
    };
    fs::write(src.join("Configuration.xml"), xml(&format!(r#"<Configuration uuid="11111111-1111-4111-8111-111111111111"><Properties><Name>Test</Name>{modes}</Properties><ChildObjects><Role>Operator</Role><Catalog>People</Catalog></ChildObjects></Configuration>"#))).unwrap();
    fs::write(src.join("Catalogs/People.xml"), xml(r#"<Catalog uuid="22222222-2222-4222-8222-222222222222"><Properties><Name>People</Name></Properties></Catalog>"#)).unwrap();
    fs::write(src.join("Roles/Operator.xml"), xml(r#"<Role uuid="33333333-3333-4333-8333-333333333333"><Properties><Name>Operator</Name></Properties></Role>"#)).unwrap();
    let initial = format!(
        r#"<Rights xmlns="http://v8.1c.ru/8.2/roles" version="{version}"><setForNewObjects>false</setForNewObjects><object><name>Catalog.People</name><right><name>Read</name><value>true</value></right></object></Rights>"#
    );
    fs::write(&rights, &initial).unwrap();
    let read = || {
        success(
            &command(root, "en")
                .args([
                    "metadata",
                    "role-rights",
                    "--object",
                    "catalog:People",
                    "--role",
                    "role:Operator",
                ])
                .output()
                .unwrap(),
        )
    };
    let initial_state = read();
    let delete = initial_state["result"]["rights"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["name"] == "Delete")
        .unwrap();
    assert_eq!(delete["declared"], false);
    assert_eq!(delete["enabled"], false);
    assert_eq!(delete["editable"], true);
    let request = root.join("request.json");
    let run = |op, input: &serde_json::Value| {
        fs::write(&request, input.to_string()).unwrap();
        command(root, "en")
            .args(["metadata", op])
            .arg(&request)
            .output()
            .unwrap()
    };
    let mut args = json!({"schemaVersion":1,"objectId":"catalog:People","roleId":"role:Operator",
    "snapshot":initial_state["result"]["snapshot"],"changes":[
        {"name":"Delete","enabled":false},
        {"name":"InteractiveSetDeletionMark","enabled":false},
        {"name":"InteractiveClearDeletionMark","enabled":false},
        {"name":"InteractiveDeleteMarked","enabled":false}
    ]});
    let no_write = success(&run("role-rights-preview", &args));
    assert_eq!(no_write["result"]["changes"], json!([]));
    assert_eq!(no_write["result"]["changed"], false);
    args["changes"][0]["enabled"] = json!(true);
    let add = success(&run("role-rights-preview", &args));
    assert_eq!(
        add["result"]["changes"],
        json!([{"name":"Delete","before":null,"after":true}])
    );
    assert_eq!(fs::read_to_string(&rights).unwrap(), initial);
    args["outputSnapshot"] = add["result"]["outputSnapshot"].clone();
    success(&run("role-rights-apply", &args));
    assert!(!run("role-rights-apply", &args).status.success());
    args["snapshot"] = read()["result"]["snapshot"].clone();
    args["changes"][0]["enabled"] = json!(false);
    let disable = success(&run("role-rights-preview", &args));
    assert_eq!(
        disable["result"]["changes"],
        json!([{"name":"Delete","before":true,"after":false}])
    );
    args["outputSnapshot"] = disable["result"]["outputSnapshot"].clone();
    success(&run("role-rights-apply", &args));
    assert_eq!(
        fs::read_to_string(&rights).unwrap(),
        initial.replace(
            "</object>",
            "<right><name>Delete</name><value>false</value></right></object>"
        )
    );
}

#[test]
fn cli_configuration_rights_create_only_the_checked_global_scope() {
    check_configuration_rights(
        "2.20",
        "8.3.27.2342",
        "<CompatibilityMode>Version8_3_27</CompatibilityMode>",
    );
    check_configuration_rights(
        "2.22",
        "8.5.4.2072",
        "<CompatibilityMode>Version8_5_4</CompatibilityMode><ConfigurationExtensionCompatibilityMode>Version8_5_4</ConfigurationExtensionCompatibilityMode><InterfaceCompatibilityMode>Taxi</InterfaceCompatibilityMode>",
    );
}

fn check_configuration_rights(version: &str, build: &str, modes: &str) {
    let stand = TestDir::new();
    let root = &stand.0;
    let src = root.join("src");
    let rights = src.join("Roles/Operator/Ext/Rights.xml");
    fs::create_dir_all(rights.parent().unwrap()).unwrap();
    fs::write(
        root.join("eska.toml"),
        format!("[project]\ntype='configuration'\n[build]\nplatform_version='{build}'\n"),
    )
    .unwrap();
    let xml = |inner: &str| {
        format!(
            r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="{version}">{inner}</MetaDataObject>"#
        )
    };
    let config = xml(&format!(
        r#"<Configuration uuid="11111111-1111-4111-8111-111111111111"><Properties><Name>Test</Name>{modes}</Properties><ChildObjects><Role>Operator</Role></ChildObjects></Configuration>"#,
    ));
    fs::write(src.join("Configuration.xml"), &config).unwrap();
    fs::write(src.join("Roles/Operator.xml"), xml(r#"<Role uuid="22222222-2222-4222-8222-222222222222"><Properties><Name>Operator</Name></Properties></Role>"#)).unwrap();
    let initial = format!(
        r#"<Rights xmlns="http://v8.1c.ru/8.2/roles" version="{version}"><setForNewObjects>false</setForNewObjects><object><name>Configuration.Other</name><right><name>ThinClient</name><value>false</value></right></object></Rights>"#
    );
    fs::write(&rights, &initial).unwrap();
    let read = |object: Option<&str>| {
        let mut call = command(root, "en");
        call.args(["metadata", "role-rights", "--role", "role:Operator"]);
        if let Some(id) = object {
            call.args(["--object", id]);
        }
        call.output().unwrap()
    };
    let directory = success(&read(None));
    let objects = directory["result"]["objects"].as_array().unwrap();
    let id = objects
        .iter()
        .find(|row| row["scope"] == "configuration")
        .unwrap()["id"]
        .as_str()
        .unwrap();
    assert!(!read(Some("configuration:Other")).status.success());
    let state = success(&read(Some(id)));
    assert_eq!(state["result"]["scope"], "configuration");
    let rows = state["result"]["rights"].as_array().unwrap();
    assert_eq!(rows.len(), 24);
    let thin = rows.iter().find(|row| row["name"] == "ThinClient").unwrap();
    assert_eq!(thin["caption"]["en-US"], "Thin client");
    assert_eq!(thin["category"], "clients");
    assert_eq!(thin["declared"], false);
    let request = root.join("request.json");
    let run = |op, input: &serde_json::Value| {
        fs::write(&request, input.to_string()).unwrap();
        command(root, "en")
            .args(["metadata", op])
            .arg(&request)
            .output()
            .unwrap()
    };
    let mut args = json!({"schemaVersion":1,"objectId":id,"roleId":"role:Operator","snapshot":state["result"]["snapshot"],
        "changes":[{"name":"ThinClient","enabled":true}]});
    let preview = success(&run("role-rights-preview", &args));
    assert_eq!(
        preview["result"]["changes"],
        json!([{"name":"ThinClient","before":null,"after":true}])
    );
    assert_eq!(fs::read_to_string(&rights).unwrap(), initial);
    args["outputSnapshot"] = preview["result"]["outputSnapshot"].clone();
    let concurrent_xml = initial.replace("</Rights>", "<!-- changed -->\n</Rights>");
    fs::write(&rights, &concurrent_xml).unwrap();
    assert!(!run("role-rights-apply", &args).status.success());
    assert_eq!(fs::read_to_string(&rights).unwrap(), concurrent_xml);
    fs::write(&rights, &initial).unwrap();
    success(&run("role-rights-apply", &args));
    assert_eq!(
        fs::read_to_string(&rights).unwrap(),
        initial.replace("</Rights>", "<object><name>Configuration.Test</name><right><name>ThinClient</name><value>true</value></right></object></Rights>")
    );
    assert_eq!(
        fs::read_to_string(src.join("Configuration.xml")).unwrap(),
        config
    );
}

#[test]
fn cli_role_rights_create_the_registry_selected_object_scope() {
    check_object_scope(
        "InformationRegister",
        "information-register",
        "<WriteMode>Independent</WriteMode><InformationRegisterPeriodicity>Day</InformationRegisterPeriodicity>",
        "Read",
        4,
    );
    check_object_scope(
        "AccumulationRegister",
        "accumulation-register",
        "<RegisterType>Balance</RegisterType>",
        "Read",
        4,
    );
    check_object_scope(
        "AccumulationRegister",
        "accumulation-register",
        "<RegisterType>Turnovers</RegisterType>",
        "Read",
        4,
    );
    check_object_scope(
        "InformationRegister",
        "information-register",
        "<WriteMode>Independent</WriteMode><InformationRegisterPeriodicity>Nonperiodical</InformationRegisterPeriodicity>",
        "Read",
        4,
    );
    check_object_scope(
        "AccountingRegister",
        "accounting-register",
        "<Correspondence>false</Correspondence><ChartOfAccounts>ChartOfAccounts.Plan</ChartOfAccounts>",
        "Read",
        4,
    );
    check_object_scope(
        "CalculationRegister",
        "calculation-register",
        "<Periodicity>Month</Periodicity><ActionPeriod>false</ActionPeriod><BasePeriod>false</BasePeriod><Schedule/><ScheduleValue/><ScheduleDate/><ChartOfCalculationTypes>ChartOfCalculationTypes.Plan</ChartOfCalculationTypes>",
        "Read",
        4,
    );
    check_object_scope(
        "ChartOfAccounts",
        "chart-of-accounts",
        "<UseStandardCommands>true</UseStandardCommands><MaxExtDimensionCount>0</MaxExtDimensionCount><ExtDimensionTypes/>",
        "Read",
        11,
    );
    check_object_scope(
        "ChartOfCalculationTypes",
        "chart-of-calculation-types",
        "<UseStandardCommands>true</UseStandardCommands><DependenceOnCalculationTypes>DontUse</DependenceOnCalculationTypes><ActionPeriodUse>false</ActionPeriodUse><BaseCalculationTypes/>",
        "Read",
        11,
    );
    check_object_scope(
        "DocumentJournal",
        "document-journal",
        r#"<UseStandardCommands>true</UseStandardCommands><RegisteredDocuments xmlns:xr="http://v8.1c.ru/8.3/xcf/readable" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"><xr:Item xsi:type="xr:MDObjectRef">Document.Member</xr:Item></RegisteredDocuments>"#,
        "Read",
        2,
    );
    check_object_scope(
        "ExchangePlan",
        "exchange-plan",
        "<DistributedInfoBase>false</DistributedInfoBase><IncludeConfigurationExtensions>false</IncludeConfigurationExtensions><UseStandardCommands>false</UseStandardCommands>",
        "Read",
        6,
    );
    check_object_scope("Subsystem", "subsystem", "", "View", 1);
    check_object_scope("Report", "report", "", "Use", 2);
    check_object_scope("DataProcessor", "data-processor", "", "Use", 2);
}

fn check_object_scope(kind: &str, id_kind: &str, profile: &str, first_right: &str, count: usize) {
    let stand = TestDir::new();
    let root = &stand.0;
    let (src, rights, config, initial) = object_scope_fixture(root, kind, profile);
    let read = |object: Option<&str>| {
        let mut call = command(root, "en");
        call.args(["metadata", "role-rights", "--role", "role:Operator"]);
        if let Some(id) = object {
            call.args(["--object", id]);
        }
        call.output().unwrap()
    };
    let directory = success(&read(None));
    let objects = directory["result"]["objects"].as_array().unwrap();
    let id = objects
        .iter()
        .find(|row| row["scope"] == "object" && row["kind"] == kind)
        .unwrap()["id"]
        .as_str()
        .unwrap();
    assert!(!read(Some(&format!("{id_kind}:Other"))).status.success());
    let state = success(&read(Some(id)));
    assert_eq!(state["result"]["scope"], "object");
    let rows = state["result"]["rights"].as_array().unwrap();
    assert_eq!(rows.len(), count);
    let right = rows.iter().find(|row| row["name"] == first_right).unwrap();
    assert_eq!(right["declared"], false);
    assert_eq!(right["editable"], true);
    let request = root.join("request.json");
    let run = |op, input: &serde_json::Value| {
        fs::write(&request, input.to_string()).unwrap();
        command(root, "en")
            .args(["metadata", op])
            .arg(&request)
            .output()
            .unwrap()
    };
    let mut args = json!({"schemaVersion":1,"objectId":id,"roleId":"role:Operator","snapshot":state["result"]["snapshot"],
        "changes":[{"name":first_right,"enabled":true}]});
    let preview = success(&run("role-rights-preview", &args));
    assert_eq!(
        preview["result"]["changes"],
        json!([{"name":first_right,"before":null,"after":true}])
    );
    assert_eq!(fs::read_to_string(&rights).unwrap(), initial);
    args["outputSnapshot"] = preview["result"]["outputSnapshot"].clone();
    let concurrent_xml = initial.replace("</Rights>", "<!-- changed -->\n</Rights>");
    fs::write(&rights, &concurrent_xml).unwrap();
    assert!(!run("role-rights-apply", &args).status.success());
    assert_eq!(fs::read_to_string(&rights).unwrap(), concurrent_xml);
    fs::write(&rights, initial).unwrap();
    success(&run("role-rights-apply", &args));
    assert_eq!(
        fs::read_to_string(&rights).unwrap(),
        initial.replace("</Rights>", &format!("<object><name>{kind}.TestSubject</name><right><name>{first_right}</name><value>true</value></right></object></Rights>"))
    );
    assert_eq!(
        fs::read_to_string(src.join("Configuration.xml")).unwrap(),
        config
    );
}

fn object_scope_fixture(
    root: &std::path::Path,
    kind: &str,
    profile: &str,
) -> (std::path::PathBuf, std::path::PathBuf, String, &'static str) {
    const INITIAL: &str = r#"<Rights xmlns="http://v8.1c.ru/8.2/roles" version="2.20"><setForNewObjects>false</setForNewObjects><object><name>Configuration.Other</name><right><name>ThinClient</name><value>false</value></right></object></Rights>"#;
    let src = root.join("src");
    let rights = src.join("Roles/Operator/Ext/Rights.xml");
    fs::create_dir_all(rights.parent().unwrap()).unwrap();
    let folder = match kind {
        "ChartOfAccounts" => "ChartsOfAccounts".to_owned(),
        "ChartOfCalculationTypes" => "ChartsOfCalculationTypes".to_owned(),
        _ => format!("{kind}s"),
    };
    fs::create_dir_all(src.join(&folder)).unwrap();
    fs::write(
        root.join("eska.toml"),
        "[project]\ntype='configuration'\n[build]\nplatform_version='8.3.27.2342'\n",
    )
    .unwrap();
    let xml = |inner: &str| {
        format!(
            r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="2.20">{inner}</MetaDataObject>"#
        )
    };
    let chart_tag = match kind {
        "AccountingRegister" => Some("ChartOfAccounts"),
        "CalculationRegister" => Some("ChartOfCalculationTypes"),
        _ => None,
    };
    let chart_registration = chart_tag.map_or_else(String::new, |tag| {
        let folder = src.join(if tag == "ChartOfAccounts" { "ChartsOfAccounts" } else { "ChartsOfCalculationTypes" });
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("Plan.xml"),xml(&format!(r#"<{tag} uuid="44444444-4444-4444-8444-444444444444"><Properties><Name>Plan</Name></Properties></{tag}>"#))).unwrap();
        format!("<{tag}>Plan</{tag}>")
    });
    let registered_member = if matches!(kind, "DocumentJournal" | "ExchangePlan") {
        fs::create_dir_all(src.join("Documents")).unwrap();
        fs::write(src.join("Documents/Member.xml"),xml(r#"<Document uuid="55555555-5555-4555-8555-555555555555"><Properties><Name>Member</Name></Properties></Document>"#)).unwrap();
        "<Document>Member</Document>"
    } else {
        ""
    };
    let config = xml(&format!(
        r#"<Configuration uuid="11111111-1111-4111-8111-111111111111"><Properties><Name>Test</Name><CompatibilityMode>Version8_3_27</CompatibilityMode></Properties><ChildObjects><Role>Operator</Role><{kind}>TestSubject</{kind}>{chart_registration}{registered_member}</ChildObjects></Configuration>"#,
    ));
    fs::write(src.join("Configuration.xml"), &config).unwrap();
    fs::write(src.join("Roles/Operator.xml"), xml(r#"<Role uuid="22222222-2222-4222-8222-222222222222"><Properties><Name>Operator</Name></Properties></Role>"#)).unwrap();
    fs::write(src.join(format!("{folder}/TestSubject.xml")), xml(&format!(r#"<{kind} uuid="33333333-3333-4333-8333-333333333333"><Properties><Name>TestSubject</Name>{profile}</Properties></{kind}>"#))).unwrap();
    if kind == "ExchangePlan" {
        let extent = src.join("ExchangePlans/TestSubject/Ext");
        fs::create_dir_all(&extent).unwrap();
        fs::write(extent.join("Content.xml"), r#"<ExchangePlanContent xmlns="http://v8.1c.ru/8.3/xcf/extrnprops" version="2.20"><Item><Metadata>Document.Member</Metadata><AutoRecord>Deny</AutoRecord></Item></ExchangePlanContent>"#).unwrap();
    }
    fs::write(&rights, INITIAL).unwrap();
    (src, rights, config, INITIAL)
}

fn cli_restriction_fixture(rights: &'static str) -> (TestDir, [(&'static str, &'static str); 4]) {
    let dir = TestDir::new();
    let root = &dir.0;
    let src = root.join("src");
    let parts = [
        (
            "Configuration.xml",
            r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="2.20"><Configuration uuid="11111111-1111-4111-8111-111111111111"><Properties><Name>Test</Name><CompatibilityMode>Version8_3_27</CompatibilityMode><ConfigurationExtensionCompatibilityMode>Version8_3_27</ConfigurationExtensionCompatibilityMode><InterfaceCompatibilityMode>Taxi</InterfaceCompatibilityMode></Properties><ChildObjects><Role>Operator</Role><Document>Заявка</Document></ChildObjects></Configuration></MetaDataObject>"#,
        ),
        (
            "Roles/Operator.xml",
            r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="2.20"><Role uuid="22222222-2222-4222-8222-222222222222"><Properties><Name>Operator</Name></Properties></Role></MetaDataObject>"#,
        ),
        (
            "Documents/Заявка.xml",
            include_str!("../fixtures/role-rights-document-input-string-2.20/Заявка.xml"),
        ),
        ("Roles/Operator/Ext/Rights.xml", rights),
    ];
    for (rel, text) in parts {
        let path = src.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    fs::write(
        root.join("eska.toml"),
        "[project]\ntype='configuration'\n[build]\nplatform_version='8.3.27.2342'\n",
    )
    .unwrap();
    (dir, parts)
}

#[test]
fn cli_role_restrictions_reads_the_selected_native_role_without_writes() {
    let (dir, parts) = cli_restriction_fixture(include_str!(
        "../fixtures/role-restrictions-2.20/local-template-call.xml"
    ));
    let root = &dir.0;
    let src = root.join("src");
    let run = |args: &[&str]| {
        command(root, "en")
            .args(["metadata", "role-rights"])
            .args(args)
            .output()
            .unwrap()
    };
    let old = success(&run(&[
        "--object",
        "document:Заявка",
        "--role",
        "role:Operator",
    ]));
    assert!(
        !old["result"]
            .as_object()
            .unwrap()
            .contains_key("restrictions")
    );
    let new = success(&run(&[
        "--object",
        "document:Заявка",
        "--role",
        "role:Operator",
        "--restrictions",
    ]));
    assert_eq!(
        new["result"]["restrictions"]["rights"][0]["blocks"][0]["templateReference"],
        json!({"name":"ProbeRule","provenance":"localDefinition"})
    );
    assert_eq!(new["result"]["restrictions"]["writable"], false);
    assert!(!run(&["--restrictions"]).status.success());
    for (rel, text) in parts {
        assert_eq!(fs::read(src.join(rel)).unwrap(), text.as_bytes());
    }
}

#[test]
fn cli_role_restriction_requires_an_exact_review_and_writes_only_rights_xml() {
    let old = include_str!("../fixtures/role-restrictions-2.20/write-fieldless-before.xml");
    let expected = include_str!("../fixtures/role-restrictions-2.20/write-fieldless-after.xml");
    let (dir, parts) = cli_restriction_fixture(old);
    let root = &dir.0;
    let read = command(root, "en")
        .args([
            "metadata",
            "role-rights",
            "--object",
            "document:Заявка",
            "--role",
            "role:Operator",
            "--restrictions",
        ])
        .output()
        .unwrap();
    let snapshot = success(&read)["result"]["snapshot"].clone();
    let mut request = json!({"schemaVersion":1,"objectId":"document:Заявка",
        "roleId":"role:Operator","snapshot":snapshot,
        "change":{"blockIndex":0,"before":"ГДЕ ИСТИНА","condition":"ГДЕ ЛОЖЬ"}});
    let rights = root.join("src/Roles/Operator/Ext/Rights.xml");
    let run = |method, request: &serde_json::Value| {
        let path = root.join("request.json");
        fs::write(&path, request.to_string()).unwrap();
        command(root, "en")
            .args(["metadata", method])
            .arg(&path)
            .output()
            .unwrap()
    };
    assert!(!run("role-restriction-apply", &request).status.success());
    let planned = success(&run("role-restriction-preview", &request));
    assert_eq!(fs::read_to_string(&rights).unwrap(), old);
    assert_eq!(planned["result"]["paths"].as_array().unwrap().len(), 1);
    request["outputSnapshot"] = planned["result"]["outputSnapshot"].clone();
    let mut wrong = request.clone();
    wrong["change"]["before"] = json!("#ProbeRule()");
    assert!(!run("role-restriction-apply", &wrong).status.success());
    assert_eq!(fs::read_to_string(&rights).unwrap(), old);
    success(&run("role-restriction-apply", &request));
    assert!(!run("role-restriction-apply", &request).status.success());
    assert_eq!(fs::read_to_string(&rights).unwrap(), expected);
    for (rel, text) in parts {
        if rel != "Roles/Operator/Ext/Rights.xml" {
            assert_eq!(
                fs::read(root.join("src").join(rel)).unwrap(),
                text.as_bytes()
            );
        }
    }
}

#[test]
fn cli_role_restrictions_reads_native_windows_xml_without_writes() {
    let rights = include_str!("../fixtures/role-restrictions-2.22/explicit-false.xml");
    let (dir, parts) = cli_restriction_fixture(rights);
    let root = &dir.0;
    let src = root.join("src");
    let config = parts[0]
        .1
        .replace("2.20", "2.22")
        .replace("Version8_3_27", "Version8_5_4");
    let role = parts[1].1.replace("2.20", "2.22");
    let document = include_str!("../fixtures/role-restrictions-2.22/Заявка.xml");
    let manifest = root.join("eska.toml");
    let version = "[project]\ntype='configuration'\n[build]\nplatform_version='8.5.4.2072'\n";
    fs::write(&manifest, version).unwrap();
    let files = [
        (parts[0].0, config.as_str()),
        (parts[1].0, role.as_str()),
        (parts[2].0, document),
        (parts[3].0, rights),
    ];
    for (path, text) in files {
        fs::write(src.join(path), text).unwrap();
    }
    let run = |extended| {
        let mut cmd = command(root, "en");
        cmd.args([
            "metadata",
            "role-rights",
            "--object",
            "document:Заявка",
            "--role",
            "role:Operator",
        ]);
        if extended {
            cmd.arg("--restrictions");
        }
        cmd.output().unwrap()
    };
    let old = success(&run(false));
    let mut read = success(&run(true));
    let detail = read["result"]
        .as_object_mut()
        .unwrap()
        .remove("restrictions")
        .unwrap();
    assert_eq!(old, read);
    assert_eq!(
        detail["rights"][0]["blocks"][0]["fields"],
        json!(["Number", "Ref"])
    );
    let denied = read["result"]["rights"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["name"] == "Read")
        .unwrap();
    assert_eq!(denied["declared"], true);
    assert_eq!(denied["enabled"], false);
    fs::write(&manifest, version.replace("8.5.4.2072", "8.5.4.2028")).unwrap();
    assert!(run(false).status.success());
    assert!(!run(true).status.success());
    for (path, text) in files {
        assert_eq!(fs::read(src.join(path)).unwrap(), text.as_bytes());
    }
}

#[test]
fn cli_role_direct_relations_reads_explicit_false_rls_without_writes() {
    let body = include_str!("../fixtures/role-restrictions-2.20/explicit-false.xml");
    let (dir, parts) = cli_restriction_fixture(body);
    let root = &dir.0;
    let run = |args: &[&str]| {
        command(root, "en")
            .args(["metadata", "role-direct-relations"])
            .args(args)
            .output()
            .unwrap()
    };
    let objects = success(&run(&["--role", "role:Operator"]));
    assert_eq!(objects["result"]["complete"], true);
    assert_eq!(objects["result"]["matches"][0]["id"], "document:Заявка");
    let roles = success(&run(&["--object", "document:Заявка"]));
    assert_eq!(roles["result"]["complete"], true);
    assert_eq!(roles["result"]["matches"][0]["id"], "role:Operator");
    assert!(!run(&[]).status.success());
    assert!(
        !run(&["--role", "role:Operator", "--object", "document:Заявка"])
            .status
            .success()
    );
    for (rel, text) in parts {
        assert_eq!(
            fs::read(root.join("src").join(rel)).unwrap(),
            text.as_bytes()
        );
    }
}
