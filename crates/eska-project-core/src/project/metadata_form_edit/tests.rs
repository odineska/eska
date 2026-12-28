use super::{
    FormDefinitionKind, FormEditError, FormEditRequest, FormElementSpec, FormGroupDirection,
    FormOperation, FormPasteBindings, FormTarget, document, empty_form, export_elements, inspect,
    plan, render,
};
use crate::project::{
    forms::{ElementKind, FORM_NAMESPACE, parse},
    metadata_edit::{EditError, snapshot},
    metadata_model::{MetadataProperty, MetadataValue, ObjectId, PropertyKey},
};

fn form_id() -> ObjectId {
    ObjectId::from_parts(None, "CommonForm", "Test")
}

fn request(input: &str, operations: Vec<FormOperation>) -> FormEditRequest {
    FormEditRequest {
        form: form_id(),
        snapshot: snapshot(input),
        operations,
    }
}

fn property(name: &str, text: &str) -> MetadataProperty {
    MetadataProperty {
        key: render::key(FORM_NAMESPACE, name),
        qualifiers: Vec::new(),
        value: MetadataValue::Text(text.to_owned()),
    }
}

fn spec(kind: &str, name: &str) -> FormElementSpec {
    FormElementSpec {
        kind: kind.to_owned(),
        name: name.to_owned(),
        properties: Vec::new(),
        children: Vec::new(),
        auxiliary: Vec::new(),
    }
}

fn source(body: &str) -> String {
    format!(
        "\u{feff}<?xml version='1.0'?>\r\n<Form xmlns='{FORM_NAMESPACE}' xmlns:c='urn:custom'>\r\n<!--keep exactly-->{body}<c:Extra c:flag='yes'>opaque &amp; data</c:Extra>\r\n</Form>\r\n"
    )
}

#[test]
fn table_parts_use_designer_slots_and_bind_to_the_owning_table() {
    let input = source(
        "<ChildItems><Table name='Rows' id='1'><ExtendedTooltip name='Tip' id='2'/>\
         <ChildItems><InputField name='Value' id='3'/>\
         <SearchStringAddition name='StandaloneSearch' id='4'/></ChildItems>\
         </Table></ChildItems>",
    );
    let table = FormTarget::Element { id: 1 };
    let parts = [
        ("ContextMenu", "RowsMenu"),
        ("AutoCommandBar", "RowsBar"),
        ("SearchStringAddition", "RowsSearch"),
        ("ViewStatusAddition", "RowsStatus"),
        ("SearchControlAddition", "RowsSearchControl"),
    ];
    let add = |target, part: &str, name: &str| FormOperation::AddTablePart {
        table: target,
        part: part.to_owned(),
        name: name.to_owned(),
    };
    let operations = parts
        .iter()
        .rev()
        .map(|(part, name)| add(table.clone(), part, name))
        .collect();
    let (edit, assigned) = plan(&input, &request(&input, operations)).unwrap();
    let output = edit.output();
    let edit_schema = inspect(&form_id(), "Form.xml".into(), output, true).unwrap();
    let xml = document::xml(output).unwrap();
    let rows = document::target(&xml, &table).unwrap();
    assert_eq!(assigned.len(), parts.len());
    assert_eq!(
        rows.children()
            .filter(roxmltree::Node::is_element)
            .map(|node| node.tag_name().name())
            .collect::<Vec<_>>(),
        [
            "ContextMenu",
            "AutoCommandBar",
            "ExtendedTooltip",
            "SearchStringAddition",
            "ViewStatusAddition",
            "SearchControlAddition",
            "ChildItems",
        ]
    );
    for (part, component_type) in [
        ("SearchStringAddition", "SearchStringRepresentation"),
        ("ViewStatusAddition", "ViewStatusRepresentation"),
        ("SearchControlAddition", "SearchControl"),
    ] {
        let node = document::child(rows, part).unwrap();
        let link = document::child(node, "AdditionSource").unwrap();
        assert_eq!(document::child(link, "Item").unwrap().text(), Some("Rows"));
        assert_eq!(
            document::child(link, "Type").unwrap().text(),
            Some(component_type)
        );
    }
    assert_eq!(
        edit_schema
            .nodes
            .iter()
            .filter(|node| node.table_part.is_some())
            .count(),
        parts.len() + 1
    );
    assert!(edit_schema.nodes.iter().all(|node| {
        (node.target != table || node.table_parts.is_empty())
            && (node.table_part.is_none() || !node.layout_child)
    }));
    assert!(output.contains("<SearchStringAddition name='StandaloneSearch' id='4'/>"));
    let menu = rows.first_element_child().unwrap();
    let add_button = FormOperation::AddElement {
        parent: document::target_of(menu).unwrap(),
        before: None,
        element: spec("Button", "UseField"),
    };
    let (new_edit, _) = plan(output, &request(output, vec![add_button])).unwrap();
    assert!(
        new_edit
            .output()
            .contains("<ChildItems><Button name=\"UseField\"")
    );
    for (target, part, reason) in [
        (table.clone(), "ContextMenu", "already_present"),
        (table, "Button", "not_table_part"),
        (FormTarget::Root {}, "ContextMenu", "not_table"),
    ] {
        assert!(matches!(
            plan(output, &request(output, vec![add(target, part, "Invalid")])),
            Err(FormEditError::Invalid { reason: actual, .. }) if actual == reason
        ));
    }
}

#[test]
fn nested_context_menus_use_their_designer_owner_slots() {
    // The table search additions and input column reproduce the buhmfo list.
    let input = source(
        "<ChildItems><Table name='Список' id='1'>\
         <SearchStringAddition name='СписокСтрокаПоиска' id='2'><Events/></SearchStringAddition>\
         <ViewStatusAddition name='СписокСостояниеПросмотра' id='3'><Events/></ViewStatusAddition>\
         <SearchControlAddition name='СписокУправлениеПоиском' id='4'><Events/></SearchControlAddition>\
         <ChildItems><InputField name='СписокЗначение' id='5'><DataPath>Список.Value</DataPath>\
         <ExtendedTooltip name='Tip' id='6'/><Events/></InputField></ChildItems>\
         </Table><Button name='Action' id='7'/></ChildItems>",
    );
    let schema = inspect(&form_id(), "Form.xml".into(), &input, true).unwrap();
    let mut operations = Vec::new();
    for id in 2..=5 {
        let target = FormTarget::Element { id };
        assert_eq!(
            schema
                .nodes
                .iter()
                .find(|node| node.target == target)
                .unwrap()
                .table_parts,
            if id == 5 {
                vec![ElementKind::ContextMenu]
            } else {
                vec![ElementKind::ContextMenu, ElementKind::ExtendedTooltip]
            }
        );
        operations.push(FormOperation::AddTablePart {
            table: target,
            part: "ContextMenu".into(),
            name: format!("Menu{id}"),
        });
    }
    let (edit, assigned) = plan(&input, &request(&input, operations)).unwrap();
    assert_eq!(assigned.len(), 4);
    let output = edit.output();
    let xml = document::xml(output).unwrap();
    let schema = inspect(&form_id(), "Form.xml".into(), output, true).unwrap();
    for id in 2..=5 {
        let target = FormTarget::Element { id };
        let owner = document::target(&xml, &target).unwrap();
        let menu = document::child(owner, "ContextMenu").unwrap();
        assert_eq!(menu.attribute("name"), Some(format!("Menu{id}").as_str()));
        assert_eq!(
            menu.next_siblings()
                .skip(1)
                .find(roxmltree::Node::is_element)
                .unwrap()
                .tag_name()
                .name(),
            if id == 5 { "ExtendedTooltip" } else { "Events" }
        );
        assert!(document::child(owner, "ChildItems").is_none());
        let owner_schema = schema
            .nodes
            .iter()
            .find(|node| node.target == target)
            .unwrap();
        assert!(!owner_schema.table_parts.contains(&ElementKind::ContextMenu));
        let menu_schema = schema
            .nodes
            .iter()
            .find(|node| node.target == document::target_of(menu).unwrap())
            .unwrap();
        assert_eq!(menu_schema.table_part, Some(ElementKind::ContextMenu));
        assert!(!menu_schema.layout_child);
        for (part, reason) in [
            ("ContextMenu", "already_present"),
            ("AutoCommandBar", "not_table_part"),
        ] {
            let operation = FormOperation::AddTablePart {
                table: target.clone(),
                part: part.into(),
                name: "Duplicate".into(),
            };
            assert!(
                matches!(plan(output, &request(output, vec![operation])), Err(FormEditError::Invalid { reason: actual, .. }) if actual == reason)
            );
        }
    }
    let invalid = FormOperation::AddTablePart {
        table: FormTarget::Element { id: 7 },
        part: "ContextMenu".into(),
        name: "ButtonMenu".into(),
    };
    assert!(matches!(
        plan(output, &request(output, vec![invalid])),
        Err(FormEditError::Invalid {
            reason: "not_table_part",
            ..
        })
    ));
}

#[test]
fn extended_tooltips_use_observed_designer_owner_slots() {
    for owner_kind in [
        "CommandBar",
        "Button",
        "UsualGroup",
        "Table",
        "InputField",
        "SearchStringAddition",
        "ViewStatusAddition",
        "SearchControlAddition",
    ] {
        let input = source(&format!(
            "<ChildItems><{owner_kind} name='Owner' id='1'><Events/><ChildItems/></{owner_kind}></ChildItems>"
        ));
        let target = FormTarget::Element { id: 1 };
        let add = || FormOperation::AddTablePart {
            table: target.clone(),
            part: "ExtendedTooltip".into(),
            name: "РасширеннаяПодсказка".into(),
        };
        let (edit, _) = plan(&input, &request(&input, vec![add()])).unwrap();
        let output = edit.output();
        let xml = document::xml(output).unwrap();
        let owner = document::target(&xml, &target).unwrap();
        let tooltip = document::child(owner, "ExtendedTooltip").unwrap();
        assert_eq!(tooltip.children().count(), 0);
        assert_eq!(
            tooltip
                .next_siblings()
                .skip(1)
                .find(roxmltree::Node::is_element)
                .unwrap()
                .tag_name()
                .name(),
            "Events"
        );
        let schema = inspect(&form_id(), "Form.xml".into(), output, true).unwrap();
        assert!(
            !schema
                .nodes
                .iter()
                .find(|node| node.target == target)
                .unwrap()
                .table_parts
                .contains(&ElementKind::ExtendedTooltip)
        );
        assert!(matches!(
            plan(output, &request(output, vec![add()])),
            Err(FormEditError::Invalid {
                reason: "already_present",
                ..
            })
        ));
    }
}

#[test]
fn command_sets_roundtrip_included_excluded_and_default_states() {
    let input = source("<ChildItems><Table name='Rows' id='1'></Table></ChildItems>");
    for target in [FormTarget::Root {}, FormTarget::Element { id: 1 }] {
        let commands = MetadataProperty {
            key: render::key(FORM_NAMESPACE, "CommandSet"),
            qualifiers: Vec::new(),
            value: MetadataValue::Record(vec![
                property("ExcludedCommand", "MoveUp"),
                property("ExcludedCommand", "MoveDown"),
                property("IncludedCommand", "Change"),
            ]),
        };
        let operation = FormOperation::SetProperty {
            target: target.clone(),
            property: commands.clone(),
        };
        let (edit, _) = plan(&input, &request(&input, vec![operation.clone()])).unwrap();
        let output = edit.output();
        let xml = document::xml(output).unwrap();
        let node = document::target(&xml, &target).unwrap();
        let set = document::child(node, "CommandSet").unwrap();
        assert_eq!(
            set.children().filter(roxmltree::Node::is_element).count(),
            3
        );
        let (same, _) = plan(output, &request(output, vec![operation])).unwrap();
        assert_eq!(same.output(), output);
        let reset = FormOperation::RemoveProperty {
            target: target.clone(),
            key: commands.key.clone(),
        };
        let (reset, _) = plan(output, &request(output, vec![reset])).unwrap();
        assert_eq!(reset.output(), input);
        for value in [
            MetadataValue::Record(vec![
                property("ExcludedCommand", "MoveUp"),
                property("IncludedCommand", "MoveUp"),
            ]),
            MetadataValue::Record(vec![property("Other", "MoveUp")]),
            MetadataValue::Text("raw XML".into()),
        ] {
            let operation = FormOperation::SetProperty {
                target: target.clone(),
                property: MetadataProperty {
                    value,
                    ..commands.clone()
                },
            };
            assert!(matches!(
                plan(&input, &request(&input, vec![operation])),
                Err(FormEditError::Invalid {
                    reason: "invalid_command_set",
                    ..
                })
            ));
        }
    }
}

#[test]
fn known_color_reference_repairs_missing_namespace_on_unchanged_text() {
    let input = source(
        "<ChildItems><LabelDecoration name='Notice' id='1'><TextColor>web:LightSlateGray</TextColor></LabelDecoration></ChildItems>",
    );
    let operation = FormOperation::SetProperty {
        target: FormTarget::Element { id: 1 },
        property: property("TextColor", "web:LightSlateGray"),
    };
    let (edit, _) = plan(&input, &request(&input, vec![operation])).unwrap();
    let xml = document::xml(edit.output()).unwrap();
    let color = xml
        .descendants()
        .find(|node| node.has_tag_name("TextColor"))
        .unwrap();
    assert_eq!(color.text(), Some("web:LightSlateGray"));
    assert_eq!(
        color.lookup_namespace_uri(Some("web")),
        Some("http://v8.1c.ru/8.1/data/ui/colors/web")
    );
}

#[test]
fn selected_style_references_get_the_platform_namespace() {
    let input = source(
        "<ChildItems><InputField name='A' id='1'><TextColor>#123456</TextColor></InputField></ChildItems>",
    )
    .replace("xmlns:c='urn:custom'", "xmlns:c='urn:custom' xmlns:style='urn:other'");
    let mut font = property("Font", "");
    font.qualifiers = [
        ("ref", "style:ШрифтОтчета"),
        ("kind", "StyleItem"),
        ("height", "11"),
    ]
    .into_iter()
    .map(|(name, value)| {
        (
            PropertyKey {
                namespace: None,
                name: name.into(),
            },
            value.into(),
        )
    })
    .collect();
    let (edit, _) = plan(
        &input,
        &request(
            &input,
            vec![
                FormOperation::SetProperty {
                    target: FormTarget::Element { id: 1 },
                    property: property("TextColor", "style:ЦветОтчета"),
                },
                FormOperation::SetProperty {
                    target: FormTarget::Element { id: 1 },
                    property: font,
                },
            ],
        ),
    )
    .unwrap();
    let xml = document::xml(edit.output()).unwrap();
    assert_eq!(
        xml.root_element().lookup_namespace_uri(Some("style")),
        Some("urn:other")
    );
    let color = xml
        .descendants()
        .find(|node| node.has_tag_name("TextColor"))
        .unwrap();
    assert_eq!(color.text(), Some("style:ЦветОтчета"));
    assert_eq!(
        color.lookup_namespace_uri(Some("style")),
        Some("http://v8.1c.ru/8.1/data/ui/style")
    );
    let font = xml
        .descendants()
        .find(|node| node.has_tag_name("Font"))
        .unwrap();
    assert_eq!(font.attribute("ref"), Some("style:ШрифтОтчета"));
    assert_eq!(font.attribute("height"), Some("11"));
    assert_eq!(
        font.lookup_namespace_uri(Some("style")),
        Some("http://v8.1c.ru/8.1/data/ui/style")
    );
}

#[test]
fn group_ungroup_roundtrip_preserves_selected_fragments_and_neighbors() {
    let input = source(concat!(
        "<ChildItems><InputField name='A' id='1'><DataPath>Object.A</DataPath></InputField>",
        "\r\n<!--between--><InputField name='B' id='2'><c:Extra/></InputField>",
        "<InputField name='C' id='3'/></ChildItems>"
    ));
    let group = FormOperation::GroupElements {
        targets: vec![FormTarget::Element { id: 2 }, FormTarget::Element { id: 1 }],
        name: "Details".into(),
        group: FormGroupDirection::Horizontal,
    };
    let (edit, assigned) = plan(&input, &request(&input, vec![group])).unwrap();
    let grouped = edit.output();
    assert_eq!(assigned[0].target, FormTarget::Element { id: 4 });
    assert!(grouped.contains("<UsualGroup name=\"Details\" id=\"4\"><Group>Horizontal</Group>"));
    assert!(grouped.contains("</ChildItems></UsualGroup><InputField name='C'"));
    let ungroup = FormOperation::UngroupElements {
        targets: vec![assigned[0].target.clone()],
    };
    let (edit, _) = plan(grouped, &request(grouped, vec![ungroup.clone()])).unwrap();
    assert_eq!(edit.output(), input);
    let linked = grouped.replace("<c:Extra/>", "<c:Extra/><Element>Details</Element>");
    assert!(matches!(
        plan(&linked, &request(&linked, vec![ungroup])),
        Err(FormEditError::References { .. })
    ));
}

#[test]
fn ungroup_accepts_the_empty_tooltip_added_by_designer_and_checks_its_references() {
    let input = source(concat!(
        "<ChildItems><UsualGroup name='Details' id='1'><Group>Horizontal</Group>",
        "<ExtendedTooltip name='DetailsExtendedTooltip' id='2'/>",
        "<ChildItems><InputField name='A' id='3'><DataPath>Object.A</DataPath></InputField>",
        "<InputField name='B' id='4'/></ChildItems></UsualGroup>",
        "<InputField name='C' id='5'/></ChildItems>"
    ));
    let target = FormTarget::Element { id: 1 };
    let operation = FormOperation::UngroupElements {
        targets: vec![target.clone()],
    };
    let schema = inspect(&form_id(), "Form.xml".into(), &input, true).unwrap();
    assert!(
        schema
            .nodes
            .iter()
            .any(|node| node.target == target && node.ungroup)
    );
    let changes =
        document::plan_with_steps(&input, &request(&input, vec![operation.clone()]), &[]).unwrap();
    assert_eq!(changes.removed.len(), 1);
    assert_eq!(
        changes.removed[0].names,
        ["details", "detailsextendedtooltip"]
    );
    assert_eq!(
        changes.edit.output(),
        source(concat!(
            "<ChildItems><InputField name='A' id='3'><DataPath>Object.A</DataPath></InputField>",
            "<InputField name='B' id='4'/><InputField name='C' id='5'/></ChildItems>"
        ))
    );
    let linked = input.replace(
        "<InputField name='B' id='4'/>",
        "<InputField name='B' id='4'><Element>DetailsExtendedTooltip</Element></InputField>",
    );
    assert!(matches!(
        plan(&linked, &request(&linked, vec![operation.clone()])),
        Err(FormEditError::References { .. })
    ));
    let custom = input.replace("<ExtendedTooltip name='DetailsExtendedTooltip' id='2'/>",
        "<ExtendedTooltip name='DetailsExtendedTooltip' id='2'><Title>Custom</Title></ExtendedTooltip>");
    let schema = inspect(&form_id(), "Form.xml".into(), &custom, true).unwrap();
    assert!(
        !schema
            .nodes
            .iter()
            .any(|node| node.target == target && node.ungroup)
    );
    assert!(plan(&custom, &request(&custom, vec![operation])).is_err());
}

#[test]
fn copy_remaps_whitespace_padded_element_links() {
    let input = source(concat!(
        "<ChildItems><Button name='A' id='1'>",
        "<Element> B </Element><Item>\nb\t</Item>",
        "<CommandSource> Item.B </CommandSource>",
        "<CommandName> Form.Item.B.Refresh </CommandName></Button>",
        "<InputField name='B' id='2'/></ChildItems>"
    ));
    let (edit, _) = plan(
        &input,
        &request(
            &input,
            vec![FormOperation::CopyElements {
                targets: vec![FormTarget::Element { id: 1 }, FormTarget::Element { id: 2 }],
                parent: FormTarget::Root {},
                before: None,
            }],
        ),
    )
    .unwrap();
    let xml = document::xml(edit.output()).unwrap();
    let copied = document::target(&xml, &FormTarget::Element { id: 3 }).unwrap();
    for (property, expected) in [
        ("Element", "B_Copy1"),
        ("Item", "B_Copy1"),
        ("CommandSource", "Item.B_Copy1"),
        ("CommandName", "Form.Item.B_Copy1.Refresh"),
    ] {
        assert_eq!(
            document::child(copied, property).unwrap().text(),
            Some(expected)
        );
    }
    assert!(edit.output().contains("<Element> B </Element>"));
}

#[test]
fn relocate_and_copy_keep_document_order_and_remap_links_across_roots() {
    let input = source(concat!(
        "<ChildItems><InputField name='A' id='1'><Element>B</Element></InputField>",
        "<InputField name='B' id='2'/>",
        "<UsualGroup name='Destination' id='3'><ChildItems/></UsualGroup></ChildItems>"
    ));
    let targets = vec![FormTarget::Element { id: 2 }, FormTarget::Element { id: 1 }];
    let parent = FormTarget::Element { id: 3 };
    let (copy, assigned) = plan(
        &input,
        &request(
            &input,
            vec![FormOperation::CopyElements {
                targets: targets.clone(),
                parent: parent.clone(),
                before: None,
            }],
        ),
    )
    .unwrap();
    assert_eq!(
        assigned.iter().map(|item| item.id).collect::<Vec<_>>(),
        [Some(4), Some(5)]
    );
    assert!(copy.output().contains("<InputField name='A_Copy1' id='4'><Element>B_Copy1</Element></InputField><InputField name='B_Copy1' id='5'/>"));
    let (relocated, _) = plan(
        &input,
        &request(
            &input,
            vec![FormOperation::MoveElements {
                targets: targets.clone(),
                parent,
                before: None,
            }],
        ),
    )
    .unwrap();
    assert!(relocated.output().contains("<UsualGroup name='Destination' id='3'><ChildItems><InputField name='A' id='1'><Element>B</Element></InputField><InputField name='B' id='2'/>"));
    let no_op = FormOperation::MoveElements {
        targets,
        parent: FormTarget::Root {},
        before: Some(3),
    };
    assert!(
        plan(&input, &request(&input, vec![no_op]))
            .unwrap()
            .0
            .is_empty()
    );
}

#[test]
fn bulk_layout_rejects_incompatible_or_overlapping_selection() {
    let input = source(concat!(
        "<ChildItems><InputField name='A' id='1'/>",
        "<UsualGroup name='Parent' id='2'><ChildItems><InputField name='B' id='3'/></ChildItems></UsualGroup>",
        "<InputField name='C' id='4'/><Pages name='Pages' id='5'/></ChildItems>"
    ));
    let element = |id| FormTarget::Element { id };
    for targets in [vec![element(2), element(3)], vec![element(1), element(4)]] {
        let group = FormOperation::GroupElements {
            targets,
            name: "Bad".into(),
            group: FormGroupDirection::Vertical,
        };
        assert!(plan(&input, &request(&input, vec![group])).is_err());
    }
    let invalid_move = FormOperation::MoveElements {
        targets: vec![element(1), element(2)],
        parent: element(5),
        before: None,
    };
    assert!(plan(&input, &request(&input, vec![invalid_move])).is_err());
}

#[test]
fn cross_form_transfer_requires_mappings_and_preserves_internal_identity_links() {
    let input = source(concat!(
        "<ChildItems><InputField name='A' id='1'><DataPath>Source.Value</DataPath>",
        "<Element>B</Element><Events><Event name='OnChange'>SourceChanged</Event></Events>",
        "<c:Extra c:flag='yes'/></InputField><Button name='B' id='2'>",
        "<CommandName>Form.Command.Run</CommandName></Button></ChildItems>"
    ));
    let targets = [FormTarget::Element { id: 1 }, FormTarget::Element { id: 2 }];
    let fragment = export_elements(&input, &snapshot(&input), &targets).unwrap();
    assert_eq!(fragment.data, ["Source.Value"]);
    assert_eq!(fragment.commands, ["Run"]);
    assert_eq!(fragment.handlers, ["SourceChanged"]);
    assert_eq!(fragment.external_elements, [] as [String; 0]);
    assert_eq!(
        export_elements(&input, &snapshot(&input), &targets[..1])
            .unwrap()
            .external_elements,
        ["Element = B"]
    );
    let destination = source(concat!(
        "<Attributes><Attribute name='Target' id='1'/></Attributes>",
        "<Commands><Command name='RunTarget' id='1'/></Commands>"
    ));
    let paste = |bindings| FormOperation::PasteElements {
        fragment: fragment.xml.clone(),
        bindings,
        parent: FormTarget::Root {},
        before: None,
    };
    assert!(
        plan(
            &destination,
            &request(&destination, vec![paste(FormPasteBindings::default())])
        )
        .is_err()
    );
    let mapped = FormPasteBindings {
        data: [("Source.Value".into(), "Target.Total".into())].into(),
        commands: [("Run".into(), "RunTarget".into())].into(),
        handlers: [("SourceChanged".into(), "TargetChanged".into())].into(),
    };
    let (edit, _) = plan(&destination, &request(&destination, vec![paste(mapped)])).unwrap();
    let result = edit.output();
    assert!(result.contains("<DataPath>Target.Total</DataPath><Element>B_Copy1</Element>"));
    assert!(result.contains("<CommandName>Form.Command.RunTarget</CommandName>"));
    assert!(result.contains("<Event name='OnChange'>TargetChanged</Event>"));
    assert!(result.contains("<c:Extra c:flag='yes'/>"));
}

#[test]
fn rename_attribute_keeps_local_id_and_other_xml_bytes() {
    let input = source(concat!(
        "<ChildItems><InputField name='Сумма' id='1'><DataPath>  сУмма.Деталь  </DataPath>",
        "<Title xmlns:v8='http://v8.1c.ru/8.1/data/core'><v8:item><v8:lang>ru</v8:lang>",
        "<v8:content>Сумма</v8:content></v8:item></Title></InputField>",
        "<InputField name='Other' id='2'><DataPath>Объект.Сумма</DataPath></InputField></ChildItems>",
        "<Attributes><Attribute name='Сумма' id='3'><Columns><Column name='Деталь' id='1'/>",
        "</Columns></Attribute><Attribute name='Объект' id='4'><MainAttribute>true</MainAttribute>",
        "</Attribute></Attributes>"
    ));
    let target = FormTarget::Attribute {
        name: "Сумма".into(),
    };
    let schema = inspect(&form_id(), "Form.xml".into(), &input, true).unwrap();
    assert_eq!(
        schema
            .nodes
            .iter()
            .filter(|node| node.rename_attribute)
            .map(|node| &node.target)
            .collect::<Vec<_>>(),
        [&target]
    );
    let (edit, assigned) = plan(
        &input,
        &request(
            &input,
            vec![FormOperation::RenameAttribute {
                target,
                name: "Итог".into(),
            }],
        ),
    )
    .unwrap();
    assert_eq!(assigned, []);
    assert_eq!(
        edit.output(),
        input
            .replace("Attribute name='Сумма'", "Attribute name='Итог'")
            .replace("сУмма.Деталь", "Итог.Деталь")
    );
    let checks = document::removed_targets(edit.output(), &input).unwrap();
    let guard = checks
        .iter()
        .find(|check| check.scan_qualified_strings)
        .unwrap();
    assert_eq!(guard.names, ["итог", "сумма"]);
}

#[test]
fn rename_rejects_opaque_bindings_and_name_collisions() {
    let preview = |extra: &str| {
        let input = source(&format!(
            "<Attributes><Attribute name='Amount' id='1'/></Attributes>{extra}"
        ));
        plan(
            &input,
            &request(
                &input,
                vec![FormOperation::RenameAttribute {
                    target: FormTarget::Attribute {
                        name: "Amount".into(),
                    },
                    name: "Total".into(),
                }],
            ),
        )
    };
    for extra in [
        "<c:Binding value='Record.Amount'/>",
        "<c:Binding>Am<!--private-->ount</c:Binding>",
        "<ChildItems><InputField name='X' id='2'><DataPath><![CDATA[Amount]]></DataPath></InputField></ChildItems>",
        "<ChildItems><NewWidget name='X' id='2'><ChildItems><InputField name='Y' id='3'><DataPath>Amount</DataPath></InputField></ChildItems></NewWidget></ChildItems>",
        "<ChildItems><InputField name='X' id='2'><DataPath>Total</DataPath></InputField></ChildItems>",
    ] {
        assert!(
            matches!(preview(extra), Err(FormEditError::References { .. })),
            "{extra}"
        );
    }
    let input = source(
        "<Attributes><Attribute name='Amount' id='1'/><Attribute name='ToTAL' id='2'/></Attributes>",
    );
    assert!(matches!(
        plan(
            &input,
            &request(
                &input,
                vec![FormOperation::RenameAttribute {
                    target: FormTarget::Attribute {
                        name: "Amount".into()
                    },
                    name: "Total".into(),
                }]
            )
        ),
        Err(FormEditError::Collision(_))
    ));
}

#[test]
fn blank_form_has_native_autobar_and_independent_definition_identity_spaces() {
    let input = empty_form();
    let operations = vec![
        FormOperation::AddElement {
            parent: FormTarget::Root {},
            before: None,
            element: spec("InputField", "Value"),
        },
        FormOperation::AddDefinition {
            table: None,
            section: FormDefinitionKind::Attribute,
            parent: None,
            name: "Rows".into(),
            properties: Vec::new(),
        },
        FormOperation::AddDefinition {
            table: None,
            section: FormDefinitionKind::Attribute,
            parent: Some(FormTarget::Attribute {
                name: "Rows".into(),
            }),
            name: "Quantity".into(),
            properties: Vec::new(),
        },
        FormOperation::AddDefinition {
            table: None,
            section: FormDefinitionKind::Command,
            parent: None,
            name: "Run".into(),
            properties: Vec::new(),
        },
        FormOperation::AddDefinition {
            table: None,
            section: FormDefinitionKind::Parameter,
            parent: None,
            name: "Mode".into(),
            properties: Vec::new(),
        },
    ];
    let (edit, ids) = plan(&input, &request(&input, operations)).unwrap();
    assert_eq!(
        ids.iter().map(|item| item.id).collect::<Vec<_>>(),
        [Some(1), Some(1), Some(1), Some(1), None]
    );
    let form = parse("test", edit.output().to_owned()).unwrap();
    assert_eq!(form.diagnostics, []);
    assert_eq!(
        form.root.auxiliary[0].kind,
        Some(ElementKind::AutoCommandBar)
    );
    let schema = inspect(&form_id(), "Ext/Form.xml".into(), edit.output(), true).unwrap();
    assert!(schema.nodes.iter().any(|node| node.target
        == FormTarget::Attribute {
            name: "Rows.Quantity".into()
        }));
    assert!(!edit.output().contains("Parameter name=\"Mode\" id="));
}

#[test]
fn subtree_copy_rekeys_nested_ids_but_preserves_data_binding_events_and_unknown_xml() {
    let input = source(
        "<ChildItems><UsualGroup name='Group' id='10'><ChildItems><InputField name='Amount' id='011'><DataPath>Amount</DataPath><Events><Event name='OnChange'>AmountOnChange</Event></Events><c:Opaque x='1'/><ContextMenu name='Menu' id='12'/></InputField><Button name='Action' id='13'><AssociatedTableElementId> +11 </AssociatedTableElementId></Button></ChildItems></UsualGroup></ChildItems>",
    );
    let operation = FormOperation::CopyElement {
        target: FormTarget::Element { id: 10 },
        parent: FormTarget::Root {},
        before: None,
        name: "GroupCopy".into(),
    };
    let request = request(&input, vec![operation]);
    let (edit, ids) = plan(&input, &request).unwrap();
    let (again, repeated) = plan(&input, &request).unwrap();
    assert_eq!(edit.output(), again.output());
    assert_eq!(ids, repeated);
    assert_eq!(
        ids.iter().map(|item| item.id).collect::<Vec<_>>(),
        [Some(14), Some(15), Some(16), Some(17)]
    );
    assert_eq!(
        edit.output().matches("<DataPath>Amount</DataPath>").count(),
        2
    );
    assert_eq!(edit.output().matches("<c:Opaque x='1'/>").count(), 2);
    assert_eq!(edit.output().matches(">AmountOnChange</Event>").count(), 2);
    assert!(
        edit.output()
            .contains("<AssociatedTableElementId> +11 </AssociatedTableElementId>")
    );
    assert!(
        edit.output()
            .contains("<AssociatedTableElementId>15</AssociatedTableElementId>")
    );
    assert!(
        edit.output()
            .starts_with("\u{feff}<?xml version='1.0'?>\r\n")
    );
    assert!(
        edit.output()
            .ends_with("<c:Extra c:flag='yes'>opaque &amp; data</c:Extra>\r\n</Form>\r\n")
    );
    assert_eq!(
        parse("test", edit.output().to_owned()).unwrap().diagnostics,
        []
    );
}

#[test]
fn copied_table_commands_follow_the_copied_element_but_keep_external_links() {
    let input = source(
        "<ChildItems><UsualGroup name='Group' id='1'><ChildItems><Table name='Rows' id='2'><DataPath>DataRows</DataPath><Events><Event name='OnChange'>RowsOnChange</Event></Events><AutoCommandBar name='RowsBar' id='3'><CommandSource>Item.rows</CommandSource><ChildItems><Button name='AddRow' id='4'><CommandName>Form.Item.ROWS.StandardCommand.Add</CommandName></Button></ChildItems></AutoCommandBar></Table><Button name='External' id='5'><CommandName>Form.Item.Outside.StandardCommand.Add</CommandName><Item>Outside</Item><c:CommandName>Form.Item.Rows.StandardCommand.Add</c:CommandName></Button><Button name='Custom' id='6'><CommandName>Form.Command.Rows</CommandName><Element>Rows</Element></Button></ChildItems></UsualGroup><Table name='Outside' id='7'/></ChildItems>",
    );
    let (edit, assigned) = plan(
        &input,
        &request(
            &input,
            vec![FormOperation::CopyElement {
                target: FormTarget::Element { id: 1 },
                parent: FormTarget::Root {},
                before: None,
                name: "GroupCopy".to_owned(),
            }],
        ),
    )
    .unwrap();
    let document = document::xml(edit.output()).unwrap();
    let copied = document::target(&document, &assigned[0].target).unwrap();
    let table = copied
        .descendants()
        .find(|node| node.has_tag_name((FORM_NAMESPACE, "Table")))
        .unwrap();
    assert_eq!(table.attribute("name"), Some("Rows_Copy1"));
    let values = |namespace, property| {
        copied
            .descendants()
            .filter(|node| node.has_tag_name((namespace, property)))
            .filter_map(|node| node.text())
            .collect::<Vec<_>>()
    };
    assert_eq!(values(FORM_NAMESPACE, "CommandSource"), ["Item.Rows_Copy1"]);
    assert_eq!(
        values(FORM_NAMESPACE, "CommandName"),
        [
            "Form.Item.Rows_Copy1.StandardCommand.Add",
            "Form.Item.Outside.StandardCommand.Add",
            "Form.Command.Rows",
        ]
    );
    assert_eq!(values(FORM_NAMESPACE, "Element"), ["Rows_Copy1"]);
    assert_eq!(values(FORM_NAMESPACE, "Item"), ["Outside"]);
    assert_eq!(values(FORM_NAMESPACE, "DataPath"), ["DataRows"]);
    assert_eq!(values(FORM_NAMESPACE, "Event"), ["RowsOnChange"]);
    assert_eq!(
        values("urn:custom", "CommandName"),
        ["Form.Item.Rows.StandardCommand.Add"]
    );
    let original = document::xml(&input).unwrap();
    let original = document::target(&original, &FormTarget::Element { id: 1 }).unwrap();
    assert!(edit.output().contains(&input[original.range()]));
    assert!(matches!(
        plan(
            edit.output(),
            &request(
                edit.output(),
                vec![FormOperation::Remove {
                    target: document::target_of(table).unwrap(),
                    force: false,
                }],
            ),
        ),
        Err(FormEditError::References { .. })
    ));
}

#[test]
fn move_preserves_namespace_bindings_and_refuses_cycles_and_invalid_page_nesting() {
    let input = source(
        "<ChildItems><UsualGroup name='Outer' id='1' xmlns:c='urn:origin'><ChildItems><UsualGroup name='Inner' id='2'><c:Raw>c:Type</c:Raw></UsualGroup></ChildItems></UsualGroup><UsualGroup name='Target' id='3' xmlns:c='urn:destination'/></ChildItems>",
    );
    let (edit, _) = plan(
        &input,
        &request(
            &input,
            vec![FormOperation::MoveElement {
                target: FormTarget::Element { id: 2 },
                parent: FormTarget::Element { id: 3 },
                before: None,
            }],
        ),
    )
    .unwrap();
    let xml = document::xml(edit.output()).unwrap();
    let moved = document::target(&xml, &FormTarget::Element { id: 2 }).unwrap();
    assert_eq!(moved.lookup_namespace_uri(Some("c")), Some("urn:origin"));
    assert!(
        moved
            .children()
            .any(|node| node.has_tag_name(("urn:origin", "Raw")))
    );
    for operation in [
        FormOperation::MoveElement {
            target: FormTarget::Element { id: 1 },
            parent: FormTarget::Element { id: 2 },
            before: None,
        },
        FormOperation::AddElement {
            parent: FormTarget::Root {},
            before: None,
            element: spec("Page", "Wrong"),
        },
    ] {
        assert!(matches!(
            plan(&input, &request(&input, vec![operation])),
            Err(FormEditError::Invalid { .. })
        ));
    }
}

#[test]
fn opaque_properties_survive_edits_but_do_not_authorize_set_or_reset() {
    let input = source(concat!(
        "<ChildItems><Table name='Rows' id='1'>",
        "<RowFilter/><Period><c:Bound>1</c:Bound></Period><TopLevelParent/>",
        "<Unknown flag='1'>opaque &amp; data</Unknown><c:Visible>true</c:Visible>",
        "<Bare xmlns=''/><OnChange>NotAnEvent</OnChange>",
        "<DisplayImportance>NotAnAttribute</DisplayImportance><Visible>true</Visible>",
        "</Table></ChildItems>",
        "<Attributes><Attribute name='Rows' id='1'><Type/><Visible>true</Visible></Attribute></Attributes>"
    ));
    let schema = inspect(&form_id(), "Form.xml".into(), &input, true).unwrap();
    let mut blocked = 0;
    for node in &schema.nodes {
        for field in &node.properties {
            let key = &field.property.key;
            if (node.kind == "Table" && *key == render::key(FORM_NAMESPACE, "Visible"))
                || (node.kind == "Attribute" && key.name == "Type")
            {
                assert!(field.writable);
                assert_eq!(field.reason, None);
                continue;
            }
            blocked += 1;
            assert!(!field.writable, "{key:?}");
            assert_eq!(field.reason, Some("unverified_property"), "{key:?}");
            for operation in [
                FormOperation::SetProperty {
                    target: node.target.clone(),
                    property: MetadataProperty {
                        key: key.clone(),
                        qualifiers: field.property.qualifiers.clone(),
                        value: MetadataValue::Text("arbitrary".into()),
                    },
                },
                FormOperation::RemoveProperty {
                    target: node.target.clone(),
                    key: key.clone(),
                },
            ] {
                assert!(
                    matches!(
                        plan(&input, &request(&input, vec![operation])),
                        Err(FormEditError::Invalid {
                            field: "property",
                            reason: "unverified_property"
                        })
                    ),
                    "{key:?}"
                );
            }
        }
    }
    // Eight table properties, Attribute.Visible and the fixture's foreign root property.
    assert_eq!(blocked, 10);
    let (edit, _) = plan(
        &input,
        &request(
            &input,
            vec![FormOperation::SetProperty {
                target: FormTarget::Element { id: 1 },
                property: property("Visible", "false"),
            }],
        ),
    )
    .unwrap();
    assert_eq!(
        edit.output(),
        input.replacen("<Visible>true", "<Visible>false", 1)
    );
    let draft = super::inspect_draft(edit.output(), false).unwrap();
    assert!(
        draft
            .nodes
            .iter()
            .flat_map(|node| &node.properties)
            .all(|field| !field.writable)
    );
}

#[test]
fn property_source_and_identity_control_authoring() {
    let input = source(concat!(
        "<ChildItems><Table name='Rows' id='1' DisplayImportance='Auto'>",
        "<Visible>true</Visible><Visible>false</Visible><Events/>",
        "<AutoMaxRowsCount>true</AutoMaxRowsCount></Table></ChildItems>"
    ));
    let draft = super::inspect_draft(&input, true).unwrap();
    let fields = &draft.nodes[1].properties;
    for field in &fields[..2] {
        assert!(!field.writable);
        assert_eq!(field.reason, Some("duplicate_property"));
    }
    assert_eq!(fields[2].reason, Some("structural_property"));
    assert!(fields[3].writable);
    let set = |name, value| FormOperation::SetProperty {
        target: FormTarget::Element { id: 1 },
        property: property(name, value),
    };
    for (operation, expected) in [
        (set("Visible", "false"), "duplicate_property"),
        (set("Events", "text"), "structural_property"),
        (set("Absent", "x"), "unknown_property"),
        (set("AutoMaxRowsCount", "notBoolean"), "invalid_boolean"),
    ] {
        assert!(matches!(
            plan(&input, &request(&input, vec![operation])),
            Err(FormEditError::Invalid { reason, .. }) if reason == expected
        ));
    }
    let (edit, _) = plan(
        &input,
        &request(&input, vec![set("DisplayImportance", "High")]),
    )
    .unwrap();
    assert_eq!(edit.output(), input.replace("'Auto'", "'High'"));
    let reset = |name| FormOperation::RemoveProperty {
        target: FormTarget::Element { id: 1 },
        key: render::key(FORM_NAMESPACE, name),
    };
    let (edit, _) = plan(&input, &request(&input, vec![reset("DisplayImportance")])).unwrap();
    assert!(!edit.output().contains("DisplayImportance"));
    let (same, _) = plan(&input, &request(&input, vec![reset("Absent")])).unwrap();
    assert!(same.is_empty());
}

#[test]
fn checked_event_requires_a_real_root_event_and_a_project_module() {
    use serde_json::json;

    let operation = json!({
        "kind":"setEvent","target":{"kind":"root"},"event":"OnOpen",
        "handler":"OpenCard","requireExisting":true
    });
    let input = source("<Events><Event name='OnOpen'>OpenCard</Event></Events>");
    let decode = |op| serde_json::from_value::<FormOperation>(op).unwrap();
    let strict = request(&input, vec![decode(operation.clone())]);
    assert!(matches!(
        plan(&input, &strict),
        Err(FormEditError::Invalid {
            reason: "module_required",
            ..
        })
    ));
    let verify =
        |xml: &str, op| document::plan_with_steps(xml, &request(xml, vec![decode(op)]), &[]);
    for handler in [
        None,
        Some(json!(null)),
        Some(json!("")),
        Some(json!("Mod.OpenCard")),
    ] {
        let mut op = operation.clone();
        if let Some(handler) = handler {
            op["handler"] = handler;
        } else {
            op.as_object_mut().unwrap().remove("handler");
        }
        assert!(verify(&input, op).is_err());
    }
    for (field, value) in [
        ("module", json!("../Module.bsl")),
        ("path", json!("Other/Module.bsl")),
        ("requireExisting", json!("true")),
        ("requireExisting", json!(null)),
    ] {
        let mut op = operation.clone();
        op[field] = value;
        assert!(serde_json::from_value::<FormOperation>(op).is_err());
    }
    let mut unknown = operation.clone();
    unknown["event"] = json!("Imaginary");
    let existing = input.replace("OnOpen", "Imaginary");
    assert!(verify(&existing, unknown.clone()).is_err());
    unknown.as_object_mut().unwrap().remove("requireExisting");
    assert!(verify(&existing, unknown).unwrap().edit.is_empty());
    for body in [
        "<Events><Event name='OnOpen' callType='After'>OpenCard</Event></Events>",
        "<Events><Event name='OnOpen'>A</Event><Event name='OnOpen'>B</Event></Events>",
        "<Events/><Events><Event name='OnOpen'>OpenCard</Event></Events>",
    ] {
        assert!(verify(&source(body), operation.clone()).is_err());
    }
    let mut element = operation;
    element["target"] = json!({"kind":"element","id":1});
    element["event"] = json!("OnChange");
    let field = source("<ChildItems><InputField name='Value' id='1'/></ChildItems>");
    assert!(verify(&field, element).is_err());
}

#[test]
fn scalar_property_and_events_keep_other_bytes_and_validate_known_domains() {
    let input = source(
        "<ChildItems><InputField name='Value' id='1'><Visible>true</Visible><Events><Event name='OnChange'>OldHandler</Event></Events></InputField></ChildItems>",
    );
    let (edit, _) = plan(
        &input,
        &request(
            &input,
            vec![
                FormOperation::SetProperty {
                    target: FormTarget::Element { id: 1 },
                    property: property("Visible", "false"),
                },
                FormOperation::SetEvent {
                    target: FormTarget::Element { id: 1 },
                    event: "OnChange".into(),
                    handler: Some("NewHandler".into()),
                    require_existing: false,
                },
            ],
        ),
    )
    .unwrap();
    assert_eq!(
        edit.output(),
        input
            .replace("<Visible>true", "<Visible>false")
            .replace(">OldHandler<", ">NewHandler<")
    );
    for operation in [
        FormOperation::SetProperty {
            target: FormTarget::Element { id: 1 },
            property: property("Visible", "perhaps"),
        },
        FormOperation::SetEvent {
            target: FormTarget::Element { id: 1 },
            event: "ImaginaryEvent".into(),
            handler: Some("Handler".into()),
            require_existing: false,
        },
        FormOperation::SetProperty {
            target: FormTarget::Element { id: 1 },
            property: property("ChildItems", "x"),
        },
    ] {
        assert!(matches!(
            plan(&input, &request(&input, vec![operation])),
            Err(FormEditError::Invalid { .. })
        ));
    }
    let (same, _) = plan(
        &input,
        &request(
            &input,
            vec![FormOperation::SetProperty {
                target: FormTarget::Element { id: 1 },
                property: property("Visible", "true"),
            }],
        ),
    )
    .unwrap();
    assert!(same.is_empty());
}

fn visible_source(marker: &str) -> String {
    source(&format!(
        "<ChildItems xmlns:f='{FORM_NAMESPACE}'>\
         <InputField name='Первое' id='1'><c:Visible>true</c:Visible>\
         <f:Visible>true</f:Visible></InputField>\r\n<!--KEEP{marker}-->\r\n\
         <InputField name='Второе' id='2'><Visible>false</Visible>\
         <Enabled>true</Enabled></InputField></ChildItems>"
    ))
}

fn visible(id: i64, value: &str) -> FormOperation {
    FormOperation::SetProperty {
        target: FormTarget::Element { id },
        property: property("Visible", value),
    }
}

#[test]
fn visible_batch_uses_original_utf8_ranges_and_matches_sequential_bytes() {
    use crate::project::metadata_parser::XML_ENVELOPE_CHECKS;

    for (size, old, new) in [(4096, "true", "false"), (8 * 1024 * 1024, "false", "true")] {
        let mut input = visible_source(&"x".repeat(size));
        let first = input.find(">true</f:Visible>").unwrap() + 1;
        let second = input.find(">false</Visible>").unwrap() + 1;
        input.replace_range(second..second + 5, old);
        let change = request(&input, vec![visible(2, new), visible(1, "false")]);
        XML_ENVELOPE_CHECKS.set(0);
        let (edit, assigned) = plan(&input, &change).unwrap();
        // Both the form parser and the scalar patch parser check the XML envelope.
        assert_eq!(XML_ENVELOPE_CHECKS.get(), 2);
        assert_eq!(assigned, []);
        let [left, right] = edit.replacements() else {
            panic!("expected two independent replacements");
        };
        assert_eq!(left.range, first..first + 4);
        assert_eq!(left.text, "false");
        assert_eq!(right.range, second..second + old.len());
        assert_eq!(right.text, new);
        assert!(left.range.end < right.range.start);
        let history = edit.history();
        assert_eq!(history.bytes(), 18);
        assert_eq!(history.replay(edit.output(), true).unwrap().output(), input);

        // Explicit undo boundaries force the original, operation-by-operation planner.
        XML_ENVELOPE_CHECKS.set(0);
        let sequential = document::plan_with_steps(&input, &change, &[1, 2]).unwrap();
        assert!(XML_ENVELOPE_CHECKS.get() > 2);
        assert_eq!(sequential.steps.len(), 2);
        assert!(edit.output().as_bytes() == sequential.edit.output().as_bytes());
        assert_eq!(snapshot(edit.output()), snapshot(sequential.edit.output()));
    }
}

#[test]
fn visible_batch_preserves_no_ops_and_rejects_stale_sources() {
    let input = visible_source("нет изменений").replace(">true</f:", ">&#116;rue</f:");
    let change = request(&input, vec![visible(1, "true"), visible(2, "false")]);
    let (edit, _) = plan(&input, &change).unwrap();
    assert!(edit.is_empty());
    assert_eq!(edit.output(), input);
    assert!(matches!(
        plan(&format!("{input}\n"), &change),
        Err(FormEditError::Edit(EditError::Conflict))
    ));
    let change = request(&input, vec![visible(1, "true"), visible(2, "1")]);
    let (edit, _) = plan(&input, &change).unwrap();
    assert_eq!(edit.replacements().len(), 1);
    assert_eq!(
        edit.output(),
        input.replace(">false</Visible>", ">1</Visible>")
    );
}

#[test]
fn visible_batch_keeps_sequential_edits_for_unproven_requests() {
    let input = visible_source("");
    let check = |xml: &str, operations: Vec<FormOperation>| {
        let change = request(xml, operations);
        let (edit, _) = plan(xml, &change).unwrap();
        let steps = [change.operations.len()];
        let sequential = document::plan_with_steps(xml, &change, &steps).unwrap();
        assert_eq!(edit.output(), sequential.edit.output());
        assert_eq!(edit.replacements(), sequential.edit.replacements());
        assert_eq!(edit.replacements().len(), 1);
        assert!(edit.replacements()[0].text.contains("KEEP"));
    };
    check(
        &input,
        vec![visible(1, "false"), visible(2, "true"), visible(1, "0")],
    );
    check(
        &input,
        vec![
            visible(1, "false"),
            FormOperation::SetProperty {
                target: FormTarget::Element { id: 2 },
                property: property("Enabled", "false"),
            },
        ],
    );
    let pair = || vec![visible(1, "false"), visible(2, "true")];
    for other in [
        "",
        "<Visible/>",
        "<Visible flag='1'>false</Visible>",
        "<Visible><!--before-->false</Visible>",
    ] {
        check(&input.replace("<Visible>false</Visible>", other), pair());
    }
    let nested = source(
        "<ChildItems><Table name='Таблица' id='1'><Visible>true</Visible><!--KEEP-->\
         <ChildItems><InputField name='Поле' id='2'><Visible>false</Visible></InputField>\
         </ChildItems></Table></ChildItems>",
    );
    check(&nested, pair());
}

#[test]
fn visible_batch_keeps_domain_and_form_validation() {
    let input = visible_source("");
    let missing = request(&input, vec![visible(1, "false"), visible(3, "true")]);
    assert!(matches!(
        plan(&input, &missing),
        Err(FormEditError::MissingTarget(FormTarget::Element { id: 3 }))
    ));
    let mut foreign = property("Visible", "false");
    foreign.key.namespace = Some("urn:custom".to_owned());
    let foreign = FormOperation::SetProperty {
        target: FormTarget::Element { id: 1 },
        property: foreign,
    };
    for (xml, operation, expected) in [
        (input.clone(), visible(1, "perhaps"), "invalid_boolean"),
        (input.clone(), foreign, "unverified_property"),
        (
            input.replace("</f:Visible>", "</f:Visible><Visible>0</Visible>"),
            visible(1, "false"),
            "duplicate_property",
        ),
        (
            input.replace("id='2'", "id='1'"),
            visible(1, "false"),
            "ambiguous_structure",
        ),
    ] {
        let change = request(&xml, vec![visible(2, "true"), operation]);
        assert!(matches!(
            plan(&xml, &change),
            Err(FormEditError::Invalid { reason, .. }) if reason == expected
        ));
    }
}

#[test]
fn visible_batch_keeps_scalar_decoding_and_ambiguity_checks() {
    for content in [
        "<![CDATA[false]]>",
        "<![CDATA[fa]]><![CDATA[lse]]>",
        "fa<!--split-->lse",
        "<?keep value?>false",
    ] {
        let input = visible_source("").replace(">false</", &format!(">{content}</"));
        let change = request(&input, vec![visible(1, "false"), visible(2, "true")]);
        let sequential = document::plan_with_steps(&input, &change, &[2]);
        match (plan(&input, &change), sequential) {
            (Ok((edit, _)), Ok(reference)) => assert_eq!(edit.output(), reference.edit.output()),
            (
                Err(FormEditError::Edit(EditError::UnsupportedValue)),
                Err(FormEditError::Edit(EditError::UnsupportedValue)),
            ) => {}
            _ => panic!("unexpected scalar result for {content}"),
        }
    }
}

#[test]
fn visible_batch_cannot_hide_an_oversized_intermediate_form() {
    use crate::project::forms::{FormParseError, MAX_FORM_BYTES};

    let padding = MAX_FORM_BYTES - visible_source("").len();
    let input = visible_source(&"x".repeat(padding));
    let change = request(&input, vec![visible(1, "false"), visible(2, "true")]);
    assert!(matches!(
        plan(&input, &change),
        Err(FormEditError::Parse(FormParseError::TooLarge))
    ));
}

#[test]
fn removal_checks_numeric_element_references() {
    let input = source(
        "<ChildItems><Table name='Rows' id='001'/><Button name='Action' id='2'><AssociatedTableElementId> +1 </AssociatedTableElementId><c:ItemId>1</c:ItemId></Button></ChildItems>",
    );
    let target = FormTarget::Element { id: 1 };
    let error = plan(
        &input,
        &request(
            &input,
            vec![FormOperation::Remove {
                target: target.clone(),
                force: false,
            }],
        ),
    )
    .unwrap_err();
    let FormEditError::References {
        target: referenced,
        paths,
    } = error
    else {
        panic!("expected element references, got {error:?}");
    };
    assert_eq!(referenced, target);
    assert_eq!(paths.len(), 1);
    assert!(paths[0].starts_with("AssociatedTableElementId@"));
}

#[test]
fn removal_requires_explicit_force_for_live_form_references() {
    let input = source(
        "<ChildItems><InputField name='Value' id='1'><DataPath>Value</DataPath></InputField></ChildItems><Attributes><Attribute name='Value' id='1'><Type/></Attribute></Attributes>",
    );
    let target = FormTarget::Attribute {
        name: "Value".into(),
    };
    assert!(matches!(
        plan(
            &input,
            &request(
                &input,
                vec![FormOperation::Remove {
                    target: target.clone(),
                    force: false
                }]
            )
        ),
        Err(FormEditError::References { .. })
    ));
    let (edit, _) = plan(
        &input,
        &request(
            &input,
            vec![FormOperation::Remove {
                target,
                force: true,
            }],
        ),
    )
    .unwrap();
    assert!(!edit.output().contains("<Attribute name="));
    assert!(edit.output().contains("<DataPath>Value</DataPath>"));
}

#[test]
fn removing_properties_cannot_bypass_auxiliary_element_reference_checks() {
    let input = source(
        "<AutoCommandBar name='FormCommandBar' id='-1'/><ChildItems><InputField name='Value' id='1'><Visible>false</Visible><ContextMenu name='Menu' id='2'/><ExtendedTooltip name='Hint' id='3'/></InputField></ChildItems>",
    );
    for (target, key) in [
        (FormTarget::Root {}, "AutoCommandBar"),
        (FormTarget::Element { id: 1 }, "ContextMenu"),
        (FormTarget::Element { id: 1 }, "ExtendedTooltip"),
    ] {
        for operation in [
            FormOperation::RemoveProperty {
                target: target.clone(),
                key: render::key(FORM_NAMESPACE, key),
            },
            FormOperation::SetProperty {
                target,
                property: property(key, ""),
            },
        ] {
            assert!(matches!(
                plan(&input, &request(&input, vec![operation])),
                Err(FormEditError::Invalid {
                    field: "property",
                    reason: "structural_property"
                })
            ));
        }
    }
    let (edit, _) = plan(
        &input,
        &request(
            &input,
            vec![FormOperation::RemoveProperty {
                target: FormTarget::Element { id: 1 },
                key: render::key(FORM_NAMESPACE, "Visible"),
            }],
        ),
    )
    .unwrap();
    assert_eq!(edit.output(), input.replace("<Visible>false</Visible>", ""));
}

#[test]
fn removing_copied_group_keeps_bindings_to_same_named_attributes() {
    let input = source(
        "<ChildItems><UsualGroup name='Group' id='1'><ChildItems><InputField name='Amount' id='2'><DataPath>Amount</DataPath></InputField></ChildItems></UsualGroup></ChildItems><Attributes><Attribute name='Amount' id='1'><Type/></Attribute></Attributes>",
    );
    let (edit, _) = plan(
        &input,
        &request(
            &input,
            vec![
                FormOperation::CopyElement {
                    target: FormTarget::Element { id: 1 },
                    parent: FormTarget::Root {},
                    before: None,
                    name: "GroupCopy".into(),
                },
                FormOperation::Remove {
                    target: FormTarget::Element { id: 1 },
                    force: false,
                },
            ],
        ),
    )
    .unwrap();
    assert!(!edit.output().contains("name='Group'"));
    assert!(edit.output().contains("<DataPath>Amount</DataPath>"));
    assert!(edit.output().contains("<Attribute name='Amount'"));
    let remove_attribute = request(
        edit.output(),
        vec![FormOperation::Remove {
            target: FormTarget::Attribute {
                name: "Amount".into(),
            },
            force: false,
        }],
    );
    assert!(matches!(
        plan(edit.output(), &remove_attribute),
        Err(FormEditError::References { .. })
    ));
}

#[test]
fn removal_resolves_full_attribute_paths_and_command_element_domains() {
    let input = source(
        "<ChildItems><InputField name='Value' id='1'><DataPath>Other.Value</DataPath></InputField><Button name='Run' id='2'><CommandName>Form.Command.Run</CommandName></Button><Button name='Execute' id='3'><CommandName>Form.Command.Run</CommandName></Button></ChildItems><Attributes><Attribute name='Rows' id='1'><Type/><Columns><Column name='Value' id='1'><Type/></Column></Columns></Attribute><Attribute name='Other' id='2'><Type/><Columns><Column name='Value' id='1'><Type/></Column></Columns></Attribute></Attributes><Commands><Command name='Run' id='1'/></Commands>",
    );
    for target in [
        FormTarget::Attribute {
            name: "Rows.Value".into(),
        },
        FormTarget::Element { id: 2 },
    ] {
        assert!(
            plan(
                &input,
                &request(
                    &input,
                    vec![FormOperation::Remove {
                        target,
                        force: false,
                    }],
                ),
            )
            .is_ok()
        );
    }
    for target in [
        FormTarget::Attribute {
            name: "Other.Value".into(),
        },
        FormTarget::Command { name: "Run".into() },
    ] {
        assert!(matches!(
            plan(
                &input,
                &request(
                    &input,
                    vec![FormOperation::Remove {
                        target,
                        force: false,
                    }],
                ),
            ),
            Err(FormEditError::References { .. })
        ));
    }
}

#[test]
fn removal_detects_element_command_sources_and_standard_commands() {
    for binding in [
        "<CommandSource>Item.Rows</CommandSource>",
        "<CommandName>Form.Item.Rows.StandardCommand.Add</CommandName>",
    ] {
        let input = source(&format!(
            "<ChildItems><Table name='Rows' id='1'/><Button name='Action' id='2'>{binding}</Button></ChildItems>"
        ));
        assert!(matches!(
            plan(
                &input,
                &request(
                    &input,
                    vec![FormOperation::Remove {
                        target: FormTarget::Element { id: 1 },
                        force: false,
                    }],
                ),
            ),
            Err(FormEditError::References { .. })
        ));
    }
}

#[test]
fn prepared_input_rejects_stale_snapshot_and_ambiguous_ids_and_extra_fields() {
    let input = empty_form();
    let mut stale = request(&input, Vec::new());
    stale.snapshot = "wrong".into();
    assert!(matches!(
        plan(&input, &stale),
        Err(FormEditError::Edit(EditError::Conflict))
    ));
    let duplicate = source(
        "<ChildItems><InputField name='One' id='1'/><InputField name='Two' id='1'/></ChildItems>",
    );
    assert!(matches!(
        plan(&duplicate, &request(&duplicate, Vec::new())),
        Err(FormEditError::Invalid { .. })
    ));
    assert!(serde_json::from_str::<FormTarget>(r#"{"kind":"root","unexpected":1}"#).is_err());
    assert!(
        serde_json::from_str::<FormTarget>(r#"{"kind":"element","id":1,"unexpected":1}"#).is_err()
    );
    let borrowed = source("<BaseForm/>");
    assert!(matches!(
        plan(&borrowed, &request(&borrowed, Vec::new())),
        Err(FormEditError::Invalid {
            reason: "borrowed_form",
            ..
        })
    ));
}

fn type_property(digits: &str, fraction: &str) -> MetadataProperty {
    let core = "http://v8.1c.ru/8.1/data/core";
    let part = |name: &str, text: &str| MetadataProperty {
        key: render::key(core, name),
        qualifiers: Vec::new(),
        value: MetadataValue::Text(text.into()),
    };
    MetadataProperty {
        key: render::key(FORM_NAMESPACE, "Type"),
        qualifiers: Vec::new(),
        value: MetadataValue::Record(vec![
            MetadataProperty {
                key: render::key(core, "Type"),
                qualifiers: Vec::new(),
                value: MetadataValue::QualifiedText {
                    text: "ignored:decimal".into(),
                    key: PropertyKey {
                        namespace: Some("http://www.w3.org/2001/XMLSchema".into()),
                        name: "decimal".into(),
                    },
                },
            },
            MetadataProperty {
                key: render::key(core, "NumberQualifiers"),
                qualifiers: Vec::new(),
                value: MetadataValue::Record(vec![
                    part("Digits", digits),
                    part("FractionDigits", fraction),
                    part("AllowedSign", "Any"),
                ]),
            },
        ]),
    }
}

#[test]
fn editing_flags_preserves_active_standard_commands() {
    let input = source(
        r#"<ChildItems>
        <Button name="Customize" id="1"><CommandName>Form.StandardCommand.CustomizeForm</CommandName></Button>
        <Table name="Folders" id="2"><ContextMenu name="Menu" id="3"><ChildItems>
        <Button name="Remove" id="4"><CommandName>Delete</CommandName></Button>
        </ChildItems></ContextMenu><ChildItems/></Table>
        <Button name="Create" id="5"><CommandName>Form.Item.Folders.StandardCommand.Create</CommandName></Button>
        <Table name="Items" id="6"><ChildItems/></Table>
        </ChildItems>"#,
    );
    let edit = |target, name| FormOperation::SetProperty {
        target,
        property: property(name, "false"),
    };
    for op in [
        edit(FormTarget::Root {}, "Customizable"),
        edit(FormTarget::Element { id: 2 }, "ChangeRowSet"),
    ] {
        assert!(matches!(
            plan(&input, &request(&input, vec![op])),
            Err(FormEditError::Invalid {
                reason: "used_standard_commands",
                ..
            })
        ));
    }
    let (result, _) = plan(
        &input,
        &request(
            &input,
            vec![edit(FormTarget::Element { id: 6 }, "ChangeRowSet")],
        ),
    )
    .unwrap();
    assert!(
        result
            .output()
            .contains("<ChangeRowSet>false</ChangeRowSet>")
    );
}

#[test]
fn decoration_and_tooltip_do_not_expose_field_read_only() {
    for kind in ["LabelDecoration", "PictureDecoration", "ExtendedTooltip"] {
        let kind = crate::project::forms::ElementKind::from_xml_name(kind).unwrap();
        let fields = crate::project::forms::authoring_properties(kind);
        assert!(fields.iter().all(|field| field.name != "ReadOnly"));
    }
    let field = crate::project::forms::ElementKind::CalendarField;
    assert!(
        crate::project::forms::authoring_properties(field)
            .iter()
            .any(|field| field.name == "ReadOnly")
    );
}

#[test]
fn popup_and_button_group_use_distinct_representation_values() {
    let input = source(
        "<ChildItems><Popup name='More' id='1'><Representation>Picture</Representation></Popup><ButtonGroup name='Commands' id='2'/></ChildItems>",
    );
    let edit = |id, value| {
        plan(
            &input,
            &request(
                &input,
                vec![FormOperation::SetProperty {
                    target: FormTarget::Element { id },
                    property: property("Representation", value),
                }],
            ),
        )
    };
    assert!(edit(1, "Text").is_ok());
    assert!(edit(1, "Compact").is_err());
    assert!(edit(2, "Compact").is_ok());
    assert!(edit(2, "Text").is_err());
}

#[test]
fn button_type_is_an_enum_and_remains_writable_after_an_edit() {
    let input = source(
        "<ChildItems><Button name='Choose' id='1'><Type>UsualButton</Type></Button></ChildItems>",
    );
    let target = FormTarget::Element { id: 1 };
    let (edit, _) = plan(
        &input,
        &request(
            &input,
            vec![FormOperation::SetProperty {
                target: target.clone(),
                property: property("Type", "Hyperlink"),
            }],
        ),
    )
    .unwrap();
    assert!(edit.output().contains("<Type>Hyperlink</Type>"));
    let schema = super::inspect_draft(edit.output(), true).unwrap();
    let button = schema
        .nodes
        .iter()
        .find(|node| node.target == target)
        .unwrap();
    assert!(
        button
            .properties
            .iter()
            .any(|field| field.property.key.name == "Type" && field.writable)
    );
}

#[test]
fn type_descriptions_share_numeric_validation_and_resolve_namespaces_by_identity() {
    let input = empty_form();
    let operation = |property| FormOperation::AddDefinition {
        table: None,
        section: FormDefinitionKind::Attribute,
        parent: None,
        name: "Amount".into(),
        properties: vec![property],
    };
    let (edit, _) = plan(
        &input,
        &request(&input, vec![operation(type_property("12", "2"))]),
    )
    .unwrap();
    assert!(!edit.output().contains("ignored:"));
    assert!(edit.output().contains("xs:decimal"));
    assert!(
        plan(
            &input,
            &request(&input, vec![operation(type_property("0", "0"))])
        )
        .is_ok()
    );
    for (digits, fraction) in [("0", "1"), ("39", "2"), ("5", "6")] {
        assert!(
            plan(
                &input,
                &request(&input, vec![operation(type_property(digits, fraction))])
            )
            .is_err()
        );
    }
    assert!(
        plan(
            &input,
            &request(&input, vec![operation(property("Type", "garbage"))])
        )
        .is_err()
    );
}

// Exercise the XML codec independently of which top-level properties have a semantic editor.
fn render_in_form(property: &MetadataProperty) -> String {
    let input = source("");
    let xml = document::xml(&input).unwrap();
    source(&render::property(property, xml.root_element()).unwrap())
}

#[test]
fn structured_attributes_escape_both_quotes_and_preserve_whitespace() {
    let value = "double\" single' & < >\t\n\r";
    let property = MetadataProperty {
        key: render::key("urn:custom", "Custom"),
        qualifiers: Vec::new(),
        value: MetadataValue::Record(vec![MetadataProperty {
            key: render::key("urn:custom", "Child"),
            qualifiers: vec![(
                PropertyKey {
                    namespace: None,
                    name: "value".into(),
                },
                value.into(),
            )],
            value: MetadataValue::Text(String::new()),
        }]),
    };
    let rendered = render_in_form(&property);
    let xml = document::xml(&rendered).unwrap();
    let child = xml
        .descendants()
        .find(|node| node.has_tag_name(("urn:custom", "Child")))
        .unwrap();
    assert_eq!(child.attribute("value"), Some(value));
}

#[test]
fn structured_values_inherit_the_rendered_namespace_scope() {
    let property = MetadataProperty {
        key: render::key("urn:custom", "Custom"),
        qualifiers: Vec::new(),
        value: MetadataValue::Record(vec![MetadataProperty {
            key: PropertyKey {
                namespace: None,
                name: "Bare".into(),
            },
            qualifiers: Vec::new(),
            value: MetadataValue::Record(vec![
                property("Width", "10"),
                MetadataProperty {
                    key: render::key("urn:nested", "Inner"),
                    qualifiers: Vec::new(),
                    value: MetadataValue::Record(vec![MetadataProperty {
                        key: render::key("urn:nested", "Value"),
                        qualifiers: Vec::new(),
                        value: MetadataValue::Text("nested".into()),
                    }]),
                },
            ]),
        }]),
    };
    let rendered = render_in_form(&property);
    let xml = document::xml(&rendered).unwrap();
    for (name, namespace) in [
        ("Custom", Some("urn:custom")),
        ("Bare", None),
        ("Width", Some(FORM_NAMESPACE)),
        ("Inner", Some("urn:nested")),
        ("Value", Some("urn:nested")),
    ] {
        let node = xml
            .descendants()
            .find(|node| node.is_element() && node.tag_name().name() == name)
            .unwrap();
        assert_eq!(
            node.tag_name()
                .namespace()
                .filter(|namespace| !namespace.is_empty()),
            namespace,
            "{name}"
        );
    }
}

#[test]
fn copy_and_move_preserve_absent_default_namespace_and_destination_child_scope() {
    let input = format!(
        "<f:Form xmlns:f='{FORM_NAMESPACE}'><f:ChildItems><f:InputField name='Value' id='1'><Opaque/></f:InputField><f:UsualGroup name='Target' id='2' xmlns='{FORM_NAMESPACE}'><ChildItems xmlns:f='urn:foreign'/></f:UsualGroup></f:ChildItems></f:Form>"
    );
    for operation in [
        FormOperation::CopyElement {
            target: FormTarget::Element { id: 1 },
            parent: FormTarget::Element { id: 2 },
            before: None,
            name: "Copy".into(),
        },
        FormOperation::MoveElement {
            target: FormTarget::Element { id: 1 },
            parent: FormTarget::Element { id: 2 },
            before: None,
        },
    ] {
        let (edit, _) = plan(&input, &request(&input, vec![operation])).unwrap();
        let xml = document::xml(edit.output()).unwrap();
        let target = document::target(&xml, &FormTarget::Element { id: 2 }).unwrap();
        let field = target
            .descendants()
            .find(|node| node.has_tag_name((FORM_NAMESPACE, "InputField")))
            .unwrap();
        let opaque = field.first_element_child().unwrap();
        assert!(opaque.tag_name().namespace().is_none_or(str::is_empty));
    }
    let (edit, _) = plan(
        &input,
        &request(
            &input,
            vec![FormOperation::AddElement {
                parent: FormTarget::Element { id: 2 },
                before: None,
                element: spec("InputField", "NewValue"),
            }],
        ),
    )
    .unwrap();
    let xml = document::xml(edit.output()).unwrap();
    let new = document::target(&xml, &FormTarget::Element { id: 3 }).unwrap();
    assert!(new.has_tag_name((FORM_NAMESPACE, "InputField")));
}

#[test]
fn numeric_booleans_and_foreign_properties_are_not_element_references() {
    let input = source(
        "<ChildItems><UsualGroup name='Group' id='1'><ChildItems><Button name='Run' id='2'><DefaultItem>1</DefaultItem><DefaultButton>1</DefaultButton><c:ElementId>1</c:ElementId><AssociatedTableElementId>1</AssociatedTableElementId></Button></ChildItems></UsualGroup></ChildItems>",
    );
    let (edit, _) = plan(
        &input,
        &request(
            &input,
            vec![FormOperation::CopyElement {
                target: FormTarget::Element { id: 1 },
                parent: FormTarget::Root {},
                before: None,
                name: "GroupCopy".into(),
            }],
        ),
    )
    .unwrap();
    assert_eq!(
        edit.output()
            .matches("<DefaultItem>1</DefaultItem>")
            .count(),
        2
    );
    assert_eq!(
        edit.output()
            .matches("<DefaultButton>1</DefaultButton>")
            .count(),
        2
    );
    assert_eq!(
        edit.output()
            .matches("<c:ElementId>1</c:ElementId>")
            .count(),
        2
    );
    assert!(
        edit.output()
            .contains("<AssociatedTableElementId>3</AssociatedTableElementId>")
    );

    let input = source(
        "<ChildItems><InputField name='Value' id='1'/><Button name='Run' id='2'><DefaultItem>1</DefaultItem><DefaultButton>1</DefaultButton></Button></ChildItems>",
    );
    assert!(
        plan(
            &input,
            &request(
                &input,
                vec![FormOperation::Remove {
                    target: FormTarget::Element { id: 1 },
                    force: false,
                }]
            )
        )
        .is_ok()
    );
}

#[test]
fn new_definitions_and_events_use_the_destination_container_namespace() {
    let input = format!(
        "<Form xmlns='{FORM_NAMESPACE}' xmlns:f='{FORM_NAMESPACE}'><f:Attributes xmlns='urn:foreign'/><f:Events xmlns='urn:foreign'/></Form>"
    );
    let (edit, _) = plan(
        &input,
        &request(
            &input,
            vec![
                FormOperation::AddDefinition {
                    table: None,
                    section: FormDefinitionKind::Attribute,
                    parent: None,
                    name: "Value".into(),
                    properties: Vec::new(),
                },
                FormOperation::SetEvent {
                    target: FormTarget::Root {},
                    event: "OnOpen".into(),
                    handler: Some("Open".into()),
                    require_existing: false,
                },
            ],
        ),
    )
    .unwrap();
    let xml = document::xml(edit.output()).unwrap();
    for name in ["Attribute", "Type", "Event"] {
        let node = xml
            .descendants()
            .find(|node| node.is_element() && node.tag_name().name() == name)
            .unwrap();
        assert_eq!(node.tag_name().namespace(), Some(FORM_NAMESPACE));
    }
}

#[test]
fn conditional_appearance_roundtrips_typed_values_and_blocks_dangling_element_links() {
    let input = source(
        "<ChildItems><InputField name='AmountField' id='1'/></ChildItems><Attributes><Attribute name='Amount' id='1'/></Attributes>",
    );
    let operation = serde_json::from_value(serde_json::json!({
        "kind":"setConditionalAppearance",
        "rules":[{
            "original":null,"enabled":false,
            "fields":[{"name":"AmountField","enabled":true}],
            "conditions":[{"kind":"group","enabled":true,"group":"OrGroup","items":[
                {"kind":"comparison","enabled":true,"field":"Amount","operator":"Less","operand":{"kind":"number","value":"1.5"}},
                {"kind":"comparison","enabled":false,"field":"Amount","operator":"NotFilled","operand":null}
            ]}],
            "format":[
                {"parameter":"background","enabled":true,"value":{"kind":"color","value":"#FFEEDD"}},
                {"parameter":"font","enabled":true,"value":{"kind":"font","value":{"reference":"sys:DefaultGUIFont","effects":["bold"],"scale":null}}},
                {"parameter":"text","enabled":true,"value":{"kind":"localized","value":[{"language":"ru","content":"< 1,5 & пусто"}]}}
            ]
        }]
    })).unwrap();
    let (changed, _) = plan(&input, &request(&input, vec![operation])).unwrap();
    let output = changed.output();
    assert!(output.starts_with("\u{feff}<?xml version='1.0'?>\r\n"));
    assert!(output.contains("<!--keep exactly-->"));
    let schema = inspect(&form_id(), "Form.xml".into(), output, true).unwrap();
    let rules = schema.conditional_appearance.unwrap().rules;
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0].enabled, Some(false));
    assert_eq!(rules[0].format.as_ref().map(Vec::len), Some(3));
    assert_eq!(rules[0].conditions.as_ref().map(Vec::len), Some(1));
    let (same, _) = plan(
        output,
        &request(
            output,
            vec![FormOperation::SetConditionalAppearance { rules }],
        ),
    )
    .unwrap();
    assert_eq!(same.output(), output);
    for target in [
        FormTarget::Element { id: 1 },
        FormTarget::Attribute {
            name: "Amount".to_owned(),
        },
    ] {
        assert!(matches!(
            plan(
                output,
                &request(
                    output,
                    vec![FormOperation::Remove {
                        target,
                        force: false
                    }]
                )
            ),
            Err(FormEditError::References { .. })
        ));
    }
}

#[test]
fn appearance_edit_preserves_unsupported_filter_and_other_rule_bytes() {
    let unknown = concat!(
        "<s:filter><!--comment--><s:item xsi:type='s:FilterItemComparison'>",
        "<s:left xsi:type='d:Field'>Attr</s:left><s:comparisonType>InList</s:comparisonType>",
        "<s:right xsi:type='c:ValueListType'><c:future/></s:right></s:item></s:filter>"
    );
    let existing =
        format!("<s:item><s:selection/><c:Unknown flag='yes'/>{unknown}<s:appearance/></s:item>");
    let untouched = "<s:item><!--retained--><s:selection/><s:filter/><s:appearance/></s:item>";
    let input = source(&format!(
        "<Attributes><ConditionalAppearance xmlns:s='{}' xmlns:d='{}' xmlns:xsi='{}'>\r\n{existing}<!--gap-->{untouched}\r\n</ConditionalAppearance></Attributes>",
        "http://v8.1c.ru/8.1/data-composition-system/settings",
        "http://v8.1c.ru/8.1/data-composition-system/core",
        "http://www.w3.org/2001/XMLSchema-instance",
    ));
    let mut rules = inspect(&form_id(), "Form.xml".into(), &input, true)
        .unwrap()
        .conditional_appearance
        .unwrap()
        .rules;
    assert_eq!(rules[0].conditions, None);
    rules[0].enabled = Some(false);
    rules[0].format = Some(vec![
        serde_json::from_value(serde_json::json!({
            "parameter":"foreground","enabled":true,"value":{"kind":"color","value":"#FEEC02"}
        }))
        .unwrap(),
    ]);
    rules.swap(0, 1);
    let (edited, _) = plan(
        &input,
        &request(
            &input,
            vec![FormOperation::SetConditionalAppearance {
                rules: rules.clone(),
            }],
        ),
    )
    .unwrap();
    assert!(edited.output().contains(unknown));
    assert!(edited.output().contains(untouched));
    assert!(edited.output().contains("<c:Unknown flag='yes'/>"));
    assert!(edited.output().contains("<!--gap-->"));
    assert!(edited.output().find(untouched).unwrap() < edited.output().find(unknown).unwrap());
    rules[1].conditions = Some(Vec::new());
    assert!(matches!(
        plan(
            &input,
            &request(
                &input,
                vec![FormOperation::SetConditionalAppearance { rules }]
            )
        ),
        Err(FormEditError::Invalid {
            reason: "unsupported_rule_section",
            ..
        })
    ));
}

#[test]
fn conditional_appearance_inserts_missing_sections_in_designer_order() {
    use serde_json::json;

    for existing in ["<s:item/>", "<s:item><s:appearance/></s:item>"] {
        let input = source(&format!(
            "<ChildItems><InputField name='AmountField' id='1'/></ChildItems><Attributes><ConditionalAppearance xmlns:s='http://v8.1c.ru/8.1/data-composition-system/settings'>{existing}</ConditionalAppearance></Attributes>"
        ));
        let operation = serde_json::from_value(json!({
            "kind":"setConditionalAppearance",
            "rules":[{"original":0,"enabled":false,"fields":[{"name":"AmountField","enabled":true}],"conditions":[
                {"kind":"comparison","enabled":true,"field":"Amount","operator":"NotFilled","operand":null}
            ],"format":[{"parameter":"visible","enabled":true,"value":{"kind":"boolean","value":false}}]}]
        })).unwrap();
        let (edit, _) = plan(&input, &request(&input, vec![operation])).unwrap();
        let xml = document::xml(edit.output()).unwrap();
        let rule = xml
            .descendants()
            .find(|node| node.has_tag_name("ConditionalAppearance"))
            .and_then(|node| node.first_element_child())
            .unwrap();
        let sections: Vec<_> = rule
            .children()
            .filter(roxmltree::Node::is_element)
            .map(|node| node.tag_name().name())
            .collect();
        assert_eq!(sections, ["use", "selection", "filter", "appearance"]);
    }
}

#[test]
fn conditional_appearance_rejects_new_rules_with_unknown_formatted_fields() {
    let input = empty_form();
    let operation = serde_json::from_value(serde_json::json!({
        "kind":"setConditionalAppearance",
        "rules":[{"fields":[{"name":"Missing","enabled":true}],"format":[
            {"parameter":"visible","enabled":true,"value":{"kind":"boolean","value":false}}
        ]}]
    }))
    .unwrap();
    assert!(matches!(
        plan(&input, &request(&input, vec![operation])),
        Err(FormEditError::Invalid {
            reason: "invalid_formatted_field",
            ..
        })
    ));
}

#[test]
fn dynamic_list_rules_preserve_other_scopes_and_dcs_settings() {
    let query = "<QueryText>SELECT Amount FROM Document.Test</QueryText>";
    let preferences = "<s:viewMode>QuickAccess</s:viewMode><s:userSettingID>keep</s:userSettingID>";
    let filter = "<s:filter><!--keep exactly--></s:filter>";
    let other = "<Attribute name='Other' id='2'><Type><v8:Type>cfg:DynamicList</v8:Type></Type></Attribute>";
    let settings = "http://v8.1c.ru/8.1/data-composition-system/settings";
    let input = source(&format!(
        r"
        <ChildItems><Table name='List' id='1'><DataPath>Rows</DataPath><ChildItems>
          <InputField name='RowAmount' id='2'><DataPath>Rows.Amount</DataPath></InputField>
        </ChildItems></Table></ChildItems>
        <Attributes xmlns:cfg='http://v8.1c.ru/8.1/data/enterprise/current-config' xmlns:v8='http://v8.1c.ru/8.1/data/core'
            xmlns:xsi='http://www.w3.org/2001/XMLSchema-instance' xmlns:s='{settings}'>
          <Attribute name='Rows' id='1'><Type><v8:Type>cfg:DynamicList</v8:Type></Type>
            <Settings xsi:type='DynamicList'>{query}<ListSettings>{filter}
                <s:conditionalAppearance>{preferences}</s:conditionalAppearance>
            </ListSettings></Settings></Attribute>{other}
        </Attributes>"
    ));
    let rule = serde_json::json!({
        "fields":[{"name":"Amount","enabled":true}],
        "conditions":[{"kind":"comparison","enabled":true,"field":"Amount","operator":"InList",
            "operand":{"kind":"values","value":[
                {"kind":"number","value":"1.5"},
                {"kind":"string","value":"<tag>&"},
                {"kind":"date","value":"2026-11-16T14:20:00"}
            ]}}],
        "format":[{"parameter":"foreground","enabled":true,"value":{"kind":"color","value":"#123456"}}]
    });
    let op = |name: &str, rules| {
        serde_json::from_value(serde_json::json!({
            "kind":"setListConditionalAppearance","attribute":name,"rules":rules
        }))
        .unwrap()
    };
    let (edited, _) = plan(
        &input,
        &request(&input, vec![op("Rows", vec![rule.clone()])]),
    )
    .unwrap();
    let output = edited.output();
    for original in [query, preferences, filter, other] {
        assert!(output.contains(original));
    }
    assert!(output.contains("&lt;tag&gt;&amp;"));
    let schema = inspect(&form_id(), "Form.xml".into(), output, true).unwrap();
    assert_eq!(schema.dynamic_list_appearance[0].fields, ["Amount"]);
    assert_eq!(schema.dynamic_list_appearance[1].attribute, "Other");
    let saved = serde_json::to_value(
        &schema.dynamic_list_appearance[0]
            .appearance
            .as_ref()
            .unwrap()
            .rules,
    )
    .unwrap();
    assert_eq!(saved[0]["conditions"], rule["conditions"]);
    assert_eq!(output.matches("<dcsset:right ").count(), 3);
    let replay =
        serde_json::json!({"kind":"setListConditionalAppearance","attribute":"Rows","rules":saved});
    let (same, _) = plan(
        output,
        &request(output, vec![serde_json::from_value(replay).unwrap()]),
    )
    .unwrap();
    assert_eq!(same.output(), output);
    let (created, _) = plan(output, &request(output, vec![op("Other", vec![rule])])).unwrap();
    assert_eq!(
        inspect(&form_id(), "Form.xml".into(), created.output(), true)
            .unwrap()
            .dynamic_list_appearance[1]
            .appearance
            .as_ref()
            .unwrap()
            .rules
            .len(),
        1
    );
}

#[test]
fn copy_scalar_links_preserve_comments_and_reject_ambiguous_content() {
    for content in ["B<!--after-->", "<![CDATA[B]]>", "B<![CDATA[]]>"] {
        let input = source(&format!(
            "<ChildItems><InputField name='A' id='1'><Element>{content}</Element></InputField><InputField name='B' id='2'/></ChildItems>"
        ));
        let (edit, _) = plan(
            &input,
            &request(
                &input,
                vec![FormOperation::CopyElements {
                    targets: vec![FormTarget::Element { id: 1 }, FormTarget::Element { id: 2 }],
                    parent: FormTarget::Root {},
                    before: None,
                }],
            ),
        )
        .unwrap();
        let xml = document::xml(edit.output()).unwrap();
        let copy = document::target(&xml, &FormTarget::Element { id: 3 }).unwrap();
        let text: String = document::child(copy, "Element")
            .unwrap()
            .children()
            .filter(roxmltree::Node::is_text)
            .filter_map(|node| node.text())
            .collect();
        assert_eq!(text, "B_Copy1", "{content}");
    }
    for content in [
        "B<!--split-->other",
        "B<?keep instruction?>",
        "B<![CDATA[.X]]>",
    ] {
        let input = source(&format!(
            "<ChildItems><InputField name='A' id='1'><Element>{content}</Element></InputField><InputField name='B' id='2'/></ChildItems>"
        ));
        assert!(matches!(
            plan(
                &input,
                &request(
                    &input,
                    vec![FormOperation::CopyElements {
                        targets: vec![FormTarget::Element { id: 1 }, FormTarget::Element { id: 2 }],
                        parent: FormTarget::Root {},
                        before: None,
                    }]
                )
            ),
            Err(FormEditError::Edit(EditError::UnsupportedValue))
        ));
    }
}

#[test]
fn additional_columns_are_addressed_by_table_path_and_keep_other_tables_untouched() {
    let input = source(
        "<Attributes><Attribute name='Object' id='1'><Type/><Columns><Column name='Direct' id='1'><Type/></Column><AdditionalColumns table='Object.First'><Column name='Old' id='1'><Type/></Column></AdditionalColumns></Columns></Attribute></Attributes>",
    );
    let add = |table: &str, name: &str| FormOperation::AddDefinition {
        section: FormDefinitionKind::Attribute,
        table: Some(table.into()),
        parent: Some(FormTarget::Attribute {
            name: "Object".into(),
        }),
        name: name.into(),
        properties: Vec::new(),
    };
    let (edit, ids) = plan(
        &input,
        &request(
            &input,
            vec![add("Object.First", "Type"), add("Object.Second", "Type")],
        ),
    )
    .unwrap();
    assert!(
        edit.output()
            .contains("<Column name='Direct' id='1'><Type/></Column>")
    );
    assert_eq!(
        ids[0].target,
        FormTarget::Attribute {
            name: "Object.First.Type".into()
        }
    );
    assert_eq!(ids[0].id, Some(2));
    assert_eq!(ids[1].id, Some(1));
    let schema = inspect(&form_id(), "Form.xml".into(), edit.output(), true).unwrap();
    assert!(schema.additional_columns);
    assert!(schema.nodes.iter().any(|node| node.target == ids[1].target));
    let output = edit.output();
    let (changed, _) = plan(
        output,
        &request(
            output,
            vec![FormOperation::SetProperty {
                target: ids[1].target.clone(),
                property: property("Title", "Second"),
            }],
        ),
    )
    .unwrap();
    let (removed, _) = plan(
        changed.output(),
        &request(
            changed.output(),
            vec![FormOperation::Remove {
                target: ids[0].target.clone(),
                force: false,
            }],
        ),
    )
    .unwrap();
    assert!(!removed.output().contains("name=\"Type\" id=\"2\""));
    assert!(removed.output().contains("<Title>Second</Title>"));
    assert!(matches!(
        plan(output, &request(output, vec![add("Object.First", "Type")])),
        Err(FormEditError::Collision(_))
    ));
    assert!(plan(output, &request(output, vec![add("Other.Table", "Type")])).is_err());
}

#[test]
fn additional_column_removal_respects_exact_binding_references() {
    let input = source(
        "<ChildItems><InputField name='Field' id='1'><DataPath>Object.Rows.Type</DataPath></InputField></ChildItems><Attributes><Attribute name='Object' id='1'><Type/><Columns><AdditionalColumns table='Object.Rows'><Column name='Type' id='1'><Type/></Column></AdditionalColumns></Columns></Attribute></Attributes>",
    );
    let target = FormTarget::Attribute {
        name: "Object.Rows.Type".into(),
    };
    assert!(matches!(
        plan(
            &input,
            &request(
                &input,
                vec![FormOperation::Remove {
                    target,
                    force: false
                }]
            )
        ),
        Err(FormEditError::References { .. })
    ));
}

#[test]
fn additional_columns_reject_ambiguous_declaration_paths() {
    for columns in [
        "<AdditionalColumns table='Object.Rows'><Column name='Value' id='1'/><Column name='Value' id='2'/></AdditionalColumns>",
        "<AdditionalColumns table='Object.Rows'/><AdditionalColumns table='Object.Rows'/>",
        "<Column name='Rows' id='1'><Columns><Column name='Value' id='1'/></Columns></Column><AdditionalColumns table='Object.Rows'><Column name='Value' id='1'/></AdditionalColumns>",
    ] {
        let input = source(&format!(
            "<Attributes><Attribute name='Object' id='1'><Type/><Columns>{columns}</Columns></Attribute></Attributes>"
        ));
        assert!(inspect(&form_id(), "Form.xml".into(), &input, true).is_err());
    }
}

#[test]
fn replacing_appearance_properties_preserves_local_reference_namespaces() {
    for (name, fragment, prefix, namespace) in [
        (
            "Font",
            "<Font xmlns:s='http://v8.1c.ru/8.1/data/ui/fonts/system' ref='s:DefaultGUIFont' height='10'/>",
            "s",
            "http://v8.1c.ru/8.1/data/ui/fonts/system",
        ),
        (
            "Font",
            "<Font xmlns:sys='urn:wrong' ref='sys:DefaultGUIFont' height='10'/>",
            "sys",
            "http://v8.1c.ru/8.1/data/ui/fonts/system",
        ),
        (
            "TextColor",
            "<TextColor xmlns:web='urn:wrong'>web:Red</TextColor>",
            "web",
            "http://v8.1c.ru/8.1/data/ui/colors/web",
        ),
        (
            "TextColor",
            "<TextColor xmlns:c='http://v8.1c.ru/8.1/data/ui/colors/web'>c:Red</TextColor>",
            "c",
            "http://v8.1c.ru/8.1/data/ui/colors/web",
        ),
    ] {
        let input = source(&format!(
            "<ChildItems><LabelDecoration name='Notice' id='1'>{fragment}</LabelDecoration></ChildItems>"
        ));
        let xml = document::xml(&input).unwrap();
        let original = xml
            .descendants()
            .find(|node| node.has_tag_name(name))
            .unwrap();
        let mut property =
            crate::project::metadata_parser::values::property(original, &mut Vec::new());
        // Force a full property replacement while retaining the source reference.
        if name == "Font" {
            property
                .qualifiers
                .iter_mut()
                .find(|(key, _)| key.name == "height")
                .unwrap()
                .1 = "12".into();
        } else if prefix == "c" {
            property.value = MetadataValue::Text("c:Blue".into());
        } else {
            property.qualifiers.push((
                PropertyKey {
                    namespace: None,
                    name: "custom".into(),
                },
                "value".into(),
            ));
        }
        let (edit, _) = plan(
            &input,
            &request(
                &input,
                vec![FormOperation::SetProperty {
                    target: FormTarget::Element { id: 1 },
                    property,
                }],
            ),
        )
        .unwrap();
        let xml = document::xml(edit.output()).unwrap();
        let edited = xml
            .descendants()
            .find(|node| node.has_tag_name(name))
            .unwrap();
        assert_eq!(
            edited.lookup_namespace_uri(Some(prefix)),
            Some(namespace),
            "{name}"
        );
        if name == "Font" {
            assert_eq!(edited.attribute("ref"), original.attribute("ref"));
            assert_eq!(edited.attribute("height"), Some("12"));
        } else if prefix == "c" {
            assert_eq!(edited.text(), Some("c:Blue"));
        } else {
            assert_eq!(edited.text(), original.text());
        }
    }
}

#[test]
fn scoped_properties_preserve_complete_nodes_and_one_catalog() {
    use super::{FormNodeKind, FormPropertiesSelector, inspect_properties_with_version};
    let input = source(
        "<ChildItems><UsualGroup name='Group' id='1'><ChildItems>\
         <InputField name='Field' id='-2'><Visible>true</Visible>\
         <c:Visible>false</c:Visible><Visible>false</Visible>\
         <Events><Event name='OnChange'>Changed</Event></Events></InputField>\
         <Table name='Table' id='3'/></ChildItems></UsualGroup></ChildItems>\
         <Attributes><Attribute name='Data' id='1'><Columns>\
         <Column name='Value' id='2'><Title>Caption</Title></Column>\
         </Columns></Attribute></Attributes><Commands><Command name='Do' id='1'/>\
         </Commands><Parameters><Parameter name='Parameter' id='1'/></Parameters>",
    );
    for writable in [true, false] {
        let full = inspect(&form_id(), "Form.xml".into(), &input, writable).unwrap();
        for expected in &full.nodes {
            let (scoped, _) = inspect_properties_with_version(
                &form_id(),
                "Form.xml".into(),
                &input,
                writable,
                &FormPropertiesSelector::Target(expected.target.clone()),
            )
            .unwrap();
            assert_eq!(
                serde_json::to_value(scoped.node).unwrap(),
                serde_json::to_value(expected).unwrap()
            );
            assert_eq!(scoped.snapshot, full.snapshot);
            assert_eq!(scoped.writable, full.writable);
            let catalog = full
                .element_kinds
                .iter()
                .find(|kind| kind.kind.xml_name() == scoped.node_kind.as_str())
                .map(|kind| &kind.catalog)
                .or_else(|| {
                    full.definition_kinds
                        .iter()
                        .find(|kind| kind.kind == scoped.node_kind.as_str())
                        .map(|kind| &kind.catalog)
                })
                .unwrap();
            assert_eq!(
                serde_json::to_value(&scoped.catalog).unwrap(),
                serde_json::to_value(catalog).unwrap()
            );
        }
        for kind in FormNodeKind::all() {
            let (scoped, _) = inspect_properties_with_version(
                &form_id(),
                "Form.xml".into(),
                &input,
                writable,
                &FormPropertiesSelector::NodeKind(kind),
            )
            .unwrap();
            assert!(scoped.node.is_none());
            assert_eq!(scoped.node_kind, kind);
        }
    }
}

#[test]
fn scoped_properties_preserve_structural_guards_and_exact_kinds() {
    use super::{FormNodeKind, FormPropertiesSelector, inspect_properties_with_version};
    for input in [
        source(
            "<ChildItems><InputField name='One' id='1'/><InputField name='Two' id='1'/></ChildItems>",
        ),
        source(
            "<Attributes><Attribute name='Data' id='1'/><Attribute name='Data' id='2'/></Attributes>",
        ),
        source("<BaseForm/>"),
    ] {
        let full = inspect(&form_id(), "Form.xml".into(), &input, true).unwrap_err();
        let scoped = inspect_properties_with_version(
            &form_id(),
            "Form.xml".into(),
            &input,
            true,
            &FormPropertiesSelector::NodeKind(FormNodeKind::Element(ElementKind::InputField)),
        )
        .unwrap_err();
        assert!(
            matches!((full, scoped), (FormEditError::Invalid { field, reason }, FormEditError::Invalid { field: other, reason: cause }) if field == other && reason == cause)
        );
    }
    for kind in FormNodeKind::all() {
        assert_eq!(kind.as_str().parse::<FormNodeKind>().unwrap(), kind);
        assert_eq!(
            serde_json::from_value::<FormNodeKind>(serde_json::to_value(kind).unwrap()).unwrap(),
            kind
        );
    }
    assert!("inputField".parse::<FormNodeKind>().is_err());
    assert!("Unknown".parse::<FormNodeKind>().is_err());
    let input = source("");
    assert!(matches!(
        inspect_properties_with_version(
            &form_id(),
            "Form.xml".into(),
            &input,
            true,
            &FormPropertiesSelector::Target(FormTarget::Element { id: 0 }),
        ),
        Err(FormEditError::MissingTarget(_))
    ));
}

#[test]
fn authoring_structure_checks_match_document_parser_diagnostics() {
    use crate::project::forms::{FormIssue, authoring_structure};
    for body in [
        "",
        "<ChildItems><InputField name='One' id='1'/><InputField name='Two' id='1'/></ChildItems>",
        "<ChildItems><InputField name='One'/></ChildItems>",
        "<ChildItems/><ChildItems/>",
        "<Attributes/><Attributes/>",
        "<Commands/><Commands/>",
        "<Parameters/><Parameters/>",
        "<ChildItems><c:Unknown id='1'><ChildItems><InputField name='Nested' id='1'/></ChildItems></c:Unknown></ChildItems>",
        "<ChildItems><Table name='Table' id='1'><ContextMenu name='Menu' id='1'/></Table></ChildItems>",
        "<BaseForm/>",
        "<BaseForm><ChildItems><InputField name='Base' id='1'/></ChildItems></BaseForm>",
        "<c:ChildItems><InputField name='Ignored'/></c:ChildItems>",
        "<Unknown><InputField name='Ignored'/></Unknown>",
    ] {
        let input = source(body);
        let parsed = parse("authoring", input.clone()).unwrap();
        let xml = crate::project::forms::parse_payload(&input).unwrap();
        let (ambiguous, borrowed) = authoring_structure(&xml).unwrap();
        assert_eq!(
            ambiguous,
            parsed.diagnostics.iter().any(|diagnostic| matches!(
                diagnostic.issue,
                FormIssue::InvalidIdentity
                    | FormIssue::DuplicateIdentity
                    | FormIssue::RepeatedSection
            )),
            "{body}"
        );
        assert_eq!(borrowed, parsed.base.is_some(), "{body}");
    }
}

#[test]
fn scoped_properties_reject_foreign_or_misclassified_element_targets() {
    use super::{FormPropertiesSelector, inspect_properties_with_version};
    for child in [
        "<c:InputField name='Foreign' id='7'/>",
        "<Attribute name='WrongCategory' id='7'/>",
        "<Column name='WrongCategory' id='7'/>",
        "<Command name='WrongCategory' id='7'/>",
        "<Parameter name='WrongCategory' id='7'/>",
        "<Form name='WrongRoot' id='7'/>",
    ] {
        let input = source(&format!("<ChildItems>{child}</ChildItems>"));
        // Existing full inspection continues to represent these unknown XML nodes.
        assert!(inspect(&form_id(), "Form.xml".into(), &input, true).is_ok());
        assert!(
            matches!(
                inspect_properties_with_version(
                    &form_id(),
                    "Form.xml".into(),
                    &input,
                    true,
                    &FormPropertiesSelector::Target(FormTarget::Element { id: 7 }),
                ),
                Err(FormEditError::Invalid {
                    field: "target",
                    reason: "unsupported_kind"
                })
            ),
            "{child}"
        );
    }
    let input = source("").replacen("<Form xmlns=", "<Form id='7' xmlns=", 1);
    assert!(matches!(
        inspect_properties_with_version(
            &form_id(),
            "Form.xml".into(),
            &input,
            true,
            &FormPropertiesSelector::Target(FormTarget::Element { id: 7 }),
        ),
        Err(FormEditError::Invalid {
            field: "target",
            reason: "unsupported_kind"
        })
    ));
    assert!(
        inspect_properties_with_version(
            &form_id(),
            "Form.xml".into(),
            &input,
            true,
            &FormPropertiesSelector::Target(FormTarget::Root {}),
        )
        .is_ok()
    );
}
