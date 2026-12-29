//! A saved choice form must match a single concrete reference type and exact declaration.
use super::input_by_string::{fixture, write};
use super::{Client, TestDir, assert_raw, context, inspect, json, property, read_sheet};
const ATTR: &str = "catalog:Companies/attribute:Owner";
const DOC_ATTR: &str = "document:Order/tabular-section:Rows/attribute:Owner";
const RAW: &str = "Catalog.Other.Form.Choice";
const TARGET: &str = "catalog:Other/form:Choice";
fn choice(raw: &str) -> String {
    format!("<ChoiceForm>{raw}</ChoiceForm>")
}
fn ty(reference: &str) -> String {
    format!("<Type><v:Type>c:{reference}</v:Type></Type>")
}
fn attribute(props: &str) -> String {
    format!(
        "<Attribute uuid='22222222-2222-4222-8222-222222222222'><Properties><Name>Owner</Name>{props}</Properties></Attribute>"
    )
}
fn sample(props: &str) -> TestDir {
    let dir = fixture(
        "",
        &attribute(props),
        "<Document>Order</Document><Document>Target</Document>",
    );
    write(
        &dir,
        "src/Documents/Order.xml",
        "Document",
        "Order",
        "",
        &format!(
            "<TabularSection uuid='33333333-3333-4333-8333-333333333333'><Properties><Name>Rows</Name></Properties><ChildObjects>{}</ChildObjects></TabularSection>",
            attribute(&format!(
                "{}{}",
                ty("DocumentRef.Target"),
                choice("Document.Target.Form.Choice")
            ))
        ),
    );
    write(
        &dir,
        "src/Catalogs/Other.xml",
        "Catalog",
        "Other",
        "<Synonym><v:item><v:lang>ru</v:lang><v:content>Другой</v:content></v:item></Synonym>",
        "<Form>Choice</Form>",
    );
    write(
        &dir,
        "src/Documents/Target.xml",
        "Document",
        "Target",
        "",
        "<Form>Choice</Form>",
    );
    for path in [
        "src/Catalogs/Other/Forms/Choice.xml",
        "src/Documents/Target/Forms/Choice.xml",
    ] {
        write(
            &dir,
            path,
            "Form",
            "Choice",
            "<Synonym><v:item><v:lang>ru</v:lang><v:content>Форма выбора</v:content></v:item><v:item><v:lang>en</v:lang><v:content>Choice form</v:content></v:item></Synonym>",
            "",
        );
    }
    dir
}
#[test]
fn exact_choice_form_for_attribute_and_tabular_field_matches_all_transports() {
    let dir = sample(&format!("{}{}", ty("CatalogRef.Other"), choice(RAW)));
    let before = super::super::bytes(&dir.0);
    for lang in ["ru-RU", "en-US"] {
        let mut client = Client::new(lang);
        client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"attribute-choice-form","version":"1"},"locale":lang,"allowPropertyEdits":true}));
        let open = client.open(&dir.0);
        for (id, target, raw) in [
            (ATTR, TARGET, RAW),
            (
                DOC_ATTR,
                "document:Target/form:Choice",
                "Document.Target.Form.Choice",
            ),
        ] {
            let c = inspect(&dir, id, lang, false);
            assert_eq!(inspect(&dir, id, lang, true), c);
            let request = || context(&open, json!({"objectId":id}));
            let r = client.ok("metadata/properties", request());
            let f = property(&r, "ChoiceForm");
            assert_eq!(f, property(&c, "ChoiceForm"));
            assert_eq!(f["value"]["text"], raw);
            assert_eq!(f["presentation"]["target"], target);
            assert_eq!(
                f["presentation"]["caption"],
                json!({"ru-RU":"Форма выбора","en-US":"Choice form"})
            );
            let reveal = client.ok(
                "metadata/reveal",
                context(&open, json!({"objectId":target})),
            );
            assert_eq!(
                reveal["ancestry"].as_array().unwrap().last().unwrap()["objectId"],
                target
            );
            let edit = client.ok("metadata/propertyEditing", request());
            let mut expected = context(&open, c["editing"].clone());
            expected["eventSequence"] = json!("0");
            assert_eq!(edit, expected);
        }
        client.finish();
        assert_eq!(super::super::bytes(&dir.0), before);
    }
}
#[test]
fn mismatched_type_composite_duplicates_and_foreign_qualifiers_are_raw() {
    let valid = ty("CatalogRef.Other");
    let cf = choice(RAW);
    for props in [
        format!("{}{}", ty("CatalogRef.Companies"), cf),
        format!("{}{}", ty("DocumentRef.Target"), cf),
        format!("<Type><v:Type>c:CatalogRef.Other</v:Type><v:Type>s:string</v:Type></Type>{cf}"),
        format!(
            "<Type><v:TypeSet>c:DefinedType.X</v:TypeSet><v:Type>c:CatalogRef.Other</v:Type></Type>{cf}"
        ),
        format!("<Type><v:Type xmlns:c='urn:wrong'>c:CatalogRef.Other</v:Type></Type>{cf}"),
        format!("{valid}{valid}{cf}"),
        format!("{valid}{cf}{cf}"),
        format!(
            "{valid}{}",
            cf.replace("<ChoiceForm>", "<ChoiceForm extra='1'>")
        ),
        format!("{valid}{}", choice("Catalog.Other.Form.Choice ")),
    ] {
        let dir = sample(&props);
        let r = read_sheet(&dir, ATTR);
        for f in r["properties"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|f| f["key"]["name"] == "ChoiceForm")
        {
            assert_raw(f);
        }
        let c = inspect(&dir, ATTR, "en-US", false);
        let cr: Vec<_> = c["properties"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|f| f["key"]["name"] == "ChoiceForm")
            .collect();
        let rr: Vec<_> = r["properties"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|f| f["key"]["name"] == "ChoiceForm")
            .collect();
        assert_eq!(cr, rr);
    }
}
#[test]
fn absent_duplicate_or_changed_target_does_not_navigate() {
    let props = format!("{}{}", ty("CatalogRef.Other"), choice(RAW));
    let dir = sample(&props);
    write(
        &dir,
        "src/Catalogs/Other.xml",
        "Catalog",
        "Other",
        "",
        "<Form>Alternative</Form>",
    );
    let r = read_sheet(&dir, ATTR);
    assert_eq!(
        property(&r, "ChoiceForm")["presentation"]["status"],
        "missing"
    );
    assert!(
        property(&r, "ChoiceForm")["presentation"]
            .get("target")
            .is_none()
    );
    let dir = sample(&props);
    write(
        &dir,
        "src/Catalogs/Other.xml",
        "Catalog",
        "Other",
        "",
        "<Form>Choice</Form><Form>choice</Form>",
    );
    let r = read_sheet(&dir, ATTR);
    assert!(
        property(&r, "ChoiceForm")["presentation"]
            .get("target")
            .is_none()
    );
    let dir = sample(&props);
    let mut client = Client::new("en-US");
    client.initialize("en-US");
    let open = client.open(&dir.0);
    let request = || context(&open, json!({"objectId":ATTR}));
    let r = client.ok("metadata/properties", request());
    assert_eq!(property(&r, "ChoiceForm")["presentation"]["target"], TARGET);
    write(
        &dir,
        "src/Catalogs/Other/Forms/Choice.xml",
        "Form",
        "Changed",
        "",
        "",
    );
    let r = client.ok("metadata/properties", request());
    assert!(
        property(&r, "ChoiceForm")["presentation"]
            .get("target")
            .is_none()
    );
    client.finish();
}
