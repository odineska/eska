use std::fs;

use roxmltree::Document;
use serde_json::json;

use super::{Stand, strings};

const NS: &str = "http://v8.1c.ru/8.3/xcf/predef";

pub fn run() {
    let stand = Stand::prepare();
    fs::create_dir(&stand.source).unwrap();
    fs::write(
        stand.project.join("eska.toml"),
        "[project]\ntype = \"configuration\"\nsource = \"src\"\n",
    )
    .unwrap();
    stand.mutate(
        "configuration",
        &strings(&[
            "create",
            "--kind",
            "configuration",
            "--name",
            "NativePredefined",
        ]),
    );
    stand.mutate(
        "catalog",
        &strings(&[
            "create",
            "--kind",
            "catalog",
            "--name",
            "Fixtures",
            "--set",
            "Hierarchical=true",
        ]),
    );
    let created = stand.mutate(
        "group",
        &strings(&[
            "create",
            "--kind",
            "predefined-item",
            "--parent",
            "catalog:Fixtures",
            "--name",
            "Main",
            "--set",
            "IsFolder=true",
            "--set",
            "Description=Основная группа",
        ]),
    );
    let group = created["result"]["objectId"].as_str().unwrap();
    let created = stand.mutate(
        "item",
        &strings(&[
            "create",
            "--kind",
            "predefined-item",
            "--parent",
            group,
            "--name",
            "Sample",
            "--set",
            "Code=42",
            "--set",
            "Description=До правки",
        ]),
    );
    let id = created["result"]["objectId"].as_str().unwrap();
    stand.property(
        id,
        "Description",
        &json!({"kind":"text","value":"После правки"}),
    );

    let canonical = stand.roundtrip("predefined", true);
    let bytes = fs::read_to_string(canonical.join("Catalogs/Fixtures/Ext/Predefined.xml")).unwrap();
    let xml = Document::parse(&bytes).unwrap();
    let item_for = |name| {
        xml.descendants()
            .find(|node| {
                node.has_tag_name((NS, "Item"))
                    && node
                        .children()
                        .any(|field| field.has_tag_name((NS, "Name")) && field.text() == Some(name))
            })
            .unwrap()
    };
    let group = item_for("Main");
    let item = item_for("Sample");
    assert_eq!(
        item.parent_element().and_then(|node| node.parent_element()),
        Some(group)
    );
    assert_eq!(
        item.attribute("id"),
        created["result"]["prepared"]["identities"]["object"].as_str()
    );
    assert!(item.children().any(
        |field| field.has_tag_name((NS, "Description")) && field.text() == Some("После правки")
    ));
    assert!(
        item.children()
            .any(|field| field.has_tag_name((NS, "Code")) && field.text() == Some("42"))
    );
}
