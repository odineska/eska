use std::fs;

use super::*;
use crate::project::{metadata_model::ProjectScope, metadata_workspace::MetadataWorkspace};

const XML: &str = "CommonForms/Card/Ext/Form.xml";
const MODULE: &str = "CommonForms/Card/Ext/Form/Module.bsl";
const CLIENT: &str = "&AtClient\nProcedure OpenCard(Stop)\nEndProcedure\n";

fn fixture(script: &str) -> (tempfile::TempDir, MetadataWorkspace, FormEditRequest) {
    let root = tempfile::tempdir_in(std::env::var_os("ESKA_TEST_ROOT").unwrap()).unwrap();
    fs::write(
        root.path().join("eska.toml"),
        "[project]\ntype='configuration'\n",
    )
    .unwrap();
    let src = root.path().join("src");
    fs::create_dir_all(src.join(MODULE).parent().unwrap()).unwrap();
    let md = "http://v8.1c.ru/8.3/MDClasses";
    fs::write(
        src.join("Configuration.xml"),
        format!(
            "<MetaDataObject xmlns='{md}' version='2.20'><Configuration uuid='11111111-1111-4111-8111-111111111111'>\
             <Properties><Name>Demo</Name><ScriptVariant>{script}</ScriptVariant></Properties>\
             <ChildObjects><CommonForm>Card</CommonForm></ChildObjects></Configuration></MetaDataObject>"
        ),
    )
    .unwrap();
    fs::write(
        src.join("CommonForms/Card.xml"),
        format!(
            "<MetaDataObject xmlns='{md}' version='2.20'><CommonForm uuid='22222222-2222-4222-8222-222222222222'>\
             <Properties><Name>Card</Name><FormType>Managed</FormType></Properties></CommonForm></MetaDataObject>"
        ),
    )
    .unwrap();
    let xml = metadata_form_edit::empty_form();
    fs::write(src.join(XML), &xml).unwrap();
    let workspace = MetadataWorkspace::open(root.path(), &[], false).unwrap();
    let request = FormEditRequest {
        form: ObjectId::from_parts(None, "common-form", "Card"),
        snapshot: snapshot(&xml),
        operations: vec![binding("OnOpen", "OpenCard")],
    };
    (root, workspace, request)
}

fn binding(event: &str, handler: &str) -> FormOperation {
    FormOperation::SetEvent {
        target: FormTarget::Root {},
        event: event.into(),
        handler: Some(handler.into()),
        require_existing: true,
    }
}

#[test]
fn strict_preview_rejects_unproven_procedures_without_writes() {
    let (_root, mut workspace, mut request) = fixture("English");
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let src = project.project().source();
    let xml = fs::read(src.join(XML)).unwrap();
    for (module, reason) in [
        (
            "// Procedure OpenCard(Cancel) EndProcedure",
            "unknown_handler",
        ),
        (
            "Text = \"Procedure OpenCard(X) EndProcedure\";",
            "unknown_handler",
        ),
        ("&AtClient\nProcedure OpenCard(Cancel)", "invalid_module"),
        (
            "&AtClient\nFunction OpenCard(A) EndFunction",
            "invalid_handler_signature",
        ),
        (
            "&AtClient\nProcedure OpenCard() EndProcedure",
            "invalid_handler_signature",
        ),
        (
            "&AtClient\nProcedure OpenCard(A,B) EndProcedure",
            "invalid_handler_signature",
        ),
        (
            "&AtClient\nProcedure OpenCard(If) EndProcedure",
            "invalid_handler_signature",
        ),
        (
            "&AtClient\nProcedure OpenCard(Знач) EndProcedure",
            "invalid_handler_signature",
        ),
        (
            "&AtClient\nProcedure OpenCard(A = 0) EndProcedure",
            "invalid_handler_signature",
        ),
        (
            "&AtServer\nProcedure OpenCard(A) EndProcedure",
            "wrong_handler_context",
        ),
        (
            "Procedure OpenCard(A) EndProcedure",
            "unsupported_handler_context",
        ),
        (
            "&AtServer\n&AtClient\nProcedure OpenCard(A) EndProcedure",
            "unsupported_handler_context",
        ),
        (
            "#If Client Then\n&AtClient\nProcedure OpenCard(A) EndProcedure\n#EndIf",
            "unsupported_handler_context",
        ),
        (
            "#Если Клиент Тогда\n&НаКлиенте\nПроцедура OpenCard(А) КонецПроцедуры\n#КонецЕсли",
            "unsupported_handler_context",
        ),
        (
            "&Before(\"Other\")\n&AtClient\nProcedure OpenCard(A) EndProcedure",
            "unsupported_handler_context",
        ),
        (
            "&НаКлиенте\n&После(\"Other\")\nПроцедура OpenCard(А) КонецПроцедуры",
            "unsupported_handler_context",
        ),
        (
            "&AtClient\nProcedure OpenCard(A) EndProcedure\n&AtClient\nProcedure opencard(A) EndProcedure",
            "ambiguous_handler",
        ),
    ] {
        fs::write(src.join(MODULE), module).unwrap();
        assert!(
            matches!(
                project.preview_form_edit(&request),
                Err(FormEditError::Invalid { field: "handler", reason: actual }) if actual == reason
            ),
            "{module}"
        );
        assert_eq!(fs::read(src.join(XML)).unwrap(), xml);
        assert_eq!(fs::read(src.join(MODULE)).unwrap(), module.as_bytes());
    }
    request.operations = vec![binding("OnCreateAtServer", "OpenCard")];
    for module in [
        "&AtServerNoContext\nProcedure OpenCard(A,B) EndProcedure",
        "&AtClient\nProcedure OpenCard(A,B) EndProcedure",
        "&AtServer\nProcedure OpenCard(A) EndProcedure",
        "&AtServer\nProcedure OpenCard(A,a) EndProcedure",
        "&AtServer\nProcedure OpenCard(A,) EndProcedure",
    ] {
        fs::write(src.join(MODULE), module).unwrap();
        assert!(project.preview_form_edit(&request).is_err(), "{module}");
    }
}

#[test]
fn checked_handlers_share_one_input_and_revalidate_even_an_unchanged_binding() {
    let (_root, mut workspace, mut request) = fixture("Russian");
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let src = project.project().source().to_owned();
    let module = concat!(
        "\u{feff}#Область Обработчики\r\n",
        "&НаКлиенте // явная директива\r\nПроцедура OPENCARD(Отказ)\r\nКонецПроцедуры\r\n",
        "&НаСервере\r\nПроцедура Подготовить(Отказ,\r\n СтандартнаяОбработка)\r\n",
        "КонецПроцедуры\r\n#КонецОбласти\r\n"
    );
    fs::write(src.join(MODULE), module).unwrap();
    request
        .operations
        .push(binding("OnCreateAtServer", "Подготовить"));
    let plan = project.preview_form_edit(&request).unwrap();
    assert_eq!(plan.input_snapshots.len(), 2);
    assert_eq!(plan.input_snapshots[Path::new(MODULE)], snapshot(module));
    assert!(plan.output().contains(">OpenCard</"));
    assert!(plan.output().contains(">Подготовить</"));
    let saved = project.apply_form_edit(&plan.prepared).unwrap();
    assert_eq!(saved.snapshot, plan.prepared.expected_output_snapshot);
    assert_eq!(fs::read(src.join(MODULE)).unwrap(), module.as_bytes());
    request.snapshot = saved.snapshot;
    let same = project.preview_form_edit(&request).unwrap();
    assert!(same.is_empty());
    assert!(
        project
            .apply_form_edit(&same.prepared)
            .unwrap()
            .refresh
            .is_none()
    );
    let changed = module.replace("&НаКлиенте", "&НаСервере");
    fs::write(src.join(MODULE), &changed).unwrap();
    assert!(matches!(
        project.preview_form_edit(&request),
        Err(FormEditError::Invalid {
            reason: "wrong_handler_context",
            ..
        })
    ));
    assert!(matches!(
        project.apply_form_edit(&same.prepared),
        Err(FormEditError::Edit(EditError::Conflict))
    ));
    assert_eq!(fs::read(src.join(XML)).unwrap(), plan.output().as_bytes());
    assert_eq!(fs::read(src.join(MODULE)).unwrap(), changed.as_bytes());
}

#[test]
fn publication_rechecks_the_module_after_reconstruction_under_the_source_lease() {
    let (_root, mut workspace, request) = fixture("English");
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let src = project.project().source().to_owned();
    let module = src.join(MODULE);
    fs::write(&module, CLIENT).unwrap();
    let preview = project.preview_form_edit(&request).unwrap();
    let guard = Guard::acquire(project.project().root()).unwrap();
    guard.check_clear(&src).unwrap();
    let plan = project
        .preview_prepared_form_edit(&preview.prepared)
        .unwrap();
    let lease =
        SourceLease::acquire(project.project().root(), std::slice::from_ref(&module)).unwrap();
    assert!(matches!(
        project.publish_form_plan(&plan.path, &plan.input_snapshots, &plan.edit, true),
        Err(FormEditError::Edit(EditError::Busy))
    ));
    drop(lease);
    // Change only the dependency between rebuilding the approved plan and taking the lease.
    let changed = format!("{CLIENT}// another editor\n");
    fs::write(&module, &changed).unwrap();
    assert!(matches!(
        project.publish_form_plan(&plan.path, &plan.input_snapshots, &plan.edit, true),
        Err(FormEditError::Edit(EditError::Conflict))
    ));
    assert_eq!(
        fs::read(src.join(XML)).unwrap(),
        preview.original().as_bytes()
    );
    assert_eq!(fs::read(module).unwrap(), changed.as_bytes());
}

#[test]
fn local_looking_module_does_not_authorize_an_extension_binding() {
    let (root, _, request) = fixture("English");
    fs::write(
        root.path().join("eska.toml"),
        "[project]\ntype='extension'\n",
    )
    .unwrap();
    let src = root.path().join("src");
    let descriptor = src.join("Configuration.xml");
    let xml = fs::read_to_string(&descriptor).unwrap().replace(
        "</Properties>",
        "<ConfigurationExtensionPurpose>Patch</ConfigurationExtensionPurpose></Properties>",
    );
    fs::write(descriptor, xml).unwrap();
    fs::write(src.join(MODULE), CLIENT).unwrap();
    let mut workspace = MetadataWorkspace::open(root.path(), &[], false).unwrap();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let mut inputs = BTreeMap::new();
    assert!(matches!(
        project.form_handler_module(&request, Path::new(XML), &mut inputs, false),
        Err(FormEditError::Invalid {
            reason: "extension_handler_unsupported",
            ..
        })
    ));
    assert!(inputs.is_empty());
    assert!(project.preview_form_edit(&request).is_err());
}

#[test]
fn a_missing_form_module_cannot_fall_back_to_another_role_or_another_owner() {
    let (_root, mut workspace, request) = fixture("English");
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let src = project.project().source().to_owned();
    fs::write(src.join("CommonForms/Card/Ext/ObjectModule.bsl"), CLIENT).unwrap();
    fs::create_dir_all(src.join("CommonForms/Other/Ext/Form")).unwrap();
    fs::write(src.join("CommonForms/Other/Ext/Form/Module.bsl"), CLIENT).unwrap();
    assert!(matches!(
        project.preview_form_edit(&request),
        Err(FormEditError::Invalid {
            reason: "missing_module",
            ..
        })
    ));
    fs::write(src.join(MODULE), CLIENT).unwrap();
    let plan = project.preview_form_edit(&request).unwrap();
    fs::remove_file(src.join(MODULE)).unwrap();
    assert!(matches!(
        project.preview_prepared_form_edit(&plan.prepared),
        Err(FormEditError::Edit(EditError::Conflict))
    ));
    assert!(matches!(
        project.apply_form_edit(&plan.prepared),
        Err(FormEditError::Edit(EditError::Conflict))
    ));
    assert!(!src.join(MODULE).exists());
    assert_eq!(fs::read(src.join(XML)).unwrap(), plan.original().as_bytes());
}

#[cfg(unix)]
#[test]
fn module_aliases_inside_and_outside_the_source_root_are_rejected() {
    use std::os::unix::fs::symlink;

    let (root, mut workspace, request) = fixture("English");
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let src = project.project().source().to_owned();
    let module = src.join(MODULE);
    for alias in [src.join("Other.bsl"), root.path().join("Outside.bsl")] {
        fs::write(&module, CLIENT).unwrap();
        let plan = project.preview_form_edit(&request).unwrap();
        fs::rename(&module, &alias).unwrap();
        symlink(&alias, &module).unwrap();
        assert!(project.preview_form_edit(&request).is_err());
        assert!(project.apply_form_edit(&plan.prepared).is_err());
        assert_eq!(fs::read(&alias).unwrap(), CLIENT.as_bytes());
        assert_eq!(fs::read(src.join(XML)).unwrap(), plan.original().as_bytes());
        fs::remove_file(&module).unwrap();
    }
}
