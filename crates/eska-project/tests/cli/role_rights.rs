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
    let read = |discovery: bool| {
        let mut cmd = command(root, "en");
        cmd.args([
            "metadata",
            "role-rights",
            "--object",
            "catalog:F_Catalog",
            "--role",
            "role:F_Role",
        ]);
        if discovery {
            cmd.arg("--discovery-version=1");
        }
        cmd.output().unwrap()
    };
    for discovery in [false, true] {
        let output = read(discovery);
        assert_eq!(output.status.code(), Some(1));
        assert_eq!(output.stderr, [] as [u8; 0]);
        let failure: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(
            failure["error"]["details"]["reason"],
            "unsupported_role_rights"
        );
    }
    assert!(!rights.exists());
    let old = r#"<Rights xmlns="http://v8.1c.ru/8.2/roles" version="2.20"><setForNewObjects>false</setForNewObjects><object><name>Catalog.F_Catalog</name><right><name>Read</name><value>true</value></right><right><name>View</name><value>true</value></right></object></Rights>"#;
    fs::write(&rights, old).unwrap();
    let state = success(&read(false));
    assert!(
        state["result"]["rights"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["declared"] == true)
    );
    assert_eq!(state["result"]["rights"].as_array().unwrap().len(), 2);
    check_extension_discovery(root, &state);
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

/// Synthetic files only: the negotiated route never needs a platform or analyzer.
fn discovery_fixture() -> (TestDir, std::path::PathBuf, String) {
    let stand = TestDir::new();
    let src = stand.0.join("src");
    let rights = src.join("Roles/Operator/Ext/Rights.xml");
    fs::create_dir_all(rights.parent().unwrap()).unwrap();
    fs::create_dir_all(src.join("Catalogs")).unwrap();
    fs::write(
        stand.0.join("eska.toml"),
        "[project]\ntype='configuration'\n[build]\nplatform_version='8.5.4.2072'\n",
    )
    .unwrap();
    let xml = |inner: &str| {
        format!(
            "<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses' version='2.22'>{inner}</MetaDataObject>"
        )
    };
    fs::write(src.join("Configuration.xml"), xml("<Configuration uuid='11111111-1111-4111-8111-111111111111'><Properties><Name>Test</Name><CompatibilityMode>Version8_5_4</CompatibilityMode><ConfigurationExtensionCompatibilityMode>Version8_5_4</ConfigurationExtensionCompatibilityMode><InterfaceCompatibilityMode>Taxi</InterfaceCompatibilityMode></Properties><ChildObjects><Role>Operator</Role><Catalog>Items</Catalog></ChildObjects></Configuration>")).unwrap();
    fs::write(src.join("Catalogs/Items.xml"), xml("<Catalog uuid='22222222-2222-4222-8222-222222222222'><Properties><Name>Items</Name></Properties></Catalog>")).unwrap();
    fs::write(src.join("Roles/Operator.xml"), xml("<Role uuid='33333333-3333-4333-8333-333333333333'><Properties><Name>Operator</Name></Properties></Role>")).unwrap();
    let initial = "\u{feff}<Rights xmlns='http://v8.1c.ru/8.2/roles' version='2.22'>\r\n<setForNewObjects>false</setForNewObjects><object><name>Catalog.Items</name><right><name>Read</name><value>true</value></right><right><name>View</name><value>true</value></right><right><name>Update</name><value>true</value></right><right><name>Edit</name><value>true</value></right><right><name>Delete</name><value>false</value></right></object>\r\n<!-- neighbor -->\r\n<object><name>Document.Neighbor</name><right><name>Read</name><value>true</value><restriction><condition>Secret</condition></restriction></right></object></Rights>".to_owned();
    fs::write(&rights, &initial).unwrap();
    (stand, rights, initial)
}

fn discovery_read(root: &std::path::Path, locale: &str, discovery: bool) -> std::process::Output {
    let mut cmd = command(root, locale);
    cmd.args([
        "metadata",
        "role-rights",
        "--object",
        "catalog:Items",
        "--role",
        "role:Operator",
    ]);
    if discovery {
        cmd.args(["--discovery-version", "1"]);
    }
    cmd.output().unwrap()
}

#[test]
fn discovery_cli_refines_only_the_opt_in_source_errors_on_xml_222() {
    let (stand, rights, initial) = discovery_fixture();
    let role = stand.0.join("src/Roles/Operator.xml");
    let descriptor = fs::read_to_string(&role).unwrap();
    let check = |reason: &str| {
        for locale in ["ru", "en"] {
            for (opt_in, expected) in [(false, "unsupported_role_rights"), (true, reason)] {
                let output = discovery_read(&stand.0, locale, opt_in);
                assert_eq!(output.status.code(), Some(1));
                assert_eq!(output.stderr, [] as [u8; 0]);
                assert_eq!(
                    serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap(),
                    json!({"schema_version":1,"error":{"kind":"object_invalid",
                        "details":{"field":"rights","reason":expected}}})
                );
            }
        }
    };
    fs::remove_file(&rights).unwrap();
    check("role_rights_source_missing");
    assert!(!rights.exists());
    fs::write(&role, descriptor.replace("2.22", "2.20")).unwrap();
    check("role_rights_descriptor_version_mismatch");
    assert!(!rights.exists());
    fs::write(&role, &descriptor).unwrap();
    let wrong_version = initial.replace("2.22", "2.20");
    fs::write(&rights, &wrong_version).unwrap();
    check("role_rights_source_version_mismatch");
    assert_eq!(fs::read_to_string(&rights).unwrap(), wrong_version);
    assert_eq!(fs::read_to_string(&role).unwrap(), descriptor);
}

#[test]
fn discovery_help_is_localized_only_on_the_three_ordinary_rights_commands() {
    let dir = TestDir::new();
    for (locale, label) in [("en", "Select version 1"), ("ru", "Выбрать версию 1")] {
        for (operation, supported) in [
            ("role-rights", true),
            ("role-rights-preview", true),
            ("role-rights-apply", true),
            ("role-direct-relations", false),
            ("role-restriction-preview", false),
            ("role-restriction-apply", false),
        ] {
            let output = command(&dir.0, locale)
                .args(["metadata", operation, "--help"])
                .output()
                .unwrap();
            assert_eq!(output.status.code(), Some(0));
            assert_eq!(output.stderr, [] as [u8; 0]);
            let help = String::from_utf8(output.stdout).unwrap();
            let normalized = help.split_whitespace().collect::<Vec<_>>().join(" ");
            assert_eq!(normalized.contains("--discovery-version"), supported);
            assert_eq!(normalized.contains(label), supported);
        }
    }
}

fn discovery_edit(
    root: &std::path::Path,
    locale: &str,
    operation: &str,
    input: &[u8],
    discovery: bool,
    stdin: bool,
) -> std::process::Output {
    let path = root.join("role-discovery-request.json");
    let mut cmd = command(root, locale);
    cmd.args(["metadata", operation]);
    if stdin {
        cmd.arg("-");
        cmd.stdin(std::process::Stdio::piped());
    } else {
        fs::write(&path, input).unwrap();
        cmd.arg(&path);
    }
    if discovery {
        cmd.args(["--discovery-version", "1"]);
    }
    if stdin {
        use std::io::Write;
        cmd.stdout(std::process::Stdio::piped());
        cmd.stderr(std::process::Stdio::piped());
        let mut child = cmd.spawn().unwrap();
        child.stdin.take().unwrap().write_all(input).unwrap();
        child.wait_with_output().unwrap()
    } else {
        cmd.output().unwrap()
    }
}

#[test]
fn discovery_cli_preserves_legacy_bytes_and_explains_one_pair_in_both_locales() {
    let (stand, rights, initial) = discovery_fixture();
    let old = discovery_read(&stand.0, "en", false);
    let old_state = success(&old);
    let state = success(&discovery_read(&stand.0, "en", true));
    assert_eq!(state, success(&discovery_read(&stand.0, "ru", true)));
    assert_eq!(state["result"]["snapshot"], old_state["result"]["snapshot"]);
    assert_eq!(state["result"]["scope"], "object");
    assert_eq!(state["result"]["discovery"]["version"], 1);
    assert_eq!(state["result"]["discovery"]["directOnly"], true);
    assert_eq!(state["result"]["discovery"]["unmodeledEnabled"], false);
    assert!(state["result"].get("restrictions").is_none());
    let rows = state["result"]["rights"].as_array().unwrap();
    let update = rows.iter().find(|row| row["name"] == "Update").unwrap();
    assert_eq!(update["requires"], json!(["Read"]));
    assert_eq!(update["enabledDependents"], json!(["Edit"]));
    assert!(
        rows.iter()
            .all(|row| row.get("objectId").is_none() && row.get("caption").is_none())
    );
    let schemas = &state["result"]["discovery"]["requestSchemas"];
    assert_eq!(
        schemas["preview"]["properties"]["snapshot"]["const"],
        state["result"]["snapshot"]
    );
    assert_eq!(discovery_read(&stand.0, "ru", false).stdout, old.stdout);

    let request = json!({"schemaVersion":1,"objectId":"catalog:Items","roleId":"role:Operator","snapshot":state["result"]["snapshot"],"changes":[{"name":"Update","enabled":false}]});
    for locale in ["ru", "en"] {
        let legacy = discovery_edit(
            &stand.0,
            locale,
            "role-rights-preview",
            request.to_string().as_bytes(),
            false,
            false,
        );
        assert_eq!(legacy.status.code(), Some(1));
        assert_eq!(legacy.stdout, b"{\"error\":{\"details\":{\"field\":\"rights\",\"reason\":\"role_right_dependencies\"},\"kind\":\"object_invalid\"},\"schema_version\":1}\n");
        let explained = discovery_edit(
            &stand.0,
            locale,
            "role-rights-preview",
            request.to_string().as_bytes(),
            true,
            true,
        );
        assert_eq!(explained.status.code(), Some(1));
        assert_eq!(explained.stderr, [] as [u8; 0]);
        let error: serde_json::Value = serde_json::from_slice(&explained.stdout).unwrap();
        assert_eq!(
            error["error"]["details"],
            json!({"field":"rights","reason":"role_right_dependencies","right":"Edit","missing":["Update"],"blockers":[{"prerequisite":"Update","state":"disabled"}]})
        );
    }
    assert_eq!(discovery_read(&stand.0, "en", false).stdout, old.stdout);
    assert_eq!(fs::read_to_string(&rights).unwrap(), initial);
}

#[test]
fn discovery_cli_strict_json_limits_and_opt_in_edges_leave_sources_unchanged() {
    let (stand, rights, initial) = discovery_fixture();
    let state = success(&discovery_read(&stand.0, "en", true));
    let valid = json!({"schemaVersion":1,"objectId":"catalog:Items","roleId":"role:Operator","snapshot":state["result"]["snapshot"],"changes":[{"name":"Edit","enabled":false}]});
    let text = valid.to_string();
    let mut invalid = vec![
        text.replace(
            "\"schemaVersion\":1",
            "\"schemaVersion\":1,\"schemaVersion\":1",
        ),
        text.replace("\"enabled\":false", "\"enabled\":false,\"enabled\":true"),
        text.replace(
            "\"changes\":[",
            "\"unknown\":{\"x\":0,\"x\":1},\"changes\":[",
        ),
    ];
    for changes in [
        json!([]),
        json!([["Edit", false]]),
        json!([{"name":"Edit","enabled":false},{"name":"Edit","enabled":true}]),
        json!([{"name":"Edit","enabled":false,"before":true}]),
        json!([{"name":"Edit","enabled":0}]),
    ] {
        let mut request = valid.clone();
        request["changes"] = changes;
        invalid.push(request.to_string());
    }
    for output in [json!(null), json!("proof")] {
        let mut request = valid.clone();
        request["outputSnapshot"] = output;
        invalid.push(request.to_string());
    }
    for locale in ["ru", "en"] {
        for (index, input) in invalid.iter().enumerate() {
            let output = discovery_edit(
                &stand.0,
                locale,
                "role-rights-preview",
                input.as_bytes(),
                true,
                index % 2 == 0,
            );
            assert_eq!(output.status.code(), Some(1), "{input}");
            assert_eq!(output.stderr, [] as [u8; 0]);
            let error: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(error["error"]["kind"], "invalid_request");
        }
        let absent_proof = discovery_edit(
            &stand.0,
            locale,
            "role-rights-apply",
            text.as_bytes(),
            true,
            false,
        );
        assert_eq!(absent_proof.status.code(), Some(1));
        let mut bounded = text.as_bytes().to_vec();
        bounded.resize(1024 * 1024, b' ');
        success(&discovery_edit(
            &stand.0,
            locale,
            "role-rights-preview",
            &bounded,
            true,
            false,
        ));
        bounded.push(b' ');
        for stdin in [false, true] {
            let oversized = discovery_edit(
                &stand.0,
                locale,
                "role-rights-preview",
                &bounded,
                true,
                stdin,
            );
            assert_eq!(oversized.status.code(), Some(1));
            let error: serde_json::Value = serde_json::from_slice(&oversized.stdout).unwrap();
            assert_eq!(error["error"]["kind"], "input_too_large");
        }
        check_invalid_discovery_arguments(&stand.0, locale);
    }
    assert_eq!(fs::read_to_string(rights).unwrap(), initial);
}

#[test]
fn discovery_cli_applies_only_reviewed_delta_and_rejects_noop_write() {
    let (stand, rights, initial) = discovery_fixture();
    let state = success(&discovery_read(&stand.0, "en", true));
    let mut request = json!({"schemaVersion":1,"objectId":"catalog:Items","roleId":"role:Operator","snapshot":state["result"]["snapshot"],"changes":[{"name":"Insert","enabled":false}]});
    let preview = success(&discovery_edit(
        &stand.0,
        "en",
        "role-rights-preview",
        request.to_string().as_bytes(),
        true,
        false,
    ));
    assert_eq!(preview["result"]["changed"], false);
    request["outputSnapshot"] = preview["result"]["outputSnapshot"].clone();
    let no_op = discovery_edit(
        &stand.0,
        "ru",
        "role-rights-apply",
        request.to_string().as_bytes(),
        true,
        false,
    );
    assert_eq!(no_op.status.code(), Some(1));
    let no_op: serde_json::Value = serde_json::from_slice(&no_op.stdout).unwrap();
    assert_eq!(
        no_op["error"]["details"]["reason"],
        "role_rights_no_changes"
    );
    assert_eq!(fs::read_to_string(&rights).unwrap(), initial);
    let legacy = discovery_edit(
        &stand.0,
        "en",
        "role-rights-apply",
        request.to_string().as_bytes(),
        false,
        false,
    );
    assert_eq!(success(&legacy), preview);
    assert_eq!(fs::read_to_string(&rights).unwrap(), initial);

    request.as_object_mut().unwrap().remove("outputSnapshot");
    request["changes"] = json!([{"name":"Update","enabled":false},{"name":"Edit","enabled":false}]);
    let preview = success(&discovery_edit(
        &stand.0,
        "ru",
        "role-rights-preview",
        request.to_string().as_bytes(),
        true,
        true,
    ));
    assert_eq!(preview["result"]["changes"].as_array().unwrap().len(), 2);
    request["outputSnapshot"] = preview["result"]["outputSnapshot"].clone();
    success(&discovery_edit(
        &stand.0,
        "en",
        "role-rights-apply",
        request.to_string().as_bytes(),
        true,
        true,
    ));
    let expected = initial
        .replace(
            "<name>Update</name><value>true",
            "<name>Update</name><value>false",
        )
        .replace(
            "<name>Edit</name><value>true",
            "<name>Edit</name><value>false",
        );
    assert_eq!(fs::read_to_string(&rights).unwrap(), expected);
    let replay = discovery_edit(
        &stand.0,
        "en",
        "role-rights-apply",
        request.to_string().as_bytes(),
        true,
        false,
    );
    assert_eq!(replay.status.code(), Some(1));
    let after = success(&discovery_read(&stand.0, "en", true));
    for name in ["Update", "Edit"] {
        assert!(
            after["result"]["rights"]
                .as_array()
                .unwrap()
                .iter()
                .any(|row| row["name"] == name && row["enabled"] == false)
        );
    }
}

// Windows joins the role's Ext/Rights.xml suffix as a single path component.
// Keep the JSON text and all bytes outside the three native path spellings frozen.
fn legacy_wire_paths(mut expected: String) -> String {
    if cfg!(windows) {
        expected = expected
            .replace("Catalogs/Items.xml", r"Catalogs\\Items.xml")
            .replace("Roles/Operator.xml", r"Roles\\Operator.xml")
            .replace(
                "Roles/Operator/Ext/Rights.xml",
                r"Roles\\Operator\\Ext/Rights.xml",
            );
    }
    expected
}

#[test]
fn legacy_role_rights_matches_frozen_audit_bytes_in_both_locales() {
    let files: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../tests/fixtures/role-rights-discovery/synthetic.json"
    ))
    .unwrap();
    let frozen: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../tests/fixtures/role-rights-discovery/legacy-responses.json"
    ))
    .unwrap();
    let old_read: serde_json::Value =
        serde_json::from_str(frozen["rights.read"]["stdout"].as_str().unwrap()).unwrap();
    let old_preview: serde_json::Value =
        serde_json::from_str(frozen["rights.both"]["stdout"].as_str().unwrap()).unwrap();
    let old_snapshot = old_read["result"]["snapshot"].as_str().unwrap();
    let old_proof = old_preview["result"]["outputSnapshot"].as_str().unwrap();
    for locale in ["ru", "en"] {
        let stand = TestDir::new();
        for (path, content) in files.as_object().unwrap() {
            let path = stand.0.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content.as_str().unwrap()).unwrap();
        }
        let read = discovery_read(&stand.0, locale, false);
        let read_state = success(&read);
        let snapshot = read_state["result"]["snapshot"].as_str().unwrap();
        // Substitute only the opaque tokens bound to this physical workspace.
        let expected = frozen["rights.read"]["stdout"]
            .as_str()
            .unwrap()
            .replace(old_snapshot, snapshot);
        assert_eq!(read.stdout, legacy_wire_paths(expected).as_bytes());
        let mut proof = String::new();
        for (key, operation) in [
            ("rights.control", "role-rights-preview"),
            ("rights.updateOnly", "role-rights-preview"),
            ("rights.both", "role-rights-preview"),
            ("rights.apply", "role-rights-apply"),
        ] {
            let input = frozen[key]["stdin"]
                .as_str()
                .unwrap()
                .replace(old_snapshot, snapshot)
                .replace(old_proof, &proof);
            let output =
                discovery_edit(&stand.0, locale, operation, input.as_bytes(), false, false);
            assert_eq!(
                output.status.code().map(i64::from),
                frozen[key]["exit"].as_i64()
            );
            assert_eq!(output.stderr, [] as [u8; 0]);
            if key == "rights.both" {
                let preview = success(&output);
                proof = preview["result"]["outputSnapshot"]
                    .as_str()
                    .unwrap()
                    .to_owned();
            }
            let expected = frozen[key]["stdout"]
                .as_str()
                .unwrap()
                .replace(old_snapshot, snapshot)
                .replace(old_proof, &proof);
            assert_eq!(
                output.stdout,
                legacy_wire_paths(expected).as_bytes(),
                "{key}, {locale}"
            );
        }
        let rights = "src/Roles/Operator/Ext/Rights.xml";
        let expected = files[rights]
            .as_str()
            .unwrap()
            .replace(
                "<name>Update</name><value>true</value>",
                "<name>Update</name><value>false</value>",
            )
            .replace(
                "<name>Edit</name><value>true</value>",
                "<name>Edit</name><value>false</value>",
            );
        for (path, content) in files.as_object().unwrap() {
            let expected = if path == rights {
                expected.as_str()
            } else {
                content.as_str().unwrap()
            };
            assert_eq!(fs::read(stand.0.join(path)).unwrap(), expected.as_bytes());
        }
    }
}

fn check_extension_discovery(root: &std::path::Path, state: &serde_json::Value) {
    let discover = |object: &str| {
        command(root, "ru")
            .args([
                "metadata",
                "role-rights",
                "--discovery-version=1",
                "--object",
                object,
                "--role",
                "role:F_Role",
            ])
            .output()
            .unwrap()
    };
    let scoped = success(&discover("catalog:F_Catalog"));
    assert_eq!(scoped["result"]["snapshot"], state["result"]["snapshot"]);
    let rows = scoped["result"]["rights"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|row| row["declared"] == true));
    assert_eq!(rows[0]["name"], "Read");
    assert_eq!(rows[0]["enabledDependents"], json!(["View"]));
    assert!(!discover("configuration:Fixed").status.success());
}

fn check_invalid_discovery_arguments(root: &std::path::Path, locale: &str) {
    for args in [
        vec!["role-rights", "--discovery-version", "1"],
        vec![
            "role-rights",
            "--object",
            "catalog:Items",
            "--discovery-version",
            "1",
        ],
        vec![
            "role-rights",
            "--object",
            "catalog:Items",
            "--role",
            "role:Operator",
            "--discovery-version",
            "2",
        ],
        vec![
            "role-rights",
            "--object",
            "catalog:Items",
            "--role",
            "role:Operator",
            "--discovery-version",
            "01",
        ],
        vec![
            "role-rights",
            "--object",
            "catalog:Items",
            "--role",
            "role:Operator",
            "--discovery-version",
            "+1",
        ],
        vec![
            "role-rights",
            "--object",
            "catalog:Items",
            "--role",
            "role:Operator",
            "--restrictions",
            "--discovery-version",
            "1",
        ],
        vec!["role-restriction-preview", "-", "--discovery-version", "1"],
    ] {
        let output = command(root, locale)
            .arg("metadata")
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
    }
}
