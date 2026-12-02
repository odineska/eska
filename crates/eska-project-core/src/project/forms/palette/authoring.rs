//! Authoring reads the same property vocabulary as the native inspector.

use super::{
    ElementKind, PaletteDefinition, PaletteEditor, PlatformPropertyValue, SettingSource, button,
    checkbox, command, common, display_field, input_field, pages, root_form, table,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AuthoringSource {
    Property,
    Qualifier,
    Name,
    Kind,
    Event,
}

#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthoringProperty {
    pub id: &'static str,
    pub name: &'static str,
    pub source: AuthoringSource,
    pub editor: PaletteEditor,
    pub default: PlatformPropertyValue,
    pub values: Vec<&'static str>,
    pub category: super::PaletteCategory,
    #[serde(skip)]
    pub enum_captions: &'static [(&'static str, &'static str)],
}

/// Includes conditional settings so clients may build a new element before it has a binding.
/// Applicability remains context dependent; existing undeclared defaults are never written eagerly.
#[must_use]
pub fn authoring_properties(kind: ElementKind) -> Vec<AuthoringProperty> {
    let definitions = definitions(kind);
    let mut output = Vec::new();
    for definition in definitions {
        let (source, name) = match definition.source {
            SettingSource::Property(name) => (AuthoringSource::Property, name),
            SettingSource::Attribute(name) => (AuthoringSource::Qualifier, name),
            SettingSource::Name => (AuthoringSource::Name, "name"),
            SettingSource::Kind => (AuthoringSource::Kind, "Type"),
            SettingSource::Event => (AuthoringSource::Event, definition.id),
            SettingSource::Unmapped => continue,
        };
        if output
            .iter()
            .any(|value: &AuthoringProperty| value.name == name && value.source == source)
        {
            continue;
        }
        let (editor, enum_captions) = authoring_editor(definition, name);
        let mut values: Vec<_> = enum_captions.iter().map(|(token, _)| *token).collect();
        if name == "CommandSet" && matches!(kind, ElementKind::Form | ElementKind::Table) {
            values = if kind == ElementKind::Form {
                vec![
                    "Abort",
                    "Cancel",
                    "Close",
                    "CustomizeForm",
                    "Help",
                    "Ignore",
                    "No",
                    "RestoreValues",
                    "Retry",
                    "SaveValues",
                    "Yes",
                ]
            } else {
                vec![
                    "Add",
                    "Change",
                    "CheckAll",
                    "Copy",
                    "CopyToClipboard",
                    "Delete",
                    "EndEdit",
                    "MoveDown",
                    "MoveUp",
                    "SelectAll",
                    "ShowMultipleSelection",
                    "ShowRowRearrangement",
                    "SortListAsc",
                    "SortListDesc",
                    "UncheckAll",
                ]
            };
        }
        if matches!(
            definition.absent,
            PlatformPropertyValue::Auto | PlatformPropertyValue::AutoStretch
        ) && !values.is_empty()
            && !values.contains(&"Auto")
        {
            values.push("Auto");
        }
        let default = match definition.absent {
            PlatformPropertyValue::Choice(caption) => definition
                .enum_captions
                .iter()
                .find(|(_, key)| *key == caption)
                .map_or(definition.absent, |(token, _)| {
                    PlatformPropertyValue::Choice(token)
                }),
            value => value,
        };
        output.push(AuthoringProperty {
            id: definition.id,
            name,
            source,
            editor,
            default,
            values,
            category: definition.category,
            enum_captions,
        });
    }
    output
}

/// XML authoring includes serialized choices even when the native palette hides them by context.
fn authoring_editor(
    definition: &PaletteDefinition,
    name: &str,
) -> (PaletteEditor, &'static [(&'static str, &'static str)]) {
    let captions: &'static [(&'static str, &'static str)] = match name {
        "Group" if definition.enum_captions == common::GROUPING => &[
            ("Vertical", "vertical"),
            ("Horizontal", "horizontal"),
            ("HorizontalIfPossible", "horizontalIfPossible"),
            ("AlwaysHorizontal", "alwaysHorizontal"),
        ],
        "TitleLocation" => &[
            ("Left", "left"),
            ("Right", "right"),
            ("Top", "top"),
            ("Bottom", "bottom"),
            ("None", "none"),
        ],
        "EditMode" => &[("Directly", "directly"), ("EnterOnInput", "enterOnInput")],
        "LocationInCommandBar" => &[
            ("InCommandBar", "inCommandBar"),
            ("InAdditionalSubmenu", "inAdditionalSubmenu"),
            (
                "InCommandBarAndInAdditionalSubmenu",
                "inCommandBarAndInAdditionalSubmenu",
            ),
        ],
        _ => definition.enum_captions,
    };
    let editor = if matches!(name, "Format" | "EditFormat") {
        PaletteEditor::Localized
    } else {
        definition.editor
    };
    (editor, captions)
}

fn definitions(kind: ElementKind) -> Vec<&'static PaletteDefinition> {
    match kind {
        ElementKind::Form => root_form::authoring(),
        ElementKind::InputField => input_field::authoring(),
        ElementKind::CheckBoxField => checkbox::authoring(),
        ElementKind::LabelField | ElementKind::PictureField => display_field::authoring(),
        ElementKind::Button => button::authoring(),
        ElementKind::Table | ElementKind::ColumnGroup => {
            table::authoring(kind == ElementKind::Table)
        }
        ElementKind::Page | ElementKind::Pages => pages::definitions(kind == ElementKind::Pages)
            .map(|(row, _)| row)
            .collect(),
        ElementKind::UsualGroup => super::USUAL_GROUP.iter().collect(),
        ElementKind::LabelDecoration => LABEL_DECORATION.iter().collect(),
        ElementKind::ContextMenu => super::CONTEXT_MENU.iter().collect(),
        ElementKind::CommandBar
        | ElementKind::AutoCommandBar
        | ElementKind::ButtonGroup
        | ElementKind::Popup
        | ElementKind::SearchControlAddition
        | ElementKind::SearchStringAddition
        | ElementKind::ViewStatusAddition => command::authoring(kind),
        _ => {
            let mut fields = vec![
                &common::NAME,
                &common::TITLE,
                &common::VISIBLE,
                &common::ENABLED,
                &common::TOOLTIP,
                &common::WIDTH,
            ];
            if kind.family() == crate::project::forms::ElementFamily::Field {
                fields.push(&common::READ_ONLY);
            }
            fields
        }
    }
}

const LABEL_DECORATION: &[PaletteDefinition] = &[
    common::NAME,
    common::TITLE,
    common::VISIBLE,
    common::USER_VISIBILITY,
    common::ENABLED,
    common::TOOLTIP,
    common::WIDTH,
    PaletteDefinition::new(
        "TextColor",
        super::PaletteCategory::Appearance,
        PaletteEditor::Color,
        PlatformPropertyValue::Auto,
    ),
    PaletteDefinition::new(
        "Font",
        super::PaletteCategory::Appearance,
        PaletteEditor::Font,
        PlatformPropertyValue::Auto,
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serialized_form_choices_can_be_authored_before_binding() {
        for (kind, name, value) in [
            (ElementKind::UsualGroup, "Group", "Horizontal"),
            (ElementKind::InputField, "TitleLocation", "None"),
            (ElementKind::CheckBoxField, "TitleLocation", "Right"),
            (ElementKind::InputField, "EditMode", "EnterOnInput"),
            (ElementKind::InputField, "EditMode", "Directly"),
            (
                ElementKind::Button,
                "LocationInCommandBar",
                "InAdditionalSubmenu",
            ),
            (
                ElementKind::Button,
                "LocationInCommandBar",
                "InCommandBarAndInAdditionalSubmenu",
            ),
        ] {
            let fields = authoring_properties(kind);
            let field = fields.iter().find(|field| field.name == name).unwrap();
            assert!(field.values.contains(&value), "{kind:?}.{name}");
        }
        let fields = authoring_properties(ElementKind::InputField);
        for name in ["Format", "EditFormat"] {
            assert!(matches!(
                fields
                    .iter()
                    .find(|field| field.name == name)
                    .unwrap()
                    .editor,
                PaletteEditor::Localized
            ));
        }
    }

    #[test]
    fn table_file_drag_mode_exposes_serialized_choices_and_round_trips() {
        use crate::project::{
            forms::FORM_NAMESPACE,
            metadata_edit::snapshot,
            metadata_form_edit::{FormEditRequest, FormOperation, FormTarget, plan},
            metadata_model::{MetadataProperty, MetadataValue, ObjectId, PropertyKey},
        };

        let fields = authoring_properties(ElementKind::Table);
        let field = fields
            .iter()
            .find(|field| field.name == "FileDragMode")
            .unwrap();
        assert_eq!(field.values, ["AsFile", "AsFileReference"]);
        assert!(matches!(
            field.default,
            PlatformPropertyValue::Choice("AsFileReference")
        ));
        let form = ObjectId::from_parts(None, "CommonForm", "Files");
        let input = format!(
            "<Form xmlns='{FORM_NAMESPACE}'><ChildItems><Table name='Files' id='1'><EnableDrag>true</EnableDrag><FileDragMode>AsFile</FileDragMode></Table></ChildItems></Form>"
        );
        let key = PropertyKey {
            namespace: Some(FORM_NAMESPACE.into()),
            name: "FileDragMode".into(),
        };
        for &value in &field.values {
            let (edit, _) = plan(
                &input,
                &FormEditRequest {
                    form: form.clone(),
                    snapshot: snapshot(&input),
                    operations: vec![FormOperation::SetProperty {
                        target: FormTarget::Element { id: 1 },
                        property: MetadataProperty {
                            key: key.clone(),
                            qualifiers: Vec::new(),
                            value: MetadataValue::Text(value.into()),
                        },
                    }],
                },
            )
            .unwrap();
            assert!(
                edit.output()
                    .contains(&format!("<FileDragMode>{value}</FileDragMode>"))
            );
        }
        let (edit, _) = plan(
            &input,
            &FormEditRequest {
                form,
                snapshot: snapshot(&input),
                operations: vec![FormOperation::RemoveProperty {
                    target: FormTarget::Element { id: 1 },
                    key,
                }],
            },
        )
        .unwrap();
        assert!(!edit.output().contains("FileDragMode"));
        assert!(edit.output().contains("<EnableDrag>true</EnableDrag>"));
    }

    #[test]
    fn label_decoration_can_recreate_style_and_initial_visibility() {
        let fields = authoring_properties(ElementKind::LabelDecoration);
        for name in ["Font", "TextColor", "UserVisible"] {
            assert!(fields.iter().any(|field| field.name == name));
        }
    }

    #[test]
    fn new_form_properties_round_trip_through_the_form_planner() {
        use crate::project::{
            forms::FORM_NAMESPACE,
            metadata_edit::snapshot,
            metadata_form_edit::{FormEditRequest, FormOperation, FormTarget, inspect, plan},
            metadata_model::{
                LocalizedText, MetadataProperty, MetadataValue, ObjectId, PropertyKey,
            },
        };
        let form = ObjectId::from_parts(None, "CommonForm", "Authoring");
        let input = format!(
            "<Form xmlns='{FORM_NAMESPACE}'><ChildItems><UsualGroup name='Group' id='1'/><InputField name='Value' id='2'/><CheckBoxField name='Flag' id='3'/><LabelDecoration name='Notice' id='4'/></ChildItems><Commands><Command name='Change' id='1'/></Commands></Form>"
        );
        let text = |namespace: &str, name: &str, text: &str| MetadataProperty {
            key: PropertyKey {
                namespace: Some(namespace.into()),
                name: name.into(),
            },
            qualifiers: Vec::new(),
            value: MetadataValue::Text(text.into()),
        };
        let element = |id, name: &str, value: &str| FormOperation::SetProperty {
            target: FormTarget::Element { id },
            property: text(FORM_NAMESPACE, name, value),
        };
        let readable = "http://v8.1c.ru/8.3/xcf/readable";
        let mut visible = text(FORM_NAMESPACE, "UserVisible", "");
        visible.value = MetadataValue::Record(vec![text(readable, "Common", "false")]);
        let mut picture = text(FORM_NAMESPACE, "Picture", "");
        picture.value = MetadataValue::Record(vec![
            text(readable, "Ref", "StdPicture.Change"),
            text(readable, "LoadTransparent", "true"),
        ]);
        let mut format = text(FORM_NAMESPACE, "Format", "");
        format.value = MetadataValue::Localized(vec![LocalizedText {
            language: "ru".into(),
            content: "ЧН=0".into(),
        }]);
        let operations = vec![
            element(1, "Group", "Horizontal"),
            element(2, "TitleLocation", "None"),
            element(2, "EditMode", "EnterOnInput"),
            element(3, "TitleLocation", "Right"),
            element(4, "TextColor", "web:LightSlateGray"),
            FormOperation::SetProperty {
                target: FormTarget::Element { id: 2 },
                property: format,
            },
            FormOperation::SetProperty {
                target: FormTarget::Element { id: 4 },
                property: visible,
            },
            FormOperation::SetProperty {
                target: FormTarget::Command {
                    name: "Change".into(),
                },
                property: picture,
            },
        ];
        let (edit, _) = plan(
            &input,
            &FormEditRequest {
                form: form.clone(),
                snapshot: snapshot(&input),
                operations,
            },
        )
        .unwrap();
        let output = edit.output();
        let schema = inspect(&form, "Form.xml".into(), output, true).unwrap();
        assert!(output.contains("<Group>Horizontal</Group>"));
        assert!(output.contains("ЧН=0"));
        for (target, property) in [
            (FormTarget::Element { id: 4 }, "UserVisible"),
            (
                FormTarget::Command {
                    name: "Change".into(),
                },
                "Picture",
            ),
        ] {
            let node = schema
                .nodes
                .iter()
                .find(|node| node.target == target)
                .unwrap();
            let field = node
                .properties
                .iter()
                .find(|field| field.property.key.name == property)
                .unwrap();
            assert!(field.writable);
            assert!(matches!(field.property.value, MetadataValue::Record(_)));
        }
    }
}
