use super::*;
use crate::project::metadata_model::{MetadataValue, ValueIssue};

/// Wrap fragments in the same namespace envelope as Designer descriptors.
fn descriptor(body: &str) -> String {
    format!(
        "\u{feff}<m:MetaDataObject xmlns:m=\"{MD_NAMESPACE}\" xmlns:v=\"http://v8.1c.ru/8.1/data/core\" version=\"2.20\">\r\n{body}\r\n</m:MetaDataObject>"
    )
}

/// Emit an inline test object with valid required properties.
fn object(tag: &str, name: &str, children: &str) -> String {
    format!(
        "<m:{tag} uuid=\"shared\"><m:Properties><m:Name>{name}</m:Name></m:Properties><m:ChildObjects>{children}</m:ChildObjects></m:{tag}>"
    )
}

/// IDs, references, declared order and byte ranges remain independent of prefixes and BOM.
#[test]
fn summary_keeps_inline_objects_and_unopened_references() {
    let xml = descriptor(&object(
        "Catalog",
        "Клиенты",
        &format!(
            "{}<m:Form>Основная</m:Form>",
            object(
                "TabularSection",
                "Контакты",
                &object("Attribute", "Телефон", "")
            )
        ),
    ));
    let parsed = parse(&xml, None, PropertiesMode::Summary).unwrap();
    assert_eq!(parsed.diagnostics, []);
    assert_eq!(parsed.objects.len(), 3);
    assert_eq!(
        parsed.objects[2].metadata.id().as_str(),
        "catalog:Клиенты/tabular-section:Контакты/attribute:Телефон"
    );
    assert!(
        parsed
            .objects
            .iter()
            .all(|object| object.properties.is_none())
    );
    assert_eq!(
        parsed.references[0].id.as_str(),
        "catalog:Клиенты/form:Основная"
    );
    assert_eq!(parsed.objects[0].children.len(), 2);
    assert_eq!(
        &xml[parsed.references[0].range.clone()],
        "<m:Form>Основная</m:Form>"
    );
    assert!(xml[parsed.objects[2].range.clone()].starts_with("<m:Attribute"));
    let root = parse(
        &descriptor(&object(
            "Configuration",
            "Проект",
            "<m:Catalog>Клиенты</m:Catalog>",
        )),
        None,
        PropertiesMode::Summary,
    )
    .unwrap();
    assert_eq!(root.references[0].id.as_str(), "catalog:Клиенты");
    assert_eq!(root.references[0].owner.as_str(), "configuration:Проект");
}

#[test]
fn reference_identity_uses_the_same_root_validation_as_full_summary() {
    let valid = object("Catalog", "Клиенты", &object("Attribute", "Телефон", ""));
    let cases = [
        valid.clone(),
        valid.replace(
            "<m:Name>Клиенты</m:Name>",
            "<m:Name>Клиенты</m:Name><m:Name>Other</m:Name>",
        ),
        valid.replace("uuid=\"shared\"", "uuid=\"\""),
        valid.replace("<m:Properties>", "<m:Properties/><m:Properties>"),
        format!("{valid}{valid}"),
        object("Catalog", "Клиенты", "<m:Unknown>Child</m:Unknown>"),
        object("Unknown", "Unknown", ""),
        object("Document", "  Заявка  ", ""),
    ];
    for body in cases {
        let xml = descriptor(&body);
        let doc = parse_xml(&xml, MAX_DESCRIPTOR_NODES).unwrap();
        let expected = parse_descriptor(&doc, None, PropertiesMode::Summary)
            .map(|parsed| parsed.objects[0].metadata.id().clone());
        let actual = descriptor_identity(&doc);
        match (expected, actual) {
            (Ok(expected), Ok(actual)) => assert_eq!(actual, expected),
            (Err(ParseError::Invalid(expected)), Err(ParseError::Invalid(actual))) => {
                assert_eq!(actual, expected);
            }
            (expected, actual) => panic!("validation differs: {expected:?} vs {actual:?}"),
        }
    }
}

/// Unknown qualified fields, repeated record values and decoded text are preserved.
#[test]
fn properties_keep_values_and_explicitly_mark_unsupported_shapes() {
    let xml = descriptor(
        r#"<m:Catalog uuid="id"><m:Properties><m:Name>Клиенты</m:Name><m:Synonym><v:item><v:lang>ru</v:lang><v:content>Клиенты &amp; партнёры</v:content></v:item></m:Synonym><m:Unknown xmlns:x="urn:extra" x:flag="yes"><x:Value>1</x:Value><x:Value>2</x:Value></m:Unknown><m:Text>A<!-- split --><![CDATA[B]]>&amp;C</m:Text><m:Mixed>before<m:X/>after</m:Mixed></m:Properties></m:Catalog>"#,
    );
    let parsed = parse(&xml, None, PropertiesMode::All).unwrap();
    let object = &parsed.objects[0];
    assert_eq!(object.synonyms[0].content, "Клиенты & партнёры");
    let properties = object.properties.as_ref().unwrap();
    assert_eq!(
        properties[2].property.qualifiers[0].0.namespace.as_deref(),
        Some("urn:extra")
    );
    let MetadataValue::Record(values) = &properties[2].property.value else {
        panic!("record")
    };
    assert_eq!(values.len(), 2);
    assert_eq!(values[0].key, values[1].key);
    assert_eq!(
        properties[3].property.value,
        MetadataValue::Text("AB&C".into())
    );
    assert_eq!(
        properties[4].property.value,
        MetadataValue::Unsupported(ValueIssue::MixedContent)
    );
    assert_eq!(parsed.diagnostics.len(), 1);
    assert!(xml[parsed.diagnostics[0].range.clone()].starts_with("<m:Mixed>"));
}

/// Type presentation uses resolved namespace identities, even with renamed or rebound prefixes.
#[test]
fn type_values_retain_text_and_resolve_namespace_identity() {
    let xml = descriptor(
        r#"<m:Catalog uuid="id"><m:Properties><m:Name>Types</m:Name><m:Type xmlns:s="http://www.w3.org/2001/XMLSchema"><v:Type>s:string</v:Type><v:Type xmlns:s="urn:custom">s:string</v:Type></m:Type><m:Comment>s:string</m:Comment></m:Properties></m:Catalog>"#,
    );
    let parsed = parse(&xml, None, PropertiesMode::All).unwrap();
    let properties = parsed.objects[0].properties.as_ref().unwrap();
    let MetadataValue::Record(fields) = &properties[1].property.value else {
        panic!("record");
    };
    for (field, namespace) in fields
        .iter()
        .zip(["http://www.w3.org/2001/XMLSchema", "urn:custom"])
    {
        let MetadataValue::QualifiedText { text, key } = &field.value else {
            panic!("qualified text");
        };
        assert_eq!(text, "s:string");
        assert_eq!(key.namespace.as_deref(), Some(namespace));
        assert_eq!(key.name, "string");
    }
    assert_eq!(
        properties[2].property.value,
        MetadataValue::Text("s:string".into())
    );
}

/// Explicit scalar types preserve content and resolve `QName` annotations, not value spelling.
#[test]
fn scalar_annotations_resolve_the_type_namespace() {
    let xml = descriptor(
        r#"<m:Catalog uuid="id"><m:Properties><m:Name>Values</m:Name>
        <m:Values xmlns:i="http://www.w3.org/2001/XMLSchema-instance" xmlns:s="http://www.w3.org/2001/XMLSchema">
        <m:Value i:type="s:boolean"> false </m:Value>
        <m:Value i:type="s:boolean" xmlns:s="urn:custom">true</m:Value>
        <m:Value i:type="s:string">false</m:Value>
        <m:Value i:type="missing:boolean">true</m:Value>
        </m:Values></m:Properties></m:Catalog>"#,
    );
    let parsed = parse(&xml, None, PropertiesMode::All).unwrap();
    let properties = parsed.objects[0].properties.as_ref().unwrap();
    let MetadataValue::Record(fields) = &properties[1].property.value else {
        panic!("record");
    };
    for (field, (namespace, name, expected)) in fields.iter().zip([
        ("http://www.w3.org/2001/XMLSchema", "boolean", " false "),
        ("urn:custom", "boolean", "true"),
        ("http://www.w3.org/2001/XMLSchema", "string", "false"),
    ]) {
        let MetadataValue::TypedText { text, key } = &field.value else {
            panic!("typed text");
        };
        assert_eq!(key.namespace.as_deref(), Some(namespace));
        assert_eq!(key.name, name);
        assert_eq!(text, expected);
        assert_eq!(field.qualifiers.len(), 1);
    }
    assert_eq!(fields[3].value, MetadataValue::Text("true".into()));
}

/// A bad child does not hide valid siblings or masquerade as an empty successful branch.
#[test]
fn local_errors_retain_supported_siblings() {
    let xml = descriptor(&object(
        "Catalog",
        "Клиенты",
        "<m:Future>Неизвестный</m:Future><x:Attribute xmlns:x='urn:foreign'>Чужой</x:Attribute><m:Attribute uuid='id'><m:Properties/></m:Attribute><m:Form>Одна</m:Form><m:Form>Одна</m:Form><m:Form>Другая</m:Form>",
    ));
    let parsed = parse(&xml, None, PropertiesMode::Summary).unwrap();
    assert_eq!(parsed.diagnostics.len(), 4);
    assert_eq!(parsed.references.len(), 2);
    assert!(matches!(
        &parsed.diagnostics[3].issue,
        ParseIssue::DuplicateIdentity(_)
    ));
    for fragment in ["<m:Future/>", "<m:Catalog/>", "<m:Catalog/><m:Catalog/>"] {
        assert!(matches!(
            parse(&descriptor(fragment), None, PropertiesMode::Summary),
            Err(ParseError::Invalid(_))
        ));
    }
}

/// Empty synonyms are valid; malformed or duplicate localized entries are not partial success.
#[test]
fn synonym_validation_also_runs_in_summary_mode() {
    for value in [
        "text",
        "<v:item/>",
        "<v:item>lost<v:lang>ru</v:lang><v:content>A</v:content></v:item>",
        "<v:item><v:lang>ru</v:lang><v:content>A</v:content><v:other/></v:item>",
    ] {
        let xml = descriptor(&format!(
            "<m:Catalog uuid='id'><m:Properties><m:Name>A</m:Name><m:Synonym>{value}</m:Synonym></m:Properties></m:Catalog>"
        ));
        let parsed = parse(&xml, None, PropertiesMode::Summary).unwrap();
        assert_eq!(parsed.objects[0].synonyms, []);
        assert_eq!(parsed.diagnostics.len(), 1);
    }
}

/// XML security and resource bounds apply before recursive metadata/value extraction.
#[test]
fn rejects_excessive_depth_size_nodes_and_dtd() {
    // The supported boundary must remain safe on the test runner's default stack.
    let boundary = format!("{}{}", "<n>".repeat(MAX_DEPTH), "</n>".repeat(MAX_DEPTH));
    assert!(matches!(
        parse(&boundary, None, PropertiesMode::All),
        Err(ParseError::Invalid(_))
    ));
    let xml = format!(
        "{}{}",
        "<n>".repeat(MAX_DEPTH + 1),
        "</n>".repeat(MAX_DEPTH + 1)
    );
    assert!(matches!(
        parse(&xml, None, PropertiesMode::All),
        Err(ParseError::TooDeep)
    ));
    assert!(matches!(
        parse(
            &" ".repeat(MAX_DESCRIPTOR_BYTES + 1),
            None,
            PropertiesMode::Summary
        ),
        Err(ParseError::TooLarge)
    ));
    let xml = format!("<n>{}</n>", "<n/>".repeat(1_000_001));
    assert!(matches!(
        parse(&xml, None, PropertiesMode::Summary),
        Err(ParseError::Xml(_))
    ));
    for xml in [
        "<!DOCTYPE n [<!ENTITY x 'value'>]><n>&x;</n>",
        "<n>&#x1;</n>",
        "<n a='1' a='2'/>",
    ] {
        assert!(matches!(
            parse(xml, None, PropertiesMode::Summary),
            Err(ParseError::Xml(_))
        ));
    }
}

/// Every registry kind accepts the common identity envelope; placement belongs to the schema.
#[test]
fn all_metadata_kinds_share_the_descriptor_identity_contract() {
    for &kind in MetadataKind::ALL {
        let parsed = parse(
            &descriptor(&object(kind.designer_tag(), "Пример", "")),
            None,
            PropertiesMode::All,
        )
        .unwrap();
        assert_eq!(parsed.diagnostics, []);
        assert_eq!(parsed.objects[0].metadata.kind(), kind);
        assert_eq!(
            parsed.objects[0].metadata.id().as_str(),
            format!("{}:Пример", kind.as_str())
        );
    }
}

/// A projected root keeps declaration order and the same validated identities as the full parser.
#[test]
fn configuration_collection_summary_preserves_selected_references() {
    let children = format!(
        "<m:Catalog>Other</m:Catalog><m:Document>Z<!--split--><![CDATA[ulu]]></m:Document>\
         <m:Document>Zulu</m:Document><m:Document xmlns:m='urn:other'>Foreign</m:Document>\
         {}<m:Document>A&amp;B</m:Document>",
        object("Catalog", "Inline", "<m:Form>Editor</m:Form>"),
    );
    let xml = descriptor(&object("Configuration", "Root", &children));
    let all = parse(&xml, None, PropertiesMode::Summary).unwrap();
    let selected =
        configuration_collection_summary(&xml, |kind| kind == MetadataKind::Document).unwrap();
    let wanted: Vec<_> = all
        .references
        .iter()
        .filter(|r| r.kind != MetadataKind::Catalog)
        .cloned()
        .collect();
    assert_eq!(selected.references, wanted);
    assert_eq!(selected.objects[1..], all.objects[1..]);
    assert_eq!(selected.diagnostics, all.diagnostics);
    let ids: Vec<_> = selected.objects[0]
        .children
        .iter()
        .map(ObjectId::as_str)
        .collect();
    assert_eq!(ids, ["document:Zulu", "catalog:Inline", "document:A&B"]);
    assert!(configuration_collection_summary(&xml[..xml.len() - 1], |_| false).is_err());
}

#[test]
fn document_root_summaries_match_canonical_roots_without_projecting_inline_children() {
    for kind in [MetadataKind::Document, MetadataKind::Catalog] {
        reference_root_summary_matches_canonical(kind);
    }
}

fn reference_root_summary_matches_canonical(kind: MetadataKind) {
    let id = ObjectId::from_parts(None, kind.as_str(), "Order");
    let child = object("Attribute", "Date", "");
    let valid = descriptor(&object(kind.designer_tag(), "Order", &child)).replace(
        "</m:Name></m:Properties>",
        "</m:Name><m:Synonym><v:item><v:lang>en</v:lang><v:content>New &amp; old</v:content></v:item></m:Synonym></m:Properties>",
    );
    let nested = |name| {
        descriptor(&object(
            kind.designer_tag(),
            "Order",
            &object(
                "Configuration",
                "Cfg",
                &format!(
                    "<m:{}>{name}</m:{}>",
                    kind.designer_tag(),
                    kind.designer_tag()
                ),
            ),
        ))
    };
    for xml in [
        valid.clone(),
        valid.replace("<m:Name>Order", "<m:Name> Order"),
        valid.replace("<m:Name>Order", "<m:Name tag='x'>Order"),
        valid.replace("uuid=\"shared\"", "uuid=\"\""),
        valid.replace(
            &format!("</m:{}>", kind.designer_tag()),
            &format!("<m:ChildObjects/></m:{}>", kind.designer_tag()),
        ),
        valid.replace("</m:ChildObjects>", "<x:Invalid/></m:ChildObjects>"),
        valid.replace("</m:ChildObjects>", "<m:Invalid></m:ChildObjects>"),
        valid.replace("<m:Name>Order", "<m:Name>Other"),
        valid.replace(&format!("m:{}", kind.designer_tag()), "m:Enum"),
        nested("Other"),
        nested("Order"),
    ] {
        let full = parse(&xml, None, PropertiesMode::Summary).ok();
        let expected = full.as_ref().and_then(|d| d.canonical_root(&id));
        let actual = reference_root_summary(&xml, &id, kind, &mut String::new()).ok();
        let fields = |o: &ParsedObject| (o.metadata.clone(), o.synonyms.clone(), o.range.clone());
        assert_eq!(actual.as_ref().map(fields), expected.map(fields), "{xml}");
        if let Some(root) = actual {
            assert_eq!(root.children, []);
            assert!(root.properties.is_none());
        }
    }
}
