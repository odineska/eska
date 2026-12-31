use super::*;
use crate::project::{
    metadata_model::{MetadataObject, ProjectScope},
    metadata_objects::xml,
    metadata_workspace::MetadataWorkspace,
};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

struct Stand(PathBuf);
impl Stand {
    fn new() -> Self {
        let base = PathBuf::from(
            std::env::var_os("ESKA_TEST_ROOT")
                .expect("ESKA_TEST_ROOT must point to sibling eska-playground"),
        );
        let path = base.join(format!(
            "object-structure-{}",
            crate::project::metadata_create::allocate_uuid().unwrap()
        ));
        fs::create_dir_all(path.join("src")).unwrap();
        fs::write(path.join("eska.toml"), "[project]\ntype='configuration'\n").unwrap();
        let stand = Self(path);
        stand.write(
            "Configuration.xml",
            &descriptor(
                "Configuration",
                "Demo",
                1,
                "",
                "<Document>Origin</Document><HTTPService>Api</HTTPService>",
            ),
        );
        stand.write("Documents/Origin.xml", &descriptor("Document", "Origin", 2,
            "<Comment>keep Origin verbatim</Comment><DefaultObjectForm>Document.Origin.Form.Main</DefaultObjectForm>",
            "<Attribute uuid=\"00000000-0000-4000-8000-000000000003\"><Properties><Name>Self</Name><Type><v8:Type>cfg:DocumentRef.Origin</v8:Type></Type></Properties></Attribute><Form>Main</Form>"));
        let path = stand.source().join("Documents/Origin.xml");
        let input = fs::read_to_string(&path).unwrap();
        let internal = "<InternalInfo><xr:GeneratedType name=\"DocumentRef.Origin\" category=\"Ref\"><xr:TypeId>00000000-0000-4000-8000-000000000006</xr:TypeId><xr:ValueId>00000000-0000-4000-8000-000000000007</xr:ValueId></xr:GeneratedType><xr:GeneratedType name=\"DocumentObject.Origin\" category=\"Object\"><xr:TypeId>00000000-0000-4000-8000-000000000008</xr:TypeId><xr:ValueId>00000000-0000-4000-8000-000000000009</xr:ValueId></xr:GeneratedType></InternalInfo>";
        fs::write(
            path,
            input.replacen("<Properties>", &format!("{internal}<Properties>"), 1),
        )
        .unwrap();
        stand.write(
            "Documents/Origin/Forms/Main.xml",
            &descriptor("Form", "Main", 4, "<FormType>Managed</FormType>", ""),
        );
        stand.write("Documents/Origin/Forms/Main/Ext/Form.xml", "<Form xmlns=\"http://v8.1c.ru/8.3/xcf/logform\" xmlns:core=\"http://v8.1c.ru/8.1/data/core\" xmlns:cfg=\"http://v8.1c.ru/8.1/data/enterprise/current-config\" version=\"2.20\"><AutoCommandBar name=\"FormCommandBar\" id=\"-1\"/><Attributes><Attribute name=\"Object\" id=\"1\"><Type><core:Type>cfg:DocumentObject.Origin</core:Type></Type></Attribute></Attributes></Form>");
        stand.write(
            "Documents/Origin/Ext/ObjectModule.bsl",
            "Procedure Run()\r\n    Result = Documents.Origin.CreateDocument();\nEndProcedure\r\n",
        );
        stand.write(
            "HTTPServices/Api.xml",
            &descriptor("HTTPService", "Api", 5, "<RootURL>api</RootURL>", ""),
        );
        stand
    }
    fn source(&self) -> PathBuf {
        self.0.join("src")
    }
    fn write(&self, path: &str, value: &str) {
        let path = self.source().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, value).unwrap();
    }
    fn workspace(&self) -> MetadataWorkspace {
        MetadataWorkspace::open(&self.0, &[], false).unwrap()
    }
}
impl Drop for Stand {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn descriptor(kind: &str, name: &str, id: u32, properties: &str, children: &str) -> String {
    format!(
        "\u{feff}<?xml version=\"1.0\" encoding=\"UTF-8\"?>\r\n<MetaDataObject xmlns=\"{}\" xmlns:xr=\"{}\" xmlns:v8=\"http://v8.1c.ru/8.1/data/core\" xmlns:cfg=\"http://v8.1c.ru/8.1/data/enterprise/current-config\" version=\"2.20\"><{kind} uuid=\"00000000-0000-4000-8000-{id:012}\"><Properties><Name>{name}</Name>{properties}</Properties><ChildObjects>{children}</ChildObjects></{kind}></MetaDataObject>\r\n",
        xml::MD,
        xml::XR
    )
}
fn id(kind: MetadataKind, name: &str, parent: Option<&ObjectId>) -> ObjectId {
    MetadataObject::new(kind, name.to_owned(), "test".to_owned(), parent.cloned())
        .unwrap()
        .id()
        .clone()
}

#[test]
fn scoped_form_read_does_not_probe_unrelated_modules() {
    use crate::project::{
        designer_source::open_form_properties_project,
        metadata_form_edit::{FormPropertiesSelector, FormTarget},
        metadata_workspace::ProjectSession,
    };

    let stand = Stand::new();
    let owner = id(MetadataKind::Document, "Origin", None);
    let form = id(MetadataKind::Form, "Main", Some(&owner));
    let read = || {
        let (source, parsed, input) = open_form_properties_project(&stand.0, &[])
            .unwrap()
            .unwrap();
        let mut session = ProjectSession::open_with_root(source, parsed, input).unwrap();
        let selector = FormPropertiesSelector::Target(FormTarget::Root {});
        session
            .form_properties_with_context(&form, &selector)
            .unwrap();
        assert_eq!(session.cache_stats().parses, 3);
        session.source_io_stats()
    };
    let before = read();
    let path = stand.source().join("Configuration.xml");
    let root = fs::read_to_string(&path).unwrap();
    let extra = "<CommonModule>Unrelated</CommonModule></ChildObjects>";
    fs::write(path, root.replace("</ChildObjects>", extra)).unwrap();
    stand.write("CommonModules/Unrelated.xml", "must not be read");
    stand.write("CommonModules/Unrelated/Ext/Module.bsl", "");
    let after = read();
    assert_eq!(after.path_checks, before.path_checks);
    assert_eq!(after.metadata_checks, before.metadata_checks);
    assert_eq!(after.directory_reads, before.directory_reads);
    assert_eq!(after.xml_reads, before.xml_reads);
}

#[test]
fn scoped_form_types_skip_full_catalogs_and_unrelated_descriptors() {
    use crate::project::metadata_form_edit::{
        FULL_FORM_SCHEMAS, FULL_TYPE_CATALOGS, GENERATED_OPTIONS,
    };

    let stand = Stand::new();
    let owner = id(MetadataKind::Document, "Origin", None);
    let form = id(MetadataKind::Form, "Main", Some(&owner));
    let read = || {
        FULL_TYPE_CATALOGS.set(0);
        FULL_FORM_SCHEMAS.set(0);
        GENERATED_OPTIONS.set(0);
        let mut session = MetadataWorkspace::open_form_read_session(&stand.0, &[])
            .unwrap()
            .unwrap();
        let (schema, context) = session.form_types_with_context(&form, &owner).unwrap();
        assert_eq!(FULL_TYPE_CATALOGS.get(), 0);
        assert_eq!(FULL_FORM_SCHEMAS.get(), 0);
        assert_eq!(GENERATED_OPTIONS.get(), schema.choices.len());
        assert_eq!(schema.form, form);
        assert_eq!(schema.type_owner_id, owner);
        assert!(schema.writable);
        assert_eq!(schema.choices.len(), 5);
        assert_eq!(session.cache_stats().parses, 3);
        (
            schema,
            serde_json::to_value(context).unwrap(),
            session.source_io_stats(),
        )
    };
    let (before, context, before_io) = read();
    let path = stand.source().join("Configuration.xml");
    let root = fs::read_to_string(&path).unwrap();
    fs::write(
        path,
        root.replace(
            "</ChildObjects>",
            "<Catalog>Unrelated</Catalog><Document>Other</Document></ChildObjects>",
        ),
    )
    .unwrap();
    stand.write("Catalogs/Unrelated.xml", "must not be read");
    stand.write("Documents/Other.xml", "must not be read");
    let (after, after_context, after_io) = read();
    assert_eq!(before.snapshot, after.snapshot);
    assert_eq!(context, after_context);
    assert_eq!(before_io.path_checks, after_io.path_checks);
    assert_eq!(before_io.metadata_checks, after_io.metadata_checks);
    assert_eq!(before_io.directory_reads, after_io.directory_reads);
    assert_eq!(before_io.xml_reads, after_io.xml_reads);
    // An emitted type is a declaration, even if that object's descriptor cannot be parsed.
    let unrelated = id(MetadataKind::Catalog, "Unrelated", None);
    GENERATED_OPTIONS.set(0);
    let (selected, _) = MetadataWorkspace::form_types(&stand.0, &[], &form, &unrelated)
        .unwrap()
        .unwrap();
    assert_eq!(selected.choices[1].key.name, "CatalogRef.Unrelated");
    assert_eq!(GENERATED_OPTIONS.get(), 5);
    assert_eq!(FULL_TYPE_CATALOGS.get(), 0);
    assert_eq!(FULL_FORM_SCHEMAS.get(), 0);
}

#[test]
fn scoped_form_types_recheck_form_source_and_reject_invalid_owners() {
    use crate::project::metadata_form_edit::FormEditError;

    let stand = Stand::new();
    let owner = id(MetadataKind::Document, "Origin", None);
    let form = id(MetadataKind::Form, "Main", Some(&owner));
    let read = || {
        MetadataWorkspace::form_types(&stand.0, &[], &form, &owner)
            .unwrap()
            .unwrap()
            .0
    };
    let before = read();
    let xml_path = stand.source().join(&before.path);
    let xml = fs::read_to_string(&xml_path).unwrap();
    fs::write(&xml_path, format!("{xml}\n")).unwrap();
    let changed = read();
    assert_ne!(changed.snapshot, before.snapshot);

    let original_permissions = fs::metadata(&xml_path).unwrap().permissions();
    let mut protected_permissions = original_permissions.clone();
    protected_permissions.set_readonly(true);
    fs::set_permissions(&xml_path, protected_permissions).unwrap();
    let protected = read();
    fs::set_permissions(&xml_path, original_permissions).unwrap();
    assert!(!protected.writable);
    assert_eq!(protected.snapshot, changed.snapshot);
    assert_eq!(protected.choices.len(), changed.choices.len());
    let nested = id(MetadataKind::Attribute, "Unknown", Some(&owner));
    let missing = id(MetadataKind::Catalog, "Missing", None);
    let error = MetadataWorkspace::form_types(&stand.0, &[], &form, &missing).unwrap_err();
    assert!(
        matches!(error, FormEditError::Workspace(error) if matches!(*error, WorkspaceError::UnknownObject(_)))
    );
    let unsupported = id(MetadataKind::HTTPService, "Api", None);
    for invalid in [nested, unsupported] {
        assert!(matches!(
            MetadataWorkspace::form_types(&stand.0, &[], &form, &invalid),
            Err(FormEditError::Invalid {
                field: "typeOwnerId",
                reason: "unsupported_object"
            })
        ));
    }
    fs::write(&xml_path, "<Form>malformed").unwrap();
    assert!(MetadataWorkspace::form_types(&stand.0, &[], &form, &owner).is_err());
}

fn copy_request(source: ObjectId, name: &str) -> ObjectRequest {
    ObjectRequest::Copy {
        source,
        name: name.to_owned(),
        parent: None,
        property_values: BTreeMap::new(),
        property_references: BTreeMap::new(),
        property_types: BTreeMap::new(),
    }
}

fn create_request(kind: MetadataKind, name: &str, parent: Option<ObjectId>) -> ObjectRequest {
    ObjectRequest::Create {
        kind,
        name: name.to_owned(),
        parent,
        template: None,
        property_values: BTreeMap::new(),
        property_references: BTreeMap::new(),
        property_types: BTreeMap::new(),
    }
}

fn property_values(mut request: ObjectRequest, values: &[(&str, &str)]) -> ObjectRequest {
    let (ObjectRequest::Create {
        property_values, ..
    }
    | ObjectRequest::Copy {
        property_values, ..
    }) = &mut request
    else {
        panic!("property overrides belong to create/copy requests");
    };
    property_values.extend(
        values
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned())),
    );
    request
}

fn create_with_properties(
    project: &mut ProjectSession,
    kind: MetadataKind,
    name: &str,
    parent: Option<&ObjectId>,
    values: &[(&str, &str)],
) -> ObjectId {
    let request = property_values(create_request(kind, name, parent.cloned()), values);
    let plan = project.preview_object(&request).unwrap();
    project
        .apply_object(&plan.prepared)
        .unwrap()
        .object_id
        .unwrap()
}

#[test]
fn deep_copy_preserves_original_resources_and_allocates_owned_identity() {
    let stand = Stand::new();
    let resources = stand.source().join("Documents/Origin/Ext/UnknownResource");
    fs::create_dir_all(resources.join("empty")).unwrap();
    fs::write(resources.join("data.bin"), [0, 255, 17, 10]).unwrap();
    let original = fs::read(stand.source().join("Documents/Origin.xml")).unwrap();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let plan = project
        .preview_object(&copy_request(
            id(MetadataKind::Document, "Origin", None),
            "Twin",
        ))
        .unwrap();
    assert!(!stand.source().join("Documents/Twin.xml").exists());
    assert_eq!(plan.prepared.identities.len(), 7);
    let saved: PreparedObject =
        serde_json::from_value(serde_json::to_value(&plan.prepared).unwrap()).unwrap();
    assert_eq!(
        project.preview_prepared_object(&saved).unwrap().files,
        plan.files
    );
    let result = project.apply_object(&saved).unwrap();
    assert_eq!(result.object_id.unwrap().as_str(), "document:Twin");
    assert_eq!(
        fs::read(stand.source().join("Documents/Origin.xml")).unwrap(),
        original
    );
    let twin = fs::read_to_string(stand.source().join("Documents/Twin.xml")).unwrap();
    assert!(twin.starts_with('\u{feff}'));
    assert!(twin.contains("Document.Twin.Form.Main"));
    assert!(twin.contains("cfg:DocumentRef.Twin"));
    assert!(twin.contains("keep Origin verbatim"));
    assert!(
        fs::read_to_string(stand.source().join("Documents/Twin/Ext/ObjectModule.bsl"))
            .unwrap()
            .contains("Documents.Twin.CreateDocument()")
    );
    assert_eq!(
        fs::read(
            stand
                .source()
                .join("Documents/Twin/Ext/UnknownResource/data.bin")
        )
        .unwrap(),
        [0, 255, 17, 10]
    );
    assert!(
        stand
            .source()
            .join("Documents/Twin/Ext/UnknownResource/empty")
            .is_dir()
    );
    assert!(
        fs::read_to_string(
            stand
                .source()
                .join("Documents/Twin/Forms/Main/Ext/Form.xml")
        )
        .unwrap()
        .contains("cfg:DocumentObject.Twin")
    );
    assert!(matches!(
        project.preview_object(&copy_request(
            id(MetadataKind::Document, "Origin", None),
            "twin"
        )),
        Err(ObjectError::Collision(_))
    ));
}

#[test]
fn saved_plan_rejects_changed_source_and_orphan_destination_tree() {
    let stand = Stand::new();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let request = copy_request(id(MetadataKind::Document, "Origin", None), "Twin");
    let plan = project.preview_object(&request).unwrap();
    stand.write("Documents/Origin/Ext/ObjectModule.bsl", "// changed\n");
    assert!(matches!(
        project.apply_object(&plan.prepared),
        Err(ObjectError::Edit(EditError::Conflict))
    ));
    assert!(!stand.source().join("Documents/Twin.xml").exists());
    fs::create_dir_all(stand.source().join("Documents/Twin")).unwrap();
    assert!(matches!(
        project.preview_object(&request),
        Err(ObjectError::Collision(_))
    ));
}

#[test]
fn incoming_references_block_delete_until_explicit_force() {
    let stand = Stand::new();
    fs::write(stand.source().join("Opaque.bin"), [0, 255, 17]).unwrap();
    stand.write(
        "Documents/Reference.xml",
        &descriptor(
            "Document",
            "Reference",
            6,
            "<DefaultObjectForm>Document.Origin.Form.Main</DefaultObjectForm>",
            "",
        ),
    );
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let object = id(MetadataKind::Document, "Origin", None);
    let plan = project
        .preview_object(&ObjectRequest::Delete {
            object: object.clone(),
            force: false,
        })
        .unwrap();
    assert!(plan.references.iter().any(|reference| reference.path
        == Path::new("Documents/Reference.xml")
        && reference.confirmed));
    assert!(matches!(
        project.apply_object(&plan.prepared),
        Err(ObjectError::ReviewRequired(_))
    ));
    let plan = project
        .preview_object(&ObjectRequest::Delete {
            object,
            force: true,
        })
        .unwrap();
    project.apply_object(&plan.prepared).unwrap();
    assert!(!stand.source().join("Documents/Origin.xml").exists());
    assert!(!stand.source().join("Documents/Origin").exists());
    assert!(stand.source().join("Documents/Reference.xml").exists());
    assert!(
        !fs::read_to_string(stand.source().join("Configuration.xml"))
            .unwrap()
            .contains("<Document>Origin</Document>")
    );
}

#[test]
fn inline_copy_keeps_siblings_and_renames_only_selected_declaration() {
    let stand = Stand::new();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let owner = id(MetadataKind::Document, "Origin", None);
    let plan = project
        .preview_object(&copy_request(
            id(MetadataKind::Attribute, "Self", Some(&owner)),
            "Other",
        ))
        .unwrap();
    project.apply_object(&plan.prepared).unwrap();
    let input = fs::read_to_string(stand.source().join("Documents/Origin.xml")).unwrap();
    assert_eq!(input.matches("<Name>Self</Name>").count(), 1);
    assert_eq!(input.matches("<Name>Other</Name>").count(), 1);
    assert_eq!(input.matches("cfg:DocumentRef.Origin").count(), 2);
}

#[test]
fn structural_mutations_share_reserved_names_and_attribute_table_namespace() {
    use crate::project::metadata_rename::NameError;
    use crate::project::metadata_workspace::RenameError;
    let stand = Stand::new();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let owner = id(MetadataKind::Document, "Origin", None);
    let source = id(MetadataKind::Attribute, "Self", Some(&owner));
    let before = fs::read(stand.source().join("Documents/Origin.xml")).unwrap();
    for name in [
        "Ref",
        "Ссылка",
        "Number",
        "Номер",
        "ThisObject",
        "ЭтотОбъект",
    ] {
        for kind in [MetadataKind::Attribute, MetadataKind::TabularSection] {
            assert!(
                matches!(
                    project.preview_object(&create_request(kind, name, Some(owner.clone()))),
                    Err(ObjectError::Name(NameError::ReservedProperty))
                ),
                "{kind:?}: {name}"
            );
        }
        assert!(
            matches!(
                project.preview_object(&copy_request(source.clone(), name)),
                Err(ObjectError::Name(NameError::ReservedProperty))
            ),
            "copy attribute: {name}"
        );
        assert!(matches!(
            project.preview_rename(&source, name),
            Err(RenameError::Name(NameError::ReservedProperty))
        ));
    }
    assert!(matches!(
        project.preview_object(&create_request(
            MetadataKind::TabularSection,
            "self",
            Some(owner.clone())
        )),
        Err(ObjectError::Collision(_))
    ));
    assert_eq!(
        fs::read(stand.source().join("Documents/Origin.xml")).unwrap(),
        before
    );

    let table = create_with_properties(
        project,
        MetadataKind::TabularSection,
        "Lines",
        Some(&owner),
        &[],
    );
    assert!(matches!(
        project.preview_object(&create_request(
            MetadataKind::Attribute,
            "LINES",
            Some(owner.clone())
        )),
        Err(ObjectError::Collision(_))
    ));
    assert!(matches!(
        project.preview_object(&copy_request(source.clone(), "lines")),
        Err(ObjectError::Collision(_))
    ));
    assert!(matches!(
        project.preview_rename(&source, "lines"),
        Err(RenameError::Collision(_))
    ));
    assert!(matches!(
        project.preview_object(&copy_request(table.clone(), "Ref")),
        Err(ObjectError::Name(NameError::ReservedProperty))
    ));
    assert!(matches!(
        project.preview_rename(&table, "Ref"),
        Err(RenameError::Name(NameError::ReservedProperty))
    ));
    for name in ["LineNumber", "НомерСтроки"] {
        assert!(matches!(
            project.preview_object(&create_request(
                MetadataKind::Attribute,
                name,
                Some(table.clone())
            )),
            Err(ObjectError::Name(NameError::ReservedProperty))
        ));
    }
    // Form names belong to a separate namespace and may match standard or custom fields.
    for name in ["Ref", "Self", "Lines"] {
        project
            .preview_object(&create_request(
                MetadataKind::Form,
                name,
                Some(owner.clone()),
            ))
            .unwrap();
    }
}

fn accumulation_field_stand() -> (Stand, String) {
    let stand = Stand::new();
    stand.write(
        "Configuration.xml",
        &descriptor(
            "Configuration",
            "Demo",
            1,
            "",
            "<AccumulationRegister>Sales</AccumulationRegister>",
        ),
    );
    let register = descriptor(
        "AccumulationRegister",
        "Sales",
        2,
        "<RegisterType>Turnovers</RegisterType>",
        concat!(
            r#"<Resource uuid="00000000-0000-4000-8000-000000000003"><Properties><Name>Amount</Name></Properties></Resource>"#,
            r#"<Attribute uuid="00000000-0000-4000-8000-000000000005"><Properties><Name>PriorState</Name><Synonym><v8:item><v8:lang>ru</v8:lang><v8:content>Прежнее состояние</v8:content></v8:item></Synonym><Comment>keep legacy attribute</Comment><Type xmlns:xs="http://www.w3.org/2001/XMLSchema"><v8:Type>xs:string</v8:Type><v8:StringQualifiers><v8:Length>30</v8:Length><v8:AllowedLength>Variable</v8:AllowedLength></v8:StringQualifiers></Type><FillChecking>DontCheck</FillChecking><Indexing>DontIndex</Indexing></Properties></Attribute>"#,
            r#"<Dimension uuid="00000000-0000-4000-8000-000000000004"><Properties><Name>ProbeKey</Name></Properties></Dimension>"#,
        ),
    );
    let path = "AccumulationRegisters/Sales.xml";
    stand.write(path, &register);
    (stand, register)
}

#[test]
fn accumulation_fields_block_generic_creation_and_copy_but_keep_name_guards() {
    use crate::project::{metadata_rename::NameError, metadata_workspace::RenameError};
    let (stand, register) = accumulation_field_stand();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let owner = id(MetadataKind::AccumulationRegister, "Sales", None);
    for (kind, name, reserved) in [
        (MetadataKind::Resource, "Amount", "Регистратор"),
        (MetadataKind::Dimension, "ProbeKey", "Period"),
        (MetadataKind::Attribute, "PriorState", "Period"),
    ] {
        let source = id(kind, name, Some(&owner));
        assert!(
            !project
                .object_schema(Some(&owner))
                .unwrap()
                .kinds
                .contains(&kind)
        );
        let mut from_template = create_request(kind, "Other", Some(owner.clone()));
        if let ObjectRequest::Create { template, .. } = &mut from_template {
            *template = Some(source.clone());
        }
        for request in [
            create_request(kind, "Other", Some(owner.clone())),
            copy_request(source.clone(), "Other"),
            from_template,
        ] {
            assert!(matches!(
                project.preview_object(&request),
                Err(ObjectError::Unsupported(rejected)) if rejected == kind
            ));
            let forged = PreparedObject {
                request,
                source_snapshot: String::new(),
                identities: BTreeMap::new(),
                expected_output_snapshot: String::new(),
            };
            let forged: PreparedObject =
                serde_json::from_value(serde_json::to_value(forged).unwrap()).unwrap();
            assert!(matches!(
                project.preview_prepared_object(&forged),
                Err(ObjectError::Unsupported(rejected)) if rejected == kind
            ));
            assert!(matches!(
                project.apply_object(&forged),
                Err(ObjectError::Unsupported(rejected)) if rejected == kind
            ));
        }
        assert!(matches!(
            project.preview_rename(&source, reserved),
            Err(RenameError::Name(NameError::ReservedProperty))
        ));
        let collision = if kind == MetadataKind::Resource {
            "probekey"
        } else {
            "amount"
        };
        assert!(matches!(
            project.preview_rename(&source, collision),
            Err(RenameError::Collision(_))
        ));
    }
    assert_eq!(
        fs::read_to_string(stand.source().join("AccumulationRegisters/Sales.xml")).unwrap(),
        register
    );
}

#[test]
fn accumulation_generic_guard_preserves_existing_attribute_editing_and_undo() {
    use crate::project::metadata_edit::PropertyChange;

    let (stand, register) = accumulation_field_stand();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let owner = id(MetadataKind::AccumulationRegister, "Sales", None);
    let attribute = id(MetadataKind::Attribute, "PriorState", Some(&owner));
    let editing = project.property_editing(&attribute).unwrap();
    assert!(editing.writable);
    for name in ["Synonym", "Comment", "FillChecking", "Indexing"] {
        assert!(
            editing
                .properties
                .fields
                .iter()
                .any(|field| field.path[0].key.name == name),
            "existing {name} editing must remain available"
        );
    }
    assert!(
        editing
            .properties
            .read_only_properties
            .iter()
            .any(|property| property.key.name == "Type")
    );
    // The whole type, its members and string qualifiers share the same root.
    assert!(
        !editing
            .properties
            .fields
            .iter()
            .any(|field| field.path[0].key.name == "Type")
    );
    let comment = editing
        .properties
        .fields
        .iter()
        .find(|field| field.path[0].key.name == "Comment")
        .unwrap()
        .path
        .clone();
    let path = stand.source().join("AccumulationRegisters/Sales.xml");
    let generation = project.generation();
    let modified = fs::metadata(&path).unwrap().modified().unwrap();
    project
        .update_property(
            &attribute,
            &editing.properties.snapshot,
            editing.context_snapshot.as_deref(),
            &comment,
            &PropertyChange::Text {
                value: "keep legacy attribute".to_owned(),
            },
        )
        .unwrap();
    assert_eq!(project.generation(), generation);
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), modified);
    assert_eq!(fs::read_to_string(&path).unwrap(), register);
    assert!(project.property_editing(&attribute).unwrap().undo.is_none());
    project
        .update_property(
            &attribute,
            &editing.properties.snapshot,
            editing.context_snapshot.as_deref(),
            &comment,
            &PropertyChange::Text {
                value: "updated legacy comment".to_owned(),
            },
        )
        .unwrap();
    let updated = fs::read_to_string(&path).unwrap();
    assert_eq!(
        updated,
        register.replace("keep legacy attribute", "updated legacy comment")
    );
    // A rejected structural request must not discard unrelated scalar history.
    assert!(matches!(
        project.preview_object(&create_request(
            MetadataKind::Attribute,
            "Other",
            Some(owner)
        )),
        Err(ObjectError::Unsupported(MetadataKind::Attribute))
    ));
    for (undo, expected) in [(true, &register), (false, &updated)] {
        let now = project.property_editing(&attribute).unwrap();
        project
            .undo_property(&attribute, &now.properties.snapshot, None, undo)
            .unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), *expected);
    }
}

#[test]
fn accumulation_attribute_flags_and_synonym_preserve_the_string_type() {
    use crate::project::metadata_edit::PropertyChange;

    let (stand, register) = accumulation_field_stand();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let owner = id(MetadataKind::AccumulationRegister, "Sales", None);
    let attribute = id(MetadataKind::Attribute, "PriorState", Some(&owner));
    let file = stand.source().join("AccumulationRegisters/Sales.xml");
    for (name, before, after) in [
        ("Indexing", "DontIndex", "Index"),
        ("FillChecking", "DontCheck", "ShowError"),
        ("Synonym", "Прежнее состояние", "Состояние до записи"),
    ] {
        let editing = project.property_editing(&attribute).unwrap();
        let field = editing
            .properties
            .fields
            .iter()
            .find(|field| field.path[0].key.name == name)
            .unwrap();
        assert_eq!(field.value, before);
        if name == "Synonym" {
            assert_eq!(field.language.as_deref(), Some("ru"));
        }
        let expected = register.replace(before, after);
        let change = PropertyChange::Text {
            value: after.to_owned(),
        };
        let snapshot = &editing.properties.snapshot;
        let generation = project.generation();
        let plan = project
            .preview_property(&attribute, snapshot, None, &field.path, &change)
            .unwrap();
        assert_eq!(plan.files().count(), 1);
        assert_eq!(plan.replacements().len(), 1);
        assert_eq!(plan.output(), expected);
        assert_eq!(project.generation(), generation);
        assert_eq!(fs::read_to_string(&file).unwrap(), register);
        project
            .update_property(&attribute, snapshot, None, &field.path, &change)
            .unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), expected);
        let updated = project.property_editing(&attribute).unwrap();
        project
            .undo_property(&attribute, &updated.properties.snapshot, None, true)
            .unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), register);
    }
}

#[test]
fn accumulation_attribute_cannot_insert_a_missing_type() {
    use crate::project::{
        metadata_edit::{FieldStep, PropertyChange},
        metadata_model::PropertyKey,
        metadata_workspace::PropertyEditError,
    };

    let (stand, mut register) = accumulation_field_stand();
    let start = register.find("<Type ").unwrap();
    let end = register.find("</Type>").unwrap() + "</Type>".len();
    register.replace_range(start..end, "");
    let file = stand.source().join("AccumulationRegisters/Sales.xml");
    fs::write(&file, &register).unwrap();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let owner = id(MetadataKind::AccumulationRegister, "Sales", None);
    let attribute = id(MetadataKind::Attribute, "PriorState", Some(&owner));
    let editing = project.property_editing(&attribute).unwrap();
    assert!(editing.writable);
    let path = [FieldStep {
        key: PropertyKey {
            namespace: Some(xml::MD.to_owned()),
            name: "Type".to_owned(),
        },
        occurrence: 0,
    }];
    let change = PropertyChange::Types {
        keys: vec![PropertyKey {
            namespace: Some("http://www.w3.org/2001/XMLSchema".to_owned()),
            name: "boolean".to_owned(),
        }],
    };
    let snapshot = &editing.properties.snapshot;
    assert!(matches!(
        project.property_type_choices(&attribute, &path),
        Err(PropertyEditError::Edit(EditError::UnsupportedValue))
    ));
    assert!(matches!(
        project.preview_property(&attribute, snapshot, None, &path, &change),
        Err(PropertyEditError::Edit(EditError::UnsupportedValue))
    ));
    assert!(matches!(
        project.update_property(&attribute, snapshot, None, &path, &change),
        Err(PropertyEditError::Edit(EditError::UnsupportedValue))
    ));
    assert_eq!(fs::read_to_string(&file).unwrap(), register);
    assert!(project.property_editing(&attribute).unwrap().undo.is_none());
}

#[test]
fn accumulation_generic_guard_keeps_information_register_attribute_creation_and_copy() {
    let stand = Stand::new();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let owner = create_with_properties(
        project,
        MetadataKind::InformationRegister,
        "Records",
        None,
        &[],
    );
    assert!(
        project
            .object_schema(Some(&owner))
            .unwrap()
            .kinds
            .contains(&MetadataKind::Attribute)
    );
    let attribute =
        create_with_properties(project, MetadataKind::Attribute, "State", Some(&owner), &[]);
    let plan = project
        .preview_object(&copy_request(attribute, "OtherState"))
        .unwrap();
    project.preview_prepared_object(&plan.prepared).unwrap();
    let result = project.apply_object(&plan.prepared).unwrap();
    assert_eq!(
        result.object_id,
        Some(id(MetadataKind::Attribute, "OtherState", Some(&owner)))
    );
}

#[test]
fn owner_fields_reserve_disabled_standard_fields() {
    use crate::project::{metadata_rename::NameError, metadata_workspace::RenameError};
    let stand = Stand::new();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    for (owner_kind, field_kind, name) in [
        (
            MetadataKind::InformationRegister,
            MetadataKind::Resource,
            "Период",
        ),
        (
            MetadataKind::InformationRegister,
            MetadataKind::Dimension,
            "Recorder",
        ),
        (
            MetadataKind::Task,
            MetadataKind::AddressingAttribute,
            "Date",
        ),
        (
            MetadataKind::ChartOfAccounts,
            MetadataKind::AccountingFlag,
            "Description",
        ),
    ] {
        let owner =
            create_with_properties(project, owner_kind, field_kind.designer_tag(), None, &[]);
        let source = create_with_properties(project, field_kind, "Original", Some(&owner), &[]);
        assert!(
            matches!(
                project.preview_object(&create_request(field_kind, name, Some(owner.clone()))),
                Err(ObjectError::Name(NameError::ReservedProperty))
            ),
            "{owner_kind:?}/{field_kind:?}: {name}"
        );
        assert!(matches!(
            project.preview_object(&copy_request(source.clone(), name)),
            Err(ObjectError::Name(NameError::ReservedProperty))
        ));
        assert!(matches!(
            project.preview_rename(&source, name),
            Err(RenameError::Name(NameError::ReservedProperty))
        ));
        assert!(matches!(
            project.preview_object(&create_request(
                MetadataKind::Attribute,
                "original",
                Some(owner)
            )),
            Err(ObjectError::Collision(_))
        ));
    }
}

#[test]
fn subconto_flags_and_commands_keep_separate_namespaces() {
    let stand = Stand::new();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let owner = create_with_properties(project, MetadataKind::ChartOfAccounts, "Ledger", None, &[]);
    create_with_properties(
        project,
        MetadataKind::Attribute,
        "AttributeName",
        Some(&owner),
        &[],
    );
    create_with_properties(
        project,
        MetadataKind::AccountingFlag,
        "FlagName",
        Some(&owner),
        &[],
    );
    for name in ["Ref", "Description", "AttributeName", "FlagName"] {
        let flag = create_with_properties(
            project,
            MetadataKind::ExtDimensionAccountingFlag,
            name,
            Some(&owner),
            &[],
        );
        project
            .preview_rename(&flag, &format!("{name}Other"))
            .unwrap();
    }
    // The special namespace also remains separate when copying or renaming existing flags.
    let source = id(
        MetadataKind::ExtDimensionAccountingFlag,
        "Ref",
        Some(&owner),
    );
    project.preview_rename(&source, "Code").unwrap();
    let copied = project
        .preview_object(&copy_request(source, "DeletionMark"))
        .unwrap();
    project.apply_object(&copied.prepared).unwrap();
    let command = create_with_properties(project, MetadataKind::Command, "Ref", Some(&owner), &[]);
    project.preview_rename(&command, "Description").unwrap();
}

#[test]
fn fresh_module_properties_agree_with_the_structural_writer() {
    use crate::project::metadata_edit::ScalarSchema;

    let stand = Stand::new();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let (schema, context) = project.object_schema_with_context(None).unwrap();
    let kind = MetadataKind::CommonModule;
    let before = project.source_io_stats();
    assert!(
        project
            .object_initial_fields_for_schema(&schema, kind)
            .unwrap()
            .is_empty()
    );
    let properties = project
        .object_creation_properties(&schema, &context, kind)
        .unwrap();
    let after = project.source_io_stats();
    assert_eq!(after.xml_reads, before.xml_reads);
    assert_eq!(after.xml_bytes, before.xml_bytes);
    assert_eq!(after.directory_reads, before.directory_reads);
    assert_eq!(after.path_checks, before.path_checks);
    let request = create_request(kind, "Helpers", None);
    let preview = project.preview_object(&request).unwrap();
    let xml = preview
        .files
        .iter()
        .find(|file| file.path == Path::new("CommonModules/Helpers.xml"))
        .and_then(|file| file.after.as_deref())
        .unwrap();
    let doc = xml::document(std::str::from_utf8(xml).unwrap()).unwrap();
    for (key, property) in &properties {
        assert!(!property.required);
        let default = doc
            .descendants()
            .find(|node| node.has_tag_name((xml::MD, key.as_str())))
            .map(|node| node.text().unwrap_or_default());
        assert_eq!(property.default.as_deref(), default, "{key}");
        let values: Vec<&str> = match &property.schema {
            ScalarSchema::Boolean => ScalarSchema::BOOLEAN_VALUES.to_vec(),
            ScalarSchema::Enum { values, .. } => values.iter().map(String::as_str).collect(),
            ScalarSchema::Text { .. } => vec!["A&B"],
            other => panic!("unexpected module property {key}: {other:?}"),
        };
        for value in values {
            let plan = project.preview_object(&property_values(request.clone(), &[(key, value)]));
            assert!(plan.is_ok(), "{key}={value}: {:?}", plan.err());
        }
    }
    assert_eq!(properties["Server"].default.as_deref(), Some("true"));
    assert_eq!(properties["Global"].default.as_deref(), Some("false"));
    assert!(properties["ServerCall"].default.is_none());
    assert!(properties["Privileged"].default.is_none());
    for (key, value) in [("Server", "True"), ("ReturnValuesReuse", "Guess")] {
        assert!(
            project
                .preview_object(&property_values(request.clone(), &[(key, value)]))
                .is_err()
        );
    }
    assert!(!stand.source().join("CommonModules").exists());
}

#[test]
fn creation_properties_retain_numeric_limits_and_skip_inactive_writers() {
    use crate::project::metadata_edit::ScalarSchema;

    let stand = Stand::new();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let (schema, context) = project.object_schema_with_context(None).unwrap();
    let catalog = project
        .object_creation_properties(&schema, &context, MetadataKind::Catalog)
        .unwrap();
    assert!(matches!(
        catalog["DescriptionLength"].schema,
        ScalarSchema::Integer { min: 0, max: 150 }
    ));
    for key in [
        "HierarchyType",
        "LimitLevelCount",
        "LevelCount",
        "CodeLength",
    ] {
        assert!(!catalog.contains_key(key), "{key}");
    }
    let http = project
        .object_creation_properties(&schema, &context, MetadataKind::HTTPService)
        .unwrap();
    assert!(matches!(
        http["SessionMaxAge"].schema,
        ScalarSchema::UnsignedInteger {
            min: 0,
            max: u64::MAX
        }
    ));
    assert!(http["RootURL"].default.is_none());
    for (kind, key, valid, invalid) in [
        (MetadataKind::Catalog, "DescriptionLength", "150", "151"),
        (
            MetadataKind::HTTPService,
            "SessionMaxAge",
            "18446744073709551615",
            "18446744073709551616",
        ),
    ] {
        let request = create_request(kind, "Example", None);
        project
            .preview_object(&property_values(request.clone(), &[(key, valid)]))
            .unwrap();
        assert!(
            project
                .preview_object(&property_values(request, &[(key, invalid)]))
                .is_err()
        );
    }
}

#[test]
fn blank_form_and_catalog_use_native_identity_slots_and_shared_schema() {
    let stand = Stand::new();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    assert!(
        project
            .object_schema(None)
            .unwrap()
            .kinds
            .contains(&MetadataKind::DocumentNumerator)
    );
    for (kind, name) in [
        (MetadataKind::Catalog, "NewCatalog"),
        (MetadataKind::CommonForm, "NewForm"),
    ] {
        let plan = project
            .preview_object(&ObjectRequest::Create {
                kind,
                name: name.to_owned(),
                parent: None,
                template: None,
                property_values: BTreeMap::new(),
                property_references: BTreeMap::new(),
                property_types: BTreeMap::new(),
            })
            .unwrap();
        assert_eq!(
            plan.prepared.identities.len(),
            if kind == MetadataKind::Catalog { 11 } else { 1 }
        );
        project.apply_object(&plan.prepared).unwrap();
    }
    assert!(
        stand
            .source()
            .join("CommonForms/NewForm/Ext/Form.xml")
            .is_file()
    );
}

#[test]
fn new_form_command_bar_uses_configuration_script_variant_and_tracks_its_input() {
    for (variant, expected) in [
        (Some("Russian"), "ФормаКоманднаяПанель"),
        (Some("English"), "FormCommandBar"),
        (Some("Unknown"), "FormCommandBar"),
        (None, "FormCommandBar"),
    ] {
        let stand = Stand::new();
        let variant_property =
            variant.map_or_default(|value| format!("<ScriptVariant>{value}</ScriptVariant>"));
        stand.write(
            "Configuration.xml",
            &descriptor(
                "Configuration",
                "Demo",
                1,
                &variant_property,
                "<Document>Origin</Document><HTTPService>Api</HTTPService>",
            ),
        );
        let existing_path = stand
            .source()
            .join("Documents/Origin/Forms/Main/Ext/Form.xml");
        let existing = fs::read(&existing_path).unwrap();
        let mut workspace = stand.workspace();
        let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
        let owner = id(MetadataKind::Document, "Origin", None);
        for (kind, parent, path) in [
            (
                MetadataKind::CommonForm,
                None,
                "CommonForms/Created/Ext/Form.xml",
            ),
            (
                MetadataKind::Form,
                Some(&owner),
                "Documents/Origin/Forms/Created/Ext/Form.xml",
            ),
        ] {
            let request = ObjectRequest::Create {
                kind,
                name: "Created".into(),
                parent: parent.cloned(),
                template: None,
                property_values: BTreeMap::new(),
                property_references: BTreeMap::new(),
                property_types: BTreeMap::new(),
            };
            let plan = project.preview_object(&request).unwrap();
            project.apply_object(&plan.prepared).unwrap();
            let contents = fs::read_to_string(stand.source().join(path)).unwrap();
            assert!(contents.contains(&format!("<AutoCommandBar name=\"{expected}\" id=\"-1\"/>")));
        }
        assert_eq!(fs::read(existing_path).unwrap(), existing);
        let request = ObjectRequest::Create {
            kind: MetadataKind::Form,
            name: "Pending".into(),
            parent: Some(owner),
            template: None,
            property_values: BTreeMap::new(),
            property_references: BTreeMap::new(),
            property_types: BTreeMap::new(),
        };
        let plan = project.preview_object(&request).unwrap();
        let configuration_path = stand.source().join("Configuration.xml");
        let configuration = fs::read_to_string(&configuration_path).unwrap();
        fs::write(
            configuration_path,
            configuration.replace(
                "<Name>Demo</Name>",
                "<Name>Demo</Name><Comment>changed after preview</Comment>",
            ),
        )
        .unwrap();
        assert!(project.apply_object(&plan.prepared).is_err());
        assert!(
            !stand
                .source()
                .join("Documents/Origin/Forms/Pending/Ext/Form.xml")
                .exists()
        );
    }
}

#[test]
fn copied_http_service_requires_explicit_unique_property_override() {
    let stand = Stand::new();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let source = id(MetadataKind::HTTPService, "Api", None);
    assert!(
        matches!(project.preview_object(&copy_request(source.clone(), "Second")), Err(ObjectError::PropertyConflict { property, .. }) if property == "RootURL")
    );
    let request = ObjectRequest::Copy {
        source,
        name: "Second".to_owned(),
        parent: None,
        property_values: BTreeMap::from([("RootURL".to_owned(), "second".to_owned())]),
        property_references: BTreeMap::new(),
        property_types: BTreeMap::new(),
    };
    let plan = project.preview_object(&request).unwrap();
    project.apply_object(&plan.prepared).unwrap();
    assert!(
        fs::read_to_string(stand.source().join("HTTPServices/Second.xml"))
            .unwrap()
            .contains("<RootURL>second</RootURL>")
    );
}

#[test]
fn http_route_uniqueness_uses_only_its_immediate_service_owner() {
    let stand = Stand::new();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let service = id(MetadataKind::HTTPService, "Api", None);
    let schema = project.object_schema(Some(&service)).unwrap();
    assert_eq!(schema.unique_properties["url-template"], ["Template"]);
    let route = create_with_properties(
        project,
        MetadataKind::URLTemplate,
        "Route",
        Some(&service),
        &[("Template", "/native")],
    );
    let request = copy_request(route.clone(), "RouteTwin");
    assert!(matches!(
        project.preview_object(&request),
        Err(ObjectError::PropertyConflict { property, value, object })
            if property == "Template" && value == "/native" && object == route
    ));
    let plan = project
        .preview_object(&property_values(request, &[("Template", "/another")]))
        .unwrap();
    assert!(plan.inputs.contains(&PathBuf::from("HTTPServices/Api.xml")));
    project.apply_object(&plan.prepared).unwrap();
    create_with_properties(
        project,
        MetadataKind::URLTemplate,
        "CaseDistinct",
        Some(&service),
        &[("Template", "/NATIVE")],
    );
    let other = create_with_properties(project, MetadataKind::HTTPService, "Other", None, &[]);
    create_with_properties(
        project,
        MetadataKind::URLTemplate,
        "Route",
        Some(&other),
        &[("Template", "/native")],
    );
}

#[test]
fn http_method_uniqueness_uses_exact_sibling_ranges_and_declared_enum_choices() {
    use crate::project::metadata_objects::ObjectInitialChoices;
    let stand = Stand::new();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let service = id(MetadataKind::HTTPService, "Api", None);
    let first = create_with_properties(
        project,
        MetadataKind::URLTemplate,
        "First",
        Some(&service),
        &[("Template", "/first")],
    );
    let second = create_with_properties(
        project,
        MetadataKind::URLTemplate,
        "Second",
        Some(&service),
        &[("Template", "/second")],
    );
    assert_eq!(
        project
            .object_schema(Some(&first))
            .unwrap()
            .unique_properties["method"],
        ["HTTPMethod"]
    );
    let fields = project
        .object_initial_fields(Some(&first), MetadataKind::Method)
        .unwrap();
    let field = fields
        .iter()
        .find(|field| field.property == "HTTPMethod")
        .unwrap();
    assert!(matches!(
        &field.choices,
        ObjectInitialChoices::Values { domain, values }
            if domain == "HTTPMethod" && values.iter().any(|value| value == "GET")
                && values.iter().any(|value| value == "POST")
    ));
    let method = create_with_properties(
        project,
        MetadataKind::Method,
        "Read",
        Some(&first),
        &[("Handler", "HandleRequest"), ("HTTPMethod", "GET")],
    );
    for (name, value) in [("Read", "GET"), ("Write", "POST")] {
        create_with_properties(
            project,
            MetadataKind::Method,
            name,
            Some(&second),
            &[("Handler", "HandleRequest"), ("HTTPMethod", value)],
        );
    }
    let request = copy_request(method.clone(), "Write");
    assert!(matches!(
        project.preview_object(&request),
        Err(ObjectError::PropertyConflict { property, value, object })
            if property == "HTTPMethod" && value == "GET" && object == method
    ));
    let plan = project
        .preview_object(&property_values(request, &[("HTTPMethod", "POST")]))
        .unwrap();
    project.apply_object(&plan.prepared).unwrap();
    let request = property_values(copy_request(method, "Change"), &[("HTTPMethod", "PATCH")]);
    let plan = project.preview_object(&request).unwrap();
    let path = stand.source().join("HTTPServices/Api.xml");
    let changed = fs::read_to_string(&path)
        .unwrap()
        .replace("/second", "/changed");
    fs::write(&path, &changed).unwrap();
    assert!(matches!(
        project.apply_object(&plan.prepared),
        Err(ObjectError::Edit(EditError::Conflict))
    ));
    assert_eq!(fs::read_to_string(path).unwrap(), changed);
}

#[test]
fn omitted_http_fields_conflict_with_explicit_platform_defaults() {
    let stand = Stand::new();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let service = id(MetadataKind::HTTPService, "Api", None);
    let route = create_with_properties(
        project,
        MetadataKind::URLTemplate,
        "ImplicitRoute",
        Some(&service),
        &[],
    );
    let method = create_with_properties(
        project,
        MetadataKind::Method,
        "ImplicitMethod",
        Some(&route),
        &[("Handler", "HandleRequest")],
    );
    for (source, key, default) in [(&route, "Template", "/*"), (&method, "HTTPMethod", "GET")] {
        for values in [Vec::new(), vec![(key, default)]] {
            let request = property_values(copy_request(source.clone(), "Twin"), &values);
            assert!(matches!(
                project.preview_object(&request),
                Err(ObjectError::PropertyConflict { property, value, object })
                    if property == key && value == default && object == *source
            ));
        }
    }
    let request = property_values(copy_request(route, "EmptyRoute"), &[("Template", "")]);
    let plan = project.preview_object(&request).unwrap();
    let empty = project
        .apply_object(&plan.prepared)
        .unwrap()
        .object_id
        .unwrap();
    assert!(matches!(
        project.preview_object(&copy_request(empty.clone(), "EmptyTwin")),
        Err(ObjectError::PropertyConflict { property, value, object })
            if property == "Template" && value.is_empty() && object == empty
    ));
}

#[test]
fn reference_lists_edit_known_domains_and_insert_missing_optional_container() {
    use crate::project::metadata_edit::{PropertyChange, ScalarSchema};
    let stand = Stand::new();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let created = project
        .preview_object(&ObjectRequest::Create {
            kind: MetadataKind::InformationRegister,
            name: "Records".to_owned(),
            parent: None,
            template: None,
            property_values: BTreeMap::new(),
            property_references: BTreeMap::new(),
            property_types: BTreeMap::new(),
        })
        .unwrap();
    project.apply_object(&created.prepared).unwrap();
    let object = id(MetadataKind::Document, "Origin", None);
    let editing = project.property_editing(&object).unwrap();
    let field = editing
        .properties
        .fields
        .iter()
        .find(|field| field.path[0].key.name == "RegisterRecords")
        .unwrap();
    assert!(matches!(&field.schema, ScalarSchema::References { values, .. } if values.is_empty()));
    let path = field.path.clone();
    let change = PropertyChange::References {
        values: vec!["InformationRegister.Records".to_owned()],
    };
    project
        .update_property(&object, &editing.properties.snapshot, None, &path, &change)
        .unwrap();
    let editing = project.property_editing(&object).unwrap();
    assert!(editing.properties.fields.iter().any(|field| matches!(&field.schema, ScalarSchema::References { values, .. } if values == &["InformationRegister.Records"])));
    let before = fs::read(stand.source().join("Documents/Origin.xml")).unwrap();
    let invalid = PropertyChange::References {
        values: vec!["HTTPService.Api".to_owned()],
    };
    assert!(
        project
            .update_property(&object, &editing.properties.snapshot, None, &path, &invalid)
            .is_err()
    );
    assert_eq!(
        fs::read(stand.source().join("Documents/Origin.xml")).unwrap(),
        before
    );
    project
        .update_property(&object, &editing.properties.snapshot, None, &path, &change)
        .unwrap();
    assert_eq!(
        fs::read(stand.source().join("Documents/Origin.xml")).unwrap(),
        before
    );
}

#[test]
fn atomic_creation_uses_reference_writer_and_requires_native_semantic_fields() {
    let stand = Stand::new();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let catalog = project
        .preview_object(&ObjectRequest::Create {
            kind: MetadataKind::Catalog,
            name: "Products".to_owned(),
            parent: None,
            template: None,
            property_values: BTreeMap::new(),
            property_references: BTreeMap::new(),
            property_types: BTreeMap::new(),
        })
        .unwrap();
    project.apply_object(&catalog.prepared).unwrap();
    let mut request = ObjectRequest::Create {
        kind: MetadataKind::FunctionalOptionsParameter,
        name: "Filter".to_owned(),
        parent: None,
        template: None,
        property_values: BTreeMap::new(),
        property_references: BTreeMap::new(),
        property_types: BTreeMap::new(),
    };
    assert!(matches!(
        project.preview_object(&request),
        Err(ObjectError::Invalid {
            field: "Use",
            reason: "required_property"
        })
    ));
    if let ObjectRequest::Create {
        property_references,
        ..
    } = &mut request
    {
        property_references.insert("Use".to_owned(), vec!["Catalog.Products".to_owned()]);
    }
    let plan = project.preview_object(&request).unwrap();
    project.apply_object(&plan.prepared).unwrap();
    let output = fs::read_to_string(
        stand
            .source()
            .join("FunctionalOptionsParameters/Filter.xml"),
    )
    .unwrap();
    assert!(output.contains("Catalog.Products"));
    assert!(output.contains("MDObjectRef"));
}

#[test]
fn atomic_creation_uses_type_membership_and_checks_generated_targets() {
    use crate::project::metadata_model::PropertyKey;
    let stand = Stand::new();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let mut request = ObjectRequest::Create {
        kind: MetadataKind::EventSubscription,
        name: "BeforeWrite".to_owned(),
        parent: None,
        template: None,
        property_values: BTreeMap::from([
            ("Event".to_owned(), "BeforeWrite".to_owned()),
            (
                "Handler".to_owned(),
                "CommonModule.Handlers.BeforeWrite".to_owned(),
            ),
        ]),
        property_references: BTreeMap::new(),
        property_types: BTreeMap::from([(
            "Source".to_owned(),
            vec![PropertyKey {
                namespace: Some(crate::project::metadata_edit::types::CFG.to_owned()),
                name: "DocumentObject.Missing".to_owned(),
            }],
        )]),
    };
    assert!(project.preview_object(&request).is_err());
    if let ObjectRequest::Create { property_types, .. } = &mut request {
        property_types.get_mut("Source").unwrap()[0].name = "DocumentObject.Origin".to_owned();
    }
    let plan = project.preview_object(&request).unwrap();
    assert!(
        plan.inputs
            .iter()
            .any(|path| path == Path::new("Documents/Origin.xml"))
    );
    project.apply_object(&plan.prepared).unwrap();
    let object = id(MetadataKind::EventSubscription, "BeforeWrite", None);
    let editing = project.property_editing(&object).unwrap();
    let field = editing
        .properties
        .fields
        .iter()
        .find(|field| field.path.len() == 1 && field.path[0].key.name == "Source")
        .unwrap();
    let choices = project.property_type_choices(&object, &field.path).unwrap();
    assert!(
        choices
            .iter()
            .any(|choice| choice.key.name == "DocumentObject.Origin")
    );
    assert!(
        choices
            .iter()
            .any(|choice| choice.key.name == "CatalogObject")
    );
    assert!(!choices.iter().any(|choice| choice.key.name == "string"));
}

#[test]
fn copy_protects_read_dependencies_and_rechecks_them_under_batch_lease() {
    let stand = Stand::new();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let request = copy_request(id(MetadataKind::Document, "Origin", None), "Twin");
    let plan = project.preview_object(&request).unwrap();
    let module = stand.source().join("Documents/Origin/Ext/ObjectModule.bsl");
    let active = SourceLease::acquire(&stand.0, std::slice::from_ref(&module)).unwrap();
    assert!(matches!(
        project.preview_object(&request),
        Err(ObjectError::Edit(EditError::Busy))
    ));
    assert!(matches!(
        project.apply_object(&plan.prepared),
        Err(ObjectError::Edit(EditError::Busy))
    ));
    assert!(!stand.source().join("Documents/Twin.xml").exists());
    drop(active);
    let paths: Vec<_> = plan
        .inputs
        .iter()
        .map(|path| stand.source().join(path))
        .collect();
    let lease = SourceLease::acquire_batch(&stand.0, &paths).unwrap();
    plan.input_checks.verify(&stand.source()).unwrap();
    let added = stand.source().join("Documents/Origin/Ext/Added.bin");
    fs::write(&added, [0, 255]).unwrap();
    assert!(matches!(
        plan.input_checks.verify(&stand.source()),
        Err(ObjectError::Edit(EditError::Conflict))
    ));
    fs::remove_file(added).unwrap();
    plan.input_checks.verify(&stand.source()).unwrap();
    fs::write(&module, "// external editor wrote after preflight\n").unwrap();
    assert!(matches!(
        plan.input_checks.verify(&stand.source()),
        Err(ObjectError::Edit(EditError::Conflict))
    ));
    drop(lease);
    assert!(matches!(
        project.apply_object(&plan.prepared),
        Err(ObjectError::Edit(EditError::Conflict))
    ));
    assert!(!stand.source().join("Documents/Twin.xml").exists());
}

#[test]
fn nested_service_handlers_are_required_and_parameter_has_native_xdto_default() {
    use crate::project::metadata_edit::{ScalarSchema, initial_field};
    let stand = Stand::new();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let service = create_request(MetadataKind::WebService, "Service", None);
    let plan = project.preview_object(&service).unwrap();
    let service = project
        .apply_object(&plan.prepared)
        .unwrap()
        .object_id
        .unwrap();
    let route = create_request(
        MetadataKind::URLTemplate,
        "Route",
        Some(id(MetadataKind::HTTPService, "Api", None)),
    );
    let plan = project.preview_object(&route).unwrap();
    let route = project
        .apply_object(&plan.prepared)
        .unwrap()
        .object_id
        .unwrap();
    for (kind, name, parent, required) in [
        (
            MetadataKind::Operation,
            "Run",
            service.clone(),
            "ProcedureName",
        ),
        (MetadataKind::Method, "Get", route, "Handler"),
    ] {
        let schema = project.object_schema(Some(&parent)).unwrap();
        assert_eq!(schema.required_properties[kind.as_str()], [required]);
        assert!(matches!(
            initial_field(kind, required),
            Some(ScalarSchema::Text { domain: None })
        ));
        let mut request = create_request(kind, name, Some(parent));
        assert!(
            matches!(project.preview_object(&request), Err(ObjectError::Invalid { field, reason: "required_property" }) if field == required)
        );
        if let ObjectRequest::Create {
            property_values, ..
        } = &mut request
        {
            property_values.insert(required.to_owned(), "HandleRequest".to_owned());
        }
        let plan = project.preview_object(&request).unwrap();
        project.apply_object(&plan.prepared).unwrap();
    }
    let parameter = create_request(
        MetadataKind::Parameter,
        "Argument",
        Some(id(MetadataKind::Operation, "Run", Some(&service))),
    );
    let plan = project.preview_object(&parameter).unwrap();
    project.apply_object(&plan.prepared).unwrap();
    let input = fs::read_to_string(stand.source().join("WebServices/Service.xml")).unwrap();
    let parsed = roxmltree::Document::parse(&input).unwrap();
    let parameter = parsed
        .descendants()
        .find(|node| node.has_tag_name((xml::MD, "Parameter")))
        .unwrap();
    assert!(
        !parameter
            .descendants()
            .any(|node| node.has_tag_name((xml::MD, "Type")))
    );
    let value = parameter
        .descendants()
        .find(|node| node.has_tag_name((xml::MD, "XDTOValueType")))
        .unwrap();
    assert_eq!(value.text(), Some("xs:string"));
    assert_eq!(
        value.lookup_namespace_uri(Some("xs")),
        Some("http://www.w3.org/2001/XMLSchema")
    );
}

#[test]
fn journal_column_requires_declared_document_attributes_with_discoverable_choices() {
    use crate::project::metadata_objects::ObjectInitialChoices;
    let stand = Stand::new();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let mut journal = create_request(MetadataKind::DocumentJournal, "Journal", None);
    if let ObjectRequest::Create {
        property_references,
        ..
    } = &mut journal
    {
        property_references.insert(
            "RegisteredDocuments".to_owned(),
            vec!["Document.Origin".to_owned()],
        );
    }
    let plan = project.preview_object(&journal).unwrap();
    let journal = project
        .apply_object(&plan.prepared)
        .unwrap()
        .object_id
        .unwrap();
    let schema = project.object_schema(Some(&journal)).unwrap();
    assert_eq!(schema.required_properties["column"], ["References"]);
    assert_eq!(schema.reference_properties["column"], ["References"]);
    let fields = project
        .object_initial_fields(Some(&journal), MetadataKind::Column)
        .unwrap();
    let choices = fields
        .iter()
        .find(|field| field.property == "References")
        .unwrap();
    let ObjectInitialChoices::References { multiple, choices } = &choices.choices else {
        panic!("references selector required");
    };
    assert!(*multiple);
    assert!(
        choices
            .iter()
            .any(|choice| choice.value == "Document.Origin.Attribute.Self")
    );
    let mut column = create_request(MetadataKind::Column, "Value", Some(journal));
    assert!(matches!(
        project.preview_object(&column),
        Err(ObjectError::Invalid {
            field: "References",
            reason: "required_property"
        })
    ));
    if let ObjectRequest::Create {
        property_references,
        ..
    } = &mut column
    {
        property_references.insert("References".to_owned(), vec!["HTTPService.Api".to_owned()]);
    }
    assert!(project.preview_object(&column).is_err());
    if let ObjectRequest::Create {
        property_references,
        ..
    } = &mut column
    {
        property_references.insert(
            "References".to_owned(),
            vec!["Document.Origin.Attribute.Missing".to_owned()],
        );
    }
    assert!(project.preview_object(&column).is_err());
    if let ObjectRequest::Create {
        property_references,
        ..
    } = &mut column
    {
        property_references.insert(
            "References".to_owned(),
            vec!["Document.Origin.Attribute.Self".to_owned()],
        );
    }
    let plan = project.preview_object(&column).unwrap();
    project.apply_object(&plan.prepared).unwrap();
    let input = fs::read_to_string(stand.source().join("DocumentJournals/Journal.xml")).unwrap();
    let parsed = roxmltree::Document::parse(&input).unwrap();
    let value = parsed
        .descendants()
        .find(|node| {
            node.has_tag_name((xml::XR, "Item"))
                && node
                    .parent()
                    .is_some_and(|parent| parent.has_tag_name((xml::MD, "References")))
        })
        .unwrap();
    assert_eq!(value.text(), Some("Document.Origin.Attribute.Self"));
    let (prefix, name) = value
        .attribute(("http://www.w3.org/2001/XMLSchema-instance", "type"))
        .unwrap()
        .split_once(':')
        .unwrap();
    assert_eq!(name, "MDObjectRef");
    assert_eq!(value.lookup_namespace_uri(Some(prefix)), Some(xml::XR));
}

#[test]
fn deleting_an_inline_twin_preserves_same_named_declarations_in_other_owners() {
    let stand = Stand::new();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let request = create_request(MetadataKind::WebService, "Service", None);
    let plan = project.preview_object(&request).unwrap();
    let service = project
        .apply_object(&plan.prepared)
        .unwrap()
        .object_id
        .unwrap();
    let mut request = create_request(MetadataKind::Operation, "Run", Some(service));
    if let ObjectRequest::Create {
        property_values, ..
    } = &mut request
    {
        property_values.insert("ProcedureName".to_owned(), "HandleRequest".to_owned());
    }
    let plan = project.preview_object(&request).unwrap();
    let operation = project
        .apply_object(&plan.prepared)
        .unwrap()
        .object_id
        .unwrap();
    let request = create_request(MetadataKind::Parameter, "Argument", Some(operation.clone()));
    let plan = project.preview_object(&request).unwrap();
    let parameter = project
        .apply_object(&plan.prepared)
        .unwrap()
        .object_id
        .unwrap();
    let plan = project
        .preview_object(&copy_request(parameter, "ArgumentTwin"))
        .unwrap();
    let parameter_twin = project
        .apply_object(&plan.prepared)
        .unwrap()
        .object_id
        .unwrap();
    let plan = project
        .preview_object(&copy_request(operation, "RunTwin"))
        .unwrap();
    let other_operation = project
        .apply_object(&plan.prepared)
        .unwrap()
        .object_id
        .unwrap();
    let request = ObjectRequest::Delete {
        object: parameter_twin.clone(),
        force: false,
    };
    let plan = project.preview_object(&request).unwrap();
    assert!(
        plan.references.is_empty(),
        "another owner's local declaration is not an incoming reference: {:?}",
        plan.references
    );
    project.apply_object(&plan.prepared).unwrap();
    assert!(project.reveal_declared_object(&parameter_twin).is_err());
    let other_parameter = id(
        MetadataKind::Parameter,
        "ArgumentTwin",
        Some(&other_operation),
    );
    assert!(project.reveal_declared_object(&other_parameter).is_ok());
}

#[test]
fn modules_use_owner_roles_and_never_overwrite_existing_sources() {
    use crate::project::metadata_model::ModuleRole;
    let stand = Stand::new();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let owner = id(MetadataKind::Document, "Origin", None);
    let descriptor_before = fs::read(stand.source().join("Documents/Origin.xml")).unwrap();
    let object_before =
        fs::read(stand.source().join("Documents/Origin/Ext/ObjectModule.bsl")).unwrap();
    assert_eq!(
        project.object_schema(Some(&owner)).unwrap().module_roles,
        vec![ModuleRole::Manager]
    );
    let request = ObjectRequest::CreateModule {
        owner: owner.clone(),
        role: ModuleRole::Manager,
    };
    let plan = project.preview_object(&request).unwrap();
    assert!(plan.prepared.identities.is_empty());
    assert_eq!(plan.files.len(), 1);
    assert_eq!(
        plan.files[0].path,
        Path::new("Documents/Origin/Ext/ManagerModule.bsl")
    );
    assert!(!stand.source().join(&plan.files[0].path).exists());
    project.apply_object(&plan.prepared).unwrap();
    assert_eq!(
        fs::read(stand.source().join(&plan.files[0].path)).unwrap(),
        b""
    );
    assert_eq!(
        project.object_schema(Some(&owner)).unwrap().module_roles,
        Vec::<ModuleRole>::new()
    );
    for role in [
        ModuleRole::Manager,
        ModuleRole::Object,
        ModuleRole::Module,
        ModuleRole::RecordSet,
    ] {
        assert!(
            project
                .preview_object(&ObjectRequest::CreateModule {
                    owner: owner.clone(),
                    role
                })
                .is_err()
        );
    }
    assert_eq!(
        fs::read(stand.source().join("Documents/Origin.xml")).unwrap(),
        descriptor_before
    );
    assert_eq!(
        fs::read(stand.source().join("Documents/Origin/Ext/ObjectModule.bsl")).unwrap(),
        object_before
    );
}

#[test]
fn module_creation_preserves_binary_modules_and_rechecks_absence() {
    use crate::project::metadata_model::ModuleRole;
    let stand = Stand::new();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let owner = id(MetadataKind::Document, "Origin", None);
    let request = ObjectRequest::CreateModule {
        owner: owner.clone(),
        role: ModuleRole::Manager,
    };
    let plan = project.preview_object(&request).unwrap();
    stand.write("Documents/Origin/Ext/ManagerModule.bin", "protected binary");
    assert!(project.apply_object(&plan.prepared).is_err());
    assert_eq!(
        project.object_schema(Some(&owner)).unwrap().module_roles,
        Vec::<ModuleRole>::new()
    );
    assert!(
        !stand
            .source()
            .join("Documents/Origin/Ext/ManagerModule.bsl")
            .exists()
    );
    assert_eq!(
        fs::read(
            stand
                .source()
                .join("Documents/Origin/Ext/ManagerModule.bin")
        )
        .unwrap(),
        b"protected binary"
    );
}

#[test]
fn module_roles_cover_registers_forms_inline_commands_and_configuration() {
    use crate::project::metadata_model::ModuleRole;
    let stand = Stand::new();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let doc = id(MetadataKind::Document, "Origin", None);
    let form = id(MetadataKind::Form, "Main", Some(&doc));
    let command = create_with_properties(project, MetadataKind::Command, "Action", Some(&doc), &[]);
    let register = create_with_properties(
        project,
        MetadataKind::InformationRegister,
        "Data",
        None,
        &[],
    );
    let module = create_with_properties(project, MetadataKind::CommonModule, "Logic", None, &[]);
    for (owner, roles, paths) in [
        (
            id(MetadataKind::Configuration, "Demo", None),
            vec![
                ModuleRole::ManagedApplication,
                ModuleRole::OrdinaryApplication,
                ModuleRole::Session,
                ModuleRole::ExternalConnection,
            ],
            vec![
                "Ext/ManagedApplicationModule.bsl",
                "Ext/OrdinaryApplicationModule.bsl",
                "Ext/SessionModule.bsl",
                "Ext/ExternalConnectionModule.bsl",
            ],
        ),
        (
            register,
            vec![ModuleRole::Manager, ModuleRole::RecordSet],
            vec![
                "InformationRegisters/Data/Ext/ManagerModule.bsl",
                "InformationRegisters/Data/Ext/RecordSetModule.bsl",
            ],
        ),
        (
            command,
            vec![ModuleRole::Command],
            vec!["Documents/Origin/Commands/Action/Ext/CommandModule.bsl"],
        ),
        (
            form,
            vec![ModuleRole::Module],
            vec!["Documents/Origin/Forms/Main/Ext/Form/Module.bsl"],
        ),
        (
            module,
            vec![ModuleRole::Module],
            vec!["CommonModules/Logic/Ext/Module.bsl"],
        ),
    ] {
        assert_eq!(
            project.object_schema(Some(&owner)).unwrap().module_roles,
            roles
        );
        for (role, path) in roles.into_iter().zip(paths) {
            let plan = project
                .preview_object(&ObjectRequest::CreateModule {
                    owner: owner.clone(),
                    role,
                })
                .unwrap();
            assert_eq!(plan.files[0].path, Path::new(path));
            project.apply_object(&plan.prepared).unwrap();
            assert!(stand.source().join(path).is_file());
        }
        assert_eq!(
            project.object_schema(Some(&owner)).unwrap().module_roles,
            Vec::<ModuleRole>::new()
        );
    }
}

#[test]
fn module_creation_rechecks_source_permissions_and_descriptor_snapshot() {
    use crate::project::metadata_model::ModuleRole;
    let stand = Stand::new();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let request = ObjectRequest::CreateModule {
        owner: id(MetadataKind::Document, "Origin", None),
        role: ModuleRole::Manager,
    };
    let plan = project.preview_object(&request).unwrap();
    let path = stand.source().join("Documents/Origin.xml");
    let original = fs::read(&path).unwrap();
    fs::write(
        &path,
        format!("{}\n", String::from_utf8(original.clone()).unwrap()),
    )
    .unwrap();
    assert!(matches!(
        project.apply_object(&plan.prepared),
        Err(ObjectError::Edit(EditError::Conflict))
    ));
    fs::write(path, original).unwrap();
    stand.write("Ext/ParentConfigurations.bin", "invalid support rules");
    assert!(matches!(
        project.preview_object(&request),
        Err(ObjectError::Edit(EditError::ReadOnly))
    ));
    assert!(
        !stand
            .source()
            .join("Documents/Origin/Ext/ManagerModule.bsl")
            .exists()
    );
}

#[test]
fn external_modules_preserve_direct_and_wrapped_layouts() {
    use crate::project::metadata_model::{ModuleRole, NodeId};
    for wrapped in [false, true] {
        let stand = Stand::new();
        // Replace only this test's disposable source fixture.
        fs::remove_dir_all(stand.source()).unwrap();
        fs::write(stand.0.join("eska.toml"), "[project]\ntype='processing'\n").unwrap();
        stand.write(
            "External.xml",
            &descriptor("ExternalDataProcessor", "External", 11, "", ""),
        );
        if wrapped {
            fs::create_dir_all(stand.source().join("External/Forms")).unwrap();
        }
        let mut workspace = stand.workspace();
        let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
        let NodeId::Object(owner) = project.root().clone() else {
            panic!("root object");
        };
        assert_eq!(
            project.object_schema(Some(&owner)).unwrap().module_roles,
            vec![ModuleRole::Object]
        );
        let request = ObjectRequest::CreateModule {
            owner,
            role: ModuleRole::Object,
        };
        let plan = project.preview_object(&request).unwrap();
        assert_eq!(
            plan.files[0].path,
            Path::new(if wrapped {
                "External/Ext/ObjectModule.bsl"
            } else {
                "Ext/ObjectModule.bsl"
            })
        );
        project.apply_object(&plan.prepared).unwrap();
        assert!(stand.source().join(&plan.files[0].path).is_file());
    }
}

#[cfg(windows)]
mod windows;

#[test]
fn predefined_catalog_creation_edit_and_replay_are_checked() {
    use crate::project::metadata_edit::EditError;

    let stand = Stand::new();
    stand.write(
        "Configuration.xml",
        &descriptor(
            "Configuration",
            "Demo",
            1,
            "",
            "<Catalog>Goods</Catalog><ChartOfAccounts>Accounts</ChartOfAccounts>",
        ),
    );
    let owner = descriptor(
        "Catalog",
        "Goods",
        2,
        "<Hierarchical>true</Hierarchical><CodeLength>2</CodeLength><DescriptionLength>8</DescriptionLength><CodeType>Number</CodeType>",
        "",
    );
    stand.write("Catalogs/Goods.xml", &owner);
    stand.write(
        "ChartsOfAccounts/Accounts.xml",
        &descriptor("ChartOfAccounts", "Accounts", 3, "", ""),
    );
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let catalog = id(MetadataKind::Catalog, "Goods", None);
    let account = id(MetadataKind::ChartOfAccounts, "Accounts", None);
    let kind = MetadataKind::PredefinedItem;
    assert!(
        project
            .object_schema(Some(&catalog))
            .unwrap()
            .kinds
            .contains(&kind)
    );
    assert!(
        project
            .object_schema(Some(&account))
            .unwrap()
            .kinds
            .contains(&kind)
    );

    let request = property_values(
        create_request(kind, "Group", Some(catalog.clone())),
        &[("Description", "Группа"), ("IsFolder", "true")],
    );
    let first = project.preview_object(&request).unwrap();
    let file = stand.source().join("Catalogs/Goods/Ext/Predefined.xml");
    assert!(!file.exists());
    assert_eq!(first.files.len(), 1);
    let group = project
        .apply_object(&first.prepared)
        .unwrap()
        .object_id
        .unwrap();
    let request = property_values(
        create_request(kind, "Nested", Some(group.clone())),
        &[("Code", "12"), ("Description", "Склад &")],
    );
    let second = project.preview_object(&request).unwrap();
    let child = project
        .apply_object(&second.prepared)
        .unwrap()
        .object_id
        .unwrap();
    let original = fs::read_to_string(&file).unwrap();
    assert!(original.contains("Склад &amp;"));
    assert_eq!(child.parent().as_ref(), Some(&group));
    assert_eq!(
        fs::read_to_string(stand.source().join("Catalogs/Goods.xml")).unwrap(),
        owner
    );
    assert!(matches!(
        project.preview_object(&create_request(kind, "nEsTeD", Some(catalog.clone()))),
        Err(ObjectError::Collision(_))
    ));
    assert!(
        project
            .preview_object(&create_request(kind, "NotAFolder", Some(child.clone())))
            .is_err()
    );
    verify_predefined_edit_and_undo(project, &child, &file, &original);
    let stale = project
        .preview_object(&create_request(kind, "Stale", Some(catalog)))
        .unwrap();
    stand.write(
        "Catalogs/Goods.xml",
        &owner.replace("<CodeLength>2", "<CodeLength>1"),
    );
    assert!(matches!(
        project.apply_object(&stale.prepared),
        Err(ObjectError::Edit(EditError::Conflict))
    ));
    assert_eq!(fs::read_to_string(&file).unwrap(), original);
}

#[test]
fn predefined_rename_preserves_flat_references_hierarchy_and_exact_undo() {
    use crate::project::{metadata_edit::EditError, metadata_workspace::RenameError};
    let (stand, owner, files) = predefined_rename_fixture();
    let [(predefined, payload), (refs, document), (module, code)] = files
        .each_ref()
        .map(|(path, original)| (*path, original.as_str()));
    let originals = [(predefined, payload), (refs, document), (module, code)];
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let owner_id = id(MetadataKind::Catalog, "Goods", None);
    let group = id(MetadataKind::PredefinedItem, "Folder", Some(&owner_id));
    let child = id(MetadataKind::PredefinedItem, "Child", Some(&group));
    assert!(project.rename_available(&group));
    for collision in ["cHiLd", "sIBLING"] {
        assert!(matches!(
            project.preview_rename(&group, collision),
            Err(RenameError::Collision(_))
        ));
    }
    assert!(matches!(
        project.preview_rename(&group, "EmptyRef"),
        Err(RenameError::Name(
            crate::project::metadata_rename::NameError::ReservedProperty
        ))
    ));
    let plan = project.preview_rename(&group, "Renamed").unwrap();
    assert_eq!(plan.uuid, "aaaaaaaa-0000-4000-8000-000000000001");
    assert!(plan.issues.is_empty(), "{:?}", plan.issues);
    assert!(plan.moves.is_empty());
    assert_eq!(
        plan.files
            .iter()
            .map(|file| file.replacements.len())
            .sum::<usize>(),
        4
    );
    assert_eq!(
        fs::read_to_string(stand.source().join(predefined)).unwrap(),
        payload
    );
    assert!(matches!(
        project.apply_rename(&group, "Renamed", &plan.snapshot, false),
        Err(RenameError::ReviewRequired)
    ));
    stand.write(
        "Catalogs/Goods.xml",
        &format!("{owner}<!-- changed after preview -->"),
    );
    assert!(matches!(
        project.apply_rename(&group, "Renamed", &plan.snapshot, true),
        Err(RenameError::Edit(EditError::Conflict))
    ));
    stand.write("Catalogs/Goods.xml", &owner);
    project
        .apply_rename(&group, "Renamed", &plan.snapshot, true)
        .unwrap();
    assert_eq!(
        fs::read_to_string(stand.source().join(predefined)).unwrap(),
        payload.replace(">Folder</p:Name>", ">Renamed</p:Name>")
    );
    assert_eq!(
        fs::read_to_string(stand.source().join(refs)).unwrap(),
        document.replace("Goods.Folder</FillValue>", "Goods.Renamed</FillValue>")
    );
    assert_eq!(
        fs::read_to_string(stand.source().join(module)).unwrap(),
        code.replace("Goods.Folder;", "Goods.Renamed;")
    );
    let new_child = id(
        MetadataKind::PredefinedItem,
        "Child",
        Some(&plan.new_object_id),
    );
    assert!(project.reveal_declared_object(&child).is_err());
    assert_eq!(
        project
            .reveal_declared_object(&new_child)
            .unwrap()
            .uuid
            .as_deref(),
        Some("aaaaaaaa-0000-4000-8000-000000000002")
    );
    verify_renamed_predefined_replay(project, &stand, &group, &plan.new_object_id, originals);
}

fn verify_renamed_predefined_replay(
    project: &mut ProjectSession,
    stand: &Stand,
    group: &ObjectId,
    renamed: &ObjectId,
    originals: [(&str, &str); 3],
) {
    let (predefined, payload) = originals[0];
    let editing = project.property_editing(renamed).unwrap();
    project
        .undo_property(renamed, &editing.properties.snapshot, None, true)
        .unwrap();
    for (path, initial) in originals {
        assert_eq!(
            fs::read_to_string(stand.source().join(path)).unwrap(),
            initial
        );
    }
    let editing = project.property_editing(group).unwrap();
    project
        .undo_property(group, &editing.properties.snapshot, None, false)
        .unwrap();
    assert_eq!(
        fs::read_to_string(stand.source().join(predefined)).unwrap(),
        payload.replace(">Folder</p:Name>", ">Renamed</p:Name>")
    );
}

fn predefined_rename_fixture() -> (Stand, String, [(&'static str, String); 3]) {
    let stand = Stand::new();
    stand.write(
        "Configuration.xml",
        &descriptor(
            "Configuration",
            "Demo",
            1,
            "",
            "<Catalog>Goods</Catalog><Document>Origin</Document><HTTPService>Api</HTTPService>",
        ),
    );
    let owner = descriptor(
        "Catalog",
        "Goods",
        21,
        "<Hierarchical>true</Hierarchical>",
        "",
    );
    stand.write("Catalogs/Goods.xml", &owner);
    let predefined = "Catalogs/Goods/Ext/Predefined.xml";
    let payload = "\u{feff}<p:PredefinedData xmlns:p='http://v8.1c.ru/8.3/xcf/predef' xmlns:xsi='http://www.w3.org/2001/XMLSchema-instance' xsi:type='p:CatalogPredefinedItems' version='2.22'>\r\n<p:Item id='aaaaaaaa-0000-4000-8000-000000000001'><p:Name>Folder</p:Name><p:IsFolder>true</p:IsFolder><p:ChildItems><p:Item id='aaaaaaaa-0000-4000-8000-000000000002'><p:Name>Child</p:Name></p:Item></p:ChildItems></p:Item><p:Item id='aaaaaaaa-0000-4000-8000-000000000003'><p:Name>Sibling</p:Name></p:Item>\r\n</p:PredefinedData>\r\n";
    stand.write(predefined, payload);
    let refs = "Documents/Origin.xml";
    let document = descriptor(
        "Document",
        "Origin",
        2,
        "<Comment>Catalog.Goods.Folder</Comment>",
        "<Attribute uuid='00000000-0000-4000-8000-000000000023'><Properties><Name>Reference</Name><Type><v8:Type>cfg:CatalogRef.Goods</v8:Type></Type><FillValue xmlns:t='http://www.w3.org/2001/XMLSchema-instance' t:type='xr:DesignTimeRef'>Catalog.Goods.Folder</FillValue></Properties></Attribute>",
    );
    stand.write(refs, &document);
    let module = "Ext/ManagedApplicationModule.bsl";
    let code = "Procedure Run()\r\n A = Catalogs.Goods.Folder;\r\n B = Справочники.Goods.Folder;\r\n C = Catalogs.Goods.Child;\r\n D = PredefinedValue(\"Catalog.Goods.Folder\");\r\nEndProcedure\r\n";
    stand.write(module, code);

    (
        stand,
        owner,
        [
            (predefined, payload.to_owned()),
            (refs, document),
            (module, code.to_owned()),
        ],
    )
}

fn verify_predefined_edit_and_undo(
    project: &mut ProjectSession,
    child: &ObjectId,
    file: &Path,
    original: &str,
) {
    use crate::project::metadata_edit::{EditError, PropertyChange};
    use crate::project::metadata_workspace::PropertyEditError;
    let edit = project.property_editing(child).unwrap();
    assert!(edit.writable);
    assert_eq!(edit.properties.fields.len(), 2);
    let code = edit
        .properties
        .fields
        .iter()
        .find(|field| field.path[0].key.name == "Code")
        .unwrap()
        .path
        .clone();
    let change = |value: &str| PropertyChange::Text {
        value: value.to_owned(),
    };
    assert!(matches!(
        project.update_property(
            child,
            &edit.properties.snapshot,
            None,
            &code,
            &change("ABC")
        ),
        Err(PropertyEditError::Edit(EditError::InvalidValue))
    ));
    project
        .update_property(child, &edit.properties.snapshot, None, &code, &change("13"))
        .unwrap();
    assert!(fs::read_to_string(file).unwrap().contains(">13</Code>"));
    let updated = project.property_editing(child).unwrap();
    project
        .undo_property(child, &updated.properties.snapshot, None, true)
        .unwrap();
    assert_eq!(fs::read_to_string(file).unwrap(), original);
}

#[test]
fn extension_own_catalog_and_form_do_not_touch_adopted_objects() {
    let stand = extension_stand("Version8_3_27");
    let adopted_path = stand.source().join("Catalogs/ProbeOwner.xml");
    let adopted = fs::read(&adopted_path).unwrap();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let schema = project.object_schema(None).unwrap();
    assert_eq!(schema.kinds.len(), 12);
    assert_eq!(schema.operations, ["create"]);
    assert!(
        project
            .preview_object(&create_request(MetadataKind::Catalog, "NoPrefix", None))
            .is_err()
    );

    let new_catalog = create_with_properties(
        project,
        MetadataKind::Catalog,
        "F_Items",
        None,
        &[("Comment", "Наши данные")],
    );
    let new_form =
        create_with_properties(project, MetadataKind::Form, "Main", Some(&new_catalog), &[]);
    assert_eq!(new_form.parent(), Some(new_catalog.clone()));
    let table = create_with_properties(
        project,
        MetadataKind::TabularSection,
        "Строки",
        Some(&new_catalog),
        &[],
    );
    let column = create_with_properties(
        project,
        MetadataKind::Attribute,
        "Описание",
        Some(&table),
        &[],
    );
    assert_eq!(column.parent(), Some(table));
    assert!(
        stand
            .source()
            .join("Catalogs/F_Items/Forms/Main/Ext/Form.xml")
            .is_file()
    );
    let own = id(MetadataKind::Catalog, "F_OwnCatalog", None);
    assert!(
        project
            .object_schema(Some(&own))
            .unwrap()
            .kinds
            .contains(&MetadataKind::Form)
    );
    let adopted_id = id(MetadataKind::Catalog, "ProbeOwner", None);
    assert_eq!(
        project.object_schema(Some(&adopted_id)).unwrap().operations,
        [] as [&str; 0]
    );
    assert!(
        project
            .preview_object(&create_request(
                MetadataKind::Form,
                "Blocked",
                Some(adopted_id)
            ))
            .is_err()
    );
    assert!(
        project
            .preview_object(&copy_request(new_catalog, "F_Copy"))
            .is_err()
    );
    assert_eq!(fs::read(adopted_path).unwrap(), adopted);
}

#[test]
fn extension_own_common_module_adds_only_owned_empty_bsl() {
    use crate::project::metadata_model::ModuleRole;
    let stand = extension_stand("Version8_3_27");
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let module = create_with_properties(
        project,
        MetadataKind::CommonModule,
        "F_Utilities",
        None,
        &[],
    );
    let own = "CommonModules/F_Utilities.xml";
    let before = fs::read(stand.source().join(own)).unwrap();
    assert_eq!(
        project.object_schema(Some(&module)).unwrap().module_roles,
        [ModuleRole::Module]
    );
    let request = ObjectRequest::CreateModule {
        owner: module.clone(),
        role: ModuleRole::Module,
    };
    let plan = project.preview_object(&request).unwrap();
    assert_eq!(plan.files.len(), 1);
    let code = stand
        .source()
        .join("CommonModules/F_Utilities/Ext/Module.bsl");
    assert!(!code.exists());
    // A name matching the extension prefix must not override explicit base ownership.
    let descriptor = stand.source().join(own);
    let adopted = String::from_utf8(before.clone()).unwrap().replace(
        "<Properties>",
        "<Properties><ExtendedConfigurationObject>11111111-1111-4111-8111-111111111111</ExtendedConfigurationObject>",
    );
    fs::write(&descriptor, &adopted).unwrap();
    assert!(project.apply_object(&plan.prepared).is_err());
    assert!(project.preview_object(&request).is_err());
    assert_eq!(fs::read_to_string(&descriptor).unwrap(), adopted);
    assert!(!code.exists());
    fs::write(&descriptor, &before).unwrap();
    project.apply_object(&plan.prepared).unwrap();
    assert_eq!(fs::read(&code).unwrap(), b"");
    assert!(project.preview_object(&request).is_err());
    assert_eq!(fs::read(stand.source().join(own)).unwrap(), before);
}

#[test]
fn predefined_charts_use_their_native_payload_types_and_checked_fields() {
    let stand = predefined_chart_stand();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let kind = MetadataKind::PredefinedItem;
    let accounts = id(MetadataKind::ChartOfAccounts, "Ledger", None);
    let account = create_with_properties(
        project,
        kind,
        "First",
        Some(&accounts),
        &[
            ("AccountType", "Active"),
            ("OffBalance", "false"),
            ("Order", "01"),
            ("AccountingFlag.Currency", "true"),
        ],
    );
    let nested =
        create_with_properties(project, kind, "Second", Some(&account), &[("Order", "02")]);
    assert_eq!(nested.parent().as_ref(), Some(&account));
    let payload = stand
        .source()
        .join("ChartsOfAccounts/Ledger/Ext/Predefined.xml");
    let before = fs::read_to_string(&payload).unwrap();
    assert!(before.contains("xsi:type=\"ChartOfAccountsPredefinedItems\""));
    assert!(
        before.contains("<Flag ref=\"ChartOfAccounts.Ledger.AccountingFlag.Currency\">true</Flag>")
    );
    let bad = property_values(
        create_request(kind, "UnknownFlag", Some(accounts)),
        &[("AccountingFlag.Missing", "true")],
    );
    assert!(project.preview_object(&bad).is_err());
    let field = change_predefined_text(project, &account, "Flag", "false");
    assert_eq!(field.path[0].key.name, "AccountingFlags");
    assert!(
        fs::read_to_string(&payload)
            .unwrap()
            .contains("<Flag ref=\"ChartOfAccounts.Ledger.AccountingFlag.Currency\">false</Flag>")
    );

    let calculation = id(MetadataKind::ChartOfCalculationTypes, "Rates", None);
    let rate = create_with_properties(
        project,
        kind,
        "Main",
        Some(&calculation),
        &[("ActionPeriodIsBase", "true")],
    );
    let path = stand
        .source()
        .join("ChartsOfCalculationTypes/Rates/Ext/Predefined.xml");
    change_predefined_text(project, &rate, "Code", "12");
    let xml = fs::read_to_string(&path).unwrap();
    assert!(xml.contains("xsi:type=\"CalculationTypePredefinedItems\""));
    assert!(xml.contains("xsi:type=\"xs:decimal\">12</Code>"));
    assert!(xml.contains("<ActionPeriodIsBase>true</ActionPeriodIsBase>"));
    change_predefined_text(project, &rate, "Code", "");
    assert!(!fs::read_to_string(path).unwrap().contains("xs:decimal"));

    let characteristic = id(MetadataKind::ChartOfCharacteristicTypes, "Features", None);
    create_with_properties(project, kind, "Size", Some(&characteristic), &[]);
    let xml = fs::read_to_string(
        stand
            .source()
            .join("ChartsOfCharacteristicTypes/Features/Ext/Predefined.xml"),
    )
    .unwrap();
    let document = roxmltree::Document::parse(&xml).unwrap();
    let (key, namespace) = ("type", "http://www.w3.org/2001/XMLSchema-instance");
    assert_eq!(
        document.root_element().attribute((namespace, key)),
        Some("PlanOfCharacteristicKindPredefinedItems")
    );
    let ty = document
        .descendants()
        .find(|node| node.has_tag_name(("http://v8.1c.ru/8.1/data/core", "Type")))
        .unwrap();
    assert_eq!(ty.text(), Some("xs:string"));
    assert_eq!(
        ty.lookup_namespace_uri(Some("xs")),
        Some("http://www.w3.org/2001/XMLSchema")
    );
}

fn change_predefined_text(
    project: &mut ProjectSession,
    object: &ObjectId,
    field: &str,
    value: &str,
) -> crate::project::metadata_edit::EditableField {
    use crate::project::metadata_edit::PropertyChange;
    let snapshot = project.property_editing(object).unwrap().properties;
    let field = snapshot
        .fields
        .into_iter()
        .find(|item| item.path.last().unwrap().key.name == field)
        .unwrap();
    project
        .update_property(
            object,
            &snapshot.snapshot,
            None,
            &field.path,
            &PropertyChange::Text {
                value: value.to_owned(),
            },
        )
        .unwrap();
    field
}

fn predefined_chart_stand() -> Stand {
    let stand = Stand::new();
    stand.write("Configuration.xml", &descriptor("Configuration", "Demo", 1, "",
        "<ChartOfAccounts>Ledger</ChartOfAccounts><ChartOfCharacteristicTypes>Features</ChartOfCharacteristicTypes><ChartOfCalculationTypes>Rates</ChartOfCalculationTypes>"));
    stand.write("ChartsOfAccounts/Ledger.xml", &descriptor("ChartOfAccounts", "Ledger", 2, "<OrderLength>4</OrderLength>",
        "<AccountingFlag uuid=\"00000000-0000-4000-8000-000000000022\"><Properties><Name>Currency</Name></Properties></AccountingFlag>"));
    stand.write(
        "ChartsOfCalculationTypes/Rates.xml",
        &descriptor(
            "ChartOfCalculationTypes",
            "Rates",
            3,
            "<CodeType>Number</CodeType>",
            "",
        ),
    );
    let charter = descriptor(
        "ChartOfCharacteristicTypes",
        "Features",
        4,
        "<Type><v8:Type>xs:string</v8:Type></Type>",
        "",
    )
    .replacen(
        " xmlns:cfg=",
        " xmlns:xs=\"http://www.w3.org/2001/XMLSchema\" xmlns:cfg=",
        1,
    );
    stand.write("ChartsOfCharacteristicTypes/Features.xml", &charter);
    stand
}

fn extension_stand(version: &str) -> Stand {
    let stand = Stand::new();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/forms/native-owner-composition/first");
    for relative in [
        "Configuration.xml",
        "Catalogs/F_OwnCatalog.xml",
        "Catalogs/ProbeOwner.xml",
    ] {
        stand.write(
            relative,
            &fs::read_to_string(fixture.join(relative)).unwrap(),
        );
    }
    fs::write(stand.0.join("eska.toml"), "[project]\ntype='extension'\n").unwrap();
    let file = stand.source().join("Configuration.xml");
    let before = fs::read_to_string(&file).unwrap();
    fs::write(file, before.replace("Version8_3_27", version)).unwrap();
    stand
}

#[test]
fn xml_context_follows_extension_profile_before_watcher_refresh() {
    let stand = extension_stand("Version8_3_10");
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    assert_eq!(
        project.object_schema(None).unwrap().kinds,
        Vec::<MetadataKind>::new()
    );
    let path = "Configuration.xml";
    let xml = fs::read_to_string(stand.source().join(path))
        .unwrap()
        .replace("Version8_3_10", "Version8_3_27")
        .replace("2.20", "2.21");
    stand.write(path, &xml);
    let (schema, facts) = project.object_schema_with_context(None).unwrap();
    assert!(schema.kinds.contains(&MetadataKind::Document));
    assert!(!schema.kinds.contains(&MetadataKind::CommonModule));
    let facts = serde_json::json!(facts);
    assert_eq!(facts["compatibilityMode"], "Version8_3_27");
    assert_eq!(facts["rootXmlVersion"], "2.21");
}

#[test]
fn extension_compatibility_and_preview_agree_for_each_advertised_root_kind() {
    for (compatibility, expected) in [
        ("Version8_3_10", 0),
        ("Version8_3_11", 6),
        ("Version8_3_27", 12),
    ] {
        let stand = extension_stand(compatibility);
        let mut workspace = stand.workspace();
        let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
        let (schema, facts) = project.object_schema_with_context(None).unwrap();
        assert_eq!(serde_json::json!(facts)["compatibilityMode"], compatibility);
        assert_eq!(schema.kinds.len(), expected, "{compatibility}");
        for kind in schema.kinds {
            let name = format!("F_{}", kind.designer_tag());
            let created = create_with_properties(project, kind, &name, None, &[]);
            assert_eq!(created, id(kind, &name, None));
        }
    }
}

#[test]
fn external_data_tables_and_inline_fields_have_distinct_ownership() {
    use MetadataKind::{ExternalDataField, ExternalDataSource, ExternalDataTable};

    let stand = Stand::new();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let source = create_with_properties(project, ExternalDataSource, "Remote", None, &[]);
    let table = create_with_properties(
        project,
        ExternalDataTable,
        "Orders",
        Some(&source),
        &[("NameInDataSource", "public.orders")],
    );
    let table_path = stand
        .source()
        .join("ExternalDataSources/Remote/Tables/Orders.xml");
    let descriptor = fs::read_to_string(&table_path).unwrap();
    assert!(descriptor.contains("ExternalDataSourceTableObject.Remote.Orders"));
    assert!(descriptor.contains("<NameInDataSource>public.orders</NameInDataSource>"));
    let source_path = stand.source().join("ExternalDataSources/Remote.xml");
    let owner = fs::read(&source_path).unwrap();
    assert!(
        str::from_utf8(&owner)
            .unwrap()
            .contains("<Table>Orders</Table>")
    );

    let field = create_with_properties(
        project,
        ExternalDataField,
        "Title",
        Some(&table),
        &[("NameInDataSource", "display_name"), ("AllowNull", "true")],
    );
    assert_eq!(
        field.as_str(),
        "external-data-source:Remote/external-data-table:Orders/external-data-field:Title"
    );
    let xml = fs::read_to_string(table_path).unwrap();
    assert!(xml.contains("<NameInDataSource>display_name</NameInDataSource>"));
    assert!(xml.contains("<AllowNull>true</AllowNull>"));
    assert_eq!(fs::read(source_path).unwrap(), owner);
    assert!(matches!(
        project.preview_object(&create_request(ExternalDataField, "title", Some(table))),
        Err(ObjectError::Collision(_))
    ));
    assert!(matches!(
        project.preview_object(&create_request(ExternalDataField, "Other", Some(source))),
        Err(ObjectError::Unsupported(ExternalDataField))
    ));
}

#[test]
fn external_physical_table_can_start_in_nonobject_mode() {
    use MetadataKind::{ExternalDataSource, ExternalDataTable};

    let stand = Stand::new();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let source = create_with_properties(project, ExternalDataSource, "Remote", None, &[]);
    create_with_properties(
        project,
        ExternalDataTable,
        "Orders",
        Some(&source),
        &[
            ("NameInDataSource", "orders"),
            ("TableDataType", "NonobjectData"),
        ],
    );
    let path = stand
        .source()
        .join("ExternalDataSources/Remote/Tables/Orders.xml");
    let xml = fs::read_to_string(&path).unwrap();
    assert!(xml.contains("<TableDataType>NonobjectData</TableDataType>"));
    assert!(xml.contains("<TableType>Table</TableType>"));
}

#[test]
fn external_cube_and_dimension_table_own_their_descriptors_and_managers() {
    use crate::project::metadata_model::ModuleRole;
    use MetadataKind::{
        ExternalDataCube, ExternalDataField, ExternalDataSource, ExternalDimensionTable,
    };

    let stand = Stand::new();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let remote = create_with_properties(project, ExternalDataSource, "Remote", None, &[]);
    let cube = create_with_properties(
        project,
        ExternalDataCube,
        "Sales",
        Some(&remote),
        &[("NameInDataSource", "WarehouseCube")],
    );
    let dim = create_with_properties(
        project,
        ExternalDimensionTable,
        "Markets",
        Some(&cube),
        &[("NameInDataSource", "market")],
    );
    create_with_properties(project, ExternalDataField, "Title", Some(&dim), &[]);
    assert!(matches!(
        project.preview_object(&create_request(
            ExternalDimensionTable,
            "Wrong",
            Some(remote)
        )),
        Err(ObjectError::Unsupported(ExternalDimensionTable))
    ));
    let dir = stand.source().join("ExternalDataSources/Remote/Cubes");
    let descriptor = fs::read_to_string(dir.join("Sales.xml")).unwrap();
    assert!(descriptor.contains("<DimensionTable>Markets</DimensionTable>"));
    assert!(descriptor.contains("ExternalDataSourceCubeDimensionsTablesManager.Remote.Sales"));
    let descriptor = fs::read_to_string(dir.join("Sales/DimensionTables/Markets.xml")).unwrap();
    assert!(descriptor.contains("ExternalDataSourceCubeDimensionTableRef.Remote.Sales.Markets"));
    assert!(descriptor.contains("<Field uuid="));
    for (item, path) in [(cube, "Sales"), (dim, "Sales/DimensionTables/Markets")] {
        assert_eq!(
            project.object_schema(Some(&item)).unwrap().module_roles,
            [ModuleRole::Manager]
        );
        let plan = project
            .preview_object(&ObjectRequest::CreateModule {
                owner: item.clone(),
                role: ModuleRole::Manager,
            })
            .unwrap();
        project.apply_object(&plan.prepared).unwrap();
        assert!(dir.join(path).join("Ext/ManagerModule.bsl").is_file());
        assert_eq!(
            project.object_schema(Some(&item)).unwrap().module_roles,
            [] as [ModuleRole; 0]
        );
    }
}

#[test]
fn dimension_field_choices_and_preview_use_the_same_source_boundary() {
    use crate::project::{metadata_edit::PropertyChange, metadata_workspace::PropertyEditError};
    use MetadataKind::{
        ExternalDataCube, ExternalDataField, ExternalDataSource, ExternalDimensionTable,
    };

    let stand = Stand::new();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let table = |project: &mut ProjectSession, source: &ObjectId, cube: &str| {
        let cube = create_with_properties(
            project,
            ExternalDataCube,
            cube,
            Some(source),
            &[("NameInDataSource", "native_cube")],
        );
        create_with_properties(
            project,
            ExternalDimensionTable,
            "Places",
            Some(&cube),
            &[("NameInDataSource", "native_places")],
        )
    };
    let source = create_with_properties(project, ExternalDataSource, "Remote", None, &[]);
    let foreign = create_with_properties(project, ExternalDataSource, "Foreign", None, &[]);
    let owner = table(project, &source, "Sales");
    let target = table(project, &source, "Other");
    let unrelated = table(project, &foreign, "Other");
    let field = create_with_properties(project, ExternalDataField, "Title", Some(&owner), &[]);
    let editing = project.property_editing(&field).unwrap();
    let path = editing
        .properties
        .fields
        .iter()
        .find(|field| field.path.len() == 1 && field.path[0].key.name == "Type")
        .unwrap()
        .path
        .clone();
    let choices = project.property_type_choices(&field, &path).unwrap();
    let key_for = |table| crate::project::metadata_edit::type_sets::dimension_key(table).unwrap();
    assert!(
        [&owner, &target]
            .into_iter()
            .all(|id| { choices.iter().any(|choice| choice.key == key_for(id)) })
    );
    assert!(
        !choices
            .iter()
            .any(|choice| choice.key == key_for(&unrelated))
    );
    let preview = |project: &mut ProjectSession, id| {
        project.preview_property(
            &field,
            &editing.properties.snapshot,
            editing.context_snapshot.as_deref(),
            &path,
            &PropertyChange::Types {
                keys: vec![key_for(id)],
            },
        )
    };
    assert!(preview(project, &target).is_ok());
    assert!(matches!(
        preview(project, &unrelated),
        Err(PropertyEditError::Edit(EditError::InvalidValue))
    ));
}

#[test]
fn external_tables_choose_one_binding_without_executing_or_touching_other_tables() {
    use crate::project::metadata_edit::EditingDocument;
    let stand = Stand::new();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let source = create_request(MetadataKind::ExternalDataSource, "Remote", None);
    let plan = project.preview_object(&source).unwrap();
    let source = project
        .apply_object(&plan.prepared)
        .unwrap()
        .object_id
        .unwrap();
    let owner = stand.source().join("ExternalDataSources/Remote.xml");
    let owner_before = fs::read_to_string(&owner)
        .unwrap()
        .replace("version=\"2.20\"", "version=\"2.22\"");
    fs::write(&owner, &owner_before).unwrap();
    let request = |name: &str, entries: &[(&str, &str)]| {
        let mut request =
            create_request(MetadataKind::ExternalDataTable, name, Some(source.clone()));
        if let ObjectRequest::Create {
            property_values, ..
        } = &mut request
        {
            *property_values = entries
                .iter()
                .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
                .collect();
        }
        request
    };
    verify_external_table_creation_rejects_mixed_bindings(project, &request, &owner, &owner_before);
    let physical = request("Physical", &[("NameInDataSource", "public.source")]);
    let plan = project.preview_object(&physical).unwrap();
    project.apply_object(&plan.prepared).unwrap();
    let physical_file = stand
        .source()
        .join("ExternalDataSources/Remote/Tables/Physical.xml");
    let physical_bytes = fs::read(&physical_file).unwrap();
    let value = " public.f(&1)\n -- <preserve> ";
    let expression = request(
        "Expression",
        &[
            ("TableType", "Expression"),
            ("ExpressionInDataSource", value),
        ],
    );
    let plan = project.preview_object(&expression).unwrap();
    let path = stand
        .source()
        .join("ExternalDataSources/Remote/Tables/Expression.xml");
    assert!(!path.exists());
    let object = project
        .apply_object(&plan.prepared)
        .unwrap()
        .object_id
        .unwrap();
    let input = fs::read_to_string(&path).unwrap();
    let md = xml::document(&input).unwrap();
    assert_eq!(md.root_element().attribute("version"), Some("2.22"));
    let find = |name| {
        md.descendants()
            .find(|node| node.has_tag_name((xml::MD, name)))
            .unwrap()
            .text()
    };
    assert_eq!(find("TableType"), Some("Expression"));
    assert_eq!(find("TableDataType"), Some("NonobjectData"));
    assert_eq!(find("NameInDataSource"), None);
    assert_eq!(find("ExpressionInDataSource"), Some(value));
    let editing = EditingDocument {
        input: &input,
        id: &object,
        parent: Some(source.clone()),
        predefined: false,
        own_style_scalars: false,
        profile: crate::project::metadata_edit::EditingProfile::Base,
    };
    let schema = editing.inspect().unwrap();
    assert!(schema.fields.iter().any(|field| field.path[0].key.name == "ExpressionInDataSource" && field.value == value));
    assert!(!schema.fields.iter().any(|field| matches!(
        field.path[0].key.name.as_str(),
        "NameInDataSource" | "TableType" | "TableDataType"
    )));
    let mut copy = copy_request(object, "AnotherExpression");
    if let ObjectRequest::Copy {
        property_values, ..
    } = &mut copy
    {
        property_values.insert("TableType".into(), "Table".into());
    }
    assert!(project.preview_object(&copy).is_err());
    assert_eq!(fs::read(&physical_file).unwrap(), physical_bytes);
}

fn verify_external_table_creation_rejects_mixed_bindings(
    project: &mut ProjectSession,
    request: &impl Fn(&str, &[(&str, &str)]) -> ObjectRequest,
    owner: &Path,
    owner_before: &str,
) {
    for entries in [
        vec![("TableType", "View")],
        vec![("TableType", "Expression")],
        vec![
            ("TableType", "Expression"),
            ("ExpressionInDataSource", " \t "),
        ],
        vec![
            ("TableType", "Expression"),
            ("ExpressionInDataSource", "f(&1)"),
            ("NameInDataSource", "legacy"),
        ],
        vec![("TableType", "Table"), ("ExpressionInDataSource", "f(&1)")],
        vec![("ExpressionInDataSource", "f(&1)")],
        vec![
            ("TableType", "Expression"),
            ("ExpressionInDataSource", "f(&1)"),
            ("TableDataType", "ObjectData"),
        ],
    ] {
        assert!(
            project
                .preview_object(&request("Invalid", &entries))
                .is_err(),
            "{entries:?}"
        );
        assert_eq!(fs::read_to_string(owner).unwrap(), owner_before);
    }
}

#[test]
fn predefined_account_dimension_membership_checks_dependencies_and_replays() {
    use crate::project::metadata_edit::{
        EditError, PropertyChange, ScalarSchema, predefined_dimensions::DOMAIN,
    };
    use crate::project::metadata_workspace::PropertyEditError;
    let (stand, original) = subkonto_fixture();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let ledger = id(MetadataKind::ChartOfAccounts, "Ledger", None);
    let account = id(MetadataKind::PredefinedItem, "Stock", Some(&ledger));
    let editing = project.property_editing(&account).unwrap();
    let field = editing
        .properties
        .fields
        .iter()
        .find(|field| {
            matches!(&field.schema,
                ScalarSchema::References { domain, .. } if domain == DOMAIN
            )
        })
        .unwrap();
    let path = &field.path;
    let scope = editing.context_snapshot.as_deref();
    let material = "ChartOfCharacteristicTypes.Analytics.Material";
    let warehouse = "ChartOfCharacteristicTypes.Analytics.Warehouse";
    let group = "ChartOfCharacteristicTypes.Analytics.Folder";
    let foreign = "ChartOfCharacteristicTypes.Other.Warehouse";
    let choices = project.property_reference_choices(&account, path).unwrap();
    assert_eq!(
        choices
            .iter()
            .map(|item| item.value.as_str())
            .collect::<Vec<_>>(),
        [material, warehouse]
    );
    let change = |items: &[&str]| PropertyChange::References {
        values: items.iter().map(|item| (*item).to_owned()).collect(),
    };
    let preview = |project: &mut ProjectSession, items: &[&str], scope| {
        project.preview_property(
            &account,
            &editing.properties.snapshot,
            scope,
            path,
            &change(items),
        )
    };
    for values in [
        vec![group],
        vec![foreign],
        vec![material, material],
        vec![material, warehouse, group],
    ] {
        assert!(matches!(
            preview(project, &values, scope),
            Err(PropertyEditError::Edit(EditError::InvalidValue))
        ));
    }
    assert!(matches!(
        preview(project, &[warehouse], None),
        Err(PropertyEditError::Edit(EditError::ContextRequired))
    ));
    verify_subkonto_stale_scope(&stand, || {
        assert!(matches!(
            preview(project, &[warehouse], scope),
            Err(PropertyEditError::Edit(EditError::Conflict))
        ));
    });
    let target = stand
        .source()
        .join("ChartsOfAccounts/Ledger/Ext/Predefined.xml");
    let proposed = preview(project, &[warehouse, material], scope).unwrap();
    assert_eq!(fs::read_to_string(&target).unwrap(), original);
    assert!(
        proposed
            .output()
            .contains("ExtDimensionAccountingFlag.Quantity\">false")
    );
    assert!(proposed.output().contains(&format!(
        "<ExtDimensionType name='{material}'><Turnover>1</Turnover>"
    )));
    project
        .update_property(
            &account,
            &editing.properties.snapshot,
            scope,
            path,
            &change(&[warehouse, material]),
        )
        .unwrap();
    assert_eq!(fs::read_to_string(&target).unwrap(), proposed.output());
    verify_subkonto_removal_and_undo(
        project,
        &account,
        path,
        &target,
        &original,
        proposed.output(),
    );
}

fn verify_subkonto_removal_and_undo(
    project: &mut ProjectSession,
    account: &ObjectId,
    path: &[crate::project::metadata_edit::FieldStep],
    target: &Path,
    original: &str,
    proposed: &str,
) {
    use crate::project::metadata_edit::PropertyChange;
    let current = project.property_editing(account).unwrap();
    project
        .update_property(
            account,
            &current.properties.snapshot,
            current.context_snapshot.as_deref(),
            path,
            &PropertyChange::References {
                values: vec!["ChartOfCharacteristicTypes.Analytics.Material".to_owned()],
            },
        )
        .unwrap();
    let removed = project.property_editing(account).unwrap();
    project
        .undo_property(account, &removed.properties.snapshot, None, true)
        .unwrap();
    assert_eq!(fs::read_to_string(target).unwrap(), proposed);
    let added = project.property_editing(account).unwrap();
    project
        .undo_property(account, &added.properties.snapshot, None, true)
        .unwrap();
    assert_eq!(fs::read_to_string(target).unwrap(), original);
}

fn verify_subkonto_stale_scope(stand: &Stand, verify: impl FnOnce()) {
    let changed_chart = stand
        .source()
        .join("ChartsOfCharacteristicTypes/Analytics.xml");
    let chart_bytes = fs::read(&changed_chart).unwrap();
    let mut bytes = chart_bytes.clone();
    bytes.extend_from_slice(b"<!-- descriptor changed -->");
    fs::write(&changed_chart, bytes).unwrap();
    verify();
    fs::write(changed_chart, chart_bytes).unwrap();
}

fn subkonto_fixture() -> (Stand, String) {
    let stand = Stand::new();
    stand.write("Configuration.xml", &descriptor("Configuration", "Demo", 1, "",
        "<ChartOfAccounts>Ledger</ChartOfAccounts><ChartOfCharacteristicTypes>Analytics</ChartOfCharacteristicTypes>"));
    stand.write("ChartsOfAccounts/Ledger.xml", &descriptor("ChartOfAccounts", "Ledger", 11,
        "<ExtDimensionTypes>ChartOfCharacteristicTypes.Analytics</ExtDimensionTypes><MaxExtDimensionCount>2</MaxExtDimensionCount>",
        "<ExtDimensionAccountingFlag uuid='10000000-0000-4000-8000-000000000001'><Properties><Name>Quantity</Name></Properties></ExtDimensionAccountingFlag>"));
    stand.write(
        "ChartsOfCharacteristicTypes/Analytics.xml",
        &descriptor(
            "ChartOfCharacteristicTypes",
            "Analytics",
            12,
            "<Hierarchical>true</Hierarchical>",
            "",
        ),
    );
    let ns = crate::project::metadata_edit::predefined::NS;
    stand.write("ChartsOfCharacteristicTypes/Analytics/Ext/Predefined.xml", &format!(
        "<PredefinedData xmlns='{ns}' version='2.22'><Item id='aaaaaaaa-0000-4000-8000-000000000001'><Name>Material</Name><IsFolder>false</IsFolder></Item><Item id='aaaaaaaa-0000-4000-8000-000000000002'><Name>Folder</Name><IsFolder>true</IsFolder><ChildItems><Item id='aaaaaaaa-0000-4000-8000-000000000003'><Name>Warehouse</Name><IsFolder>false</IsFolder></Item></ChildItems></Item></PredefinedData>"));
    let account = format!(
        "\u{feff}<PredefinedData xmlns='{ns}' version='2.22'>\r\n<Item id='aaaaaaaa-0000-4000-8000-000000000004'><Name>Stock</Name><ExtDimensionTypes><ExtDimensionType name='ChartOfCharacteristicTypes.Analytics.Material'><Turnover>1</Turnover><AccountingFlags><Flag ref='ChartOfAccounts.Ledger.ExtDimensionAccountingFlag.Quantity'>true</Flag></AccountingFlags></ExtDimensionType></ExtDimensionTypes></Item><Item id='aaaaaaaa-0000-4000-8000-000000000005'><Name>Other</Name><ExtDimensionTypes/></Item>\r\n</PredefinedData>"
    );
    stand.write("ChartsOfAccounts/Ledger/Ext/Predefined.xml", &account);
    (stand, account)
}

#[test]
fn predefined_characteristic_types_respect_owner_qualifiers_and_restore_exact_bytes() {
    use crate::project::metadata_edit::{EditError, PropertyChange, ScalarSchema, TypeDomain};
    use crate::project::metadata_workspace::PropertyEditError;
    let (stand, owner, payload) = characteristic_type_fixture();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let chart = id(MetadataKind::ChartOfCharacteristicTypes, "Analytics", None);
    let item = id(MetadataKind::PredefinedItem, "Mixed", Some(&chart));
    let folder = id(MetadataKind::PredefinedItem, "Group", Some(&chart));
    let type_key = |name: &str| crate::project::metadata_model::PropertyKey {
        namespace: Some("http://www.w3.org/2001/XMLSchema".into()),
        name: name.into(),
    };
    let (number, string, other) = (type_key("decimal"), type_key("string"), type_key("boolean"));
    let editing = project.property_editing(&item).unwrap();
    let field = editing
        .properties
        .fields
        .iter()
        .find(|field| {
            matches!(
                field.schema,
                ScalarSchema::Types {
                    domain: TypeDomain::PredefinedCharacteristic,
                    ..
                }
            )
        })
        .unwrap();
    let scope = editing.context_snapshot.as_deref();
    assert!(
        project
            .property_editing(&folder)
            .unwrap()
            .properties
            .fields
            .iter()
            .all(|field| field.path[0].key.name != "Type")
    );
    assert_eq!(
        project
            .property_type_choices(&item, &field.path)
            .unwrap()
            .into_iter()
            .map(|choice| choice.key)
            .collect::<Vec<_>>(),
        [string.clone(), number.clone()]
    );
    let change = |keys| PropertyChange::Types { keys };
    for bad in [vec![], vec![other], vec![number.clone(), number.clone()]] {
        assert!(matches!(
            project.preview_property(
                &item,
                &editing.properties.snapshot,
                scope,
                &field.path,
                &change(bad)
            ),
            Err(PropertyEditError::Edit(EditError::InvalidValue))
        ));
    }
    stand.write(
        "ChartsOfCharacteristicTypes/Analytics.xml",
        &format!("{owner}<!-- changed -->"),
    );
    assert!(matches!(
        project.preview_property(
            &item,
            &editing.properties.snapshot,
            scope,
            &field.path,
            &change(vec![number.clone()])
        ),
        Err(PropertyEditError::Edit(EditError::Conflict))
    ));
    stand.write("ChartsOfCharacteristicTypes/Analytics.xml", &owner);
    let edit = |project: &mut ProjectSession, keys| {
        let now = project.property_editing(&item).unwrap();
        project
            .update_property(
                &item,
                &now.properties.snapshot,
                now.context_snapshot.as_deref(),
                &field.path,
                &change(keys),
            )
            .unwrap();
    };
    let file = stand
        .source()
        .join("ChartsOfCharacteristicTypes/Analytics/Ext/Predefined.xml");
    edit(project, vec![number.clone()]);
    let narrowed = fs::read_to_string(&file).unwrap();
    assert_eq!(narrowed, payload.replace("<c:Type>v:string</c:Type>", "").replace("<c:StringQualifiers><c:Length>12</c:Length><c:AllowedLength>Variable</c:AllowedLength></c:StringQualifiers>",""));
    edit(project, vec![number, string]);
    let expanded = fs::read_to_string(&file).unwrap();
    assert!(expanded.contains("<eskaCore:Length>60</eskaCore:Length>"));
    assert!(expanded.contains("<c:Digits>8</c:Digits>"));
    verify_characteristic_undo(project, &item, &file, [narrowed.as_str(), &payload]);
}

fn verify_characteristic_undo(
    project: &mut ProjectSession,
    item: &ObjectId,
    file: &Path,
    versions: [&str; 2],
) {
    for expected in versions {
        let now = project.property_editing(item).unwrap();
        project
            .undo_property(item, &now.properties.snapshot, None, true)
            .unwrap();
        assert_eq!(fs::read_to_string(file).unwrap(), expected);
    }
}

fn characteristic_type_fixture() -> (Stand, String, String) {
    let stand = Stand::new();
    stand.write(
        "Configuration.xml",
        &descriptor(
            "Configuration",
            "Demo",
            1,
            "",
            "<ChartOfCharacteristicTypes>Analytics</ChartOfCharacteristicTypes>",
        ),
    );
    let rule = "<Type xmlns:xs='http://www.w3.org/2001/XMLSchema'><v8:Type>xs:string</v8:Type><v8:Type>xs:decimal</v8:Type><v8:StringQualifiers><v8:Length>60</v8:Length><v8:AllowedLength>Variable</v8:AllowedLength></v8:StringQualifiers><v8:NumberQualifiers><v8:Digits>10</v8:Digits><v8:FractionDigits>2</v8:FractionDigits><v8:AllowedSign>Any</v8:AllowedSign></v8:NumberQualifiers></Type>";
    let owner = descriptor("ChartOfCharacteristicTypes", "Analytics", 8, rule, "");
    stand.write("ChartsOfCharacteristicTypes/Analytics.xml", &owner);
    let ns = crate::project::metadata_edit::predefined::NS;
    let payload = format!(
        "\u{feff}<PredefinedData xmlns='{ns}' xmlns:c='http://v8.1c.ru/8.1/data/core' xmlns:v='http://www.w3.org/2001/XMLSchema' xmlns:eskaValue='urn:shadowed' version='2.22'>\r\n<Item id='aaaaaaaa-0000-4000-8000-000000000001'><Name>Mixed</Name><Type><c:Type>v:string</c:Type><c:Type>v:decimal</c:Type><c:StringQualifiers><c:Length>12</c:Length><c:AllowedLength>Variable</c:AllowedLength></c:StringQualifiers><c:NumberQualifiers><c:Digits>8</c:Digits><c:FractionDigits>2</c:FractionDigits><c:AllowedSign>Any</c:AllowedSign></c:NumberQualifiers></Type><IsFolder>false</IsFolder></Item>\r\n<Item id='aaaaaaaa-0000-4000-8000-000000000002'><Name>Group</Name><Type/><IsFolder>true</IsFolder></Item>\r\n</PredefinedData>"
    );
    stand.write(
        "ChartsOfCharacteristicTypes/Analytics/Ext/Predefined.xml",
        &payload,
    );
    (stand, owner, payload)
}

#[test]
fn predefined_move_preserves_subtree_bytes_and_binds_the_destination() {
    use crate::project::{metadata_edit::EditError, metadata_workspace::RenameError};
    let (stand, owner, payload, subtree) = movable_predefined_fixture();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let catalog = id(MetadataKind::Catalog, "Goods", None);
    let predefined = MetadataKind::PredefinedItem;
    let old_group = id(predefined, "Old", Some(&catalog));
    let source = id(predefined, "Nested", Some(&old_group));
    let child = id(predefined, "Leaf", Some(&source));
    let target = id(predefined, "New", Some(&catalog));
    let wrong = id(predefined, "Scoped", Some(&catalog));
    let new_id = id(predefined, "Nested", Some(&target));
    let file = stand.source().join("Catalogs/Goods/Ext/Predefined.xml");

    let targets = project.predefined_move_targets(&source).unwrap();
    assert_eq!(
        targets
            .into_iter()
            .map(|target| target.id)
            .collect::<Vec<_>>(),
        [catalog.clone(), target.clone()]
    );
    assert!(matches!(
        project.preview_predefined_move(&source, &child),
        Err(RenameError::Edit(EditError::InvalidValue))
    ));
    assert!(matches!(
        project.preview_predefined_move(&source, &wrong),
        Err(RenameError::Edit(EditError::UnsupportedValue))
    ));
    let preview = project.preview_predefined_move(&source, &target).unwrap();
    assert!(preview.plan.moves.is_empty() && preview.plan.issues.is_empty());
    assert_eq!(preview.plan.new_object_id, new_id);
    assert_eq!(preview.plan.uuid, "aaaaaaaa-0000-4000-8000-000000000002");
    assert_eq!(fs::read_to_string(&file).unwrap(), payload);
    assert!(matches!(
        project.apply_predefined_move(&source, &catalog, &preview.token),
        Err(RenameError::Edit(EditError::Conflict))
    ));
    stand.write(
        "Catalogs/Goods.xml",
        &format!("{owner}<!-- changed after preview -->"),
    );
    assert!(matches!(
        project.apply_predefined_move(&source, &target, &preview.token),
        Err(RenameError::Edit(EditError::Conflict))
    ));
    stand.write("Catalogs/Goods.xml", &owner);
    // Unrelated project changes no longer force a scan or invalidate this local move's replay.
    stand.write(
        "Ext/ManagedApplicationModule.bsl",
        "Result = Catalogs.Goods.Nested;",
    );
    project
        .apply_predefined_move(&source, &target, &preview.token)
        .unwrap();
    let moved = payload.replacen(&subtree, "", 1).replace(
        "<ChildItems />",
        &format!("<ChildItems >{subtree}</ChildItems>"),
    );
    assert_eq!(fs::read_to_string(&file).unwrap(), moved);
    assert_eq!(
        project
            .reveal_declared_object(&id(predefined, "Leaf", Some(&new_id)))
            .unwrap()
            .uuid
            .as_deref(),
        Some("aaaaaaaa-0000-4000-8000-000000000003")
    );
    assert!(project.reveal_declared_object(&child).is_err());
    verify_predefined_move_replay(project, &stand, &source, &new_id, [&payload, &moved]);
}

fn verify_predefined_move_replay(
    project: &mut ProjectSession,
    stand: &Stand,
    source: &ObjectId,
    new_id: &ObjectId,
    bytes: [&str; 2],
) {
    let path = stand.source().join("Catalogs/Goods/Ext/Predefined.xml");
    let new = project.property_editing(new_id).unwrap();
    stand.write(
        "Ext/ManagedApplicationModule.bsl",
        "Result = Catalogs.Goods.Leaf;",
    );
    let replay = project
        .undo_property(new_id, &new.properties.snapshot, None, true)
        .unwrap();
    assert_eq!(&replay.object_id, source);
    assert_eq!(fs::read_to_string(&path).unwrap(), bytes[0]);
    let old = project.property_editing(source).unwrap();
    project
        .undo_property(source, &old.properties.snapshot, None, false)
        .unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), bytes[1]);
    assert_eq!(
        fs::read_to_string(stand.source().join("Ext/ManagedApplicationModule.bsl")).unwrap(),
        "Result = Catalogs.Goods.Leaf;"
    );
}

fn movable_predefined_fixture() -> (Stand, String, String, String) {
    let stand = Stand::new();
    stand.write(
        "Configuration.xml",
        &descriptor("Configuration", "Demo", 1, "", "<Catalog>Goods</Catalog>"),
    );
    let owner = descriptor(
        "Catalog",
        "Goods",
        5,
        "<Hierarchical>true</Hierarchical>",
        "",
    );
    stand.write("Catalogs/Goods.xml", &owner);
    let subtree = "<Item id='aaaaaaaa-0000-4000-8000-000000000002'><Name>Nested</Name><IsFolder>true</IsFolder><ChildItems><Item id='aaaaaaaa-0000-4000-8000-000000000003'><Name>Leaf</Name><Code>01</Code><IsFolder>false</IsFolder></Item></ChildItems></Item>".to_owned();
    let ns = crate::project::metadata_edit::predefined::NS;
    let payload = format!(
        "\u{feff}<PredefinedData xmlns='{ns}' version='2.22'>\r\n<Item id='aaaaaaaa-0000-4000-8000-000000000001'><Name>Old</Name><IsFolder>true</IsFolder><ChildItems>{subtree}</ChildItems></Item>\r\n<Item id='aaaaaaaa-0000-4000-8000-000000000004'><Name>New</Name><IsFolder>true</IsFolder><ChildItems /></Item>\r\n<Item xmlns:alias='urn:other' id='aaaaaaaa-0000-4000-8000-000000000005'><Name>Scoped</Name><IsFolder>true</IsFolder></Item>\r\n</PredefinedData>"
    );
    stand.write("Catalogs/Goods/Ext/Predefined.xml", &payload);
    (stand, owner, payload, subtree)
}

#[test]
fn predefined_delete_blocks_groups_references_and_force() {
    let (stand, _, [(predefined, payload), (refs, document), (module, code)]) =
        predefined_rename_fixture();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let owner = id(MetadataKind::Catalog, "Goods", None);
    let kind = MetadataKind::PredefinedItem;
    let group = id(kind, "Folder", Some(&owner));
    let child = id(kind, "Child", Some(&group));
    let request = |object, force| ObjectRequest::Delete { object, force };
    assert!(matches!(
        project.preview_object(&request(group, false)),
        Err(ObjectError::Invalid {
            reason: "predefined_has_children",
            ..
        })
    ));
    assert!(matches!(
        project.preview_object(&request(child.clone(), true)),
        Err(ObjectError::Invalid {
            reason: "predefined_force_not_allowed",
            ..
        })
    ));
    stand.write(
        refs,
        &document.replace(
            ">Catalog.Goods.Folder</FillValue>",
            ">Catalog.Goods.Child</FillValue>",
        ),
    );
    let plan = project.preview_object(&request(child, false)).unwrap();
    assert!(
        plan.references
            .iter()
            .any(|item| item.path == Path::new(refs) && item.confirmed)
    );
    assert!(
        plan.references
            .iter()
            .any(|item| item.path == Path::new(module) && item.confirmed)
    );
    assert!(matches!(
        project.apply_object(&plan.prepared),
        Err(ObjectError::ReviewRequired(_))
    ));
    for (path, expected) in [
        (predefined, payload),
        (
            refs,
            document.replace(
                ">Catalog.Goods.Folder</FillValue>",
                ">Catalog.Goods.Child</FillValue>",
            ),
        ),
        (module, code),
    ] {
        assert_eq!(
            fs::read_to_string(stand.source().join(path)).unwrap(),
            expected
        );
    }
}

#[test]
fn predefined_delete_changes_only_the_exact_item_and_refuses_new_opaque_inputs() {
    let (stand, owner_xml, [(predefined, payload), _, _]) = predefined_rename_fixture();
    let original_config = fs::read(stand.source().join("Configuration.xml")).unwrap();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let owner = id(MetadataKind::Catalog, "Goods", None);
    let item = id(MetadataKind::PredefinedItem, "Sibling", Some(&owner));
    let request = ObjectRequest::Delete {
        object: item,
        force: false,
    };
    let plan = project.preview_object(&request).unwrap();
    assert!(plan.references.is_empty(), "{:?}", plan.references);
    assert_eq!(plan.files.len(), 1);
    let opaque = "Documents/Origin/Forms/Main/Ext/Form.bin";
    stand.write(opaque, "synthetic opaque content");
    assert!(matches!(
        project.apply_object(&plan.prepared),
        Err(ObjectError::Edit(EditError::Conflict))
    ));
    let blocked = project.preview_object(&request).unwrap();
    assert!(
        blocked
            .references
            .iter()
            .any(|item| item.path == Path::new(opaque)
                && !item.confirmed
                && item.reason == "opaque_binary")
    );
    assert!(matches!(
        project.apply_object(&blocked.prepared),
        Err(ObjectError::ReviewRequired(_))
    ));
    fs::remove_file(stand.source().join(opaque)).unwrap();
    project.apply_object(&plan.prepared).unwrap();
    assert_eq!(
        fs::read_to_string(stand.source().join(predefined)).unwrap(),
        payload.replace(
            "<p:Item id='aaaaaaaa-0000-4000-8000-000000000003'><p:Name>Sibling</p:Name></p:Item>",
            ""
        )
    );
    assert_eq!(
        fs::read(stand.source().join("Configuration.xml")).unwrap(),
        original_config
    );
    assert_eq!(
        fs::read_to_string(stand.source().join("Catalogs/Goods.xml")).unwrap(),
        owner_xml
    );
}

#[test]
fn predefined_delete_reports_native_subkonto_as_a_confirmed_reference() {
    let (stand, account) = subkonto_fixture();
    let account_path = "ChartsOfAccounts/Ledger/Ext/Predefined.xml";
    stand.write(account_path, &account.replacen(
        " version='2.22'",
        " xmlns:xsi='http://www.w3.org/2001/XMLSchema-instance' xsi:type='ChartOfAccountsPredefinedItems' version='2.22'",
        1,
    ));
    let owner = id(MetadataKind::ChartOfCharacteristicTypes, "Analytics", None);
    let item = id(MetadataKind::PredefinedItem, "Material", Some(&owner));
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let request = ObjectRequest::Delete {
        object: item,
        force: false,
    };
    let plan = project.preview_object(&request).unwrap();
    assert!(
        plan.references
            .iter()
            .any(|item| item.confirmed && item.path == Path::new(account_path))
    );
    assert!(matches!(
        project.apply_object(&plan.prepared),
        Err(ObjectError::ReviewRequired(_))
    ));
    stand.write(account_path, &account);
    let untyped = project.preview_object(&request).unwrap();
    assert!(
        untyped
            .references
            .iter()
            .any(|item| !item.confirmed && item.path == Path::new(account_path))
    );
    assert!(matches!(
        project.apply_object(&untyped.prepared),
        Err(ObjectError::ReviewRequired(_))
    ));
}

#[test]
fn calculation_rename_updates_relations_and_delete_refuses_links_in_other_plans() {
    let stand = predefined_chart_stand();
    let config = fs::read_to_string(stand.source().join("Configuration.xml")).unwrap();
    stand.write(
        "Configuration.xml",
        &config.replace(
            "</ChildObjects>",
            "<ChartOfCalculationTypes>Bonus</ChartOfCalculationTypes></ChildObjects>",
        ),
    );
    stand.write(
        "ChartsOfCalculationTypes/Bonus.xml",
        &descriptor("ChartOfCalculationTypes", "Bonus", 30, "", ""),
    );
    let ns = crate::project::metadata_edit::predefined::NS;
    let header = format!(
        "<PredefinedData xmlns='{ns}' xmlns:xsi='http://www.w3.org/2001/XMLSchema-instance' xsi:type='CalculationTypePredefinedItems' version='2.20'>"
    );
    let linked = "<Item id='aaaaaaaa-0000-4000-8000-000000000001'><Name>Salary</Name></Item>";
    let spare = "<Item id='aaaaaaaa-0000-4000-8000-000000000002'><Name>Spare</Name></Item>";
    let rate_path = "ChartsOfCalculationTypes/Rates/Ext/Predefined.xml";
    let bonus_path = "ChartsOfCalculationTypes/Bonus/Ext/Predefined.xml";
    let before = format!("{header}\r\n{linked}{spare}</PredefinedData>");
    let list = "<CalculationType>ChartOfCalculationTypes.Rates.Salary</CalculationType>";
    let bonus = format!(
        "{header}<Item id='aaaaaaaa-0000-4000-8000-000000000003'><Name>Annual</Name><Base>{list}</Base><Leading>{list}</Leading></Item></PredefinedData>"
    );
    stand.write(rate_path, &before);
    stand.write(bonus_path, &bonus);
    stand.write("Ext/ParentConfigurations.bin", "{6,0,0,0,0,0}");
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let owner = id(MetadataKind::ChartOfCalculationTypes, "Rates", None);
    let kind = MetadataKind::PredefinedItem;
    let delete = |name| ObjectRequest::Delete {
        object: id(kind, name, Some(&owner)),
        force: false,
    };
    let blocked = project.preview_object(&delete("Salary")).unwrap();
    assert_eq!(blocked.references.len(), 2);
    assert!(
        blocked
            .references
            .iter()
            .all(|item| item.confirmed && item.path == Path::new(bonus_path))
    );
    assert!(matches!(
        project.apply_object(&blocked.prepared),
        Err(ObjectError::ReviewRequired(_))
    ));
    assert_eq!(
        fs::read_to_string(stand.source().join(rate_path)).unwrap(),
        before
    );
    let salary = id(kind, "Salary", Some(&owner));
    let rename = project.preview_rename(&salary, "Monthly").unwrap();
    project
        .apply_rename(&salary, "Monthly", &rename.snapshot, false)
        .unwrap();
    assert_eq!(
        fs::read_to_string(stand.source().join(bonus_path)).unwrap(),
        bonus.replace(".Salary", ".Monthly")
    );
    assert_eq!(
        project
            .preview_object(&delete("Monthly"))
            .unwrap()
            .references
            .len(),
        2
    );
    let free = project.preview_object(&delete("Spare")).unwrap();
    assert!(free.references.is_empty(), "{:?}", free.references);
    project.apply_object(&free.prepared).unwrap();
    assert_eq!(
        fs::read_to_string(stand.source().join(rate_path)).unwrap(),
        before.replace(spare, "").replace(">Salary<", ">Monthly<")
    );
    assert_eq!(
        fs::read_to_string(stand.source().join("Ext/ParentConfigurations.bin")).unwrap(),
        "{6,0,0,0,0,0}"
    );
}

fn calculation_base_fixture() -> (Stand, String) {
    let stand = predefined_chart_stand();
    let config = fs::read_to_string(stand.source().join("Configuration.xml")).unwrap();
    stand.write("Configuration.xml", &config.replace(
        "</ChildObjects>",
        "<ChartOfCalculationTypes>Other</ChartOfCalculationTypes><ChartOfCalculationTypes>Outside</ChartOfCalculationTypes></ChildObjects>",
    ));
    for (name, uuid) in [("Other", 31), ("Outside", 32)] {
        stand.write(
            &format!("ChartsOfCalculationTypes/{name}.xml"),
            &descriptor("ChartOfCalculationTypes", name, uuid, "", ""),
        );
    }
    let properties = "<DependenceOnCalculationTypes>OnActionPeriod</DependenceOnCalculationTypes><BaseCalculationTypes><xr:Item xmlns:xsi='http://www.w3.org/2001/XMLSchema-instance' xsi:type='xr:MDObjectRef'>ChartOfCalculationTypes.Rates</xr:Item><xr:Item xmlns:xsi='http://www.w3.org/2001/XMLSchema-instance' xsi:type='xr:MDObjectRef'>ChartOfCalculationTypes.Other</xr:Item></BaseCalculationTypes>";
    stand.write(
        "ChartsOfCalculationTypes/Rates.xml",
        &descriptor("ChartOfCalculationTypes", "Rates", 3, properties, ""),
    );
    let ns = crate::project::metadata_edit::predefined::NS;
    let header = format!(
        "<PredefinedData xmlns='{ns}' xmlns:xsi='http://www.w3.org/2001/XMLSchema-instance' xsi:type='CalculationTypePredefinedItems' version='2.20'>"
    );
    let original = format!(
        "\u{feff}{header}\r\n<Item id='aaaaaaaa-0000-4000-8000-000000000001'><Name>Bonus</Name><Base><CalculationType>ChartOfCalculationTypes.Rates.Salary</CalculationType></Base><Leading><CalculationType>ChartOfCalculationTypes.Rates.Leave</CalculationType></Leading><Displaced><CalculationType>ChartOfCalculationTypes.Rates.Leave</CalculationType></Displaced></Item><Item id='aaaaaaaa-0000-4000-8000-000000000002'><Name>Salary</Name></Item><Item id='aaaaaaaa-0000-4000-8000-000000000003'><Name>Leave</Name></Item>\r\n</PredefinedData>"
    );
    stand.write(
        "ChartsOfCalculationTypes/Rates/Ext/Predefined.xml",
        &original,
    );
    for (plan, uuid) in [("Other", "11"), ("Outside", "12")] {
        stand.write(&format!("ChartsOfCalculationTypes/{plan}/Ext/Predefined.xml"), &format!("{header}<Item id='aaaaaaaa-0000-4000-8000-0000000000{uuid}'><Name>Salary</Name></Item></PredefinedData>"));
    }
    (stand, original)
}

#[test]
fn predefined_calculation_links_uses_declared_plans_and_rejects_stale_choices() {
    use crate::project::{
        metadata_edit::{PropertyChange, predefined_calculation_links::DOMAIN},
        metadata_workspace::PropertyEditError,
    };
    let (stand, original) = calculation_base_fixture();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let rates = id(MetadataKind::ChartOfCalculationTypes, "Rates", None);
    let item = id(MetadataKind::PredefinedItem, "Bonus", Some(&rates));
    let state = project.property_editing(&item).unwrap();
    let field = state.properties.fields.iter().find(|field| matches!(&field.schema,
        crate::project::metadata_edit::ScalarSchema::References { domain, .. } if domain == DOMAIN
    )).unwrap();
    let choices = project
        .property_reference_choices(&item, &field.path)
        .unwrap();
    assert_eq!(
        choices
            .iter()
            .map(|choice| choice.value.as_str())
            .collect::<Vec<_>>(),
        [
            "ChartOfCalculationTypes.Other.Salary",
            "ChartOfCalculationTypes.Rates.Leave",
            "ChartOfCalculationTypes.Rates.Salary",
        ]
    );
    let change = |items: &[&str]| PropertyChange::References {
        values: items.iter().map(|value| (*value).to_owned()).collect(),
    };
    let preview = |project: &mut ProjectSession, items: &[&str], token| {
        project.preview_property(
            &item,
            &state.properties.snapshot,
            token,
            &field.path,
            &change(items),
        )
    };
    let token = state.context_snapshot.as_deref();
    for entries in [
        vec!["ChartOfCalculationTypes.Rates.Bonus"],
        vec!["ChartOfCalculationTypes.Outside.Salary"],
        vec![
            "ChartOfCalculationTypes.Other.Salary",
            "ChartOfCalculationTypes.Other.Salary",
        ],
    ] {
        assert!(matches!(
            preview(project, &entries, token),
            Err(PropertyEditError::Edit(EditError::InvalidValue))
        ));
    }
    let values = [
        "ChartOfCalculationTypes.Other.Salary",
        "ChartOfCalculationTypes.Rates.Salary",
    ];
    assert!(matches!(
        preview(project, &values, None),
        Err(PropertyEditError::Edit(EditError::ContextRequired))
    ));
    let dependent = "ChartsOfCalculationTypes/Other/Ext/Predefined.xml";
    let other = fs::read_to_string(stand.source().join(dependent)).unwrap();
    stand.write(dependent, &format!("{other}\r\n"));
    assert!(matches!(
        preview(project, &values, token),
        Err(PropertyEditError::Edit(EditError::Conflict))
    ));
    stand.write(dependent, &other);
    let path = stand
        .source()
        .join("ChartsOfCalculationTypes/Rates/Ext/Predefined.xml");
    let proposed = preview(project, &values, token).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), original);
    assert_eq!(proposed.output(), original.replacen(
        "<CalculationType>ChartOfCalculationTypes.Rates.Salary</CalculationType>",
        "<CalculationType xmlns=\"http://v8.1c.ru/8.3/xcf/predef\">ChartOfCalculationTypes.Other.Salary</CalculationType><CalculationType>ChartOfCalculationTypes.Rates.Salary</CalculationType>",
        1,
    ));
    project
        .update_property(
            &item,
            &state.properties.snapshot,
            token,
            &field.path,
            &change(&values),
        )
        .unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), proposed.output());
    let latest = project.property_editing(&item).unwrap();
    project
        .undo_property(&item, &latest.properties.snapshot, None, true)
        .unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), original);
}

#[test]
fn predefined_leading_and_displaced_lists_keep_separate_plan_scopes_and_history() {
    use crate::project::{
        metadata_edit::{PropertyChange, predefined_calculation_links::List},
        metadata_workspace::PropertyEditError,
    };
    let (stand, original) = calculation_base_fixture();
    let owner_path = "ChartsOfCalculationTypes/Rates.xml";
    let definition = fs::read_to_string(stand.source().join(owner_path)).unwrap();
    let enabled = definition.replace(
        "</Properties>",
        "<ActionPeriodUse>true</ActionPeriodUse></Properties>",
    );
    stand.write(owner_path, &enabled);
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let rates = id(MetadataKind::ChartOfCalculationTypes, "Rates", None);
    let item = id(MetadataKind::PredefinedItem, "Bonus", Some(&rates));
    let state = project.property_editing(&item).unwrap();
    let leading = state
        .properties
        .fields
        .iter()
        .find(|field| field.path[0].key == List::Leading.key())
        .unwrap();
    let displaced = state
        .properties
        .fields
        .iter()
        .find(|field| field.path[0].key == List::Displaced.key())
        .unwrap();
    let external = "ChartOfCalculationTypes.Outside.Salary";
    let local = "ChartOfCalculationTypes.Rates.Salary";
    let choices = |project: &mut ProjectSession, path: &[_]| {
        project
            .property_reference_choices(&item, path)
            .unwrap()
            .into_iter()
            .map(|choice| choice.value)
            .collect::<Vec<_>>()
    };
    assert!(
        choices(project, &leading.path)
            .iter()
            .any(|value| value == external)
    );
    assert_eq!(
        choices(project, &displaced.path),
        ["ChartOfCalculationTypes.Rates.Leave", local]
    );
    let change = |value: &str| PropertyChange::References {
        values: vec![value.to_owned()],
    };
    let token = state.context_snapshot.as_deref();
    assert!(matches!(
        project.preview_property(
            &item,
            &state.properties.snapshot,
            token,
            &displaced.path,
            &change(external)
        ),
        Err(PropertyEditError::Edit(EditError::InvalidValue))
    ));
    let dependent = "ChartsOfCalculationTypes/Outside/Ext/Predefined.xml";
    let other = fs::read_to_string(stand.source().join(dependent)).unwrap();
    stand.write(dependent, &format!("{other}\n"));
    assert!(matches!(
        project.preview_property(
            &item,
            &state.properties.snapshot,
            token,
            &leading.path,
            &change(external)
        ),
        Err(PropertyEditError::Edit(EditError::Conflict))
    ));
    stand.write(dependent, &other);
    for (field, value) in [(leading, external), (displaced, local)] {
        verify_calculation_link_replay(project, &stand, &item, &field.path, value, &original);
    }
    verify_disabled_calculation_modes(project, &stand, &item, &enabled, &displaced.path);
}

fn verify_calculation_link_replay(
    project: &mut ProjectSession,
    stand: &Stand,
    item: &ObjectId,
    path: &[crate::project::metadata_edit::FieldStep],
    value: &str,
    original: &str,
) {
    use crate::project::metadata_edit::PropertyChange;
    let change = PropertyChange::References {
        values: vec![value.to_owned()],
    };
    let target = stand
        .source()
        .join("ChartsOfCalculationTypes/Rates/Ext/Predefined.xml");
    let state = project.property_editing(item).unwrap();
    let token = state.context_snapshot.as_deref();
    let candidate = project
        .preview_property(item, &state.properties.snapshot, token, path, &change)
        .unwrap();
    let tag = &path[0].key.name;
    let old = format!(
        "<{tag}><CalculationType>ChartOfCalculationTypes.Rates.Leave</CalculationType></{tag}>"
    );
    let new = format!(
        "<{tag}><CalculationType xmlns='http://v8.1c.ru/8.3/xcf/predef'>{value}</CalculationType></{tag}>"
    );
    assert_eq!(
        candidate.output().replace(
            "\"http://v8.1c.ru/8.3/xcf/predef\"",
            "'http://v8.1c.ru/8.3/xcf/predef'"
        ),
        original.replace(&old, &new)
    );
    project
        .update_property(item, &state.properties.snapshot, token, path, &change)
        .unwrap();
    assert_eq!(fs::read_to_string(&target).unwrap(), candidate.output());
    let next = project.property_editing(item).unwrap();
    project
        .undo_property(item, &next.properties.snapshot, None, true)
        .unwrap();
    assert_eq!(fs::read_to_string(&target).unwrap(), original);
}

fn verify_disabled_calculation_modes(
    project: &mut ProjectSession,
    stand: &Stand,
    item: &ObjectId,
    enabled: &str,
    displaced: &[crate::project::metadata_edit::FieldStep],
) {
    use crate::project::{
        metadata_edit::{PropertyChange, predefined_calculation_links::List},
        metadata_workspace::PropertyEditError,
    };
    stand.write(
        "ChartsOfCalculationTypes/Rates.xml",
        &enabled
            .replace(">true</ActionPeriodUse>", ">false</ActionPeriodUse>")
            .replace(
                ">OnActionPeriod</DependenceOnCalculationTypes>",
                ">DontUse</DependenceOnCalculationTypes>",
            ),
    );
    let disabled = project.property_editing(item).unwrap();
    assert!(
        !disabled
            .properties
            .fields
            .iter()
            .any(|field| [List::Displaced.key(), List::Base.key()].contains(&field.path[0].key))
    );
    assert!(
        disabled
            .properties
            .fields
            .iter()
            .any(|field| field.path[0].key == List::Leading.key())
    );
    assert!(matches!(
        project.preview_property(
            item,
            &disabled.properties.snapshot,
            disabled.context_snapshot.as_deref(),
            displaced,
            &PropertyChange::References { values: Vec::new() }
        ),
        Err(PropertyEditError::Edit(EditError::UnsupportedValue))
    ));
}

#[test]
fn xdto_creation_couples_registration_descriptor_and_payload() {
    for version in ["2.20", "2.22"] {
        let stand = Stand::new();
        let configuration = stand.source().join("Configuration.xml");
        fs::write(
            &configuration,
            fs::read_to_string(&configuration)
                .unwrap()
                .replace("2.20", version),
        )
        .unwrap();
        let old_configuration = fs::read(&configuration).unwrap();
        let mut workspace = stand.workspace();
        let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
        let namespace = "https://example.org/XDTO?kind=demo&version=1";
        let request = property_values(
            create_request(MetadataKind::XDTOPackage, "Заявки", None),
            &[("Namespace", namespace)],
        );
        let descriptor_path = "XDTOPackages/Заявки.xml";
        let payload_path = "XDTOPackages/Заявки/Ext/Package.bin";
        let plan = project.preview_object(&request).unwrap();
        assert_eq!(plan.files.len(), 3);
        assert!(
            plan.files
                .iter()
                .any(|file| file.path == Path::new(payload_path))
        );
        assert_eq!(fs::read(&configuration).unwrap(), old_configuration);
        assert!(!stand.source().join(descriptor_path).exists());
        assert!(!stand.source().join(payload_path).exists());
        let object = project
            .apply_object(&plan.prepared)
            .unwrap()
            .object_id
            .unwrap();
        let descriptor = fs::read_to_string(stand.source().join(descriptor_path)).unwrap();
        let document = xml::document(&descriptor).unwrap();
        assert_eq!(document.root_element().attribute("version"), Some(version));
        assert_eq!(
            document
                .descendants()
                .find(|node| node.has_tag_name((xml::MD, "Namespace")))
                .unwrap()
                .text(),
            Some(namespace)
        );
        let body = fs::read_to_string(stand.source().join(payload_path)).unwrap();
        assert!(body.starts_with('﻿'));
        let document = xml::document(&body).unwrap();
        let package = document.root_element();
        assert!(package.has_tag_name(("http://v8.1c.ru/8.1/xdto", "package")));
        assert_eq!(package.attribute("targetNamespace"), Some(namespace));
        assert!(!package.children().any(|node| node.is_element()));
        let duplicate = property_values(
            create_request(MetadataKind::XDTOPackage, "Duplicate", None),
            &[("Namespace", namespace)],
        );
        assert!(matches!(project.preview_object(&duplicate),
            Err(ObjectError::PropertyConflict { property, .. }) if property == "Namespace"));
        assert!(matches!(
            project.preview_object(&property_values(
                copy_request(object, "Copy"),
                &[("Namespace", "urn:copy")]
            )),
            Err(ObjectError::Invalid {
                field: "Namespace",
                ..
            })
        ));
        let request = property_values(
            create_request(MetadataKind::XDTOPackage, "Default", None),
            &[("Namespace", "")],
        );
        let plan = project.preview_object(&request).unwrap();
        stand.write("XDTOPackages/Default/Ext/Package.bin", "unrelated");
        assert!(project.apply_object(&plan.prepared).is_err());
        assert!(!stand.source().join("XDTOPackages/Default.xml").exists());
        assert_eq!(
            fs::read_to_string(stand.source().join("XDTOPackages/Default/Ext/Package.bin"))
                .unwrap(),
            "unrelated"
        );
        let invalid = property_values(
            create_request(MetadataKind::XDTOPackage, "Invalid", None),
            &[("Namespace", "urn:invalid space")],
        );
        assert!(project.preview_object(&invalid).is_err());
    }
}

#[test]
fn xml_context_uses_the_index_without_reloading_evicted_descriptors() {
    let stand = Stand::new();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let owner = id(MetadataKind::Document, "Origin", None);
    let inline = id(MetadataKind::Attribute, "Self", Some(&owner));
    project.reveal_declared_object(&inline).unwrap();
    let before = project.source_io_stats();
    let cache = project.cache_stats();
    let indexed =
        serde_json::json!(project.object_xml_context(Some(&inline), project.root_xml.clone()));
    assert_eq!(indexed["targetXmlVersion"], "2.20");
    assert_eq!(indexed["mixedXml"], false);
    let stale = serde_json::json!(project.creation_xml_context(&owner, "different"));
    assert_eq!(stale["targetXmlStatus"], "unavailable");
    project.set_cache_limits(crate::project::metadata_workspace::CacheLimits {
        descriptors: 0,
        source_bytes: 0,
    });
    let evicted =
        serde_json::json!(project.object_xml_context(Some(&inline), project.root_xml.clone()));
    assert_eq!(evicted["rootXmlVersion"], "2.20");
    assert_eq!(evicted["targetXmlStatus"], "unavailable");
    assert_eq!(evicted["mixedXml"], serde_json::Value::Null);
    let after = project.source_io_stats();
    assert_eq!(after.xml_reads, before.xml_reads);
    assert_eq!(after.xml_bytes, before.xml_bytes);
    assert_eq!(after.directory_reads, before.directory_reads);
    assert_eq!(after.path_checks, before.path_checks);
    assert_eq!(project.cache_stats().parses, cache.parses);
    assert_eq!(project.cache_stats().hits, cache.hits);
}

#[test]
fn xml_context_follows_live_root_and_reopened_owner_and_form() {
    let stand = Stand::new();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let owner = id(MetadataKind::Document, "Origin", None);
    let form = id(MetadataKind::Form, "Main", Some(&owner));
    let root = "Configuration.xml";
    let next = fs::read_to_string(stand.source().join(root))
        .unwrap()
        .replace("2.20", "2.22")
        .replace(
            "</Properties>",
            "<CompatibilityMode>DontUse</CompatibilityMode></Properties>",
        );
    stand.write(root, &next);
    let (schema, context) = project.object_schema_with_context(None).unwrap();
    assert!(schema.kinds.contains(&MetadataKind::Queue));
    let observed = serde_json::json!(context);
    assert_eq!(observed["profileOrigin"], "fallbackMissing");
    assert_eq!(observed["rootXmlVersion"], "2.22");
    assert_eq!(observed["compatibilityMode"], "DontUse");
    let (_, creation) = project.creation_schema_with_context(&owner, None).unwrap();
    let (_, payload) = project
        .form_edit_schema_with_context(&form, false, false, false)
        .unwrap();
    for value in [creation, payload] {
        let value = serde_json::json!(value);
        assert_eq!(value["rootXmlVersion"], "2.22");
        assert_eq!(value["targetXmlVersion"], "2.20");
        assert_eq!(value["mixedXml"], true);
    }
    project.changed_paths(&[PathBuf::from(root)]).unwrap();
    let (_, parent) = project.object_schema_with_context(Some(&owner)).unwrap();
    assert_eq!(serde_json::json!(parent)["rootXmlVersion"], "2.22");
}

#[test]
fn palette_metadata_profiles_and_color_edit_preserve_descriptor_identity() {
    for (version, target, allowed) in [
        ("2.20", "8.5.4.2072", false),
        ("2.21", "8.5.1", true),
        ("2.22", "8.5.4.2072", true),
        ("2.22", "8.3.27.2325", false),
    ] {
        let stand = Stand::new();
        fs::write(
            stand.0.join("eska.toml"),
            format!("[project]\ntype='configuration'\n[build]\nplatform_version='{target}'\n"),
        )
        .unwrap();
        let configuration = stand.source().join("Configuration.xml");
        let initial = fs::read_to_string(&configuration)
            .unwrap()
            .replace("version=\"2.20\"", &format!("version=\"{version}\""));
        fs::write(&configuration, &initial).unwrap();
        let mut workspace = stand.workspace();
        let scope = workspace.projects()[0].scope().clone();
        let project = workspace.project_mut(&scope).unwrap();
        let kind = MetadataKind::PaletteColor;
        let (schema, context) = project.object_schema_with_context(None).unwrap();
        let context = serde_json::json!(context);
        assert_eq!(context["rootXmlVersion"], version);
        assert_eq!(context["configuredPlatformVersion"], target);
        assert_eq!(schema.kinds.contains(&kind), allowed, "{version}, {target}");
        let mut request = create_request(kind, "Акцент", None);
        let ObjectRequest::Create {
            property_values, ..
        } = &mut request
        else {
            unreachable!();
        };
        property_values.insert("Color".into(), String::new());
        let plan = project.preview_object(&request);
        let path = stand.source().join("PaletteColors/Акцент.xml");
        if !allowed {
            assert!(matches!(plan, Err(ObjectError::Unsupported(k)) if k == kind));
            assert_eq!(fs::read_to_string(&configuration).unwrap(), initial);
            assert!(!path.exists());
            continue;
        }
        let plan = plan.unwrap();
        assert_eq!(plan.files.len(), 2);
        assert!(!path.exists());
        project.apply_object(&plan.prepared).unwrap();
        assert!(project.apply_object(&plan.prepared).is_err());
        let owner_after = fs::read_to_string(&configuration).unwrap();
        assert!(owner_after.contains("<PaletteColor>Акцент</PaletteColor>"));
        let before = fs::read_to_string(&path).unwrap();
        let parsed = xml::document(&before).unwrap();
        assert_eq!(parsed.root_element().attribute("version"), Some(version));
        assert!(before.contains("<Color>#000000</Color>"));
        assert!(!before.contains("GeneratedType"));
        let color = id(kind, "Акцент", None);
        assert!(!project.rename_available(&color));
        assert!(
            project
                .preview_object(&ObjectRequest::Delete {
                    object: color.clone(),
                    force: true,
                })
                .is_err()
        );
        assert_palette_color_edit(project, &color, &path, &before);
        assert_eq!(fs::read_to_string(&configuration).unwrap(), owner_after);
    }
}

fn assert_palette_color_edit(
    project: &mut ProjectSession,
    color: &ObjectId,
    path: &Path,
    before: &str,
) {
    use crate::project::metadata_edit::{PropertyChange, ScalarSchema, TextDomain};
    let state = project.property_editing(color).unwrap();
    let field = state
        .properties
        .fields
        .iter()
        .find(|field| {
            matches!(
                &field.schema,
                ScalarSchema::Text {
                    domain: Some(TextDomain::PaletteRgb)
                }
            )
        })
        .unwrap();
    let expected = &state.properties.snapshot;
    for invalid in ["", "#123", "#00112233", "#12И3FF", "pal:Blue", "#abcdef "] {
        assert!(
            project
                .update_property(
                    color,
                    expected,
                    None,
                    &field.path,
                    &PropertyChange::Text {
                        value: invalid.into()
                    }
                )
                .is_err(),
            "{invalid}"
        );
    }
    assert_eq!(fs::read_to_string(path).unwrap(), before);
    let change = PropertyChange::Text {
        value: "#C45a2A".into(),
    };
    project
        .preview_property(color, expected, None, &field.path, &change)
        .unwrap();
    assert_eq!(fs::read_to_string(path).unwrap(), before);
    project
        .update_property(color, expected, None, &field.path, &change)
        .unwrap();
    assert_eq!(
        fs::read_to_string(path).unwrap(),
        before.replace("#000000", "#C45a2A")
    );
    assert!(
        project
            .update_property(color, expected, None, &field.path, &change)
            .is_err()
    );
    let updated = project.property_editing(color).unwrap();
    project
        .undo_property(color, &updated.properties.snapshot, None, true)
        .unwrap();
    assert_eq!(fs::read_to_string(path).unwrap(), before);
}

#[test]
fn queue_creation_requires_222_compatible_configuration() {
    use MetadataKind::Queue;
    for (version, platform, compatibility, allowed) in [
        ("2.20", "8.5.4.2072", "DontUse", false),
        ("2.21", "8.5.4.2072", "DontUse", false),
        ("2.22", "8.5.1", "DontUse", false),
        ("2.22", "8.5.4.2072", "Version8_5_1", false),
        ("2.22", "8.5.4.2072", "Version8_5_4", true),
        ("2.22", "8.5.4.2072", "DontUse", true),
    ] {
        let stand = queue_stand(version, platform, compatibility);
        let mut workspace = stand.workspace();
        let scope = workspace.projects()[0].scope().clone();
        let project = workspace.project_mut(&scope).unwrap();
        let (schema, context) = project.object_schema_with_context(None).unwrap();
        let fields = project.object_creation_properties(&schema, &context, Queue);
        assert_eq!(fields.is_some(), allowed);
        if let Some(fields) = fields {
            assert_eq!(fields["Transactioned"].default.as_deref(), Some("true"));
            assert!(!fields.contains_key("ProcessingPortionSize"));
        }
        let context = serde_json::json!(context);
        assert_eq!(context["rootXmlVersion"], version);
        assert_eq!(context["configuredPlatformVersion"], platform);
        assert_eq!(context["compatibilityMode"], compatibility);
        assert_eq!(schema.kinds.contains(&Queue), allowed);
        let create = project.preview_object(&create_request(Queue, "Почта", None));
        assert_eq!(
            create.is_ok(),
            allowed,
            "{version} {platform} {compatibility}"
        );
        assert!(!stand.source().join("Queues/Почта.xml").exists());
    }
}

fn queue_stand(version: &str, platform: &str, compatibility: &str) -> Stand {
    let stand = Stand::new();
    fs::write(
        stand.0.join("eska.toml"),
        format!("[project]\ntype='configuration'\n[build]\nplatform_version='{platform}'\n"),
    )
    .unwrap();
    let path = stand.source().join("Configuration.xml");
    let original = fs::read_to_string(&path)
        .unwrap()
        .replace("version=\"2.20\"", &format!("version=\"{version}\""));
    fs::write(
        path,
        original.replace(
            "</Properties>",
            &format!("<CompatibilityMode>{compatibility}</CompatibilityMode></Properties>"),
        ),
    )
    .unwrap();
    stand
}

#[test]
fn queue_fields_preserve_identities_neighbors_and_reject_unverified_shapes() {
    use MetadataKind::{Attribute, Dimension, Queue, Resource};

    let stand = queue_stand("2.22", "8.5.4.2072", "DontUse");
    let mut workspace = stand.workspace();
    let scope = workspace.projects()[0].scope().clone();
    let project = workspace.project_mut(&scope).unwrap();
    let queue = id(Queue, "Почта", None);
    let plan = project
        .preview_object(&create_request(Queue, "Почта", None))
        .unwrap();
    assert_eq!(
        plan.prepared
            .identities
            .values()
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        5
    );
    project.apply_object(&plan.prepared).unwrap();
    assert!(project.apply_object(&plan.prepared).is_err());
    let schema = project.object_schema(Some(&queue)).unwrap();
    assert_eq!(schema.kinds, vec![Dimension, Attribute]);
    assert_eq!(schema.module_roles, []);
    assert!(
        project
            .preview_object(&create_request(Resource, "Лишнее", Some(queue.clone())))
            .is_err()
    );

    let path = stand.source().join("Queues/Почта.xml");
    let initial = fs::read_to_string(&path).unwrap();
    for token in [
        "version=\"2.22\"",
        "QueueMessage.Почта",
        "category=\"Record\"",
        "QueueManager.Почта",
        "category=\"Manager\"",
        "<ChildObjects/>",
        "<ProcessingPortionSize>1000</ProcessingPortionSize>",
    ] {
        assert!(initial.contains(token), "{token}");
    }
    for (kind, name) in [(Dimension, "Поток"), (Attribute, "Сообщение")] {
        let plan = project
            .preview_object(&create_request(kind, name, Some(queue.clone())))
            .unwrap();
        assert_eq!(plan.prepared.identities.len(), 1);
        assert_eq!(plan.files.len(), 1);
        project.apply_object(&plan.prepared).unwrap();
    }
    let before = fs::read_to_string(&path).unwrap();
    assert_eq!(before.matches("<v8:Length>10</v8:Length>").count(), 2);
    assert_queue_flags(project, &queue, &path, &before);
    assert!(!project.rename_available(&queue));
}

fn assert_queue_flags(project: &mut ProjectSession, queue: &ObjectId, path: &Path, before: &str) {
    use crate::project::metadata_edit::PropertyChange;
    let state = project.property_editing(queue).unwrap();
    assert!(
        state
            .properties
            .fields
            .iter()
            .all(|field| field.path[0].key.name != "ProcessingPortionSize")
    );
    let flag = state
        .properties
        .fields
        .iter()
        .find(|f| f.path[0].key.name == "AutoProcessing")
        .unwrap();
    let snapshot = &state.properties.snapshot;
    assert!(
        project
            .preview_property(
                queue,
                snapshot,
                None,
                &flag.path,
                &PropertyChange::Text { value: "no".into() }
            )
            .is_err()
    );
    let change = PropertyChange::Text {
        value: "false".into(),
    };
    project
        .update_property(queue, snapshot, None, &flag.path, &change)
        .unwrap();
    assert_eq!(
        fs::read_to_string(path).unwrap(),
        before.replace("<AutoProcessing>true", "<AutoProcessing>false")
    );
    assert!(
        project
            .update_property(queue, snapshot, None, &flag.path, &change)
            .is_err()
    );
    let snapshot = project.property_editing(queue).unwrap().properties.snapshot;
    project.undo_property(queue, &snapshot, None, true).unwrap();
    assert_eq!(fs::read_to_string(path).unwrap(), before);
}

/// Verified queue field shapes use the normal scalar editor, not a generic type switch.
#[test]
fn queue_numeric_qualifiers_edit_only_the_declared_leaf() {
    use crate::project::metadata_edit::PropertyChange;
    use MetadataKind::{Attribute, Dimension, Queue};
    let stand = queue_stand("2.22", "8.5.4.2072", "DontUse");
    let mut workspace = stand.workspace();
    let scope = workspace.projects()[0].scope().clone();
    let project = workspace.project_mut(&scope).unwrap();
    let queue = id(Queue, "Почта", None);
    let plan = project
        .preview_object(&create_request(Queue, "Почта", None))
        .unwrap();
    project.apply_object(&plan.prepared).unwrap();
    for (kind, name) in [(Dimension, "Поток"), (Attribute, "Сообщение")] {
        let plan = project
            .preview_object(&create_request(kind, name, Some(queue.clone())))
            .unwrap();
        project.apply_object(&plan.prepared).unwrap();
    }
    let path = stand.source().join("Queues/Почта.xml");
    let input = fs::read_to_string(&path).unwrap();
    let (left, right) = input.split_once("<Attribute ").unwrap();
    let decimal = "<v8:Type>xs:decimal</v8:Type><v8:NumberQualifiers><v8:Digits>10</v8:Digits><v8:FractionDigits>2</v8:FractionDigits><v8:AllowedSign>Any</v8:AllowedSign></v8:NumberQualifiers>";
    let start = right.find("<v8:Type>").unwrap();
    let end = right.find("</v8:StringQualifiers>").unwrap() + "</v8:StringQualifiers>".len();
    let initial = format!(
        "{left}<Attribute {}{decimal}{}",
        &right[..start],
        &right[end..]
    );
    fs::write(&path, &initial).unwrap();
    // Open a fresh session to mirror importing the native field shape from disk.
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&scope).unwrap();
    let dimension = id(Dimension, "Поток", Some(&queue));
    let attribute = id(Attribute, "Сообщение", Some(&queue));
    for (owner, key, good, bad) in [
        (&dimension, "Length", "12", "-1"),
        (&attribute, "Digits", "11", "1"),
        (&attribute, "FractionDigits", "3", "11"),
    ] {
        let state = project.property_editing(owner).unwrap();
        assert!(state.writable);
        let fields: Vec<_> = state
            .properties
            .fields
            .iter()
            .filter(|field| field.path[0].key.name == "Type")
            .collect();
        assert_eq!(fields.len(), if owner == &dimension { 1 } else { 2 });
        let field = fields
            .iter()
            .find(|f| f.path.last().unwrap().key.name == key)
            .unwrap();
        let change = |value: &str| PropertyChange::Text {
            value: value.to_owned(),
        };
        let snapshot = &state.properties.snapshot;
        assert!(
            project
                .preview_property(owner, snapshot, None, &field.path, &change(bad))
                .is_err()
        );
        project
            .preview_property(owner, snapshot, None, &field.path, &change(good))
            .unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), initial);
        project
            .update_property(owner, snapshot, None, &field.path, &change(good))
            .unwrap();
        let expected = initial.replace(
            &format!("<v8:{key}>{}</v8:{key}>", field.value),
            &format!("<v8:{key}>{good}</v8:{key}>"),
        );
        assert_ne!(expected, initial);
        assert_eq!(fs::read_to_string(&path).unwrap(), expected);
        let snapshot = project.property_editing(owner).unwrap().properties.snapshot;
        project.undo_property(owner, &snapshot, None, true).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), initial);
    }
}
#[test]
fn extension_own_catalog_form_module_keeps_exact_layout_and_checks_ancestors() {
    use crate::project::metadata_model::ModuleRole;
    let stand = extension_stand("Version8_3_27");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/forms/native-owner-composition/first");
    for (catalog, form) in [
        ("F_OwnCatalog", "F_OwnObject"),
        ("ProbeOwner", "F_OwnForm"),
        ("ProbeOwner", "ProbeObject"),
    ] {
        for relative in [
            format!("Catalogs/{catalog}/Forms/{form}.xml"),
            format!("Catalogs/{catalog}/Forms/{form}/Ext/Form.xml"),
        ] {
            stand.write(
                &relative,
                &fs::read_to_string(fixture.join(&relative)).unwrap(),
            );
        }
    }
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let form = |catalog, name| {
        id(
            MetadataKind::Form,
            name,
            Some(&id(MetadataKind::Catalog, catalog, None)),
        )
    };
    for name in ["F_OwnForm", "ProbeObject"] {
        let owner = form("ProbeOwner", name);
        assert_eq!(
            project.object_schema(Some(&owner)).unwrap().module_roles,
            [] as [ModuleRole; 0]
        );
        assert!(
            project
                .preview_object(&ObjectRequest::CreateModule {
                    owner,
                    role: ModuleRole::Module
                })
                .is_err()
        );
    }
    let owner = form("F_OwnCatalog", "F_OwnObject");
    let request = ObjectRequest::CreateModule {
        owner: owner.clone(),
        role: ModuleRole::Module,
    };
    let schema = project.object_schema(Some(&owner)).unwrap();
    assert_eq!(schema.operations, ["create"]);
    assert_eq!(schema.module_roles, [ModuleRole::Module]);
    let plan = project.preview_object(&request).unwrap();
    let base = stand
        .source()
        .join("Catalogs/F_OwnCatalog/Forms/F_OwnObject");
    let body = base.join("Ext/Form.xml");
    let code = base.join("Ext/Form/Module.bsl");
    let initial = fs::read(&body).unwrap();
    let mut changed = initial.clone();
    changed.push(b'\n');
    fs::write(&body, &changed).unwrap();
    assert!(project.apply_object(&plan.prepared).is_err());
    assert!(!code.exists());
    fs::write(&body, &initial).unwrap();
    let plan = project.preview_object(&request).unwrap();
    assert_eq!(plan.files.len(), 1);
    project.apply_object(&plan.prepared).unwrap();
    assert_eq!(fs::read(&body).unwrap(), initial);
    assert_eq!(fs::read(&code).unwrap(), b"");
    assert!(project.preview_object(&request).is_err());
}

#[test]
fn extension_own_catalog_creates_object_and_manager_modules_only() {
    use crate::project::metadata_model::ModuleRole;
    let stand = extension_stand("Version8_3_27");
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let own = id(MetadataKind::Catalog, "F_OwnCatalog", None);
    let borrowed = id(MetadataKind::Catalog, "ProbeOwner", None);
    assert_eq!(
        project.object_schema(Some(&borrowed)).unwrap().module_roles,
        [] as [ModuleRole; 0]
    );
    let request = |owner: &ObjectId, role| ObjectRequest::CreateModule {
        owner: owner.clone(),
        role,
    };
    for role in [ModuleRole::Object, ModuleRole::Manager] {
        assert!(project.preview_object(&request(&borrowed, role)).is_err());
    }
    assert!(
        project
            .preview_object(&request(&own, ModuleRole::Module))
            .is_err()
    );
    let initial_roles = project.object_schema(Some(&own)).unwrap().module_roles;
    assert_eq!(initial_roles.len(), 2);
    assert!(initial_roles.contains(&ModuleRole::Object));
    assert!(initial_roles.contains(&ModuleRole::Manager));
    let descriptor = stand.source().join("Catalogs/F_OwnCatalog.xml");
    let before = fs::read_to_string(&descriptor).unwrap();
    for invalid_descriptor in [
        before.replace(
            "<Properties>",
            "<Properties><ObjectBelonging>Adopted</ObjectBelonging>",
        ),
        before.replacen("version=\"2.20\"", "version=\"2.21\"", 1),
    ] {
        assert_ne!(before, invalid_descriptor);
        fs::write(&descriptor, &invalid_descriptor).unwrap();
        assert_eq!(
            project.object_schema(Some(&own)).unwrap().module_roles,
            [] as [ModuleRole; 0]
        );
        assert!(
            project
                .preview_object(&request(&own, ModuleRole::Object))
                .is_err()
        );
        assert_eq!(fs::read_to_string(&descriptor).unwrap(), invalid_descriptor);
    }
    fs::write(&descriptor, &before).unwrap();
    for (role, filename) in [
        (ModuleRole::Object, "ObjectModule.bsl"),
        (ModuleRole::Manager, "ManagerModule.bsl"),
    ] {
        let request = request(&own, role);
        let plan = project.preview_object(&request).unwrap();
        let relative = format!("Catalogs/F_OwnCatalog/Ext/{filename}");
        assert_eq!(plan.files.len(), 1);
        assert_eq!(plan.files[0].path, Path::new(&relative));
        let target = stand.source().join(&relative);
        assert!(!target.exists());
        project.apply_object(&plan.prepared).unwrap();
        assert_eq!(fs::read(target).unwrap(), b"");
        assert_eq!(fs::read_to_string(&descriptor).unwrap(), before);
        assert!(project.preview_object(&request).is_err());
    }
    assert_eq!(
        project.object_schema(Some(&own)).unwrap().module_roles,
        [] as [ModuleRole; 0]
    );
}

#[test]
fn extension_own_common_form_module_checks_payload_and_ownership() {
    use crate::project::metadata_model::ModuleRole;
    let stand = extension_stand("Version8_3_27");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/forms/native-picture-composition/first");
    for relative in [
        "Configuration.xml",
        "CommonForms/F_PictureOwn.xml",
        "CommonForms/F_PictureOwn/Ext/Form.xml",
    ] {
        stand.write(
            relative,
            &fs::read_to_string(fixture.join(relative)).unwrap(),
        );
    }
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let owner = id(MetadataKind::CommonForm, "F_PictureOwn", None);
    let request = ObjectRequest::CreateModule {
        owner: owner.clone(),
        role: ModuleRole::Module,
    };
    let schema =
        |project: &mut ProjectSession| project.object_schema(Some(&owner)).unwrap().module_roles;
    let relative = "CommonForms/F_PictureOwn/Ext/Form";
    let payload = stand.source().join(format!("{relative}.xml"));
    let code = stand.source().join(relative).join("Module.bsl");
    let initial = fs::read_to_string(&payload).unwrap();
    let invalid = initial.replacen("version=\"2.20\"", "version=\"2.21\"", 1);
    assert_ne!(initial, invalid);
    assert_eq!(schema(project), [ModuleRole::Module]);
    let plan = project.preview_object(&request).unwrap();
    fs::write(&payload, &invalid).unwrap();
    assert!(project.apply_object(&plan.prepared).is_err());
    assert_eq!(schema(project), [] as [ModuleRole; 0]);
    assert!(!code.exists());
    fs::write(&payload, &initial).unwrap();
    let descriptor = stand.source().join("CommonForms/F_PictureOwn.xml");
    let original = fs::read_to_string(&descriptor).unwrap();
    for invalid in [
        original.replace(
            "<FormType>Managed</FormType>",
            "<FormType>Ordinary</FormType>",
        ),
        original.replace(
            "<Properties>",
            "<Properties><ObjectBelonging>Adopted</ObjectBelonging>",
        ),
    ] {
        assert_ne!(original, invalid);
        fs::write(&descriptor, &invalid).unwrap();
        assert_eq!(schema(project), [] as [ModuleRole; 0]);
        assert!(project.preview_object(&request).is_err());
        assert!(!code.exists());
    }
    fs::write(&descriptor, &original).unwrap();
    let plan = project.preview_object(&request).unwrap();
    assert_eq!(plan.files.len(), 1);
    project.apply_object(&plan.prepared).unwrap();
    assert_eq!(fs::read(code).unwrap(), b"");
    assert_eq!(fs::read_to_string(payload).unwrap(), initial);
    assert_eq!(fs::read_to_string(descriptor).unwrap(), original);
    assert_eq!(schema(project), [] as [ModuleRole; 0]);
}

#[test]
fn extension_own_common_picture_creates_descriptor_without_payload() {
    let stand = extension_stand("Version8_3_27");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/forms/native-picture-composition/first");
    for relative in [
        "Configuration.xml",
        "CommonPictures/F_OwnIcon.xml",
        "CommonPictures/F_OwnIcon/Ext/Picture.xml",
        "CommonPictures/F_OwnIcon/Ext/Picture/Picture.svg",
        "CommonPictures/ProbeIcon.xml",
        "CommonPictures/ProbeIcon/Ext/Picture.xml",
        "CommonPictures/ProbeIcon/Ext/Picture/Picture.svg",
    ] {
        stand.write(
            relative,
            &fs::read_to_string(fixture.join(relative)).unwrap(),
        );
    }
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let root = stand.source();
    let neighbor = root.join("CommonPictures/ProbeIcon.xml");
    let neighbor_xml = fs::read(&neighbor).unwrap();
    let empty = root.join("CommonPictures/F_EmptyIcon");
    assert!(
        project
            .object_schema(None)
            .unwrap()
            .kinds
            .contains(&MetadataKind::CommonPicture)
    );
    assert!(
        project
            .preview_object(&create_request(
                MetadataKind::CommonPicture,
                "UnprefixedIcon",
                None
            ))
            .is_err()
    );
    let created = create_with_properties(
        project,
        MetadataKind::CommonPicture,
        "F_EmptyIcon",
        None,
        &[],
    );
    assert_eq!(created.as_str(), "common-picture:F_EmptyIcon");
    assert!(!empty.exists());
    let xml = fs::read_to_string(empty.with_extension("xml")).unwrap();
    assert!(xml.contains("version=\"2.20\""));
    assert!(xml.contains("<AvailabilityForChoice>false</AvailabilityForChoice>"));
    assert!(xml.contains("<AvailabilityForAppearance>false</AvailabilityForAppearance>"));
    assert_eq!(fs::read(neighbor).unwrap(), neighbor_xml);
    assert!(
        project
            .common_picture_state(&created)
            .unwrap()
            .image
            .is_none()
    );
}

fn extension_role_profile_stand(
    xml: &str,
    compatibility: &str,
    purpose: &str,
    platform: &str,
) -> (Stand, String) {
    let stand = extension_stand(compatibility);
    fs::write(
        stand.0.join("eska.toml"),
        format!("[project]\ntype='extension'\n[build]\nplatform_version='{platform}'\n"),
    )
    .unwrap();
    let path = stand.source().join("Configuration.xml");
    let original = fs::read_to_string(&path)
        .unwrap()
        .replace(r#"version="2.20""#, &format!(r#"version="{xml}""#))
        .replace(">Customization<", &format!(">{purpose}<"));
    fs::write(&path, &original).unwrap();
    (stand, original)
}

#[test]
fn patch_extension_remains_read_only_for_role_creation() {
    let (stand, original) =
        extension_role_profile_stand("2.20", "Version8_3_27", "Patch", "8.3.27.2342");
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    assert!(matches!(
        project.object_schema(None),
        Err(ObjectError::Edit(EditError::ReadOnly))
    ));
    assert!(
        project
            .preview_object(&create_request(MetadataKind::Role, "F_Review", None))
            .is_err()
    );
    assert_eq!(
        fs::read_to_string(stand.source().join("Configuration.xml")).unwrap(),
        original
    );
    assert!(!stand.source().join("Roles").exists());
}

#[test]
fn extension_role_creation_requires_the_confirmed_empty_rights_profile() {
    for (xml, compatibility, purpose, platform, allowed) in [
        (
            "2.20",
            "Version8_3_27",
            "Customization",
            "8.3.27.2342",
            true,
        ),
        (
            "2.22",
            "Version8_3_27",
            "Customization",
            "8.3.27.2342",
            false,
        ),
        (
            "2.20",
            "Version8_3_26",
            "Customization",
            "8.3.27.2342",
            false,
        ),
        ("2.20", "Version8_3_27", "AddOn", "8.3.27.2342", true),
        ("2.22", "Version8_3_27", "AddOn", "8.3.27.2342", false),
        (
            "2.20",
            "Version8_3_27",
            "Customization",
            "8.3.27.2325",
            false,
        ),
        ("2.20", "Version8_3_27", "Customization", "8.3.27", false),
    ] {
        let (stand, original) = extension_role_profile_stand(xml, compatibility, purpose, platform);
        let path = stand.source().join("Configuration.xml");
        let mut workspace = stand.workspace();
        let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
        assert_eq!(
            project
                .object_schema(None)
                .unwrap()
                .kinds
                .contains(&MetadataKind::Role),
            allowed
        );
        let request = create_request(MetadataKind::Role, "F_Review", None);
        if !allowed {
            assert!(project.preview_object(&request).is_err());
            assert!(!stand.source().join("Roles").exists());
            continue;
        }
        assert!(
            project
                .preview_object(&create_request(MetadataKind::Role, "Review", None))
                .is_err()
        );
        let rights = stand.source().join("Roles/F_Review/Ext/Rights.xml");
        let descriptor = stand.source().join("Roles/F_Review.xml");
        let plan = project.preview_object(&request).unwrap();
        assert!(!rights.exists() && !descriptor.exists());
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
        project.apply_object(&plan.prepared).unwrap();
        let payload = fs::read_to_string(&rights).unwrap();
        let parsed = roxmltree::Document::parse(&payload).unwrap();
        let root = parsed.root_element();
        assert_eq!(root.attribute("version"), Some("2.20"));
        assert_eq!(
            root.children()
                .filter(roxmltree::Node::is_element)
                .map(|node| (node.tag_name().name(), node.text()))
                .collect::<Vec<_>>(),
            [
                ("setForNewObjects", Some("false")),
                ("setForAttributesByDefault", Some("true")),
                ("independentRightsOfChildObjects", Some("false")),
            ]
        );
        assert!(
            fs::read_to_string(&descriptor)
                .unwrap()
                .contains("<Name>F_Review</Name>")
        );
        assert!(
            fs::read_to_string(&path)
                .unwrap()
                .contains("<Role>F_Review</Role>")
        );
        assert!(project.apply_object(&plan.prepared).is_err());
    }
}

#[test]
fn extension_own_document_modules_require_the_native_profile_and_own_descriptors() {
    use crate::project::metadata_model::ModuleRole;
    let stand = extension_stand("Version8_3_27");
    let manifest = stand.0.join("eska.toml");
    let unset = fs::read_to_string(&manifest).unwrap();
    let pinned = format!("{unset}\n[build]\nplatform_version='8.3.27.2342'\n");
    fs::write(&manifest, &pinned).unwrap();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let owner = create_with_properties(project, MetadataKind::Document, "F_Probe", None, &[]);
    let form = create_with_properties(project, MetadataKind::Form, "Probe", Some(&owner), &[]);
    let request = |owner: &ObjectId, role| ObjectRequest::CreateModule {
        owner: owner.clone(),
        role,
    };
    let descriptor = stand.source().join("Documents/F_Probe.xml");
    let body = stand
        .source()
        .join("Documents/F_Probe/Forms/Probe/Ext/Form.xml");
    let before = fs::read_to_string(&descriptor).unwrap();
    let before_body = fs::read(&body).unwrap();
    assert!(
        project
            .preview_object(&request(&owner, ModuleRole::Module))
            .is_err()
    );

    let manager = request(&owner, ModuleRole::Manager);
    let stale = project.preview_object(&manager).unwrap();
    let adopted = before.replace(
        "<Properties>",
        "<Properties><ObjectBelonging>Adopted</ObjectBelonging>",
    );
    assert_ne!(before, adopted);
    fs::write(&descriptor, &adopted).unwrap();
    assert!(project.apply_object(&stale.prepared).is_err());
    assert_eq!(
        project.object_schema(Some(&owner)).unwrap().module_roles,
        [] as [ModuleRole; 0]
    );
    assert!(
        project
            .preview_object(&request(&form, ModuleRole::Module))
            .is_err()
    );
    fs::write(&descriptor, &before).unwrap();

    for not_pinned in [unset, pinned.replace("8.3.27.2342", "8.5.4.2072")] {
        fs::write(&manifest, not_pinned).unwrap();
        let mut workspace = stand.workspace();
        let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
        assert_eq!(
            project.object_schema(Some(&form)).unwrap().module_roles,
            [] as [ModuleRole; 0]
        );
        assert!(project.preview_object(&manager).is_err());
    }
    fs::write(&manifest, &pinned).unwrap();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    for (id, role, relative) in [
        (
            &owner,
            ModuleRole::Object,
            "Documents/F_Probe/Ext/ObjectModule.bsl",
        ),
        (
            &owner,
            ModuleRole::Manager,
            "Documents/F_Probe/Ext/ManagerModule.bsl",
        ),
        (
            &form,
            ModuleRole::Module,
            "Documents/F_Probe/Forms/Probe/Ext/Form/Module.bsl",
        ),
    ] {
        assert!(
            project
                .object_schema(Some(id))
                .unwrap()
                .module_roles
                .contains(&role)
        );
        let request = request(id, role);
        let plan = project.preview_object(&request).unwrap();
        assert_eq!(plan.files.len(), 1);
        assert_eq!(plan.files[0].path, Path::new(relative));
        let output = stand.source().join(relative);
        assert!(!output.exists());
        project.apply_object(&plan.prepared).unwrap();
        assert_eq!(fs::read(output).unwrap(), b"");
        assert!(project.preview_object(&request).is_err());
    }
    assert_eq!(fs::read_to_string(&descriptor).unwrap(), before);
    assert_eq!(fs::read(body).unwrap(), before_body);
}

#[test]
fn information_register_creation_bounds_only_dimension_strings() {
    let stand = extension_stand("Version8_3_27");
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let owner = create_with_properties(
        project,
        MetadataKind::InformationRegister,
        "F_Probe",
        None,
        &[],
    );
    for (kind, name) in [
        (MetadataKind::Dimension, "Key"),
        (MetadataKind::Resource, "Value"),
    ] {
        create_with_properties(project, kind, name, Some(&owner), &[]);
    }
    let xml = fs::read_to_string(stand.source().join("InformationRegisters/F_Probe.xml")).unwrap();
    let root = roxmltree::Document::parse(&xml).unwrap();
    for (kind, length) in [("Dimension", "10"), ("Resource", "0")] {
        let field = root
            .descendants()
            .find(|node| node.has_tag_name(kind))
            .unwrap();
        assert_eq!(
            field
                .descendants()
                .find(|node| node.has_tag_name("Length"))
                .and_then(|node| node.text()),
            Some(length),
        );
    }
}

#[test]
fn extension_recorder_register_modules_require_owned_live_document_link() {
    for periodicity in [
        "Nonperiodical",
        "Second",
        "Day",
        "Month",
        "Quarter",
        "Year",
        "RecorderPosition",
    ] {
        verify_extension_recorder_register_module_link(
            MetadataKind::InformationRegister,
            periodicity,
        );
    }
}

#[test]
fn own_forms_on_adopted_catalog_and_document_capture_explicit_read_only_base() {
    verify_mixed_form_base_checks(MetadataKind::Catalog, "Catalogs");
    verify_mixed_form_base_checks(MetadataKind::Document, "Documents");
}

fn verify_mixed_form_base_checks(kind: MetadataKind, folder: &str) {
    use crate::project::metadata_model::ModuleRole;
    let base = Stand::new();
    let extension = Stand::new();
    let locator = format!("../{}/src", base.0.file_name().unwrap().to_string_lossy());
    let manifest = format!(
        "[project]\ntype='extension'\n[build]\nplatform_version='8.3.27.2342'\n[analysis.configuration]\nsource='{locator}'"
    );
    fs::write(extension.0.join("eska.toml"), manifest).unwrap();
    let tag = kind.designer_tag();
    let owner_path = format!("{folder}/Borrowed.xml");
    let base_cfg = descriptor(
        "Configuration",
        "Main",
        91,
        "<CompatibilityMode>Version8_3_27</CompatibilityMode><InterfaceCompatibilityMode>Taxi</InterfaceCompatibilityMode>",
        &format!("<{tag}>Borrowed</{tag}>"),
    );
    let base_catalog = descriptor(
        tag,
        "Borrowed",
        92,
        "<Comment/>",
        "<Form>BorrowedForm</Form>",
    );
    base.write("Configuration.xml", &base_cfg);
    base.write(&owner_path, &base_catalog);
    let (adopted, form) = write_mixed_form_extension(&extension, tag, folder);
    let body_path = format!("{folder}/Borrowed/Forms/F_Own/Ext/Form.xml");
    let mut workspace = extension.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let catalog = id(kind, "Borrowed", None);
    let own = id(MetadataKind::Form, "F_Own", Some(&catalog));
    let sibling = id(MetadataKind::Form, "BorrowedForm", Some(&catalog));
    let request = ObjectRequest::CreateModule {
        owner: own.clone(),
        role: ModuleRole::Module,
    };
    let roles = |project: &mut ProjectSession, owner| {
        project.object_schema(Some(owner)).unwrap().module_roles
    };
    assert_eq!(roles(project, &catalog), []);
    assert_eq!(roles(project, &sibling), []);
    assert_eq!(roles(project, &own), [ModuleRole::Module]);
    let plan = project.preview_object(&request).unwrap();
    base.write(
        &owner_path,
        &base_catalog.replace("<Comment/>", "<Comment>Edited</Comment>"),
    );
    assert!(project.apply_object(&plan.prepared).is_err());
    base.write(
        &owner_path,
        &base_catalog.replace(
            "<Form>BorrowedForm</Form>",
            "<Form>BorrowedForm</Form><Form>f_own</Form>",
        ),
    );
    assert!(project.preview_object(&request).is_err());
    base.write(&owner_path, &base_catalog);
    extension.write(&body_path, &form.replace("/>", "><BaseForm/></Form>"));
    assert!(project.preview_object(&request).is_err());
    extension.write(&body_path, form);
    let module = format!("{folder}/Borrowed/Forms/F_Own/Ext/Form/Module.bsl");
    assert!(!extension.source().join(&module).exists());
    let plan = project.preview_object(&request).unwrap();
    assert_eq!(plan.files.len(), 1);
    assert_eq!(plan.files[0].path, Path::new(&module));
    project.apply_object(&plan.prepared).unwrap();
    assert_eq!(
        fs::read(extension.source().join(&module)).unwrap(),
        [] as [u8; 0]
    );
    assert_eq!(
        fs::read_to_string(base.source().join(&owner_path)).unwrap(),
        base_catalog
    );
    assert_eq!(
        fs::read_to_string(extension.source().join(&owner_path)).unwrap(),
        adopted
    );
}

fn write_mixed_form_extension(
    extension: &Stand,
    tag: &str,
    folder: &str,
) -> (String, &'static str) {
    let ext_cfg = descriptor(
        "Configuration",
        "Extension",
        93,
        "<NamePrefix>F_</NamePrefix><ConfigurationExtensionPurpose>Customization</ConfigurationExtensionPurpose><ConfigurationExtensionCompatibilityMode>Version8_3_27</ConfigurationExtensionCompatibilityMode><KeepMappingToExtendedConfigurationObjectsByIDs>false</KeepMappingToExtendedConfigurationObjectsByIDs>",
        &format!("<{tag}>Borrowed</{tag}>"),
    );
    extension.write("Configuration.xml", &ext_cfg);
    let adopted = descriptor(
        tag,
        "Borrowed",
        94,
        "<ObjectBelonging>Adopted</ObjectBelonging>",
        "<Form>BorrowedForm</Form><Form>F_Own</Form>",
    );
    extension.write(&format!("{folder}/Borrowed.xml"), &adopted);
    extension.write(
        &format!("{folder}/Borrowed/Forms/BorrowedForm.xml"),
        &descriptor(
            "Form",
            "BorrowedForm",
            95,
            "<ObjectBelonging>Adopted</ObjectBelonging><FormType>Managed</FormType>",
            "",
        ),
    );
    extension.write(
        &format!("{folder}/Borrowed/Forms/F_Own.xml"),
        &descriptor("Form", "F_Own", 96, "<FormType>Managed</FormType>", ""),
    );
    let body_path = format!("{folder}/Borrowed/Forms/F_Own/Ext/Form.xml");
    let form = r#"<Form xmlns="http://v8.1c.ru/8.3/xcf/logform" version="2.20"/>"#;
    extension.write(&body_path, form);
    (adopted, form)
}

#[test]
fn extension_chart_modules_preserve_profile_ownership_and_missing_payload() {
    use crate::project::metadata_model::ModuleRole;
    let stand = extension_stand("Version8_3_27");
    let manifest = stand.0.join("eska.toml");
    let original = fs::read_to_string(&manifest).unwrap();
    fs::write(
        &manifest,
        format!("{original}\n[build]\nplatform_version='8.3.27.2342'\n"),
    )
    .unwrap();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let cases = [
        (
            MetadataKind::ChartOfAccounts,
            "ChartsOfAccounts",
            "<MaxExtDimensionCount>0</MaxExtDimensionCount><ExtDimensionTypes/>",
            ">0<",
            ">1<",
        ),
        (
            MetadataKind::ChartOfCalculationTypes,
            "ChartsOfCalculationTypes",
            "<DependenceOnCalculationTypes>DontUse</DependenceOnCalculationTypes><ActionPeriodUse>false</ActionPeriodUse><BaseCalculationTypes/>",
            ">DontUse<",
            ">Use<",
        ),
        (
            MetadataKind::ChartOfCharacteristicTypes,
            "ChartsOfCharacteristicTypes",
            r#"<Hierarchical>false</Hierarchical><CharacteristicExtValues/><Type xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:v8="http://v8.1c.ru/8.1/data/core"><v8:Type>xs:string</v8:Type><v8:StringQualifiers><v8:Length>0</v8:Length><v8:AllowedLength>Variable</v8:AllowedLength></v8:StringQualifiers></Type>"#,
            ">xs:string<",
            ">xs:decimal<",
        ),
    ];
    for (kind, folder, fields, accepted, unsupported) in cases {
        let owner = create_with_properties(project, kind, "F_Chart", None, &[]);
        let descriptor = stand.source().join(folder).join("F_Chart.xml");
        let body = fs::read_to_string(&descriptor).unwrap();
        let start = body.find("<Properties>").unwrap();
        let end = body.find("</Properties>").unwrap() + "</Properties>".len();
        let native = format!(
            "{}<Properties><Name>F_Chart</Name><UseStandardCommands>true</UseStandardCommands><Characteristics/>{fields}</Properties>{}",
            &body[..start],
            &body[end..]
        );
        let native = if native.contains("<ChildObjects") {
            native
        } else {
            native.replacen(
                &format!("</{}>", kind.designer_tag()),
                &format!("<ChildObjects/></{}>", kind.designer_tag()),
                1,
            )
        };
        fs::write(&descriptor, &native).unwrap();
        let roles = |project: &mut ProjectSession| {
            project.object_schema(Some(&owner)).unwrap().module_roles
        };
        assert_eq!(roles(project), [ModuleRole::Object, ModuleRole::Manager]);
        let req = ObjectRequest::CreateModule {
            owner: owner.clone(),
            role: ModuleRole::Object,
        };
        let plan = project.preview_object(&req).unwrap();
        for changed in [
            native.replacen(accepted, unsupported, 1),
            native.replacen(
                "<Properties>",
                "<Properties><ObjectBelonging>Adopted</ObjectBelonging>",
                1,
            ),
        ] {
            assert_ne!(native, changed);
            fs::write(&descriptor, changed).unwrap();
            assert_eq!(roles(project), [] as [ModuleRole; 0]);
            assert!(project.apply_object(&plan.prepared).is_err());
        }
        fs::write(&descriptor, &native).unwrap();
        let predefined = descriptor.with_extension("").join("Ext/Predefined.xml");
        fs::create_dir_all(predefined.parent().unwrap()).unwrap();
        fs::write(&predefined, "<Predefined/>").unwrap();
        assert_eq!(roles(project), [] as [ModuleRole; 0]);
        assert!(project.apply_object(&plan.prepared).is_err());
        assert!(!predefined.with_file_name("ObjectModule.bsl").exists());
        verify_simple_predefined_chart_preservation(project, &owner, &req, &plan, &predefined);
        assert_eq!(roles(project), [ModuleRole::Manager]);
        assert_eq!(fs::read_to_string(descriptor).unwrap(), native);
    }
}

fn verify_simple_predefined_chart_preservation(
    project: &mut ProjectSession,
    owner: &ObjectId,
    req: &ObjectRequest,
    earlier: &crate::project::metadata_objects::ObjectPlan,
    path: &std::path::Path,
) {
    use crate::project::{metadata_edit::predefined::OwnerKind, metadata_model::ModuleRole};
    let (kind, _) = OwnerKind::from_id(owner).unwrap();
    let extra = match kind {
        OwnerKind::Accounts => {
            "<AccountType>ActivePassive</AccountType><OffBalance>false</OffBalance><Order/><AccountingFlags/>"
        }
        OwnerKind::CalculationTypes => "<ActionPeriodIsBase>false</ActionPeriodIsBase>",
        OwnerKind::Characteristics => {
            "<Type><v8:Type>xs:string</v8:Type><v8:StringQualifiers><v8:Length>0</v8:Length><v8:AllowedLength>Variable</v8:AllowedLength></v8:StringQualifiers></Type><IsFolder>false</IsFolder>"
        }
        OwnerKind::Catalog => unreachable!(),
    };
    let xml = format!(
        r#"<PredefinedData xmlns="http://v8.1c.ru/8.3/xcf/predef" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:v8="http://v8.1c.ru/8.1/data/core" version="2.20" xsi:type="{}"><Item id="8bd9fddc-44a8-58cf-a5ba-81f7c35aa4bb"><Name>Entry</Name><Code>01</Code><Description>{}</Description>{extra}</Item></PredefinedData>"#,
        kind.payload_type(),
        "Запись"
    );
    fs::write(path, &xml).unwrap();
    let roles =
        |project: &mut ProjectSession| project.object_schema(Some(owner)).unwrap().module_roles;
    assert_eq!(roles(project), [ModuleRole::Object, ModuleRole::Manager]);
    assert!(project.apply_object(&earlier.prepared).is_err());
    let plan = project.preview_object(req).unwrap();
    fs::write(path, xml.replace("Запись", "Изменённая запись")).unwrap();
    assert!(project.apply_object(&plan.prepared).is_err());
    fs::write(path, xml.replace("2.20", "2.22")).unwrap();
    assert_eq!(roles(project), [] as [ModuleRole; 0]);
    fs::write(path, xml.replace("</Item>", "<ChildItems/></Item>")).unwrap();
    assert_eq!(roles(project), [] as [ModuleRole; 0]);
    fs::write(path, &xml).unwrap();
    let plan = project.preview_object(req).unwrap();
    assert_eq!(plan.files.len(), 1);
    project.apply_object(&plan.prepared).unwrap();
    assert_eq!(fs::read_to_string(path).unwrap(), xml);
}

#[test]
fn extension_exchange_modules_gate_payload_and_owned_member() {
    use crate::project::metadata_model::ModuleRole;
    let stand = extension_stand("Version8_3_27");
    let manifest = stand.0.join("eska.toml");
    let original = fs::read_to_string(&manifest).unwrap();
    fs::write(
        &manifest,
        format!("{original}\n[build]\nplatform_version='8.3.27.2342'\n"),
    )
    .unwrap();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let owner =
        create_with_properties(project, MetadataKind::ExchangePlan, "F_Exchange", None, &[]);
    create_with_properties(project, MetadataKind::Document, "F_Member", None, &[]);
    let descriptor = stand.source().join("ExchangePlans/F_Exchange.xml");
    let old = fs::read_to_string(&descriptor).unwrap();
    let old = old.replace("<UseStandardCommands>true</UseStandardCommands>", "");
    let accepted = old.replacen("</Properties>",
        "<DistributedInfoBase>false</DistributedInfoBase><IncludeConfigurationExtensions>false</IncludeConfigurationExtensions><UseStandardCommands>false</UseStandardCommands></Properties>", 1);
    fs::write(&descriptor, &accepted).unwrap();
    let ext = stand.source().join("ExchangePlans/F_Exchange/Ext");
    fs::create_dir_all(&ext).unwrap();
    let path = ext.join("Content.xml");
    let content = |items: &str| {
        format!(
            r#"<ExchangePlanContent xmlns="http://v8.1c.ru/8.3/xcf/extrnprops" version="2.20">{items}</ExchangePlanContent>"#
        )
    };
    let canonical =
        r"<Item><Metadata>Document.F_Member</Metadata><AutoRecord>Deny</AutoRecord></Item>";
    let roles =
        |project: &mut ProjectSession| project.object_schema(Some(&owner)).unwrap().module_roles;
    let req = ObjectRequest::CreateModule {
        owner: owner.clone(),
        role: ModuleRole::Object,
    };
    assert_eq!(roles(project), [] as [ModuleRole; 0]);
    fs::write(&path, content("")).unwrap();
    assert_eq!(roles(project), [ModuleRole::Object, ModuleRole::Manager]);
    let empty_plan = project.preview_object(&req).unwrap();
    fs::write(&path, content(canonical)).unwrap();
    assert!(project.apply_object(&empty_plan.prepared).is_err());
    let populated_plan = project.preview_object(&req).unwrap();
    for invalid in [
        content(&canonical.replace("Deny", "Allow")),
        content(&canonical.replace("F_Member", "Other")),
        content(&canonical.replace("Document.", "Catalog.")),
        content(&format!("{canonical}{canonical}")),
        content(canonical).replace("2.20", "2.22"),
    ] {
        fs::write(&path, invalid).unwrap();
        assert_eq!(roles(project), [] as [ModuleRole; 0]);
        assert!(project.apply_object(&populated_plan.prepared).is_err());
    }
    fs::write(&path, content(canonical)).unwrap();
    let document = stand.source().join("Documents/F_Member.xml");
    let doc = fs::read_to_string(&document).unwrap();
    fs::write(
        &document,
        doc.replacen(
            "<Properties>",
            "<Properties><ObjectBelonging>Adopted</ObjectBelonging>",
            1,
        ),
    )
    .unwrap();
    assert_eq!(roles(project), [] as [ModuleRole; 0]);
    assert!(project.apply_object(&populated_plan.prepared).is_err());
    fs::write(&document, doc).unwrap();
    fs::write(
        &descriptor,
        accepted.replace("<DistributedInfoBase>false", "<DistributedInfoBase>true"),
    )
    .unwrap();
    assert_eq!(roles(project), [] as [ModuleRole; 0]);
    assert!(!ext.join("ObjectModule.bsl").exists());
    fs::write(&descriptor, accepted).unwrap();
    let plan = project.preview_object(&req).unwrap();
    project.apply_object(&plan.prepared).unwrap();
    assert_eq!(roles(project), [ModuleRole::Manager]);
    assert_eq!(fs::read_to_string(path).unwrap(), content(canonical));
}

#[test]
fn extension_accumulation_register_modules_require_owned_live_document_link() {
    for profile in ["Balance", "Turnovers"] {
        verify_extension_recorder_register_module_link(MetadataKind::AccumulationRegister, profile);
    }
}

#[test]
fn extension_accounting_and_calculation_modules_require_owned_live_chart_and_registrar() {
    verify_extension_recorder_register_module_link(MetadataKind::AccountingRegister, "false");
    verify_extension_recorder_register_module_link(MetadataKind::CalculationRegister, "Month");
}

fn verify_extension_recorder_register_module_link(kind: MetadataKind, profile: &str) {
    use crate::project::metadata_model::ModuleRole;
    let stand = extension_stand("Version8_3_27");
    let manifest = stand.0.join("eska.toml");
    let original = fs::read_to_string(&manifest).unwrap();
    fs::write(
        &manifest,
        format!("{original}\n[build]\nplatform_version='8.3.27.2342'\n"),
    )
    .unwrap();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let register = create_with_properties(project, kind, "F_Probe", None, &[]);
    create_with_properties(project, MetadataKind::Document, "F_Recorder", None, &[]);
    let type_name = kind.designer_tag();
    let (properties, chart) =
        extension_register_test_profile(project, &stand.source(), kind, profile);
    let register_path = stand.source().join(format!("{type_name}s/F_Probe.xml"));
    let register_xml = fs::read_to_string(&register_path).unwrap().replacen(
        "<Properties>",
        &format!("<Properties>{properties}"),
        1,
    );
    fs::write(&register_path, &register_xml).unwrap();
    let doc_path = stand.source().join("Documents/F_Recorder.xml");
    let original_doc = fs::read_to_string(&doc_path).unwrap();
    let roles =
        |project: &mut ProjectSession| project.object_schema(Some(&register)).unwrap().module_roles;
    let req = ObjectRequest::CreateModule {
        owner: register.clone(),
        role: ModuleRole::RecordSet,
    };
    assert_eq!(roles(project), [] as [ModuleRole; 0]);
    assert!(project.preview_object(&req).is_err());
    let registrar = original_doc.replacen(
        "</Properties>",
        &format!(r#"<Posting>Allow</Posting><RegisterRecords><xr:Item xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" xsi:type="xr:MDObjectRef">{type_name}.F_Probe</xr:Item></RegisterRecords></Properties>"#),
        1,
    );
    fs::write(&doc_path, &registrar).unwrap();
    assert_eq!(roles(project), [ModuleRole::Manager, ModuleRole::RecordSet]);
    let plan = project.preview_object(&req).unwrap();
    for variant in [
        original_doc,
        registrar.replace(".F_Probe", ".Other"),
        registrar.replace(type_name, "Catalog"),
        registrar.replace("xr:MDObjectRef", "xs:MDObjectRef"),
        registrar.replace("<Posting>Allow", "<Posting>Deny"),
        registrar.replace(
            "<Properties>",
            "<Properties><ObjectBelonging>Adopted</ObjectBelonging>",
        ),
    ] {
        fs::write(&doc_path, variant).unwrap();
        assert_eq!(roles(project), [] as [ModuleRole; 0]);
        assert!(project.apply_object(&plan.prepared).is_err());
    }
    fs::write(&doc_path, &registrar).unwrap();
    if let Some(chart) = chart {
        verify_extension_module_chart_guards(
            project,
            &req,
            &plan,
            &register_path,
            &register_xml,
            chart,
        );
    }
    let plan = project.preview_object(&req).unwrap();
    fs::write(
        &register_path,
        register_xml.replace(&format!(">{profile}<"), ">Unknown<"),
    )
    .unwrap();
    assert_eq!(roles(project), [] as [ModuleRole; 0]);
    assert!(project.apply_object(&plan.prepared).is_err());
    fs::write(&register_path, &register_xml).unwrap();
    let plan = project.preview_object(&req).unwrap();
    assert_eq!(plan.files.len(), 1);
    project.apply_object(&plan.prepared).unwrap();
    assert_eq!(fs::read_to_string(&doc_path).unwrap(), registrar);
    assert_eq!(fs::read_to_string(register_path).unwrap(), register_xml);
    assert_eq!(roles(project), [ModuleRole::Manager]);
}

struct ModuleTestChart {
    tag: &'static str,
    path: std::path::PathBuf,
    xml: String,
}

fn extension_register_test_profile(
    project: &mut ProjectSession,
    source: &std::path::Path,
    kind: MetadataKind,
    profile: &str,
) -> (String, Option<ModuleTestChart>) {
    let mut chart_kind = None;
    let properties = match kind {
        MetadataKind::InformationRegister => format!(
            "<WriteMode>RecorderSubordinate</WriteMode><InformationRegisterPeriodicity>{profile}</InformationRegisterPeriodicity>"
        ),
        MetadataKind::AccumulationRegister => format!("<RegisterType>{profile}</RegisterType>"),
        MetadataKind::AccountingRegister => {
            chart_kind = Some(MetadataKind::ChartOfAccounts);
            format!(
                "<Correspondence>{profile}</Correspondence><ChartOfAccounts>ChartOfAccounts.F_Chart</ChartOfAccounts>"
            )
        }
        MetadataKind::CalculationRegister => {
            chart_kind = Some(MetadataKind::ChartOfCalculationTypes);
            format!(
                "<Periodicity>{profile}</Periodicity><ActionPeriod>false</ActionPeriod><BasePeriod>false</BasePeriod><Schedule/><ScheduleValue/><ScheduleDate/><ChartOfCalculationTypes>ChartOfCalculationTypes.F_Chart</ChartOfCalculationTypes>"
            )
        }
        _ => unreachable!(),
    };
    let chart = chart_kind.map(|kind| {
        create_with_properties(project, kind, "F_Chart", None, &[]);
        let folder = match kind {
            MetadataKind::ChartOfAccounts => "ChartsOfAccounts",
            MetadataKind::ChartOfCalculationTypes => "ChartsOfCalculationTypes",
            _ => unreachable!(),
        };
        let path = source.join(folder).join("F_Chart.xml");
        let bytes = fs::read_to_string(&path).unwrap();
        ModuleTestChart {
            tag: kind.designer_tag(),
            path,
            xml: bytes,
        }
    });
    (properties, chart)
}

fn verify_extension_module_chart_guards(
    project: &mut ProjectSession,
    req: &ObjectRequest,
    prepared_plan: &crate::project::metadata_objects::ObjectPlan,
    register_path: &std::path::Path,
    register_xml: &str,
    chart: ModuleTestChart,
) {
    use crate::project::metadata_model::ModuleRole;
    let ModuleTestChart {
        tag,
        path,
        xml: original,
    } = chart;
    let config_path = register_path
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("Configuration.xml");
    let ObjectRequest::CreateModule { owner, .. } = req else {
        unreachable!()
    };
    let roles =
        |project: &mut ProjectSession| project.object_schema(Some(owner)).unwrap().module_roles;
    let config = fs::read_to_string(&config_path).unwrap();
    let declaration = format!("<{tag}>F_Chart</{tag}>");
    assert!(config.contains(&declaration));
    fs::write(&config_path, config.replace(&declaration, "")).unwrap();
    assert_eq!(roles(project), [] as [ModuleRole; 0]);
    assert!(project.apply_object(&prepared_plan.prepared).is_err());
    fs::write(&config_path, config).unwrap();
    let plan = project.preview_object(req).unwrap();
    let changed = original.replacen(
        "</Properties>",
        "<Comment>Изменён план</Comment></Properties>",
        1,
    );
    assert_ne!(original, changed);
    fs::write(&path, changed).unwrap();
    assert!(project.apply_object(&plan.prepared).is_err());
    fs::write(&path, original).unwrap();
    let wrong_chart = register_xml.replace(&format!(">{tag}.F_Chart<"), ">Catalog.F_Chart<");
    fs::write(register_path, wrong_chart).unwrap();
    assert_eq!(roles(project), [] as [ModuleRole; 0]);
    assert!(project.preview_object(req).is_err());
    fs::write(register_path, register_xml).unwrap();
    assert!(
        !register_path
            .with_extension("")
            .join("Ext/RecordSetModule.bsl")
            .exists()
    );
}

#[test]
fn extension_own_information_register_modules_are_profile_bound() {
    use crate::project::metadata_model::ModuleRole;
    let stand = extension_stand("Version8_3_27");
    let manifest = stand.0.join("eska.toml");
    let before_manifest = fs::read_to_string(&manifest).unwrap();
    fs::write(
        &manifest,
        format!("{before_manifest}\n[build]\nplatform_version='8.3.27.2342'\n"),
    )
    .unwrap();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let owner = create_with_properties(
        project,
        MetadataKind::InformationRegister,
        "F_Probe",
        None,
        &[],
    );
    let descriptor = stand.source().join("InformationRegisters/F_Probe.xml");
    let request = |role| ObjectRequest::CreateModule {
        owner: owner.clone(),
        role,
    };
    let schema =
        |project: &mut ProjectSession| project.object_schema(Some(&owner)).unwrap().module_roles;
    assert_eq!(schema(project), [] as [ModuleRole; 0], "undeclared profile");
    let native_shape = fs::read_to_string(&descriptor).unwrap().replacen(
        "<Properties>",
        "<Properties><WriteMode>Independent</WriteMode><InformationRegisterPeriodicity>Nonperiodical</InformationRegisterPeriodicity>",
        1,
    );
    fs::write(&descriptor, &native_shape).unwrap();
    assert_eq!(
        schema(project),
        [ModuleRole::Manager, ModuleRole::RecordSet]
    );

    let stale = project
        .preview_object(&request(ModuleRole::RecordSet))
        .unwrap();
    for invalid in [
        native_shape.replace("Nonperiodical", "RecorderPosition"),
        native_shape.replace("Nonperiodical", "Unknown"),
        native_shape.replace("Nonperiodical", " Day "),
        native_shape.replace("Independent", "RecorderSubordinate"),
        native_shape.replace(
            "<WriteMode>",
            "<WriteMode>Independent</WriteMode><WriteMode>",
        ),
        native_shape.replacen(
            "<Properties>",
            "<Properties><ObjectBelonging>Adopted</ObjectBelonging>",
            1,
        ),
    ] {
        assert_ne!(native_shape, invalid);
        fs::write(&descriptor, invalid).unwrap();
        assert_eq!(schema(project), [] as [ModuleRole; 0]);
        assert!(project.apply_object(&stale.prepared).is_err());
    }
    for period in ["Second", "Day", "Month", "Quarter", "Year"] {
        fs::write(&descriptor, native_shape.replace("Nonperiodical", period)).unwrap();
        assert_eq!(
            schema(project),
            [ModuleRole::Manager, ModuleRole::RecordSet],
            "{period}"
        );
        assert!(project.apply_object(&stale.prepared).is_err(), "{period}");
    }
    let native_shape = native_shape.replace("Nonperiodical", "Day");
    fs::write(&descriptor, &native_shape).unwrap();
    assert!(
        project
            .preview_object(&request(ModuleRole::Object))
            .is_err()
    );

    for (role, relative) in [
        (
            ModuleRole::RecordSet,
            "InformationRegisters/F_Probe/Ext/RecordSetModule.bsl",
        ),
        (
            ModuleRole::Manager,
            "InformationRegisters/F_Probe/Ext/ManagerModule.bsl",
        ),
    ] {
        let request = request(role);
        let plan = project.preview_object(&request).unwrap();
        assert_eq!(plan.files.len(), 1);
        assert_eq!(plan.files[0].path, Path::new(relative));
        assert!(!stand.source().join(relative).exists());
        project.apply_object(&plan.prepared).unwrap();
        assert_eq!(fs::read(stand.source().join(relative)).unwrap(), b"");
        assert!(project.preview_object(&request).is_err());
    }
    assert_eq!(fs::read_to_string(descriptor).unwrap(), native_shape);
    assert_eq!(schema(project), [] as [ModuleRole; 0]);
}

#[test]
fn document_form_presets_match_wizard_and_hash_exact_bom_bytes() {
    use crate::project::{metadata_edit, metadata_objects::DocumentFormPreset};

    let stand = Stand::new();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let owner = id(MetadataKind::Document, "Origin", None);
    let discovery = project.document_form_presets(&owner, true).unwrap();
    for (path, actual) in [
        ("Documents/Origin.xml", &discovery.owner_snapshot),
        ("Configuration.xml", &discovery.configuration_snapshot),
    ] {
        let bytes = fs::read(stand.source().join(path)).unwrap();
        assert!(bytes.starts_with(b"\xef\xbb\xbf"));
        assert_eq!(actual, &metadata_edit::snapshot_bytes(&bytes));
        assert_ne!(actual, &metadata_edit::snapshot_bytes(&bytes[3..]));
    }
    assert_eq!(
        discovery
            .presets
            .iter()
            .map(|(preset, _)| *preset)
            .collect::<Vec<_>>(),
        [DocumentFormPreset::Card, DocumentFormPreset::List]
    );
    for (preset, state) in discovery.presets {
        assert!(state.supported);
        let wizard = project.document_form_wizard(&owner, preset, true).unwrap();
        assert_eq!(
            serde_json::to_value(state).unwrap(),
            serde_json::to_value(wizard).unwrap()
        );
    }
}

fn wizard_numbering(stand: &Stand, shared: bool, length: &str) -> String {
    let mut settings = format!(
        "<NumberType>String</NumberType>{length}<NumberAllowedLength>Variable</NumberAllowedLength>\
         <NumberPeriodicity>Year</NumberPeriodicity><CheckUnique>false</CheckUnique>"
    );
    if shared {
        let config = stand.source().join("Configuration.xml");
        let source = fs::read_to_string(&config).unwrap();
        fs::write(
            config,
            source.replace(
                "<Document>Origin",
                "<DocumentNumerator>Shared</DocumentNumerator><Document>Origin",
            ),
        )
        .unwrap();
        stand.write(
            "DocumentNumerators/Shared.xml",
            &descriptor("DocumentNumerator", "Shared", 30, &settings, ""),
        );
        settings.push_str("<Numerator>DocumentNumerator.Shared</Numerator>");
    }
    settings.push_str("<Autonumbering>false</Autonumbering><InputByString/>");
    settings
}

#[test]
fn document_form_number_follows_the_owner_in_discovery_and_live_plans() {
    use crate::project::metadata_objects::DocumentFormPreset;

    for (shared, length, numbered) in [
        (false, "", true),
        (false, "<NumberLength>9</NumberLength>", true),
        (false, "<NumberLength>0</NumberLength>", false),
        (true, "<NumberLength>12</NumberLength>", true),
        (true, "<NumberLength>0</NumberLength>", false),
        (true, "", false),
        (false, "<NumberLength/>", false),
        (false, "<NumberLength>bad</NumberLength>", false),
    ] {
        let stand = Stand::new();
        let properties = wizard_numbering(&stand, shared, length);
        let path = stand.source().join("Documents/Origin.xml");
        let original = fs::read_to_string(&path).unwrap();
        let xml = original.replacen("</Properties>", &format!("{properties}</Properties>"), 1);
        fs::write(&path, &xml).unwrap();
        let mut workspace = stand.workspace();
        let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
        let owner = id(MetadataKind::Document, "Origin", None);
        let discovery = project.document_form_presets(&owner, true).unwrap();
        assert_eq!(discovery.presets.len(), 2);
        for (preset, state) in discovery.presets {
            let direct = project.document_form_wizard(&owner, preset, false).unwrap();
            let expected = match (numbered, preset) {
                (false, _) => vec!["Date", "Self"],
                (true, DocumentFormPreset::Card) => vec!["Number", "Date", "Self"],
                (true, DocumentFormPreset::List) => vec!["Date", "Number", "Self"],
            };
            for wizard in [&state, &direct] {
                let keys: Vec<_> = wizard.fields.iter().map(|f| f.key.as_str()).collect();
                assert_eq!(keys, expected, "{properties} {preset:?}");
            }
            let preview = project.preview_object(&ObjectRequest::CreateDocumentForm {
                owner: owner.clone(),
                name: "Probe".into(),
                preset,
                fields: vec!["Date".into(), "Number".into()],
                make_default: false,
                expected_default: None,
            });
            if numbered {
                let plan = preview.unwrap();
                let payload = plan
                    .files
                    .iter()
                    .find(|file| file.path.ends_with("Ext/Form.xml"))
                    .unwrap();
                let content = std::str::from_utf8(payload.after.as_deref().unwrap()).unwrap();
                let form = xml::document(content).unwrap();
                let path = match preset {
                    DocumentFormPreset::Card => "Object.Number",
                    DocumentFormPreset::List => "List.Number",
                };
                assert!(
                    form.descendants()
                        .any(|node| node.has_tag_name("DataPath") && node.text() == Some(path))
                );
            } else {
                assert!(
                    matches!(
                        preview,
                        Err(ObjectError::Invalid {
                            field: "fields",
                            reason: "unknown_field"
                        })
                    ),
                    "{properties} {preset:?}"
                );
            }
        }
        assert_eq!(fs::read_to_string(&path).unwrap(), xml);
        assert!(
            !stand
                .source()
                .join("Documents/Origin/Forms/Probe.xml")
                .exists()
        );
        assert!(!stand.source().join("Documents/Origin/Forms/Probe").exists());
    }
}

#[test]
fn disabled_document_number_cannot_be_reintroduced_by_a_colliding_attribute() {
    for name in ["Number", "number", "Номер"] {
        let stand = Stand::new();
        let path = stand.source().join("Documents/Origin.xml");
        let xml = fs::read_to_string(&path)
            .unwrap()
            .replacen(
                "</Properties>",
                "<NumberLength>0</NumberLength></Properties>",
                1,
            )
            .replace("<Name>Self</Name>", &format!("<Name>{name}</Name>"));
        fs::write(path, xml).unwrap();
        let mut workspace = stand.workspace();
        let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
        let owner = id(MetadataKind::Document, "Origin", None);
        assert!(
            project.document_form_presets(&owner, true).is_none(),
            "{name}"
        );
    }
}

#[test]
fn document_form_presets_keep_list_when_card_default_is_ambiguous() {
    use crate::project::metadata_objects::DocumentFormPreset;

    let stand = Stand::new();
    let path = stand.source().join("Documents/Origin.xml");
    let input = fs::read_to_string(&path).unwrap();
    fs::write(
        &path,
        input.replacen("</Properties>", "<DefaultObjectForm/></Properties>", 1),
    )
    .unwrap();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let owner = id(MetadataKind::Document, "Origin", None);
    assert!(
        project
            .document_form_wizard(&owner, DocumentFormPreset::Card, true)
            .is_err()
    );
    let discovery = project.document_form_presets(&owner, true).unwrap();
    assert_eq!(discovery.presets.len(), 1);
    assert_eq!(discovery.presets[0].0, DocumentFormPreset::List);
    assert!(discovery.presets[0].1.supported);
}

#[test]
fn document_form_presets_do_not_advertise_unsupported_xml() {
    let stand = Stand::new();
    let path = stand.source().join("Documents/Origin.xml");
    let input = fs::read_to_string(&path).unwrap();
    fs::write(&path, input.replace("version=\"2.20\"", "version=\"2.19\"")).unwrap();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    assert!(
        project
            .document_form_presets(&id(MetadataKind::Document, "Origin", None), true)
            .is_none()
    );
}

#[test]
fn document_form_presets_mark_protected_descriptors_read_only() {
    for protected in ["Documents/Origin.xml", "Configuration.xml"] {
        let stand = Stand::new();
        let mut workspace = stand.workspace();
        let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
        let project_root = project.project().root().to_path_buf();
        let source_root = project.project().source().to_path_buf();
        let _restriction = project
            .source_protections
            .acquire(
                &project_root,
                &source_root,
                Path::new(protected),
                Path::new(protected),
            )
            .unwrap();
        let discovery = project
            .document_form_presets(&id(MetadataKind::Document, "Origin", None), true)
            .unwrap();
        assert_eq!(discovery.presets.len(), 2);
        assert!(
            discovery.presets.iter().all(|(_, state)| !state.supported),
            "{protected}"
        );
    }
}

#[test]
fn document_form_presets_do_not_mix_changed_bytes_with_session_context() {
    for path in ["Configuration.xml", "Documents/Origin.xml"] {
        let stand = Stand::new();
        let mut workspace = stand.workspace();
        let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
        let owner = id(MetadataKind::Document, "Origin", None);
        project.object_schema_with_context(Some(&owner)).unwrap();
        let source = stand.source().join(path);
        let original = fs::read_to_string(&source).unwrap();
        fs::write(&source, format!("{original}\r\n")).unwrap();
        assert!(
            project.document_form_presets(&owner, true).is_none(),
            "{path}"
        );
    }
}

#[test]
fn document_form_discovery_respects_another_sessions_lease() {
    let stand = Stand::new();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let owner = id(MetadataKind::Document, "Origin", None);
    let lease = SourceLease::acquire(
        project.project().root(),
        &[stand.source().join("Configuration.xml")],
    )
    .unwrap();
    let locked = project.document_form_presets(&owner, true).unwrap();
    assert!(locked.presets.iter().all(|(_, state)| !state.supported));
    drop(lease);
    let released = project.document_form_presets(&owner, true).unwrap();
    assert!(released.presets.iter().all(|(_, state)| state.supported));
}

#[test]
fn document_form_read_only_reuses_schema_and_reads_just_the_two_snapshots() {
    use crate::project::metadata_objects::DocumentFormPreset;

    let stand = Stand::new();
    stand.write("HTTPServices/Api.xml", "unrelated invalid descriptor");
    stand.write("Documents/Origin/Forms/Main.xml", "unrelated invalid form");
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let owner = id(MetadataKind::Document, "Origin", None);
    project.object_schema_with_context(Some(&owner)).unwrap();
    let bytes = ["Documents/Origin.xml", "Configuration.xml"]
        .map(|path| fs::metadata(stand.source().join(path)).unwrap().len())
        .iter()
        .sum::<u64>();
    for preset in [
        None,
        Some(DocumentFormPreset::Card),
        Some(DocumentFormPreset::List),
    ] {
        let before = project.source_io_stats();
        let cache = project.cache_stats();
        if let Some(preset) = preset {
            let direct = project.document_form_wizard(&owner, preset, false).unwrap();
            assert!(!direct.supported);
            assert_eq!(direct.fields.len(), 3);
        } else {
            let discovery = project.document_form_presets(&owner, false).unwrap();
            assert_eq!(discovery.presets.len(), 2);
            assert!(
                discovery
                    .presets
                    .iter()
                    .all(|(_, item)| !item.supported && item.fields.len() == 3)
            );
        }
        let after = project.source_io_stats();
        assert_eq!(after.xml_reads - before.xml_reads, 2);
        assert_eq!(after.xml_bytes - before.xml_bytes, bytes);
        assert_eq!(after.directory_reads, before.directory_reads);
        assert_eq!(project.cache_stats().parses, cache.parses);
        assert_eq!(project.cache_stats().hits, cache.hits);
    }
}

#[test]
fn document_form_checked_variant_survives_eviction_and_requires_refresh() {
    use crate::project::metadata_workspace::CacheLimits;

    let stand = Stand::new();
    let path = stand.source().join("Configuration.xml");
    let original = fs::read_to_string(&path).unwrap().replace(
        "</Properties>",
        "<ScriptVariant xmlns='urn:ignored'>English</ScriptVariant><ScriptVariant>Russian</ScriptVariant></Properties>",
    );
    fs::write(&path, &original).unwrap();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let owner = id(MetadataKind::Document, "Origin", None);
    for descriptors in [32, 0] {
        project.set_cache_limits(CacheLimits {
            descriptors,
            ..CacheLimits::default()
        });
        let discovery = project.document_form_presets(&owner, false).unwrap();
        assert_eq!(discovery.presets[0].1.default_name, "ФормаДокумента");
        assert_eq!(discovery.presets[1].1.default_name, "ФормаСписка");
    }
    fs::write(&path, original.replace("Russian", "English")).unwrap();
    assert!(project.document_form_presets(&owner, false).is_none());
    project
        .changed_paths(&[PathBuf::from("Configuration.xml")])
        .unwrap();
    let updated = project.document_form_presets(&owner, false).unwrap();
    assert_eq!(updated.presets[0].1.default_name, "DocumentForm");
    assert_eq!(updated.presets[1].1.default_name, "ListForm");
}

#[test]
fn document_form_file_support_includes_inline_objects_only_when_advertising_creation() {
    use crate::project::metadata_objects::DocumentFormPreset;

    let stand = Stand::new();
    let child = "00000000-0000-4000-8000-000000000003";
    stand.write("Ext/ParentConfigurations.bin", &format!(
        "{{6,0,1,{child},0,{child},\"1.0\",\"Vendor\",\"Configuration\",1,0,0,{child},{child},0,0,0,1,0,0,0,1,0,1,0,1,1,1,1}}"
    ));
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let owner = id(MetadataKind::Document, "Origin", None);
    let direct = project
        .document_form_wizard(&owner, DocumentFormPreset::Card, true)
        .unwrap();
    assert!(direct.supported);
    let discovery = project.document_form_presets(&owner, true).unwrap();
    assert!(discovery.presets.iter().all(|(_, item)| !item.supported));
    stand.write("Ext/ParentConfigurations.bin", "{6,0,0,0,0,0}");
    let unlocked = project.document_form_presets(&owner, true).unwrap();
    assert!(unlocked.presets.iter().all(|(_, item)| item.supported));
}

#[test]
fn document_form_requires_declared_identity_and_respects_script_text_nodes() {
    use crate::project::metadata_objects::DocumentFormPreset;

    let stand = Stand::new();
    stand.write(
        "Documents/Hidden.xml",
        &descriptor("Document", "Hidden", 200, "", ""),
    );
    let path = stand.source().join("Configuration.xml");
    let original = fs::read_to_string(&path).unwrap();
    let config = original.replace(
        "</Properties>",
        "<ScriptVariant>Rus<!-- split -->sian</ScriptVariant></Properties>",
    );
    fs::write(&path, &config).unwrap();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let hidden = id(MetadataKind::Document, "Hidden", None);
    assert!(project.document_form_presets(&hidden, true).is_none());
    assert!(
        project
            .document_form_wizard(&hidden, DocumentFormPreset::Card, false)
            .is_err()
    );
    let owner = id(MetadataKind::Document, "Origin", None);
    let discovery = project.document_form_presets(&owner, true).unwrap();
    assert_eq!(discovery.presets[0].1.default_name, "DocumentForm");
    fs::write(&path, config.replace("<!-- split -->", "")).unwrap();
    assert!(project.document_form_presets(&owner, true).is_none());
    // The direct method can resolve live XML independently of the schema generation.
    let direct = project
        .document_form_wizard(&owner, DocumentFormPreset::Card, false)
        .unwrap();
    assert_eq!(direct.default_name, "ФормаДокумента");
    assert!(!direct.supported);
    stand.write(
        "Documents/Origin.xml",
        &descriptor("Document", "Hidden", 200, "", ""),
    );
    assert!(project.document_form_presets(&owner, true).is_none());
    assert!(
        project
            .document_form_wizard(&owner, DocumentFormPreset::Card, true)
            .is_err()
    );
}

#[test]
fn blank_spreadsheet_creation_is_reviewed_and_semantically_empty() {
    let stand = Stand::new();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    for (parent, name, path, rows) in [
        (None, "Empty", "CommonTemplates/Empty/Ext/Template.xml", 0),
        (
            Some(id(MetadataKind::Document, "Origin", None)),
            "Grid",
            "Documents/Origin/Templates/Grid/Ext/Template.xml",
            10,
        ),
    ] {
        let mut spec = BlankSpreadsheetSpec {
            name: name.to_owned(),
            parent,
            rows,
            columns: 8,
            language: "ru".to_owned(),
        };
        let plan = project.preview_create_blank_spreadsheet(&spec).unwrap();
        assert!(!stand.source().join(path).exists());
        let prepared = plan.prepared;
        spec.columns += 1;
        assert!(
            project
                .apply_create_blank_spreadsheet(&spec, &prepared)
                .is_err()
        );
        assert!(!stand.source().join(path).exists());
        spec.columns -= 1;
        let result = project
            .apply_create_blank_spreadsheet(&spec, &prepared)
            .unwrap();
        let object = result.object_id.unwrap();
        let bytes = fs::read(stand.source().join(path)).unwrap();
        let xml = roxmltree::Document::parse(std::str::from_utf8(&bytes).unwrap()).unwrap();
        assert_eq!(
            xml.root_element()
                .children()
                .filter(
                    |node| node.has_tag_name(("http://v8.1c.ru/8.2/data/spreadsheet", "rowsItem"))
                )
                .count(),
            1
        );
        assert!(
            !xml.descendants()
                .any(|node| node.has_tag_name(("http://v8.1c.ru/8.2/data/spreadsheet", "c")))
        );
        let layout =
            serde_json::to_value(project.spreadsheet_layout(&object, false, true).unwrap())
                .unwrap();
        assert_eq!(layout["layout"]["columnCount"], 8);
        assert_eq!(layout["layout"]["virtualRows"], rows);
        assert_eq!(layout["layout"]["rows"][0]["cells"], serde_json::json!([]));
        assert_eq!(layout["writable"], true);
        assert!(
            project
                .apply_create_blank_spreadsheet(&spec, &prepared)
                .is_err()
        );
    }
}

#[test]
fn blank_spreadsheet_creation_rejects_unverified_profile_and_dimensions() {
    let stand = Stand::new();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let mut spec = BlankSpreadsheetSpec {
        name: "Blank".to_owned(),
        parent: None,
        rows: 100_001,
        columns: 8,
        language: "ru".to_owned(),
    };
    assert!(project.preview_create_blank_spreadsheet(&spec).is_err());
    spec.rows = 10;
    spec.columns = 0;
    assert!(project.preview_create_blank_spreadsheet(&spec).is_err());
    spec.columns = 8;
    spec.language = "en".to_owned();
    assert!(project.preview_create_blank_spreadsheet(&spec).is_err());
    spec.language = "ru".to_owned();
    let plan = project.preview_create_blank_spreadsheet(&spec).unwrap();
    let original = fs::read_to_string(stand.source().join("Configuration.xml")).unwrap();
    stand.write(
        "Configuration.xml",
        &original.replace("version=\"2.20\"", "version=\"2.22\""),
    );
    assert!(project.preview_create_blank_spreadsheet(&spec).is_err());
    assert!(
        project
            .apply_create_blank_spreadsheet(&spec, &plan.prepared)
            .is_err()
    );
    assert!(!stand.source().join("CommonTemplates/Blank.xml").exists());
}

#[test]
fn blank_spreadsheet_insert_cells_is_atomic_and_snapshot_bound() {
    use crate::project::metadata_workspace::{NewCellContent, NewSpreadsheetCell};
    let stand = Stand::new();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let spec = BlankSpreadsheetSpec {
        name: "Insert".into(),
        parent: None,
        rows: 10,
        columns: 8,
        language: "ru".into(),
    };
    let plan = project.preview_create_blank_spreadsheet(&spec).unwrap();
    let owner = project
        .apply_create_blank_spreadsheet(&spec, &plan.prepared)
        .unwrap()
        .object_id
        .unwrap();
    let body = stand
        .source()
        .join("CommonTemplates/Insert/Ext/Template.xml");
    let before = fs::read(&body).unwrap();
    let view =
        serde_json::to_value(project.spreadsheet_layout(&owner, false, true).unwrap()).unwrap();
    let snapshot = view["snapshot"].as_str().unwrap();
    let cells = [
        NewSpreadsheetCell {
            row: 0,
            column: 0,
            format_index: None,
            patch: None,
            content: NewCellContent::Text {
                text: "Заголовок".into(),
            },
        },
        NewSpreadsheetCell {
            row: 0,
            column: 3,
            format_index: None,
            patch: None,
            content: NewCellContent::Parameter {
                name: "Товар".into(),
                detail: Some("Номенклатура".into()),
            },
        },
    ];
    let reviewed = project
        .insert_spreadsheet_cells(&owner, snapshot, &cells, None)
        .unwrap();
    assert_eq!(reviewed.inserted, 2);
    assert_eq!(fs::read(&body).unwrap(), before);
    assert!(
        project
            .insert_spreadsheet_cells(&owner, snapshot, &cells, Some("bad"))
            .is_err()
    );
    assert_eq!(fs::read(&body).unwrap(), before);
    let applied = project
        .insert_spreadsheet_cells(&owner, snapshot, &cells, Some(&reviewed.output_snapshot))
        .unwrap();
    assert_eq!(applied.result_snapshot, reviewed.result_snapshot);
    assert_ne!(fs::read(&body).unwrap(), before);
    assert!(
        project
            .insert_spreadsheet_cells(&owner, snapshot, &cells, Some(&reviewed.output_snapshot))
            .is_err()
    );
}
