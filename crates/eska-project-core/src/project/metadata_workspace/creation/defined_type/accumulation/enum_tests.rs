//! Exercise the same descriptor check as discovery without spawning a process per XML mutation.

use super::*;
use crate::project::metadata_model::ObjectId;

const XML: &str = include_str!(
    "../../../../../../../../tests/fixtures/accumulation-dimension/СостоянияПроверки.xml"
);
const NAME: &str = "СостоянияПроверки";
const ENUM: &str = "a24fce7c-23ba-4a11-aa82-d07e473e7e52";
const TYPE_ID: &str = "8a102450-1a12-41d0-af30-025bfe063881";
const VALUE_ID: &str = "072d37f1-7293-411d-a941-503c4e9c2986";
const FIRST: &str = "b19378f4-1672-4f33-94f8-b9dca337e606";
const SECOND: &str = "739c2f5b-4686-40d7-a0c3-eb8a5994b625";

fn admits(input: &str) -> bool {
    accepted(input, DefinedTypeProfile::AccumulationDimension220)
}

fn accepted(input: &str, profile: DefinedTypeProfile) -> bool {
    let kind = MetadataKind::Enum;
    TargetInput {
        member: (kind, NAME.to_owned()),
        id: ObjectId::from_parts(None, kind.as_str(), NAME),
        path: "Enums/СостоянияПроверки.xml".into(),
        input: input.to_owned(),
    }
    .valid(profile)
}

fn reject(from: &str, to: &str) {
    let changed = XML.replacen(from, to, 1);
    assert_ne!(XML, changed, "{from}");
    assert!(!admits(&changed), "{from} -> {to}");
    assert!(!accepted(
        &changed,
        DefinedTypeProfile::AccumulationAttribute220
    ));
}

#[test]
fn dimension_declarations_are_exact_and_unambiguous_within_each_kind() {
    let xml = format!(
        r#"<ChildObjects xmlns="{MD}">
        <Enum>Shared</Enum><Catalog>Shared</Catalog>
        <Enum>А</Enum><Enum>а</Enum><Catalog>А</Catalog>
        <Catalog>B</Catalog><Catalog>b</Catalog><Enum>B</Enum>
        <Enum>C</Enum><Enum>C</Enum><Enum bad="1">D</Enum>
        <Enum>Split</Enum><Enum>Sp<!-- separator -->lit</Enum>
        <Catalog>Tree</Catalog><Catalog>Tree<Malformed/></Catalog>
        <Enum>Part<!-- separator -->s</Enum><Enum>Part</Enum>
        <Document>Other</Document><Nested><Enum>Nested</Enum></Nested>
        <Enum> Space </Enum><Enum>Invalid.Name</Enum>
        </ChildObjects>"#
    );
    let doc = roxmltree::Document::parse(&xml).unwrap();
    assert_eq!(
        dimension_targets(doc.root_element()),
        BTreeSet::from([
            (MetadataKind::Catalog, "Shared".into()),
            (MetadataKind::Enum, "Shared".into()),
            (MetadataKind::Catalog, "А".into()),
            (MetadataKind::Enum, "B".into()),
        ])
    );
}

#[test]
fn enum_requires_a_single_exact_generated_reference() {
    assert!(admits(XML));
    for (from, to) in [
        (r#"version="2.20""#, r#"version="2.22""#),
        ("<Name>СостоянияПроверки", "<Name>состоянияПроверки"),
        ("EnumRef.СостоянияПроверки", "CatalogRef.СостоянияПроверки"),
        ("EnumRef.СостоянияПроверки", "EnumRef.состоянияПроверки"),
        (r#"category="Ref""#, r#"category="Manager""#),
        (r#"category="Manager""#, r#"category="Ref""#),
        ("EnumManager.СостоянияПроверки", "EnumRef.СостоянияПроверки"),
        ("EnumManager.СостоянияПроверки", "EnumRef.состоянияПроверки"),
        (r#"category="Ref""#, r#"category="Ref" extra="1""#),
        ("<InternalInfo>", "<InternalInfo/><InternalInfo>"),
        ("<xr:TypeId>", "<xr:TypeId/><xr:TypeId>"),
        ("<xr:ValueId>", "<xr:ValueId/><xr:ValueId>"),
        ("<xr:TypeId>", "<xr:Other/><xr:TypeId>"),
        ("<xr:TypeId>", "unexpected<xr:TypeId>"),
    ] {
        reject(from, to);
    }
    for tag in ["GeneratedType", "TypeId", "ValueId"] {
        let start = XML.find(&format!("<xr:{tag}")).unwrap();
        let closing = format!("</xr:{tag}>");
        let end = XML.find(&closing).unwrap() + closing.len();
        let element = &XML[start..end];
        reject(element, "");
        reject(element, &element.repeat(2));
    }
}

#[test]
fn enum_identity_and_value_ids_are_nonzero_and_distinct_even_in_mixed_case() {
    let ids = [ENUM, TYPE_ID, VALUE_ID, FIRST, SECOND];
    for (i, id) in ids.iter().enumerate() {
        for invalid in ["", "not-a-uuid", "00000000-0000-0000-0000-000000000000"] {
            reject(id, invalid);
        }
        for other in &ids[..i] {
            reject(id, &other.to_ascii_uppercase());
        }
    }
}

#[test]
fn enum_and_each_value_must_be_owned_and_named() {
    for marker in [
        "<ObjectBelonging>Adopted</ObjectBelonging>",
        "<ExtendedConfigurationObject/>",
    ] {
        for position in ["<InternalInfo>", "<Name>Состояния", "<Name>Второе"] {
            reject(position, &format!("{marker}{position}"));
        }
    }
    for invalid in ["", " ", "1Value", "Invalid Name", "Первое", "пЕРВОЕ"] {
        reject("Второе", invalid);
    }
    reject("<Name>Второе", "<Name>Other</Name><Name>Второе");
    reject("<ChildObjects>", "<ChildObjects/><ChildObjects>");
    let nested = XML
        .replacen("<EnumValue ", "<Nested><EnumValue ", 1)
        .replacen("</EnumValue>", "</EnumValue></Nested>", 1);
    assert!(!admits(&nested));
    let wrong_kind = XML
        .replace("<Enum ", "<Catalog ")
        .replace("</Enum>", "</Catalog>");
    assert!(!admits(&wrong_kind));
}

#[test]
fn enum_requires_canonical_bindings_even_at_nested_nodes() {
    for uri in [MD, CORE, types::CFG, XS, XSI, XR, APP] {
        reject(uri, "urn:foreign");
    }
    for prefix in ["cfg", "xs", "xsi", "xr", "v8"] {
        reject(&format!("xmlns:{prefix}="), "xmlns:other=");
    }
    for (from, to) in [
        ("<InternalInfo>", r#"<InternalInfo xsi:type="xs:string">"#),
        ("<ChildObjects>", r#"<ChildObjects xsi:nil="true">"#),
        ("<EnumValue ", r#"<EnumValue xsi:nil="true" "#),
        ("<EnumValue ", r#"<EnumValue xsi:type="xs:string" "#),
        ("<InternalInfo>", r#"<InternalInfo xmlns:xr="urn:wrong">"#),
        ("<xr:ValueId>", r#"<xr:ValueId xmlns:xr="urn:wrong">"#),
        ("<ChildObjects>", r#"<ChildObjects xmlns:cfg="urn:wrong">"#),
        ("<EnumValue ", r#"<EnumValue xmlns="urn:wrong" "#),
        ("<Name>Первое", r#"<Name xmlns="urn:wrong">Первое"#),
        ("<Name>Первое", r#"<Name xsi:nil="true">Первое"#),
        ("<xr:TypeId>", r#"<xr:TypeId xsi:type="xs:string">"#),
        (
            "<Comment/>",
            r#"<Comment xmlns:xsi="urn:wrong" xsi:nil="true"/>"#,
        ),
        (
            "<Comment/>",
            r#"<Comment xmlns:f="urn:wrong" f:type="xs:string"/>"#,
        ),
        (
            "<Comment/>",
            r#"<Comment xmlns:f="urn:wrong" xsi:type="f:string"/>"#,
        ),
    ] {
        reject(from, to);
    }
    let alias = XML
        .replace("xmlns:xr=", "xmlns:other=")
        .replace("xr:", "other:");
    assert!(!admits(&alias));
    reject(
        "<ChildObjects>",
        &format!(r#"<ChildObjects xmlns:alt="{XR}">"#),
    );
}

#[test]
fn enum_cardinality_is_nonempty_without_a_two_value_limit() {
    use std::fmt::Write;

    let start = XML.find("<EnumValue ").unwrap();
    let end = XML.find("</ChildObjects>").unwrap();
    for count in [0, 1, 2, 3, 11, 14] {
        let mut xml = XML.to_owned();
        let mut values = String::new();
        for i in 0..count {
            write!(
                values,
                r#"<EnumValue uuid="aaaaaaaa-bbbb-4ccc-8ddd-{i:012}"><Properties><Name>Key{i}</Name></Properties></EnumValue>"#
            )
            .unwrap();
        }
        xml.replace_range(start..end, &values);
        assert_eq!(admits(&xml), count != 0, "{count}");
        assert_eq!(
            accepted(&xml, DefinedTypeProfile::AccumulationAttribute220),
            count == 2,
            "{count}"
        );
    }
}
