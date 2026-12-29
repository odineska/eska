//! Resolve only the canonical Use domain of functional-option parameters.
use super::{
    Client, TestDir, assert_raw, context, descriptor, inspect, json, property, read_sheet,
};
use std::fs;

const ID: &str = "functional-option-parameter:Filter";
const OWNER: &str = "src/FunctionalOptionsParameters/Filter.xml";
const REGISTER: &str = "src/InformationRegisters/Settings.xml";
const CATALOG: &str = "<r:Item t:type='r:MDObjectRef'>Catalog.Company</r:Item>";
const DIMENSION: &str =
    "<r:Item t:type='r:MDObjectRef'>InformationRegister.Settings.Dimension.Company</r:Item>";
const RESOURCE: &str =
    "<r:Item t:type='r:MDObjectRef'>InformationRegister.Settings.Resource.Company</r:Item>";

fn sample(properties: &str, extra: &str) -> TestDir {
    let dir = TestDir::new();
    fs::write(
        dir.0.join("eska.toml"),
        "[project]\ntype='configuration'\n[build]\nplatform_version='8.3.27.2342'\n",
    )
    .unwrap();
    let declarations = "<FunctionalOptionsParameter>Filter</FunctionalOptionsParameter><Catalog>Company</Catalog><InformationRegister>Settings</InformationRegister>";
    let children = format!(
        "<Dimension uuid='22222222-2222-4222-8222-222222222222'><Properties><Name>Company</Name><Synonym><v:item><v:lang>ru</v:lang><v:content>Организация</v:content></v:item><v:item><v:lang>en</v:lang><v:content>Company</v:content></v:item></Synonym></Properties></Dimension><Resource uuid='33333333-3333-4333-8333-333333333333'><Properties><Name>Company</Name></Properties></Resource>{extra}"
    );
    for (name, xml) in [
        (
            "src/Configuration.xml",
            descriptor("Configuration", "Sample", "", declarations),
        ),
        (
            OWNER,
            descriptor("FunctionalOptionsParameter", "Filter", properties, ""),
        ),
        (
            "src/Catalogs/Company.xml",
            descriptor("Catalog", "Company", "", ""),
        ),
        (
            REGISTER,
            descriptor("InformationRegister", "Settings", "", &children),
        ),
    ] {
        let path = dir.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            path,
            xml.replacen("<MetaDataObject ", "<MetaDataObject version='2.20' ", 1),
        )
        .unwrap();
    }
    dir
}

#[test]
fn catalog_dimension_and_missing_targets_match_cli_tools_rpc() {
    let missing = DIMENSION.replace(".Company</", ".Absent</");
    let list = format!("<Use>{CATALOG}{DIMENSION}{missing}</Use>");
    let dir = sample(&list, "");
    let before = super::super::bytes(&dir.0);
    let xml = fs::read_to_string(dir.0.join(OWNER)).unwrap();
    for locale in ["ru-RU", "en-US"] {
        let result = inspect(&dir, ID, locale, false);
        assert_eq!(inspect(&dir, ID, locale, true), result);
        let mut client = Client::new(locale);
        client.ok("initialize", json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"parameter-use","version":"1"},"locale":locale,"allowPropertyEdits":true}));
        let open = client.open(&dir.0);
        let request = || context(&open, json!({"objectId":ID}));
        let sheet = client.ok("metadata/properties", request());
        let value = property(&sheet, "Use");
        assert_eq!(value, property(&result, "Use"));
        let range: std::ops::Range<usize> = serde_json::from_value(value["range"].clone()).unwrap();
        assert_eq!(&xml[range], list);
        let rows = value["value"]["fields"].as_array().unwrap();
        assert_eq!(rows.len(), 3);
        for (row, target) in rows.iter().zip([
            "catalog:Company",
            "information-register:Settings/dimension:Company",
        ]) {
            assert_eq!(row["presentation"]["target"], target);
            assert_eq!(row["presentation"]["status"], "resolved");
            let reveal = client.ok(
                "metadata/reveal",
                context(&open, json!({"objectId":target})),
            );
            assert_eq!(
                reveal["ancestry"].as_array().unwrap().last().unwrap()["objectId"],
                target
            );
        }
        assert_eq!(
            rows[1]["presentation"]["caption"],
            json!({"ru-RU":"Организация","en-US":"Company"})
        );
        assert_eq!(
            rows[1]["presentation"]["detail"],
            json!({"ru-RU":"Settings","en-US":"Settings"})
        );
        assert_eq!(rows[2]["presentation"]["status"], "missing");
        assert!(rows[2]["presentation"].get("target").is_none());
        let editing = client.ok("metadata/propertyEditing", request());
        let mut expected = context(&open, result["editing"].clone());
        expected["eventSequence"] = json!("0");
        assert_eq!(editing, expected);
        client.finish();
        assert_eq!(super::super::bytes(&dir.0), before);
    }
}

#[test]
fn invalid_domain_or_shape_stays_raw() {
    for fields in [
        format!("<Use>{RESOURCE}</Use>"),
        format!("<Use>{CATALOG}{CATALOG}</Use>"),
        format!("<Use>{CATALOG}</Use><Use/>"),
        format!(
            "<Use>{}</Use>",
            CATALOG.replace("Catalog.Company", "Catalog.company")
        ),
        format!("<Use custom='1'>{CATALOG}</Use>"),
        format!("<Wrapper><Use>{CATALOG}</Use></Wrapper>"),
        format!("<Use xmlns='urn:foreign'>{CATALOG}</Use>"),
        format!("<Use>{}</Use>", DIMENSION.replace("r:Item", "r:Object")),
        format!(
            "<Use>{}</Use>",
            CATALOG.replace("t:type='r:MDObjectRef'", "")
        ),
        format!(
            "<Use>{}</Use>",
            DIMENSION.replace("r:MDObjectRef", " r:MDObjectRef ")
        ),
        format!("<Use>{CATALOG}{}</Use>", "<r:Item/>".repeat(1024)),
    ] {
        let dir = sample(&fields, "");
        for p in read_sheet(&dir, ID)["properties"].as_array().unwrap() {
            // A syntactically correct but case-mismatched registered target may
            // be reported as missing; it can never be a navigable target.
            if fields.contains("Catalog.company") {
                if p["key"]["name"] == "Use" {
                    assert!(
                        p["value"]["fields"][0]["presentation"]
                            .get("target")
                            .is_none()
                    );
                }
            } else {
                assert_raw(p);
            }
        }
        let c = inspect(&dir, ID, "en-US", false);
        assert_eq!(inspect(&dir, ID, "en-US", true), c);
    }
}

#[test]
fn ambiguous_and_wrong_child_targets_do_not_resolve() {
    let ambiguity = "<Dimension uuid='44444444-4444-4444-8444-444444444444'><Properties><Name>company</Name></Properties></Dimension>";
    let dir = sample(&format!("<Use>{DIMENSION}</Use>"), ambiguity);
    let sheet = read_sheet(&dir, ID);
    let row = &property(&sheet, "Use")["value"]["fields"][0];
    assert_eq!(row["presentation"]["status"], "unavailable");
    assert!(row["presentation"].get("target").is_none());
}

#[test]
fn extension_parameter_has_no_navigation_target() {
    let dir = sample(&format!("<Use>{CATALOG}{DIMENSION}</Use>"), "");
    super::make_extension(&dir);
    assert_raw(property(&read_sheet(&dir, ID), "Use"));
}
