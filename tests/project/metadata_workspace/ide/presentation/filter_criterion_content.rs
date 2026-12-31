//! Filter criteria refer to fields of registered objects, not arbitrary metadata.
use super::{
    Client, TestDir, assert_raw, context, descriptor, inspect, json, property, read_sheet,
};
use std::fs;

const ID: &str = "filter-criterion:Filter";
const OWNER: &str = "src/FilterCriteria/Filter.xml";
const DOC: &str = "src/Documents/Order.xml";
const DIRECT: &str = "<r:Item t:type='r:MDObjectRef'>Document.Order.Attribute.Company</r:Item>";
const TABULAR: &str =
    "<r:Item t:type='r:MDObjectRef'>Document.Order.TabularSection.Items.Attribute.Company</r:Item>";

fn fixture(props: &str, extra: &str) -> TestDir {
    let dir = TestDir::new();
    fs::write(
        dir.0.join("eska.toml"),
        "[project]\ntype='configuration'\n[build]\nplatform_version='8.3.27.2342'\n",
    )
    .unwrap();
    let declarations = "<FilterCriterion>Filter</FilterCriterion><Document>Order</Document><Catalog>Other</Catalog>";
    let children = format!(
        "<Attribute uuid='22222222-2222-4222-8222-222222222222'><Properties><Name>Company</Name><Synonym><v:item><v:lang>ru</v:lang><v:content>Организация</v:content></v:item><v:item><v:lang>en</v:lang><v:content>Company</v:content></v:item></Synonym></Properties></Attribute><TabularSection uuid='33333333-3333-4333-8333-333333333333'><Properties><Name>Items</Name></Properties><ChildObjects><Attribute uuid='44444444-4444-4444-8444-444444444444'><Properties><Name>Company</Name><Synonym><v:item><v:lang>ru</v:lang><v:content>Компания строки</v:content></v:item><v:item><v:lang>en</v:lang><v:content>Row company</v:content></v:item></Synonym></Properties></Attribute></ChildObjects></TabularSection>{extra}"
    );
    for (name, xml) in [
        (
            "src/Configuration.xml",
            descriptor("Configuration", "Sample", "", declarations),
        ),
        (OWNER, descriptor("FilterCriterion", "Filter", props, "")),
        (DOC, descriptor("Document", "Order", "", &children)),
        (
            "src/Catalogs/Other.xml",
            descriptor("Catalog", "Other", "", ""),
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
fn document_fields_match_cli_tools_rpc_with_exact_paths_and_captions() {
    let missing = TABULAR.replace(".Company</", ".Absent</");
    let list = format!("<Content>{DIRECT}{TABULAR}{missing}</Content>");
    let dir = fixture(&list, "");
    let before = super::super::bytes(&dir.0);
    let xml = fs::read_to_string(dir.0.join(OWNER)).unwrap();
    for locale in ["ru-RU", "en-US"] {
        let result = inspect(&dir, ID, locale, false);
        assert_eq!(inspect(&dir, ID, locale, true), result);
        let mut client = Client::new(locale);
        client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"filter-content","version":"1"},"locale":locale,"allowPropertyEdits":true}));
        let open = client.open(&dir.0);
        let request = || context(&open, json!({"objectId":ID}));
        let sheet = client.ok("metadata/properties", request());
        let value = property(&sheet, "Content");
        assert_eq!(value, property(&result, "Content"));
        let range: std::ops::Range<usize> = serde_json::from_value(value["range"].clone()).unwrap();
        assert_eq!(&xml[range], list);
        let rows = value["value"]["fields"].as_array().unwrap();
        assert_eq!(rows.len(), 3);
        for (row, target) in rows.iter().zip([
            "document:Order/attribute:Company",
            "document:Order/tabular-section:Items/attribute:Company",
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
            rows[0]["presentation"]["caption"],
            json!({"ru-RU":"Организация","en-US":"Company"})
        );
        assert_eq!(
            rows[1]["presentation"]["caption"],
            json!({"ru-RU":"Компания строки","en-US":"Row company"})
        );
        assert_eq!(
            rows[1]["presentation"]["detail"],
            json!({"ru-RU":"Order › Items","en-US":"Order › Items"})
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
fn invalid_shapes_and_nonfield_links_stay_raw() {
    for fields in [
        format!(
            "<Content>{}</Content>",
            DIRECT.replace("Document.Order.Attribute.Company", "Catalog.Other")
        ),
        format!(
            "<Content>{}</Content>",
            TABULAR.replace(".Attribute.Company", "")
        ),
        format!("<Content>{DIRECT}{DIRECT}</Content>"),
        format!("<Content>{DIRECT}</Content><Content/>"),
        format!("<Content custom='1'>{DIRECT}</Content>"),
        format!("<Wrapper><Content>{DIRECT}</Content></Wrapper>"),
        format!("<Content xmlns='urn:foreign'>{DIRECT}</Content>"),
        format!(
            "<Content>{}</Content>",
            TABULAR.replace("r:Item", "r:Object")
        ),
        format!(
            "<Content>{}</Content>",
            DIRECT.replace("t:type='r:MDObjectRef'", "")
        ),
        format!(
            "<Content>{}</Content>",
            TABULAR.replace("r:MDObjectRef", " r:MDObjectRef ")
        ),
        format!("<Content>{DIRECT}{}</Content>", "<r:Item/>".repeat(1024)),
    ] {
        let dir = fixture(&fields, "");
        for p in read_sheet(&dir, ID)["properties"].as_array().unwrap() {
            assert_raw(p);
        }
        let cli = inspect(&dir, ID, "en-US", false);
        assert_eq!(inspect(&dir, ID, "en-US", true), cli);
    }
}

#[test]
fn ambiguous_or_malformed_target_is_unavailable() {
    let ambiguity = "<Attribute uuid='55555555-5555-4555-8555-555555555555'><Properties><Name>company</Name></Properties></Attribute>";
    let list = format!("<Content>{DIRECT}{TABULAR}</Content>");
    let dir = fixture(&list, ambiguity);
    let sheet = read_sheet(&dir, ID);
    let rows = property(&sheet, "Content")["value"]["fields"]
        .as_array()
        .unwrap();
    assert_eq!(rows[0]["presentation"]["status"], "unavailable");
    assert!(rows[0]["presentation"].get("target").is_none());
    assert_eq!(
        rows[1]["presentation"]["target"],
        "document:Order/tabular-section:Items/attribute:Company"
    );
    let dir = fixture(&list, "");
    fs::write(dir.0.join(DOC), "<broken").unwrap();
    for row in property(&read_sheet(&dir, ID), "Content")["value"]["fields"]
        .as_array()
        .unwrap()
    {
        assert_eq!(row["presentation"]["status"], "unavailable");
        assert!(row["presentation"].get("target").is_none());
    }
}

#[test]
fn extension_criterion_stays_raw() {
    let dir = fixture(&format!("<Content>{DIRECT}{TABULAR}</Content>"), "");
    super::make_extension(&dir);
    assert_raw(property(&read_sheet(&dir, ID), "Content"));
}
