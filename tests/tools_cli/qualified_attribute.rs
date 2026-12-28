//! Qualified primitive attributes use the same reviewed plan through Tools and direct CLI.

use super::{Value, call, invoke, json, property_sample, support};
use eska_project_core::project::metadata_edit::snapshot_bytes;
use std::{collections::BTreeSet, fs, path::Path, process::Command};

const OWNERS: [&str; 4] = [
    "catalog:Goods",
    "document:Sale",
    "catalog:Goods/tabular-section:Lines",
    "document:Sale/tabular-section:Lines",
];

fn descriptor(kind: &str, name: &str, id: u8, properties: &str, children: &str) -> String {
    format!(
        "\u{feff}<?xml version=\"1.0\" encoding=\"UTF-8\"?>\r\n<MetaDataObject xmlns=\"http://v8.1c.ru/8.3/MDClasses\" xmlns:v8=\"http://v8.1c.ru/8.1/data/core\" xmlns:xs=\"http://www.w3.org/2001/XMLSchema\" version=\"2.20\">\r\n  <{kind} uuid=\"11111111-1111-4111-8111-{id:012}\"><Properties><Name>{name}</Name>{properties}</Properties><ChildObjects>{children}</ChildObjects></{kind}>\r\n</MetaDataObject>\r\n"
    )
}

fn fixture() -> support::TestDir {
    let stand = support::TestDir::new();
    fs::write(
        stand.0.join("eska.toml"),
        "[project]\ntype='configuration'\n",
    )
    .unwrap();
    let table = |id| {
        format!(
            "<TabularSection uuid=\"11111111-1111-4111-8111-{id:012}\"><Properties><Name>Lines</Name></Properties><ChildObjects/></TabularSection>"
        )
    };
    for (path, content) in [
        (
            "src/Ext/ParentConfigurations.bin",
            "{6,0,0,0,0,0}".to_owned(),
        ),
        (
            "src/Configuration.xml",
            descriptor(
                "Configuration",
                "Demo",
                1,
                "<DefaultLanguage>Language.Russian</DefaultLanguage>",
                "<Catalog>Goods</Catalog><Document>Sale</Document><Language>Russian</Language><Language>English</Language>",
            ),
        ),
        (
            "src/Catalogs/Goods.xml",
            descriptor("Catalog", "Goods", 2, "", &table(6)),
        ),
        (
            "src/Documents/Sale.xml",
            descriptor(
                "Document",
                "Sale",
                3,
                "<Comment>keep &amp; preserve</Comment>",
                &table(7),
            ),
        ),
        (
            "src/Languages/Russian.xml",
            descriptor(
                "Language",
                "Russian",
                4,
                "<LanguageCode>ru</LanguageCode>",
                "",
            ),
        ),
        (
            "src/Languages/English.xml",
            descriptor(
                "Language",
                "English",
                5,
                "<LanguageCode>en</LanguageCode>",
                "",
            ),
        ),
        // The write guard may create its service lock even when it rejects a plan.
        (".eska/metadata/write.lock", String::new()),
    ] {
        let target = stand.0.join(path);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(target, content).unwrap();
    }
    stand
}

fn source(owner: &str) -> &'static str {
    if owner.starts_with("catalog:") {
        "src/Catalogs/Goods.xml"
    } else {
        "src/Documents/Sale.xml"
    }
}

fn discovery(root: &Path, owner: &str) -> Value {
    let read = |lang| {
        call(
            root,
            &["call", "metadata.create_schema", "--lang", lang],
            Some(&json!({"owner":owner,"kind":"attribute"})),
            true,
        )
    };
    let schema = read("ru");
    assert_eq!(schema, read("en"));
    schema
}

fn request(root: &Path, owner: &str, name: &str, types: &Value) -> Value {
    let schema = discovery(root, owner);
    let add = &schema["result"]["requestSchemas"]["add"];
    assert_eq!(add["properties"]["schemaVersion"]["const"], 1);
    let fields = &add["properties"]["request"]["properties"];
    assert_eq!(fields["owner"]["const"], owner);
    assert_eq!(fields["kind"]["const"], "attribute");
    assert_eq!(fields["snapshot"]["const"], schema["result"]["snapshot"]);
    json!({"request":{"schemaVersion":1,"request":{
        "owner":owner,"snapshot":fields["snapshot"]["const"],"kind":"attribute",
        "name":name,"types":types
    }}})
}

#[test]
fn qualified_discovery_requires_an_explicit_writable_attribute_and_uses_live_limits() {
    let stand = fixture();
    let root = &stand.0;
    let owner = "document:Sale/tabular-section:Lines";
    let implicit = call(
        root,
        &["call", "metadata.create_schema"],
        Some(&json!({"owner":owner})),
        true,
    );
    assert!(implicit["result"]["requestSchemas"].get("add").is_none());
    let schema = discovery(root, owner);
    let result = &schema["result"];
    let caps = &result["capabilities"];
    let limits = &caps["limits"];
    let types = &result["requestSchemas"]["add"]["properties"]["request"]["properties"]["types"];
    assert_eq!(
        (types["minItems"].as_u64(), types["maxItems"].as_u64()),
        (Some(1), Some(1))
    );
    let items = types["items"]["oneOf"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    let string = &items[0];
    assert_eq!(string["properties"]["kind"]["const"], "string");
    assert_eq!(string["required"], json!(["kind", "length", "fixed"]));
    assert_eq!(
        string["properties"]["length"]["minimum"],
        limits["stringLengthMin"]
    );
    assert_eq!(
        string["properties"]["length"]["maximum"],
        limits["stringLengthMax"]
    );
    assert_eq!(caps["stringFixedSupported"], true);
    assert_eq!(string["if"]["properties"]["fixed"]["const"], true);
    let fixed = &string["then"]["properties"]["length"];
    assert_eq!(fixed["minimum"], limits["stringFixedLengthMin"]);
    assert_eq!(fixed["maximum"], limits["stringFixedLengthMax"]);
    let number = &items[1];
    assert_eq!(number["properties"]["kind"]["const"], "number");
    assert_eq!(
        number["required"],
        json!(["kind", "digits", "fractionDigits", "nonNegative"])
    );
    let min = limits["numberDigitsMin"].as_u64().unwrap();
    let max = limits["numberDigitsMax"].as_u64().unwrap();
    let ranges: Vec<_> = (min..=max)
        .map(|digits| {
            json!({"properties":{
                "digits":{"const":digits},"fractionDigits":{"maximum":digits}
            }})
        })
        .collect();
    assert_eq!(number["oneOf"], Value::Array(ranges));
    for item in items {
        assert_eq!(item["additionalProperties"], false);
    }
    let path = root.join(source(owner));
    let xml = fs::read_to_string(&path).unwrap();
    for name in ["Sale", "Lines"] {
        let borrowed = xml.replace(
            &format!("<Name>{name}</Name>"),
            &format!("<Name>{name}</Name><ObjectBelonging>Adopted</ObjectBelonging>"),
        );
        fs::write(&path, borrowed).unwrap();
        let unavailable = discovery(root, owner);
        assert!(unavailable["result"]["requestSchemas"].get("add").is_none());
    }
}

fn preview(root: &Path, input: &Value, lang: &str, success: bool) -> Value {
    call(
        root,
        &["call", "metadata.add_preview", "--lang", lang],
        Some(input),
        success,
    )
}

fn apply(root: &Path, plan: &Value, lang: &str, success: bool) -> Value {
    call(
        root,
        &[
            "call",
            "metadata.add_apply",
            "--allow-write",
            "--lang",
            lang,
        ],
        Some(&json!({"plan":plan})),
        success,
    )
}

fn direct(root: &Path, lang: &str, args: &[&str], input: Option<&Value>) -> Value {
    let mut command = Command::new(env!("CARGO_BIN_EXE_eska"));
    command
        .current_dir(root)
        .args([
            "--lang",
            lang,
            "metadata",
            "add",
            "--no-input",
            "--format=json",
        ])
        .args(args);
    invoke(&mut command, input, true)
}

fn expected_output(original: &str, plan: &Value) -> String {
    let mut expected = original.to_owned();
    let changes = plan["result"]["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 1);
    for change in changes.iter().rev() {
        let start = usize::try_from(change["range"]["start"].as_u64().unwrap()).unwrap();
        let end = usize::try_from(change["range"]["end"].as_u64().unwrap()).unwrap();
        expected.replace_range(start..end, change["replacement"].as_str().unwrap());
    }
    expected
}

fn uuids(xml: &str) -> BTreeSet<String> {
    roxmltree::Document::parse(xml)
        .unwrap()
        .descendants()
        .filter_map(|node| node.attribute("uuid").map(str::to_owned))
        .collect()
}

fn assert_xml(original: &str, expected: &str, uuid: &str, owner: &str, name: &str, member: &Value) {
    let old_ids = uuids(original);
    let new_ids = uuids(expected);
    assert!(old_ids.is_subset(&new_ids));
    assert_eq!(new_ids.len(), old_ids.len() + 1);
    assert!(new_ids.contains(uuid));
    let xml = roxmltree::Document::parse(expected).unwrap();
    assert_eq!(
        xml.descendants()
            .filter(|node| node.attribute("uuid").is_some())
            .count(),
        new_ids.len()
    );
    let attribute = xml
        .descendants()
        .find(|node| node.attribute("uuid") == Some(uuid))
        .unwrap();
    assert_eq!(attribute.tag_name().name(), "Attribute");
    assert_eq!(
        attribute
            .ancestors()
            .any(|node| node.has_tag_name("TabularSection")),
        owner.contains('/')
    );
    let text = |tag| {
        attribute
            .descendants()
            .find(|node| {
                node.tag_name().name() == tag
                    && (tag != "Type"
                        || node.tag_name().namespace() == Some("http://v8.1c.ru/8.1/data/core"))
            })
            .unwrap()
            .text()
            .unwrap()
    };
    assert_eq!(text("Name"), name);
    if member["kind"] == "string" {
        assert_eq!(text("Type"), "xs:string");
        assert_eq!(text("Length"), member["length"].to_string());
        assert_eq!(
            text("AllowedLength"),
            if member["fixed"] == true {
                "Fixed"
            } else {
                "Variable"
            }
        );
    } else {
        assert_eq!(text("Type"), "xs:decimal");
        assert_eq!(text("Digits"), member["digits"].to_string());
        assert_eq!(text("FractionDigits"), member["fractionDigits"].to_string());
        assert_eq!(
            text("AllowedSign"),
            if member["nonNegative"] == true {
                "Nonnegative"
            } else {
                "Any"
            }
        );
    }
}

#[test]
fn qualified_boundary_values_reach_the_exact_xml() {
    let owner = "catalog:Goods";
    for member in [
        json!({"kind":"string","length":0,"fixed":false}),
        json!({"kind":"string","length":1024,"fixed":false}),
        json!({"kind":"string","length":100,"fixed":true}),
        json!({"kind":"number","digits":0,"fractionDigits":0,"nonNegative":false}),
        json!({"kind":"number","digits":38,"fractionDigits":38,"nonNegative":true}),
    ] {
        let stand = fixture();
        let root = &stand.0;
        let original = fs::read_to_string(root.join(source(owner))).unwrap();
        let input = request(root, owner, "Value", &json!([member]));
        let plan = preview(root, &input, "ru", true);
        let expected = expected_output(&original, &plan);
        let result = apply(root, &plan, "en", true);
        let uuid = result["result"]["uuid"].as_str().unwrap();
        assert_eq!(
            fs::read_to_string(root.join(source(owner))).unwrap(),
            expected
        );
        assert_xml(&original, &expected, uuid, owner, "Value", &member);
    }
}

#[test]
fn defined_string_remains_a_single_named_choice_outside_qualified_tools() {
    let stand = fixture();
    let root = &stand.0;
    let config = root.join("src/Configuration.xml");
    let xml = fs::read_to_string(&config).unwrap().replace(
        "<Document>Sale</Document>",
        "<DefinedType>SharedPrimitive</DefinedType><Document>Sale</Document>",
    );
    fs::write(config, xml).unwrap();
    let definition = descriptor(
        "DefinedType",
        "SharedPrimitive",
        8,
        "<Type><v8:Type>xs:string</v8:Type><v8:StringQualifiers><v8:Length>19</v8:Length><v8:AllowedLength>Variable</v8:AllowedLength></v8:StringQualifiers></Type>",
        "",
    );
    fs::create_dir(root.join("src/DefinedTypes")).unwrap();
    fs::write(
        root.join("src/DefinedTypes/SharedPrimitive.xml"),
        &definition,
    )
    .unwrap();
    let before = property_sample::files(root);
    let owner = "document:Sale/tabular-section:Lines";
    let original = fs::read_to_string(root.join(source(owner))).unwrap();
    let schema = discovery(root, owner);
    let result = &schema["result"];
    assert!(result["requestSchemas"]["add"].is_object());
    let id = "defined-type:SharedPrimitive";
    let choices = result["references"].as_array().unwrap();
    let choice = choices
        .iter()
        .find(|choice| choice["object"] == id)
        .unwrap();
    assert_eq!(choice["singleOnly"], true);
    let body = json!({"schemaVersion":1,"request":{
        "owner":owner,"kind":"attribute","name":"NamedValue","snapshot":result["snapshot"],
        "types":[{"kind":"reference","object":id}]
    }});
    let plan = direct(root, "en", &["--input=-", "--dry-run"], Some(&body));
    assert_eq!(
        plan["result"]["prepared"]["definedTypeSnapshot"],
        snapshot_bytes(definition.as_bytes())
    );
    assert!(
        plan["result"]["changes"][0]["replacement"]
            .as_str()
            .unwrap()
            .contains("<v8:TypeSet>cfg:DefinedType.SharedPrimitive</v8:TypeSet>")
    );
    for lang in ["ru", "en"] {
        let error = preview(root, &json!({"request":body}), lang, false);
        assert_eq!(error["error"]["kind"], "creation_input_invalid");
        assert_eq!(
            apply(root, &plan, lang, false)["error"]["kind"],
            "creation_input_invalid"
        );
    }
    assert_eq!(property_sample::files(root), before);
    direct(root, "ru", &["--plan=-"], Some(&plan));
    assert_eq!(
        fs::read_to_string(root.join(source(owner))).unwrap(),
        expected_output(&original, &plan)
    );
}

#[test]
fn qualified_primitives_preserve_the_reviewed_identity_and_exact_xml_in_both_locales() {
    for owner in OWNERS {
        for (name, member) in [
            (
                "Comment200",
                json!({"kind":"string","length":200,"fixed":false}),
            ),
            (
                "Amount",
                json!({"kind":"number","digits":15,"fractionDigits":2,"nonNegative":false}),
            ),
            // Route coverage only: 10,3 is not an additional native platform acceptance claim.
            (
                "Количество",
                json!({"kind":"number","digits":10,"fractionDigits":3,"nonNegative":false}),
            ),
        ] {
            if name == "Количество" && owner != "document:Sale/tabular-section:Lines" {
                continue;
            }
            for lang in ["ru", "en"] {
                let stand = fixture();
                let root = &stand.0;
                let before = property_sample::files(root);
                let original = fs::read_to_string(root.join(source(owner))).unwrap();
                let input = request(root, owner, name, &json!([member]));
                let plan = preview(root, &input, lang, true);
                let prepared = &plan["result"]["prepared"];
                assert!(prepared.get("referenceSnapshots").is_none());
                assert!(prepared.get("projectSnapshot").is_none());
                assert_eq!(
                    prepared["request"]["types"],
                    input["request"]["request"]["types"]
                );
                assert_eq!(
                    plan["result"]["objectId"],
                    format!("{owner}/attribute:{name}")
                );
                let expected = expected_output(&original, &plan);
                assert_eq!(
                    prepared["expectedOutputSnapshot"],
                    snapshot_bytes(expected.as_bytes())
                );
                for locale in ["ru", "en"] {
                    assert_eq!(
                        direct(root, locale, &["--plan=-", "--dry-run"], Some(&plan)),
                        plan
                    );
                }
                assert_eq!(property_sample::files(root), before);
                let result = apply(root, &plan, lang, true);
                let uuid = prepared["identity"]["uuid"].as_str().unwrap();
                assert_eq!(result["result"]["uuid"], uuid);
                assert_eq!(
                    fs::read(root.join(source(owner))).unwrap(),
                    expected.as_bytes()
                );
                assert_xml(&original, &expected, uuid, owner, name, &member);
                let mut expected_files = before;
                expected_files
                    .iter_mut()
                    .find(|(path, _)| path == Path::new(source(owner)))
                    .unwrap()
                    .1 = expected.into_bytes();
                // The checked root and owner share the batch gate.
                expected_files.push((".eska/source-locks/batch.lock".into(), Vec::new()));
                expected_files.sort();
                assert_eq!(property_sample::files(root), expected_files);
            }
        }
    }
}

fn reject_both_stages(root: &Path, input: &Value, plan: &Value, pointer: &str, value: Value) {
    let before = property_sample::files(root);
    let mut bad_input = input.clone();
    *bad_input["request"]["request"]
        .pointer_mut(pointer)
        .unwrap() = value.clone();
    let mut bad_plan = plan.clone();
    *bad_plan["result"]["prepared"]["request"]
        .pointer_mut(pointer)
        .unwrap() = value;
    let error = preview(root, &bad_input, "ru", false);
    assert_eq!(error, preview(root, &bad_input, "en", false));
    let error = apply(root, &bad_plan, "ru", false);
    assert_eq!(error, apply(root, &bad_plan, "en", false));
    assert_eq!(property_sample::files(root), before);
}

#[test]
fn qualified_primitive_tools_reject_invalid_requests_and_unreviewed_plans_without_writing() {
    let stand = fixture();
    let root = &stand.0;
    let input = request(
        root,
        "document:Sale",
        "Value",
        &json!([{"kind":"string","length":200,"fixed":false}]),
    );
    let plan = preview(root, &input, "ru", true);
    let before = property_sample::files(root);
    let mut positional = input.clone();
    positional["request"]["request"]["synonyms"] = json!([["ru", "Значение"]]);
    assert_eq!(
        preview(root, &positional, "ru", false)["error"]["kind"],
        "creation_input_invalid"
    );
    for member in [
        json!({"kind":"string","length":1025,"fixed":false}),
        json!({"kind":"string","length":101,"fixed":true}),
        json!({"kind":"string","length":0,"fixed":true}),
        json!({"kind":"string","length":200,"fixed":false,"digits":10}),
        json!({"kind":"string","length":200}),
        json!({"kind":"string","fixed":false}),
        json!({"kind":"number","digits":15,"fractionDigits":16,"nonNegative":false}),
        json!({"kind":"number","digits":39,"fractionDigits":0,"nonNegative":true}),
        json!({"kind":"number","digits":15,"fractionDigits":2}),
        json!({"kind":"number","digits":15,"nonNegative":false}),
        json!({"kind":"number","fractionDigits":2,"nonNegative":false}),
        json!({"kind":"boolean"}),
        json!({"kind":"date","fractions":"date"}),
        json!({"kind":"reference","object":"catalog:Goods"}),
    ] {
        reject_both_stages(root, &input, &plan, "/types", json!([member]));
    }
    reject_both_stages(
        root,
        &input,
        &plan,
        "/types",
        json!([
            {"kind":"string","length":200,"fixed":false},
            {"kind":"number","digits":15,"fractionDigits":2,"nonNegative":false}
        ]),
    );
    for owner in [
        "configuration:Demo",
        "report:Report",
        "data-processor:Processor",
        "document:Sale/tabular-section:Lines/tabular-section:Other",
        "document:Missing",
        "document:Sale/tabular-section:Missing",
    ] {
        reject_both_stages(root, &input, &plan, "/owner", json!(owner));
    }
    reject_both_stages(root, &input, &plan, "/kind", json!("table-part"));
    let mut altered = plan.clone();
    let insertion = altered["result"]["changes"][0]["replacement"]
        .as_str()
        .unwrap();
    altered["result"]["changes"][0]["replacement"] =
        json!(insertion.replace("<v8:Length>200</v8:Length>", "<v8:Length>201</v8:Length>"));
    assert_ne!(altered, plan);
    for lang in ["ru", "en"] {
        assert_eq!(
            apply(root, &altered, lang, false)["error"]["kind"],
            "creation_input_invalid"
        );
        let blocked = call(
            root,
            &["call", "metadata.add_apply", "--lang", lang],
            Some(&json!({"plan":plan})),
            false,
        );
        assert_eq!(blocked["error"]["kind"], "write_flag_required");
    }
    assert_eq!(property_sample::files(root), before);
}

#[test]
fn reviewed_primitive_rejects_display_edits_artificial_dependencies_and_stale_sources() {
    let stand = fixture();
    let root = &stand.0;
    let before = property_sample::files(root);
    let input = request(
        root,
        "document:Sale",
        "Value",
        &json!([{"kind":"string","length":200,"fixed":false}]),
    );
    let plan = preview(root, &input, "ru", true);
    let mut marked = input.clone();
    marked["request"]["qualifiedAttributeVersion"] = json!(1);
    assert_eq!(
        preview(root, &marked, "ru", false)["error"]["kind"],
        "creation_input_invalid"
    );
    let mut marked_plan = plan.clone();
    marked_plan["qualifiedAttributeVersion"] = json!(1);
    assert_eq!(
        apply(root, &marked_plan, "en", false)["error"]["kind"],
        "creation_input_invalid"
    );
    for (pointer, edit) in [
        ("/objectId", json!("catalog:Goods/attribute:Value")),
        ("/source/value", json!("Catalogs/Goods.xml")),
        ("/snapshot", json!("stale")),
        ("/changed", json!(false)),
        ("/changes/0/range/start", json!(0)),
    ] {
        let mut edited = plan.clone();
        *edited["result"].pointer_mut(pointer).unwrap() = edit;
        let error = apply(root, &edited, "ru", false);
        assert_eq!(error["error"]["kind"], "creation_input_invalid");
        assert_eq!(error["error"]["details"]["reason"], "invalid_result");
        assert_eq!(property_sample::files(root), before);
    }
    for (key, value) in [
        ("projectSnapshot", Value::Null),
        ("referenceSnapshots", json!({})),
    ] {
        let mut edited = plan.clone();
        edited["result"]["prepared"][key] = value;
        apply(root, &edited, "en", false);
        assert_eq!(property_sample::files(root), before);
    }
    // A valid CLI Boolean plan falls outside the Tools primitive contract.
    let foreign = direct(
        root,
        "en",
        &[
            "attribute",
            "--owner=document:Sale",
            "--name=Flag",
            "--type=boolean",
            "--dry-run",
        ],
        None,
    );
    assert_eq!(
        direct(root, "ru", &["--plan=-", "--dry-run"], Some(&foreign)),
        foreign
    );
    let error = apply(root, &foreign, "ru", false);
    assert_eq!(error, apply(root, &foreign, "en", false));
    assert_eq!(property_sample::files(root), before);
    let path = root.join(source("document:Sale"));
    let original = fs::read_to_string(&path).unwrap();
    fs::write(&path, format!("{original}<!-- external change -->")).unwrap();
    let changed = property_sample::files(root);
    for lang in ["ru", "en"] {
        assert_eq!(
            preview(root, &input, lang, false)["error"]["kind"],
            "property_conflict"
        );
        assert_eq!(
            apply(root, &plan, lang, false)["error"]["kind"],
            "property_conflict"
        );
        assert_eq!(property_sample::files(root), changed);
    }
}

#[test]
fn duplicate_qualifiers_and_a_borrowed_root_cannot_reuse_an_unchanged_owner() {
    let stand = fixture();
    let root = &stand.0;
    let owner = "catalog:Goods/tabular-section:Lines";
    let input = request(
        root,
        owner,
        "Text",
        &json!([{"kind":"string","length":200,"fixed":false}]),
    );
    let plan = preview(root, &input, "en", true);
    let before = property_sample::files(root);
    for (tool, payload) in [
        ("metadata.add_preview", input.clone()),
        ("metadata.add_apply", json!({"plan":plan})),
    ] {
        let duplicate =
            payload
                .to_string()
                .replacen(r#""length":200"#, r#""length":201,"length":200"#, 1);
        assert_ne!(duplicate, payload.to_string());
        let mut command = Command::new(env!("CARGO_BIN_EXE_eska"));
        command.current_dir(root).args(["tools", "call", tool]);
        if tool == "metadata.add_apply" {
            command.arg("--allow-write");
        }
        let reply = super::invoke_bytes(&mut command, Some(duplicate.as_bytes()), false);
        assert_eq!(reply["error"]["kind"], "invalid_json");
        assert_eq!(property_sample::files(root), before);
    }
    let path = root.join("src/Configuration.xml");
    let original = fs::read_to_string(&path).unwrap();
    // Adopted identifies an extension at workspace open, before creation discovery.
    let extension = original.replace(
        "<Name>Demo</Name>",
        "<Name>Demo</Name><ObjectBelonging>Adopted</ObjectBelonging>",
    );
    fs::write(&path, extension).unwrap();
    let changed = property_sample::files(root);
    for lang in ["ru", "en"] {
        let error = call(
            root,
            &["call", "metadata.create_schema", "--lang", lang],
            Some(&json!({"owner":owner,"kind":"attribute"})),
            false,
        );
        assert_eq!(error["error"]["kind"], "source_invalid");
        assert_eq!(error["error"]["details"]["reason"], "invalid_identity");
        assert_eq!(preview(root, &input, lang, false), error);
        assert_eq!(apply(root, &plan, lang, false), error);
        assert_eq!(property_sample::files(root), changed);
    }
    // This marker keeps the configuration readable but excludes the qualified route.
    let borrowed = original.replace(
        "<Name>Demo</Name>",
        "<Name>Demo</Name><ExtendedConfigurationObject/>",
    );
    fs::write(path, borrowed).unwrap();
    let changed = property_sample::files(root);
    let schema = discovery(root, owner);
    assert_eq!(schema["result"]["snapshot"], plan["result"]["snapshot"]);
    assert!(schema["result"]["requestSchemas"].get("add").is_none());
    for lang in ["ru", "en"] {
        preview(root, &input, lang, false);
        apply(root, &plan, lang, false);
        assert_eq!(property_sample::files(root), changed);
    }
}

#[test]
fn ownership_markers_on_the_object_itself_block_only_the_qualified_route() {
    let owner = "document:Sale/tabular-section:Lines";
    for (path, tag) in [
        ("src/Configuration.xml", "Configuration"),
        (source(owner), "Document"),
        (source(owner), "TabularSection"),
    ] {
        let stand = fixture();
        let root = &stand.0;
        let file = root.join(path);
        let original = fs::read_to_string(&file).unwrap();
        let close = format!("</{tag}>");
        fs::write(
            &file,
            original.replace(&close, &format!("<ExtendedConfigurationObject/>{close}")),
        )
        .unwrap();
        let before = property_sample::files(root);
        let schema = discovery(root, owner);
        let result = &schema["result"];
        assert!(result["requestSchemas"].get("add").is_none());
        let body = json!({"schemaVersion":1,"request":{
            "owner":owner,"snapshot":result["snapshot"],"name":"Value","kind":"attribute",
            "types":[{"kind":"string","length":19,"fixed":false}]
        }});
        let plan = direct(root, "en", &["--input=-", "--dry-run"], Some(&body));
        let refusal = preview(root, &json!({"request":body}), "ru", false);
        assert_eq!(refusal["error"]["kind"], "creation_input_invalid");
        assert_eq!(
            apply(root, &plan, "en", false)["error"]["details"]["reason"],
            "invalid_result"
        );
        assert_eq!(property_sample::files(root), before);
    }
}

#[test]
fn qualified_transport_never_turns_input_into_an_unreviewed_write() {
    let stand = fixture();
    let root = &stand.0;
    let input = request(
        root,
        "document:Sale",
        "Value",
        &json!([{"kind":"string","length":20,"fixed":false}]),
    );
    let plan = preview(root, &input, "en", true);
    let before = property_sample::files(root);
    for (args, mut body, version) in [
        (vec!["--input=-"], input["request"].clone(), 1),
        (vec!["--input=-", "--dry-run"], input["request"].clone(), 2),
        (vec!["--plan=-"], plan.clone(), 2),
        (vec!["--plan=-", "--dry-run"], plan, 1),
    ] {
        body["qualifiedAttributeVersion"] = json!(version);
        let mut command = Command::new(env!("CARGO_BIN_EXE_eska"));
        command
            .current_dir(root)
            .args(["metadata", "add", "--no-input", "--format=json"])
            .args(args);
        let refusal = invoke(&mut command, Some(&body), false);
        assert_eq!(refusal["error"]["kind"], "creation_input_invalid");
        assert_eq!(refusal["error"]["details"]["reason"], "invalid_request");
        assert_eq!(property_sample::files(root), before);
    }
}

#[test]
fn unsupported_root_or_owner_xml_versions_reject_even_a_previously_valid_plan() {
    for owner in OWNERS {
        for file in ["src/Configuration.xml", source(owner)] {
            let stand = fixture();
            let root = &stand.0;
            let input = request(
                root,
                owner,
                "Value",
                &json!([{"kind":"number","digits":15,"fractionDigits":2,"nonNegative":false}]),
            );
            let plan = preview(root, &input, "en", true);
            let path = root.join(file);
            let xml = fs::read_to_string(&path)
                .unwrap()
                .replace("version=\"2.20\"", "version=\"2.22\"");
            fs::write(path, xml).unwrap();
            let before = property_sample::files(root);
            let schema = discovery(root, owner);
            assert!(schema["result"]["requestSchemas"].get("add").is_none());
            let mut fresh_input = input;
            fresh_input["request"]["request"]["snapshot"] = schema["result"]["snapshot"].clone();
            let error = preview(root, &fresh_input, "ru", false);
            assert_eq!(error, preview(root, &fresh_input, "en", false));
            let error = apply(root, &plan, "ru", false);
            assert_eq!(error, apply(root, &plan, "en", false));
            let direct_plan = direct(
                root,
                "en",
                &["--input=-", "--dry-run"],
                Some(&fresh_input["request"]),
            );
            apply(root, &direct_plan, "en", false);
            assert_eq!(property_sample::files(root), before);
        }
    }
}
