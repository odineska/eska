//! End-to-end reference/type presentation through an independent stdio client.

use super::{Client, TestDir, Value, context, fixture, json};
use std::{
    fs,
    io::Write,
    process::{Command, Stdio},
};

mod accounting_flags;
mod attribute_choice_form;
mod based_on;
mod catalog_owners;
mod characteristic_fields;
mod characteristic_type_reference;
mod choice_array_enum_values;
mod choice_field_navigation;
mod choice_parameter_enum_values;
mod choice_predefined_empty;
mod common_attribute_content;
mod common_command_group;
mod composite_reference_types;
mod configuration_selectors;
mod data_lock_fields;
mod defined_type_reference;
mod defined_type_root_members;
mod direct_attribute_reference_types;
mod empty_fill_presentation;
mod enum_fill_navigation;
mod event_subscription_source;
mod filter_criterion_content;
mod functional_option_location;
mod functional_option_parameter_use;
mod http_service_method;
mod inline_command_group;
mod input_by_string;
mod journal_column_references;
mod mixed_reference_primitives;
mod module_method_selectors;
mod nonlocal_form_selectors;
mod other_root_type_members;
mod own_descriptor_field_types;
mod picture_reference;
mod predefined_fill_navigation;
mod register_records;
mod register_reference_types;
mod registered_documents;
mod report_main_template;
mod root_scalar_links;
mod standard_empty_fill;
mod standard_field_links;
mod subsystem_content;
mod task_addressing;
mod type_link_navigation;
mod web_service_operation;
mod web_service_packages;

fn inspect(dir: &TestDir, id: &str, locale: &str, tool: bool) -> Value {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_eska"));
    cmd.current_dir(&dir.0).args(["--lang", locale]);
    let output = if tool {
        let mut child = cmd
            .args(["tools", "call", "metadata.inspect"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        write!(child.stdin.take().unwrap(), "{}", json!({"objectId":id})).unwrap();
        child.wait_with_output().unwrap()
    } else {
        cmd.args(["metadata", "inspect", "--object", id])
            .output()
            .unwrap()
    };
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
    let mut reply: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(reply["schema_version"], 1);
    reply["result"].take()
}

fn make_extension(dir: &TestDir) {
    fs::write(dir.0.join("eska.toml"), "[project]\ntype='extension'\n").unwrap();
    let config = dir.0.join("src/Configuration.xml");
    let xml = fs::read_to_string(&config).unwrap().replace(
        "</Properties>",
        "<ConfigurationExtensionPurpose>Patch</ConfigurationExtensionPurpose></Properties>",
    );
    fs::write(config, xml).unwrap();
}

fn assert_raw(field: &Value) {
    assert!(field.get("presentation").is_none(), "{field}");
    if let Some(children) = field["value"]["fields"].as_array() {
        for child in children {
            assert_raw(child);
        }
    }
}

/// Find an original property by its XML identity, retaining all source fields for assertions.
fn property<'a>(value: &'a Value, name: &str) -> &'a Value {
    value["properties"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["key"]["name"] == name)
        .unwrap()
}

/// A self-contained descriptor avoids depending on unrelated fixture contents.
fn descriptor(kind: &str, name: &str, properties: &str, children: &str) -> String {
    format!(
        r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" xmlns:v="http://v8.1c.ru/8.1/data/core" xmlns:t="http://www.w3.org/2001/XMLSchema-instance" xmlns:s="http://www.w3.org/2001/XMLSchema" xmlns:c="http://v8.1c.ru/8.1/data/enterprise/current-config" xmlns:r="http://v8.1c.ru/8.3/xcf/readable"><{kind} uuid="11111111-1111-1111-1111-111111111111"><Properties><Name>{name}</Name>{properties}</Properties><ChildObjects>{children}</ChildObjects></{kind}></MetaDataObject>"#
    )
}

/// Mix valid, missing and malformed targets without modifying shared fixture files.
fn write_reference_fixture(source: &std::path::Path) {
    fs::create_dir_all(source.join("CommonForms")).unwrap();
    fs::create_dir_all(source.join("Catalogs")).unwrap();
    fs::write(source.join("CommonForms/Main.xml"), descriptor("CommonForm", "Main",
        "<Synonym><v:item><v:lang>ru</v:lang><v:content>Форма отчета</v:content></v:item><v:item><v:lang>en</v:lang><v:content>Report form</v:content></v:item></Synonym>", "")).unwrap();
    fs::write(source.join("Catalogs/Companies.xml"), descriptor("Catalog", "Companies", "<Synonym><v:item><v:lang>ru</v:lang><v:content>Организации</v:content></v:item></Synonym>", "")).unwrap();
    let fields = r#"<Comment>CommonForm.Main</Comment><DefaultReportForm>CommonForm.Main</DefaultReportForm>
      <DefaultReportVariantForm>CommonForm.Absent</DefaultReportVariantForm>
      <DefaultSettingsForm>CommonForm.Broken</DefaultSettingsForm>
      <FillValue t:nil="true"/><MinValue t:nil="1"/><MaxValue t:nil="false"/>
      <EmptyString t:type="s:string"/><Content><r:Item t:type="r:MDObjectRef">Catalog.Companies</r:Item></Content>
      <Type><v:Type>c:CatalogRef.Companies</v:Type><v:Type>s:string</v:Type><v:StringQualifiers><v:Length>100</v:Length><v:AllowedLength>Variable</v:AllowedLength></v:StringQualifiers></Type>
      <Unknown><v:Type>c:CatalogRef.Companies</v:Type></Unknown>"#;
    fs::write(source.join("CommonForms/Broken.xml"), "<broken>").unwrap();
    fs::write(source.join("Configuration.xml"), descriptor("Configuration", "Test", fields,
        "<CommonForm>Main</CommonForm><CommonForm>Broken</CommonForm><Catalog>Companies</Catalog>")).unwrap();
}

/// A form name is local to its owner even when another catalog exposes the same form.
fn owned_form_fixture() -> TestDir {
    let directory = TestDir::new();
    fixture(&directory.0, "configuration");
    let source = directory.0.join("src");
    for owner in ["Probe", "Other"] {
        let forms = source.join(format!("Catalogs/{owner}/Forms"));
        fs::create_dir_all(&forms).unwrap();
        let synonym = "<Synonym><v:item><v:lang>ru</v:lang><v:content>Карточка</v:content></v:item>
            <v:item><v:lang>en</v:lang><v:content>Card</v:content></v:item></Synonym>";
        fs::write(
            forms.join("Main.xml"),
            descriptor("Form", "Main", synonym, ""),
        )
        .unwrap();
    }
    fs::write(
        source.join("Catalogs/Other.xml"),
        descriptor("Catalog", "Other", "", "<Form>Main</Form>"),
    )
    .unwrap();
    fs::write(
        source.join("Configuration.xml"),
        descriptor(
            "Configuration",
            "Test",
            "",
            "<Catalog>Probe</Catalog><Catalog>Other</Catalog>",
        ),
    )
    .unwrap();
    directory
}

fn functional_option_content_fixture(content: &str, declarations: &str, document: &str) -> TestDir {
    let directory = TestDir::new();
    fixture(&directory.0, "configuration");
    let source = directory.0.join("src");
    fs::create_dir_all(source.join("FunctionalOptions")).unwrap();
    fs::create_dir_all(source.join("Documents")).unwrap();
    fs::write(
        source.join("Configuration.xml"),
        descriptor(
            "Configuration",
            "Test",
            "",
            &format!("<FunctionalOption>Enabled</FunctionalOption>{declarations}"),
        ),
    )
    .unwrap();
    fs::write(
        source.join("FunctionalOptions/Enabled.xml"),
        descriptor("FunctionalOption", "Enabled", content, "").replacen(
            "<MetaDataObject ",
            "<MetaDataObject version='2.20' ",
            1,
        ),
    )
    .unwrap();
    fs::write(source.join("Documents/Order.xml"), document).unwrap();
    directory
}

fn functional_option_content_document() -> String {
    descriptor(
        "Document",
        "Order",
        "<Synonym><v:item><v:lang>ru</v:lang><v:content>Заказ</v:content></v:item><v:item><v:lang>en</v:lang><v:content>Order caption</v:content></v:item></Synonym>",
        "<TabularSection uuid='22222222-2222-4222-8222-222222222222'><Properties><Name>Lines</Name><Synonym><v:item><v:lang>ru</v:lang><v:content>Строки</v:content></v:item><v:item><v:lang>en</v:lang><v:content>Lines caption</v:content></v:item></Synonym></Properties><ChildObjects><Attribute uuid='33333333-3333-4333-8333-333333333333'><Properties><Name>Code</Name></Properties></Attribute></ChildObjects></TabularSection>",
    )
}

#[test]
fn process_functional_option_content_resolves_exact_nested_owner_and_reveals() {
    let content = "<Content><r:Object>Document.Order.TabularSection.Lines.Attribute.Code</r:Object><r:Object>Document.Order.TabularSection.Other.Attribute.Code</r:Object></Content>";
    let directory = functional_option_content_fixture(
        content,
        "<Document>Order</Document>",
        &functional_option_content_document(),
    );
    let before = super::bytes(&directory.0);
    for locale in ["ru-RU", "en-US"] {
        let mut client = Client::new(locale);
        client.initialize(locale);
        let open = client.open(&directory.0);
        let result = client.ok(
            "metadata/properties",
            context(&open, json!({"objectId":"functional-option:Enabled"})),
        );
        let rows = property(&result, "Content")["value"]["fields"]
            .as_array()
            .unwrap();
        let presentation = &rows[0]["presentation"];
        let target = "document:Order/tabular-section:Lines/attribute:Code";
        assert_eq!(presentation["kind"], "reference");
        assert_eq!(presentation["status"], "resolved");
        assert_eq!(presentation["target"], target);
        assert_eq!(
            presentation["caption"],
            json!({"ru-RU":"Code","en-US":"Code"})
        );
        assert_eq!(
            presentation["detail"],
            json!({"ru-RU":"Заказ › Строки","en-US":"Order caption › Lines caption"})
        );
        assert_eq!(rows[1]["presentation"]["status"], "missing");
        assert!(rows[1]["presentation"].get("target").is_none());
        let reveal = client.ok(
            "metadata/reveal",
            context(&open, json!({"objectId":target})),
        );
        assert_eq!(
            reveal["ancestry"].as_array().unwrap().last().unwrap()["objectId"],
            target
        );
        client.finish();
    }
    assert_eq!(super::bytes(&directory.0), before);
}

#[test]
fn process_functional_option_content_ambiguous_and_invalid_descriptors_are_unavailable() {
    let content = "<Content><r:Object>Document.Order.TabularSection.Lines.Attribute.Code</r:Object></Content>";
    let document = functional_option_content_document();
    let duplicate_target = document.replace("</ChildObjects></TabularSection>",
        "<Attribute uuid='44444444-4444-4444-8444-444444444444'><Properties><Name>Code</Name></Properties></Attribute></ChildObjects></TabularSection>");
    for (declarations, document) in [
        (
            "<Document>Order</Document><Document>Order</Document>",
            document.as_str(),
        ),
        (
            "<Document>Order</Document><Document>order</Document>",
            document.as_str(),
        ),
        ("<Document>Order</Document>", duplicate_target.as_str()),
        ("<Document>Order</Document>", "<broken>"),
    ] {
        let directory = functional_option_content_fixture(content, declarations, document);
        let before = super::bytes(&directory.0);
        let result = read_sheet(&directory, "functional-option:Enabled");
        let presentation = &property(&result, "Content")["value"]["fields"][0]["presentation"];
        assert_eq!(presentation["kind"], "reference");
        assert_eq!(presentation["status"], "unavailable");
        assert!(presentation.get("target").is_none());
        assert_eq!(super::bytes(&directory.0), before);
    }
}

#[test]
fn process_functional_option_content_lookalikes_and_ambiguous_rows_are_not_actionable() {
    fn no_targets(value: &Value) {
        match value {
            Value::Object(fields) => {
                assert!(!fields.contains_key("target"), "{value}");
                for value in fields.values() {
                    no_targets(value);
                }
            }
            Value::Array(values) => values.iter().for_each(no_targets),
            _ => {}
        }
    }
    let row = "<r:Object>Document.Order.TabularSection.Lines.Attribute.Code</r:Object>";
    let content = format!("<Content>{row}</Content>");
    for content in [
        content.repeat(2),
        format!("<Content>{row}{row}</Content>"),
        format!("<Content>{row}<r:Object>Document.order.TabularSection.lines.Attribute.code</r:Object></Content>"),
        format!("<Content flag='true'>{row}</Content>"),
        "<Content><r:Object flag='true'>Document.Order.TabularSection.Lines.Attribute.Code</r:Object></Content>".into(),
        "<Content><r:Object t:type='r:MDObjectRef'>Document.Order.TabularSection.Lines.Attribute.Code</r:Object></Content>".into(),
        "<Content><r:Object> Document.Order.TabularSection.Lines.Attribute.Code </r:Object></Content>".into(),
        format!("<Wrapper>{content}</Wrapper>"),
        "<Wrapper><Content><r:Object t:type='r:MDObjectRef'>Document.Order</r:Object></Content></Wrapper>".into(),
        format!("<Content><Wrapper>{row}</Wrapper></Content>"),
        format!("<Content xmlns='urn:foreign'>{row}</Content>"),
        "<Content><Object xmlns='urn:foreign' t:type='r:MDObjectRef'>Document.Order.TabularSection.Lines.Attribute.Code</Object></Content>".into(),
        "<Content><r:Object>Document.Order.TablePart.Lines.Attribute.Code</r:Object></Content>".into(),
    ] {
        let directory = functional_option_content_fixture(
            &content, "<Document>Order</Document>", &functional_option_content_document());
        let before = super::bytes(&directory.0);
        let result = read_sheet(&directory, "functional-option:Enabled");
        no_targets(&result["properties"]);
        assert_eq!(super::bytes(&directory.0), before);
    }
}

#[test]
fn process_functional_option_content_checks_nested_subsystems_and_stale_sources() {
    let content = "<Content><r:Object>Subsystem.Sales.Subsystem.Orders</r:Object>
        <r:Object>Subsystem.Other.Subsystem.Orders</r:Object>
        <r:Object>Document.Order.Command.Print</r:Object></Content>";
    let directory = functional_option_content_fixture(
        content,
        "<Subsystem>Sales</Subsystem><Subsystem>Other</Subsystem><Document>Order</Document>",
        &descriptor(
            "Document",
            "Order",
            "",
            "<Command uuid='22222222-2222-4222-8222-222222222222'><Properties><Name>Print</Name></Properties></Command>",
        ),
    );
    let source = directory.0.join("src");
    let subsystems = source.join("Subsystems");
    for parent in ["Sales", "Other"] {
        let children = subsystems.join(parent).join("Subsystems");
        fs::create_dir_all(&children).unwrap();
        fs::write(
            children.join("Orders.xml"),
            descriptor("Subsystem", "Orders", "", ""),
        )
        .unwrap();
        let declarations = if parent == "Sales" {
            "<Subsystem>Orders</Subsystem>"
        } else {
            ""
        };
        fs::write(
            subsystems.join(format!("{parent}.xml")),
            descriptor("Subsystem", parent, "", declarations),
        )
        .unwrap();
    }
    let mut client = Client::new("en-US");
    client.initialize("en-US");
    let open = client.open(&directory.0);
    let request = || context(&open, json!({"objectId":"functional-option:Enabled"}));
    let first = client.ok("metadata/properties", request());
    let rows = &property(&first, "Content")["value"]["fields"];
    assert_eq!(rows[1]["presentation"]["status"], "missing");
    assert!(rows[1]["presentation"].get("target").is_none());
    for (index, target) in [
        (0, "subsystem:Sales/subsystem:Orders"),
        (2, "document:Order/command:Print"),
    ] {
        assert_eq!(rows[index]["presentation"]["target"], target);
        let reveal = client.ok(
            "metadata/reveal",
            context(&open, json!({"objectId":target})),
        );
        assert_eq!(
            reveal["ancestry"].as_array().unwrap().last().unwrap()["objectId"],
            target
        );
    }

    // A watcher notification has not arrived yet. Neither a stale ancestor
    // nor a cached target can authorize navigation after source changes.
    fs::write(
        subsystems.join("Sales.xml"),
        descriptor("Subsystem", "Sales", "", ""),
    )
    .unwrap();
    fs::write(
        source.join("Documents/Order.xml"),
        descriptor("Document", "Other", "", ""),
    )
    .unwrap();
    let second = client.ok("metadata/properties", request());
    let rows = &property(&second, "Content")["value"]["fields"];
    for index in [0, 2] {
        assert_eq!(rows[index]["presentation"]["status"], "unavailable");
        assert!(rows[index]["presentation"].get("target").is_none());
    }
    client.finish();
}

#[test]
fn process_functional_option_content_checks_case_collisions_per_identifier() {
    let document = descriptor("Document", "Order", "", "
        <Attribute uuid='81111111-1111-4111-8111-000000000001'><Properties><Name>Σ</Name></Properties></Attribute>
        <Attribute uuid='81111111-1111-4111-8111-000000000002'><Properties><Name>ς</Name></Properties></Attribute>
        <Attribute uuid='81111111-1111-4111-8111-000000000003'><Properties><Name>ß</Name></Properties></Attribute>
        <Attribute uuid='81111111-1111-4111-8111-000000000004'><Properties><Name>SS</Name></Properties></Attribute>
        <Attribute uuid='81111111-1111-4111-8111-000000000005'><Properties><Name>AΣB</Name></Properties></Attribute>");
    let directory = functional_option_content_fixture(
        "<Content>
           <r:Object>Document.Σ</r:Object>
           <r:Object>Document.Order.Attribute.Σ</r:Object>
           <r:Object>Document.Order.Attribute.AΣB</r:Object>
           <r:Object>Document.Order.Attribute.AςB</r:Object>
           <r:Object>Document.Order.Attribute.ß</r:Object>
           <r:Object>Document.Order.Attribute.SS</r:Object>
        </Content>",
        "<Document>Σ</Document><Document>ς</Document><Document>Order</Document>",
        &document,
    );
    fs::write(
        directory.0.join("src/Documents/Σ.xml"),
        descriptor("Document", "Σ", "", ""),
    )
    .unwrap();
    let result = read_sheet(&directory, "functional-option:Enabled");
    let rows = &property(&result, "Content")["value"]["fields"];
    for index in [0, 1] {
        assert_eq!(rows[index]["presentation"]["status"], "unavailable");
        assert!(rows[index]["presentation"].get("target").is_none());
    }
    for index in [2, 3] {
        assert!(rows[index].get("presentation").is_none());
    }
    for (index, name) in [(4, "ß"), (5, "SS")] {
        assert_eq!(
            rows[index]["presentation"]["target"],
            format!("document:Order/attribute:{name}")
        );
    }
}

#[test]
fn process_functional_option_content_limits_fan_out_without_truncating_raw_rows() {
    for count in [1024, 1025] {
        let padding = "<r:Object/>".repeat(count - 1);
        let content = format!("<Content><r:Object>Document.Order</r:Object>{padding}</Content>");
        let directory = functional_option_content_fixture(
            &content,
            "<Document>Order</Document>",
            &functional_option_content_document(),
        );
        let result = read_sheet(&directory, "functional-option:Enabled");
        let rows = property(&result, "Content")["value"]["fields"]
            .as_array()
            .unwrap();
        assert_eq!(rows.len(), count);
        assert_eq!(rows[0]["value"]["text"], "Document.Order");
        assert_eq!(rows[0].get("presentation").is_some(), count == 1024);
    }
}

#[test]
fn process_owned_form_selectors_are_read_only_and_navigable() {
    let directory = owned_form_fixture();
    let source = directory.0.join("src");
    let forms = source.join("Catalogs/Probe/Forms");
    fs::write(
        forms.join("Fallback.xml"),
        descriptor("Form", "Fallback", "", ""),
    )
    .unwrap();
    fs::write(forms.join("Broken.xml"), "<broken>").unwrap();
    fs::write(
        forms.join("Undeclared.xml"),
        descriptor("Form", "Undeclared", "", ""),
    )
    .unwrap();
    let fields = "<DefaultObjectForm>Catalog.Probe.Form.Main</DefaultObjectForm>
        <AuxiliaryObjectForm>Catalog.Probe.Form.Fallback</AuxiliaryObjectForm>
        <DefaultListForm>Catalog.Probe.Form.Undeclared</DefaultListForm>
        <AuxiliaryListForm>Catalog.Probe.Form.Absent</AuxiliaryListForm>
        <DefaultChoiceForm>Catalog.Probe.Form.Broken</DefaultChoiceForm><AuxiliaryChoiceForm/>";
    let declarations =
        "<Form>Main</Form><Form>Fallback</Form><Form>Absent</Form><Form>Broken</Form>";
    fs::write(
        source.join("Catalogs/Probe.xml"),
        descriptor("Catalog", "Probe", fields, declarations),
    )
    .unwrap();
    let before = super::bytes(&directory.0);
    for locale in ["ru-RU", "en-US"] {
        let mut client = Client::new(locale);
        client.initialize(locale);
        let open = client.open(&directory.0);
        let result = client.ok(
            "metadata/properties",
            context(&open, json!({"objectId":"catalog:Probe"})),
        );
        for (key, name, caption) in [
            (
                "DefaultObjectForm",
                "Main",
                json!({"ru-RU":"Карточка","en-US":"Card"}),
            ),
            (
                "AuxiliaryObjectForm",
                "Fallback",
                json!({"ru-RU":"Fallback","en-US":"Fallback"}),
            ),
        ] {
            let field = property(&result, key);
            let target = format!("catalog:Probe/form:{name}");
            assert_eq!(field["value"]["text"], format!("Catalog.Probe.Form.{name}"));
            assert_eq!(field["presentation"]["target"], target);
            assert_eq!(field["presentation"]["caption"], caption);
            let reveal = client.ok(
                "metadata/reveal",
                context(&open, json!({"objectId":target})),
            );
            assert_eq!(
                reveal["ancestry"].as_array().unwrap().last().unwrap()["objectId"],
                target
            );
        }
        for (key, status) in [
            ("DefaultListForm", "missing"),
            ("AuxiliaryListForm", "missing"),
            ("DefaultChoiceForm", "unavailable"),
        ] {
            let presentation = &property(&result, key)["presentation"];
            assert_eq!(presentation["status"], status);
            assert!(presentation.get("target").is_none());
        }
        assert_eq!(
            property(&result, "AuxiliaryChoiceForm")["presentation"]["kind"],
            "empty"
        );
        client.finish();
    }
    assert_eq!(super::bytes(&directory.0), before);
}

fn read_sheet(directory: &TestDir, id: &str) -> Value {
    let mut client = Client::new("en-US");
    client.initialize("en-US");
    let open = client.open(&directory.0);
    let result = client.ok(
        "metadata/properties",
        context(&open, json!({"objectId":id})),
    );
    client.finish();
    result
}

#[test]
fn process_owned_form_selectors_reject_unrelated_or_malformed_fields() {
    let directory = owned_form_fixture();
    let source = directory.0.join("src");
    // All lookalike paths are resolvable by the general IDE lookup.
    fs::create_dir_all(source.join("Documents/Probe/Forms")).unwrap();
    fs::write(
        source.join("Documents/Probe/Forms/Main.xml"),
        descriptor("Form", "Main", "", ""),
    )
    .unwrap();
    fs::write(
        source.join("Documents/Probe.xml"),
        descriptor("Document", "Probe", "", "<Form>Main</Form>"),
    )
    .unwrap();
    fs::create_dir_all(source.join("CommonForms")).unwrap();
    fs::write(
        source.join("CommonForms/Main.xml"),
        descriptor("CommonForm", "Main", "", ""),
    )
    .unwrap();
    fs::write(source.join("Configuration.xml"), descriptor("Configuration","Test","",
        "<Catalog>Probe</Catalog><Catalog>Other</Catalog><Document>Probe</Document><CommonForm>Main</CommonForm>")).unwrap();
    let selector = "<DefaultObjectForm>Catalog.Probe.Form.Main</DefaultObjectForm>";
    for fields in [
        &selector.repeat(2),
        &format!("{selector}<DefaultObjectForm/>"),
        &format!("<Container>{selector}</Container>"),
        "<DefaultObjectForm t:type='s:string'>Catalog.Probe.Form.Main</DefaultObjectForm>",
        "<DefaultObjectForm t:type='r:MDObjectRef'>Catalog.Probe.Form.Main</DefaultObjectForm>",
        "<DefaultObjectForm xmlns='urn:foreign' t:type='r:MDObjectRef'>Catalog.Probe.Form.Main</DefaultObjectForm>",
        "<DefaultObjectForm>Catalog.Other.Form.Main</DefaultObjectForm>",
        "<DefaultObjectForm>Document.Probe.Form.Main</DefaultObjectForm>",
        "<DefaultObjectForm>CommonForm.Main</DefaultObjectForm>",
        "<DefaultObjectForm>Catalog.Probe</DefaultObjectForm>",
        "<DefaultObjectForm> Catalog.Probe.Form.Main</DefaultObjectForm>",
        "<DefaultObjectForm>Catalog.Probe.Form.Main.More</DefaultObjectForm>",
        "<DefaultRecordForm>Catalog.Probe.Form.Main</DefaultRecordForm>",
    ] {
        fs::write(
            source.join("Catalogs/Probe.xml"),
            descriptor("Catalog", "Probe", fields, "<Form>Main</Form>"),
        )
        .unwrap();
        let result = read_sheet(&directory, "catalog:Probe");
        for field in result["properties"].as_array().unwrap() {
            assert!(field["presentation"].get("target").is_none(), "{fields}");
            if let Some(nested) = field["value"]["fields"].as_array() {
                for child in nested {
                    assert!(child["presentation"].get("target").is_none(), "{fields}");
                }
            }
        }
    }
}

#[test]
fn process_owned_form_selectors_require_canonical_declarations_and_descriptors() {
    let directory = owned_form_fixture();
    let source = directory.0.join("src");
    let selector = "<DefaultObjectForm>Catalog.Probe.Form.Main</DefaultObjectForm>";
    let owner = "<Catalog>Probe</Catalog>";
    let declaration = "<Form>Main</Form>";
    let inline = format!(
        "<Catalog uuid='id'><Properties><Name>Probe</Name>{selector}</Properties><ChildObjects>{declaration}</ChildObjects></Catalog>"
    );
    let catalog = |forms| descriptor("Catalog", "Probe", selector, forms);
    let duplicate = "<Catalog>Probe</Catalog><Catalog>Probe</Catalog>";
    let qualified = "<Catalog t:type='s:string'>Probe</Catalog>";
    let split = "<Form>Main</Form></ChildObjects><ChildObjects>";
    for (root, object, status) in [
        (duplicate, catalog(declaration), "unavailable"),
        (qualified, catalog(declaration), "unavailable"),
        (&inline, catalog(declaration), "unavailable"),
        (
            owner,
            descriptor("Configuration", "Other", "", &inline),
            "unavailable",
        ),
        (
            owner,
            catalog("<Form>Main</Form><Form>Main</Form>"),
            "unavailable",
        ),
        (
            owner,
            catalog("<Form xmlns='urn:foreign'>Main</Form>"),
            "missing",
        ),
        (
            owner,
            catalog("<Form t:type='s:string'>Main</Form>"),
            "unavailable",
        ),
        (owner, catalog("<Form> Main </Form>"), "unavailable"),
        (owner, catalog(split), "unavailable"),
    ] {
        fs::write(
            source.join("Configuration.xml"),
            descriptor("Configuration", "Test", "", root),
        )
        .unwrap();
        fs::write(source.join("Catalogs/Probe.xml"), object).unwrap();
        let result = read_sheet(&directory, "catalog:Probe");
        let view = &property(&result, "DefaultObjectForm")["presentation"];
        assert_eq!(view["status"], status);
        assert!(view.get("target").is_none());
    }
}

#[test]
fn process_owned_form_selectors_distinguish_report_aliases_and_verify_common_forms() {
    let directory = owned_form_fixture();
    let source = directory.0.join("src");
    fs::create_dir_all(source.join("Reports/Probe/Forms")).unwrap();
    fs::create_dir_all(source.join("CommonForms")).unwrap();
    fs::write(
        source.join("Reports/Probe/Forms/Main.xml"),
        descriptor("Form", "Main", "", ""),
    )
    .unwrap();
    fs::write(
        source.join("CommonForms/Main.xml"),
        descriptor("CommonForm", "Main", "", ""),
    )
    .unwrap();
    let default = "<DefaultForm>Report.Probe.Form.Main</DefaultForm>";
    let settings = "<DefaultSettingsForm>CommonForm.Main</DefaultSettingsForm>";
    for (root, tag, field, resolved) in [
        ("Report", "Report", default, true),
        ("ExternalReport", "Report", default, false),
        ("Report", "ExternalReport", default, false),
        (
            "Report",
            "Report",
            "<DefaultForm>ExternalReport.Probe.Form.Main</DefaultForm>",
            false,
        ),
    ] {
        let children = format!("<{root}>Probe</{root}><CommonForm>Main</CommonForm>");
        fs::write(
            source.join("Configuration.xml"),
            descriptor("Configuration", "Test", "", &children),
        )
        .unwrap();
        let fields = format!("{field}{settings}");
        fs::write(
            source.join("Reports/Probe.xml"),
            descriptor(tag, "Probe", &fields, "<Form>Main</Form>"),
        )
        .unwrap();
        let result = read_sheet(&directory, "report:Probe");
        let view = &property(&result, "DefaultForm")["presentation"];
        if resolved {
            assert_eq!(view["target"], "report:Probe/form:Main");
        } else {
            assert!(view.get("target").is_none());
        }
        let common = &property(&result, "DefaultSettingsForm")["presentation"];
        // The common-form selector is independent of the local selector, but
        // neither may navigate from a noncanonical report source.
        if root == "Report" && tag == "Report" {
            assert_eq!(common["target"], "common-form:Main");
        } else {
            assert!(common.get("target").is_none());
        }
    }
}

#[test]
fn process_owned_form_selectors_recheck_the_registry_until_refresh() {
    let directory = owned_form_fixture();
    let source = directory.0.join("src");
    let selector = "<DefaultObjectForm>Catalog.Probe.Form.Main</DefaultObjectForm>";
    fs::write(
        source.join("Catalogs/Probe.xml"),
        descriptor("Catalog", "Probe", selector, "<Form>Main</Form>"),
    )
    .unwrap();
    let mut client = Client::new("en-US");
    client.initialize("en-US");
    let mut open = client.open(&directory.0);
    let sheet = |client: &mut Client, open: &Value| {
        let request = context(open, json!({"objectId":"catalog:Probe"}));
        let result = client.ok("metadata/properties", request);
        property(&result, "DefaultObjectForm")["presentation"].clone()
    };
    let target = "catalog:Probe/form:Main";
    assert_eq!(sheet(&mut client, &open)["target"], target);

    // No file event. Neither a warm owner nor a retry on the root may grant a link.
    let config = source.join("Configuration.xml");
    let original = fs::read_to_string(&config).unwrap();
    fs::write(&config, original.replace("<Catalog>Probe</Catalog>", "")).unwrap();
    let stale = sheet(&mut client, &open);
    assert_eq!(stale["status"], "unavailable");
    assert!(stale.get("target").is_none());
    for _ in 0..2 {
        let request = context(&open, json!({"objectId":"configuration:Test"}));
        let reply = client.request("metadata/properties", request);
        assert_eq!(reply["error"]["data"]["kind"], "source_changed");
        assert_eq!(sheet(&mut client, &open), stale);
    }

    fs::write(config, original.replace("<Catalog>Other</Catalog>", "")).unwrap();
    let root = &open["projects"][0]["root"];
    let fresh = client.ok("metadata/refresh", context(&open, json!({"node":root})));
    open["projects"][0]["generation"] = fresh["generation"].clone();
    assert_eq!(sheet(&mut client, &open)["target"], target);
    client.finish();
}

#[test]
fn process_owned_form_selectors_recheck_the_target_before_navigation() {
    let directory = owned_form_fixture();
    let source = directory.0.join("src");
    let selector = "<DefaultObjectForm>Catalog.Probe.Form.Main</DefaultObjectForm>";
    fs::write(
        source.join("Catalogs/Probe.xml"),
        descriptor("Catalog", "Probe", selector, "<Form>Main</Form>"),
    )
    .unwrap();
    let mut client = Client::new("en-US");
    client.initialize("en-US");
    let open = client.open(&directory.0);
    let request = || context(&open, json!({"objectId":"catalog:Probe"}));
    let first = client.ok("metadata/properties", request());
    assert_eq!(
        property(&first, "DefaultObjectForm")["presentation"]["target"],
        "catalog:Probe/form:Main"
    );
    for xml in [
        descriptor("CommonForm", "Main", "", ""),
        descriptor("Form", "Main", "", "").replace("http://v8.1c.ru/8.3/MDClasses", "urn:foreign"),
        descriptor("Form", " Main ", "", ""),
    ] {
        fs::write(source.join("Catalogs/Probe/Forms/Main.xml"), xml).unwrap();
        let result = client.ok("metadata/properties", request());
        let view = &property(&result, "DefaultObjectForm")["presentation"];
        assert_eq!(view["status"], "unavailable");
        assert!(view.get("target").is_none());
    }
    client.finish();
}

/// No index or tree walk is needed to present a reference and navigate its declared target.
#[test]
fn process_semantic_properties_keep_raw_values_and_both_locales() {
    let directory = TestDir::new();
    fixture(&directory.0, "configuration");
    let source = directory.0.join("src");
    write_reference_fixture(&source);
    let mut expected = None;
    for locale in ["ru-RU", "en-US"] {
        let mut client = Client::new(locale);
        let handshake = client.initialize(locale);
        assert_eq!(handshake["capabilities"]["propertyPresentation"], true);
        let open = client.open(&directory.0);
        let args = context(
            &open,
            json!({"objectId":open["projects"][0]["root"]["objectId"]}),
        );
        let result = client.ok("metadata/properties", args);
        if let Some(expected) = &expected {
            assert_eq!(&result["properties"], expected);
        }
        expected = Some(result["properties"].clone());
        let reference = property(&result, "DefaultReportForm");
        assert_eq!(reference["value"]["text"], "CommonForm.Main");
        assert_eq!(
            reference["presentation"]["caption"]["ru-RU"],
            "Форма отчета"
        );
        assert_eq!(reference["presentation"]["caption"]["en-US"], "Report form");
        assert_eq!(
            reference["presentation"]["category"]["ru-RU"],
            "Общая форма"
        );
        assert_eq!(
            property(&result, "DefaultReportVariantForm")["presentation"]["status"],
            "missing"
        );
        assert_eq!(
            property(&result, "DefaultSettingsForm")["presentation"]["status"],
            "unavailable"
        );
        assert_eq!(
            property(&result, "FillValue")["presentation"]["caption"]["ru-RU"],
            "Не задано"
        );
        assert_eq!(
            property(&result, "MinValue")["presentation"]["kind"],
            "empty"
        );
        assert!(property(&result, "MaxValue").get("presentation").is_none());
        assert_eq!(
            property(&result, "EmptyString")["presentation"]["caption"]["en-US"],
            "Empty string"
        );
        assert!(property(&result, "Comment").get("presentation").is_none());
        assert!(property(&result, "Unknown").get("presentation").is_none());
        assert_eq!(
            property(&result, "Content")["value"]["fields"][0]["presentation"]["caption"]["ru-RU"],
            "Организации"
        );
        let types = &property(&result, "Type")["presentation"];
        assert_eq!(types["kind"], "types");
        assert_eq!(types["items"][0]["caption"]["ru-RU"], "Организации");
        assert_eq!(types["items"][1]["caption"]["ru-RU"], "Строка");
        assert!(
            types["items"][1]["detail"]["ru-RU"]
                .as_str()
                .unwrap()
                .contains("100")
        );
        assert_eq!(
            property(&result, "Type")["value"]["fields"]
                .as_array()
                .unwrap()
                .len(),
            3
        );
        let reveal = client.ok(
            "metadata/reveal",
            context(
                &open,
                json!({"objectId":reference["presentation"]["target"]}),
            ),
        );
        assert_eq!(
            reveal["ancestry"].as_array().unwrap().last().unwrap()["objectId"],
            reference["presentation"]["target"]
        );
        client.finish();
    }
}

/// A typed empty date and an unset value have different meanings in the read-only sheet.
#[test]
fn process_empty_date_fill_keeps_the_raw_value_and_distinguishes_nil() {
    let directory = TestDir::new();
    fixture(&directory.0, "configuration");
    let source = directory.0.join("src");
    fs::write(
        source.join("Configuration.xml"),
        descriptor(
            "Configuration",
            "Пример",
            "",
            "<InformationRegister>Сроки</InformationRegister>",
        ),
    )
    .unwrap();
    let registers = source.join("InformationRegisters");
    fs::create_dir_all(&registers).unwrap();
    let children = r#"<Resource uuid="22222222-2222-4222-8222-222222222222"><Properties>
        <Name>ДатаОкончания</Name>
        <Type><v:Type>s:dateTime</v:Type><v:DateQualifiers><v:DateFractions>Date</v:DateFractions></v:DateQualifiers></Type>
        <FillValue t:type="s:dateTime">0001-01-01T00:00:00</FillValue>
        </Properties></Resource>
        <Resource uuid="33333333-3333-4333-8333-333333333333"><Properties>
        <Name>ДатаНапоминания</Name>
        <Type><v:Type>s:dateTime</v:Type><v:DateQualifiers><v:DateFractions>Date</v:DateFractions></v:DateQualifiers></Type>
        <FillValue t:nil="true"/>
        </Properties></Resource>"#;
    fs::write(
        registers.join("Сроки.xml"),
        descriptor("InformationRegister", "Сроки", "", children),
    )
    .unwrap();
    let before = super::bytes(&directory.0);
    for locale in ["ru-RU", "en-US"] {
        let mut client = Client::new(locale);
        client.initialize(locale);
        let open = client.open(&directory.0);
        let mut read = |name| {
            let id = format!("information-register:Сроки/resource:{name}");
            let result = client.ok(
                "metadata/properties",
                context(&open, json!({"objectId":id})),
            );
            property(&result, "FillValue").clone()
        };
        let date = read("ДатаОкончания");
        assert_eq!(
            date["value"],
            json!({"kind":"text","text":"0001-01-01T00:00:00",
            "caption":{"ru-RU":"Пустая дата","en-US":"Empty date"}})
        );
        assert_eq!(date["qualifiers"][0]["value"], "s:dateTime");
        let nil = read("ДатаНапоминания");
        assert!(nil["value"].get("caption").is_none());
        assert_eq!(nil["presentation"]["caption"]["ru-RU"], "Не задано");
        client.finish();
        assert_eq!(super::bytes(&directory.0), before);
    }
}

/// Structured constraints preserve type order and never change the inspected UTF-8 source.
#[test]
fn process_type_constraints_preserve_raw_ranges_and_both_locales() {
    let directory = TestDir::new();
    fixture(&directory.0, "configuration");
    let source = directory.0.join("src");
    fs::write(
        source.join("Configuration.xml"),
        descriptor(
            "Configuration",
            "Пример",
            "",
            "<InformationRegister>Показатели</InformationRegister>",
        ),
    )
    .unwrap();
    let registers = source.join("InformationRegisters");
    fs::create_dir_all(&registers).unwrap();
    let valid = "<Type>
        <v:Type>s:dateTime</v:Type><v:Type>s:boolean</v:Type><v:Type>s:decimal</v:Type><v:Type>s:string</v:Type>
        <v:NumberQualifiers><v:Digits>15</v:Digits><v:FractionDigits>2</v:FractionDigits><v:AllowedSign>Nonnegative</v:AllowedSign></v:NumberQualifiers>
        <v:StringQualifiers><v:Length>40</v:Length><v:AllowedLength>Fixed</v:AllowedLength></v:StringQualifiers>
        <v:DateQualifiers><v:DateFractions>Time</v:DateFractions></v:DateQualifiers>
        </Type>";
    let invalid = valid.replace(">2<", ">16<");
    let children = format!(
        r#"<Resource uuid="22222222-2222-4222-8222-222222222222"><Properties>
        <Name>Значение</Name>{valid}</Properties></Resource>
        <Resource uuid="33333333-3333-4333-8333-333333333333"><Properties>
        <Name>Ошибка</Name>{invalid}</Properties></Resource>"#
    );
    let xml = format!(
        "\u{feff}{}",
        descriptor("InformationRegister", "Показатели", "", &children)
    );
    fs::write(registers.join("Показатели.xml"), xml.as_bytes()).unwrap();
    let before = super::bytes(&directory.0);
    let mut expected = None;
    for locale in ["ru-RU", "en-US"] {
        let mut client = Client::new(locale);
        client.initialize(locale);
        let open = client.open(&directory.0);
        let mut results = Vec::new();
        for (name, raw) in [("Значение", valid), ("Ошибка", invalid.as_str())] {
            let result = client.ok(
                "metadata/properties",
                context(
                    &open,
                    json!({"objectId":format!("information-register:Показатели/resource:{name}")}),
                ),
            );
            let field = property(&result, "Type");
            let range: std::ops::Range<usize> =
                serde_json::from_value(field["range"].clone()).unwrap();
            assert_eq!(&xml[range], raw);
            assert_eq!(field["value"]["kind"], "record");
            assert_eq!(field["presentation"]["kind"], "types");
            let items = field["presentation"]["items"].as_array().unwrap();
            assert_eq!(items.len(), 4);
            if name == "Значение" {
                assert_eq!(
                    items[0]["constraints"],
                    json!({"kind":"date","dateFractions":"Time"})
                );
                assert!(items[1].get("constraints").is_none());
                assert_eq!(
                    items[2]["constraints"],
                    json!({"kind":"number","digits":15,"fractionDigits":2,"allowedSign":"Nonnegative"})
                );
                assert_eq!(
                    items[3]["constraints"],
                    json!({"kind":"string","length":40,"allowedLength":"Fixed"})
                );
                let fields = field["value"]["fields"].as_array().unwrap();
                assert_eq!(fields.len(), 7);
                for (field, raw_type) in
                    fields
                        .iter()
                        .zip(["s:dateTime", "s:boolean", "s:decimal", "s:string"])
                {
                    assert_eq!(field["value"]["text"], raw_type);
                }
                assert_eq!(fields[4]["key"]["name"], "NumberQualifiers");
                assert_eq!(fields[5]["key"]["name"], "StringQualifiers");
                assert_eq!(fields[6]["key"]["name"], "DateQualifiers");
            } else {
                assert!(items.iter().all(|item| item.get("constraints").is_none()));
                assert_eq!(
                    field["value"]["fields"][4]["value"]["fields"][1]["value"]["text"],
                    "16"
                );
            }
            results.push(result["properties"].clone());
        }
        if let Some(expected) = &expected {
            assert_eq!(&results, expected);
        }
        expected = Some(results);
        client.finish();
        assert_eq!(super::bytes(&directory.0), before);
    }
}

/// Unsafe guesses and future type qualifiers remain visible through the original structure.
#[test]
fn process_unknown_type_shapes_and_foreign_annotations_stay_raw() {
    let directory = TestDir::new();
    fixture(&directory.0, "configuration");
    for fields in [
        r"<Type><v:Type>c:CommonFormManager.Main</v:Type></Type>",
        r"<Type><v:Type>s:string</v:Type><v:StringQualifiers><v:Length>100</v:Length><v:Future>keep</v:Future></v:StringQualifiers></Type>",
        r#"<Type><v:Type xmlns:c="urn:foreign">c:CatalogRef.Companies</v:Type></Type>"#,
        r"<Type><v:Type>s:string</v:Type><v:DateQualifiers><v:DateFractions>Date</v:DateFractions></v:DateQualifiers></Type>",
        r#"<Type><v:Type extra="keep">s:string</v:Type></Type>"#,
        r#"<Type xmlns:q="urn:foreign" q:nil="true"/>"#,
    ] {
        fs::write(
            directory.0.join("src/Configuration.xml"),
            descriptor("Configuration", "Test", fields, ""),
        )
        .unwrap();
        let mut client = Client::new("ru-RU");
        client.initialize("ru-RU");
        let open = client.open(&directory.0);
        let result = client.ok(
            "metadata/properties",
            context(
                &open,
                json!({"objectId":open["projects"][0]["root"]["objectId"]}),
            ),
        );
        assert!(
            property(&result, "Type").get("presentation").is_none(),
            "{result}"
        );
        client.finish();
    }
}

/// Real accounting exports use untyped selectors, field paths and typed data references together.
#[test]
fn process_accounting_selectors_and_nested_references() {
    let directory = TestDir::new();
    fixture(&directory.0, "configuration");
    let source = directory.0.join("src");
    write_reference_fixture(&source);
    for (folder, kind, name) in [
        ("Styles", "Style", "Dark"),
        ("Languages", "Language", "Russian"),
        ("CommonPictures", "CommonPicture", "Logo"),
        ("SettingsStorages", "SettingsStorage", "Reports"),
        ("Enums", "Enum", "Status"),
    ] {
        fs::create_dir_all(source.join(folder)).unwrap();
        let children = if kind == "Enum" {
            "<EnumValue uuid='22222222-2222-2222-2222-222222222222'><Properties><Name>Active</Name></Properties></EnumValue>"
        } else {
            ""
        };
        fs::write(
            source.join(folder).join(format!("{name}.xml")),
            descriptor(kind, name, "", children),
        )
        .unwrap();
    }
    let fields = r"<DefaultStyle>Style.Dark</DefaultStyle><DefaultLanguage>Language.Russian</DefaultLanguage>
        <ReportsVariantsStorage>SettingsStorage.Reports</ReportsVariantsStorage>
        <AuxiliaryReportForm>CommonForm.Main</AuxiliaryReportForm><DefaultInterface/>
        <Picture><r:Ref>CommonPicture.Logo</r:Ref></Picture>
        <InputByString><r:Field>Catalog.Companies.StandardAttribute.Description</r:Field></InputByString>
        <FillValue t:type='r:DesignTimeRef'>Enum.Status.EnumValue.Active</FillValue>
        <Empty t:type='r:DesignTimeRef'>Catalog.Companies.EmptyRef</Empty>
        <Comment>Language.Russian</Comment><Other><r:Ref>CommonPicture.Logo</r:Ref></Other>";
    fs::write(source.join("Configuration.xml"), descriptor("Configuration", "Test", fields,
        "<Style>Dark</Style><Language>Russian</Language><SettingsStorage>Reports</SettingsStorage><CommonForm>Main</CommonForm><Catalog>Companies</Catalog><CommonPicture>Logo</CommonPicture><Enum>Status</Enum>")).unwrap();
    let mut client = Client::new("ru-RU");
    client.initialize("ru-RU");
    let open = client.open(&directory.0);
    let result = client.ok(
        "metadata/properties",
        context(
            &open,
            json!({"objectId":open["projects"][0]["root"]["objectId"]}),
        ),
    );
    for (key, target) in [
        ("DefaultStyle", "style:Dark"),
        ("DefaultLanguage", "language:Russian"),
        ("ReportsVariantsStorage", "settings-storage:Reports"),
        ("AuxiliaryReportForm", "common-form:Main"),
        ("FillValue", "enum:Status/enum-value:Active"),
    ] {
        assert_eq!(
            property(&result, key)["presentation"]["target"],
            target,
            "{key}"
        );
        let reveal = client.ok(
            "metadata/reveal",
            context(&open, json!({"objectId":target})),
        );
        assert_eq!(
            reveal["ancestry"].as_array().unwrap().last().unwrap()["objectId"],
            target
        );
    }
    let picture = &property(&result, "Picture")["value"]["fields"][0];
    assert_eq!(picture["presentation"]["target"], "common-picture:Logo");
    let standard = &property(&result, "InputByString")["value"]["fields"][0]["presentation"];
    assert_eq!(standard["target"], "catalog:Companies");
    assert_eq!(standard["caption"]["ru-RU"], "Наименование");
    assert_eq!(standard["detail"]["ru-RU"], "Организации");
    assert_eq!(
        property(&result, "Empty")["presentation"]["caption"]["en-US"],
        "Empty reference"
    );
    assert_eq!(
        property(&result, "DefaultInterface")["presentation"]["kind"],
        "empty"
    );
    assert!(property(&result, "Comment").get("presentation").is_none());
    assert!(
        property(&result, "Other")["value"]["fields"][0]
            .get("presentation")
            .is_none()
    );
    client.finish();
}

/// Design-time predefined names resolve nested groups and never select an ambiguous match.
#[test]
fn process_predefined_references_are_lazy_and_unambiguous() {
    let directory = TestDir::new();
    fixture(&directory.0, "configuration");
    let source = directory.0.join("src");
    write_reference_fixture(&source);
    fs::create_dir_all(source.join("Catalogs/Companies/Ext")).unwrap();
    fs::write(source.join("Catalogs/Companies/Ext/Predefined.xml"), r#"<PredefinedData xmlns="http://v8.1c.ru/8.3/xcf/predef"><Item><Name>Group</Name><ChildItems><Item><Name>Main</Name><Description>Основная организация</Description></Item><Item><Name>Duplicate</Name></Item></ChildItems></Item><Item><Name>Duplicate</Name></Item></PredefinedData>"#).unwrap();
    let fields = r"<FillValue t:type='r:DesignTimeRef'>Catalog.Companies.Main</FillValue>
        <Missing t:type='r:DesignTimeRef'>Catalog.Companies.Absent</Missing>
        <Ambiguous t:type='r:DesignTimeRef'>Catalog.Companies.Duplicate</Ambiguous>";
    fs::write(
        source.join("Configuration.xml"),
        descriptor(
            "Configuration",
            "Test",
            fields,
            "<Catalog>Companies</Catalog>",
        ),
    )
    .unwrap();
    let mut client = Client::new("ru-RU");
    client.initialize("ru-RU");
    let open = client.open(&directory.0);
    let result = client.ok(
        "metadata/properties",
        context(
            &open,
            json!({"objectId":open["projects"][0]["root"]["objectId"]}),
        ),
    );
    let target = "catalog:Companies/predefined-item:Group/predefined-item:Main";
    let value = &property(&result, "FillValue")["presentation"];
    assert_eq!(value["target"], target);
    assert_eq!(value["caption"]["ru-RU"], "Основная организация");
    assert_eq!(
        property(&result, "Missing")["presentation"]["status"],
        "missing"
    );
    assert_eq!(
        property(&result, "Ambiguous")["presentation"]["status"],
        "unavailable"
    );
    let reveal = client.ok(
        "metadata/reveal",
        context(&open, json!({"objectId":target})),
    );
    assert_eq!(
        reveal["ancestry"].as_array().unwrap().last().unwrap()["objectId"],
        target
    );
    let item = client.ok(
        "metadata/properties",
        context(&open, json!({"objectId":target})),
    );
    assert_eq!(
        property(&item, "Description")["value"]["text"],
        "Основная организация"
    );
    client.finish();
}

/// `QName` type sets and singleton types coexist without losing primitive constraints or namespace checks.
#[test]
fn process_type_sets_and_typed_enum_values_are_readable() {
    let directory = TestDir::new();
    fixture(&directory.0, "configuration");
    let source = directory.0.join("src");
    write_reference_fixture(&source);
    for (folder, tag, name) in [
        ("DefinedTypes", "DefinedType", "Price"),
        (
            "ChartsOfCharacteristicTypes",
            "ChartOfCharacteristicTypes",
            "Options",
        ),
        ("Constants", "Constant", "Setting"),
        ("BusinessProcesses", "BusinessProcess", "Flow"),
    ] {
        fs::create_dir_all(source.join(folder)).unwrap();
        fs::write(
            source.join(folder).join(format!("{name}.xml")),
            descriptor(tag, name, "", ""),
        )
        .unwrap();
    }
    let fields = r"<Type><v:TypeSet>c:DefinedType.Price</v:TypeSet><v:TypeSet>c:Characteristic.Options</v:TypeSet>
        <v:TypeSet>c:AnyIBRef</v:TypeSet><v:TypeSet>c:DocumentRef</v:TypeSet>
        <v:Type>c:ConstantValueManager.Setting</v:Type><v:Type>c:BusinessProcessRoutePointRef.Flow</v:Type>
        <v:Type>s:string</v:Type><v:StringQualifiers><v:Length>20</v:Length></v:StringQualifiers></Type>
        <FillValue xmlns:e='http://v8.1c.ru/8.1/data/enterprise' t:type='e:AccountType'>Active</FillValue>
        <Other xmlns:e='urn:foreign' t:type='e:AccountType'>Active</Other>
        <XDTOValueType>s:int</XDTOValueType><Picture><r:Ref>StdPicture.Print</r:Ref></Picture>";
    fs::write(source.join("Configuration.xml"), descriptor("Configuration", "Test", fields,
        "<DefinedType>Price</DefinedType><ChartOfCharacteristicTypes>Options</ChartOfCharacteristicTypes><Constant>Setting</Constant><BusinessProcess>Flow</BusinessProcess>")).unwrap();
    let mut client = Client::new("ru-RU");
    client.initialize("ru-RU");
    let open = client.open(&directory.0);
    let result = client.ok(
        "metadata/properties",
        context(
            &open,
            json!({"objectId":open["projects"][0]["root"]["objectId"]}),
        ),
    );
    let items = property(&result, "Type")["presentation"]["items"]
        .as_array()
        .unwrap();
    assert_eq!(items.len(), 7);
    assert_eq!(items[0]["target"], "defined-type:Price");
    assert_eq!(items[1]["target"], "chart-of-characteristic-types:Options");
    assert_eq!(
        items[2]["caption"]["ru-RU"],
        "Любая ссылка информационной базы"
    );
    assert_eq!(items[3]["caption"]["en-US"], "Any document");
    assert!(items[3].get("target").is_none());
    assert_eq!(items[4]["target"], "constant:Setting");
    assert_eq!(items[5]["target"], "business-process:Flow");
    assert!(items[6]["detail"]["ru-RU"].as_str().unwrap().contains("20"));
    assert_eq!(
        property(&result, "FillValue")["value"]["caption"]["ru-RU"],
        "Активный"
    );
    assert!(property(&result, "Other")["value"].get("caption").is_none());
    assert_eq!(
        property(&result, "XDTOValueType")["value"]["caption"]["en-US"],
        "Integer (32-bit)"
    );
    assert_eq!(
        property(&result, "Picture")["value"]["fields"][0]["value"]["caption"]["ru-RU"],
        "Печать"
    );
    client.finish();
}

/// Inline command references use owner XML, while handler links keep the procedure name visible.
#[test]
fn process_inline_commands_and_procedure_selectors() {
    let directory = TestDir::new();
    fixture(&directory.0, "configuration");
    let source = directory.0.join("src");
    write_reference_fixture(&source);
    let command = "<Command uuid='22222222-2222-2222-2222-222222222222'><Properties><Name>Open</Name><Group>FormNavigationPanelImportant</Group></Properties></Command>";
    fs::write(
        source.join("Catalogs/Companies.xml"),
        descriptor("Catalog", "Companies", "", command),
    )
    .unwrap();
    fs::create_dir_all(source.join("CommonModules")).unwrap();
    fs::write(
        source.join("CommonModules/Actions.xml"),
        descriptor("CommonModule", "Actions", "", ""),
    )
    .unwrap();
    fs::create_dir_all(source.join("EventSubscriptions")).unwrap();
    fs::write(
        source.join("EventSubscriptions/OnWrite.xml"),
        descriptor(
            "EventSubscription",
            "OnWrite",
            "<Handler>CommonModule.Actions.AfterWrite</Handler>",
            "",
        ),
    )
    .unwrap();
    fs::write(source.join("Configuration.xml"), descriptor("Configuration", "Test", "<Content><r:Item t:type='r:MDObjectRef'>Catalog.Companies.Command.Open</r:Item></Content>",
        "<Catalog>Companies</Catalog><CommonModule>Actions</CommonModule><EventSubscription>OnWrite</EventSubscription>")).unwrap();
    let mut client = Client::new("ru-RU");
    client.initialize("ru-RU");
    let open = client.open(&directory.0);
    let result = client.ok(
        "metadata/properties",
        context(
            &open,
            json!({"objectId":open["projects"][0]["root"]["objectId"]}),
        ),
    );
    let target = "catalog:Companies/command:Open";
    assert_eq!(
        property(&result, "Content")["value"]["fields"][0]["presentation"]["target"],
        target
    );
    let command = client.ok(
        "metadata/properties",
        context(&open, json!({"objectId":target})),
    );
    assert_eq!(property(&command, "Name")["value"]["text"], "Open");
    let handler = client.ok(
        "metadata/properties",
        context(&open, json!({"objectId":"event-subscription:OnWrite"})),
    );
    assert_eq!(
        property(&handler, "Handler")["presentation"]["target"],
        "common-module:Actions"
    );
    assert_eq!(
        property(&handler, "Handler")["presentation"]["caption"]["ru-RU"],
        "AfterWrite"
    );
    client.finish();
}
