//! `InputByString` must remain a same-owner explicit field selector.
use super::{
    Client, TestDir, assert_raw, context, descriptor, inspect, json, property, read_sheet,
};
use serde_json::Value;
use std::fs;
const OWNER: &str = "catalog:Companies";
const FILE: &str = "src/Catalogs/Companies.xml";
pub(super) const ATTRIBUTE: &str = "<Attribute uuid='22222222-2222-4222-8222-222222222222'><Properties><Name>TaxId</Name><Synonym><v:item><v:lang>ru</v:lang><v:content>ИНН</v:content></v:item><v:item><v:lang>en</v:lang><v:content>Tax ID</v:content></v:item></Synonym></Properties></Attribute>";
fn field(raw: &str) -> String {
    format!("<r:Field>{raw}</r:Field>")
}
fn list(rows: &[&str]) -> String {
    format!(
        "<InputByString>{}</InputByString>",
        rows.iter().map(|r| field(r)).collect::<String>()
    )
}
pub(super) fn fixture(properties: &str, children: &str, declarations: &str) -> TestDir {
    let dir = TestDir::new();
    fs::write(
        dir.0.join("eska.toml"),
        "[project]\ntype='configuration'\n[build]\nplatform_version='8.3.27.2342'\n",
    )
    .unwrap();
    let declarations =
        format!("<Catalog>Companies</Catalog><Catalog>Other</Catalog>{declarations}");
    write(
        &dir,
        "src/Configuration.xml",
        "Configuration",
        "Sample",
        "",
        &declarations,
    );
    write(&dir, FILE, "Catalog", "Companies", properties, children);
    write(
        &dir,
        "src/Catalogs/Other.xml",
        "Catalog",
        "Other",
        "<CodeLength>9</CodeLength>",
        ATTRIBUTE,
    );
    dir
}
pub(super) fn write(
    dir: &TestDir,
    file: &str,
    kind: &str,
    name: &str,
    properties: &str,
    children: &str,
) {
    let path = dir.0.join(file);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(
        path,
        descriptor(kind, name, properties, children).replacen(
            "<MetaDataObject ",
            "<MetaDataObject version='2.20' ",
            1,
        ),
    )
    .unwrap();
}
fn rows(v: &Value) -> &[Value] {
    property(v, "InputByString")["value"]["fields"]
        .as_array()
        .unwrap()
}
#[test]
fn explicit_standard_and_own_fields_match_cli_tools_and_rpc() {
    let properties = format!(
        "<CodeLength>9</CodeLength><DescriptionLength>50</DescriptionLength><Synonym><v:item><v:lang>ru</v:lang><v:content>Организации</v:content></v:item></Synonym>{}",
        list(&[
            "Catalog.Companies.StandardAttribute.Code",
            "Catalog.Companies.Attribute.TaxId",
            "Catalog.Companies.StandardAttribute.Description"
        ])
    );
    let dir = fixture(&properties, ATTRIBUTE, "");
    let before = super::super::bytes(&dir.0);
    for lang in ["ru-RU", "en-US"] {
        let c = inspect(&dir, OWNER, lang, false);
        assert_eq!(inspect(&dir, OWNER, lang, true), c);
        let mut client = Client::new(lang);
        client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"input","version":"1"},"locale":lang,"allowPropertyEdits":true}));
        let open = client.open(&dir.0);
        let request = || context(&open, json!({"objectId":OWNER}));
        let r = client.ok("metadata/properties", request());
        assert_eq!(property(&r, "InputByString"), property(&c, "InputByString"));
        for (row, target) in
            rows(&r)
                .iter()
                .zip([OWNER, "catalog:Companies/attribute:TaxId", OWNER])
        {
            assert_eq!(row["presentation"]["target"], target);
            let reveal = client.ok(
                "metadata/reveal",
                context(&open, json!({"objectId":target})),
            );
            assert_eq!(
                reveal["ancestry"].as_array().unwrap().last().unwrap()["objectId"],
                target
            );
        }
        assert_eq!(rows(&r)[0]["presentation"]["caption"]["ru-RU"], "Код");
        assert_eq!(
            rows(&r)[1]["presentation"]["caption"],
            json!({"ru-RU":"ИНН","en-US":"Tax ID"})
        );
        assert_eq!(
            rows(&r)[2]["presentation"]["caption"]["en-US"],
            "Description"
        );
        assert_eq!(
            rows(&r)[0]["presentation"]["detail"]["ru-RU"],
            "Организации"
        );
        let edit = client.ok("metadata/propertyEditing", request());
        let mut expected = context(&open, c["editing"].clone());
        expected["eventSequence"] = json!("0");
        assert_eq!(edit, expected);
        client.finish();
        assert_eq!(super::super::bytes(&dir.0), before);
    }
}
#[test]
fn standard_fields_require_the_observed_owner_and_positive_length() {
    let dir = fixture(
        "<CodeLength>0</CodeLength><DescriptionLength>20</DescriptionLength>",
        "",
        "<Document>Order</Document><BusinessProcess>Dispatch</BusinessProcess><Task>Assignment</Task><ChartOfAccounts>Ledger</ChartOfAccounts><ChartOfCharacteristicTypes>Types</ChartOfCharacteristicTypes><ChartOfCalculationTypes>Calculation</ChartOfCalculationTypes><ExchangePlan>Sync</ExchangePlan>",
    );
    for (folder, kind, id, name, standard, settings) in [
        (
            "Documents",
            "Document",
            "document:Order",
            "Order",
            "Number",
            "<NumberLength>11</NumberLength><NumberType>String</NumberType>",
        ),
        (
            "BusinessProcesses",
            "BusinessProcess",
            "business-process:Dispatch",
            "Dispatch",
            "Number",
            "<NumberLength>9</NumberLength>",
        ),
        (
            "Tasks",
            "Task",
            "task:Assignment",
            "Assignment",
            "Description",
            "<DescriptionLength>20</DescriptionLength>",
        ),
        (
            "ChartsOfAccounts",
            "ChartOfAccounts",
            "chart-of-accounts:Ledger",
            "Ledger",
            "Code",
            "<CodeLength>9</CodeLength>",
        ),
        (
            "ChartsOfCharacteristicTypes",
            "ChartOfCharacteristicTypes",
            "chart-of-characteristic-types:Types",
            "Types",
            "Description",
            "<DescriptionLength>20</DescriptionLength>",
        ),
        (
            "ChartsOfCalculationTypes",
            "ChartOfCalculationTypes",
            "chart-of-calculation-types:Calculation",
            "Calculation",
            "Code",
            "<CodeLength>9</CodeLength>",
        ),
        (
            "ExchangePlans",
            "ExchangePlan",
            "exchange-plan:Sync",
            "Sync",
            "Description",
            "<DescriptionLength>20</DescriptionLength>",
        ),
    ] {
        let raw = format!("{kind}.{name}.StandardAttribute.{standard}");
        let props = format!("{settings}{}", list(&[&raw]));
        let file = format!("src/{folder}/{name}.xml");
        write(&dir, &file, kind, name, &props, "");
        let c = inspect(&dir, id, "en-US", false);
        assert_eq!(rows(&c)[0]["presentation"]["target"], id);
        assert_eq!(inspect(&dir, id, "en-US", true), c);
        write(&dir, &file, kind, name, &list(&[&raw]), "");
        assert_raw(&rows(&read_sheet(&dir, id))[0]);
    }
}
#[test]
fn invalid_shapes_cross_owner_missing_and_duplicate_fields_do_not_navigate() {
    for props in [
        list(&["Catalog.Other.Attribute.TaxId","Catalog.Other.StandardAttribute.Code","Catalog.Companies.StandardAttribute.Ref"]),
        list(&["Catalog.Companies.StandardAttribute.Code","Catalog.Companies.StandardAttribute.code"]),
        list(&["Catalog.Companies.Attribute.TaxId","Catalog.Companies.Attribute.taxid"]),
        "<InputByString><r:Field x='1'>Catalog.Companies.Attribute.TaxId</r:Field></InputByString>".into(),
        "<InputByString><r:Field t:type='r:MDObjectRef'>Catalog.Companies.Attribute.TaxId</r:Field></InputByString>".into(),
        format!("<Wrapper>{}</Wrapper>",list(&["Catalog.Companies.Attribute.TaxId"])),
        format!("{}<InputByString/>",list(&["Catalog.Companies.Attribute.TaxId"])),
        "<InputByString xmlns='urn:foreign'><r:Field>Catalog.Companies.Attribute.TaxId</r:Field></InputByString>".into(),
        format!("<InputByString>{}{}</InputByString>",field("Catalog.Companies.Attribute.TaxId"),"<r:Field/>".repeat(1024)),
        list(&["Catalog.Companies.StandardAttribute.Code"]),
        format!("<CodeLength>9</CodeLength><CodeLength>8</CodeLength>{}",list(&["Catalog.Companies.StandardAttribute.Code"])),
    ]{
        let dir=fixture(&props,ATTRIBUTE,"");
        let sheet=read_sheet(&dir,OWNER);
        for p in sheet["properties"].as_array().unwrap(){
            if matches!(p["key"]["name"].as_str(),Some("InputByString"|"Wrapper")){assert_raw(p)}
        }
    }
    let dir = fixture(
        &list(&["Catalog.Companies.Attribute.Missing"]),
        ATTRIBUTE,
        "",
    );
    assert!(
        rows(&read_sheet(&dir, OWNER))[0]["presentation"]
            .get("target")
            .is_none()
    );
    let dir = fixture(
        &list(&["Catalog.Companies.Attribute.TaxId"]),
        &format!(
            "{ATTRIBUTE}{}",
            ATTRIBUTE.replace("TaxId", "taxid").replace(
                "22222222-2222-4222-8222-222222222222",
                "33333333-3333-4333-8333-333333333333"
            )
        ),
        "",
    );
    assert!(
        rows(&read_sheet(&dir, OWNER))[0]["presentation"]
            .get("target")
            .is_none()
    );
    let dir = fixture(
        &list(&["Catalog.Companies.Attribute.TaxId"]),
        ATTRIBUTE,
        "<Catalog>companies</Catalog>",
    );
    assert_raw(property(&read_sheet(&dir, OWNER), "InputByString"));
    let dir = fixture(&list(&["Catalog.Companies.Attribute.TaxId"]), ATTRIBUTE, "");
    super::make_extension(&dir);
    assert_raw(property(&read_sheet(&dir, OWNER), "InputByString"));
}
