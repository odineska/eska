//! Source `TypeSet` is not an arbitrary member of a generated family.
use super::{
    Client, TestDir, assert_raw, context, descriptor, inspect, json, property, read_sheet,
};
use std::fs;

const ID: &str = "event-subscription:OnWrite";
const OWNER: &str = "src/EventSubscriptions/OnWrite.xml";

fn fixture(source: &str, extra: &str) -> TestDir {
    let dir = TestDir::new();
    fs::write(
        dir.0.join("eska.toml"),
        "[project]\ntype='configuration'\n[build]\nplatform_version='8.3.27.2342'\n",
    )
    .unwrap();
    for (file, xml) in [
        (
            "src/Configuration.xml",
            descriptor(
                "Configuration",
                "Sample",
                "",
                &format!(
                    "<EventSubscription>OnWrite</EventSubscription><Catalog>Companies</Catalog><DefinedType>Party</DefinedType>{extra}"
                ),
            ),
        ),
        (
            OWNER,
            descriptor("EventSubscription", "OnWrite", source, ""),
        ),
        (
            "src/Catalogs/Companies.xml",
            descriptor(
                "Catalog",
                "Companies",
                "<Synonym><v:item><v:lang>ru</v:lang><v:content>Организации</v:content></v:item><v:item><v:lang>en</v:lang><v:content>Companies</v:content></v:item></Synonym>",
                "",
            ),
        ),
        (
            "src/DefinedTypes/Party.xml",
            descriptor("DefinedType", "Party", "", ""),
        ),
    ] {
        let p = dir.0.join(file);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(
            p,
            xml.replacen("<MetaDataObject ", "<MetaDataObject version='2.20' ", 1),
        )
        .unwrap();
    }
    dir
}
fn row(tag: &str, value: &str) -> String {
    format!("<v:{tag}>c:{value}</v:{tag}>")
}
fn source(rows: &str) -> String {
    format!("<Source>{rows}</Source>")
}

#[test]
fn explicit_types_and_families_match_and_keep_roles() {
    let list = source(
        &[
            row("Type", "CatalogObject.Companies"),
            row("Type", "CatalogManager.Companies"),
            row("TypeSet", "InformationRegisterRecordSet"),
            row("TypeSet", "DefinedType.Party"),
            row("TypeSet", "RecalculationRecordSet"),
            row("Type", "DocumentManager"),
            row("Type", "CatalogObject.Absent"),
        ]
        .concat(),
    );
    let dir = fixture(&list, "");
    let before = super::super::bytes(&dir.0);
    for lang in ["ru-RU", "en-US"] {
        let result = inspect(&dir, ID, lang, false);
        assert_eq!(inspect(&dir, ID, lang, true), result);
        let mut client = Client::new(lang);
        client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"event-source","version":"1"},"locale":lang,"allowPropertyEdits":true}));
        let open = client.open(&dir.0);
        let request = || context(&open, json!({"objectId":ID}));
        let sheet = client.ok("metadata/properties", request());
        let value = property(&sheet, "Source");
        assert_eq!(value, property(&result, "Source"));
        let range: std::ops::Range<usize> = serde_json::from_value(value["range"].clone()).unwrap();
        assert_eq!(&fs::read_to_string(dir.0.join(OWNER)).unwrap()[range], list);
        assert_eq!(value["presentation"]["kind"], "types");
        let items = value["presentation"]["items"].as_array().unwrap();
        assert_eq!(items.len(), 7);
        assert_eq!(items[0]["target"], "catalog:Companies");
        assert_eq!(items[1]["target"], "catalog:Companies");
        assert_ne!(items[0]["category"], items[1]["category"]);
        assert_eq!(
            items[0]["caption"],
            json!({"ru-RU":"Организации","en-US":"Companies"})
        );
        assert_eq!(items[3]["target"], "defined-type:Party");
        assert_eq!(
            items[2]["caption"],
            json!({"ru-RU":"Любой регистр сведений","en-US":"Any information register"})
        );
        assert_eq!(
            items[4]["caption"],
            json!({"ru-RU":"Любой перерасчет","en-US":"Any recalculation"})
        );
        assert!(items[2].get("target").is_none() && items[4].get("target").is_none());
        assert_eq!(
            items[5]["caption"],
            json!({"ru-RU":"Любой документ","en-US":"Any document"})
        );
        assert!(items[5].get("target").is_none());
        assert_eq!(items[6]["status"], "missing");
        assert!(items[6].get("target").is_none());
        for target in ["catalog:Companies", "defined-type:Party"] {
            let reveal = client.ok(
                "metadata/reveal",
                context(&open, json!({"objectId":target})),
            );
            assert_eq!(
                reveal["ancestry"].as_array().unwrap().last().unwrap()["objectId"],
                target
            );
        }
        let editing = client.ok("metadata/propertyEditing", request());
        let mut expected = context(&open, result["editing"].clone());
        expected["eventSequence"] = json!("0");
        assert_eq!(editing, expected);
        client.finish();
        assert_eq!(super::super::bytes(&dir.0), before);
    }
}

#[test]
fn malformed_unknown_and_duplicate_sources_do_not_get_links() {
    let r = row("Type", "CatalogObject.Companies");
    for list in [
        source(&format!("{r}{r}")),
        source(&format!("{r}{}", row("Type", "CatalogObject.companies"))),
        source(&format!("{r}{}", row("Type", "CatalogRef.Companies"))),
        source(&format!("{r}{}", row("TypeSet", "CatalogObject.Companies"))),
        source(&format!("{r}{}", row("Type", "DefinedType.Party"))),
        source(&format!(
            "{r}{}",
            row("Type", "RecalculationRecordSet.Register.Item")
        )),
        source(&r.replace("c:CatalogObject.Companies", "x:CatalogObject.Companies")),
        format!("<Source custom='1'>{r}</Source>"),
        format!("<Source>{r}</Source><Source/>"),
        format!("<Wrapper><Source>{r}</Source></Wrapper>"),
        source(&format!("{r}{}", "<v:Type/>".repeat(1024))),
    ] {
        let dir = fixture(&list, "");
        for f in read_sheet(&dir, ID)["properties"].as_array().unwrap() {
            assert_raw(f);
        }
    }
}

#[test]
fn named_source_requires_registered_canonical_descriptor() {
    let list = source(&row("Type", "CatalogObject.Companies"));
    let dir = fixture(&list, "<Catalog>companies</Catalog>");
    let sheet = read_sheet(&dir, ID);
    let item = &property(&sheet, "Source")["presentation"]["items"][0];
    assert_ne!(item["status"], "resolved");
    assert!(item.get("target").is_none());
    let dir = fixture(&list, "");
    fs::remove_file(dir.0.join("src/Catalogs/Companies.xml")).unwrap();
    let sheet = read_sheet(&dir, ID);
    let item = &property(&sheet, "Source")["presentation"]["items"][0];
    assert_eq!(item["status"], "missing");
    assert!(item.get("target").is_none());
}
