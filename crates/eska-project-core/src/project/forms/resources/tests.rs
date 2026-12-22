use super::*;
use crate::project::forms::{PresentationText, parse, root_commands};
use std::fmt::Write as _;

fn resource(source: &str, body: &str) -> FormResource {
    let xml = format!(
        r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" xmlns:xr="http://v8.1c.ru/8.3/xcf/readable">{body}</MetaDataObject>"#
    );
    FormResource {
        source: source.into(),
        layer_source: source.into(),
        descriptor: metadata_parser::parse(&xml, None, PropertiesMode::All).unwrap(),
        references: Vec::new(),
        picture: None,
        style: None,
        retained_bytes: 0,
    }
}

fn reverse_resources() -> [FormResource; 9] {
    let mut declarations = String::new();
    for n in 0..3000 {
        write!(declarations,
            "<Catalog>Missing{n}</Catalog><Document>Missing{n}</Document><DocumentJournal>Missing{n}</DocumentJournal>"
        ).unwrap();
    }
    declarations.push_str("<Catalog>TargetB</Catalog><Document>TargetA</Document><DocumentJournal>JournalB</DocumentJournal><DocumentJournal>JournalA</DocumentJournal>");
    [
        resource(
            "root",
            &format!(
                r#"<Configuration uuid="root"><Properties><Name>DemoApp</Name></Properties><ChildObjects>{declarations}</ChildObjects></Configuration>"#
            ),
        ),
        resource(
            "owner",
            r#"<Document uuid="owner"><Properties><Name>Demo</Name></Properties></Document>"#,
        ),
        // Resource load order differs from configuration declaration order.
        resource(
            "a",
            r#"<Document uuid="a"><Properties><Name>TargetA</Name><BasedOn><xr:Item>Document.Demo</xr:Item></BasedOn></Properties></Document>"#,
        ),
        resource(
            "b",
            r#"<Catalog uuid="b"><Properties><Name>TargetB</Name><BasedOn><xr:Item>Document.Demo</xr:Item></BasedOn></Properties></Catalog>"#,
        ),
        resource(
            "journal-a",
            r#"<DocumentJournal uuid="ja"><Properties><Name>JournalA</Name><RegisteredDocuments><xr:Item>Document.Demo</xr:Item></RegisteredDocuments></Properties></DocumentJournal>"#,
        ),
        resource(
            "journal-b",
            r#"<DocumentJournal uuid="jb"><Properties><Name>JournalB</Name><RegisteredDocuments><xr:Item>Document.Demo</xr:Item></RegisteredDocuments></Properties></DocumentJournal>"#,
        ),
        resource(
            "extension",
            r#"<Configuration uuid="extension"><Properties><Name>Extension</Name></Properties><ChildObjects><Document>TargetA</Document><Catalog>TargetB</Catalog><DocumentJournal>JournalA</DocumentJournal><DocumentJournal>JournalB</DocumentJournal></ChildObjects></Configuration>"#,
        ),
        resource(
            "b-override",
            r#"<Catalog uuid="b"><Properties><Name>TargetB</Name><ObjectPresentation>Overridden target</ObjectPresentation></Properties></Catalog>"#,
        ),
        resource(
            "journal-override",
            r#"<DocumentJournal uuid="jb"><Properties><Name>JournalB</Name><ListPresentation>Overridden journal</ListPresentation></Properties></DocumentJournal>"#,
        ),
    ]
}

#[test]
fn reverse_command_projection_keeps_declaration_order_and_effective_loaded_objects() {
    let resources = reverse_resources();
    let form = compose(
        &parse("form", r#"<Form xmlns="http://v8.1c.ru/8.3/xcf/logform" xmlns:v8="http://v8.1c.ru/8.1/data/core" xmlns:cfg="http://v8.1c.ru/8.1/data/enterprise/current-config"><AutoCommandBar name="Bar" id="-1"/><Attributes><Attribute name="Object" id="1"><Type><v8:Type>cfg:DocumentObject.Demo</v8:Type></Type><MainAttribute>true</MainAttribute></Attribute></Attributes></Form>"#.into()).unwrap(),
        &[],
    );
    let owner_type = root_commands::object_type(&form).unwrap();
    let based_on = based_on::commands(&owner_type, &resources);
    assert_eq!(
        based_on
            .iter()
            .map(|command| command.key.as_str())
            .collect::<Vec<_>>(),
        [
            "Catalog.TargetB.StandardCommand.CreateBasedOn",
            "Document.TargetA.StandardCommand.CreateBasedOn"
        ]
    );
    assert_eq!(based_on[0].origin.as_ref().unwrap().source, "b-override");
    assert!(matches!(
        &based_on[0].caption,
        PresentationText::Name { text } if text == "Overridden target"
    ));
    let commands = root_commands::project(&form, &resources, &mut Vec::new());
    let show_in_list = commands
        .object_menu
        .iter()
        .flatten()
        .find(|command| command.key == "Form.StandardCommand.ShowInList")
        .unwrap();
    assert_eq!(
        show_in_list
            .items
            .iter()
            .map(|command| command.key.as_str())
            .collect::<Vec<_>>(),
        [
            "document:Demo.StandardCommand.ShowInList",
            "document-journal:JournalB.StandardCommand.ShowInList",
            "document-journal:JournalA.StandardCommand.ShowInList"
        ]
    );
    assert_eq!(
        show_in_list.items[1].origin.as_ref().unwrap().source,
        "journal-override"
    );
    assert!(matches!(
        &show_in_list.items[1].caption,
        PresentationText::Name { text } if text == "Overridden journal"
    ));
}
