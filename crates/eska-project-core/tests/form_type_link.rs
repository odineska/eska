use eska_project_core::project::{
    forms::FORM_NAMESPACE,
    metadata_edit::snapshot,
    metadata_form_edit::{FormEditRequest, FormOperation, FormTarget, inspect, plan},
    metadata_model::{MetadataProperty, MetadataValue, ObjectId, PropertyKey},
};

#[test]
fn table_column_type_link_round_trips_readable_xml_and_can_be_reset() {
    const READABLE: &str = "http://v8.1c.ru/8.3/xcf/readable";
    let form: ObjectId = serde_json::from_str(r#""CommonForm:TypeLink""#).unwrap();
    let input = format!(
        "<Form xmlns='{FORM_NAMESPACE}' xmlns:xr='{READABLE}'><ChildItems><Table name='Список' id='1'><ChildItems><InputField name='СписокЗначение' id='14'><DataPath>Список.Value</DataPath><TypeLink><xr:DataPath>Значение</xr:DataPath><xr:LinkItem>0</xr:LinkItem></TypeLink></InputField></ChildItems></Table></ChildItems></Form>"
    );
    let schema = inspect(&form, "Form.xml".into(), &input, true).unwrap();
    let node = schema
        .nodes
        .iter()
        .find(|node| node.target == FormTarget::Element { id: 14 })
        .unwrap();
    let original = &node
        .properties
        .iter()
        .find(|field| field.property.key.name == "TypeLink")
        .unwrap();
    assert!(original.writable);
    let MetadataValue::Record(mut fields) = original.property.value.clone() else {
        panic!("TypeLink must remain a readable record");
    };
    let field = fields
        .iter_mut()
        .find(|field| {
            field.key.namespace.as_deref() == Some(READABLE) && field.key.name == "DataPath"
        })
        .unwrap();
    field.value = MetadataValue::Text("ДругоеЗначение".into());
    let (edit, _) = plan(
        &input,
        &FormEditRequest {
            form: form.clone(),
            snapshot: snapshot(&input),
            operations: vec![FormOperation::SetProperty {
                target: node.target.clone(),
                property: MetadataProperty {
                    value: MetadataValue::Record(fields),
                    ..original.property.clone()
                },
            }],
        },
    )
    .unwrap();
    let output = edit.output();
    assert!(output.contains("<xr:DataPath>ДругоеЗначение</xr:DataPath>"));
    assert!(output.contains("<xr:LinkItem>0</xr:LinkItem>"));
    assert!(output.contains("<DataPath>Список.Value</DataPath>"));
    let (reset, _) = plan(
        output,
        &FormEditRequest {
            form,
            snapshot: snapshot(output),
            operations: vec![FormOperation::RemoveProperty {
                target: node.target.clone(),
                key: PropertyKey {
                    namespace: Some(FORM_NAMESPACE.into()),
                    name: "TypeLink".into(),
                },
            }],
        },
    )
    .unwrap();
    assert!(!reset.output().contains("TypeLink"));
    assert!(reset.output().contains("<DataPath>Список.Value</DataPath>"));
}
