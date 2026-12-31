//! A stored enum value is an explicit navigation target, not a type or write decision.
use super::input_by_string::{fixture, write};
use super::{Client, TestDir, assert_raw, context, inspect, json, property, read_sheet};
use std::fs;

const CURRENT: &str = "document:Order/attribute:State";
const TARGET: &str = "enum:Status/enum-value:Active";
const RAW: &str = "Enum.Status.EnumValue.Active";
const ENUM_FILE: &str = "src/Enums/Status.xml";
const FILL: &str = "<FillValue t:type='r:DesignTimeRef'>Enum.Status.EnumValue.Active</FillValue>";
const LINKS: &str = "<LinkByType><r:DataPath>Document.Order.Attribute.Source</r:DataPath><r:LinkItem>1</r:LinkItem></LinkByType><ChoiceParameterLinks><r:Link><r:Name>Отбор.Поле</r:Name><r:DataPath t:type='s:string'>Document.Order.Attribute.Source</r:DataPath><r:ValueChange>Clear</r:ValueChange></r:Link></ChoiceParameterLinks>";
const ENUM_TYPE: &str = "<Type><v:Type>c:EnumRef.Status</v:Type></Type>";
const ACTIVE: &str = "<EnumValue uuid='bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb'><Properties><Name>Active</Name><Synonym><v:item><v:lang>ru</v:lang><v:content>Активен</v:content></v:item><v:item><v:lang>en</v:lang><v:content>Active status</v:content></v:item></Synonym></Properties></EnumValue>";

fn field(kind: &str, name: &str, props: &str, n: u64) -> String {
    format!(
        "<{kind} uuid='11111111-1111-4111-8111-{n:012x}'><Properties><Name>{name}</Name>{props}</Properties></{kind}>"
    )
}
fn sample(current: &str, extra_declarations: &str, values: &str) -> TestDir {
    let dir = fixture(
        "",
        "",
        &format!(
            "<Document>Order</Document><InformationRegister>Ledger</InformationRegister><Enum>Status</Enum>{extra_declarations}"
        ),
    );
    let nested = format!(
        "<TabularSection uuid='88888888-8888-4888-8888-888888888888'><Properties><Name>Items</Name></Properties><ChildObjects>{}</ChildObjects></TabularSection>",
        field("Attribute", "State", &format!("{ENUM_TYPE}{FILL}"), 4)
    );
    let children = format!(
        "{}{}{}{}",
        field("Attribute", "Source", "", 1),
        field("Attribute", "State", current, 2),
        field(
            "Attribute",
            "Stale",
            &format!("<Type><v:Type>c:CatalogRef.Other</v:Type></Type>{FILL}"),
            3
        ),
        nested
    );
    write(
        &dir,
        "src/Documents/Order.xml",
        "Document",
        "Order",
        "",
        &children,
    );
    let children = format!(
        "{}{}",
        field("Dimension", "Stage", &format!("{ENUM_TYPE}{FILL}"), 5),
        field("Resource", "State", &format!("{ENUM_TYPE}{FILL}"), 6)
    );
    write(
        &dir,
        "src/InformationRegisters/Ledger.xml",
        "InformationRegister",
        "Ledger",
        "",
        &children,
    );
    write(
        &dir,
        ENUM_FILE,
        "Enum",
        "Status",
        "<Synonym><v:item><v:lang>ru</v:lang><v:content>Состояние</v:content></v:item><v:item><v:lang>en</v:lang><v:content>Status</v:content></v:item></Synonym>",
        values,
    );
    dir
}

#[test]
fn stored_enum_values_and_existing_field_links_match_all_transports() {
    let dir = sample(&format!("{ENUM_TYPE}{FILL}{LINKS}"), "", ACTIVE);
    let before = super::super::bytes(&dir.0);
    for lang in ["ru-RU", "en-US"] {
        let mut client = Client::new(lang);
        client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"enum-fill","version":"1"},"locale":lang,"allowPropertyEdits":true}));
        let open = client.open(&dir.0);
        for id in [
            CURRENT,
            "document:Order/attribute:Stale",
            "document:Order/tabular-section:Items/attribute:State",
            "information-register:Ledger/dimension:Stage",
            "information-register:Ledger/resource:State",
        ] {
            let c = inspect(&dir, id, lang, false);
            assert_eq!(inspect(&dir, id, lang, true), c);
            let request = || context(&open, json!({"objectId":id}));
            let r = client.ok("metadata/properties", request());
            let f = property(&r, "FillValue");
            assert_eq!(f, property(&c, "FillValue"));
            assert_eq!(f["value"]["text"], RAW);
            assert_eq!(f["presentation"]["target"], TARGET);
            assert_eq!(
                f["presentation"]["caption"],
                json!({"ru-RU":"Активен","en-US":"Active status"})
            );
            assert_eq!(
                f["presentation"]["detail"],
                json!({"ru-RU":"Состояние","en-US":"Status"})
            );
            assert_eq!(f["presentation"]["status"], "resolved");
            if id == CURRENT {
                for name in ["LinkByType", "ChoiceParameterLinks"] {
                    assert_eq!(property(&r, name), property(&c, name));
                }
                let source = "document:Order/attribute:Source";
                assert_eq!(
                    property(&r, "LinkByType")["value"]["fields"][0]["presentation"]["target"],
                    source
                );
                assert_eq!(
                    property(&r, "ChoiceParameterLinks")["value"]["fields"][0]["value"]["fields"]
                        [1]["presentation"]["target"],
                    source
                );
            }
            let reveal = client.ok(
                "metadata/reveal",
                context(&open, json!({"objectId":TARGET})),
            );
            assert_eq!(
                reveal["ancestry"].as_array().unwrap().last().unwrap()["objectId"],
                TARGET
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
fn ambiguous_or_malformed_named_values_do_not_navigate() {
    for fill in [
        FILL.replace("Active", "Active.Child"),
        FILL.replace("Active", " Active"),
        FILL.replace("t:type=", "custom='1' t:type="),
        FILL.replace("<FillValue ", "<FillValue xmlns='urn:foreign' "),
        FILL.repeat(2),
    ] {
        let dir = sample(&fill, "", ACTIVE);
        let r = read_sheet(&dir, CURRENT);
        for p in r["properties"].as_array().unwrap() {
            assert_raw(p);
        }
        assert_eq!(
            inspect(&dir, CURRENT, "en-US", false)["properties"],
            r["properties"]
        );
    }
    let dir = sample(FILL, "<Enum>status</Enum>", ACTIVE);
    assert_eq!(
        property(&read_sheet(&dir, CURRENT), "FillValue")["presentation"]["status"],
        "unavailable"
    );
    let dir = sample(
        FILL,
        "",
        &format!(
            "{ACTIVE}{}",
            ACTIVE.replace("Active</Name>", "active</Name>").replace(
                "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb",
                "cccccccc-cccc-4ccc-8ccc-cccccccccccc"
            )
        ),
    );
    assert_eq!(
        property(&read_sheet(&dir, CURRENT), "FillValue")["presentation"]["status"],
        "unavailable"
    );
    let dir = sample(FILL, "", "");
    assert_eq!(
        property(&read_sheet(&dir, CURRENT), "FillValue")["presentation"]["status"],
        "missing"
    );
    let dir = sample(FILL, "", ACTIVE);
    fs::write(dir.0.join(ENUM_FILE), "<broken>").unwrap();
    assert_eq!(
        property(&read_sheet(&dir, CURRENT), "FillValue")["presentation"]["status"],
        "unavailable"
    );
}

#[test]
fn empty_and_extension_variants_are_not_named_links() {
    let dir = sample(
        "<FillValue t:type='r:DesignTimeRef'>Enum.Status.EmptyRef</FillValue>",
        "",
        ACTIVE,
    );
    let r = read_sheet(&dir, CURRENT);
    assert_eq!(property(&r, "FillValue")["presentation"]["kind"], "empty");
    assert_eq!(
        property(&inspect(&dir, CURRENT, "en-US", false), "FillValue"),
        property(&r, "FillValue")
    );
    let dir = sample(FILL, "", ACTIVE);
    super::make_extension(&dir);
    // Preserve previous generic IDE behavior outside the reviewed configuration profile.
    assert_raw(property(
        &inspect(&dir, CURRENT, "en-US", false),
        "FillValue",
    ));
}
