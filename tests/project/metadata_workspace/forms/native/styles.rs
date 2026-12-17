use super::*;
use eska_project_core::project::forms::FormPreviewInput;

fn style_inputs() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/forms/native-style-composition")
}

fn style_matrix() -> Value {
    serde_json::from_str(&fs::read_to_string(style_inputs().join("metrics.json")).unwrap()).unwrap()
}

fn style_project<'a>(
    workspace: &'a mut MetadataWorkspace,
    member: &str,
) -> &'a mut crate::backend::project::metadata_workspace::ProjectSession {
    workspace
        .project_mut(&ProjectScope::Member(
            crate::backend::project::ProjectName::parse(member.into()).unwrap(),
        ))
        .unwrap()
}

fn setup_style(case: &Value) -> (TestDir, MetadataWorkspace, NodeId) {
    let directory = TestDir::new();
    for member in ["base", "first", "second"] {
        let root = directory.0.join(member);
        copy(&style_inputs().join(member), &root.join("src"));
        let kind = if member == "base" {
            "configuration"
        } else {
            "extension"
        };
        fs::write(
            root.join("eska.toml"),
            format!("[project]\nname='{member}'\ntype='{kind}'\n"),
        )
        .unwrap();
    }
    for input in case["inputs"].as_array().unwrap() {
        fs::copy(
            style_inputs().join(input["input"].as_str().unwrap()),
            directory
                .0
                .join(input["member"].as_str().unwrap())
                .join("src")
                .join(input["output"].as_str().unwrap()),
        )
        .unwrap();
    }
    let extensions = case["activeExtensions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|name| format!("{{path='{}'}}", name.as_str().unwrap()))
        .collect::<Vec<_>>()
        .join(",");
    fs::write(directory.0.join("eska.toml"), format!("[workspace]\n[workspace.members.native]\nconfiguration='base'\nextensions=[{extensions}]\n")).unwrap();
    let mut workspace = MetadataWorkspace::open(&directory.0, &[], true).unwrap();
    let project = style_project(&mut workspace, case["selectedMember"].as_str().unwrap());
    let node = project
        .reveal_source(Path::new(case["payload"].as_str().unwrap()))
        .unwrap()
        .unwrap()
        .ancestry
        .last()
        .unwrap()
        .clone();
    (directory, workspace, node)
}

fn assert_style(case: &Value, preview: &FormPreview) {
    let label = case["id"].as_str().unwrap();
    assert!(
        preview.form.diagnostics.is_empty(),
        "{label}: {:?}",
        preview.form.diagnostics
    );
    assert!(
        preview.presentation.diagnostics.is_empty(),
        "{label}: {:?}",
        preview.presentation.diagnostics
    );
    let presentation = |name| {
        let identity = &named(&preview.form.root, name).unwrap().identity;
        preview
            .presentation
            .elements
            .iter()
            .find(|item| &item.identity == identity)
            .unwrap()
    };
    let caption = presentation("Caption");
    for name in ["Caption", "B"] {
        let actual = presentation(name);
        let expected = &case["expected"]["font"];
        assert_eq!(
            actual.font.points,
            expected["points"].as_f64().unwrap(),
            "{label}: {name}"
        );
        assert_eq!(
            u64::from(actual.font.weight),
            expected["weight"].as_u64().unwrap(),
            "{label}: {name}"
        );
        assert_eq!(
            actual.font.italic,
            expected["italic"].as_bool().unwrap(),
            "{label}: {name}"
        );
        assert_eq!(
            actual.font.underline,
            expected["underline"].as_bool().unwrap(),
            "{label}: {name}"
        );
    }
    for name in ["Caption", "A"] {
        assert_eq!(
            serde_json::to_value(&presentation(name).foreground).unwrap(),
            case["expected"]["color"],
            "{label}: {name}"
        );
    }
    assert_eq!(
        serde_json::to_value(&presentation("C").foreground).unwrap(),
        case["expected"]["explicitColor"],
        "{label}"
    );
    let origin = &case["expected"]["fontOrigin"];
    let input = preview
        .dependencies
        .iter()
        .find(|input| {
            input.member.as_deref() == origin["member"].as_str()
                && input.path == Path::new(origin["path"].as_str().unwrap())
        })
        .unwrap();
    assert!(
        caption
            .font
            .origins
            .iter()
            .any(|origin| origin.source == input.id),
        "{label}: font provenance"
    );
}

#[test]
fn native_style_composition_matches_static_client_observations_without_writes() {
    for case in style_matrix()["cases"].as_array().unwrap() {
        let (directory, mut workspace, node) = setup_style(case);
        let before = bytes(&directory.0);
        let project = style_project(&mut workspace, case["selectedMember"].as_str().unwrap());
        let preview = project
            .form_preview(&node, Some("native"), FormPreviewInput::default(), None)
            .unwrap();
        assert_style(case, &preview);
        assert_eq!(bytes(&directory.0), before);
    }
}

#[test]
fn native_style_catalog_uses_selected_application_and_inherits_adopted_types() {
    for case in style_matrix()["cases"].as_array().unwrap() {
        let (directory, mut workspace, node) = setup_style(case);
        let before = bytes(&directory.0);
        let project = style_project(&mut workspace, case["selectedMember"].as_str().unwrap());
        let NodeId::Object(form) = node else {
            panic!("expected a form object")
        };
        let items = serde_json::to_value(
            project
                .form_style_items(&form, Some("native"), None)
                .unwrap(),
        )
        .unwrap();
        let first_owns_styles = case["activeExtensions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|name| name == "first")
            && !case["inputs"]
                .as_array()
                .unwrap()
                .iter()
                .any(|input| input["input"] == "variants/FirstInitialConfiguration.xml");
        let mut expected = Vec::new();
        if first_owns_styles {
            expected.extend([
                serde_json::json!({"name":"F_ProbeColor", "kind":"color"}),
                serde_json::json!({"name":"F_ProbeFont", "kind":"font"}),
            ]);
        }
        expected.extend([
            serde_json::json!({"name":"ProbeColor", "kind":"color"}),
            serde_json::json!({"name":"ProbeFont", "kind":"font"}),
        ]);
        assert!(
            items
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["color"] == case["expected"]["color"]),
            "case {}: catalog matches selected style",
            case["id"]
        );
        let mut declarations = items;
        for item in declarations.as_array_mut().unwrap() {
            item.as_object_mut().unwrap().remove("color");
        }
        assert_eq!(declarations, Value::Array(expected), "case {}", case["id"]);
        assert!(
            project
                .form_style_items(&form, Some("missing"), None)
                .is_err()
        );
        assert_eq!(bytes(&directory.0), before);
    }
}

#[test]
fn native_style_catalog_retains_declarations_when_selected_style_payload_is_invalid() {
    let matrix = style_matrix();
    let case = matrix["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["id"] == "styles-base-only")
        .unwrap();
    let (directory, mut workspace, node) = setup_style(case);
    fs::write(
        directory
            .0
            .join("base/src/Styles/ProbeStyleValues/Ext/Style.xml"),
        "<broken",
    )
    .unwrap();
    let NodeId::Object(form) = node else {
        panic!("expected a form object")
    };
    let items = serde_json::to_value(
        style_project(&mut workspace, "base")
            .form_style_items(&form, Some("native"), None)
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        items,
        serde_json::json!([
            {"name":"ProbeColor", "kind":"color", "color":{"kind":"web","value":"DarkOrange"}},
            {"name":"ProbeFont", "kind":"font"},
        ])
    );
}

#[test]
fn native_style_inherited_default_loads_extension_values_without_redeclaring_default_style() {
    let matrix = style_matrix();
    let case = matrix["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["id"] == "styles-inherited-own-items")
        .unwrap();
    let (directory, mut workspace, node) = setup_style(case);
    let before = bytes(&directory.0);
    let project = style_project(&mut workspace, "first");
    let preview = project
        .form_preview(&node, Some("native"), FormPreviewInput::default(), None)
        .unwrap();
    assert!(
        preview
            .dependencies
            .iter()
            .any(|input| input.member.as_deref() == Some("first")
                && input.path == Path::new("Styles/ProbeStyleValues/Ext/Style.xml")),
        "inherited style extension payload must be a dependency"
    );
    assert_style(case, &preview);
    assert_eq!(bytes(&directory.0), before);
}

#[test]
fn native_style_dirty_selection_preserves_defining_layer_and_element_identity() {
    let matrix = style_matrix();
    let case = matrix["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["id"] == "styles-adopted-base-items")
        .unwrap();
    let fallback = matrix["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["id"] == "styles-active-base-items")
        .unwrap();
    let updated = matrix["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["id"] == "styles-base-updated")
        .unwrap();
    let (directory, mut workspace, node) = setup_style(case);
    let before = bytes(&directory.0);
    let project = style_project(&mut workspace, "base");
    let preview = project
        .form_preview(&node, Some("native"), FormPreviewInput::default(), None)
        .unwrap();
    assert_style(case, &preview);
    let configuration = preview
        .dependencies
        .iter()
        .find(|input| {
            input.member.as_deref() == Some("first") && input.path == Path::new("Configuration.xml")
        })
        .unwrap();
    let original = fs::read_to_string(configuration.root.join(&configuration.path)).unwrap();
    let selected = FormOverlay {
        source: configuration.id.clone(),
        text: original.replace("Style.ProbeStyleValues", "Style.F_ReportStyle"),
        version: "1".into(),
    };
    assert_ne!(selected.text, original);
    let changed = project
        .form_preview(
            &node,
            Some("native"),
            FormPreviewInput {
                overlays: std::slice::from_ref(&selected),
                previous: &preview.dependencies,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    assert_style(fallback, &changed);
    assert_eq!(changed.form.root.identity, preview.form.root.identity);
    let base_style = changed
        .dependencies
        .iter()
        .find(|input| {
            input.member.as_deref() == Some("base")
                && input.path == Path::new("Styles/ProbeStyleValues/Ext/Style.xml")
        })
        .unwrap();
    let style = FormOverlay {
        source: base_style.id.clone(),
        text: fs::read_to_string(style_inputs().join("variants/BaseUpdatedStyle.xml")).unwrap(),
        version: "2".into(),
    };
    let changed_again = project
        .form_preview(
            &node,
            Some("native"),
            FormPreviewInput {
                overlays: &[selected, style.clone()],
                previous: &changed.dependencies,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    assert_style(fallback, &changed_again);
    let restored = FormOverlay {
        source: configuration.id.clone(),
        text: original,
        version: "3".into(),
    };
    let recovered = project
        .form_preview(
            &node,
            Some("native"),
            FormPreviewInput {
                overlays: &[restored, style],
                previous: &changed_again.dependencies,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    assert_style(updated, &recovered);
    assert_eq!(recovered.form.root.identity, preview.form.root.identity);
    assert_eq!(bytes(&directory.0), before);
}

#[test]
fn style_reference_cycle_across_layers_is_bounded_and_keeps_sources_unchanged() {
    let matrix = style_matrix();
    let case = matrix["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["id"] == "styles-owned-items")
        .unwrap();
    let (directory, mut workspace, node) = setup_style(case);
    fs::copy(
        style_inputs().join("variants/BaseNoStyleConfiguration.xml"),
        directory.0.join("base/src/Configuration.xml"),
    )
    .unwrap();
    for (path, target) in [
        ("base/src/StyleItems/ProbeFont.xml", "F_ProbeFont"),
        ("first/src/StyleItems/F_ProbeFont.xml", "ProbeFont"),
    ] {
        let path = directory.0.join(path);
        let mut text = fs::read_to_string(&path).unwrap();
        let range = roxmltree::Document::parse(&text)
            .unwrap()
            .descendants()
            .find(|node| node.has_tag_name(("http://v8.1c.ru/8.3/MDClasses", "Value")))
            .unwrap()
            .range();
        text.replace_range(
            range,
            &format!("<Value xsi:type=\"v8ui:Font\" ref=\"style:{target}\"/>"),
        );
        fs::write(path, text).unwrap();
    }
    let before = bytes(&directory.0);
    let project = style_project(&mut workspace, "first");
    let preview = project
        .form_preview(&node, Some("native"), FormPreviewInput::default(), None)
        .unwrap();
    assert!(
        preview
            .presentation
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "style_cycle")
    );
    assert!(preview.dependencies.len() < 32);
    assert_eq!(
        preview
            .dependencies
            .iter()
            .map(|input| &input.id)
            .collect::<BTreeSet<_>>()
            .len(),
        preview.dependencies.len()
    );
    assert_eq!(bytes(&directory.0), before);
}

#[test]
fn native_style_own_rgb_updates_only_fallback_and_preserves_active_override() {
    use eska_project_core::project::{
        metadata_edit::{PropertyChange, ScalarSchema, TextDomain},
        metadata_model::ObjectId,
    };
    let source_bytes = |path: &Path| {
        let mut snapshot = bytes(path);
        // The descriptor writer keeps its project-wide lease outside Designer sources.
        snapshot.remove(Path::new("first/.eska/metadata/write.lock"));
        snapshot
    };
    let matrix = style_matrix();
    for (case_id, visible_change) in [
        ("styles-owned-items", true),
        ("styles-active-own-items", false),
    ] {
        let case = matrix["cases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|case| case["id"] == case_id)
            .unwrap();
        let (directory, mut workspace, node) = setup_style(case);
        let before = source_bytes(&directory.0);
        let project = style_project(&mut workspace, "first");
        let id = serde_json::from_value::<ObjectId>("style-item:F_ProbeColor".into()).unwrap();
        let state = project.property_editing(&id).unwrap();
        assert!(state.writable);
        let field = state
            .properties
            .fields
            .iter()
            .find(|field| {
                matches!(
                    field.schema,
                    ScalarSchema::Text {
                        domain: Some(TextDomain::StyleRgb)
                    }
                )
            })
            .unwrap();
        assert_eq!(field.value, "#008800");
        assert_non_rgb_style_item_boundaries(project);
        assert!(
            project
                .preview_property(
                    &id,
                    &state.properties.snapshot,
                    None,
                    &field.path,
                    &PropertyChange::Text {
                        value: "web:DarkOrange".into()
                    }
                )
                .is_err()
        );
        let change = PropertyChange::Text {
            value: "#007700".into(),
        };
        project
            .preview_property(&id, &state.properties.snapshot, None, &field.path, &change)
            .unwrap();
        assert_eq!(source_bytes(&directory.0), before);
        project
            .update_property(&id, &state.properties.snapshot, None, &field.path, &change)
            .unwrap();

        let path = PathBuf::from("first/src/StyleItems/F_ProbeColor.xml");
        let mut expected = before.clone();
        let source = String::from_utf8(expected[&path].clone()).unwrap();
        expected.insert(
            path,
            source
                .replace(">#008800</Value>", ">#007700</Value>")
                .into_bytes(),
        );
        assert_eq!(source_bytes(&directory.0), expected);
        assert!(
            project
                .update_property(&id, &state.properties.snapshot, None, &field.path, &change)
                .is_err()
        );
        let mut appearance = case.clone();
        if visible_change {
            appearance["expected"]["color"]["value"] = "#007700".into();
        }
        let preview = project
            .form_preview(&node, Some("native"), FormPreviewInput::default(), None)
            .unwrap();
        assert_style(&appearance, &preview);

        let edited = project.property_editing(&id).unwrap();
        project
            .undo_property(&id, &edited.properties.snapshot, None, true)
            .unwrap();
        assert_eq!(source_bytes(&directory.0), before);
    }
}

fn assert_non_rgb_style_item_boundaries(
    project: &mut crate::backend::project::metadata_workspace::ProjectSession,
) {
    use eska_project_core::project::{
        metadata_edit::{ScalarSchema, TextDomain},
        metadata_model::ObjectId,
    };
    let font = project
        .property_editing(
            &serde_json::from_value::<ObjectId>("style-item:F_ProbeFont".into()).unwrap(),
        )
        .unwrap();
    assert!(font.writable);
    let font_value = font
        .properties
        .fields
        .iter()
        .find(|field| field.path[0].key.name == "Value")
        .unwrap();
    assert!(matches!(
        font_value.schema,
        ScalarSchema::Text {
            domain: Some(TextDomain::StyleFontHeight)
        }
    ));
    assert!(
        !project
            .property_editing(
                &serde_json::from_value::<ObjectId>("style-item:ProbeColor".into()).unwrap()
            )
            .unwrap()
            .properties
            .fields
            .iter()
            .any(|field| field.path[0].key.name == "Value")
    );
}

#[test]
fn native_style_edit_own_override_keeps_fallback_and_other_items() {
    use eska_project_core::project::metadata_model::ObjectId;
    let matrix = style_matrix();
    let case = matrix["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["id"] == "styles-active-own-items")
        .unwrap();
    let (directory, mut workspace, form) = setup_style(case);
    let read = || {
        let mut snapshot = bytes(&directory.0);
        snapshot.retain(|path, _| !path.components().any(|part| part.as_os_str() == ".eska"));
        snapshot
    };
    let original = read();
    let style_id = serde_json::from_value::<ObjectId>("style:F_ReportStyle".into()).unwrap();
    let id = |name| {
        serde_json::from_value::<ObjectId>(Value::String(format!("style-item:{name}"))).unwrap()
    };
    let item = id("F_ProbeColor");
    let project = style_project(&mut workspace, "first");
    for name in ["ProbeColor", "ProbeFont", "F_ProbeFont", "Missing"] {
        assert!(
            project.style_color_override(&style_id, &id(name)).is_err(),
            "{name}"
        );
    }
    let initial = project.style_color_override(&style_id, &item).unwrap();
    assert!(initial.writable);
    assert_eq!(initial.value, "#FF00FF");
    assert!(
        project
            .edit_style_color_override(&style_id, &item, &initial.snapshot, "web:Red", None)
            .is_err()
    );
    let preview = project
        .edit_style_color_override(&style_id, &item, &initial.snapshot, "#CC22EE", None)
        .unwrap();
    assert_eq!(
        preview.paths,
        [PathBuf::from("Styles/F_ReportStyle/Ext/Style.xml")]
    );
    assert!(preview.changed);
    assert_eq!(original, read());
    assert!(
        project
            .edit_style_color_override(
                &style_id,
                &item,
                &initial.snapshot,
                "#007700",
                Some(&preview.output_snapshot)
            )
            .is_err()
    );
    project
        .edit_style_color_override(
            &style_id,
            &item,
            &initial.snapshot,
            "#CC22EE",
            Some(&preview.output_snapshot),
        )
        .unwrap();
    assert!(
        project
            .edit_style_color_override(
                &style_id,
                &item,
                &initial.snapshot,
                "#CC22EE",
                Some(&preview.output_snapshot)
            )
            .is_err()
    );
    assert_native_override_only(
        &original,
        &read(),
        &PathBuf::from("first/src").join(&preview.paths[0]),
    );
    let mut changed = case.clone();
    changed["expected"]["color"]["value"] = "#cc22ee".into();
    let appearance = project
        .form_preview(&form, Some("native"), FormPreviewInput::default(), None)
        .unwrap();
    assert_style(&changed, &appearance);
    let updated = project.style_color_override(&style_id, &item).unwrap();
    let revert = project
        .edit_style_color_override(&style_id, &item, &updated.snapshot, "#FF00FF", None)
        .unwrap();
    project
        .edit_style_color_override(
            &style_id,
            &item,
            &updated.snapshot,
            "#FF00FF",
            Some(&revert.output_snapshot),
        )
        .unwrap();
    assert_eq!(original, read());
}

fn assert_native_override_only(
    original: &BTreeMap<PathBuf, Vec<u8>>,
    actual: &BTreeMap<PathBuf, Vec<u8>>,
    path: &Path,
) {
    let mut expected = original.clone();
    let previous = String::from_utf8(expected[path].clone()).unwrap();
    expected.insert(
        path.to_owned(),
        previous
            .replace("<Color>#FF00FF</Color>", "<Color>#CC22EE</Color>")
            .into_bytes(),
    );
    let unexpected: Vec<_> = expected
        .keys()
        .chain(actual.keys())
        .filter(|path| expected.get(*path) != actual.get(*path))
        .collect();
    assert!(unexpected.is_empty(), "unexpected paths: {unexpected:?}");
}
