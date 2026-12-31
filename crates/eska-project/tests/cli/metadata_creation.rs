//! Creation works through the standalone CLI without an IDE, platform or executable on PATH.

use std::{
    fs,
    io::Write,
    process::{Output, Stdio},
};

use serde_json::{Value, json};

use super::{TestDir, command};

#[path = "../../../../tests/fixtures/periodic-attribute/mod.rs"]
mod periodic_sample;

#[path = "accumulation_attribute.rs"]
mod accumulation_attribute;

#[path = "accumulation_dimension.rs"]
mod accumulation_dimension;

#[path = "accumulation_resource.rs"]
mod accumulation_resource;

#[path = "form_projection.rs"]
mod form_projection;

#[path = "register_discovery.rs"]
mod register_discovery;

#[path = "xml_context.rs"]
mod xml_context;

fn fixture() -> TestDir {
    let directory = TestDir::new();
    fs::write(
        directory.0.join("eska.toml"),
        "[project]\ntype='configuration'\n",
    )
    .unwrap();
    let source = directory.0.join("src");
    for name in ["Ext", "Documents", "Catalogs", "Languages"] {
        fs::create_dir_all(source.join(name)).unwrap();
    }
    fs::write(source.join("Ext/ParentConfigurations.bin"), "{6,0,0,0,0,0}").unwrap();
    fs::write(source.join("Configuration.xml"), descriptor("Configuration", "Demo", 1,
        "<DefaultLanguage>Language.Русский</DefaultLanguage>",
        "<Document>Sale</Document><Catalog>Goods</Catalog><Language>Русский</Language><Language>English</Language>")).unwrap();
    fs::write(
        source.join("Documents/Sale.xml"),
        descriptor(
            "Document",
            "Sale",
            2,
            "<Comment>keep &amp; preserve</Comment><Opaque xmlns='urn:vendor'>untouched</Opaque>",
            "",
        ),
    )
    .unwrap();
    fs::write(
        source.join("Catalogs/Goods.xml"),
        descriptor("Catalog", "Goods", 3, "", ""),
    )
    .unwrap();
    fs::write(
        source.join("Languages/Русский.xml"),
        descriptor(
            "Language",
            "Русский",
            4,
            "<LanguageCode>ru</LanguageCode>",
            "",
        ),
    )
    .unwrap();
    fs::write(
        source.join("Languages/English.xml"),
        descriptor(
            "Language",
            "English",
            5,
            "<LanguageCode>en</LanguageCode>",
            "",
        ),
    )
    .unwrap();
    directory
}

fn descriptor(tag: &str, name: &str, id: u8, properties: &str, children: &str) -> String {
    format!(
        "\u{feff}<?xml version=\"1.0\" encoding=\"UTF-8\"?>\r\n<MetaDataObject xmlns=\"http://v8.1c.ru/8.3/MDClasses\" xmlns:v8=\"http://v8.1c.ru/8.1/data/core\" xmlns:xs=\"http://www.w3.org/2001/XMLSchema\" xmlns:xr=\"http://v8.1c.ru/8.3/xcf/readable\" version=\"2.20\">\r\n  <{tag} uuid=\"11111111-1111-4111-8111-{id:012}\"><Properties><Name>{name}</Name>{properties}</Properties><ChildObjects>{children}</ChildObjects></{tag}>\r\n</MetaDataObject>\r\n"
    )
}

fn output(root: &TestDir, locale: &str, args: &[&str], input: Option<&Value>) -> Output {
    let mut child = command(&root.0, locale)
        .args(["metadata"])
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if let Some(input) = input {
        child
            .stdin
            .take()
            .unwrap()
            .write_all(&serde_json::to_vec(input).unwrap())
            .unwrap();
    } else {
        drop(child.stdin.take());
    }
    child.wait_with_output().unwrap()
}

fn json_output(
    root: &TestDir,
    locale: &str,
    args: &[&str],
    input: Option<&Value>,
    success: bool,
) -> Value {
    let output = output(root, locale, args, input);
    assert_eq!(
        output.status.success(),
        success,
        "stdout={} stderr={}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        output.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["schema_version"], 1);
    value
}

fn preview(root: &TestDir, locale: &str, name: &str) -> Value {
    json_output(
        root,
        locale,
        &[
            "add",
            "attribute",
            "--owner",
            "document:Sale",
            "--name",
            name,
            "--type",
            "string",
            "--length",
            "200",
            "--synonym",
            "ru=Комментарий менеджера",
            "--comment",
            "A&B <keep>",
            "--dry-run",
            "--no-input",
            "--format",
            "json",
        ],
        None,
        true,
    )
}

#[test]
fn creation_discovery_is_read_only_and_independent_of_locale() {
    let root = fixture();
    let path = root.0.join("src/Documents/Sale.xml");
    let original = fs::read(&path).unwrap();
    for arguments in [
        vec!["create-schema"],
        vec!["create-schema", "--owner", "document:Sale"],
    ] {
        let ru = json_output(&root, "ru", &arguments, None, true);
        let en = json_output(&root, "en", &arguments, None, true);
        assert_eq!(ru, en);
        assert!(en["result"]["capabilities"]["primitiveTypes"].is_array());
    }
    assert_eq!(fs::read(path).unwrap(), original);
    assert!(!root.0.join(".eska/metadata/write.lock").exists());
}

#[test]
fn new_document_and_catalog_attributes_keep_a_single_named_string_type() {
    for (domain, relative) in [
        ("document:Sale", "Documents/Sale.xml"),
        ("catalog:Goods", "Catalogs/Goods.xml"),
    ] {
        assert_named_string_creation(domain, relative);
    }
}

#[test]
fn new_own_reference_can_be_made_required_without_platform_export() {
    check_fill_for_new_field(&["--type", "reference", "--reference", "catalog:Goods"]);
    check_fill_for_new_field(&["--type", "reference", "--reference", "document:Sale"]);
}

#[test]
fn new_own_string_can_be_made_required_without_platform_export() {
    check_fill_for_new_field(&["--type", "string", "--length", "20"]);
}

#[test]
fn new_own_number_can_be_made_required_without_platform_export() {
    check_fill_for_new_field(&[
        "--type",
        "number",
        "--digits",
        "15",
        "--fraction-digits",
        "2",
    ]);
    check_fill_for_new_field(&[
        "--type",
        "number",
        "--digits",
        "15",
        "--fraction-digits",
        "2",
        "--nonnegative",
    ]);
}

#[test]
fn new_own_date_can_be_made_required_without_platform_export() {
    for fractions in ["date", "date-time", "time"] {
        check_fill_for_new_field(&["--type", "date", "--date-fractions", fractions]);
    }
}

#[test]
fn new_own_boolean_preserves_native_fill_setting_without_platform_export() {
    check_fill_for_new_field(&["--type", "boolean"]);
}

fn check_fill_for_new_field(type_args: &[&str]) {
    check_fill_for_new_field_with_setup(type_args, |_| {});
}

#[test]
fn new_own_fixed_string_can_be_made_required_without_platform_export() {
    check_fill_for_new_field(&["--type", "string", "--length", "10", "--fixed-length"]);
}

const VARIABLE_STRING_19: &str = "<Type><v8:Type>xs:string</v8:Type><v8:StringQualifiers><v8:Length>19</v8:Length><v8:AllowedLength>Variable</v8:AllowedLength></v8:StringQualifiers></Type>";

fn declare_shared_primitive(root: &TestDir, id: u8, types: &str) {
    let source = root.0.join("src");
    let config = source.join("Configuration.xml");
    let xml = fs::read_to_string(&config).unwrap().replace(
        "<Document>Sale</Document>",
        "<DefinedType>SharedPrimitive</DefinedType><Document>Sale</Document>",
    );
    fs::write(config, xml).unwrap();
    fs::create_dir_all(source.join("DefinedTypes")).unwrap();
    fs::write(
        source.join("DefinedTypes/SharedPrimitive.xml"),
        descriptor("DefinedType", "SharedPrimitive", id, types, ""),
    )
    .unwrap();
}

#[test]
fn new_own_named_primitive_fields_have_native_fill_check_without_platform_export() {
    for types in [
        VARIABLE_STRING_19.to_owned(),
        named_decimal_xml("Any", 15, 2),
        named_decimal_xml("Nonnegative", 15, 2),
    ] {
        check_fill_for_new_field_with_setup(
            &[
                "--type",
                "reference",
                "--reference",
                "defined-type:SharedPrimitive",
            ],
            |root| declare_shared_primitive(root, 6, &types),
        );
    }
}

#[test]
fn new_own_named_reference_fields_have_native_fill_check_without_platform_export() {
    for reference in ["CatalogRef.Goods", "DocumentRef.Sale", "EnumRef.Status"] {
        check_fill_for_new_field_with_setup(
            &[
                "--type",
                "reference",
                "--reference",
                "defined-type:SharedReference",
            ],
            |root| {
                if reference == "EnumRef.Status" {
                    declare_enum(root);
                }
                declare_shared_reference_type(root, reference);
            },
        );
    }
}

fn check_fill_for_new_field_with_setup(type_args: &[&str], setup: impl Fn(&TestDir)) {
    check_fill_for_new_field_created(setup, |root, owner| {
        let mut args = vec!["add", "attribute", "--owner", owner, "--name", "NewField"];
        args.extend_from_slice(type_args);
        args.extend(["--no-input", "--format", "json"]);
        json_output(root, "en", &args, None, true);
    });
}

#[test]
fn new_own_composite_fields_have_native_fill_check_without_platform_export() {
    for types in [
        vec![
            json!({"kind":"reference","object":"catalog:Goods"}),
            json!({"kind":"reference","object":"document:Sale"}),
        ],
        vec![
            json!({"kind":"string","length":19}),
            json!({"kind":"reference","object":"catalog:Goods"}),
        ],
    ] {
        check_fill_for_composite_field(types, |_| {});
    }
}

fn check_fill_for_composite_field(mut types: Vec<Value>, setup: impl Fn(&TestDir)) {
    for _ in 0..2 {
        check_fill_for_new_field_created(&setup, |root, owner| {
            let schema = json_output(root, "en", &["create-schema", "--owner", owner], None, true);
            let request = json!({"schemaVersion":1,"request":{
                "owner":owner,"snapshot":schema["result"]["snapshot"],"kind":"attribute","name":"NewField","types":types
            }});
            json_output(
                root,
                "en",
                &["add", "--input", "-", "--no-input", "--format", "json"],
                Some(&request),
                true,
            );
        });
        types.reverse();
    }
}

fn declare_enum(root: &TestDir) {
    let source = root.0.join("src");
    let config = source.join("Configuration.xml");
    fs::write(
        &config,
        fs::read_to_string(&config).unwrap().replace(
            "<Document>Sale</Document>",
            "<Enum>Status</Enum><Document>Sale</Document>",
        ),
    )
    .unwrap();
    fs::create_dir_all(source.join("Enums")).unwrap();
    fs::write(
        source.join("Enums/Status.xml"),
        descriptor("Enum", "Status", 7, "", ""),
    )
    .unwrap();
}

#[test]
fn new_own_enum_fields_have_native_fill_check_without_platform_export() {
    check_fill_for_new_field_with_setup(
        &["--type", "reference", "--reference", "enum:Status"],
        declare_enum,
    );
    for types in [
        vec![
            json!({"kind":"reference","object":"enum:Status"}),
            json!({"kind":"reference","object":"catalog:Goods"}),
        ],
        vec![
            json!({"kind":"string","length":19}),
            json!({"kind":"reference","object":"enum:Status"}),
        ],
    ] {
        check_fill_for_composite_field(types, declare_enum);
    }
}

fn check_fill_for_new_field_created(setup: impl Fn(&TestDir), create: impl Fn(&TestDir, &str)) {
    let catalog = "src/Catalogs/Goods.xml";
    let document = "src/Documents/Sale.xml";
    for (owner, relative) in [
        ("catalog:Goods", catalog),
        ("catalog:Goods/tabular-section:Rows", catalog),
        ("document:Sale", document),
        ("document:Sale/tabular-section:Rows", document),
    ] {
        let root = fixture();
        setup(&root);
        let path = root.0.join(relative);
        if let Some((parent, _)) = owner.split_once("/tabular-section:") {
            json_output(
                &root,
                "en",
                &[
                    "add",
                    "table-part",
                    "--owner",
                    parent,
                    "--name",
                    "Rows",
                    "--no-input",
                    "--format",
                    "json",
                ],
                None,
                true,
            );
        }
        create(&root, owner);
        let descriptor = fs::read_to_string(&path).unwrap();
        let oid = format!("{owner}/attribute:NewField");
        let view = json_output(
            &root,
            "en",
            &["inspect", "--object", &oid, "--format", "json"],
            None,
            true,
        );
        let editing = &view["result"]["editing"];
        let field = editing["fields"]
            .as_array()
            .unwrap()
            .iter()
            .find(|field| {
                field["path"].as_array().unwrap().last().unwrap()["key"]["name"] == "FillChecking"
            })
            .unwrap();
        assert_eq!(field["value"], "DontCheck");
        let request = json!({
            "schemaVersion": 1, "objectId": oid, "path": field["path"],
            "snapshot": editing["snapshot"], "change": {"kind":"text","value":"ShowError"},
        });
        json_output(
            &root,
            "en",
            &["check", "-", "--format", "json"],
            Some(&request),
            true,
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), descriptor);
        json_output(
            &root,
            "en",
            &["apply", "-", "--format", "json"],
            Some(&request),
            true,
        );
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            descriptor.replacen(
                "<FillChecking>DontCheck</FillChecking>",
                "<FillChecking>ShowError</FillChecking>",
                1,
            )
        );
    }
}

#[test]
fn named_metadata_references_check_the_target_even_without_target_changes_in_the_plan() {
    for (reference, target_name, target_path, target_id, owner_path, owner_id) in [
        (
            "CatalogRef.Goods",
            "Goods",
            "Catalogs/Goods.xml",
            "catalog:Goods",
            "Documents/Sale.xml",
            "document:Sale",
        ),
        (
            "DocumentRef.Sale",
            "Sale",
            "Documents/Sale.xml",
            "document:Sale",
            "Catalogs/Goods.xml",
            "catalog:Goods",
        ),
    ] {
        assert_named_reference_guard(
            reference,
            target_name,
            target_path,
            target_id,
            owner_path,
            owner_id,
        );
    }
}

fn declare_shared_reference_type(root: &TestDir, reference: &str) -> (std::path::PathBuf, String) {
    let source = root.0.join("src");
    let config = source.join("Configuration.xml");
    let original_config = fs::read_to_string(&config).unwrap();
    fs::write(
        &config,
        original_config.replace(
            "<Document>Sale</Document>",
            "<DefinedType>SharedReference</DefinedType><Document>Sale</Document>",
        ),
    )
    .unwrap();
    fs::create_dir_all(source.join("DefinedTypes")).unwrap();
    let definition = source.join("DefinedTypes/SharedReference.xml");
    let named = descriptor(
        "DefinedType",
        "SharedReference",
        6,
        &format!(
            "<Type xmlns:own='http://v8.1c.ru/8.1/data/enterprise/current-config'><v8:Type>own:{reference}</v8:Type></Type>"
        ),
        "",
    );
    fs::write(&definition, &named).unwrap();
    (definition, named)
}

fn declare_codes_register(root: &TestDir, children: &str) -> std::path::PathBuf {
    let source = root.0.join("src");
    let config = source.join("Configuration.xml");
    fs::write(
        &config,
        fs::read_to_string(&config).unwrap().replace(
            "<Document>Sale</Document>",
            "<InformationRegister>Codes</InformationRegister><Document>Sale</Document>",
        ),
    )
    .unwrap();
    fs::create_dir_all(source.join("InformationRegisters")).unwrap();
    let path = source.join("InformationRegisters/Codes.xml");
    fs::write(
        &path,
        descriptor(
            "InformationRegister",
            "Codes",
            7,
            "<InformationRegisterPeriodicity>Nonperiodical</InformationRegisterPeriodicity><WriteMode>Independent</WriteMode>",
            children,
        ),
    )
    .unwrap();
    path
}

#[test]
fn resource_creation_rejects_dimension_and_resource_names_case_insensitively() {
    let root = fixture();
    declare_shared_reference_type(&root, "DocumentRef.Sale");
    let path = declare_codes_register(
        &root,
        "<Resource uuid='00000000-0000-4000-8000-000000000008'><Properties><Name>Buyer</Name></Properties></Resource>\
         <Dimension uuid='00000000-0000-4000-8000-000000000009'><Properties><Name>Code</Name></Properties></Dimension>",
    );
    let original = fs::read(&path).unwrap();
    for (locale, name) in [("ru", "Code"), ("en", "code"), ("ru", "BUYER")] {
        let response = json_output(
            &root,
            locale,
            &[
                "add",
                "resource",
                "--owner",
                "information-register:Codes",
                "--name",
                name,
                "--type",
                "reference",
                "--reference",
                "defined-type:SharedReference",
                "--no-input",
                "--format",
                "json",
            ],
            None,
            false,
        );
        assert_eq!(response["error"]["kind"], "creation_collision", "{name}");
        assert_eq!(fs::read(&path).unwrap(), original);
    }
}

#[test]
fn malformed_definitions_and_targets_are_unavailable_in_discovery_and_preview() {
    let id = "defined-type:SharedReference";
    for (owner, kind, reference, target) in [
        (
            "document:Sale",
            "attribute",
            "CatalogRef.Goods",
            "Catalogs/Goods.xml",
        ),
        (
            "information-register:Codes",
            "resource",
            "DocumentRef.Sale",
            "Documents/Sale.xml",
        ),
    ] {
        let root = fixture();
        let source = root.0.join("src");
        let (definition, _) = declare_shared_reference_type(&root, reference);
        let target = source.join(target);
        let path = if kind == "resource" {
            declare_codes_register(&root, "")
        } else {
            let path = source.join("Documents/Sale.xml");
            for file in [
                &path,
                &definition,
                &target,
                &source.join("Configuration.xml"),
            ] {
                fs::write(
                    file,
                    fs::read_to_string(file).unwrap().replace("2.20", "2.22"),
                )
                .unwrap();
            }
            path
        };
        let original = fs::read(&path).unwrap();
        assert!(offers_named_type(&root, owner, id));
        let preview = [
            "add",
            kind,
            "--owner",
            owner,
            "--name",
            "Related",
            "--type",
            "reference",
            "--reference",
            id,
            "--dry-run",
            "--no-input",
            "--format",
            "json",
        ];
        json_output(&root, "en", &preview, None, true);
        for file in [&target, &definition] {
            let xml = fs::read_to_string(file).unwrap();
            let nested = format!("{}{}", "<Nested>".repeat(65), "</Nested>".repeat(65));
            for malformed in [
                xml.replacen(" uuid=", " missingUuid=", 1),
                xml.replace("</MetaDataObject>", "<Enum uuid='other'><Properties><Name>Other</Name></Properties></Enum></MetaDataObject>"),
                xml.replace("</Properties>", &format!("{nested}</Properties>")),
            ] {
                assert_ne!(malformed, xml);
                fs::write(file, &malformed).unwrap();
                assert!(!offers_named_type(&root, owner, id), "{owner}, {file:?}");
                let rejected = json_output(&root, "ru", &preview, None, false);
                assert_eq!(rejected["error"]["kind"], "creation_invalid");
                assert_eq!(rejected["error"]["details"]["reason"], "unknown_reference");
                assert_eq!(fs::read(&path).unwrap(), original);
                assert_eq!(fs::read_to_string(file).unwrap(), malformed);
            }
            fs::write(file, xml).unwrap();
        }
    }
}

fn assert_named_reference_guard(
    reference: &str,
    target_name: &str,
    target_path: &str,
    target_id: &str,
    owner_path: &str,
    owner_id: &str,
) {
    let root = fixture();
    let source = root.0.join("src");
    let (definition, named) = declare_shared_reference_type(&root, reference);
    let target = source.join(target_path);
    let original_target = fs::read_to_string(&target).unwrap();
    let owner = source.join(owner_path);
    let original_owner = fs::read_to_string(&owner).unwrap();
    let offered = |owner| offers_named_type(&root, owner, "defined-type:SharedReference");
    assert!(offered(target_id));
    assert!(offered(owner_id));
    let args = [
        "add",
        "attribute",
        "--owner",
        owner_id,
        "--name",
        "Related",
        "--type",
        "reference",
        "--reference",
        "defined-type:SharedReference",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let plan = json_output(&root, "en", &args, None, true);
    assert!(plan["result"]["prepared"]["definedTypeTargetSnapshot"].is_string());
    let replacement = plan["result"]["changes"][0]["replacement"]
        .as_str()
        .unwrap();
    assert!(replacement.contains("<v8:TypeSet>cfg:DefinedType.SharedReference</v8:TypeSet>"));
    assert!(!replacement.contains(reference));
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    fs::write(
        &target,
        original_target.replace("</Properties>", "<Comment>changed</Comment></Properties>"),
    )
    .unwrap();
    let stale = json_output(&root, "en", &apply, Some(&plan), false);
    assert_eq!(stale["error"]["kind"], "property_conflict");
    fs::write(
        &target,
        original_target.replace(&format!("<Name>{target_name}</Name>"), "<Name>Other</Name>"),
    )
    .unwrap();
    assert!(!offered(owner_id));
    json_output(&root, "en", &apply, Some(&plan), false);
    fs::write(
        &target,
        original_target.replace(
            "</Properties>",
            "<ObjectBelonging>Adopted</ObjectBelonging></Properties>",
        ),
    )
    .unwrap();
    assert!(!offered(owner_id));
    fs::write(&target, &original_target).unwrap();
    fs::write(
        &definition,
        named.replace(
            "http://v8.1c.ru/8.1/data/enterprise/current-config",
            "urn:not-config",
        ),
    )
    .unwrap();
    assert!(!offered(owner_id));
    fs::write(
        &definition,
        named.replace("</Type>", "<v8:Type>xs:string</v8:Type></Type>"),
    )
    .unwrap();
    assert!(!offered(owner_id));
    fs::write(&definition, &named).unwrap();
    let mut stripped = plan.clone();
    stripped["result"]["prepared"]
        .as_object_mut()
        .unwrap()
        .remove("definedTypeTargetSnapshot");
    json_output(&root, "en", &apply, Some(&stripped), false);
    assert_eq!(fs::read_to_string(&owner).unwrap(), original_owner);
    json_output(&root, "en", &apply, Some(&plan), true);
    assert!(fs::read_to_string(&owner).unwrap().contains(replacement));
    assert_eq!(fs::read_to_string(&target).unwrap(), original_target);
    let mut self_args = args;
    self_args[3] = target_id;
    let self_plan = json_output(&root, "en", &self_args, None, true);
    assert_eq!(
        self_plan["result"]["prepared"]["definedTypeTargetSnapshot"],
        self_plan["result"]["prepared"]["request"]["snapshot"]
    );
    json_output(&root, "en", &apply, Some(&self_plan), true);
    assert!(
        fs::read_to_string(&target)
            .unwrap()
            .contains("<v8:TypeSet>cfg:DefinedType.SharedReference</v8:TypeSet>")
    );
    assert_eq!(fs::read_to_string(&definition).unwrap(), named);
}

fn declare_composite_members(root: &TestDir, tag: &str, folder: &str, primary: &str) {
    let source = root.0.join("src");
    let config = source.join("Configuration.xml");
    let decl = fs::read_to_string(&config).unwrap();
    let marker = format!("<{tag}>{primary}</{tag}>");
    fs::write(
        &config,
        decl.replace(
            &marker,
            &format!("{marker}<{tag}>Second</{tag}><{tag}>Third</{tag}>"),
        ),
    )
    .unwrap();
    for (name, id) in [("Second", 7), ("Third", 8)] {
        fs::write(
            source.join(format!("{folder}/{name}.xml")),
            descriptor(tag, name, id, "", ""),
        )
        .unwrap();
    }
}

fn append_named_reference_members(single: &str, members: &[&str]) -> String {
    use std::fmt::Write as _;
    let mut extra = String::new();
    for member in members {
        write!(extra, "<v8:Type>own:{member}</v8:Type>").unwrap();
    }
    single.replace("</Type>", &format!("{extra}</Type>"))
}

fn defined_type_choices(root: &TestDir) {
    let (path, single) = declare_shared_reference_type(root, "CatalogRef.Goods");
    let pair = append_named_reference_members(&single, &["DocumentRef.Sale"]);
    fs::write(path, pair).unwrap();
    declare_shared_primitive(root, 7, VARIABLE_STRING_19);
}

#[test]
fn defined_type_choices_are_exclusive_for_attributes_and_columns() {
    check_fill_for_new_field_created(defined_type_choices, |root, owner| {
        let files = [
            "Configuration.xml",
            "Documents/Sale.xml",
            "Catalogs/Goods.xml",
            "DefinedTypes/SharedPrimitive.xml",
            "DefinedTypes/SharedReference.xml",
        ];
        let read = || files.map(|path| fs::read(root.0.join("src").join(path)).unwrap());
        let before = read();
        let query = ["create-schema", "--owner", owner];
        let schema = json_output(root, "ru", &query, None, true);
        assert_eq!(schema, json_output(root, "en", &query, None, true));
        let choices = schema["result"]["references"].as_array().unwrap();
        let reference = |id: &str, single: bool| {
            let choice = choices.iter().find(|item| item["object"] == id).unwrap();
            let flag = choice.get("singleOnly");
            assert_eq!(flag, single.then_some(&Value::Bool(true)));
            json!({"kind":"reference","object":id})
        };
        let text = reference("defined-type:SharedPrimitive", true);
        let pair = reference("defined-type:SharedReference", true);
        let direct = reference("catalog:Goods", false);
        let add = ["add", "--input", "-", "--no-input", "--format", "json"];
        let request = |types: Value| {
            json!({"schemaVersion":1,"request":{"owner":owner,"kind":"attribute",
                "snapshot":schema["result"]["snapshot"],"name":"NewField","types":types}})
        };
        for other in [json!({"kind":"boolean"}), direct, pair] {
            for types in [json!([text, other]), json!([other, text])] {
                let rejected = json_output(root, "ru", &add, Some(&request(types)), false);
                assert_eq!(rejected["error"]["kind"], "creation_invalid");
                assert_eq!(rejected["error"]["details"]["field"], "types");
                assert_eq!(rejected["error"]["details"]["reason"], "unknown_reference");
            }
        }
        assert_eq!(read(), before);
        json_output(root, "en", &add, Some(&request(json!([text]))), true);
    });
}

#[test]
fn defined_type_choices_keep_exact_xml_and_dependency_snapshots() {
    use eska_project_core::project::metadata_edit::snapshot;

    let root = fixture();
    defined_type_choices(&root);
    let source = root.0.join("src");
    let owner = source.join("Documents/Sale.xml");
    let before = fs::read_to_string(&owner).unwrap();
    let read = |path: &str| fs::read_to_string(source.join(path)).unwrap();
    let goods = read("Catalogs/Goods.xml");
    let targets = json!({"document:Sale":snapshot(&before),"catalog:Goods":snapshot(&goods)});
    let text = read("DefinedTypes/SharedPrimitive.xml");
    let pair = read("DefinedTypes/SharedReference.xml");
    let reference = |id: &str| json!({"kind":"reference","object":id});
    for (types, members, definition, dependencies) in [
        (
            json!([reference("defined-type:SharedPrimitive")]),
            "<v8:TypeSet>cfg:DefinedType.SharedPrimitive</v8:TypeSet>",
            Some(json!(snapshot(&text))),
            None,
        ),
        (
            json!([reference("defined-type:SharedReference")]),
            "<v8:TypeSet>cfg:DefinedType.SharedReference</v8:TypeSet>",
            Some(json!(snapshot(&pair))),
            Some(&targets),
        ),
        (
            json!([reference("catalog:Goods"), reference("document:Sale")]),
            "<v8:Type>cfg:CatalogRef.Goods</v8:Type><v8:Type>cfg:DocumentRef.Sale</v8:Type>",
            None,
            Some(&targets),
        ),
    ] {
        let input = json!({"schemaVersion":1,"request":{"owner":"document:Sale",
            "snapshot":snapshot(&before),"kind":"attribute","name":"Related","types":types}});
        let preview = ["add", "--input", "-", "--dry-run", "--format", "json"];
        let plan = json_output(&root, "en", &preview, Some(&input), true);
        let prepared = &plan["result"]["prepared"];
        assert_eq!(prepared["request"]["types"], types);
        assert_eq!(prepared.get("definedTypeSnapshot"), definition.as_ref());
        assert_eq!(prepared.get("referenceSnapshots"), dependencies);
        assert!(prepared.get("definedTypeTargetSnapshot").is_none());
        assert!(prepared.get("projectSnapshot").is_none());
        let uuid = prepared["identity"]["uuid"].as_str().unwrap();
        let attribute = format!(
            r#"<Attribute uuid="{uuid}" xmlns:cfg="http://v8.1c.ru/8.1/data/enterprise/current-config"><Properties><Name>Related</Name><Synonym/><Comment/><Type>{members}</Type><FillChecking>DontCheck</FillChecking></Properties></Attribute>"#
        );
        let expected = before.replace("</ChildObjects>", &format!("{attribute}</ChildObjects>"));
        let revision = snapshot(&expected);
        assert_eq!(plan["result"]["changes"][0]["replacement"], attribute);
        assert_eq!(prepared["expectedOutputSnapshot"], revision);
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
        let applied = json_output(&root, "ru", &apply, Some(&plan), true);
        assert_eq!(applied["result"]["snapshot"], revision);
        let inspect = ["inspect", "--object", "document:Sale/attribute:Related"];
        let reopened = json_output(&root, "en", &inspect, None, true);
        assert_eq!(reopened["result"]["editing"]["snapshot"], revision);
        assert_eq!(fs::read_to_string(&owner).unwrap(), expected);
        assert_eq!(read("Catalogs/Goods.xml"), goods);
        assert_eq!(read("DefinedTypes/SharedPrimitive.xml"), text);
        assert_eq!(read("DefinedTypes/SharedReference.xml"), pair);
        fs::write(&owner, &before).unwrap();
    }
}

#[test]
fn composite_named_references_snapshot_every_member_and_reject_unverified_shapes() {
    for (tag, family, folder, primary, kind) in [
        ("Catalog", "CatalogRef", "Catalogs", "Goods", "catalog"),
        ("Document", "DocumentRef", "Documents", "Sale", "document"),
    ] {
        let root = fixture();
        let source = root.0.join("src");
        let (definition, single) =
            declare_shared_reference_type(&root, &format!("{family}.{primary}"));
        declare_composite_members(&root, tag, folder, primary);
        let second = source.join(format!("{folder}/Second.xml"));
        let third = source.join(format!("{folder}/Third.xml"));
        let second_xml = fs::read_to_string(&second).unwrap();
        let third_xml = fs::read_to_string(&third).unwrap();
        let make = |members: &[&str]| append_named_reference_members(&single, members);
        let owner = format!("{kind}:{primary}");
        let owner_path = source.join(format!("{folder}/{primary}.xml"));
        let original_owner = fs::read_to_string(&owner_path).unwrap();
        let id = "defined-type:SharedReference";
        let args = [
            "add",
            "attribute",
            "--owner",
            &owner,
            "--name",
            "Related",
            "--type",
            "reference",
            "--reference",
            id,
            "--dry-run",
            "--no-input",
            "--format",
            "json",
        ];
        let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
        let second_member = format!("{family}.Second");
        let third_member = format!("{family}.Third");
        let primary_member = format!("{family}.{primary}");
        for malformed in [
            make(&[&primary_member]),
            make(&["EnumRef.Status"]),
            make(&[&second_member, &third_member, &primary_member]),
            make(&[&format!("{family}.Missing")]),
            single.replace("</Type>", "<v8:Type>xs:string</v8:Type></Type>"),
        ] {
            fs::write(&definition, malformed).unwrap();
            assert!(!offers_named_type(&root, &owner, id));
            json_output(&root, "en", &args, None, false);
        }
        for members in [
            vec![second_member.as_str()],
            vec![second_member.as_str(), third_member.as_str()],
        ] {
            let named = make(&members);
            fs::write(&definition, &named).unwrap();
            assert!(offers_named_type(&root, &owner, id));
            let plan = json_output(&root, "en", &args, None, true);
            let prepared = &plan["result"]["prepared"];
            assert!(prepared.get("definedTypeTargetSnapshot").is_none());
            let snapshots = prepared["referenceSnapshots"].as_object().unwrap();
            assert_eq!(snapshots.len(), members.len() + 1);
            assert_eq!(snapshots[&owner], prepared["request"]["snapshot"]);
            assert!(snapshots[&format!("{kind}:Second")].is_string());
            let mut stripped = plan.clone();
            stripped["result"]["prepared"]["referenceSnapshots"]
                .as_object_mut()
                .unwrap()
                .remove(&format!("{kind}:Second"));
            json_output(&root, "en", &apply, Some(&stripped), false);
            let external =
                second_xml.replace("</Properties>", "<Comment>external</Comment></Properties>");
            fs::write(&second, &external).unwrap();
            let stale = json_output(&root, "en", &apply, Some(&plan), false);
            assert_eq!(stale["error"]["kind"], "property_conflict");
            assert_eq!(fs::read_to_string(&owner_path).unwrap(), original_owner);
            assert_eq!(fs::read_to_string(&second).unwrap(), external);
            fs::write(&second, &second_xml).unwrap();
            fs::write(&second, second_xml.replace("2.20", "2.22")).unwrap();
            assert!(!offers_named_type(&root, &owner, id));
            fs::write(&second, &second_xml).unwrap();
            fs::write(
                &second,
                second_xml.replace(
                    "</Properties>",
                    "<ObjectBelonging>Adopted</ObjectBelonging></Properties>",
                ),
            )
            .unwrap();
            assert!(!offers_named_type(&root, &owner, id));
            fs::write(&second, &second_xml).unwrap();
            json_output(&root, "en", &apply, Some(&plan), true);
            let updated = fs::read_to_string(&owner_path).unwrap();
            assert!(updated.contains("<v8:TypeSet>cfg:DefinedType.SharedReference</v8:TypeSet>"));
            assert!(updated.contains("<FillChecking>DontCheck</FillChecking>"));
            assert_eq!(fs::read_to_string(&definition).unwrap(), named);
            assert_eq!(fs::read_to_string(&second).unwrap(), second_xml);
            assert_eq!(fs::read_to_string(&third).unwrap(), third_xml);
            fs::write(&owner_path, &original_owner).unwrap();
        }
    }
}

#[test]
fn composite_named_references_are_scoped_to_proven_families_and_xml_versions() {
    let root = fixture();
    let source = root.0.join("src");
    let (definition, single) = declare_shared_reference_type(&root, "CatalogRef.Goods");
    declare_composite_members(&root, "Catalog", "Catalogs", "Goods");
    declare_codes_register(&root, "");
    let id = "defined-type:SharedReference";
    fs::write(
        &definition,
        append_named_reference_members(&single, &["DocumentRef.Sale"]),
    )
    .unwrap();
    assert!(offers_named_type(&root, "document:Sale", id));
    declare_enum(&root);
    fs::write(
        &definition,
        append_named_reference_members(&single, &["EnumRef.Status"]),
    )
    .unwrap();
    assert!(offers_named_type(&root, "document:Sale", id));
    let named = append_named_reference_members(&single, &["CatalogRef.Second"]);
    fs::write(&definition, &named).unwrap();
    assert!(offers_named_type(&root, "document:Sale", id));
    assert!(offers_named_type(&root, "information-register:Codes", id));
    for name in [
        "Configuration.xml",
        "Documents/Sale.xml",
        "Catalogs/Goods.xml",
        "Catalogs/Second.xml",
        "DefinedTypes/SharedReference.xml",
    ] {
        let path = source.join(name);
        fs::write(
            &path,
            fs::read_to_string(&path).unwrap().replace("2.20", "2.22"),
        )
        .unwrap();
    }
    assert!(!offers_named_type(&root, "document:Sale", id));
    assert!(!offers_named_type(&root, "catalog:Goods", id));
}

fn declare_large_reference_members(root: &TestDir) -> Vec<(String, String, std::path::PathBuf)> {
    declare_reference_members(root, 512)
}

fn declare_reference_members(
    root: &TestDir,
    count: usize,
) -> Vec<(String, String, std::path::PathBuf)> {
    use std::fmt::Write as _;
    let source = root.0.join("src");
    let config = source.join("Configuration.xml");
    let mut declarations = String::new();
    let mut members = Vec::new();
    for i in 0..count {
        let (tag, folder, family, kind) = if i % 2 == 0 {
            ("Catalog", "Catalogs", "CatalogRef", "catalog")
        } else {
            ("Document", "Documents", "DocumentRef", "document")
        };
        let name = format!("Member{i:02}");
        write!(declarations, "<{tag}>{name}</{tag}>").unwrap();
        let file = source.join(format!("{folder}/{name}.xml"));
        fs::write(
            &file,
            descriptor(tag, &name, 1, "", "").replace(
                "11111111-1111-4111-8111-000000000001",
                &format!("11111111-1111-4111-8111-{:012}", i + 1000),
            ),
        )
        .unwrap();
        members.push((format!("{family}.{name}"), format!("{kind}:{name}"), file));
    }
    let decl = fs::read_to_string(&config).unwrap();
    fs::write(
        &config,
        decl.replace(
            "<Catalog>Goods</Catalog>",
            &format!("<Catalog>Goods</Catalog>{declarations}"),
        ),
    )
    .unwrap();
    members
}

#[test]
fn named_composite_limit_validates_and_leases_last_member_without_rewriting_definition() {
    let root = fixture();
    let source = root.0.join("src");
    let (definition, single) = declare_shared_reference_type(&root, "CatalogRef.Goods");
    let members = declare_large_reference_members(&root);
    let owner = "document:Sale";
    let id = "defined-type:SharedReference";
    let type_members: Vec<_> = members.iter().map(|(name, _, _)| name.as_str()).collect();
    fs::write(
        &definition,
        append_named_reference_members(&single, &type_members),
    )
    .unwrap();
    assert!(!offers_named_type(&root, owner, id)); // 513 distinct members
    declare_enum(&root);
    let mut other_members = type_members[..63].to_vec();
    other_members.push("EnumRef.Status");
    fs::write(
        &definition,
        append_named_reference_members(&single, &other_members),
    )
    .unwrap();
    assert!(!offers_named_type(&root, owner, id));
    let named = append_named_reference_members(&single, &type_members[..511]);
    fs::write(&definition, &named).unwrap();
    assert!(offers_named_type(&root, owner, id));
    let args = [
        "add",
        "attribute",
        "--owner",
        owner,
        "--name",
        "Related",
        "--type",
        "reference",
        "--reference",
        id,
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let plan = json_output(&root, "en", &args, None, true);
    let snapshots = plan["result"]["prepared"]["referenceSnapshots"]
        .as_object()
        .unwrap();
    assert_eq!(snapshots.len(), 512);
    for (_, id, _) in &members[..511] {
        assert!(snapshots[id].is_string());
    }
    let (_, last_id, last) = &members[510];
    let original = fs::read_to_string(last).unwrap();
    fs::write(
        last,
        original.replace("</Properties>", "<Comment>external</Comment></Properties>"),
    )
    .unwrap();
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    let owner_file = source.join("Documents/Sale.xml");
    let before = fs::read_to_string(&owner_file).unwrap();
    json_output(&root, "en", &apply, Some(&plan), false);
    assert_eq!(fs::read_to_string(&owner_file).unwrap(), before);
    fs::write(last, &original).unwrap();
    let mut stripped = plan.clone();
    stripped["result"]["prepared"]["referenceSnapshots"]
        .as_object_mut()
        .unwrap()
        .remove(last_id);
    json_output(&root, "en", &apply, Some(&stripped), false);
    json_output(&root, "en", &apply, Some(&plan), true);
    assert!(
        fs::read_to_string(&owner_file)
            .unwrap()
            .contains("<v8:TypeSet>cfg:DefinedType.SharedReference</v8:TypeSet>")
    );
    assert_eq!(fs::read_to_string(&definition).unwrap(), named);
}

#[test]
fn named_string_reference_composites_keep_exact_qualifiers_and_target_snapshots() {
    let root = fixture();
    let source = root.0.join("src");
    let (definition, single) = declare_shared_reference_type(&root, "CatalogRef.Goods");
    declare_composite_members(&root, "Catalog", "Catalogs", "Goods");
    declare_enum(&root);
    let id = "defined-type:SharedReference";
    let owner = "document:Sale";
    let combine = |length, mode, extra| {
        single.replace(
            "</Type>",
            &format!("{extra}<v8:Type>xs:string</v8:Type><v8:StringQualifiers><v8:Length>{length}</v8:Length><v8:AllowedLength>{mode}</v8:AllowedLength></v8:StringQualifiers></Type>"),
        )
    };
    let args = [
        "add",
        "attribute",
        "--owner",
        owner,
        "--name",
        "MixedValue",
        "--type",
        "reference",
        "--reference",
        id,
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    for malformed in [
        combine(0, "Variable", ""),
        combine(1025, "Variable", ""),
        combine(1000, "Fixed", ""),
        combine(255, "Variable", "<v8:Type>xs:string</v8:Type>"),
        combine(255, "Variable", "<v8:Type>own:CatalogRef.Goods</v8:Type>"),
        combine(255, "Variable", "<v8:Type>own:EnumRef.Status</v8:Type>"),
        combine(255, "Variable", "").replace(
            "<v8:Length>255</v8:Length>",
            "<v8:Length>255</v8:Length><v8:Length>50</v8:Length>",
        ),
    ] {
        fs::write(&definition, malformed).unwrap();
        assert!(!offers_named_type(&root, owner, id));
        json_output(&root, "en", &args, None, false);
    }
    let original = fs::read_to_string(source.join("Documents/Sale.xml")).unwrap();
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    for (length, extra) in [
        (1, ""),
        (50, "<v8:Type>own:DocumentRef.Sale</v8:Type>"),
        (255, "<v8:Type>own:CatalogRef.Second</v8:Type>"),
        (1000, ""),
        (1024, ""),
    ] {
        let named = combine(length, "Variable", extra);
        fs::write(&definition, &named).unwrap();
        assert!(offers_named_type(&root, owner, id));
        let plan = json_output(&root, "en", &args, None, true);
        let prepared = &plan["result"]["prepared"];
        if extra.is_empty() {
            assert!(prepared["definedTypeTargetSnapshot"].is_string());
        } else {
            assert_eq!(prepared["referenceSnapshots"].as_object().unwrap().len(), 2);
        }
        fs::write(
            &definition,
            named.replace("<v8:AllowedLength>Variable", "<v8:AllowedLength>Fixed"),
        )
        .unwrap();
        json_output(&root, "en", &apply, Some(&plan), false);
        assert_eq!(
            fs::read_to_string(source.join("Documents/Sale.xml")).unwrap(),
            original
        );
        fs::write(&definition, &named).unwrap();
        json_output(&root, "en", &apply, Some(&plan), true);
        let after = fs::read_to_string(source.join("Documents/Sale.xml")).unwrap();
        assert!(after.contains("<v8:TypeSet>cfg:DefinedType.SharedReference</v8:TypeSet>"));
        assert!(after.contains("<FillChecking>DontCheck</FillChecking>"));
        assert!(!after.contains("StringQualifiers"));
        assert_eq!(fs::read_to_string(&definition).unwrap(), named);
        fs::write(source.join("Documents/Sale.xml"), &original).unwrap();
    }
}

#[test]
fn named_primitive_composite_requires_exact_native_qualifiers() {
    let root = fixture();
    let source = root.0.join("src");
    let (definition, single) = declare_shared_reference_type(&root, "CatalogRef.Goods");
    let named = single.replace(
        "<v8:Type>own:CatalogRef.Goods</v8:Type>",
        "<v8:Type>xs:boolean</v8:Type><v8:Type>xs:decimal</v8:Type><v8:NumberQualifiers><v8:Digits>11</v8:Digits><v8:FractionDigits>4</v8:FractionDigits><v8:AllowedSign>Any</v8:AllowedSign></v8:NumberQualifiers><v8:Type>xs:string</v8:Type><v8:StringQualifiers><v8:Length>255</v8:Length><v8:AllowedLength>Variable</v8:AllowedLength></v8:StringQualifiers>",
    );
    assert_ne!(named, single);
    let id = "defined-type:SharedReference";
    let owner = "document:Sale";
    let owner_path = source.join("Documents/Sale.xml");
    let original = fs::read(&owner_path).unwrap();
    let args = [
        "add",
        "attribute",
        "--owner",
        owner,
        "--name",
        "CompositeValue",
        "--type",
        "reference",
        "--reference",
        id,
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    for malformed in [
        named.replace("xs:boolean", "xs:dateTime"),
        named.replace("xs:boolean", "xs:string"),
        named.replace("<v8:Digits>11", "<v8:Digits>12"),
        named.replace("<v8:FractionDigits>4", "<v8:FractionDigits>3"),
        named.replace("<v8:AllowedSign>Any", "<v8:AllowedSign>Nonnegative"),
        named.replace("<v8:Length>255", "<v8:Length>256"),
        named.replace("<v8:AllowedLength>Variable", "<v8:AllowedLength>Fixed"),
        named.replace(
            "</v8:NumberQualifiers>",
            "<v8:Digits>11</v8:Digits></v8:NumberQualifiers>",
        ),
    ] {
        fs::write(&definition, malformed).unwrap();
        assert!(!offers_named_type(&root, owner, id));
        json_output(&root, "en", &args, None, false);
        assert_eq!(fs::read(&owner_path).unwrap(), original);
    }
    fs::write(&definition, &named).unwrap();
    assert!(offers_named_type(&root, owner, id));
    assert!(offers_named_type(&root, "catalog:Goods", id));
    let plan = json_output(&root, "en", &args, None, true);
    let prepared = &plan["result"]["prepared"];
    assert!(prepared["definedTypeSnapshot"].is_string());
    assert!(prepared.get("definedTypeTargetSnapshot").is_none());
    assert!(prepared.get("referenceSnapshots").is_none());
    fs::write(&definition, named.replace("<v8:Digits>11", "<v8:Digits>12")).unwrap();
    json_output(&root, "en", &apply, Some(&plan), false);
    assert_eq!(fs::read(&owner_path).unwrap(), original);
    // A semantically equivalent definition still invalidates the reviewed bytes.
    let reordered = named
        .replace("<v8:Type>xs:boolean</v8:Type>", "")
        .replace("</Type>", "<v8:Type>xs:boolean</v8:Type></Type>");
    fs::write(&definition, reordered).unwrap();
    assert!(offers_named_type(&root, owner, id));
    json_output(&root, "en", &apply, Some(&plan), false);
    assert_eq!(fs::read(&owner_path).unwrap(), original);
    fs::write(&definition, &named).unwrap();
    let mut stripped = plan.clone();
    stripped["result"]["prepared"]
        .as_object_mut()
        .unwrap()
        .remove("definedTypeSnapshot");
    json_output(&root, "en", &apply, Some(&stripped), false);
    assert_eq!(fs::read(&owner_path).unwrap(), original);
    json_output(&root, "en", &apply, Some(&plan), true);
    let after = fs::read_to_string(&owner_path).unwrap();
    assert!(after.contains("<v8:TypeSet>cfg:DefinedType.SharedReference</v8:TypeSet>"));
    assert!(after.contains("<FillChecking>DontCheck</FillChecking>"));
    assert_eq!(fs::read_to_string(&definition).unwrap(), named);
}

struct MixedPrimitiveFixture {
    definition: std::path::PathBuf,
    narrow: String,
    wide: String,
    rejected: Vec<String>,
}

fn declare_mixed_primitive_profiles(root: &TestDir) -> MixedPrimitiveFixture {
    use std::fmt::Write as _;
    let source = root.0.join("src");
    let (definition, single) = declare_shared_reference_type(root, "CatalogRef.Goods");
    let mut declarations = String::new();
    let mut cats = vec!["<v8:Type>own:CatalogRef.Goods</v8:Type>".to_owned()];
    let mut docs = vec!["<v8:Type>own:DocumentRef.Sale</v8:Type>".to_owned()];
    let mut enums = Vec::new();
    for (tag, folder, family, count, list) in [
        ("Catalog", "Catalogs", "CatalogRef", 22, &mut cats),
        ("Document", "Documents", "DocumentRef", 1, &mut docs),
        ("Enum", "Enums", "EnumRef", 3, &mut enums),
    ] {
        fs::create_dir_all(source.join(folder)).unwrap();
        for i in 0..count {
            let name = format!("Member{tag}{i}");
            write!(declarations, "<{tag}>{name}</{tag}>").unwrap();
            fs::write(
                source.join(format!("{folder}/{name}.xml")),
                descriptor(
                    tag,
                    &name,
                    30 + i
                        + match tag {
                            "Document" => 30,
                            "Enum" => 40,
                            _ => 0,
                        },
                    "",
                    "",
                ),
            )
            .unwrap();
            list.push(format!("<v8:Type>own:{family}.{name}</v8:Type>"));
        }
    }
    declarations.push_str("<ChartOfAccounts>Accounts</ChartOfAccounts>");
    fs::create_dir(source.join("ChartsOfAccounts")).unwrap();
    let chart = source.join("ChartsOfAccounts/Accounts.xml");
    fs::write(
        &chart,
        descriptor("ChartOfAccounts", "Accounts", 100, "", ""),
    )
    .unwrap();
    let config = source.join("Configuration.xml");
    fs::write(
        &config,
        fs::read_to_string(&config)
            .unwrap()
            .replace("</ChildObjects>", &format!("{declarations}</ChildObjects>")),
    )
    .unwrap();
    let primitive = |digits, fraction| {
        format!(
            "<v8:Type>xs:boolean</v8:Type><v8:Type>xs:decimal</v8:Type><v8:NumberQualifiers><v8:Digits>{digits}</v8:Digits><v8:FractionDigits>{fraction}</v8:FractionDigits><v8:AllowedSign>Any</v8:AllowedSign></v8:NumberQualifiers><v8:Type>xs:dateTime</v8:Type><v8:DateQualifiers><v8:DateFractions>DateTime</v8:DateFractions></v8:DateQualifiers>"
        )
    };
    let string = "<v8:Type>xs:string</v8:Type><v8:StringQualifiers><v8:Length>1024</v8:Length><v8:AllowedLength>Variable</v8:AllowedLength></v8:StringQualifiers>";
    let account = "<v8:Type>own:ChartOfAccountsRef.Accounts</v8:Type>";
    let narrow = single.replace(
        &cats[0],
        &format!("{}{}{}", cats[..9].concat(), enums[0], primitive(15, 3)),
    );
    let wide = single.replace(
        &cats[0],
        &format!(
            "{}{}{}{}{}{}",
            cats.concat(),
            docs.concat(),
            enums.concat(),
            account,
            primitive(17, 5),
            string
        ),
    );
    let rejected = vec![
        narrow.replace(&cats[8], &cats[7]),
        narrow.replace(&cats[8], account),
        narrow.replace("<v8:DateFractions>DateTime", "<v8:DateFractions>Date"),
        narrow.replace("<v8:FractionDigits>3", "<v8:FractionDigits>2"),
        wide.replace(account, &cats[0]),
        wide.replace(account, &enums[0]),
        wide.replace("<v8:Length>1024", "<v8:Length>1023"),
        wide.replace("<v8:AllowedSign>Any", "<v8:AllowedSign>Nonnegative"),
        single.replace(&cats[0], account),
    ];
    MixedPrimitiveFixture {
        definition,
        narrow,
        wide,
        rejected,
    }
}

#[test]
fn named_mixed_primitive_reference_profiles_lease_every_reference() {
    let root = fixture();
    let source = root.0.join("src");
    let MixedPrimitiveFixture {
        definition,
        narrow,
        wide,
        rejected,
    } = declare_mixed_primitive_profiles(&root);
    let id = "defined-type:SharedReference";
    let owner = "document:Sale";
    let owner_path = source.join("Documents/Sale.xml");
    let original = fs::read(&owner_path).unwrap();
    let args = [
        "add",
        "attribute",
        "--owner",
        owner,
        "--name",
        "MixedValue",
        "--type",
        "reference",
        "--reference",
        id,
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    for malformed in rejected {
        fs::write(&definition, malformed).unwrap();
        assert!(!offers_named_type(&root, owner, id));
        json_output(&root, "en", &args, None, false);
        assert_eq!(fs::read(&owner_path).unwrap(), original);
    }
    for (named, count, member_id, member_file) in [
        (
            narrow,
            10,
            "enum:MemberEnum0",
            source.join("Enums/MemberEnum0.xml"),
        ),
        (
            wide,
            29,
            "chart-of-accounts:Accounts",
            source.join("ChartsOfAccounts/Accounts.xml"),
        ),
    ] {
        fs::write(&definition, &named).unwrap();
        assert!(offers_named_type(&root, owner, id));
        let plan = json_output(&root, "en", &args, None, true);
        let prepared = &plan["result"]["prepared"];
        assert!(prepared["definedTypeSnapshot"].is_string());
        assert_eq!(
            prepared["referenceSnapshots"].as_object().unwrap().len(),
            count
        );
        assert!(prepared["referenceSnapshots"][member_id].is_string());
        let member = fs::read_to_string(&member_file).unwrap();
        fs::write(
            &member_file,
            member.replace(
                "</Properties>",
                "<Comment>External change</Comment></Properties>",
            ),
        )
        .unwrap();
        json_output(&root, "en", &apply, Some(&plan), false);
        assert_eq!(fs::read(&owner_path).unwrap(), original);
        fs::write(&member_file, &member).unwrap();
        let mut stripped = plan.clone();
        stripped["result"]["prepared"]["referenceSnapshots"]
            .as_object_mut()
            .unwrap()
            .remove(member_id);
        json_output(&root, "en", &apply, Some(&stripped), false);
        assert_eq!(fs::read(&owner_path).unwrap(), original);
        json_output(&root, "en", &apply, Some(&plan), true);
        let after = fs::read_to_string(&owner_path).unwrap();
        assert!(after.contains("<v8:TypeSet>cfg:DefinedType.SharedReference</v8:TypeSet>"));
        assert!(after.contains("<FillChecking>DontCheck</FillChecking>"));
        assert_eq!(fs::read_to_string(&definition).unwrap(), named);
        fs::write(&owner_path, &original).unwrap();
    }
}

fn declare_same_name_workflow(source: &std::path::Path) {
    let config = source.join("Configuration.xml");
    fs::write(
        &config,
        fs::read_to_string(&config).unwrap().replace(
            "</ChildObjects>",
            "<Task>Shared</Task><BusinessProcess>Shared</BusinessProcess></ChildObjects>",
        ),
    )
    .unwrap();
    fs::create_dir(source.join("Tasks")).unwrap();
    fs::create_dir(source.join("BusinessProcesses")).unwrap();
}

#[test]
fn named_task_and_business_process_refs_use_full_identity() {
    let root = fixture();
    let source = root.0.join("src");
    let (definition, task_only) = declare_shared_reference_type(&root, "TaskRef.Shared");
    declare_same_name_workflow(&source);
    let task = source.join("Tasks/Shared.xml");
    let process = source.join("BusinessProcesses/Shared.xml");
    let task_xml = descriptor("Task", "Shared", 7, "", "");
    let process_xml = descriptor(
        "BusinessProcess",
        "Shared",
        8,
        "<Task>Task.Shared</Task>",
        "",
    );
    fs::write(&task, &task_xml).unwrap();
    fs::write(&process, &process_xml).unwrap();
    let members = declare_large_reference_members(&root);
    let mut extra: Vec<_> = members
        .iter()
        .take(510)
        .map(|(name, _, _)| name.as_str())
        .collect();
    extra.push("BusinessProcessRef.Shared");
    let valid = append_named_reference_members(&task_only, &extra);
    let id = "defined-type:SharedReference";
    let owner = "document:Sale";
    let path = source.join("Documents/Sale.xml");
    let original = fs::read(&path).unwrap();
    let args = [
        "add",
        "attribute",
        "--owner",
        owner,
        "--name",
        "Workflow",
        "--type",
        "reference",
        "--reference",
        id,
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    for rejected in [
        append_named_reference_members(&valid, &[&members[510].0]),
        append_named_reference_members(&task_only, &["TaskRef.Shared"]),
        append_named_reference_members(&task_only, &["BusinessProcessRoutePointRef.Shared"]),
        append_named_reference_members(&task_only, &["BusinessProcessRef.Missing"]),
    ] {
        fs::write(&definition, rejected).unwrap();
        assert!(!offers_named_type(&root, owner, id));
        json_output(&root, "en", &args, None, false);
        assert_eq!(fs::read(&path).unwrap(), original);
    }
    fs::write(&definition, &valid).unwrap();
    assert!(offers_named_type(&root, owner, id));
    let plan = json_output(&root, "en", &args, None, true);
    let snapshots = plan["result"]["prepared"]["referenceSnapshots"]
        .as_object()
        .unwrap();
    assert_eq!(snapshots.len(), 512);
    assert!(snapshots["task:Shared"].is_string());
    assert!(snapshots["business-process:Shared"].is_string());
    let last = &members[509].2;
    let last_xml = fs::read_to_string(last).unwrap();
    for (file, xml) in [
        (&task, &task_xml),
        (&process, &process_xml),
        (last, &last_xml),
    ] {
        fs::write(
            file,
            xml.replace(
                "</Properties>",
                "<Comment>External change</Comment></Properties>",
            ),
        )
        .unwrap();
        json_output(&root, "en", &apply, Some(&plan), false);
        assert_eq!(fs::read(&path).unwrap(), original);
        fs::write(file, xml).unwrap();
    }
    assert_eq!(fs::read_to_string(&process).unwrap(), process_xml);
    let mut stripped = plan.clone();
    stripped["result"]["prepared"]["referenceSnapshots"]
        .as_object_mut()
        .unwrap()
        .remove("task:Shared");
    json_output(&root, "en", &apply, Some(&stripped), false);
    assert_eq!(fs::read(&path).unwrap(), original);
    json_output(&root, "en", &apply, Some(&plan), true);
    assert!(
        fs::read_to_string(&path)
            .unwrap()
            .contains("<v8:TypeSet>cfg:DefinedType.SharedReference</v8:TypeSet>")
    );
    assert_eq!(fs::read_to_string(&definition).unwrap(), valid);
}

fn declare_exchange_account_types(root: &TestDir) -> Vec<String> {
    use std::fmt::Write as _;
    let source = root.0.join("src");
    let config = source.join("Configuration.xml");
    fs::create_dir(source.join("ChartsOfAccounts")).unwrap();
    fs::write(
        source.join("ChartsOfAccounts/Accounts.xml"),
        descriptor("ChartOfAccounts", "Accounts", 81, "", ""),
    )
    .unwrap();
    fs::create_dir(source.join("ExchangePlans")).unwrap();
    let mut declarations = String::from("<ChartOfAccounts>Accounts</ChartOfAccounts>");
    let mut members = Vec::new();
    for i in 0..10 {
        let name = format!("Exchange{i}");
        write!(declarations, "<ExchangePlan>{name}</ExchangePlan>").unwrap();
        fs::write(
            source.join(format!("ExchangePlans/{name}.xml")),
            descriptor("ExchangePlan", &name, 82 + i, "", ""),
        )
        .unwrap();
        members.push(format!("ExchangePlanRef.{name}"));
    }
    fs::write(
        &config,
        fs::read_to_string(&config)
            .unwrap()
            .replace("</ChildObjects>", &format!("{declarations}</ChildObjects>")),
    )
    .unwrap();
    members
}

#[test]
fn named_special_reference_profiles_preserve_safe_shape_and_snapshots() {
    let root = fixture();
    let source = root.0.join("src");
    let (definition, single) = declare_shared_reference_type(&root, "CatalogRef.Goods");
    let members = declare_large_reference_members(&root);
    let cats: Vec<_> = members
        .iter()
        .filter(|(name, _, _)| name.starts_with("CatalogRef."))
        .take(4)
        .map(|(name, _, _)| name.as_str())
        .collect();
    let exchange = declare_exchange_account_types(&root);
    let exchange_extra: Vec<_> = exchange.iter().map(String::as_str).collect();
    let exchange_only = append_named_reference_members(
        &single.replace("<v8:Type>own:CatalogRef.Goods</v8:Type>", ""),
        &exchange_extra,
    );
    let boolean = append_named_reference_members(&single, &cats)
        .replace("</Type>", "<v8:Type>xs:boolean</v8:Type></Type>");
    let account = append_named_reference_members(&single, &["ChartOfAccountsRef.Accounts"]);
    let owner = "document:Sale";
    let id = "defined-type:SharedReference";
    let path = source.join("Documents/Sale.xml");
    let original = fs::read(&path).unwrap();
    let args = [
        "add",
        "attribute",
        "--owner",
        owner,
        "--name",
        "Special",
        "--type",
        "reference",
        "--reference",
        id,
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    for rejected in [
        boolean.replace("xs:boolean", "xs:decimal"),
        boolean.replace(cats[0], cats[1]),
        account.replace("CatalogRef.Goods", "DocumentRef.Sale"),
        append_named_reference_members(&account, &["CatalogRef.Goods"]),
        append_named_reference_members(&exchange_only, &["CatalogRef.Goods"]),
        exchange_only.replace(&exchange[9], &exchange[8]),
    ] {
        fs::write(&definition, rejected).unwrap();
        assert!(!offers_named_type(&root, owner, id));
        json_output(&root, "en", &args, None, false);
        assert_eq!(fs::read(&path).unwrap(), original);
    }
    for (named, count, target) in [
        (boolean, 5, "catalog:Goods"),
        (account, 2, "chart-of-accounts:Accounts"),
        (exchange_only, 10, "exchange-plan:Exchange9"),
    ] {
        fs::write(&definition, &named).unwrap();
        assert!(offers_named_type(&root, owner, id));
        let plan = json_output(&root, "en", &args, None, true);
        let snapshots = plan["result"]["prepared"]["referenceSnapshots"]
            .as_object()
            .unwrap();
        assert_eq!(snapshots.len(), count);
        assert!(snapshots[target].is_string());
        let mut stripped = plan.clone();
        stripped["result"]["prepared"]["referenceSnapshots"]
            .as_object_mut()
            .unwrap()
            .remove(target);
        json_output(&root, "en", &apply, Some(&stripped), false);
        assert_eq!(fs::read(&path).unwrap(), original);
        json_output(&root, "en", &apply, Some(&plan), true);
        assert!(
            fs::read_to_string(&path)
                .unwrap()
                .contains("<v8:TypeSet>cfg:DefinedType.SharedReference</v8:TypeSet>")
        );
        assert_eq!(fs::read_to_string(&definition).unwrap(), named);
        fs::write(&path, &original).unwrap();
    }
}

#[test]
fn named_characteristic_reference_is_not_the_characteristic_value_domain() {
    let root = fixture();
    let source = root.0.join("src");
    let (definition, single) =
        declare_shared_reference_type(&root, "ChartOfCharacteristicTypesRef.MaterialProperties");
    declare_enum(&root);
    let config = source.join("Configuration.xml");
    fs::write(
        &config,
        fs::read_to_string(&config).unwrap().replace(
            "<Catalog>Goods</Catalog>",
            "<Catalog>Goods</Catalog><ChartOfCharacteristicTypes>MaterialProperties</ChartOfCharacteristicTypes>",
        ),
    )
    .unwrap();
    fs::create_dir(source.join("ChartsOfCharacteristicTypes")).unwrap();
    let chart = source.join("ChartsOfCharacteristicTypes/MaterialProperties.xml");
    let chart_xml = descriptor(
        "ChartOfCharacteristicTypes",
        "MaterialProperties",
        9,
        "<Type><v8:Type>xs:string</v8:Type><v8:StringQualifiers><v8:Length>30</v8:Length><v8:AllowedLength>Variable</v8:AllowedLength></v8:StringQualifiers></Type>",
        "",
    );
    fs::write(&chart, &chart_xml).unwrap();
    let id = "defined-type:SharedReference";
    let owner = "document:Sale";
    let before = fs::read_to_string(source.join("Documents/Sale.xml")).unwrap();
    let args = [
        "add",
        "attribute",
        "--owner",
        owner,
        "--name",
        "NamedProperty",
        "--type",
        "reference",
        "--reference",
        id,
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    for named in [
        single.clone(),
        append_named_reference_members(&single, &["CatalogRef.Goods", "EnumRef.Status"]),
    ] {
        fs::write(&definition, &named).unwrap();
        assert!(offers_named_type(&root, owner, id));
        let plan = json_output(&root, "en", &args, None, true);
        let prepared = &plan["result"]["prepared"];
        if named == single {
            assert!(prepared["definedTypeTargetSnapshot"].is_string());
        } else {
            assert!(
                prepared["referenceSnapshots"]["chart-of-characteristic-types:MaterialProperties"]
                    .is_string()
            );
            assert!(prepared["referenceSnapshots"]["enum:Status"].is_string());
            assert_eq!(prepared["referenceSnapshots"].as_object().unwrap().len(), 3);
        }
        fs::write(
            &chart,
            chart_xml.replace("</Properties>", "<Comment>external</Comment></Properties>"),
        )
        .unwrap();
        json_output(&root, "en", &apply, Some(&plan), false);
        assert_eq!(
            fs::read_to_string(source.join("Documents/Sale.xml")).unwrap(),
            before
        );
        fs::write(&chart, &chart_xml).unwrap();
        let different_family = named.replace(
            "ChartOfCharacteristicTypesRef.MaterialProperties",
            "Characteristic.MaterialProperties",
        );
        fs::write(&definition, different_family).unwrap();
        assert!(!offers_named_type(&root, owner, id));
        json_output(&root, "en", &args, None, false);
        fs::write(&definition, &named).unwrap();
        json_output(&root, "en", &apply, Some(&plan), true);
        assert!(
            fs::read_to_string(source.join("Documents/Sale.xml"))
                .unwrap()
                .contains("<v8:TypeSet>cfg:DefinedType.SharedReference</v8:TypeSet>")
        );
        assert_eq!(fs::read_to_string(&definition).unwrap(), named);
        assert_eq!(fs::read_to_string(&chart).unwrap(), chart_xml);
        fs::write(source.join("Documents/Sale.xml"), &before).unwrap();
    }
}

#[test]
fn named_enum_reference_is_snapshotted_and_limited_to_proven_profiles() {
    let root = fixture();
    declare_enum(&root);
    let (definition, named) = declare_shared_reference_type(&root, "EnumRef.Status");
    let source = root.0.join("src");
    let target = source.join("Enums/Status.xml");
    let original_target = fs::read_to_string(&target).unwrap();
    let owner = source.join("Documents/Sale.xml");
    let original_owner = fs::read_to_string(&owner).unwrap();
    let id = "defined-type:SharedReference";
    assert!(offers_named_type(&root, "document:Sale", id));
    let dimension = "<Dimension uuid='00000000-0000-4000-8000-000000000009'><Properties><Name>Code</Name></Properties></Dimension>";
    declare_codes_register(&root, dimension);
    assert!(offers_named_type(&root, "information-register:Codes", id));

    let args = [
        "add",
        "attribute",
        "--owner",
        "document:Sale",
        "--name",
        "NamedStatus",
        "--type",
        "reference",
        "--reference",
        id,
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let plan = json_output(&root, "en", &args, None, true);
    assert!(plan["result"]["prepared"]["definedTypeTargetSnapshot"].is_string());
    assert!(
        plan["result"]["changes"][0]["replacement"]
            .as_str()
            .unwrap()
            .contains("<v8:TypeSet>cfg:DefinedType.SharedReference</v8:TypeSet>")
    );
    assert_eq!(fs::read_to_string(&owner).unwrap(), original_owner);
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    fs::write(
        &target,
        original_target.replace("</Properties>", "<Comment>changed</Comment></Properties>"),
    )
    .unwrap();
    let stale = json_output(&root, "en", &apply, Some(&plan), false);
    assert_eq!(stale["error"]["kind"], "property_conflict");
    fs::write(
        &target,
        original_target.replace("<Name>Status</Name>", "<Name>Other</Name>"),
    )
    .unwrap();
    assert!(!offers_named_type(&root, "document:Sale", id));
    fs::write(
        &target,
        original_target.replace(
            "</Properties>",
            "<ObjectBelonging>Adopted</ObjectBelonging></Properties>",
        ),
    )
    .unwrap();
    assert!(!offers_named_type(&root, "document:Sale", id));
    fs::write(&target, &original_target).unwrap();

    // A uniformly upgraded XML version still does not advertise this unproven profile.
    for path in [&target, &definition, &owner] {
        let content = fs::read_to_string(path).unwrap();
        fs::write(
            path,
            content.replace("version=\"2.20\"", "version=\"2.22\""),
        )
        .unwrap();
    }
    assert!(!offers_named_type(&root, "document:Sale", id));
    fs::write(&owner, &original_owner).unwrap();
    fs::write(&target, &original_target).unwrap();
    fs::write(&definition, &named).unwrap();
    assert_eq!(fs::read_to_string(&owner).unwrap(), original_owner);
    let fresh = json_output(&root, "en", &args, None, true);
    json_output(&root, "en", &apply, Some(&fresh), true);
    assert!(
        fs::read_to_string(&owner)
            .unwrap()
            .contains("cfg:DefinedType.SharedReference")
    );
    assert_eq!(fs::read_to_string(&target).unwrap(), original_target);
    assert_eq!(fs::read_to_string(&definition).unwrap(), named);
}

#[test]
fn named_document_reference_preview_preserves_typeset_and_native_fill_check() {
    let root = fixture();
    declare_shared_reference_type(&root, "DocumentRef.Sale");
    let plan = json_output(
        &root,
        "en",
        &[
            "add",
            "attribute",
            "--owner",
            "document:Sale",
            "--name",
            "Related",
            "--type",
            "reference",
            "--reference",
            "defined-type:SharedReference",
            "--dry-run",
            "--no-input",
            "--format",
            "json",
        ],
        None,
        true,
    );
    let replacement = plan["result"]["changes"][0]["replacement"]
        .as_str()
        .unwrap();
    assert!(replacement.contains("<v8:TypeSet>cfg:DefinedType.SharedReference</v8:TypeSet>"));
    assert!(replacement.contains("<FillChecking>DontCheck</FillChecking>"));
    assert!(!replacement.contains("<Indexing>"));
    assert!(plan["result"]["prepared"]["definedTypeTargetSnapshot"].is_string());
}

#[test]
fn new_document_named_catalog_reference_has_native_fill_check_without_export() {
    let root = fixture();
    let (definition, named) = declare_shared_reference_type(&root, "CatalogRef.Goods");
    let path = root.0.join("src/Documents/Sale.xml");
    let origin = fs::read_to_string(&path).unwrap();
    let args = [
        "add",
        "attribute",
        "--owner",
        "document:Sale",
        "--name",
        "NamedField",
        "--type",
        "reference",
        "--reference",
        "defined-type:SharedReference",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let plan = json_output(&root, "en", &args, None, true);
    assert_eq!(fs::read_to_string(&path).unwrap(), origin);
    assert!(plan["result"]["prepared"]["definedTypeTargetSnapshot"].is_string());
    let replacement = plan["result"]["changes"][0]["replacement"]
        .as_str()
        .unwrap();
    assert!(replacement.contains("<v8:TypeSet>cfg:DefinedType.SharedReference</v8:TypeSet>"));
    assert!(replacement.contains("<FillChecking>DontCheck</FillChecking>"));
    json_output(
        &root,
        "en",
        &["add", "--plan", "-", "--no-input", "--format", "json"],
        Some(&plan),
        true,
    );
    let id = "document:Sale/attribute:NamedField";
    let view = json_output(
        &root,
        "en",
        &["inspect", "--object", id, "--format", "json"],
        None,
        true,
    );
    let editing = &view["result"]["editing"];
    let field = editing["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|field| {
            field["path"].as_array().unwrap().last().unwrap()["key"]["name"] == "FillChecking"
        })
        .unwrap();
    assert_eq!(field["value"], "DontCheck");
    let request = json!({"schemaVersion":1,"objectId":id,"snapshot":editing["snapshot"],
        "path":field["path"],"change":{"kind":"text","value":"ShowError"}});
    let original = fs::read_to_string(&path).unwrap();
    json_output(
        &root,
        "en",
        &["check", "-", "--format", "json"],
        Some(&request),
        true,
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), original);
    json_output(
        &root,
        "en",
        &["apply", "-", "--format", "json"],
        Some(&request),
        true,
    );
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        original.replace(
            "<FillChecking>DontCheck</FillChecking>",
            "<FillChecking>ShowError</FillChecking>"
        )
    );
    assert_eq!(fs::read_to_string(&definition).unwrap(), named);
}

#[test]
fn a_catalog_can_use_a_named_reference_to_itself_without_duplicate_leases() {
    let root = fixture();
    let source = root.0.join("src");
    let config = source.join("Configuration.xml");
    let decl = fs::read_to_string(&config).unwrap().replace(
        "<Catalog>Goods</Catalog>",
        "<DefinedType>SharedCatalog</DefinedType><Catalog>Goods</Catalog>",
    );
    fs::write(config, decl).unwrap();
    fs::create_dir_all(source.join("DefinedTypes")).unwrap();
    let definition = source.join("DefinedTypes/SharedCatalog.xml");
    let named = descriptor(
        "DefinedType",
        "SharedCatalog",
        6,
        "<Type xmlns:cfg='http://v8.1c.ru/8.1/data/enterprise/current-config'><v8:Type>cfg:CatalogRef.Goods</v8:Type></Type>",
        "",
    );
    fs::write(&definition, &named).unwrap();
    let target = source.join("Catalogs/Goods.xml");
    let before = fs::read_to_string(&target).unwrap();
    let args = [
        "add",
        "attribute",
        "--owner",
        "catalog:Goods",
        "--name",
        "Related",
        "--type",
        "reference",
        "--reference",
        "defined-type:SharedCatalog",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let plan = json_output(&root, "en", &args, None, true);
    assert_eq!(fs::read_to_string(&target).unwrap(), before);
    assert_eq!(
        plan["result"]["prepared"]["definedTypeTargetSnapshot"],
        plan["result"]["prepared"]["request"]["snapshot"]
    );
    json_output(
        &root,
        "en",
        &["add", "--plan", "-", "--no-input", "--format", "json"],
        Some(&plan),
        true,
    );
    let after = fs::read_to_string(&target).unwrap();
    assert_eq!(
        after
            .matches("<v8:TypeSet>cfg:DefinedType.SharedCatalog</v8:TypeSet>")
            .count(),
        1
    );
    assert_eq!(fs::read_to_string(&definition).unwrap(), named);
}

#[test]
fn xml_222_catalog_can_use_a_named_reference_to_itself_without_duplicate_leases() {
    let root = fixture();
    let source = root.0.join("src");
    let config = source.join("Configuration.xml");
    let decl = fs::read_to_string(&config).unwrap().replace(
        "<Catalog>Goods</Catalog>",
        "<DefinedType>SharedCatalog</DefinedType><Catalog>Goods</Catalog>",
    );
    fs::write(config, decl.replace("2.20", "2.22")).unwrap();
    fs::create_dir_all(source.join("DefinedTypes")).unwrap();
    let definition = source.join("DefinedTypes/SharedCatalog.xml");
    let named = descriptor(
        "DefinedType",
        "SharedCatalog",
        6,
        "<Type xmlns:cfg='http://v8.1c.ru/8.1/data/enterprise/current-config'><v8:Type>cfg:CatalogRef.Goods</v8:Type></Type>",
        "",
    );
    let named = named.replace("2.20", "2.22");
    fs::write(&definition, &named).unwrap();
    let target = source.join("Catalogs/Goods.xml");
    let before = fs::read_to_string(&target).unwrap().replace("2.20", "2.22");
    fs::write(&target, &before).unwrap();
    assert!(offers_named_type(
        &root,
        "catalog:Goods",
        "defined-type:SharedCatalog"
    ));
    let args = [
        "add",
        "attribute",
        "--owner",
        "catalog:Goods",
        "--name",
        "Related",
        "--type",
        "reference",
        "--reference",
        "defined-type:SharedCatalog",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let plan = json_output(&root, "en", &args, None, true);
    assert_eq!(fs::read_to_string(&target).unwrap(), before);
    assert_eq!(
        plan["result"]["prepared"]["definedTypeTargetSnapshot"],
        plan["result"]["prepared"]["request"]["snapshot"]
    );
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    let external_edit = before.replace("</Properties>", "<Comment>external</Comment></Properties>");
    assert_ne!(external_edit, before);
    fs::write(&target, &external_edit).unwrap();
    json_output(&root, "en", &apply, Some(&plan), false);
    assert_eq!(fs::read_to_string(&target).unwrap(), external_edit);

    fs::write(&definition, named.replace("2.22", "2.20")).unwrap();
    assert!(!offers_named_type(
        &root,
        "catalog:Goods",
        "defined-type:SharedCatalog"
    ));
    json_output(&root, "en", &args, None, false);
    assert_eq!(fs::read_to_string(&target).unwrap(), external_edit);

    fs::write(&definition, &named).unwrap();
    let fresh = json_output(&root, "en", &args, None, true);
    json_output(&root, "en", &apply, Some(&fresh), true);
    let after = fs::read_to_string(&target).unwrap();
    assert_eq!(
        after
            .matches("<v8:TypeSet>cfg:DefinedType.SharedCatalog</v8:TypeSet>")
            .count(),
        1
    );
    assert_eq!(fs::read_to_string(&definition).unwrap(), named);
}

#[test]
fn xml_222_document_attribute_accepts_only_a_same_version_named_catalog_reference() {
    let root = fixture();
    let source = root.0.join("src");
    let config = source.join("Configuration.xml");
    let document = source.join("Documents/Sale.xml");
    let catalog = source.join("Catalogs/Goods.xml");
    fs::write(
        &config,
        fs::read_to_string(&config).unwrap().replace(
            "<Document>Sale</Document>",
            "<DefinedType>SharedCatalog</DefinedType><Document>Sale</Document>",
        ),
    )
    .unwrap();
    for path in [&config, &document, &catalog] {
        fs::write(
            path,
            fs::read_to_string(path).unwrap().replace("2.20", "2.22"),
        )
        .unwrap();
    }
    fs::create_dir(source.join("DefinedTypes")).unwrap();
    let definition = source.join("DefinedTypes/SharedCatalog.xml");
    let named = descriptor(
        "DefinedType",
        "SharedCatalog",
        6,
        "<Type xmlns:cfg='http://v8.1c.ru/8.1/data/enterprise/current-config'><v8:Type>cfg:CatalogRef.Goods</v8:Type></Type>",
        "",
    );
    let owner = "document:Sale";
    let id = "defined-type:SharedCatalog";
    let dry_run = [
        "add",
        "attribute",
        "--owner",
        owner,
        "--name",
        "Buyer",
        "--type",
        "reference",
        "--reference",
        id,
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    fs::write(&definition, &named).unwrap();
    assert!(!offers_named_type(&root, owner, id));
    json_output(&root, "en", &dry_run, None, false);
    let named = named.replace("2.20", "2.22");
    fs::write(
        &definition,
        named.replace("CatalogRef.Goods", "DocumentRef.Sale"),
    )
    .unwrap();
    assert!(!offers_named_type(&root, owner, id));
    fs::write(&definition, &named).unwrap();
    assert!(offers_named_type(&root, owner, id));
    assert!(offers_named_type(&root, "catalog:Goods", id));
    let original = fs::read_to_string(&document).unwrap();
    let target = fs::read_to_string(&catalog).unwrap();
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    let plan = json_output(&root, "en", &dry_run, None, true);
    assert_eq!(fs::read_to_string(&document).unwrap(), original);
    fs::write(&catalog, target.replace("2.22", "2.20")).unwrap();
    assert!(!offers_named_type(&root, owner, id));
    json_output(&root, "en", &apply, Some(&plan), false);
    assert_eq!(fs::read_to_string(&document).unwrap(), original);
    fs::write(&catalog, &target).unwrap();
    let fresh = json_output(&root, "en", &dry_run, None, true);
    json_output(&root, "en", &apply, Some(&fresh), true);
    let after = fs::read_to_string(&document).unwrap();
    assert!(after.contains("cfg:DefinedType.SharedCatalog"));
    assert!(!after.contains("<FillChecking>"));
    assert!(after.contains("untouched"));
    assert_eq!(fs::read_to_string(&catalog).unwrap(), target);
    assert_eq!(fs::read_to_string(&definition).unwrap(), named);
}

#[test]
fn xml_222_document_and_catalog_columns_keep_the_named_catalog_reference_and_existing_fields() {
    let root = fixture();
    let source = root.0.join("src");
    let config = source.join("Configuration.xml");
    let document = source.join("Documents/Sale.xml");
    let catalog = source.join("Catalogs/Goods.xml");
    for owner in ["document:Sale", "catalog:Goods"] {
        json_output(
            &root,
            "en",
            &[
                "add",
                "table-part",
                "--owner",
                owner,
                "--name",
                "Items",
                "--no-input",
                "--format",
                "json",
            ],
            None,
            true,
        );
        json_output(
            &root,
            "en",
            &[
                "add",
                "attribute",
                "--owner",
                &format!("{owner}/tabular-section:Items"),
                "--name",
                "Description",
                "--type",
                "string",
                "--no-input",
                "--format",
                "json",
            ],
            None,
            true,
        );
    }
    fs::write(
        &config,
        fs::read_to_string(&config).unwrap().replace(
            "<Document>Sale</Document>",
            "<DefinedType>SharedCatalog</DefinedType><Document>Sale</Document>",
        ),
    )
    .unwrap();
    for path in [&config, &document, &catalog] {
        fs::write(
            path,
            fs::read_to_string(path).unwrap().replace("2.20", "2.22"),
        )
        .unwrap();
    }
    fs::create_dir(source.join("DefinedTypes")).unwrap();
    let definition = source.join("DefinedTypes/SharedCatalog.xml");
    let named = descriptor("DefinedType", "SharedCatalog", 6,
        "<Type xmlns:cfg='http://v8.1c.ru/8.1/data/enterprise/current-config'><v8:Type>cfg:CatalogRef.Goods</v8:Type></Type>", "")
        .replace("2.20", "2.22");
    fs::write(&definition, &named).unwrap();
    let id = "defined-type:SharedCatalog";
    for (owner, target) in [
        ("document:Sale/tabular-section:Items", &document),
        ("catalog:Goods/tabular-section:Items", &catalog),
    ] {
        assert!(offers_named_type(&root, owner, id));
        let original = fs::read_to_string(target).unwrap();
        let dry_run = [
            "add",
            "attribute",
            "--owner",
            owner,
            "--name",
            "Buyer",
            "--type",
            "reference",
            "--reference",
            id,
            "--dry-run",
            "--no-input",
            "--format",
            "json",
        ];
        let fresh = json_output(&root, "en", &dry_run, None, true);
        assert_eq!(fs::read_to_string(target).unwrap(), original);
        let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
        json_output(&root, "en", &apply, Some(&fresh), true);
        let after = fs::read_to_string(target).unwrap();
        let (original_head, _) = original.split_once("<TabularSection").unwrap();
        let (new_head, column_contents) = after.split_once("<TabularSection").unwrap();
        assert_eq!(original_head, new_head);
        assert!(column_contents.contains("<Name>Description</Name>"));
        assert!(column_contents.contains("cfg:DefinedType.SharedCatalog"));
        assert_eq!(fs::read_to_string(&definition).unwrap(), named);
    }
}

#[test]
fn document_and_catalog_columns_can_preserve_supported_named_types() {
    let root = fixture();
    let source = root.0.join("src");
    let config = source.join("Configuration.xml");
    let declaration = fs::read_to_string(&config).unwrap().replace("<Document>Sale</Document>",
        "<DefinedType>SharedCatalog</DefinedType><DefinedType>SharedText</DefinedType><DefinedType>SharedAmount</DefinedType><DefinedType>SharedDocument</DefinedType><Document>Sale</Document>");
    fs::write(config, declaration).unwrap();
    fs::create_dir_all(source.join("DefinedTypes")).unwrap();
    fs::write(source.join("DefinedTypes/SharedCatalog.xml"),
        descriptor("DefinedType", "SharedCatalog", 6, "<Type xmlns:cfg='http://v8.1c.ru/8.1/data/enterprise/current-config'><v8:Type>cfg:CatalogRef.Goods</v8:Type></Type>", "")).unwrap();
    fs::write(source.join("DefinedTypes/SharedText.xml"), descriptor("DefinedType", "SharedText", 7,
        "<Type><v8:Type>xs:string</v8:Type><v8:StringQualifiers><v8:Length>37</v8:Length><v8:AllowedLength>Variable</v8:AllowedLength></v8:StringQualifiers></Type>", "")).unwrap();
    fs::write(
        source.join("DefinedTypes/SharedAmount.xml"),
        descriptor(
            "DefinedType",
            "SharedAmount",
            8,
            &named_decimal_xml("Nonnegative", 15, 2),
            "",
        ),
    )
    .unwrap();
    fs::write(source.join("DefinedTypes/SharedDocument.xml"),
        descriptor("DefinedType", "SharedDocument", 9, "<Type xmlns:cfg='http://v8.1c.ru/8.1/data/enterprise/current-config'><v8:Type>cfg:DocumentRef.Sale</v8:Type></Type>", "")).unwrap();
    for (owner, path) in [
        ("document:Sale", "Documents/Sale.xml"),
        ("catalog:Goods", "Catalogs/Goods.xml"),
    ] {
        json_output(
            &root,
            "en",
            &[
                "add",
                "table-part",
                "--owner",
                owner,
                "--name",
                "Items",
                "--no-input",
                "--format",
                "json",
            ],
            None,
            true,
        );
        let part = format!("{owner}/tabular-section:Items");
        for (id, field, expected) in [
            ("defined-type:SharedCatalog", "Buyer", "SharedCatalog"),
            ("defined-type:SharedText", "Memo", "SharedText"),
            ("defined-type:SharedAmount", "Amount", "SharedAmount"),
            ("defined-type:SharedDocument", "Related", "SharedDocument"),
        ] {
            assert!(offers_named_type(&root, &part, id));
            json_output(
                &root,
                "en",
                &[
                    "add",
                    "attribute",
                    "--owner",
                    &part,
                    "--name",
                    field,
                    "--type",
                    "reference",
                    "--reference",
                    id,
                    "--no-input",
                    "--format",
                    "json",
                ],
                None,
                true,
            );
            let text = fs::read_to_string(source.join(path)).unwrap();
            let (_, columns) = text.split_once("<TabularSection ").unwrap();
            assert!(columns.contains(&format!(
                "<v8:TypeSet>cfg:DefinedType.{expected}</v8:TypeSet>"
            )));
            assert!(!columns.contains("NumberQualifiers"));
        }
    }
}

const DIRECT_RESOURCE_SCHEMA: &[&str] = &[
    "create-schema",
    "--owner",
    "information-register:Codes",
    "--kind",
    "resource",
];

fn direct_resource_args<'a>(args: &[&'a str]) -> Vec<&'a str> {
    direct_register_args("resource", args)
}

fn direct_register_args<'a>(kind: &'a str, args: &[&'a str]) -> Vec<&'a str> {
    let mut full = vec![
        "add",
        kind,
        "--owner",
        "information-register:Codes",
        "--name",
        "NewValue",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    full.extend_from_slice(args);
    full
}

#[test]
fn own_nonperiodical_resources_offer_direct_scalar_types_without_named_definitions() {
    let root = fixture();
    let dimension = "<Dimension uuid='00000000-0000-4000-8000-000000000009'><Properties><Name>Code</Name></Properties></Dimension>";
    let owner = declare_codes_register(&root, dimension);
    let before = fs::read_to_string(&owner).unwrap();
    let schema = json_output(&root, "en", DIRECT_RESOURCE_SCHEMA, None, true);
    assert_eq!(schema["result"]["writable"], true);
    let references = schema["result"]["references"].as_array().unwrap();
    assert_eq!(references.len(), 2);
    assert!(
        references
            .iter()
            .any(|reference| reference["object"] == "catalog:Goods")
    );
    assert!(
        references
            .iter()
            .any(|reference| reference["object"] == "document:Sale")
    );
    assert_eq!(
        schema["result"]["capabilities"]["primitiveTypes"]
            .as_array()
            .unwrap()
            .len(),
        6
    );
    assert_eq!(
        schema["result"]["capabilities"]["limits"]["numberDigitsMin"],
        1
    );
    for (args, marker) in [
        (vec!["--type", "boolean"], "<v8:Type>xs:boolean</v8:Type>"),
        (
            vec!["--type", "string", "--length", "1024"],
            "<v8:Length>1024</v8:Length>",
        ),
        (
            vec!["--type", "string", "--length", "0"],
            "<v8:Length>0</v8:Length>",
        ),
        (
            vec!["--type", "string", "--length", "100", "--fixed-length"],
            "<v8:AllowedLength>Fixed</v8:AllowedLength>",
        ),
        (
            vec![
                "--type",
                "number",
                "--digits",
                "38",
                "--fraction-digits",
                "38",
                "--nonnegative",
            ],
            "<v8:FractionDigits>38</v8:FractionDigits>",
        ),
        (
            vec!["--type", "date", "--date-fractions", "time"],
            "<v8:DateFractions>Time</v8:DateFractions>",
        ),
    ] {
        fs::write(&owner, &before).unwrap();
        let args = direct_resource_args(&args);
        let plan = json_output(&root, "en", &args, None, true);
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        assert!(
            plan["result"]["prepared"]
                .get("definedTypeSnapshot")
                .is_none_or(Value::is_null)
        );
        json_output(
            &root,
            "en",
            &["add", "--plan", "-", "--no-input", "--format", "json"],
            Some(&plan),
            true,
        );
        let after = fs::read_to_string(&owner).unwrap();
        assert!(after.contains(marker) && after.contains(dimension));
        assert!(after.contains("<Indexing>DontIndex</Indexing>"));
    }
}
#[test]
fn direct_resource_rejects_unverified_qualifiers_and_owner_profiles() {
    let root = fixture();
    let owner = declare_codes_register(
        &root,
        "<Dimension uuid='00000000-0000-4000-8000-000000000009'><Properties><Name>Code</Name></Properties></Dimension>",
    );
    let before = fs::read_to_string(&owner).unwrap();
    fs::write(&owner, &before).unwrap();
    for args in [
        vec!["--type", "number", "--digits", "0"],
        vec!["--type", "number", "--digits", "39"],
        vec!["--type", "string", "--length", "1025"],
        vec!["--type", "string", "--length", "0", "--fixed-length"],
    ] {
        let args = direct_resource_args(&args);
        json_output(&root, "en", &args, None, false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
    }
    for other in [
        before.replace("Nonperiodical", "Day"),
        before.replace("Independent", "RecorderSubordinate"),
        before.replace("2.20", "2.22"),
    ] {
        fs::write(&owner, &other).unwrap();
        let schema = json_output(&root, "en", DIRECT_RESOURCE_SCHEMA, None, true);
        assert_eq!(
            schema["result"]["capabilities"]["primitiveTypes"],
            json!([])
        );
        let args = direct_resource_args(&["--type", "boolean"]);
        json_output(&root, "en", &args, None, false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), other);
    }
}

#[test]
fn direct_resource_reference_snapshots_and_profile_requirements() {
    let root = fixture();
    declare_enum(&root);
    declare_exchange_account_types(&root);
    let source = root.0.join("src");
    let owner = declare_codes_register(
        &root,
        "<Dimension uuid='00000000-0000-4000-8000-000000000009'><Properties><Name>Code</Name></Properties></Dimension>",
    );
    let before = fs::read_to_string(&owner).unwrap();
    let schema = json_output(&root, "en", DIRECT_RESOURCE_SCHEMA, None, true);
    let refs = schema["result"]["references"].as_array().unwrap();
    let unsupported =
        direct_resource_args(&["--type", "reference", "--reference", "language:English"]);
    json_output(&root, "en", &unsupported, None, false);
    assert_eq!(fs::read_to_string(&owner).unwrap(), before);
    for (id, marker, relative) in [
        ("catalog:Goods", "CatalogRef.Goods", "Catalogs/Goods.xml"),
        ("document:Sale", "DocumentRef.Sale", "Documents/Sale.xml"),
        ("enum:Status", "EnumRef.Status", "Enums/Status.xml"),
        (
            "chart-of-accounts:Accounts",
            "ChartOfAccountsRef.Accounts",
            "ChartsOfAccounts/Accounts.xml",
        ),
        (
            "exchange-plan:Exchange0",
            "ExchangePlanRef.Exchange0",
            "ExchangePlans/Exchange0.xml",
        ),
    ] {
        assert!(refs.iter().any(|item| item["object"] == id));
        fs::write(&owner, &before).unwrap();
        let args = direct_resource_args(&["--type", "reference", "--reference", id]);
        let plan = json_output(&root, "en", &args, None, true);
        let target = source.join(relative);
        let original = fs::read_to_string(&target).unwrap();
        for changed in [
            original.replace("2.20", "2.22"),
            original.replace(
                "</Properties>",
                "<ObjectBelonging>Adopted</ObjectBelonging></Properties>",
            ),
        ] {
            fs::write(&target, changed).unwrap();
            json_output(&root, "en", &args, None, false);
            json_output(
                &root,
                "en",
                &["add", "--plan", "-", "--no-input", "--format", "json"],
                Some(&plan),
                false,
            );
            assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        }
        fs::write(&target, original).unwrap();
        json_output(
            &root,
            "en",
            &["add", "--plan", "-", "--no-input", "--format", "json"],
            Some(&plan),
            true,
        );
        let after = fs::read_to_string(&owner).unwrap();
        assert!(after.contains(&format!("<v8:Type>cfg:{marker}</v8:Type>")));
        assert!(!after.contains("TypeSet"));
    }
}

#[test]
fn independent_nonperiodical_resources_distinguish_direct_and_named_references() {
    let root = fixture();
    let source = root.0.join("src");
    let config = source.join("Configuration.xml");
    let decl = fs::read_to_string(&config).unwrap().replace(
        "<Document>Sale</Document>",
        "<DefinedType>SharedCatalog</DefinedType><Document>Sale</Document>",
    );
    fs::write(config, decl).unwrap();
    fs::create_dir_all(source.join("DefinedTypes")).unwrap();
    let definition = source.join("DefinedTypes/SharedCatalog.xml");
    let named = descriptor(
        "DefinedType",
        "SharedCatalog",
        6,
        "<Type xmlns:cfg='http://v8.1c.ru/8.1/data/enterprise/current-config'><v8:Type>cfg:CatalogRef.Goods</v8:Type></Type>",
        "",
    );
    fs::write(&definition, &named).unwrap();
    let dimension = "<Dimension uuid='00000000-0000-4000-8000-000000000009'><Properties><Name>Code</Name></Properties></Dimension>";
    let path = declare_codes_register(&root, dimension);
    let reg = fs::read_to_string(&path).unwrap();
    let owner = "information-register:Codes";
    assert!(offers_named_type(
        &root,
        owner,
        "defined-type:SharedCatalog"
    ));
    let args = |name| {
        [
            "add",
            "resource",
            "--owner",
            owner,
            "--name",
            "Buyer",
            "--type",
            "reference",
            "--reference",
            name,
            "--dry-run",
            "--no-input",
            "--format",
            "json",
        ]
    };
    assert!(offers_named_type(&root, owner, "catalog:Goods"));
    json_output(&root, "en", &args("catalog:Goods"), None, true);
    for value in [
        reg.replace("Nonperiodical", "Day"),
        reg.replace("Independent", "RecorderSubordinate"),
    ] {
        fs::write(&path, value).unwrap();
        json_output(&root, "en", &args("catalog:Goods"), None, false);
        json_output(
            &root,
            "en",
            &args("defined-type:SharedCatalog"),
            None,
            false,
        );
    }
    fs::write(&path, &reg).unwrap();
    let plan = json_output(&root, "en", &args("defined-type:SharedCatalog"), None, true);
    assert_eq!(fs::read_to_string(&path).unwrap(), reg);
    let fragment = plan["result"]["changes"][0]["replacement"]
        .as_str()
        .unwrap();
    assert!(fragment.contains("<v8:TypeSet>cfg:DefinedType.SharedCatalog</v8:TypeSet>"));
    assert!(fragment.contains("<Indexing>DontIndex</Indexing>"));
    assert!(!fragment.contains("Dimension"));
    json_output(
        &root,
        "en",
        &["add", "--plan", "-", "--no-input", "--format", "json"],
        Some(&plan),
        true,
    );
    let after = fs::read_to_string(&path).unwrap();
    assert!(after.find("<Resource ").unwrap() < after.find("<Dimension ").unwrap());
    assert!(after.contains(dimension));
    assert_eq!(fs::read_to_string(&definition).unwrap(), named);
    fs::write(&path, &reg).unwrap();
    fs::write(
        &definition,
        named.replace("CatalogRef.Goods", "DocumentRef.Sale"),
    )
    .unwrap();
    assert!(offers_named_type(
        &root,
        owner,
        "defined-type:SharedCatalog"
    ));
    let plan = json_output(&root, "en", &args("defined-type:SharedCatalog"), None, true);
    assert!(plan["result"]["prepared"]["definedTypeTargetSnapshot"].is_string());
    assert_eq!(fs::read_to_string(&path).unwrap(), reg);
    assert_stale_document_resource_plan_is_read_only(&root, &plan, &reg);
}

fn assert_stale_document_resource_plan_is_read_only(root: &TestDir, plan: &Value, original: &str) {
    let source = root.0.join("src");
    let document = source.join("Documents/Sale.xml");
    let doc_xml = fs::read_to_string(&document).unwrap();
    fs::write(&document, format!("{doc_xml}<!-- updated target -->")).unwrap();
    json_output(
        root,
        "en",
        &["add", "--plan", "-", "--no-input", "--format", "json"],
        Some(plan),
        false,
    );
    assert_eq!(
        fs::read_to_string(source.join("InformationRegisters/Codes.xml")).unwrap(),
        original
    );
}

fn named_decimal_xml(sign: &str, digits: u32, scale: u32) -> String {
    format!(
        "<Type><v8:Type>xs:decimal</v8:Type><v8:NumberQualifiers><v8:Digits>{digits}</v8:Digits><v8:FractionDigits>{scale}</v8:FractionDigits><v8:AllowedSign>{sign}</v8:AllowedSign></v8:NumberQualifiers></Type>"
    )
}

#[test]
fn numeric_definitions_preserve_scale_and_require_the_reviewed_definition() {
    let root = fixture();
    let source = root.0.join("src");
    let config = source.join("Configuration.xml");
    let decl = fs::read_to_string(&config).unwrap().replace("<Document>Sale</Document>",
        "<InformationRegister>Codes</InformationRegister><DefinedType>SharedAmount</DefinedType><Document>Sale</Document>");
    fs::write(config, decl).unwrap();
    for directory in ["DefinedTypes", "InformationRegisters"] {
        fs::create_dir_all(source.join(directory)).unwrap();
    }
    let reg = source.join("InformationRegisters/Codes.xml");
    let original = descriptor(
        "InformationRegister",
        "Codes",
        7,
        "<InformationRegisterPeriodicity>Nonperiodical</InformationRegisterPeriodicity><WriteMode>Independent</WriteMode>",
        "",
    );
    fs::write(&reg, &original).unwrap();
    let definition = source.join("DefinedTypes/SharedAmount.xml");
    let xml = |sign, digits, scale| {
        descriptor(
            "DefinedType",
            "SharedAmount",
            6,
            &named_decimal_xml(sign, digits, scale),
            "",
        )
    };
    let owner = "information-register:Codes";
    let id = "defined-type:SharedAmount";
    let args = [
        "add",
        "resource",
        "--owner",
        owner,
        "--name",
        "Amount",
        "--type",
        "reference",
        "--reference",
        id,
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    for unsupported in [xml("Any", 18, 5), xml("Any", 15, 0), xml("Mixed", 15, 2)] {
        fs::write(&definition, unsupported).unwrap();
        assert!(!offers_named_type(&root, owner, id));
        json_output(&root, "en", &args, None, false);
    }
    fs::write(&definition, xml("Any", 15, 2)).unwrap();
    assert!(offers_named_type(&root, owner, id));
    let stale = json_output(&root, "en", &args, None, true);
    assert!(
        stale["result"]["prepared"]
            .get("definedTypeTargetSnapshot")
            .is_none()
    );
    let next = xml("Nonnegative", 15, 2);
    fs::write(&definition, &next).unwrap();
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    let refused = json_output(&root, "en", &apply, Some(&stale), false);
    assert_eq!(refused["error"]["kind"], "property_conflict");
    assert_eq!(fs::read_to_string(&reg).unwrap(), original);
    let current = json_output(&root, "en", &args, None, true);
    json_output(&root, "en", &apply, Some(&current), true);
    let after = fs::read_to_string(&reg).unwrap();
    assert!(after.contains("<v8:TypeSet>cfg:DefinedType.SharedAmount</v8:TypeSet>"));
    assert!(!after.contains("NumberQualifiers"));
    for (owner, path) in [
        ("document:Sale", "Documents/Sale.xml"),
        ("catalog:Goods", "Catalogs/Goods.xml"),
    ] {
        assert!(offers_named_type(&root, owner, id));
        let mut attribute_args = args;
        attribute_args[1] = "attribute";
        attribute_args[3] = owner;
        let plan = json_output(&root, "en", &attribute_args, None, true);
        assert!(plan["result"]["prepared"]["definedTypeSnapshot"].is_string());
        assert!(
            plan["result"]["prepared"]
                .get("definedTypeTargetSnapshot")
                .is_none()
        );
        json_output(&root, "en", &apply, Some(&plan), true);
        let updated = fs::read_to_string(source.join(path)).unwrap();
        assert!(updated.contains("<v8:TypeSet>cfg:DefinedType.SharedAmount</v8:TypeSet>"));
        assert!(!updated.contains("NumberQualifiers"));
    }
    assert_eq!(fs::read_to_string(&definition).unwrap(), next);
}

#[test]
fn resource_string_definitions_keep_bounded_variable_length_and_the_reviewed_definition() {
    let root = fixture();
    let source = root.0.join("src");
    let config = source.join("Configuration.xml");
    let decl = fs::read_to_string(&config).unwrap().replace("<Document>Sale</Document>",
        "<InformationRegister>Codes</InformationRegister><DefinedType>SharedText</DefinedType><Document>Sale</Document>");
    fs::write(config, decl).unwrap();
    for directory in ["DefinedTypes", "InformationRegisters"] {
        fs::create_dir_all(source.join(directory)).unwrap();
    }
    let reg = source.join("InformationRegisters/Codes.xml");
    let original = descriptor(
        "InformationRegister",
        "Codes",
        7,
        "<InformationRegisterPeriodicity>Nonperiodical</InformationRegisterPeriodicity><WriteMode>Independent</WriteMode>",
        "",
    );
    fs::write(&reg, &original).unwrap();
    let definition = source.join("DefinedTypes/SharedText.xml");
    let xml = |length, allowed| {
        descriptor(
            "DefinedType",
            "SharedText",
            6,
            &format!(
                "<Type><v8:Type>xs:string</v8:Type><v8:StringQualifiers><v8:Length>{length}</v8:Length><v8:AllowedLength>{allowed}</v8:AllowedLength></v8:StringQualifiers></Type>"
            ),
            "",
        )
    };
    let owner = "information-register:Codes";
    let id = "defined-type:SharedText";
    let args = [
        "add",
        "resource",
        "--owner",
        owner,
        "--name",
        "Label",
        "--type",
        "reference",
        "--reference",
        id,
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    for unsupported in [xml(0, "Variable"), xml(1025, "Variable"), xml(19, "Fixed")] {
        fs::write(&definition, unsupported).unwrap();
        assert!(!offers_named_type(&root, owner, id));
        json_output(&root, "en", &args, None, false);
    }
    fs::write(&definition, xml(19, "Variable")).unwrap();
    assert!(offers_named_type(&root, owner, id));
    assert!(offers_named_type(&root, "document:Sale", id));
    let stale = json_output(&root, "en", &args, None, true);
    assert!(
        stale["result"]["prepared"]
            .get("definedTypeTargetSnapshot")
            .is_none()
    );
    let next = xml(37, "Variable");
    fs::write(&definition, &next).unwrap();
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    let refused = json_output(&root, "en", &apply, Some(&stale), false);
    assert_eq!(refused["error"]["kind"], "property_conflict");
    assert_eq!(fs::read_to_string(&reg).unwrap(), original);
    let current = json_output(&root, "en", &args, None, true);
    json_output(&root, "en", &apply, Some(&current), true);
    let after = fs::read_to_string(&reg).unwrap();
    assert!(after.contains("<v8:TypeSet>cfg:DefinedType.SharedText</v8:TypeSet>"));
    assert!(!after.contains("StringQualifiers"));
    assert_eq!(fs::read_to_string(&definition).unwrap(), next);
}

fn offers_named_type(root: &TestDir, owner: &str, id: &str) -> bool {
    let response = json_output(
        root,
        "en",
        &["create-schema", "--owner", owner, "--format", "json"],
        None,
        true,
    );
    response["result"]["references"]
        .as_array()
        .unwrap()
        .iter()
        .any(|choice| choice["object"] == id)
}

fn assert_named_string_creation(domain: &str, relative: &str) {
    let root = fixture();
    let source = root.0.join("src");
    let config = source.join("Configuration.xml");
    let declaration = fs::read_to_string(&config).unwrap().replace(
        "<Document>Sale</Document>",
        "<DefinedType>SharedText</DefinedType><Document>Sale</Document>",
    );
    fs::write(&config, declaration).unwrap();
    fs::create_dir_all(source.join("DefinedTypes")).unwrap();
    let definition = source.join("DefinedTypes/SharedText.xml");
    let initial = descriptor(
        "DefinedType",
        "SharedText",
        6,
        "<Type><v8:Type>xs:string</v8:Type><v8:StringQualifiers><v8:Length>37</v8:Length><v8:AllowedLength>Variable</v8:AllowedLength></v8:StringQualifiers></Type>",
        "",
    );
    fs::write(&definition, &initial).unwrap();
    let owner = source.join(relative);
    let original = fs::read_to_string(&owner).unwrap();
    assert!(offers_named_type(&root, domain, "defined-type:SharedText"));
    let args = [
        "add",
        "attribute",
        "--owner",
        domain,
        "--name",
        "NamedRemark",
        "--type",
        "reference",
        "--reference",
        "defined-type:SharedText",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let plan = json_output(&root, "ru", &args, None, true);
    assert!(plan["result"]["prepared"]["definedTypeSnapshot"].is_string());
    assert_eq!(fs::read_to_string(&owner).unwrap(), original);
    let replacement = plan["result"]["changes"][0]["replacement"]
        .as_str()
        .unwrap();
    assert!(replacement.contains("<v8:TypeSet>cfg:DefinedType.SharedText</v8:TypeSet>"));
    assert!(!replacement.contains("StringQualifiers"));
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    let updated = initial.replace(">37<", ">19<");
    fs::write(&definition, &updated).unwrap();
    let refused = json_output(&root, "ru", &apply, Some(&plan), false);
    assert_eq!(refused["error"]["kind"], "property_conflict");
    assert_eq!(fs::read_to_string(&owner).unwrap(), original);
    fs::write(&definition, &initial).unwrap();
    let mut without_proof = plan.clone();
    without_proof["result"]["prepared"]
        .as_object_mut()
        .unwrap()
        .remove("definedTypeSnapshot");
    json_output(&root, "ru", &apply, Some(&without_proof), false);
    assert_eq!(fs::read_to_string(&owner).unwrap(), original);
    let path22 = original.replace("version=\"2.20\"", "version=\"2.22\"");
    fs::write(&owner, path22).unwrap();
    json_output(&root, "ru", &args, None, false);
    fs::write(&owner, &original).unwrap();
    let unqualified = initial.replace("xs:string", "xs:decimal");
    fs::write(&definition, unqualified).unwrap();
    json_output(&root, "ru", &args, None, false);
    fs::write(&definition, &initial).unwrap();
    assert_eq!(fs::read_to_string(&owner).unwrap(), original);
    json_output(&root, "ru", &apply, Some(&plan), true);
    assert!(fs::read_to_string(&owner).unwrap().contains(replacement));
    assert_eq!(fs::read_to_string(&definition).unwrap(), initial);
}

#[test]
fn saved_creation_plan_preserves_reviewed_ids_and_exact_bytes() {
    for locale in ["ru", "en"] {
        let root = fixture();
        let path = root.0.join("src/Documents/Sale.xml");
        let original = fs::read_to_string(&path).unwrap();
        let plan = preview(&root, locale, "ManagerComment");
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
        assert!(plan["result"]["prepared"]["identity"]["uuid"].is_string());
        assert!(plan["result"]["prepared"]["expectedOutputSnapshot"].is_string());
        let checked = json_output(
            &root,
            locale,
            &[
                "add",
                "--plan",
                "-",
                "--dry-run",
                "--no-input",
                "--format",
                "json",
            ],
            Some(&plan),
            true,
        );
        assert_eq!(checked, plan);
        let mut expected = original;
        for change in plan["result"]["changes"].as_array().unwrap().iter().rev() {
            let start = usize::try_from(change["range"]["start"].as_u64().unwrap()).unwrap();
            let end = usize::try_from(change["range"]["end"].as_u64().unwrap()).unwrap();
            expected.replace_range(start..end, change["replacement"].as_str().unwrap());
        }
        let applied = json_output(
            &root,
            locale,
            &["add", "--plan", "-", "--no-input", "--format", "json"],
            Some(&plan),
            true,
        );
        assert_eq!(
            applied["result"]["objectId"],
            "document:Sale/attribute:ManagerComment"
        );
        assert_eq!(
            applied["result"]["uuid"],
            plan["result"]["prepared"]["identity"]["uuid"]
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), expected);
        let inspected = json_output(
            &root,
            locale,
            &[
                "inspect",
                "--object",
                "document:Sale/attribute:ManagerComment",
            ],
            None,
            true,
        );
        assert_eq!(
            inspected["result"]["object"]["objectId"],
            applied["result"]["objectId"]
        );
        let duplicate = json_output(
            &root,
            locale,
            &[
                "add",
                "attribute",
                "--owner",
                "document:Sale",
                "--name",
                "ManagerComment",
                "--type",
                "boolean",
                "--no-input",
                "--format",
                "json",
            ],
            None,
            false,
        );
        assert_eq!(duplicate["error"]["kind"], "creation_collision");
        assert_eq!(fs::read_to_string(path).unwrap(), expected);
    }
}

#[test]
fn stale_and_tampered_creation_plans_never_write() {
    let root = fixture();
    let path = root.0.join("src/Documents/Sale.xml");
    let original = fs::read_to_string(&path).unwrap();
    let plan = preview(&root, "en", "ManagerComment");
    let mut tampered = plan.clone();
    tampered["result"]["prepared"]["request"]["name"] = json!("ChangedAfterReview");
    let rejected = json_output(
        &root,
        "en",
        &["add", "--plan", "-", "--no-input", "--format", "json"],
        Some(&tampered),
        false,
    );
    assert!(rejected["error"]["kind"].is_string());
    assert_eq!(fs::read_to_string(&path).unwrap(), original);
    let changed = original.replace("keep &amp; preserve", "external edit");
    fs::write(&path, &changed).unwrap();
    let rejected = json_output(
        &root,
        "en",
        &["add", "--plan", "-", "--no-input", "--format", "json"],
        Some(&plan),
        false,
    );
    assert_eq!(rejected["error"]["kind"], "property_conflict");
    assert_eq!(fs::read_to_string(path).unwrap(), changed);
}

#[test]
fn direct_reference_plans_reject_replaced_targets_and_missing_snapshots() {
    let root = fixture();
    declare_enum(&root);
    let source = root.0.join("src");
    let owner = source.join("Documents/Sale.xml");
    let original = fs::read(&owner).unwrap();
    let schema = json_output(
        &root,
        "en",
        &["create-schema", "--owner", "document:Sale"],
        None,
        true,
    );
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    let targets = [
        ("catalog:Goods", "Catalogs/Goods.xml"),
        ("enum:Status", "Enums/Status.xml"),
    ];
    for count in 1..=targets.len() {
        let types: Vec<_> = targets[..count]
            .iter()
            .map(|(id, _)| json!({"kind":"reference", "object":id}))
            .collect();
        let input = json!({"schemaVersion":1,"request":{
            "owner":"document:Sale","snapshot":schema["result"]["snapshot"],
            "kind":"attribute","name":"Related","types":types
        }});
        let plan = json_output(
            &root,
            "ru",
            &["add", "--input", "-", "--dry-run", "--format", "json"],
            Some(&input),
            true,
        );
        let snapshots = &plan["result"]["prepared"]["referenceSnapshots"];
        let single = count == 1;
        assert_eq!(snapshots["configuration:Demo"].is_string(), single);
        assert_eq!(
            snapshots.as_object().unwrap().len(),
            count + usize::from(single)
        );
        let insertion = plan["result"]["changes"][0]["replacement"]
            .as_str()
            .unwrap();
        assert_eq!(insertion.contains("<Indexing>DontIndex</Indexing>"), single);
        if single {
            check_direct_reference_review(&root, &plan, insertion);
            assert_eq!(fs::read(&owner).unwrap(), original);
        }
        let mut stripped = plan.clone();
        stripped["result"]["prepared"]
            .as_object_mut()
            .unwrap()
            .remove("referenceSnapshots");
        let rejected = json_output(&root, "en", &apply, Some(&stripped), false);
        assert_eq!(rejected["error"]["kind"], "property_conflict");
        for &(id, relative) in &targets[..count] {
            assert!(snapshots[id].is_string());
            let path = source.join(relative);
            let xml = fs::read_to_string(&path).unwrap();
            let replaced = xml.replacen("11111111-1111-4111-8111-", "22222222-2222-4222-8222-", 1);
            assert_ne!(replaced, xml);
            fs::write(&path, &replaced).unwrap();
            let rejected = json_output(&root, "en", &apply, Some(&plan), false);
            assert_eq!(rejected["error"]["kind"], "property_conflict", "{id}");
            assert_eq!(fs::read(&owner).unwrap(), original);
            assert_eq!(fs::read_to_string(&path).unwrap(), replaced);
            fs::write(&path, xml).unwrap();
        }
        let replay = json_output(
            &root,
            "en",
            &["add", "--plan", "-", "--dry-run", "--format", "json"],
            Some(&plan),
            true,
        );
        assert_eq!(replay, plan);
    }
    assert_eq!(fs::read(&owner).unwrap(), original);
}

fn check_direct_reference_review(root: &TestDir, plan: &Value, insertion: &str) {
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    let dry = ["add", "--plan", "-", "--dry-run", "--format", "json"];
    let invalid = json!({"kind":"creation_input_invalid",
        "details":{"field":"plan","reason":"invalid_result"}});
    for (pointer, value) in [
        ("/source/value", json!("Documents/Other.xml")),
        ("/objectId", json!("document:Sale/attribute:Other")),
        ("/changes/0/range/start", json!(0)),
        ("/changes/0/range/end", json!(0)),
        (
            "/changes/0/replacement",
            json!(insertion.replace("DontIndex", "Index")),
        ),
        ("/snapshot", json!("different")),
        ("/changed", json!(false)),
    ] {
        let mut forged = plan.clone();
        let field = forged["result"].pointer_mut(pointer).unwrap();
        assert_ne!(*field, value);
        *field = value;
        let rejected = json_output(root, "en", &apply, Some(&forged), false);
        assert_eq!(rejected["error"], invalid, "{pointer}");
    }
    let mut stale = plan.clone();
    stale["result"]["prepared"]["expectedOutputSnapshot"] = json!("stale");
    let rejected = json_output(root, "ru", &apply, Some(&stale), false);
    assert_eq!(rejected["error"]["kind"], "property_conflict");
    let mut forged = plan.clone();
    forged["result"]["source"]["value"] = json!("Documents/Other.xml");
    // A pre-guard reconstruction would report the stale snapshot or forged diff first.
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(root.0.join(".eska/metadata/write.lock"))
        .unwrap();
    lock.try_lock().unwrap();
    for input in [&stale, &forged] {
        let busy = json_output(root, "ru", &apply, Some(input), false);
        assert_eq!(busy["error"]["kind"], "property_edit_busy");
    }
    assert_eq!(json_output(root, "ru", &dry, Some(plan), true), *plan);
    let rejected = json_output(root, "ru", &dry, Some(&forged), false);
    assert_eq!(rejected["error"], invalid);
    lock.unlock().unwrap();
    let rejected = json_output(root, "ru", &apply, Some(&forged), false);
    assert_eq!(rejected["error"], invalid);
}

#[test]
fn table_part_attributes_and_composite_input_share_the_core() {
    let root = fixture();
    let table = json_output(
        &root,
        "ru",
        &[
            "add",
            "table-part",
            "--owner",
            "document:Sale",
            "--name",
            "Items",
            "--no-input",
            "--format",
            "json",
        ],
        None,
        true,
    );
    assert_eq!(
        table["result"]["objectId"],
        "document:Sale/tabular-section:Items"
    );
    let schema = json_output(
        &root,
        "en",
        &[
            "create-schema",
            "--owner",
            "document:Sale/tabular-section:Items",
        ],
        None,
        true,
    );
    let request = json!({"schemaVersion":1,"request":{
        "owner":"document:Sale/tabular-section:Items","snapshot":schema["result"]["snapshot"],
        "kind":"attribute","name":"Value","types":[{"kind":"string","length":50},{"kind":"reference","object":"catalog:Goods"}],
        "synonyms":[{"language":"ru","content":"Значение"},{"language":"en","content":"Value"}]
    }});
    let result = json_output(
        &root,
        "ru",
        &["add", "--input", "-", "--no-input", "--format", "json"],
        Some(&request),
        true,
    );
    assert_eq!(
        result["result"]["objectId"],
        "document:Sale/tabular-section:Items/attribute:Value"
    );
    let text = fs::read_to_string(root.0.join("src/Documents/Sale.xml")).unwrap();
    assert!(text.contains("CatalogRef.Goods"));
    assert!(text.contains("<v8:lang>en</v8:lang>"));
    let zero = json_output(
        &root,
        "en",
        &[
            "add",
            "attribute",
            "--owner",
            "document:Sale",
            "--name",
            "ZeroPrecision",
            "--type",
            "number",
            "--digits",
            "0",
            "--fraction-digits",
            "0",
            "--no-input",
            "--format",
            "json",
        ],
        None,
        true,
    );
    assert_eq!(
        zero["result"]["objectId"],
        "document:Sale/attribute:ZeroPrecision"
    );
}

#[test]
fn noninteractive_missing_and_unknown_fields_fail_without_prompting() {
    let root = fixture();
    let path = root.0.join("src/Documents/Sale.xml");
    let original = fs::read(&path).unwrap();
    let missing = json_output(
        &root,
        "en",
        &["add", "attribute", "--no-input", "--format", "json"],
        None,
        false,
    );
    assert_eq!(missing["error"]["kind"], "creation_arguments_required");
    assert_eq!(
        missing["error"]["details"]["fields"],
        json!(["owner", "name", "type"])
    );
    let schema = json_output(
        &root,
        "en",
        &["create-schema", "--owner", "document:Sale"],
        None,
        true,
    );
    let mut request = json!({"schemaVersion":1,"request":{
        "owner":"document:Sale","snapshot":schema["result"]["snapshot"],"kind":"attribute","name":"New","types":[{"kind":"boolean"}]
    }});
    request["request"]["xml"] = json!("<arbitrary/>");
    let failed = json_output(
        &root,
        "en",
        &["add", "--input", "-", "--no-input", "--format", "json"],
        Some(&request),
        false,
    );
    assert_eq!(failed["error"]["kind"], "creation_input_invalid");
    request["request"].as_object_mut().unwrap().remove("xml");
    request["request"]["types"][0]["ignored"] = json!(true);
    let failed = json_output(
        &root,
        "en",
        &["add", "--input", "-", "--no-input", "--format", "json"],
        Some(&request),
        false,
    );
    assert_eq!(failed["error"]["kind"], "creation_input_invalid");
    request["request"]["types"][0]
        .as_object_mut()
        .unwrap()
        .remove("ignored");
    request["request"]["synonyms"] = json!([{"language":"ru","content":"New","xml":"ignored?"}]);
    let failed = json_output(
        &root,
        "ru",
        &["add", "--input", "-", "--no-input", "--format", "json"],
        Some(&request),
        false,
    );
    assert_eq!(failed["error"]["kind"], "creation_input_invalid");
    let invalid = json_output(
        &root,
        "en",
        &[
            "add",
            "attribute",
            "--owner",
            "document:Sale",
            "--name",
            "New",
            "--type",
            "boolean",
            "--length",
            "200",
            "--no-input",
            "--format",
            "json",
        ],
        None,
        false,
    );
    assert_eq!(invalid["error"]["kind"], "creation_input_invalid");
    assert_eq!(fs::read(path).unwrap(), original);
    let terminal = json_output(
        &root,
        "en",
        &["add", "--interactive", "--format", "json"],
        None,
        false,
    );
    assert_eq!(terminal["error"]["kind"], "creation_terminal_required");
    for conflict in [
        vec!["add", "--interactive", "--no-input"],
        vec!["add", "--plan", "-", "--name", "Ignored"],
        vec!["add", "--input", "-", "--type", "boolean"],
    ] {
        let rejected = output(&root, "en", &conflict, None);
        assert_eq!(rejected.status.code(), Some(2));
        assert_eq!(rejected.stdout, [] as [u8; 0]);
    }
}

#[test]
fn human_preview_and_help_are_localized_without_changing_legacy_json() {
    let root = fixture();
    for (locale, label) in [("ru", "Строка"), ("en", "String")] {
        let result = output(
            &root,
            locale,
            &[
                "add",
                "attribute",
                "--owner",
                "document:Sale",
                "--name",
                "New",
                "--type",
                "string",
                "--length",
                "200",
                "--dry-run",
                "--no-input",
            ],
            None,
        );
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let text = String::from_utf8(result.stdout).unwrap();
        assert!(text.contains(label), "{text}");
        assert!(text.contains("200"));
        assert!(text.replace('\\', "/").contains("Documents/Sale.xml"));
        let help = output(&root, locale, &["add", "--help"], None);
        assert!(
            help.status.success(),
            "{}",
            String::from_utf8_lossy(&help.stderr)
        );
        let help = String::from_utf8(help.stdout).unwrap();
        for argument in ["--no-input", "--plan", "--dry-run", "--interactive"] {
            assert!(help.contains(argument), "{help}");
        }
        let legacy = output(&root, locale, &["inspect", "--format", "human"], None);
        assert_eq!(legacy.status.code(), Some(2));
        assert_eq!(legacy.stdout, [] as [u8; 0]);
        json_output(&root, locale, &["inspect"], None, true);
    }
}
#[test]
fn business_process_creation_requires_a_registered_task_and_leaves_route_map_absent() {
    let root = fixture();
    let source = root.0.join("src");
    let configuration = source.join("Configuration.xml");
    let process = source.join("BusinessProcesses/ProbeProcess.xml");
    let original = fs::read(&configuration).unwrap();
    let args = [
        "create",
        "--kind",
        "business-process",
        "--name",
        "ProbeProcess",
        "--set",
        "Task=Task.ProbeTask",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    json_output(&root, "ru", &args, None, false);
    assert_eq!(fs::read(&configuration).unwrap(), original);
    assert!(!process.exists());

    json_output(
        &root,
        "en",
        &[
            "create",
            "--kind",
            "task",
            "--name",
            "ProbeTask",
            "--no-input",
            "--format",
            "json",
        ],
        None,
        true,
    );
    let task = source.join("Tasks/ProbeTask.xml");
    let original_task = fs::read(&task).unwrap();
    let registered_task = fs::read(&configuration).unwrap();
    let plan = json_output(&root, "ru", &args, None, true);
    assert_eq!(fs::read(&configuration).unwrap(), registered_task);
    assert!(!process.exists());

    json_output(
        &root,
        "en",
        &["create", "--plan", "-", "--no-input", "--format", "json"],
        Some(&plan),
        true,
    );
    assert!(
        fs::read_to_string(process)
            .unwrap()
            .contains("<Task>Task.ProbeTask</Task>")
    );
    assert!(
        fs::read_to_string(configuration)
            .unwrap()
            .contains("<BusinessProcess>ProbeProcess</BusinessProcess>")
    );
    assert_eq!(fs::read(task).unwrap(), original_task);
    assert!(
        !source
            .join("BusinessProcesses/ProbeProcess/Ext/Flowchart.xml")
            .exists()
    );
}

#[test]
fn task_address_field_creation_and_type_changes_default_to_an_indexable_string() {
    let root = fixture();
    let create = |kind, name, extra: &[&str]| {
        let args = [
            "create",
            "--no-input",
            "--format",
            "json",
            "--kind",
            kind,
            "--name",
            name,
        ];
        json_output(&root, "en", &[args.as_slice(), extra].concat(), None, true)
    };
    create("task", "ProbeTask", &[]);
    create(
        "addressing-attribute",
        "ProbeAddress",
        &["--parent", "task:ProbeTask"],
    );
    let xml = fs::read_to_string(root.0.join("src/Tasks/ProbeTask.xml")).unwrap();
    assert!(xml.contains("<v8:Type>xs:string</v8:Type>"));
    assert!(xml.contains("<v8:Length>64</v8:Length>"));

    create(
        "addressing-attribute",
        "ExistingBoolean",
        &["--parent", "task:ProbeTask", "--type", "Type=xs:boolean"],
    );
    let path = root.0.join("src/Tasks/ProbeTask.xml");
    let before = fs::read_to_string(&path).unwrap();
    let id = "task:ProbeTask/addressing-attribute:ExistingBoolean";
    let inspected = json_output(
        &root,
        "en",
        &["inspect", "--object", id, "--format", "json"],
        None,
        true,
    );
    let editing = &inspected["result"]["editing"];
    let field = editing["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|field| field["path"][0]["key"]["name"] == "Type")
        .unwrap();
    assert_eq!(
        field["schema"]["keys"],
        json!([{"namespace":"http://www.w3.org/2001/XMLSchema","name":"boolean"}])
    );
    let req = json!({"schemaVersion":1,"objectId":id,"snapshot":editing["snapshot"],
        "contextSnapshot":editing["contextSnapshot"],"path":field["path"],
        "change":{"kind":"types","keys":[{"namespace":"http://www.w3.org/2001/XMLSchema","name":"string"}]}});
    let preview = json_output(
        &root,
        "en",
        &["check", "-", "--format", "json"],
        Some(&req),
        true,
    );
    assert_eq!(preview["result"]["valid"], true);
    assert_eq!(fs::read_to_string(&path).unwrap(), before);
    json_output(
        &root,
        "ru",
        &["apply", "-", "--format", "json"],
        Some(&req),
        true,
    );
    let after = fs::read_to_string(&path).unwrap();
    assert_eq!(after.matches("<v8:Length>64</v8:Length>").count(), 2);
    assert!(!after.contains("<v8:Length>0</v8:Length>"));
}

#[test]
fn form_use_always_updates_one_direct_document_field() {
    check_use_always_direct_document("2.20");
}

#[test]
fn form_use_always_updates_one_direct_windows_854_document_field() {
    check_use_always_direct_document("2.22");
}

fn use_always_operation(schema: &Value) -> Value {
    let examples: Vec<Value> =
        serde_json::from_str(include_str!("../fixtures/form-operations.json")).unwrap();
    let operation = examples
        .into_iter()
        .find(|op| op["kind"] == "setUseAlways")
        .unwrap();
    let branch = schema["requestSchemas"]["form-edit"]["$defs"]["formOperation"]["oneOf"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["properties"]["kind"]["const"] == operation["kind"])
        .unwrap();
    assert_eq!(branch["properties"]["path"]["type"], "string");
    assert_eq!(branch["properties"]["enabled"]["type"], "boolean");
    operation
}

fn check_use_always_direct_document(version: &str) {
    let root = fixture();
    let (desc, path, owner, original) = use_always_versioned_fixture(&root, "Document", version);
    let form = "document:Sale/form:Card";
    let inspect = || {
        json_output(
            &root,
            "en",
            &["form-schema", "--form", form, "--format", "json"],
            None,
            true,
        )["result"]
            .clone()
    };
    let schema = inspect();
    form_projection::check(&root, form, &schema);
    assert_eq!(
        schema["useAlwaysPaths"],
        json!({"Object.One":true,"Object.Two":true})
    );
    let apply = |request: &Value, dry_run, success| {
        let mut args = vec!["form-edit", "--input", "-", "--format", "json"];
        if dry_run {
            args.push("--dry-run");
        }
        json_output(
            &root,
            "en",
            &args,
            Some(&json!({"schemaVersion":1,"request":request})),
            success,
        )
    };
    let mut request = json!({"form":form,"snapshot":schema["snapshot"],"operations":[use_always_operation(&schema)]});
    let plan = apply(&request, true, true);
    assert_eq!(fs::read_to_string(&path).unwrap(), original);
    for field in [
        "Object.Missing",
        "Object.One.Nested",
        "Other.One",
        "Object.one",
    ] {
        request["operations"][0]["path"] = json!(field);
        apply(&request, true, false);
    }
    request["operations"][0]["path"] = json!("Object.One");
    let plan_path = root.0.join("reviewed.json");
    fs::write(&plan_path, serde_json::to_vec(&plan).unwrap()).unwrap();
    fs::write(&desc, format!("{owner}\n")).unwrap();
    json_output(
        &root,
        "en",
        &[
            "form-edit",
            "--plan",
            plan_path.to_str().unwrap(),
            "--format",
            "json",
        ],
        None,
        false,
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), original);
    fs::write(&desc, &owner).unwrap();
    json_output(
        &root,
        "en",
        &[
            "form-edit",
            "--plan",
            plan_path.to_str().unwrap(),
            "--format",
            "json",
        ],
        None,
        true,
    );
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        original.replace("</UseAlways>", "<Field>Object.One</Field></UseAlways>")
    );
    let updated = inspect();
    assert_eq!(
        updated["useAlwaysPaths"],
        json!({"Object.One":false,"Object.Two":true})
    );
    request["snapshot"] = updated["snapshot"].clone();
    request["operations"][0]["enabled"] = json!(true);
    apply(&request, false, true);
    assert_eq!(fs::read_to_string(&path).unwrap(), original);
    assert_eq!(fs::read_to_string(&desc).unwrap(), owner);
    let negative = original.replace("Object.RegisterRecords", "~Object.One");
    fs::write(&path, &negative).unwrap();
    let blocked = inspect();
    assert_eq!(blocked["useAlwaysPaths"], json!({"Object.Two":true}));
    request["snapshot"] = blocked["snapshot"].clone();
    apply(&request, true, false);
    assert_eq!(fs::read_to_string(&path).unwrap(), negative);
}

#[test]
fn form_use_always_updates_only_a_declared_document_column() {
    check_form_use_always_column("Document", "document:Sale/form:Card", "2.20");
}

#[test]
fn form_use_always_updates_only_a_declared_catalog_column() {
    check_form_use_always_column("Catalog", "catalog:Goods/form:Card", "2.20");
}

#[test]
fn form_use_always_updates_verified_windows_854_document_column() {
    check_form_use_always_column("Document", "document:Sale/form:Card", "2.22");
}

#[test]
fn form_use_always_updates_verified_windows_854_catalog_column() {
    check_form_use_always_column("Catalog", "catalog:Goods/form:Card", "2.22");
}

fn check_form_use_always_column(kind: &str, form: &str, version: &str) {
    let root = fixture();
    let (desc, path, owner, original) = use_always_versioned_fixture(&root, kind, version);
    let owner = owner.replace("<Form>Card</Form>", &format!(
        "<TabularSection uuid=\"00000000-0000-4000-8000-000000000301\"><Properties><Name>Lines</Name></Properties><ChildObjects>{}</ChildObjects></TabularSection><Form>Card</Form>",
        descriptor_item("Note")
    ));
    fs::write(&desc, &owner).unwrap();
    let field = "Object.Lines.Note";
    let inspect = || {
        json_output(
            &root,
            "ru",
            &["form-schema", "--form", form, "--format", "json"],
            None,
            true,
        )["result"]
            .clone()
    };
    let apply = |schema: &Value, field: &str, enabled, dry_run, success| {
        let mut args = vec!["form-edit", "--input", "-", "--format", "json"];
        if dry_run {
            args.push("--dry-run");
        }
        json_output(
            &root,
            "ru",
            &args,
            Some(&json!({"schemaVersion":1,"request":{
                "form":form,"snapshot":schema["snapshot"],"operations":[{"kind":"setUseAlways","path":field,"enabled":enabled}]
            }})),
            success,
        )
    };
    let schema = inspect();
    assert_eq!(schema["useAlwaysPaths"][field], true);
    for invalid in [
        "Object.Lines",
        "Object.Lines.LineNumber",
        "Object.Lines.note",
        "Object.Lines.Note.More",
        "Object.Missing.Note",
    ] {
        apply(&schema, invalid, false, true, false);
    }
    apply(&schema, field, false, true, true);
    assert_eq!(fs::read_to_string(&path).unwrap(), original);
    apply(&schema, field, false, false, true);
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        original.replace(
            "</UseAlways>",
            "<Field>Object.Lines.Note</Field></UseAlways>"
        )
    );
    let schema = inspect();
    assert_eq!(schema["useAlwaysPaths"][field], false);
    assert_eq!(schema["useAlwaysPaths"]["Object.One"], true);
    apply(&schema, field, true, false, true);
    assert_eq!(fs::read_to_string(&path).unwrap(), original);
    assert_eq!(fs::read_to_string(&desc).unwrap(), owner);
    for parent in ["Object.Lines", "~Object.Lines", "object.lines"] {
        let parent_excluded = original.replace("Object.RegisterRecords", parent);
        fs::write(&path, &parent_excluded).unwrap();
        let blocked = inspect();
        assert!(blocked["useAlwaysPaths"].get(field).is_none());
        apply(&blocked, field, false, true, false);
        assert_eq!(fs::read_to_string(&path).unwrap(), parent_excluded);
    }
    if version == "2.22" {
        fs::write(&path, &original).unwrap();
        let config = root.0.join("eska.toml");
        let wrong_build = fs::read_to_string(&config)
            .unwrap()
            .replace("8.5.4.2072", "8.5.4.2028");
        fs::write(config, wrong_build).unwrap();
        let unsupported = inspect();
        assert!(unsupported.get("useAlwaysPaths").is_none());
        apply(&unsupported, field, false, false, false);
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
    }
}

#[test]
fn form_use_always_uses_positive_inclusion_only_for_verified_automatic_document_lists() {
    check_list_use_always("Document", "Sale", "document:Sale/form:Card", false, "2.20");
}

#[test]
fn form_use_always_uses_positive_inclusion_only_for_verified_automatic_catalog_lists() {
    check_list_use_always("Catalog", "Goods", "catalog:Goods/form:Card", false, "2.20");
}

#[test]
fn form_use_always_uses_exact_manual_catalog_output_alias_only() {
    check_list_use_always("Catalog", "Goods", "catalog:Goods/form:Card", true, "2.20");
}

#[test]
fn form_use_always_uses_exact_manual_document_output_alias_only() {
    check_list_use_always("Document", "Sale", "document:Sale/form:Card", true, "2.20");
}

#[test]
fn form_use_always_uses_verified_windows_854_document_list_profile() {
    check_list_use_always("Document", "Sale", "document:Sale/form:Card", false, "2.22");
}

fn check_list_use_always(kind: &str, name: &str, form: &str, manual: bool, version: &str) {
    let root = fixture();
    let (desc, path, owner, _) = use_always_versioned_fixture(&root, kind, version);
    let original = r#"<Form xmlns="http://v8.1c.ru/8.3/xcf/logform" xmlns:v8="http://v8.1c.ru/8.1/data/core" xmlns:cfg="http://v8.1c.ru/8.1/data/enterprise/current-config" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" version="2.20"><ChildItems><Table id="5" name="Grid"><DataPath>Rows</DataPath></Table></ChildItems><Attributes><Attribute name="Rows" id="1"><Type><v8:Type>cfg:DynamicList</v8:Type></Type><MainAttribute>true</MainAttribute><Settings xsi:type="DynamicList"><ManualQuery>false</ManualQuery><DynamicDataRead>true</DynamicDataRead><MainTable>Document.Sale</MainTable><ListSettings/></Settings></Attribute></Attributes></Form>"#;
    let main_table = format!("{kind}.{name}");
    let original = original
        .replace("Document.Sale", &main_table)
        .replace("2.20", version);
    let inspect = || {
        json_output(
            &root,
            "en",
            &["form-schema", "--form", form, "--format", "json"],
            None,
            true,
        )["result"]
            .clone()
    };
    let apply = |schema: &Value, field: &str, enabled, dry_run, success| {
        let mut args = vec!["form-edit", "--input", "-", "--format", "json"];
        if dry_run {
            args.push("--dry-run");
        }
        json_output(
            &root,
            "en",
            &args,
            Some(&json!({"schemaVersion":1,"request":{
                "form":form,"snapshot":schema["snapshot"],"operations":[{"kind":"setUseAlways","path":field,"enabled":enabled}]
            }})),
            success,
        )
    };
    if manual {
        check_manual_list_use_always(&path, &desc, &owner, &original, &main_table, inspect, apply);
        return;
    }
    fs::write(&path, &original).unwrap();
    let schema = inspect();
    form_projection::check(&root, form, &schema);
    assert!(schema.get("useAlwaysPaths").is_none());
    assert_eq!(
        schema["listUseAlwaysPaths"],
        json!({"Rows.One":false,"Rows.Two":false})
    );
    for invalid in [
        "Rows.one",
        "Rows.Reference",
        "Rows.One.Attribute",
        "Wrong.One",
    ] {
        apply(&schema, invalid, true, true, false);
    }
    apply(&schema, "Rows.One", true, true, true);
    assert_eq!(fs::read_to_string(&path).unwrap(), original);
    apply(&schema, "Rows.One", true, false, true);
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        original.replace(
            "<Settings",
            "<UseAlways><Field>Rows.One</Field></UseAlways><Settings"
        )
    );
    let schema = inspect();
    assert_eq!(
        schema["listUseAlwaysPaths"],
        json!({"Rows.One":true,"Rows.Two":false})
    );
    apply(&schema, "Rows.One", false, false, true);
    assert_eq!(fs::read_to_string(&path).unwrap(), original);
    assert_eq!(fs::read_to_string(&desc).unwrap(), owner);
    for (old, new) in [
        ("<ManualQuery>false", "<ManualQuery>true"),
        (main_table.as_str(), "Document.Other"),
        (main_table.as_str(), "Catalog.Other"),
        ("<DataPath>Rows", "<DataPath>Other"),
        ("<ListSettings/>", "<ListSettings><Unused/></ListSettings>"),
        ("<ListSettings/>", "<ListSettings xsi:nil=\"true\"/>"),
    ] {
        let unsupported = original.replace(old, new);
        fs::write(&path, &unsupported).unwrap();
        let schema = inspect();
        assert!(schema.get("listUseAlwaysPaths").is_none(), "{new}");
        apply(&schema, "Rows.One", true, true, false);
        assert_eq!(fs::read_to_string(&path).unwrap(), unsupported);
    }
}

fn check_manual_list_use_always(
    path: &std::path::Path,
    desc: &std::path::Path,
    owner: &str,
    original: &str,
    main_table: &str,
    inspect: impl Fn() -> Value,
    apply: impl Fn(&Value, &str, bool, bool, bool) -> Value,
) {
    let (family, name) = main_table.split_once('.').unwrap();
    let family = if family == "Catalog" {
        "Справочник"
    } else {
        "Документ"
    };
    let table = format!("{family}.{name}");
    let query = format!(
        "ВЫБРАТЬ Записи.Ссылка КАК Ссылка, Записи.One КАК СкрытоеПолеТовара ИЗ {table} КАК Записи"
    );
    let manual = original
        .replace("<ManualQuery>false", "<ManualQuery>true")
        .replace(
            "<ListSettings/>",
            &format!("<QueryText>{query}</QueryText><ListSettings/>"),
        );
    fs::write(path, &manual).unwrap();
    let schema = inspect();
    let field = "Rows.СкрытоеПолеТовара";
    assert_eq!(schema["listUseAlwaysPaths"], json!({(field):false}));
    for unsupported in [
        "Rows.One",
        "Rows.Two",
        "Rows.Ссылка",
        "Rows.скрытоеПолеТовара",
    ] {
        apply(&schema, unsupported, true, true, false);
    }
    apply(&schema, field, true, true, true);
    assert_eq!(fs::read_to_string(path).unwrap(), manual);
    apply(&schema, field, true, false, true);
    assert_eq!(
        fs::read_to_string(path).unwrap(),
        manual.replace(
            "<Settings",
            "<UseAlways><Field>Rows.СкрытоеПолеТовара</Field></UseAlways><Settings"
        )
    );
    let saved = inspect();
    assert_eq!(saved["listUseAlwaysPaths"], json!({(field):true}));
    apply(&saved, field, false, false, true);
    assert_eq!(fs::read_to_string(path).unwrap(), manual);
    assert_eq!(fs::read_to_string(desc).unwrap(), owner);
    let changed = manual.replace("Записи.One", "Записи.Two");
    fs::write(path, &changed).unwrap();
    let schema = inspect();
    assert_eq!(schema["listUseAlwaysPaths"], json!({(field):false}));
    let prior = schema;
    fs::write(path, &manual).unwrap();
    apply(&prior, field, true, false, false);
    assert_eq!(fs::read_to_string(path).unwrap(), manual);
    check_manual_list_default_settings(path, &manual, field, &inspect, &apply);
    for candidate in [
        format!("{query}; ВЫБРАТЬ 1"),
        query.replace("Записи.One", "Записи.One + 1"),
        query.replace("КАК Ссылка,", "КАК скрытоеполетовара,"),
        query.replace(&table, &format!("{family}.Other")),
        query.replace("Записи.One", "Другие.One"),
    ] {
        let input = manual.replace(&query, &candidate);
        fs::write(path, &input).unwrap();
        let schema = inspect();
        assert!(schema.get("listUseAlwaysPaths").is_none(), "{candidate}");
        apply(&schema, field, true, true, false);
        assert_eq!(fs::read_to_string(path).unwrap(), input);
    }
}

fn check_manual_list_default_settings(
    path: &std::path::Path,
    manual: &str,
    field: &str,
    inspect: impl Fn() -> Value,
    apply: impl Fn(&Value, &str, bool, bool, bool) -> Value,
) {
    use std::fmt::Write as _;

    let dcs = "http://v8.1c.ru/8.1/data-composition-system/settings";
    let mut default_settings = format!(r#"<ListSettings xmlns:dcs="{dcs}">"#);
    for (index, name) in ["filter", "order", "conditionalAppearance"]
        .into_iter()
        .enumerate()
    {
        write!(default_settings,
            "<dcs:{name}><dcs:viewMode>Normal</dcs:viewMode><dcs:userSettingID>00000000-0000-0000-0000-00000000000{index}</dcs:userSettingID></dcs:{name}>"
        ).unwrap();
    }
    default_settings.push_str("<dcs:itemsViewMode>Normal</dcs:itemsViewMode><dcs:itemsUserSettingID>00000000-0000-0000-0000-000000000003</dcs:itemsUserSettingID></ListSettings>");
    let configured = manual.replace("<ListSettings/>", &default_settings);
    fs::write(path, &configured).unwrap();
    let schema = inspect();
    assert_eq!(schema["listUseAlwaysPaths"], json!({(field):false}));
    apply(&schema, field, true, true, true);
    assert_eq!(fs::read_to_string(path).unwrap(), configured);
    apply(&schema, field, true, false, true);
    assert_eq!(
        fs::read_to_string(path).unwrap(),
        configured.replace(
            "<Settings",
            "<UseAlways><Field>Rows.СкрытоеПолеТовара</Field></UseAlways><Settings"
        )
    );
    apply(&inspect(), field, false, false, true);
    assert_eq!(fs::read_to_string(path).unwrap(), configured);
    let prior = inspect();
    let changed_settings = configured.replace("000000000003", "000000000004");
    fs::write(path, &changed_settings).unwrap();
    apply(&prior, field, true, false, false);
    assert_eq!(fs::read_to_string(path).unwrap(), changed_settings);
    for settings in [
        default_settings.replace("Normal", "QuickAccess"),
        default_settings.replace("<dcs:order>", "<dcs:order><dcs:item/>"),
        default_settings.replace(dcs, "urn:unknown"),
        default_settings.replace("000000000003", "000000000000"),
        default_settings.replace("000000000003", "00000000000Z"),
    ] {
        let input = manual.replace("<ListSettings/>", &settings);
        fs::write(path, &input).unwrap();
        let schema = inspect();
        assert!(schema.get("listUseAlwaysPaths").is_none(), "{settings}");
        apply(&schema, field, true, true, false);
        assert_eq!(fs::read_to_string(path).unwrap(), input);
    }
}

fn use_always_versioned_fixture(
    root: &TestDir,
    kind: &str,
    version: &str,
) -> (std::path::PathBuf, std::path::PathBuf, String, String) {
    let (desc, path, owner, original) = use_always_fixture_for_kind(root, kind);
    if version == "2.20" {
        return (desc, path, owner, original);
    }
    let owner = owner.replace("2.20", version);
    let original = original.replace("2.20", version);
    fs::write(&desc, &owner).unwrap();
    fs::write(&path, &original).unwrap();
    fs::write(
        root.0.join("eska.toml"),
        "[project]\ntype='configuration'\nsource='src'\n[build]\nplatform_version='8.5.4.2072'\n",
    )
    .unwrap();
    (desc, path, owner, original)
}

fn use_always_fixture_for_kind(
    root: &TestDir,
    kind: &str,
) -> (std::path::PathBuf, std::path::PathBuf, String, String) {
    let source = root.0.join("src");
    let (folder, name) = if kind == "Catalog" {
        ("Catalogs", "Goods")
    } else {
        ("Documents", "Sale")
    };
    let desc = source.join(folder).join(format!("{name}.xml"));
    let owner = descriptor(
        kind,
        name,
        2,
        "",
        &format!(
            "{}{}<Form>Card</Form>",
            descriptor_item("One"),
            descriptor_item("Two")
        ),
    );
    fs::write(&desc, &owner).unwrap();
    let form_dir = source.join(folder).join(name).join("Forms");
    let path = form_dir.join("Card/Ext/Form.xml");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(
        form_dir.join("Card.xml"),
        descriptor("Form", "Card", 99, "<FormType>Managed</FormType>", ""),
    )
    .unwrap();
    let original = r#"<Form xmlns="http://v8.1c.ru/8.3/xcf/logform" xmlns:v8="http://v8.1c.ru/8.1/data/core" xmlns:cfg="http://v8.1c.ru/8.1/data/enterprise/current-config" version="2.20"><Attributes><Attribute name="Object" id="1"><Type><v8:Type>cfg:DocumentObject.Sale</v8:Type></Type><MainAttribute>true</MainAttribute><UseAlways><Field>Object.RegisterRecords</Field></UseAlways></Attribute></Attributes></Form>"#;
    let original = original.replace("DocumentObject.Sale", &format!("{kind}Object.{name}"));
    fs::write(&path, &original).unwrap();
    (desc, path, owner, original)
}

fn descriptor_item(name: &str) -> String {
    let last = if name == "One" { 101 } else { 102 };
    format!(
        r#"<Attribute uuid="00000000-0000-4000-8000-{last:012}"><Properties><Name>{name}</Name></Properties></Attribute>"#
    )
}

#[test]
fn form_property_contract_rejects_opaque_edits_and_preserves_their_bytes() {
    const XML: &str = include_str!("../fixtures/form-properties.xml");
    let root = fixture();
    let (_, path, _, _) = use_always_fixture_for_kind(&root, "Document");
    fs::write(&path, XML).unwrap();
    let form = "document:Sale/form:Card";
    let args = ["form-schema", "--form", form, "--format", "json"];
    let schema = json_output(&root, "en", &args, None, true);
    assert_eq!(schema, json_output(&root, "ru", &args, None, true));
    let schema = &schema["result"];
    form_projection::check(&root, form, schema);
    let table = &schema["nodes"][1];
    assert_eq!(table["kind"], "Table");
    let fields = table["properties"].as_array().unwrap();
    assert_eq!(fields.len(), 6);
    let request = |operation: Value| {
        json!({"schemaVersion":1,"request":{
            "form":form,"snapshot":schema["snapshot"],"operations":[operation]
        }})
    };
    let args = [
        "form-edit",
        "--input",
        "-",
        "--no-input",
        "--dry-run",
        "--format",
        "json",
    ];
    for field in &fields[..5] {
        assert_eq!(field["writable"], false);
        assert_eq!(field["reason"], "unverified_property");
        let key = &field["property"]["key"];
        for op in [
            json!({"kind":"setProperty","target":table["target"],
                "property":{"key":key,"qualifiers":field["property"]["qualifiers"],"value":{"Text":"arbitrary"}}}),
            json!({"kind":"removeProperty","target":table["target"],"key":key}),
        ] {
            let input = request(op);
            for locale in ["ru", "en"] {
                let result = output(&root, locale, &args, Some(&input));
                assert_eq!(result.status.code(), Some(1));
                assert_eq!(result.stderr, [] as [u8; 0]);
                let error: Value = serde_json::from_slice(&result.stdout).unwrap();
                assert_eq!(
                    error,
                    json!({"schema_version":1,"error":{"kind":"form_invalid",
                    "details":{"field":"property","reason":"unverified_property"}}})
                );
            }
        }
    }
    assert_eq!(fields[5]["writable"], true);
    assert!(fields[5].get("reason").is_none());
    let mut visible = fields[5]["property"].clone();
    visible["value"]["Text"] = json!("false");
    let input = request(json!({"kind":"setProperty","target":table["target"],"property":visible}));
    let plan = json_output(&root, "ru", &args, Some(&input), true);
    assert_eq!(plan["result"]["changed"], true);
    assert_eq!(fs::read_to_string(&path).unwrap(), XML);
    json_output(
        &root,
        "en",
        &["form-edit", "--plan", "-", "--no-input", "--format", "json"],
        Some(&plan),
        true,
    );
    assert_eq!(
        fs::read_to_string(path).unwrap(),
        XML.replace("<Visible>true", "<Visible>false")
    );
}

#[test]
fn form_use_always_defaults_on_first_binding_only() {
    for (kind, form, version) in [
        ("Document", "document:Sale/form:Card", "2.20"),
        ("Document", "document:Sale/form:Card", "2.22"),
        ("Catalog", "catalog:Goods/form:Card", "2.20"),
        ("Catalog", "catalog:Goods/form:Card", "2.22"),
    ] {
        check_use_always_default(kind, form, version);
    }
}

fn check_use_always_default(kind: &str, form: &str, version: &str) {
    let root = fixture();
    let (desc, path, owner, original) = use_always_versioned_fixture(&root, kind, version);
    let inspect = || {
        json_output(
            &root,
            "en",
            &["form-schema", "--form", form, "--format", "json"],
            None,
            true,
        )["result"]
            .clone()
    };
    let run = |snapshot: &Value, operations: Value, args: &[&str]| {
        json_output(
            &root,
            "en",
            args,
            Some(
                &json!({"schemaVersion":1,"request":{"form":form,"snapshot":snapshot,"operations":operations}}),
            ),
            true,
        )
    };
    let add = |name: &str, path: &str| {
        json!({
            "kind":"addElement","parent":{"kind":"root"},"element":{"kind":"InputField","name":name,
            "properties":[{"key":{"namespace":"http://v8.1c.ru/8.3/xcf/logform","name":"DataPath"},"qualifiers":[],"value":{"Text":path}}]}
        })
    };
    let on = ["form-edit", "--input", "-", "--format", "json"];
    let preview = ["form-edit", "--input", "-", "--format", "json", "--dry-run"];
    run(
        &inspect()["snapshot"],
        json!([add("First", "Object.One")]),
        &preview,
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), original);
    run(
        &inspect()["snapshot"],
        json!([add("First", "Object.One")]),
        &on,
    );
    let changed = fs::read_to_string(&path).unwrap();
    assert!(changed.contains("<DataPath>Object.One</DataPath>"));
    assert!(changed.contains("<Field>Object.RegisterRecords</Field>"));
    assert!(!changed.contains("<Field>Object.One</Field>"));
    assert_eq!(
        inspect()["useAlwaysPaths"],
        json!({"Object.One":true,"Object.Two":true})
    );

    run(
        &inspect()["snapshot"],
        json!([{"kind":"setUseAlways","path":"Object.One","enabled":false}]),
        &on,
    );
    run(
        &inspect()["snapshot"],
        json!([add("Second", "Object.One"),add("Third", "Object.Two"),
        {"kind":"setUseAlways","path":"Object.Two","enabled":false}]),
        &on,
    );
    let changed = fs::read_to_string(&path).unwrap();
    assert_eq!(
        changed.matches("<DataPath>Object.One</DataPath>").count(),
        2
    );
    assert!(changed.contains("<DataPath>Object.Two</DataPath>"));
    assert!(changed.contains("<Field>Object.One</Field>"));
    assert!(changed.contains("<Field>Object.Two</Field>"));
    assert_eq!(fs::read_to_string(&desc).unwrap(), owner);
}

const NAMED_DIMENSION_ARGS: &[&str] = &[
    "add",
    "dimension",
    "--owner",
    "information-register:Codes",
    "--name",
    "Buyer",
    "--type",
    "reference",
    "--reference",
    "defined-type:SharedReference",
    "--dry-run",
    "--no-input",
    "--format",
    "json",
];
const DIMENSION_SCHEMA_ARGS: &[&str] = &[
    "create-schema",
    "--owner",
    "information-register:Codes",
    "--kind",
    "dimension",
];

#[test]
fn independent_dimensions_offer_direct_reference_families_without_named_types() {
    independent_fields_offer_direct_reference_families("dimension");
}

#[test]
fn independent_attributes_offer_direct_reference_families_without_named_types() {
    independent_fields_offer_direct_reference_families("attribute");
}

fn independent_fields_offer_direct_reference_families(kind: &str) {
    let root = fixture();
    declare_enum(&root);
    declare_exchange_account_types(&root);
    let dimension = "<Dimension uuid='00000000-0000-4000-8000-000000000009'><Properties><Name>Code</Name></Properties></Dimension>";
    let owner = declare_codes_register(&root, dimension);
    let before = fs::read_to_string(&owner).unwrap();
    let schema = json_output(
        &root,
        "en",
        &[
            "create-schema",
            "--owner",
            "information-register:Codes",
            "--kind",
            kind,
        ],
        None,
        true,
    );
    assert_eq!(schema["result"]["writable"], true);
    assert_eq!(
        schema["result"]["capabilities"]["primitiveTypes"]
            .as_array()
            .unwrap()
            .len(),
        if kind == "dimension" { 5 } else { 6 }
    );
    let refs = schema["result"]["references"].as_array().unwrap();
    assert!(refs.iter().all(|item| matches!(
        item["kind"].as_str(),
        Some("Catalog" | "Document" | "Enum" | "ExchangePlan" | "ChartOfAccounts")
    )));
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    for (id, marker, path) in [
        ("catalog:Goods", "CatalogRef.Goods", "Catalogs/Goods.xml"),
        ("document:Sale", "DocumentRef.Sale", "Documents/Sale.xml"),
        ("enum:Status", "EnumRef.Status", "Enums/Status.xml"),
        (
            "chart-of-accounts:Accounts",
            "ChartOfAccountsRef.Accounts",
            "ChartsOfAccounts/Accounts.xml",
        ),
        (
            "exchange-plan:Exchange0",
            "ExchangePlanRef.Exchange0",
            "ExchangePlans/Exchange0.xml",
        ),
    ] {
        fs::write(&owner, &before).unwrap();
        assert!(refs.iter().any(|item| item["object"] == id));
        let mut args = direct_resource_args(&["--type", "reference", "--reference", id]);
        args[1] = kind;
        let plan = json_output(&root, "en", &args, None, true);
        assert!(plan["result"]["prepared"]["referenceSnapshots"][id].is_string());
        let target = root.0.join("src").join(path);
        let original = fs::read_to_string(&target).unwrap();
        for changed in [
            original.replace("2.20", "2.22"),
            original.replace(
                "</Properties>",
                "<ObjectBelonging>Adopted</ObjectBelonging></Properties>",
            ),
        ] {
            fs::write(&target, changed).unwrap();
            json_output(&root, "en", &args, None, false);
            json_output(&root, "en", &apply, Some(&plan), false);
            assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        }
        fs::write(&target, original).unwrap();
        json_output(&root, "en", &apply, Some(&plan), true);
        let after = fs::read_to_string(&owner).unwrap();
        assert!(
            after.contains(dimension)
                && after.contains(&format!("<v8:Type>cfg:{marker}</v8:Type>"))
        );
        assert!(!after.contains("TypeSet"));
        assert!(after.contains("<Indexing>DontIndex</Indexing>"));
        if kind == "dimension" {
            assert!(after.contains("<MainFilter>true</MainFilter>"));
        }
    }
}

#[test]
fn xml_220_independent_mixed_catalog_document_dimensions_and_resources() {
    let root = fixture();
    let refs = declare_reference_members(&root, 12);
    let owner = declare_codes_register(&root, DIRECT_RESOURCE_DIMENSION);
    let before = periodic_attribute_xml(
        &fs::read_to_string(&owner).unwrap(),
        "Independent",
        "Nonperiodical",
        [false; 3],
    );
    fs::write(&owner, &before).unwrap();
    let cats: Vec<_> = refs
        .iter()
        .filter(|(_, id, _)| id.starts_with("catalog:"))
        .collect();
    let docs: Vec<_> = refs
        .iter()
        .filter(|(_, id, _)| id.starts_with("document:"))
        .collect();
    for kind in ["dimension", "resource"] {
        let query = [
            "create-schema",
            "--owner",
            "information-register:Codes",
            "--kind",
            kind,
        ];
        let schema = json_output(&root, "en", &query, None, true);
        assert_eq!(
            schema["result"]["capabilities"]["mixedReferenceCombinations"],
            json!([{"kinds":["Catalog","Document"],"minMembers":2,"maxMembers":5,"caption":{"ru-RU":"Справочники и документы","en-US":"Catalogs and documents"}}])
        );
        let mut request = json!({"schemaVersion":1,"request":{"owner":"information-register:Codes","snapshot":schema["result"]["snapshot"],"kind":kind,"name":"MixedField","types":[]}});
        let preview = [
            "add",
            "--input",
            "-",
            "--dry-run",
            "--no-input",
            "--format",
            "json",
        ];
        let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
        for count in 2..=5 {
            for nc in 1..count {
                let members: Vec<_> = cats[..nc]
                    .iter()
                    .chain(&docs[..count - nc])
                    .copied()
                    .collect();
                request["request"]["types"] = json!(
                    members
                        .iter()
                        .map(|(_, id, _)| json!({"kind":"reference","object":id}))
                        .collect::<Vec<_>>()
                );
                let plan = json_output(&root, "en", &preview, Some(&request), true);
                let fragment = plan["result"]["changes"][0]["replacement"]
                    .as_str()
                    .unwrap();
                assert_eq!(fragment.matches("<v8:Type>").count(), count);
                assert!(
                    fragment.contains("<FillValue xsi:nil=\"true\"/>")
                        && fragment.contains("<FillChecking>DontCheck</FillChecking>")
                        && fragment.contains("<Indexing>DontIndex</Indexing>")
                        && !fragment.contains("TypeSet")
                );
                assert_eq!(
                    plan["result"]["prepared"]["referenceSnapshots"]
                        .as_object()
                        .unwrap()
                        .len(),
                    count
                );
                assert_eq!(fs::read_to_string(&owner).unwrap(), before);
                let last = &members[count - 1].2;
                let xml = fs::read_to_string(last).unwrap();
                fs::write(last, format!("{xml}<!-- stale -->")).unwrap();
                json_output(&root, "en", &apply, Some(&plan), false);
                fs::write(
                    last,
                    xml.replace(
                        "</Document>",
                        "<ObjectBelonging>Adopted</ObjectBelonging></Document>",
                    ),
                )
                .unwrap();
                json_output(&root, "en", &preview, Some(&request), false);
                json_output(&root, "en", &apply, Some(&plan), false);
                assert_eq!(fs::read_to_string(&owner).unwrap(), before);
                fs::write(last, xml).unwrap();
                json_output(&root, "en", &apply, Some(&plan), true);
                assert!(fs::read_to_string(&owner).unwrap().contains(fragment));
                fs::write(&owner, &before).unwrap();
            }
        }
        reject_independent_mixed_catalog_document_shapes(
            &root, &owner, &before, &request, &refs, kind,
        );
        fs::write(&owner, &before).unwrap();
    }
}

fn reject_independent_mixed_catalog_document_shapes(
    root: &TestDir,
    owner: &std::path::Path,
    before: &str,
    request: &Value,
    refs: &[(String, String, std::path::PathBuf)],
    kind: &str,
) {
    let cats: Vec<_> = refs
        .iter()
        .filter(|(_, id, _)| id.starts_with("catalog:"))
        .map(|(_, id, _)| json!({"kind":"reference","object":id}))
        .collect();
    let docs: Vec<_> = refs
        .iter()
        .filter(|(_, id, _)| id.starts_with("document:"))
        .map(|(_, id, _)| json!({"kind":"reference","object":id}))
        .collect();
    let mut req = request.clone();
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    for invalid in [
        json!([cats[0], cats[1], cats[2], docs[0], docs[1], docs[2]]),
        json!([cats[0], cats[0], docs[0]]),
        json!([cats[0],docs[0],{"kind":"boolean"}]),
    ] {
        req["request"]["types"] = invalid;
        json_output(root, "en", &preview, Some(&req), false);
        assert_eq!(fs::read_to_string(owner).unwrap(), before);
    }
    req["request"]["types"] = json!([cats[0], docs[0]]);
    for changed in [
        before.replace("MainFilterOnPeriod>false", "MainFilterOnPeriod>true"),
        before.replace(
            "EnableTotalsSliceFirst>false",
            "EnableTotalsSliceFirst>true",
        ),
        before.replace("EnableTotalsSliceLast>false", "EnableTotalsSliceLast>true"),
        before.replace(">Nonperiodical<", ">Second<"),
        before.replace(">Independent<", ">RecorderSubordinate<"),
        before.replace(
            "</InformationRegister>",
            "<ObjectBelonging>Adopted</ObjectBelonging></InformationRegister>",
        ),
    ] {
        fs::write(owner, &changed).unwrap();
        let schema = json_output(
            root,
            "en",
            &[
                "create-schema",
                "--owner",
                "information-register:Codes",
                "--kind",
                kind,
            ],
            None,
            true,
        );
        assert!(
            schema["result"]["capabilities"]
                .get("mixedReferenceCombinations")
                .and_then(Value::as_array)
                .is_none_or(|groups| groups
                    .iter()
                    .all(|g| g["kinds"] != json!(["Catalog", "Document"])))
        );
        req["request"]["snapshot"] = schema["result"]["snapshot"].clone();
        json_output(root, "en", &preview, Some(&req), false);
        assert_eq!(fs::read_to_string(owner).unwrap(), changed);
    }
}

#[test]
fn xml_220_large_catalog_dimension_exact_bounds_and_last_snapshot() {
    let root = fixture();
    let refs = declare_reference_members(&root, 16);
    let cats: Vec<_> = refs
        .iter()
        .filter(|(_, id, _)| id.starts_with("catalog:"))
        .collect();
    let owner = declare_codes_register(&root, DIRECT_RESOURCE_DIMENSION);
    let before = periodic_attribute_xml(
        &fs::read_to_string(&owner).unwrap(),
        "Independent",
        "Nonperiodical",
        [false; 3],
    );
    fs::write(&owner, &before).unwrap();
    let query = [
        "create-schema",
        "--owner",
        "information-register:Codes",
        "--kind",
        "dimension",
    ];
    let schema = json_output(&root, "en", &query, None, true);
    let groups = schema["result"]["capabilities"]["sameFamilyReferenceCombinations"]
        .as_array()
        .unwrap();
    assert!(
        groups
            .iter()
            .any(|g| g["kind"] == "Catalog" && g["maxMembers"] == 6)
    );
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    let mut req = json!({"schemaVersion":1,"request":{"owner":"information-register:Codes","snapshot":schema["result"]["snapshot"],"kind":"dimension","name":"CatalogKey","types":[]}});
    for count in [5, 6] {
        req["request"]["types"] = json!(
            cats[..count]
                .iter()
                .map(|(_, id, _)| json!({"kind":"reference","object":id}))
                .collect::<Vec<_>>()
        );
        let plan = json_output(&root, "en", &preview, Some(&req), true);
        let fragment = plan["result"]["changes"][0]["replacement"]
            .as_str()
            .unwrap();
        assert_eq!(fragment.matches("<v8:Type>").count(), count);
        assert!(
            fragment.contains("<FillValue xsi:nil=\"true\"/>")
                && fragment.contains("<FillChecking>DontCheck</FillChecking>")
                && fragment.contains("<Indexing>DontIndex</Indexing>")
                && !fragment.contains("TypeSet")
        );
        assert_eq!(
            plan["result"]["prepared"]["referenceSnapshots"]
                .as_object()
                .unwrap()
                .len(),
            count
        );
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        let last = &cats[count - 1].2;
        let original = fs::read_to_string(last).unwrap();
        fs::write(last, format!("{original}<!-- stale -->")).unwrap();
        json_output(&root, "en", &apply, Some(&plan), false);
        fs::write(
            last,
            original.replace(
                "</Catalog>",
                "<ObjectBelonging>Adopted</ObjectBelonging></Catalog>",
            ),
        )
        .unwrap();
        json_output(&root, "en", &preview, Some(&req), false);
        json_output(&root, "en", &apply, Some(&plan), false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        fs::write(last, original).unwrap();
        json_output(&root, "en", &apply, Some(&plan), true);
        assert!(fs::read_to_string(&owner).unwrap().contains(fragment));
        fs::write(&owner, &before).unwrap();
    }
    reject_large_catalog_dimension_shapes(&root, &owner, &before, &req, &cats);
}

fn reject_large_catalog_dimension_shapes(
    root: &TestDir,
    owner: &std::path::Path,
    before: &str,
    request: &Value,
    cats: &[&(String, String, std::path::PathBuf)],
) {
    let types: Vec<_> = cats[..7]
        .iter()
        .map(|(_, id, _)| json!({"kind":"reference","object":id}))
        .collect();
    let mut req = request.clone();
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let mut duplicate = types[..6].to_vec();
    duplicate[5] = duplicate[0].clone();
    let mut mixed = types[..6].to_vec();
    mixed[5] = json!({"kind":"reference","object":"document:Sale"});
    for invalid in [json!(types), json!(duplicate), json!(mixed)] {
        req["request"]["types"] = invalid;
        json_output(root, "en", &preview, Some(&req), false);
        assert_eq!(fs::read_to_string(owner).unwrap(), before);
    }
    req["request"]["types"] = json!(types[..6]);
    for changed in [
        before.replace("MainFilterOnPeriod>false", "MainFilterOnPeriod>true"),
        before.replace(
            "EnableTotalsSliceFirst>false",
            "EnableTotalsSliceFirst>true",
        ),
        before.replace("EnableTotalsSliceLast>false", "EnableTotalsSliceLast>true"),
        before.replace(">Nonperiodical<", ">Second<"),
        before.replace(">Independent<", ">RecorderSubordinate<"),
        before.replace(
            "</InformationRegister>",
            "<ObjectBelonging>Adopted</ObjectBelonging></InformationRegister>",
        ),
    ] {
        fs::write(owner, &changed).unwrap();
        let schema = json_output(
            root,
            "en",
            &[
                "create-schema",
                "--owner",
                "information-register:Codes",
                "--kind",
                "dimension",
            ],
            None,
            true,
        );
        assert!(
            schema["result"]["capabilities"]
                .get("sameFamilyReferenceCombinations")
                .and_then(Value::as_array)
                .is_none_or(|groups| groups
                    .iter()
                    .all(|g| g["kind"] != "Catalog" || g["maxMembers"].as_u64().unwrap() <= 4))
        );
        req["request"]["snapshot"] = schema["result"]["snapshot"].clone();
        json_output(root, "en", &preview, Some(&req), false);
        assert_eq!(fs::read_to_string(owner).unwrap(), changed);
    }
}

#[test]
fn xml_220_large_document_dimension_exact_bounds_and_last_snapshot() {
    let root = fixture();
    let members = declare_reference_members(&root, 288);
    let docs: Vec<_> = members
        .iter()
        .filter(|(_, id, _)| id.starts_with("document:"))
        .collect();
    let owner = declare_codes_register(&root, DIRECT_RESOURCE_DIMENSION);
    let before = periodic_attribute_xml(
        &fs::read_to_string(&owner).unwrap(),
        "Independent",
        "Nonperiodical",
        [false; 3],
    );
    fs::write(&owner, &before).unwrap();
    let query = [
        "create-schema",
        "--owner",
        "information-register:Codes",
        "--kind",
        "dimension",
    ];
    let schema = json_output(&root, "en", &query, None, true);
    let limits = &schema["result"]["capabilities"]["sameFamilyReferenceCombinations"];
    for group in limits.as_array().unwrap() {
        assert_eq!(
            group["maxMembers"],
            match group["kind"].as_str().unwrap() {
                "Document" => 143,
                "Catalog" => 6,
                _ => 4,
            }
        );
    }
    let mut request = json!({"schemaVersion":1,"request":{"owner":"information-register:Codes","snapshot":schema["result"]["snapshot"],"kind":"dimension","name":"LargeKey","types":[]}});
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    for count in [5, 64, 143] {
        request["request"]["types"] = json!(
            docs[..count]
                .iter()
                .map(|(_, id, _)| json!({"kind":"reference","object":id}))
                .collect::<Vec<_>>()
        );
        let plan = json_output(&root, "en", &preview, Some(&request), true);
        let snapshots = plan["result"]["prepared"]["referenceSnapshots"]
            .as_object()
            .unwrap();
        assert_eq!(snapshots.len(), count);
        let fragment = plan["result"]["changes"][0]["replacement"]
            .as_str()
            .unwrap();
        assert_eq!(fragment.matches("<v8:Type>").count(), count);
        assert!(
            fragment.contains("<FillChecking>DontCheck</FillChecking>")
                && fragment.contains("<Indexing>DontIndex</Indexing>")
        );
        let last = &docs[count - 1].2;
        let src = fs::read_to_string(last).unwrap();
        fs::write(last, format!("{src}<!-- stale -->")).unwrap();
        json_output(&root, "en", &apply, Some(&plan), false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        let adopted = src.replace(
            "</Document>",
            "<ObjectBelonging>Adopted</ObjectBelonging></Document>",
        );
        if adopted != src {
            fs::write(last, &adopted).unwrap();
            json_output(&root, "en", &preview, Some(&request), false);
            json_output(&root, "en", &apply, Some(&plan), false);
            assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        }
        fs::write(last, src).unwrap();
        json_output(&root, "en", &apply, Some(&plan), true);
        assert!(fs::read_to_string(&owner).unwrap().contains(fragment));
        fs::write(&owner, &before).unwrap();
    }
    reject_large_document_dimension_shapes(&root, &owner, &before, &request, &members);
}

fn reject_large_document_dimension_shapes(
    root: &TestDir,
    owner: &std::path::Path,
    before: &str,
    request: &Value,
    members: &[(String, String, std::path::PathBuf)],
) {
    let mut req = request.clone();
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let docs: Vec<_> = members
        .iter()
        .filter(|(_, id, _)| id.starts_with("document:"))
        .map(|(_, id, _)| json!({"kind":"reference","object":id}))
        .collect();
    let cats: Vec<_> = members
        .iter()
        .filter(|(_, id, _)| id.starts_with("catalog:"))
        .take(7)
        .map(|(_, id, _)| json!({"kind":"reference","object":id}))
        .collect();
    let mut duplicate = docs[..5].to_vec();
    duplicate[4] = duplicate[0].clone();
    let mut mixed = docs[..6].to_vec();
    mixed[5] = cats[0].clone();
    for types in [docs.clone(), cats, duplicate, mixed] {
        req["request"]["types"] = json!(types);
        json_output(root, "en", &preview, Some(&req), false);
        assert_eq!(fs::read_to_string(owner).unwrap(), before);
    }
    // The recorder profile now supports up to 32, not the 143-member independent shape.
    req["request"]["types"] = json!(docs[..143]);
    for changed in [
        before.replace("MainFilterOnPeriod>false", "MainFilterOnPeriod>true"),
        before.replace(
            "EnableTotalsSliceFirst>false",
            "EnableTotalsSliceFirst>true",
        ),
        before.replace(">Nonperiodical<", ">Day<"),
        before.replace(">Independent<", ">RecorderSubordinate<"),
        before.replace(
            "</InformationRegister>",
            "<ObjectBelonging>Adopted</ObjectBelonging></InformationRegister>",
        ),
    ] {
        fs::write(owner, &changed).unwrap();
        let schema = json_output(
            root,
            "en",
            &[
                "create-schema",
                "--owner",
                "information-register:Codes",
                "--kind",
                "dimension",
            ],
            None,
            true,
        );
        assert!(
            !schema["result"]["capabilities"]["sameFamilyReferenceCombinations"]
                .as_array()
                .is_some_and(|groups| groups.iter().any(|g| g["maxMembers"] == 143))
        );
        req["request"]["snapshot"] = schema["result"]["snapshot"].clone();
        json_output(root, "en", &preview, Some(&req), false);
        assert_eq!(fs::read_to_string(owner).unwrap(), changed);
    }
    fs::write(owner, before).unwrap();
}

#[test]
fn direct_dimension_composites_are_homogeneous_bounded_and_snapshot_each_target() {
    direct_field_composites("dimension");
}

fn declare_large_enum_resource_members(root: &TestDir) -> Vec<(String, std::path::PathBuf)> {
    use std::fmt::Write as _;
    let source = root.0.join("src");
    let config = source.join("Configuration.xml");
    fs::create_dir_all(source.join("Enums")).unwrap();
    let mut declarations = String::new();
    let mut members = Vec::new();
    for i in 0..22 {
        let name = format!("LargeEnum{i:02}");
        write!(declarations, "<Enum>{name}</Enum>").unwrap();
        let file = source.join(format!("Enums/{name}.xml"));
        fs::write(
            &file,
            descriptor("Enum", &name, 1, "", "").replace(
                "11111111-1111-4111-8111-000000000001",
                &format!("11111111-1111-4111-8111-{:012}", 2000 + i),
            ),
        )
        .unwrap();
        members.push((format!("enum:{name}"), file));
    }
    let original = fs::read_to_string(&config).unwrap();
    fs::write(
        config,
        original.replace("</ChildObjects>", &format!("{declarations}</ChildObjects>")),
    )
    .unwrap();
    members
}

#[test]
fn xml_220_large_enum_resource_exact_bounds_and_last_snapshot() {
    let root = fixture();
    let members = declare_large_enum_resource_members(&root);
    let owner = declare_codes_register(&root, DIRECT_RESOURCE_DIMENSION);
    let before = periodic_attribute_xml(
        &fs::read_to_string(&owner).unwrap(),
        "Independent",
        "Nonperiodical",
        [false; 3],
    );
    fs::write(&owner, &before).unwrap();
    let query = [
        "create-schema",
        "--owner",
        "information-register:Codes",
        "--kind",
        "resource",
    ];
    let schema = json_output(&root, "en", &query, None, true);
    let groups = schema["result"]["capabilities"]["sameFamilyReferenceCombinations"]
        .as_array()
        .unwrap();
    assert_eq!(groups.len(), 3);
    for group in groups {
        assert_eq!(
            group["maxMembers"],
            if group["kind"] == "Enum" { 21 } else { 4 }
        );
    }
    let mut req = json!({"schemaVersion":1,"request":{"owner":"information-register:Codes","snapshot":schema["result"]["snapshot"],"kind":"resource","name":"LargeEnum","types":[]}});
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    for count in [5, 12, 21] {
        req["request"]["types"] = json!(
            members[..count]
                .iter()
                .map(|(id, _)| json!({"kind":"reference","object":id}))
                .collect::<Vec<_>>()
        );
        let plan = json_output(&root, "en", &preview, Some(&req), true);
        let prepared = &plan["result"]["prepared"];
        assert_eq!(
            prepared["referenceSnapshots"].as_object().unwrap().len(),
            count
        );
        let fragment = plan["result"]["changes"][0]["replacement"]
            .as_str()
            .unwrap();
        assert_eq!(fragment.matches("<v8:Type>").count(), count);
        assert!(
            fragment.contains("<FillChecking>DontCheck</FillChecking>")
                && fragment.contains("<Indexing>DontIndex</Indexing>")
                && !fragment.contains("TypeSet")
        );
        let last = &members[count - 1].1;
        let old = fs::read_to_string(last).unwrap();
        fs::write(
            last,
            old.replace(
                "</Enum>",
                "<ObjectBelonging>Adopted</ObjectBelonging></Enum>",
            ),
        )
        .unwrap();
        json_output(&root, "en", &preview, Some(&req), false);
        json_output(&root, "en", &apply, Some(&plan), false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        fs::write(last, old).unwrap();
        json_output(&root, "en", &apply, Some(&plan), true);
        assert!(fs::read_to_string(&owner).unwrap().contains(fragment));
        fs::write(&owner, &before).unwrap();
    }
    reject_large_enum_resource_shapes(&root, &owner, &before, &req, &members);
}

fn reject_large_enum_resource_shapes(
    root: &TestDir,
    owner: &std::path::Path,
    before: &str,
    request: &Value,
    members: &[(String, std::path::PathBuf)],
) {
    let types: Vec<_> = members
        .iter()
        .map(|(id, _)| json!({"kind":"reference","object":id}))
        .collect();
    let mut req = request.clone();
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let mut mixed = types[..5].to_vec();
    mixed[0] = json!({"kind":"reference","object":"catalog:Goods"});
    let mut duplicate = types[..5].to_vec();
    duplicate[1] = duplicate[0].clone();
    for value in [types.clone(), mixed, duplicate] {
        req["request"]["types"] = json!(value);
        json_output(root, "en", &preview, Some(&req), false);
        assert_eq!(fs::read_to_string(owner).unwrap(), before);
    }
    req["request"]["types"] = json!(types[..5]);
    for changed in [
        before.replace("MainFilterOnPeriod>false", "MainFilterOnPeriod>true"),
        before.replace(
            "EnableTotalsSliceFirst>false",
            "EnableTotalsSliceFirst>true",
        ),
        before.replace(">Nonperiodical<", ">Month<"),
        before.replace(">Independent<", ">RecorderSubordinate<"),
    ] {
        fs::write(owner, &changed).unwrap();
        let schema = json_output(
            root,
            "en",
            &[
                "create-schema",
                "--owner",
                "information-register:Codes",
                "--kind",
                "resource",
            ],
            None,
            true,
        );
        assert!(
            !schema["result"]["capabilities"]["sameFamilyReferenceCombinations"]
                .as_array()
                .is_some_and(|groups| groups.iter().any(|g| g["maxMembers"] == 21))
        );
        req["request"]["snapshot"] = schema["result"]["snapshot"].clone();
        json_output(root, "en", &preview, Some(&req), false);
        assert_eq!(fs::read_to_string(owner).unwrap(), changed);
    }
    fs::write(owner, before).unwrap();
}

#[test]
fn direct_resource_composites_are_homogeneous_bounded_and_snapshot_each_target() {
    direct_field_composites("resource");
}

#[test]
fn direct_attribute_composites_are_homogeneous_bounded_and_snapshot_each_target() {
    direct_field_composites("attribute");
}

fn direct_field_composites(kind: &str) {
    let root = fixture();
    let members = declare_reference_members(&root, 8);
    let owner = declare_codes_register(&root, "");
    let before = fs::read_to_string(&owner).unwrap();
    let schema_args = [
        "create-schema",
        "--owner",
        "information-register:Codes",
        "--kind",
        kind,
    ];
    let schema = json_output(&root, "en", &schema_args, None, true);
    let combinations = &schema["result"]["capabilities"]["sameFamilyReferenceCombinations"];
    assert_eq!(combinations.as_array().unwrap().len(), 3);
    assert!(
        combinations
            .as_array()
            .unwrap()
            .iter()
            .all(|group| group["minMembers"] == 2 && group["maxMembers"] == 4)
    );
    let ref_type = |id: &str| json!({"kind":"reference","object":id});
    let request = json!({"schemaVersion":1,"request":{"owner":"information-register:Codes","snapshot":schema["result"]["snapshot"],"kind":kind,"name":"Composite","types":[ref_type("catalog:Goods"),ref_type("catalog:Member00")]}});
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    for types in [
        json!([ref_type("catalog:Goods"), ref_type("document:Sale")]),
        json!([ref_type("catalog:Goods"), ref_type("catalog:Goods")]),
        json!([ref_type("catalog:Goods"), json!({"kind":"boolean"})]),
        json!([
            ref_type("catalog:Goods"),
            ref_type("catalog:Member00"),
            ref_type("catalog:Member02"),
            ref_type("catalog:Member04"),
            ref_type("catalog:Member06")
        ]),
    ] {
        let mut invalid = request.clone();
        invalid["request"]["types"] = types;
        json_output(&root, "en", &preview, Some(&invalid), false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
    }
    let plan = json_output(&root, "en", &preview, Some(&request), true);
    assert_eq!(
        plan["result"]["prepared"]["referenceSnapshots"]
            .as_object()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(fs::read_to_string(&owner).unwrap(), before);
    let target = &members[0].2;
    let original = fs::read_to_string(target).unwrap();
    fs::write(target, original.replace("2.20", "2.22")).unwrap();
    json_output(&root, "en", &apply, Some(&plan), false);
    assert_eq!(fs::read_to_string(&owner).unwrap(), before);
    fs::write(target, original).unwrap();
    json_output(&root, "en", &apply, Some(&plan), true);
    let after = fs::read_to_string(&owner).unwrap();
    assert!(
        after.contains("<v8:Type>cfg:CatalogRef.Goods</v8:Type>")
            && after.contains("<v8:Type>cfg:CatalogRef.Member00</v8:Type>")
    );
    assert!(!after.contains("TypeSet"));
    fs::write(&owner, &before).unwrap();
    // A descriptor with XML 2.20 in another configuration profile must not
    // advertise or accept these native-proven composite choices.
    let config = root.0.join("src/Configuration.xml");
    let source = fs::read_to_string(&config).unwrap();
    fs::write(&config, source.replace("2.20", "2.22")).unwrap();
    let schema = json_output(&root, "en", &schema_args, None, true);
    assert!(
        schema["result"]["capabilities"]
            .get("sameFamilyReferenceCombinations")
            .is_none()
    );
    let mut invalid = request;
    invalid["request"]["snapshot"] = schema["result"]["snapshot"].clone();
    json_output(&root, "en", &preview, Some(&invalid), false);
    assert_eq!(fs::read_to_string(&owner).unwrap(), before);
}

#[test]
fn direct_dimension_primitive_limits_and_preview_are_owner_specific() {
    let root = fixture();
    let dimension = "<Dimension uuid='00000000-0000-4000-8000-000000000009'><Properties><Name>Code</Name></Properties></Dimension>";
    let owner = declare_codes_register(&root, dimension);
    let before = fs::read_to_string(&owner).unwrap();
    let schema = json_output(&root, "en", DIMENSION_SCHEMA_ARGS, None, true);
    let capabilities = &schema["result"]["capabilities"];
    assert_eq!(capabilities["limits"]["stringLengthMin"], 1);
    assert_eq!(capabilities["limits"]["stringLengthMax"], 255);
    assert_eq!(capabilities["limits"]["numberDigitsMin"], 1);
    let string = capabilities["primitiveTypes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["default"]["kind"] == "string")
        .unwrap();
    assert_eq!(string["default"]["length"], 50);
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    for (values, marker) in [
        (vec!["--type", "boolean"], "<v8:Type>xs:boolean</v8:Type>"),
        (
            vec!["--type", "string", "--length", "255"],
            "<v8:Length>255</v8:Length>",
        ),
        (
            vec!["--type", "string", "--length", "100", "--fixed-length"],
            "<v8:AllowedLength>Fixed</v8:AllowedLength>",
        ),
        (
            vec![
                "--type",
                "number",
                "--digits",
                "38",
                "--fraction-digits",
                "38",
            ],
            "<v8:FractionDigits>38</v8:FractionDigits>",
        ),
        (
            vec!["--type", "date", "--date-fractions", "time"],
            "<v8:DateFractions>Time</v8:DateFractions>",
        ),
    ] {
        fs::write(&owner, &before).unwrap();
        let mut args = direct_resource_args(&values);
        args[1] = "dimension";
        let plan = json_output(&root, "en", &args, None, true);
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        let stale = before.replace("Nonperiodical", "Day");
        fs::write(&owner, &stale).unwrap();
        json_output(&root, "en", &apply, Some(&plan), false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), stale);
        fs::write(&owner, &before).unwrap();
        json_output(&root, "en", &apply, Some(&plan), true);
        let result = fs::read_to_string(&owner).unwrap();
        assert!(
            result.contains(dimension)
                && result.contains(marker)
                && result.contains("<MainFilter>true</MainFilter>")
        );
        assert!(result.contains("<Indexing>DontIndex</Indexing>") && !result.contains("TypeSet"));
    }
}

#[test]
fn direct_dimension_rejects_other_profiles_and_unverified_types() {
    let root = fixture();
    let owner = declare_codes_register(&root, "");
    let before = fs::read_to_string(&owner).unwrap();
    for values in [
        vec!["--type", "string", "--length", "0"],
        vec!["--type", "string", "--length", "256"],
        vec!["--type", "number", "--digits", "0"],
        vec!["--type", "reference", "--reference", "language:English"],
    ] {
        let mut args = direct_resource_args(&values);
        args[1] = "dimension";
        json_output(&root, "en", &args, None, false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
    }
    let mut args = direct_resource_args(&["--type", "reference", "--reference", "catalog:Goods"]);
    args[1] = "dimension";
    for other in [
        before.replace("Nonperiodical", "Day"),
        before.replace("Independent", "RecorderSubordinate"),
        before.replace("2.20", "2.22"),
    ] {
        fs::write(&owner, &other).unwrap();
        json_output(&root, "en", &args, None, false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), other);
    }
}

#[test]
fn named_dimension_discovery_and_exact_apply_are_opt_in() {
    let root = fixture();
    let (definition, named) = declare_shared_reference_type(&root, "CatalogRef.Goods");
    let dimension = "<Dimension uuid='00000000-0000-4000-8000-000000000009'><Properties><Name>Code</Name></Properties></Dimension>";
    let path = declare_codes_register(&root, dimension);
    let before = fs::read_to_string(&path).unwrap();
    let legacy = json_output(
        &root,
        "en",
        &["create-schema", "--owner", "information-register:Codes"],
        None,
        true,
    );
    assert_eq!(legacy["result"]["kinds"], json!(["resource"]));
    let schema = json_output(&root, "ru", DIMENSION_SCHEMA_ARGS, None, true);
    assert_eq!(schema["result"]["kinds"], json!(["dimension"]));
    assert!(
        schema["result"]["references"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["object"] == "defined-type:SharedReference")
    );
    assert_eq!(schema["result"]["writable"], true);
    let plan = json_output(&root, "en", NAMED_DIMENSION_ARGS, None, true);
    assert_eq!(fs::read_to_string(&path).unwrap(), before);
    let fragment = plan["result"]["changes"][0]["replacement"]
        .as_str()
        .unwrap();
    for property in [
        "<Master>false</Master>",
        "<MainFilter>true</MainFilter>",
        "<DenyIncompleteValues>false</DenyIncompleteValues>",
        "<Indexing>DontIndex</Indexing>",
        "<TypeReductionMode>TransformValues</TypeReductionMode>",
        "<v8:TypeSet>cfg:DefinedType.SharedReference</v8:TypeSet>",
    ] {
        assert!(fragment.contains(property), "{fragment}");
    }
    assert!(plan["result"]["prepared"]["definedTypeSnapshot"].is_string());
    assert!(plan["result"]["prepared"]["definedTypeTargetSnapshot"].is_string());
    json_output(
        &root,
        "en",
        &["add", "--plan", "-", "--no-input", "--format", "json"],
        Some(&plan),
        true,
    );
    let after = fs::read_to_string(&path).unwrap();
    assert!(after.contains(dimension));
    assert!(after.find(dimension).unwrap() < after.find("<Name>Buyer</Name>").unwrap());
    assert_eq!(fs::read_to_string(definition).unwrap(), named);
}

#[test]
fn named_dimension_refuses_unproved_profiles_and_stale_targets() {
    let root = fixture();
    let (definition, named) = declare_shared_reference_type(&root, "CatalogRef.Goods");
    declare_enum(&root);
    let path = declare_codes_register(&root, "");
    let before = fs::read_to_string(&path).unwrap();
    for invalid in [
        before.replace("Nonperiodical", "Day"),
        before.replace("Independent", "RecorderSubordinate"),
        before.replace("2.20", "2.22"),
    ] {
        fs::write(&path, &invalid).unwrap();
        json_output(&root, "en", NAMED_DIMENSION_ARGS, None, false);
        assert_eq!(fs::read_to_string(&path).unwrap(), invalid);
    }
    fs::write(&path, &before).unwrap();
    fs::write(
        &definition,
        named.replace("CatalogRef.Goods", "Characteristic.Status"),
    )
    .unwrap();
    let schema = json_output(&root, "en", DIMENSION_SCHEMA_ARGS, None, true);
    assert_eq!(schema["result"]["writable"], true);
    assert!(
        !schema["result"]["references"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["object"] == "defined-type:SharedReference")
    );
    json_output(&root, "en", NAMED_DIMENSION_ARGS, None, false);
    fs::write(&definition, &named).unwrap();
    let plan = json_output(&root, "en", NAMED_DIMENSION_ARGS, None, true);
    for changed in [&definition, &root.0.join("src/Catalogs/Goods.xml")] {
        let original = fs::read_to_string(changed).unwrap();
        fs::write(changed, format!("{original}<!-- changed -->")).unwrap();
        json_output(
            &root,
            "en",
            &["add", "--plan", "-", "--no-input", "--format", "json"],
            Some(&plan),
            false,
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
        fs::write(changed, original).unwrap();
    }
}

#[test]
fn named_dimension_two_catalogs_preserve_complete_reference_snapshots() {
    let root = fixture();
    let (definition, single) = declare_shared_reference_type(&root, "CatalogRef.Goods");
    declare_composite_members(&root, "Catalog", "Catalogs", "Goods");
    declare_enum(&root);
    let path = declare_codes_register(&root, "");
    let reg = fs::read_to_string(&path).unwrap();
    let before = reg.replace(
        "00000000-0000-4000-8000-000000000007",
        "00000000-0000-4000-8000-000000000009",
    );
    fs::write(&path, &before).unwrap();
    for members in [
        vec!["CatalogRef.Goods"],
        vec!["Characteristic.Status"],
        vec!["CatalogRef.Second", "CatalogRef.Second"],
        vec!["CatalogRef.Missing"],
    ] {
        fs::write(
            &definition,
            append_named_reference_members(&single, &members),
        )
        .unwrap();
        let schema = json_output(&root, "en", DIMENSION_SCHEMA_ARGS, None, true);
        assert_eq!(schema["result"]["writable"], true);
        assert!(
            !schema["result"]["references"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["object"] == "defined-type:SharedReference")
        );
        json_output(&root, "en", NAMED_DIMENSION_ARGS, None, false);
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
    }
    let named = append_named_reference_members(&single, &["CatalogRef.Second"]);
    fs::write(&definition, &named).unwrap();
    let schema = json_output(&root, "en", DIMENSION_SCHEMA_ARGS, None, true);
    assert_eq!(schema["result"]["writable"], true);
    assert!(offers_named_type(
        &root,
        "information-register:Codes",
        "defined-type:SharedReference"
    ));
    let plan = json_output(&root, "en", NAMED_DIMENSION_ARGS, None, true);
    let prepared = &plan["result"]["prepared"];
    assert!(prepared.get("definedTypeTargetSnapshot").is_none());
    let snapshots = prepared["referenceSnapshots"].as_object().unwrap();
    assert_eq!(snapshots.len(), 2);
    for id in ["catalog:Goods", "catalog:Second"] {
        assert!(snapshots[id].is_string());
    }
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    let mut stripped = plan.clone();
    stripped["result"]["prepared"]["referenceSnapshots"]
        .as_object_mut()
        .unwrap()
        .remove("catalog:Second");
    json_output(&root, "en", &apply, Some(&stripped), false);
    let target = root.0.join("src/Catalogs/Second.xml");
    let original_target = fs::read_to_string(&target).unwrap();
    fs::write(
        &target,
        format!("{original_target}<!-- external update -->"),
    )
    .unwrap();
    json_output(&root, "en", &apply, Some(&plan), false);
    assert_eq!(fs::read_to_string(&path).unwrap(), before);
    fs::write(&target, &original_target).unwrap();
    json_output(&root, "en", &apply, Some(&plan), true);
    let after = fs::read_to_string(&path).unwrap();
    assert!(after.contains("<v8:TypeSet>cfg:DefinedType.SharedReference</v8:TypeSet>"));
    assert_eq!(fs::read_to_string(definition).unwrap(), named);
    assert_eq!(fs::read_to_string(target).unwrap(), original_target);
}

#[test]
fn named_dimension_pure_reference_boundary_preserves_all_member_snapshots() {
    let root = fixture();
    let (definition, single) = declare_shared_reference_type(&root, "CatalogRef.Goods");
    let members = declare_large_reference_members(&root);
    let path = declare_codes_register(&root, "");
    let before = fs::read_to_string(&path).unwrap();
    let type_members: Vec<_> = members.iter().map(|(name, _, _)| name.as_str()).collect();
    fs::write(
        &definition,
        append_named_reference_members(&single, &type_members),
    )
    .unwrap();
    assert!(!register_offers_shared_type(&root, "dimension"));
    json_output(&root, "en", NAMED_DIMENSION_ARGS, None, false);
    assert_eq!(fs::read_to_string(&path).unwrap(), before);
    let named = append_named_reference_members(&single, &type_members[..511]);
    fs::write(&definition, &named).unwrap();
    let schema = json_output(&root, "en", DIMENSION_SCHEMA_ARGS, None, true);
    assert_eq!(schema["result"]["writable"], true);
    assert!(!offers_named_type(
        &root,
        "information-register:Codes",
        "defined-type:SharedReference"
    ));
    let plan = json_output(&root, "en", NAMED_DIMENSION_ARGS, None, true);
    let snapshots = plan["result"]["prepared"]["referenceSnapshots"]
        .as_object()
        .unwrap();
    assert_eq!(snapshots.len(), 512);
    for (_, id, _) in &members[..511] {
        assert!(snapshots[id].is_string());
    }
    let (_, last_id, last) = &members[510];
    let old = fs::read_to_string(last).unwrap();
    fs::write(last, format!("{old}<!-- external update -->")).unwrap();
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    json_output(&root, "en", &apply, Some(&plan), false);
    assert_eq!(fs::read_to_string(&path).unwrap(), before);
    fs::write(last, &old).unwrap();
    let mut stripped = plan.clone();
    stripped["result"]["prepared"]["referenceSnapshots"]
        .as_object_mut()
        .unwrap()
        .remove(last_id);
    json_output(&root, "en", &apply, Some(&stripped), false);
    assert_eq!(fs::read_to_string(&path).unwrap(), before);
    json_output(&root, "en", &apply, Some(&plan), true);
    assert!(
        fs::read_to_string(&path)
            .unwrap()
            .contains("<v8:TypeSet>cfg:DefinedType.SharedReference</v8:TypeSet>")
    );
    assert_eq!(fs::read_to_string(definition).unwrap(), named);
}

#[test]
fn named_dimension_document_and_mixed_reference_types_are_available() {
    let root = fixture();
    let (definition, catalog) = declare_shared_reference_type(&root, "CatalogRef.Goods");
    let reg = declare_codes_register(&root, "");
    let original = fs::read_to_string(&reg).unwrap();
    let document = catalog.replace("CatalogRef.Goods", "DocumentRef.Sale");
    let mixed = append_named_reference_members(&catalog, &["DocumentRef.Sale"]);
    for (named, count) in [(document, 1), (mixed, 2)] {
        fs::write(&definition, &named).unwrap();
        assert_eq!(
            json_output(&root, "en", DIMENSION_SCHEMA_ARGS, None, true)["result"]["writable"],
            true
        );
        let plan = json_output(&root, "en", NAMED_DIMENSION_ARGS, None, true);
        let prepared = &plan["result"]["prepared"];
        if count == 1 {
            assert!(prepared["definedTypeTargetSnapshot"].is_string());
        } else {
            assert_eq!(prepared["referenceSnapshots"].as_object().unwrap().len(), 2);
            assert!(prepared["referenceSnapshots"]["document:Sale"].is_string());
        }
        json_output(
            &root,
            "en",
            &["add", "--plan", "-", "--no-input", "--format", "json"],
            Some(&plan),
            true,
        );
        assert!(
            fs::read_to_string(&reg)
                .unwrap()
                .contains("<v8:TypeSet>cfg:DefinedType.SharedReference</v8:TypeSet>")
        );
        fs::write(&reg, &original).unwrap();
    }
}

#[test]
fn dimension_primitive_definitions_preserve_native_key_qualifiers() {
    let root = fixture();
    let (definition, single) = declare_shared_reference_type(&root, "CatalogRef.Goods");
    let reg = declare_codes_register(&root, "");
    let original = fs::read_to_string(&reg).unwrap();
    let make_string = |length, allowed| {
        single.replace("<v8:Type>own:CatalogRef.Goods</v8:Type>", &format!("<v8:Type>xs:string</v8:Type><v8:StringQualifiers><v8:Length>{length}</v8:Length><v8:AllowedLength>{allowed}</v8:AllowedLength></v8:StringQualifiers>"))
    };
    let make_number = |digits, fraction, sign| {
        single.replace("<Type xmlns:own='http://v8.1c.ru/8.1/data/enterprise/current-config'><v8:Type>own:CatalogRef.Goods</v8:Type></Type>", &named_decimal_xml(sign,digits,fraction))
    };
    for invalid in [
        make_string(0, "Variable"),
        make_string(201, "Variable"),
        make_string(10, "Fixed"),
        make_number(10, 1, "Nonnegative"),
        make_number(19, 0, "Any"),
        make_number(18, 0, "Nonnegative"),
    ] {
        assert_ne!(invalid, single);
        fs::write(&definition, &invalid).unwrap();
        assert!(!register_offers_shared_type(&root, "dimension"));
        json_output(&root, "en", NAMED_DIMENSION_ARGS, None, false);
        assert_eq!(fs::read_to_string(&reg).unwrap(), original);
    }
    for named in [
        make_string(1, "Variable"),
        make_string(10, "Variable"),
        make_string(36, "Variable"),
        make_string(200, "Variable"),
        make_number(10, 0, "Nonnegative"),
        make_number(19, 0, "Nonnegative"),
    ] {
        assert_ne!(named, single);
        fs::write(&definition, &named).unwrap();
        assert_eq!(
            json_output(&root, "en", DIMENSION_SCHEMA_ARGS, None, true)["result"]["writable"],
            true
        );
        let plan = json_output(&root, "en", NAMED_DIMENSION_ARGS, None, true);
        let prepared = &plan["result"]["prepared"];
        assert!(prepared["definedTypeSnapshot"].is_string());
        assert!(prepared.get("definedTypeTargetSnapshot").is_none());
        assert!(prepared.get("referenceSnapshots").is_none());
        let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
        fs::write(&definition, format!("{named}<!-- external update -->")).unwrap();
        json_output(&root, "en", &apply, Some(&plan), false);
        assert_eq!(fs::read_to_string(&reg).unwrap(), original);
        fs::write(&definition, &named).unwrap();
        json_output(&root, "en", &apply, Some(&plan), true);
        let after = fs::read_to_string(&reg).unwrap();
        assert!(after.contains("<v8:TypeSet>cfg:DefinedType.SharedReference</v8:TypeSet>"));
        assert!(!after.contains("StringQualifiers") && !after.contains("NumberQualifiers"));
        assert_eq!(fs::read_to_string(&definition).unwrap(), named);
        fs::write(&reg, &original).unwrap();
    }
}

#[test]
fn named_dimension_special_links_are_scoped_and_stale_members_rejected() {
    let root = fixture();
    let (definition, single) = declare_shared_reference_type(&root, "CatalogRef.Goods");
    declare_enum(&root);
    declare_exchange_account_types(&root);
    let register = declare_codes_register(&root, "");
    let original = fs::read_to_string(&register).unwrap();
    let large = declare_large_reference_members(&root);
    let mut bounded: Vec<_> = large
        .iter()
        .take(162)
        .map(|(name, _, _)| name.as_str())
        .collect();
    bounded.push("EnumRef.Status");
    fs::write(
        &definition,
        append_named_reference_members(&single, &bounded),
    )
    .unwrap();
    assert_eq!(
        json_output(&root, "en", DIMENSION_SCHEMA_ARGS, None, true)["result"]["writable"],
        true
    );
    bounded.push("ExchangePlanRef.Exchange0");
    fs::write(
        &definition,
        append_named_reference_members(&single, &bounded),
    )
    .unwrap();
    json_output(&root, "en", NAMED_DIMENSION_ARGS, None, false);
    assert_eq!(fs::read_to_string(&register).unwrap(), original);
    for invalid in [
        append_named_reference_members(&single, &["ChartOfAccountsRef.Accounts"]),
        append_named_reference_members(&single, &["ExchangePlanRef.Missing"]),
        append_named_reference_members(&single, &["EnumRef.Status", "EnumRef.Status"]),
    ] {
        fs::write(&definition, invalid).unwrap();
        json_output(&root, "en", NAMED_DIMENSION_ARGS, None, false);
        assert_eq!(fs::read_to_string(&register).unwrap(), original);
    }
    let named =
        append_named_reference_members(&single, &["EnumRef.Status", "ExchangePlanRef.Exchange0"]);
    fs::write(&definition, &named).unwrap();
    let plan = json_output(&root, "en", NAMED_DIMENSION_ARGS, None, true);
    let snapshots = plan["result"]["prepared"]["referenceSnapshots"]
        .as_object()
        .unwrap();
    assert_eq!(snapshots.len(), 3);
    assert!(snapshots["enum:Status"].is_string());
    assert!(snapshots["exchange-plan:Exchange0"].is_string());
    assert!(!offers_named_type(
        &root,
        "information-register:Codes",
        "defined-type:SharedReference"
    ));
    let target = root.0.join("src/ExchangePlans/Exchange0.xml");
    let old = fs::read_to_string(&target).unwrap();
    fs::write(&target, format!("{old}<!-- changed -->")).unwrap();
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    json_output(&root, "en", &apply, Some(&plan), false);
    assert_eq!(fs::read_to_string(&register).unwrap(), original);
    fs::write(&target, old).unwrap();
    json_output(&root, "en", &apply, Some(&plan), true);
    assert!(
        fs::read_to_string(&register)
            .unwrap()
            .contains("cfg:DefinedType.SharedReference")
    );
    assert_eq!(fs::read_to_string(&definition).unwrap(), named);
}

#[test]
fn named_dimension_workflow_reference_bounds_and_identity() {
    let root = fixture();
    let source = root.0.join("src");
    let (definition, single) = declare_shared_reference_type(&root, "CatalogRef.Goods");
    declare_enum(&root);
    declare_same_name_workflow(&source);
    fs::write(
        source.join("Tasks/Shared.xml"),
        descriptor("Task", "Shared", 7, "", ""),
    )
    .unwrap();
    let process = source.join("BusinessProcesses/Shared.xml");
    let process_xml = descriptor(
        "BusinessProcess",
        "Shared",
        8,
        "<Task>Task.Shared</Task>",
        "",
    );
    fs::write(&process, &process_xml).unwrap();
    let registry = declare_codes_register(&root, "");
    let original = fs::read_to_string(&registry).unwrap();
    let available = declare_large_reference_members(&root);
    let mut members: Vec<_> = available
        .iter()
        .take(363)
        .map(|(name, _, _)| name.as_str())
        .collect();
    members.extend(["TaskRef.Shared", "BusinessProcessRef.Shared"]);
    let named = append_named_reference_members(&single, &members);
    for forbidden in ["EnumRef.Status", available[363].0.as_str()] {
        let mut invalid = members.clone();
        invalid.push(forbidden);
        fs::write(
            &definition,
            append_named_reference_members(&single, &invalid),
        )
        .unwrap();
        json_output(&root, "en", NAMED_DIMENSION_ARGS, None, false);
        assert_eq!(fs::read_to_string(&registry).unwrap(), original);
    }
    fs::write(&definition, &named).unwrap();
    let plan = json_output(&root, "en", NAMED_DIMENSION_ARGS, None, true);
    let snapshots = plan["result"]["prepared"]["referenceSnapshots"]
        .as_object()
        .unwrap();
    assert_eq!(snapshots.len(), 366);
    assert!(snapshots["task:Shared"].is_string());
    assert!(snapshots["business-process:Shared"].is_string());
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    fs::write(&process, format!("{process_xml}<!-- external -->")).unwrap();
    json_output(&root, "en", &apply, Some(&plan), false);
    assert_eq!(fs::read_to_string(&registry).unwrap(), original);
    fs::write(&process, &process_xml).unwrap();
    json_output(&root, "en", &apply, Some(&plan), true);
    assert!(
        fs::read_to_string(registry)
            .unwrap()
            .contains("cfg:DefinedType.SharedReference")
    );
}

#[test]
fn named_dimension_string_reference_qualifiers_and_staleness() {
    use std::fmt::Write as _;
    let root = fixture();
    let source = root.0.join("src");
    let (definition, single) = declare_shared_reference_type(&root, "CatalogRef.Goods");
    declare_same_name_workflow(&source);
    declare_enum(&root);
    let process = source.join("BusinessProcesses/Shared.xml");
    fs::write(
        &process,
        descriptor(
            "BusinessProcess",
            "Shared",
            8,
            "<Task>Task.Shared</Task>",
            "",
        ),
    )
    .unwrap();
    fs::write(
        source.join("Tasks/Shared.xml"),
        descriptor("Task", "Shared", 7, "", ""),
    )
    .unwrap();
    let register = declare_codes_register(&root, "");
    let original = fs::read_to_string(&register).unwrap();
    let mixed = |length, mode, extra: &str| {
        single.replace("</Type>", &format!("{extra}<v8:Type>xs:string</v8:Type><v8:StringQualifiers><v8:Length>{length}</v8:Length><v8:AllowedLength>{mode}</v8:AllowedLength></v8:StringQualifiers></Type>"))
    };
    for invalid in [
        mixed(0, "Variable", ""),
        mixed(101, "Variable", ""),
        mixed(10, "Fixed", ""),
        mixed(10, "Variable", "<v8:Type>xs:string</v8:Type>"),
        mixed(10, "Variable", "<v8:Type>own:TaskRef.Shared</v8:Type>"),
        mixed(10, "Variable", "<v8:Type>own:EnumRef.Status</v8:Type>"),
        mixed(10, "Variable", "<v8:Type>own:CatalogRef.Goods</v8:Type>"),
    ] {
        fs::write(&definition, invalid).unwrap();
        json_output(&root, "en", NAMED_DIMENSION_ARGS, None, false);
        assert_eq!(fs::read_to_string(&register).unwrap(), original);
    }
    let large = declare_large_reference_members(&root);
    let mut extra = String::new();
    for (member, _, _) in large.iter().take(18) {
        write!(extra, "<v8:Type>own:{member}</v8:Type>").unwrap();
    }
    fs::write(&definition, mixed(100, "Variable", &extra)).unwrap();
    json_output(&root, "en", NAMED_DIMENSION_ARGS, None, false);
    assert_eq!(fs::read_to_string(&register).unwrap(), original);
    let named = mixed(
        100,
        "Variable",
        "<v8:Type>own:BusinessProcessRef.Shared</v8:Type>",
    );
    fs::write(&definition, &named).unwrap();
    let plan = json_output(&root, "en", NAMED_DIMENSION_ARGS, None, true);
    let snapshots = plan["result"]["prepared"]["referenceSnapshots"]
        .as_object()
        .unwrap();
    assert_eq!(snapshots.len(), 2);
    assert!(snapshots["business-process:Shared"].is_string());
    assert!(!offers_named_type(
        &root,
        "information-register:Codes",
        "defined-type:SharedReference"
    ));
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    fs::write(
        &definition,
        named.replace("<v8:Length>100</v8:Length>", "<v8:Length>50</v8:Length>"),
    )
    .unwrap();
    json_output(&root, "en", &apply, Some(&plan), false);
    assert_eq!(fs::read_to_string(&register).unwrap(), original);
    fs::write(&definition, &named).unwrap();
    json_output(&root, "en", &apply, Some(&plan), true);
    assert!(
        fs::read_to_string(register)
            .unwrap()
            .contains("cfg:DefinedType.SharedReference")
    );
    assert_eq!(fs::read_to_string(definition).unwrap(), named);
}

#[test]
fn named_dimension_chart_workflow_803_member_plan_is_bounded() {
    let root = fixture();
    let source = root.0.join("src");
    let (definition, single) = declare_shared_reference_type(&root, "CatalogRef.Goods");
    declare_enum(&root);
    declare_same_name_workflow(&source);
    fs::write(
        source.join("Tasks/Shared.xml"),
        descriptor("Task", "Shared", 7, "", ""),
    )
    .unwrap();
    fs::write(
        source.join("BusinessProcesses/Shared.xml"),
        descriptor(
            "BusinessProcess",
            "Shared",
            8,
            "<Task>Task.Shared</Task>",
            "",
        ),
    )
    .unwrap();
    let config = source.join("Configuration.xml");
    fs::write(&config, fs::read_to_string(&config).unwrap().replace("</ChildObjects>", "<ChartOfCharacteristicTypes>MaterialProperties</ChartOfCharacteristicTypes></ChildObjects>")).unwrap();
    fs::create_dir(source.join("ChartsOfCharacteristicTypes")).unwrap();
    fs::write(
        source.join("ChartsOfCharacteristicTypes/MaterialProperties.xml"),
        descriptor(
            "ChartOfCharacteristicTypes",
            "MaterialProperties",
            9,
            "",
            "",
        ),
    )
    .unwrap();
    let register = declare_codes_register(&root, "");
    let original = fs::read_to_string(&register).unwrap();
    let large = declare_reference_members(&root, 800);
    let mut members: Vec<_> = large
        .iter()
        .take(799)
        .map(|(name, _, _)| name.as_str())
        .collect();
    members.extend([
        "TaskRef.Shared",
        "BusinessProcessRef.Shared",
        "ChartOfCharacteristicTypesRef.MaterialProperties",
    ]);
    let named = append_named_reference_members(&single, &members);
    for invalid in [
        append_named_reference_members(&named, &[large[799].0.as_str()]),
        named.replace(
            "ChartOfCharacteristicTypesRef.MaterialProperties",
            "EnumRef.Status",
        ),
        named.replace(
            "ChartOfCharacteristicTypesRef.MaterialProperties",
            "Characteristic.MaterialProperties",
        ),
    ] {
        fs::write(&definition, invalid).unwrap();
        json_output(&root, "en", NAMED_DIMENSION_ARGS, None, false);
        assert_eq!(fs::read_to_string(&register).unwrap(), original);
    }
    fs::write(&definition, &named).unwrap();
    let plan = json_output(&root, "en", NAMED_DIMENSION_ARGS, None, true);
    let snapshots = plan["result"]["prepared"]["referenceSnapshots"]
        .as_object()
        .unwrap();
    assert_eq!(snapshots.len(), 803);
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    let (_, last_id, last) = &large[798];
    let old = fs::read_to_string(last).unwrap();
    fs::write(last, format!("{old}<!-- external update -->")).unwrap();
    json_output(&root, "en", &apply, Some(&plan), false);
    assert_eq!(fs::read_to_string(&register).unwrap(), original);
    fs::write(last, old).unwrap();
    let mut stripped = plan.clone();
    stripped["result"]["prepared"]["referenceSnapshots"]
        .as_object_mut()
        .unwrap()
        .remove(last_id);
    json_output(&root, "en", &apply, Some(&stripped), false);
    assert_eq!(fs::read_to_string(&register).unwrap(), original);
    json_output(&root, "en", &apply, Some(&plan), true);
    assert!(
        fs::read_to_string(register)
            .unwrap()
            .contains("cfg:DefinedType.SharedReference")
    );
    assert_eq!(fs::read_to_string(definition).unwrap(), named);
}

#[test]
fn resource_reference_families_and_limits_preserve_snapshots() {
    let root = fixture();
    let (definition, single) = declare_shared_reference_type(&root, "CatalogRef.Goods");
    declare_enum(&root);
    declare_exchange_account_types(&root);
    let refs = declare_reference_members(&root, 16);
    let reg = declare_codes_register(&root, "");
    let original = fs::read_to_string(&reg).unwrap();
    let mut args = NAMED_DIMENSION_ARGS.to_vec();
    args[1] = "resource";
    let extra: Vec<_> = refs.iter().map(|(name, _, _)| name.as_str()).collect();
    for invalid in [
        append_named_reference_members(&single, &extra),
        append_named_reference_members(&single, &["CatalogRef.Goods"]),
        append_named_reference_members(&single, &["EnumRef.Status"]),
        append_named_reference_members(&single, &["ExchangePlanRef.Exchange0"]),
        single.replace("CatalogRef.Goods", "ChartOfAccountsRef.Accounts"),
    ] {
        fs::write(&definition, invalid).unwrap();
        json_output(&root, "en", &args, None, false);
        assert_eq!(fs::read_to_string(&reg).unwrap(), original);
    }
    let named = append_named_reference_members(&single, &extra[..15]);
    fs::write(&definition, &named).unwrap();
    let plan = json_output(&root, "en", &args, None, true);
    let snapshots = plan["result"]["prepared"]["referenceSnapshots"]
        .as_object()
        .unwrap();
    assert_eq!(snapshots.len(), 16);
    let (_, last_id, target) = &refs[14];
    let old = fs::read_to_string(target).unwrap();
    fs::write(target, format!("{old}<!-- changed -->")).unwrap();
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    json_output(&root, "en", &apply, Some(&plan), false);
    assert_eq!(fs::read_to_string(&reg).unwrap(), original);
    fs::write(target, old).unwrap();
    assert!(snapshots[last_id].is_string());
    json_output(&root, "en", &apply, Some(&plan), true);
    assert!(
        fs::read_to_string(&reg)
            .unwrap()
            .contains("cfg:DefinedType.SharedReference")
    );
    for member in ["EnumRef.Status", "ExchangePlanRef.Exchange0"] {
        fs::write(&reg, &original).unwrap();
        fs::write(&definition, single.replace("CatalogRef.Goods", member)).unwrap();
        let plan = json_output(&root, "en", &args, None, true);
        assert!(plan["result"]["prepared"]["definedTypeTargetSnapshot"].is_string());
        json_output(&root, "en", &apply, Some(&plan), true);
    }
}

#[test]
fn resource_exact_primitive_and_reference_composites_are_scoped() {
    let root = fixture();
    let MixedPrimitiveFixture {
        definition,
        narrow,
        wide,
        rejected,
    } = declare_mixed_primitive_profiles(&root);
    let reg = declare_codes_register(&root, "");
    let original = fs::read_to_string(&reg).unwrap();
    let mut args = NAMED_DIMENSION_ARGS.to_vec();
    args[1] = "resource";
    for malformed in rejected.into_iter().chain([narrow]) {
        fs::write(&definition, malformed).unwrap();
        json_output(&root, "en", &args, None, false);
        assert_eq!(fs::read_to_string(&reg).unwrap(), original);
    }
    fs::write(&definition, &wide).unwrap();
    let plan = json_output(&root, "en", &args, None, true);
    let snapshots = plan["result"]["prepared"]["referenceSnapshots"]
        .as_object()
        .unwrap();
    assert_eq!(snapshots.len(), 29);
    assert!(snapshots["chart-of-accounts:Accounts"].is_string());
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    let mut stripped = plan.clone();
    stripped["result"]["prepared"]["referenceSnapshots"]
        .as_object_mut()
        .unwrap()
        .remove("chart-of-accounts:Accounts");
    json_output(&root, "en", &apply, Some(&stripped), false);
    assert_eq!(fs::read_to_string(&reg).unwrap(), original);
    json_output(&root, "en", &apply, Some(&plan), true);
    let after = fs::read_to_string(&reg).unwrap();
    assert!(after.contains("cfg:DefinedType.SharedReference"));
    assert!(!after.contains("NumberQualifiers"));
    assert_eq!(fs::read_to_string(definition).unwrap(), wide);
}

#[test]
fn recorder_resources_require_exact_native_period_and_named_type_profiles() {
    let root = fixture();
    let (definition, single) = declare_shared_reference_type(&root, "CatalogRef.Goods");
    declare_reference_members(&root, 2);
    let dim = "<Dimension uuid='00000000-0000-4000-8000-000000000009'><Properties><Name>Code</Name></Properties></Dimension>";
    let reg = declare_codes_register(&root, dim);
    let base = fs::read_to_string(&reg)
        .unwrap()
        .replace("Independent", "RecorderSubordinate");
    let named = |ty: &str| descriptor("DefinedType", "SharedReference", 6, ty, "");
    let cat = append_named_reference_members(&single, &["CatalogRef.Member00"]);
    let docs = append_named_reference_members(
        &single.replace("CatalogRef.Goods", "DocumentRef.Sale"),
        &["DocumentRef.Member01"],
    );
    let string = named(
        "<Type><v8:Type>xs:string</v8:Type><v8:StringQualifiers><v8:Length>150</v8:Length><v8:AllowedLength>Variable</v8:AllowedLength></v8:StringQualifiers></Type>",
    );
    let mut args = NAMED_DIMENSION_ARGS.to_vec();
    args[1] = "resource";
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    let number = |sign, digits, scale| named(&named_decimal_xml(sign, digits, scale));
    for (period, value) in [
        ("RecorderPosition", number("Any", 15, 2)),
        ("RecorderPosition", number("Nonnegative", 15, 2)),
        ("Month", number("Any", 15, 2)),
        ("Nonperiodical", number("Any", 15, 2)),
        ("Nonperiodical", number("Nonnegative", 15, 2)),
        ("Nonperiodical", number("Nonnegative", 16, 3)),
        ("Nonperiodical", number("Any", 16, 5)),
        ("Nonperiodical", number("Any", 18, 6)),
        ("Nonperiodical", string.clone()),
        ("Nonperiodical", cat.clone()),
        ("Day", docs.clone()),
    ] {
        let before = base.replace("Nonperiodical", period);
        fs::write(&reg, &before).unwrap();
        fs::write(&definition, &value).unwrap();
        assert!(offers_named_type(
            &root,
            "information-register:Codes",
            "defined-type:SharedReference"
        ));
        let plan = json_output(&root, "en", &args, None, true);
        assert_eq!(fs::read_to_string(&reg).unwrap(), before);
        assert!(plan["result"]["prepared"]["definedTypeSnapshot"].is_string());
        if value == cat || value == docs {
            assert_eq!(
                plan["result"]["prepared"]["referenceSnapshots"]
                    .as_object()
                    .unwrap()
                    .len(),
                2
            );
        }
        fs::write(&definition, format!("{value}<!-- stale -->")).unwrap();
        json_output(&root, "en", &apply, Some(&plan), false);
        assert_eq!(fs::read_to_string(&reg).unwrap(), before);
        fs::write(&definition, &value).unwrap();
        json_output(&root, "en", &apply, Some(&plan), true);
        let after = fs::read_to_string(&reg).unwrap();
        assert!(after.contains("<v8:TypeSet>cfg:DefinedType.SharedReference</v8:TypeSet>"));
        assert!(after.contains("<Indexing>DontIndex</Indexing>"));
        assert!(after.contains(dim));
        assert_eq!(fs::read_to_string(&definition).unwrap(), value);
    }
    for (period, value) in [
        ("Day", cat),
        ("Nonperiodical", docs),
        ("Day", number("Any", 15, 2)),
        ("Month", number("Nonnegative", 15, 2)),
        ("RecorderPosition", number("Any", 16, 5)),
        ("Second", number("Any", 15, 2)),
        ("Month", string),
        ("Nonperiodical", single),
    ] {
        let before = base.replace("Nonperiodical", period);
        fs::write(&reg, &before).unwrap();
        fs::write(&definition, value).unwrap();
        assert!(!offers_named_type(
            &root,
            "information-register:Codes",
            "defined-type:SharedReference"
        ));
        json_output(&root, "en", &args, None, false);
        assert_eq!(fs::read_to_string(&reg).unwrap(), before);
    }
}

#[test]
fn recorder_nonperiodical_dimensions_use_only_verified_document_keys() {
    let root = fixture();
    let (definition, single) = declare_shared_reference_type(&root, "DocumentRef.Sale");
    declare_reference_members(&root, 38);
    let dimension = "<Dimension uuid='00000000-0000-4000-8000-000000000009'><Properties><Name>Code</Name></Properties></Dimension>";
    let owner = declare_codes_register(&root, dimension);
    let base = fs::read_to_string(&owner)
        .unwrap()
        .replace("Independent", "RecorderSubordinate");
    let composite = |count: usize| {
        let members: Vec<_> = (0..count - 1)
            .map(|i| format!("DocumentRef.Member{:02}", 2 * i + 1))
            .collect();
        append_named_reference_members(
            &single,
            &members.iter().map(String::as_str).collect::<Vec<_>>(),
        )
    };
    let number = |sign, digits| {
        descriptor(
            "DefinedType",
            "SharedReference",
            6,
            &named_decimal_xml(sign, digits, 0),
            "",
        )
    };
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    for value in [
        single.clone(),
        composite(2),
        composite(3),
        composite(13),
        composite(19),
        number("Nonnegative", 1),
    ] {
        fs::write(&owner, &base).unwrap();
        fs::write(&definition, &value).unwrap();
        assert!(register_offers_shared_type(&root, "dimension"));
        let plan = json_output(&root, "en", NAMED_DIMENSION_ARGS, None, true);
        assert_eq!(fs::read_to_string(&owner).unwrap(), base);
        fs::write(&definition, format!("{value}<!-- stale -->")).unwrap();
        json_output(&root, "en", &apply, Some(&plan), false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), base);
        fs::write(&definition, &value).unwrap();
        json_output(&root, "en", &apply, Some(&plan), true);
        let after = fs::read_to_string(&owner).unwrap();
        assert!(after.contains("<v8:TypeSet>cfg:DefinedType.SharedReference</v8:TypeSet>"));
        assert!(after.contains("<DenyIncompleteValues>false</DenyIncompleteValues>"));
        assert!(after.contains(dimension));
        assert_eq!(fs::read_to_string(&definition).unwrap(), value);
    }
    for (before, value) in [
        (base.clone(), composite(4)),
        (base.clone(), composite(20)),
        (
            base.clone(),
            single.replace("DocumentRef.Sale", "CatalogRef.Goods"),
        ),
        (base.clone(), number("Any", 1)),
        (base.clone(), number("Nonnegative", 2)),
        (base.replace("Nonperiodical", "Day"), single.clone()),
        (base.replace("Nonperiodical", "RecorderPosition"), single),
    ] {
        fs::write(&owner, &before).unwrap();
        fs::write(&definition, value).unwrap();
        assert!(!register_offers_shared_type(&root, "dimension"));
        json_output(&root, "en", NAMED_DIMENSION_ARGS, None, false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
    }
}

#[test]
fn day_independent_dimensions_require_exact_period_and_no_slice_totals() {
    let root = fixture();
    let (definition, single) = declare_shared_reference_type(&root, "CatalogRef.Goods");
    declare_reference_members(&root, 4);
    let dimension = "<Dimension uuid='00000000-0000-4000-8000-000000000009'><Properties><Name>Code</Name></Properties></Dimension>";
    let owner = declare_codes_register(&root, dimension);
    let day = fs::read_to_string(&owner).unwrap().replace("Nonperiodical", "Day").replace(
        "</WriteMode>",
        "</WriteMode><MainFilterOnPeriod>true</MainFilterOnPeriod><EnableTotalsSliceFirst>false</EnableTotalsSliceFirst><EnableTotalsSliceLast>false</EnableTotalsSliceLast>",
    );
    let no_filter = day.replace("<MainFilterOnPeriod>true", "<MainFilterOnPeriod>false");
    let compound = append_named_reference_members(&single, &["CatalogRef.Member00"]);
    let string = |length, allowed| {
        descriptor(
            "DefinedType",
            "SharedReference",
            6,
            &format!(
                "<Type><v8:Type>xs:string</v8:Type><v8:StringQualifiers><v8:Length>{length}</v8:Length><v8:AllowedLength>{allowed}</v8:AllowedLength></v8:StringQualifiers></Type>"
            ),
            "",
        )
    };
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    for base in [&day, &no_filter] {
        for value in [
            single.clone(),
            compound.clone(),
            string(36, "Variable"),
            string(50, "Variable"),
            string(200, "Variable"),
        ] {
            fs::write(&owner, base).unwrap();
            fs::write(&definition, &value).unwrap();
            assert!(register_offers_shared_type(&root, "dimension"));
            let plan = json_output(&root, "en", NAMED_DIMENSION_ARGS, None, true);
            assert_eq!(fs::read_to_string(&owner).unwrap(), *base);
            fs::write(&definition, format!("{value}<!-- stale -->")).unwrap();
            json_output(&root, "en", &apply, Some(&plan), false);
            assert_eq!(fs::read_to_string(&owner).unwrap(), *base);
            fs::write(&definition, &value).unwrap();
            json_output(&root, "en", &apply, Some(&plan), true);
            let after = fs::read_to_string(&owner).unwrap();
            assert!(after.contains("<v8:TypeSet>cfg:DefinedType.SharedReference</v8:TypeSet>"));
            assert!(after.contains(dimension));
            assert_eq!(fs::read_to_string(&definition).unwrap(), value);
        }
    }
    let rejected = [
        (day.clone(), "dimension", string(35, "Variable")),
        (day.clone(), "dimension", string(36, "Fixed")),
        (
            day.clone(),
            "dimension",
            single.replace("CatalogRef.Goods", "DocumentRef.Sale"),
        ),
        (
            day.clone(),
            "dimension",
            append_named_reference_members(&compound, &["CatalogRef.Member02"]),
        ),
        (
            day.replace(
                "<EnableTotalsSliceFirst>false",
                "<EnableTotalsSliceFirst>true",
            ),
            "dimension",
            single.clone(),
        ),
        (
            day.replace(
                "<EnableTotalsSliceLast>false",
                "<EnableTotalsSliceLast>true",
            ),
            "dimension",
            single.clone(),
        ),
        (
            day.replace("<MainFilterOnPeriod>true</MainFilterOnPeriod>", ""),
            "dimension",
            single.clone(),
        ),
        (day.replace(">Day<", ">Month<"), "dimension", single.clone()),
        (
            day.replace("Independent", "RecorderSubordinate"),
            "dimension",
            single.clone(),
        ),
        (day.clone(), "resource", compound),
        (day, "attribute", single),
    ];
    assert_rejected_register_profiles(&root, &owner, &definition, rejected);
}

#[test]
fn second_independent_dimensions_validate_real_compositions_and_filter_mode() {
    let root = fixture();
    let (definition, single) = declare_shared_reference_type(&root, "CatalogRef.Goods");
    declare_reference_members(&root, 660);
    let owner = declare_codes_register(
        &root,
        "<Dimension uuid='00000000-0000-4000-8000-000000000009'><Properties><Name>Code</Name></Properties></Dimension>",
    );
    let second = fs::read_to_string(&owner).unwrap().replace("Nonperiodical","Second").replace(
        "</WriteMode>",
        "</WriteMode><MainFilterOnPeriod>true</MainFilterOnPeriod><EnableTotalsSliceFirst>false</EnableTotalsSliceFirst><EnableTotalsSliceLast>false</EnableTotalsSliceLast>",
    );
    let without_filter = second.replace("<MainFilterOnPeriod>true", "<MainFilterOnPeriod>false");
    let members = |catalogs, documents| {
        let mut values: Vec<String> = (0..catalogs)
            .map(|i| format!("CatalogRef.Member{:02}", 2 * i))
            .collect();
        values.extend((0..documents).map(|i| format!("DocumentRef.Member{:02}", 2 * i + 1)));
        let first = values.remove(0);
        append_named_reference_members(
            &single.replace("CatalogRef.Goods", &first),
            &values.iter().map(String::as_str).collect::<Vec<_>>(),
        )
    };
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    for (base, catalogs, documents) in [
        (&second, 0, 1),
        (&without_filter, 5, 0),
        (&second, 4, 43),
        (&second, 330, 0),
        (&second, 0, 4),
        (&second, 2, 0),
    ] {
        let value = members(catalogs, documents);
        fs::write(&owner, base).unwrap();
        fs::write(&definition, &value).unwrap();
        assert!(register_offers_shared_type(&root, "dimension"));
        let plan = json_output(&root, "en", NAMED_DIMENSION_ARGS, None, true);
        assert_eq!(fs::read_to_string(&owner).unwrap(), *base);
        if catalogs + documents > 1 {
            assert_eq!(
                plan["result"]["prepared"]["referenceSnapshots"]
                    .as_object()
                    .unwrap()
                    .len(),
                catalogs + documents
            );
        }
        fs::write(&definition, format!("{value}<!-- stale -->")).unwrap();
        json_output(&root, "en", &apply, Some(&plan), false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), *base);
        fs::write(&definition, &value).unwrap();
        json_output(&root, "en", &apply, Some(&plan), true);
        assert!(
            fs::read_to_string(&owner)
                .unwrap()
                .contains("<v8:TypeSet>cfg:DefinedType.SharedReference</v8:TypeSet>")
        );
        assert_eq!(fs::read_to_string(&definition).unwrap(), value);
    }
    assert_rejected_register_profiles(
        &root,
        &owner,
        &definition,
        [
            (second.clone(), "dimension", members(5, 0)),
            (without_filter, "dimension", members(2, 0)),
            (second.clone(), "dimension", members(3, 44)),
            (second.clone(), "dimension", members(0, 3)),
            (second.clone(), "dimension", members(1, 0)),
            (
                second.replace(
                    "<EnableTotalsSliceLast>false",
                    "<EnableTotalsSliceLast>true",
                ),
                "dimension",
                members(2, 0),
            ),
            (
                second.replace("Independent", "RecorderSubordinate"),
                "dimension",
                members(2, 0),
            ),
            (second.clone(), "resource", members(0, 4)),
            (second, "attribute", members(2, 0)),
        ],
    );
}

#[test]
fn second_independent_resources_and_attributes_do_not_inherit_dimension_rules() {
    let root = fixture();
    let (definition, single) = declare_shared_reference_type(&root, "CatalogRef.Goods");
    declare_reference_members(&root, 90);
    let dimension = "<Dimension uuid='00000000-0000-4000-8000-000000000009'><Properties><Name>Code</Name></Properties></Dimension>";
    let owner = declare_codes_register(&root, dimension);
    let second=fs::read_to_string(&owner).unwrap().replace("Nonperiodical","Second").replace(
        "</WriteMode>",
        "</WriteMode><MainFilterOnPeriod>false</MainFilterOnPeriod><EnableTotalsSliceFirst>false</EnableTotalsSliceFirst><EnableTotalsSliceLast>false</EnableTotalsSliceLast>",
    );
    let composite = |catalogs, documents| {
        let mut members: Vec<String> = (0..catalogs - 1)
            .map(|i| format!("CatalogRef.Member{:02}", 2 * i))
            .collect();
        members.extend((0..documents).map(|i| format!("DocumentRef.Member{:02}", 2 * i + 1)));
        append_named_reference_members(
            &single,
            &members.iter().map(String::as_str).collect::<Vec<_>>(),
        )
    };
    let mixed = composite(7, 44);
    let cat2 = composite(2, 0);
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    for (kind, value) in [
        ("resource", &single),
        ("resource", &mixed),
        ("attribute", &cat2),
    ] {
        fs::write(&owner, &second).unwrap();
        fs::write(&definition, value).unwrap();
        assert!(register_offers_shared_type(&root, kind));
        let mut args = NAMED_DIMENSION_ARGS.to_vec();
        args[1] = kind;
        let plan = json_output(&root, "en", &args, None, true);
        assert_eq!(fs::read_to_string(&owner).unwrap(), second);
        if value == &mixed {
            assert_eq!(
                plan["result"]["prepared"]["referenceSnapshots"]
                    .as_object()
                    .unwrap()
                    .len(),
                51
            );
        }
        fs::write(&definition, format!("{value}<!-- stale -->")).unwrap();
        json_output(&root, "en", &apply, Some(&plan), false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), second);
        fs::write(&definition, value).unwrap();
        json_output(&root, "en", &apply, Some(&plan), true);
        let after = fs::read_to_string(&owner).unwrap();
        assert!(after.contains("<v8:TypeSet>cfg:DefinedType.SharedReference</v8:TypeSet>"));
        assert!(after.contains(dimension));
        assert_eq!(fs::read_to_string(&definition).unwrap(), *value);
    }
    assert_rejected_register_profiles(
        &root,
        &owner,
        &definition,
        [
            (second.clone(), "resource", cat2.clone()),
            (second.clone(), "resource", composite(6, 45)),
            (second.clone(), "attribute", single.clone()),
            (second.clone(), "attribute", mixed.clone()),
            (
                second.replace(">Second<", ">Day<"),
                "attribute",
                cat2.clone(),
            ),
            (
                second.replace("<MainFilterOnPeriod>false", "<MainFilterOnPeriod>true"),
                "attribute",
                cat2.clone(),
            ),
            (second.clone(), "dimension", mixed),
            (
                second.replace("<MainFilterOnPeriod>false", "<MainFilterOnPeriod>true"),
                "resource",
                single.clone(),
            ),
            (
                second.replace(
                    "<EnableTotalsSliceFirst>false",
                    "<EnableTotalsSliceFirst>true",
                ),
                "resource",
                single.clone(),
            ),
            (
                second.replace("Independent", "RecorderSubordinate"),
                "attribute",
                cat2,
            ),
            (second.replace(">Second<", ">Day<"), "resource", single),
        ],
    );
}

fn period_named_decimal(digits: u32, fraction: u32, sign: &str) -> String {
    descriptor(
        "DefinedType",
        "SharedReference",
        6,
        &format!(
            "<Type><v8:Type>xs:decimal</v8:Type><v8:NumberQualifiers><v8:Digits>{digits}</v8:Digits><v8:FractionDigits>{fraction}</v8:FractionDigits><v8:AllowedSign>{sign}</v8:AllowedSign></v8:NumberQualifiers></Type>"
        ),
        "",
    )
}
fn period_named_string(length: u32, allowed: &str) -> String {
    descriptor(
        "DefinedType",
        "SharedReference",
        6,
        &format!(
            "<Type><v8:Type>xs:string</v8:Type><v8:StringQualifiers><v8:Length>{length}</v8:Length><v8:AllowedLength>{allowed}</v8:AllowedLength></v8:StringQualifiers></Type>"
        ),
        "",
    )
}
fn assert_named_period_creation(
    root: &TestDir,
    owner: &std::path::Path,
    definition: &std::path::Path,
    base: &str,
    kind: &str,
    value: &str,
    dimension: &str,
) {
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    fs::write(owner, base).unwrap();
    fs::write(definition, value).unwrap();
    assert!(register_offers_shared_type(root, kind));
    let mut args = NAMED_DIMENSION_ARGS.to_vec();
    args[1] = kind;
    let plan = json_output(root, "en", &args, None, true);
    assert_eq!(fs::read_to_string(owner).unwrap(), base);
    fs::write(definition, format!("{value}<!-- stale -->")).unwrap();
    json_output(root, "en", &apply, Some(&plan), false);
    assert_eq!(fs::read_to_string(owner).unwrap(), base);
    fs::write(definition, value).unwrap();
    json_output(root, "en", &apply, Some(&plan), true);
    let after = fs::read_to_string(owner).unwrap();
    assert!(after.contains("<v8:TypeSet>cfg:DefinedType.SharedReference</v8:TypeSet>"));
    assert!(after.contains(dimension));
    assert_eq!(fs::read_to_string(definition).unwrap(), value);
}

#[test]
fn independent_month_and_day_fields_preserve_exact_period_and_totals_profiles() {
    let root = fixture();
    let (definition, single) = declare_shared_reference_type(&root, "CatalogRef.Goods");
    declare_reference_members(&root, 10);
    let dimension = "<Dimension uuid='00000000-0000-4000-8000-000000000009'><Properties><Name>Code</Name></Properties></Dimension>";
    let owner = declare_codes_register(&root, dimension);
    let month = fs::read_to_string(&owner).unwrap().replace("Nonperiodical", "Month").replace(
        "</WriteMode>",
        "</WriteMode><MainFilterOnPeriod>true</MainFilterOnPeriod><EnableTotalsSliceFirst>false</EnableTotalsSliceFirst><EnableTotalsSliceLast>false</EnableTotalsSliceLast>",
    );
    let day = month.replace(">Month<", ">Day<");
    let day_total = day.replace(
        "<EnableTotalsSliceLast>false",
        "<EnableTotalsSliceLast>true",
    );
    let cats = |count| {
        let members: Vec<String> = (0..count - 1)
            .map(|i| format!("CatalogRef.Member{:02}", 2 * i))
            .collect();
        append_named_reference_members(
            &single,
            &members.iter().map(String::as_str).collect::<Vec<_>>(),
        )
    };
    for (base, kind, value) in [
        (&month, "dimension", cats(2)),
        (&month, "resource", cats(5)),
        (
            &month,
            "resource",
            period_named_decimal(15, 2, "Nonnegative"),
        ),
        (&day, "resource", period_named_string(150, "Variable")),
        (
            &day_total,
            "resource",
            period_named_decimal(10, 4, "Nonnegative"),
        ),
    ] {
        assert_named_period_creation(&root, &owner, &definition, base, kind, &value, dimension);
    }
    assert_rejected_register_profiles(
        &root,
        &owner,
        &definition,
        [
            (month.clone(), "dimension", single.clone()),
            (month.clone(), "dimension", cats(3)),
            (month.clone(), "resource", cats(4)),
            (
                month.clone(),
                "resource",
                period_named_decimal(15, 2, "Any"),
            ),
            (
                month.clone(),
                "resource",
                period_named_decimal(10, 4, "Nonnegative"),
            ),
            (
                month.replace("<MainFilterOnPeriod>true", "<MainFilterOnPeriod>false"),
                "resource",
                cats(5),
            ),
            (
                month.replace(
                    "<EnableTotalsSliceLast>false",
                    "<EnableTotalsSliceLast>true",
                ),
                "dimension",
                cats(2),
            ),
            (
                day.clone(),
                "resource",
                period_named_string(149, "Variable"),
            ),
            (day.clone(), "resource", period_named_string(150, "Fixed")),
            (day, "resource", period_named_decimal(10, 4, "Nonnegative")),
            (
                day_total.clone(),
                "resource",
                period_named_string(150, "Variable"),
            ),
            (
                day_total.clone(),
                "resource",
                period_named_decimal(10, 4, "Any"),
            ),
            (
                day_total.replace(
                    "<EnableTotalsSliceFirst>false",
                    "<EnableTotalsSliceFirst>true",
                ),
                "resource",
                period_named_decimal(10, 4, "Nonnegative"),
            ),
            (day_total, "dimension", cats(2)),
        ],
    );
}

#[test]
fn second_recorder_resource_requires_single_catalog_and_exact_flags() {
    let root = fixture();
    let (definition, single) = declare_shared_reference_type(&root, "CatalogRef.Goods");
    declare_reference_members(&root, 2);
    let dimension = "<Dimension uuid='00000000-0000-4000-8000-000000000009'><Properties><Name>Code</Name></Properties></Dimension>";
    let owner = declare_codes_register(&root, dimension);
    let second = fs::read_to_string(&owner).unwrap()
        .replace("Nonperiodical", "Second").replace("Independent", "RecorderSubordinate")
        .replace("</WriteMode>", "</WriteMode><MainFilterOnPeriod>false</MainFilterOnPeriod><EnableTotalsSliceFirst>false</EnableTotalsSliceFirst><EnableTotalsSliceLast>false</EnableTotalsSliceLast>");
    assert_named_period_creation(
        &root,
        &owner,
        &definition,
        &second,
        "resource",
        &single,
        dimension,
    );
    assert_rejected_register_profiles(
        &root,
        &owner,
        &definition,
        [
            (
                second.clone(),
                "resource",
                append_named_reference_members(&single, &["CatalogRef.Member00"]),
            ),
            (
                second.clone(),
                "resource",
                single.replace("CatalogRef.Goods", "DocumentRef.Sale"),
            ),
            (second.clone(), "dimension", single.clone()),
            (second.clone(), "attribute", single.clone()),
            (
                second.replace("<MainFilterOnPeriod>false", "<MainFilterOnPeriod>true"),
                "resource",
                single.clone(),
            ),
            (
                second.replace(
                    "<EnableTotalsSliceFirst>false",
                    "<EnableTotalsSliceFirst>true",
                ),
                "resource",
                single.clone(),
            ),
            (
                second.replace(
                    "<EnableTotalsSliceLast>false",
                    "<EnableTotalsSliceLast>true",
                ),
                "resource",
                single,
            ),
        ],
    );
}

#[test]
fn periodic_recorder_dimensions_require_proven_period_and_key_shapes() {
    let root = fixture();
    let (definition, single) = declare_shared_reference_type(&root, "CatalogRef.Goods");
    declare_reference_members(&root, 50);
    let dimension = "<Dimension uuid='00000000-0000-4000-8000-000000000009'><Properties><Name>Code</Name></Properties></Dimension>";
    let owner = declare_codes_register(&root, dimension);
    let day=fs::read_to_string(&owner).unwrap().replace("Independent","RecorderSubordinate").replace("Nonperiodical","Day").replace(
        "</WriteMode>","</WriteMode><MainFilterOnPeriod>false</MainFilterOnPeriod><EnableTotalsSliceFirst>false</EnableTotalsSliceFirst><EnableTotalsSliceLast>false</EnableTotalsSliceLast>",
    );
    let position = day.replace(">Day<", ">RecorderPosition<");
    let docs = |count| {
        let members: Vec<String> = (0..count - 1)
            .map(|i| format!("DocumentRef.Member{:02}", 2 * i + 1))
            .collect();
        append_named_reference_members(
            &single.replace("CatalogRef.Goods", "DocumentRef.Sale"),
            &members.iter().map(String::as_str).collect::<Vec<_>>(),
        )
    };
    let cats = append_named_reference_members(&single, &["CatalogRef.Member00"]);
    let mixed = append_named_reference_members(&single, &["DocumentRef.Sale"]);
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    for (base, value) in [
        (&position, single.clone()),
        (&position, cats.clone()),
        (&position, docs(25)),
        (&position, mixed.clone()),
        (&day, single.clone()),
        (&day, docs(3)),
    ] {
        fs::write(&owner, base).unwrap();
        fs::write(&definition, &value).unwrap();
        assert!(register_offers_shared_type(&root, "dimension"));
        let plan = json_output(&root, "en", NAMED_DIMENSION_ARGS, None, true);
        assert_eq!(fs::read_to_string(&owner).unwrap(), *base);
        fs::write(&definition, format!("{value}<!-- stale -->")).unwrap();
        json_output(&root, "en", &apply, Some(&plan), false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), *base);
        fs::write(&definition, &value).unwrap();
        json_output(&root, "en", &apply, Some(&plan), true);
        let after = fs::read_to_string(&owner).unwrap();
        assert!(after.contains("<v8:TypeSet>cfg:DefinedType.SharedReference</v8:TypeSet>"));
        assert!(after.contains(dimension));
        assert_eq!(fs::read_to_string(&definition).unwrap(), value);
    }
    assert_rejected_register_profiles(
        &root,
        &owner,
        &definition,
        [
            (day.clone(), "dimension", cats),
            (day.clone(), "dimension", docs(25)),
            (position.clone(), "dimension", docs(3)),
            (position.clone(), "dimension", docs(1)),
            (
                day.replace("<MainFilterOnPeriod>false", "<MainFilterOnPeriod>true"),
                "dimension",
                single.clone(),
            ),
            (
                day.replace(
                    "<EnableTotalsSliceLast>false",
                    "<EnableTotalsSliceLast>true",
                ),
                "dimension",
                single.clone(),
            ),
            (
                position.replace(">RecorderPosition<", ">Month<"),
                "dimension",
                mixed,
            ),
            (day.clone(), "attribute", single.clone()),
            (day, "resource", single),
        ],
    );
}

const DIRECT_RESOURCE_DIMENSION: &str = "<Dimension uuid='00000000-0000-4000-8000-000000000009'><Properties><Name>Code</Name></Properties></Dimension>";

fn direct_resource_fixture_222() -> (TestDir, std::path::PathBuf) {
    let root = fixture();
    declare_enum(&root);
    declare_exchange_account_types(&root);
    let source = root.0.join("src");
    let owner = declare_codes_register(&root, DIRECT_RESOURCE_DIMENSION);
    for path in [
        &source.join("Configuration.xml"),
        &source.join("Catalogs/Goods.xml"),
        &source.join("Documents/Sale.xml"),
        &owner,
    ] {
        fs::write(
            path,
            fs::read_to_string(path).unwrap().replace("2.20", "2.22"),
        )
        .unwrap();
    }
    (root, owner)
}

#[test]
fn xml_222_direct_resources_only_offer_native_verified_types() {
    let (root, owner) = direct_resource_fixture_222();
    let before = fs::read_to_string(&owner).unwrap();
    let schema = json_output(&root, "en", DIRECT_RESOURCE_SCHEMA, None, true);
    assert_eq!(schema["result"]["writable"], true);
    assert_eq!(
        schema["result"]["capabilities"]["primitiveTypes"]
            .as_array()
            .unwrap()
            .len(),
        4
    );
    let references = schema["result"]["references"].as_array().unwrap();
    assert_eq!(references.len(), 2);
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    for (args, marker) in [
        (vec!["--type", "boolean"], "<v8:Type>xs:boolean</v8:Type>"),
        (
            vec!["--type", "string", "--length", "0"],
            "<v8:Length>0</v8:Length>",
        ),
        (
            vec!["--type", "string", "--length", "1024"],
            "<v8:Length>1024</v8:Length>",
        ),
        (
            vec!["--type", "string", "--length", "100", "--fixed-length"],
            "<v8:AllowedLength>Fixed</v8:AllowedLength>",
        ),
        (
            vec![
                "--type",
                "number",
                "--digits",
                "38",
                "--fraction-digits",
                "38",
                "--nonnegative",
            ],
            "<v8:FractionDigits>38</v8:FractionDigits>",
        ),
        (
            vec!["--type", "date", "--date-fractions", "time"],
            "<v8:DateFractions>Time</v8:DateFractions>",
        ),
        (
            vec!["--type", "reference", "--reference", "catalog:Goods"],
            "<v8:Type>cfg:CatalogRef.Goods</v8:Type>",
        ),
        (
            vec!["--type", "reference", "--reference", "document:Sale"],
            "<v8:Type>cfg:DocumentRef.Sale</v8:Type>",
        ),
    ] {
        fs::write(&owner, &before).unwrap();
        let args = direct_resource_args(&args);
        let plan = json_output(&root, "en", &args, None, true);
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        json_output(&root, "en", &apply, Some(&plan), true);
        let after = fs::read_to_string(&owner).unwrap();
        assert!(after.contains(marker) && after.contains(DIRECT_RESOURCE_DIMENSION));
        assert!(after.contains("<Indexing>DontIndex</Indexing>"));
        assert!(!after.contains("TypeSet"));
    }
}

#[test]
fn xml_222_direct_resources_reject_outside_profile_and_stale_sources() {
    let (root, owner) = direct_resource_fixture_222();
    let source = root.0.join("src");
    let before = fs::read_to_string(&owner).unwrap();
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    for args in [
        vec!["--type", "reference", "--reference", "enum:Status"],
        vec![
            "--type",
            "reference",
            "--reference",
            "chart-of-accounts:Accounts",
        ],
        vec![
            "--type",
            "reference",
            "--reference",
            "exchange-plan:Exchange0",
        ],
        vec!["--type", "number", "--digits", "0"],
        vec!["--type", "string", "--length", "1025"],
    ] {
        json_output(&root, "en", &direct_resource_args(&args), None, false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
    }
    for kind in ["dimension", "attribute"] {
        let mut args = direct_resource_args(&["--type", "boolean"]);
        args[1] = kind;
        json_output(&root, "en", &args, None, false);
        let mut args =
            direct_resource_args(&["--type", "reference", "--reference", "catalog:Goods"]);
        args[1] = kind;
        json_output(&root, "en", &args, None, false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
    }
    let target = source.join("Catalogs/Goods.xml");
    let target_before = fs::read_to_string(&target).unwrap();
    let args = direct_resource_args(&["--type", "reference", "--reference", "catalog:Goods"]);
    let plan = json_output(&root, "en", &args, None, true);
    for other in [
        target_before.replace("2.22", "2.20"),
        target_before.replace(
            "</Properties>",
            "<ObjectBelonging>Adopted</ObjectBelonging></Properties>",
        ),
    ] {
        fs::write(&target, other).unwrap();
        json_output(&root, "en", &args, None, false);
        json_output(&root, "en", &apply, Some(&plan), false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
    }
    fs::write(&target, target_before).unwrap();
    let args = direct_resource_args(&["--type", "boolean"]);
    let plan = json_output(&root, "en", &args, None, true);
    let config = source.join("Configuration.xml");
    let config_before = fs::read_to_string(&config).unwrap();
    fs::write(&config, config_before.replace("2.22", "2.20")).unwrap();
    json_output(&root, "en", &args, None, false);
    json_output(&root, "en", &apply, Some(&plan), false);
    assert_eq!(fs::read_to_string(&owner).unwrap(), before);
}

#[test]
fn xml_222_register_fields_require_exact_same_version_reference_profiles() {
    let root = fixture();
    let source = root.0.join("src");
    let (definition, single) = declare_shared_reference_type(&root, "CatalogRef.Goods");
    declare_reference_members(&root, 2);
    let dim = "<Dimension uuid='00000000-0000-4000-8000-000000000009'><Properties><Name>Code</Name></Properties></Dimension>";
    let owner = declare_codes_register(&root, dim);
    let doc = source.join("Documents/Sale.xml");
    set_register_fixture_version_222(&source, &owner, &definition);
    let independent = fs::read_to_string(&owner).unwrap();
    let day = independent
        .replace("Nonperiodical", "Day")
        .replace("Independent", "RecorderSubordinate");
    let day_rich = day.replace("<WriteMode>RecorderSubordinate</WriteMode>", "<WriteMode>RecorderSubordinate</WriteMode><MainFilterOnPeriod>false</MainFilterOnPeriod><EnableTotalsSliceFirst>false</EnableTotalsSliceFirst><EnableTotalsSliceLast>false</EnableTotalsSliceLast>");
    let doc_before = fs::read_to_string(&doc).unwrap();
    let single = single.replace("2.20", "2.22");
    let mixed = append_named_reference_members(&single, &["DocumentRef.Sale"]);
    let reversed = append_named_reference_members(
        &single.replace("CatalogRef.Goods", "DocumentRef.Sale"),
        &["CatalogRef.Goods"],
    );
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    for (base, kind, value) in [
        (&independent, "dimension", &single),
        (&independent, "resource", &single),
        (&independent, "attribute", &single),
        (&independent, "dimension", &mixed),
        (&independent, "resource", &mixed),
        (&independent, "attribute", &mixed),
        (&day, "resource", &reversed),
        (&day_rich, "resource", &reversed),
    ] {
        fs::write(&owner, base).unwrap();
        fs::write(&definition, value).unwrap();
        let mut args = NAMED_DIMENSION_ARGS.to_vec();
        args[1] = kind;
        assert!(register_offers_shared_type(&root, kind));
        let plan = json_output(&root, "en", &args, None, true);
        assert_eq!(fs::read_to_string(&owner).unwrap(), *base);
        if value != &single {
            assert_eq!(
                plan["result"]["prepared"]["referenceSnapshots"]
                    .as_object()
                    .unwrap()
                    .len(),
                2
            );
            fs::write(&doc, doc_before.replace("2.22", "2.20")).unwrap();
            assert!(!register_offers_shared_type(&root, kind));
            json_output(&root, "en", &args, None, false);
            json_output(&root, "en", &apply, Some(&plan), false);
            assert_eq!(fs::read_to_string(&owner).unwrap(), *base);
            fs::write(&doc, format!("{doc_before}<!-- changed -->")).unwrap();
            json_output(&root, "en", &apply, Some(&plan), false);
            assert_eq!(fs::read_to_string(&owner).unwrap(), *base);
            fs::write(&doc, &doc_before).unwrap();
        }
        json_output(&root, "en", &apply, Some(&plan), true);
        let after = fs::read_to_string(&owner).unwrap();
        assert!(after.contains("version='2.22'") || after.contains("version=\"2.22\""));
        assert!(after.contains("<v8:TypeSet>cfg:DefinedType.SharedReference</v8:TypeSet>"));
        assert!(after.contains(dim));
        assert_eq!(fs::read_to_string(&definition).unwrap(), *value);
    }
    assert_rejected_register_profiles(
        &root,
        &owner,
        &definition,
        [
            (
                independent.clone(),
                "dimension",
                single.replace("CatalogRef.Goods", "DocumentRef.Sale"),
            ),
            (
                independent.clone(),
                "resource",
                append_named_reference_members(&single, &["CatalogRef.Member00"]),
            ),
            (
                independent.clone(),
                "attribute",
                mixed.replace("2.22", "2.20"),
            ),
            (day.clone(), "resource", single.clone()),
            (day_rich.clone(), "resource", single.clone()),
            (day_rich.clone(), "dimension", mixed.clone()),
            (day_rich, "attribute", mixed.clone()),
            (day.clone(), "dimension", mixed.clone()),
            (day.clone(), "attribute", mixed.clone()),
            (day.replace("Day", "Month"), "resource", mixed.clone()),
            (
                independent.replace("Nonperiodical", "Day"),
                "resource",
                mixed,
            ),
        ],
    );
}

fn set_register_fixture_version_222(
    source: &std::path::Path,
    owner: &std::path::Path,
    definition: &std::path::Path,
) {
    for path in [
        &source.join("Configuration.xml"),
        &source.join("Catalogs/Goods.xml"),
        &source.join("Catalogs/Member00.xml"),
        &source.join("Documents/Sale.xml"),
        owner,
        definition,
    ] {
        fs::write(
            path,
            fs::read_to_string(path).unwrap().replace("2.20", "2.22"),
        )
        .unwrap();
    }
}

fn assert_rejected_register_profiles(
    root: &TestDir,
    owner: &std::path::Path,
    definition: &std::path::Path,
    rejected: impl IntoIterator<Item = (String, &'static str, String)>,
) {
    for (base, kind, value) in rejected {
        fs::write(owner, &base).unwrap();
        fs::write(definition, value).unwrap();
        let mut args = NAMED_DIMENSION_ARGS.to_vec();
        args[1] = kind;
        assert!(!register_offers_shared_type(root, kind));
        json_output(root, "en", &args, None, false);
        assert_eq!(fs::read_to_string(owner).unwrap(), base);
    }
}

fn register_offers_shared_type(root: &TestDir, kind: &str) -> bool {
    json_output(
        root,
        "en",
        &[
            "create-schema",
            "--owner",
            "information-register:Codes",
            "--kind",
            kind,
        ],
        None,
        true,
    )["result"]["references"]
        .as_array()
        .unwrap()
        .iter()
        .any(|item| item["object"] == "defined-type:SharedReference")
}

#[test]
fn direct_register_attribute_scalars_preserve_other_fields_and_reject_unproved_profiles() {
    let root = fixture();
    let dimension = "<Dimension uuid='00000000-0000-4000-8000-000000000009'><Properties><Name>Code</Name></Properties></Dimension>";
    let resource = "<Resource uuid='00000000-0000-4000-8000-000000000008'><Properties><Name>Value</Name></Properties></Resource>";
    let owner = declare_codes_register(&root, &format!("{resource}{dimension}"));
    let before = fs::read_to_string(&owner).unwrap();
    let schema_args = [
        "create-schema",
        "--owner",
        "information-register:Codes",
        "--kind",
        "attribute",
    ];
    let schema = json_output(&root, "en", &schema_args, None, true);
    let capabilities = &schema["result"]["capabilities"];
    assert_eq!(schema["result"]["writable"], true);
    assert!(
        schema["result"]["references"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["object"] == "catalog:Goods")
    );
    assert_eq!(capabilities["primitiveTypes"].as_array().unwrap().len(), 6);
    assert_eq!(capabilities["limits"]["stringLengthMin"], 0);
    assert_eq!(capabilities["limits"]["numberDigitsMin"], 1);
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    for (values, marker) in [
        (vec!["--type", "boolean"], "<v8:Type>xs:boolean</v8:Type>"),
        (
            vec!["--type", "string", "--length", "0"],
            "<v8:Length>0</v8:Length>",
        ),
        (
            vec![
                "--type",
                "number",
                "--digits",
                "38",
                "--fraction-digits",
                "38",
            ],
            "<v8:FractionDigits>38</v8:FractionDigits>",
        ),
        (
            vec!["--type", "date", "--date-fractions", "time"],
            "<v8:DateFractions>Time</v8:DateFractions>",
        ),
    ] {
        fs::write(&owner, &before).unwrap();
        let mut args = direct_resource_args(&values);
        args[1] = "attribute";
        let plan = json_output(&root, "en", &args, None, true);
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        let stale = before.replace("Nonperiodical", "Day");
        fs::write(&owner, &stale).unwrap();
        json_output(&root, "en", &apply, Some(&plan), false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), stale);
        fs::write(&owner, &before).unwrap();
        json_output(&root, "en", &apply, Some(&plan), true);
        let result = fs::read_to_string(&owner).unwrap();
        assert!(result.contains(dimension) && result.contains(resource) && result.contains(marker));
        assert!(result.contains("<Indexing>DontIndex</Indexing>") && !result.contains("TypeSet"));
    }
    fs::write(&owner, &before).unwrap();
    for values in [
        vec!["--type", "number", "--digits", "0"],
        vec!["--type", "reference", "--reference", "language:English"],
    ] {
        let mut args = direct_resource_args(&values);
        args[1] = "attribute";
        json_output(&root, "en", &args, None, false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
    }
    let mut args = direct_resource_args(&["--type", "boolean"]);
    args[1] = "attribute";
    for other in [
        before.replace("Nonperiodical", "Day"),
        before.replace("Independent", "RecorderSubordinate"),
        before.replace("2.20", "2.22"),
    ] {
        fs::write(&owner, &other).unwrap();
        let schema = json_output(&root, "en", &schema_args, None, true);
        assert_eq!(
            schema["result"]["capabilities"]["primitiveTypes"],
            json!([])
        );
        json_output(&root, "en", &args, None, false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), other);
    }
    fs::write(&owner, &before).unwrap();
    let config = root.0.join("src/Configuration.xml");
    let xml = fs::read_to_string(&config).unwrap();
    fs::write(config, xml.replace("2.20", "2.22")).unwrap();
    json_output(&root, "en", &args, None, false);
    assert_eq!(fs::read_to_string(&owner).unwrap(), before);
}

#[test]
fn register_attribute_keeps_named_profile_and_legacy_resource_schema() {
    let root = fixture();
    let (definition, single) = declare_shared_reference_type(&root, "CatalogRef.Goods");
    let members = declare_reference_members(&root, 51);
    let dimension = "<Dimension uuid='00000000-0000-4000-8000-000000000009'><Properties><Name>Code</Name></Properties></Dimension>";
    let resource = "<Resource uuid='00000000-0000-4000-8000-000000000008'><Properties><Name>Value</Name></Properties></Resource>";
    let reg = declare_codes_register(&root, &format!("{resource}{dimension}"));
    let original = fs::read_to_string(&reg).unwrap();
    let legacy = json_output(
        &root,
        "en",
        &["create-schema", "--owner", "information-register:Codes"],
        None,
        true,
    );
    assert_eq!(legacy["result"]["kinds"], json!(["resource"]));
    let schema = json_output(
        &root,
        "en",
        &[
            "create-schema",
            "--owner",
            "information-register:Codes",
            "--kind",
            "attribute",
        ],
        None,
        true,
    );
    assert_eq!(schema["result"]["kinds"], json!(["attribute"]));
    assert_eq!(
        schema["result"]["capabilities"]["primitiveTypes"]
            .as_array()
            .unwrap()
            .len(),
        6
    );
    let mut args = NAMED_DIMENSION_ARGS.to_vec();
    args[1] = "attribute";
    let mut direct = args.clone();
    direct[9] = "catalog:Goods";
    let direct_plan = json_output(&root, "en", &direct, None, true);
    assert!(direct_plan["result"]["prepared"]["referenceSnapshots"]["catalog:Goods"].is_string());
    assert_eq!(fs::read_to_string(&reg).unwrap(), original);
    for invalid in [
        original.replace("Nonperiodical", "Day"),
        original.replace("Independent", "RecorderSubordinate"),
        original.replace("2.20", "2.22"),
    ] {
        fs::write(&reg, &invalid).unwrap();
        json_output(&root, "en", &args, None, false);
        assert_eq!(fs::read_to_string(&reg).unwrap(), invalid);
    }
    fs::write(&reg, &original).unwrap();
    let extra: Vec<_> = members.iter().map(|(name, _, _)| name.as_str()).collect();
    fs::write(&definition, append_named_reference_members(&single, &extra)).unwrap();
    json_output(&root, "en", &args, None, false);
    let named = append_named_reference_members(&single, &extra[..50]);
    fs::write(&definition, &named).unwrap();
    let plan = json_output(&root, "en", &args, None, true);
    let snapshots = plan["result"]["prepared"]["referenceSnapshots"]
        .as_object()
        .unwrap();
    assert_eq!(snapshots.len(), 51);
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    let (_, last_id, last) = &members[49];
    let mut stripped = plan.clone();
    stripped["result"]["prepared"]["referenceSnapshots"]
        .as_object_mut()
        .unwrap()
        .remove(last_id);
    json_output(&root, "en", &apply, Some(&stripped), false);
    let old = fs::read_to_string(last).unwrap();
    fs::write(last, format!("{old}<!-- external -->")).unwrap();
    json_output(&root, "en", &apply, Some(&plan), false);
    assert_eq!(fs::read_to_string(&reg).unwrap(), original);
    fs::write(last, old).unwrap();
    json_output(&root, "en", &apply, Some(&plan), true);
    let after = fs::read_to_string(reg).unwrap();
    assert!(after.contains("cfg:DefinedType.SharedReference"));
    assert!(after.contains("<Indexing>DontIndex</Indexing>"));
    assert!(after.contains("<FillChecking>DontCheck</FillChecking>"));
    assert!(after.find(resource).unwrap() < after.find("<Name>Buyer</Name>").unwrap());
    assert!(after.find("<Name>Buyer</Name>").unwrap() < after.find(dimension).unwrap());
    assert_eq!(fs::read_to_string(definition).unwrap(), named);
}

#[test]
fn indexed_resource_workflow_and_attribute_enum_profiles_respect_boundaries() {
    let root = fixture();
    let source = root.0.join("src");
    let (definition, single) = declare_shared_reference_type(&root, "CatalogRef.Goods");
    declare_enum(&root);
    declare_same_name_workflow(&source);
    fs::write(
        source.join("Tasks/Shared.xml"),
        descriptor("Task", "Shared", 7, "", ""),
    )
    .unwrap();
    fs::write(
        source.join("BusinessProcesses/Shared.xml"),
        descriptor(
            "BusinessProcess",
            "Shared",
            8,
            "<Task>Task.Shared</Task>",
            "",
        ),
    )
    .unwrap();
    let reg = declare_codes_register(&root, "");
    let original = fs::read_to_string(&reg).unwrap();
    let refs = declare_reference_members(&root, 366);
    let mut resource_args = NAMED_DIMENSION_ARGS.to_vec();
    resource_args[1] = "resource";
    let mut attribute_args = NAMED_DIMENSION_ARGS.to_vec();
    attribute_args[1] = "attribute";
    let mut workflow: Vec<_> = refs
        .iter()
        .take(363)
        .map(|(name, _, _)| name.as_str())
        .collect();
    workflow.extend(["TaskRef.Shared", "BusinessProcessRef.Shared"]);
    let named = append_named_reference_members(&single, &workflow);
    for invalid in [
        append_named_reference_members(&named, &[refs[363].0.as_str()]),
        named.replace("TaskRef.Shared", "EnumRef.Status"),
    ] {
        fs::write(&definition, invalid).unwrap();
        json_output(&root, "en", &resource_args, None, false);
        assert_eq!(fs::read_to_string(&reg).unwrap(), original);
    }
    fs::write(&definition, &named).unwrap();
    let plan = json_output(&root, "en", &resource_args, None, true);
    let snapshots = plan["result"]["prepared"]["referenceSnapshots"]
        .as_object()
        .unwrap();
    assert_eq!(snapshots.len(), 366);
    assert!(snapshots["task:Shared"].is_string());
    json_output(&root, "en", &attribute_args, None, false);
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    json_output(&root, "en", &apply, Some(&plan), true);
    fs::write(&reg, &original).unwrap();
    let mut mixed: Vec<_> = refs
        .iter()
        .filter(|(name, _, _)| name.starts_with("CatalogRef."))
        .take(6)
        .map(|(name, _, _)| name.as_str())
        .collect();
    mixed.extend(
        refs.iter()
            .filter(|(name, _, _)| name.starts_with("DocumentRef."))
            .take(8)
            .map(|(name, _, _)| name.as_str()),
    );
    mixed.push("EnumRef.Status");
    let named = append_named_reference_members(&single, &mixed);
    fs::write(&definition, &named).unwrap();
    let plan = json_output(&root, "en", &attribute_args, None, true);
    assert_eq!(
        plan["result"]["prepared"]["referenceSnapshots"]
            .as_object()
            .unwrap()
            .len(),
        16
    );
    json_output(&root, "en", &resource_args, None, false);
    json_output(&root, "en", &apply, Some(&plan), true);
    assert!(
        fs::read_to_string(reg)
            .unwrap()
            .contains("cfg:DefinedType.SharedReference")
    );
}

#[test]
fn special_register_types_are_exact_single_native_core_values() {
    let root = fixture();
    let owner = declare_codes_register(&root, "");
    let before = fs::read_to_string(&owner).unwrap();
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    for kind in ["dimension", "resource", "attribute"] {
        fs::write(&owner, &before).unwrap();
        let schema_args = [
            "create-schema",
            "--owner",
            "information-register:Codes",
            "--kind",
            kind,
        ];
        let schema = json_output(&root, "ru", &schema_args, None, true);
        let choices = schema["result"]["capabilities"]["primitiveTypes"]
            .as_array()
            .unwrap();
        assert!(
            choices.iter().any(
                |choice| choice["default"]["kind"] == "uuid" && choice["key"]["name"] == "UUID"
            )
        );
        assert_eq!(
            choices
                .iter()
                .any(|choice| choice["default"]["kind"] == "valueStorage"),
            kind != "dimension"
        );
        for (cli, wire, xml) in [
            ("uuid", "uuid", "UUID"),
            ("value-storage", "valueStorage", "ValueStorage"),
        ] {
            fs::write(&owner, &before).unwrap();
            let supported = kind != "dimension" || wire == "uuid";
            let mut args = direct_resource_args(&["--type", cli]);
            args[1] = kind;
            let plan = json_output(&root, "en", &args, None, supported);
            assert_eq!(fs::read_to_string(&owner).unwrap(), before);
            let request = json!({"schemaVersion":1,"request":{"owner":"information-register:Codes","snapshot":schema["result"]["snapshot"],"kind":kind,"name":"Special","types":[{"kind":wire}]}});
            let json_plan = json_output(&root, "ru", &preview, Some(&request), supported);
            for types in [
                json!([{"kind":wire},{"kind":"boolean"}]),
                json!([{"kind":wire,"length":9}]),
            ] {
                let mut invalid = request.clone();
                invalid["request"]["types"] = types;
                json_output(&root, "en", &preview, Some(&invalid), false);
                assert_eq!(fs::read_to_string(&owner).unwrap(), before);
            }
            if supported {
                assert_eq!(
                    plan["result"]["prepared"]["request"]["types"],
                    json!([{"kind":wire}])
                );
                json_output(&root, "en", &apply, Some(&json_plan), true);
                let after = fs::read_to_string(&owner).unwrap();
                assert!(after.contains(&format!("<v8:Type>v8:{xml}</v8:Type>")));
                assert!(after.contains("<Indexing>DontIndex</Indexing>"));
                assert!(!after.contains("TypeSet"));
            }
        }
    }
    fs::write(&owner, &before).unwrap();
    let config = root.0.join("src/Configuration.xml");
    let source = fs::read_to_string(&config).unwrap();
    fs::write(&config, source.replace("2.20", "2.22")).unwrap();
    let args = direct_resource_args(&["--type", "uuid"]);
    json_output(&root, "en", &args, None, false);
    assert_eq!(fs::read_to_string(&owner).unwrap(), before);
}

#[test]
fn special_object_attributes_and_columns_have_native_optional_fill_check() {
    for (wire, cli) in [("uuid", "uuid"), ("valueStorage", "value-storage")] {
        check_fill_for_new_field_created(
            |_| {},
            |root, owner| {
                let schema =
                    json_output(root, "en", &["create-schema", "--owner", owner], None, true);
                assert!(
                    schema["result"]["capabilities"]["primitiveTypes"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|choice| choice["default"]["kind"] == wire
                            && choice["singleOnly"] == true)
                );
                let input = json!({"schemaVersion":1,"request":{"owner":owner,"snapshot":schema["result"]["snapshot"],"kind":"attribute","name":"NewField","types":[{"kind":wire},{"kind":"boolean"}]}});
                json_output(
                    root,
                    "en",
                    &[
                        "add",
                        "--input",
                        "-",
                        "--dry-run",
                        "--no-input",
                        "--format",
                        "json",
                    ],
                    Some(&input),
                    false,
                );
                json_output(
                    root,
                    "en",
                    &[
                        "add",
                        "attribute",
                        "--owner",
                        owner,
                        "--name",
                        "NewField",
                        "--type",
                        cli,
                        "--no-input",
                        "--format",
                        "json",
                    ],
                    None,
                    true,
                );
            },
        );
    }
}

#[test]
fn special_object_attributes_require_exact_configuration_version() {
    let root = fixture();
    let path = root.0.join("src/Documents/Sale.xml");
    let before = fs::read_to_string(&path).unwrap();
    let config = root.0.join("src/Configuration.xml");
    let content = fs::read_to_string(&config).unwrap();
    fs::write(&config, content.replace("2.20", "2.22")).unwrap();
    for wire in ["uuid", "valueStorage"] {
        let schema = json_output(
            &root,
            "en",
            &["create-schema", "--owner", "document:Sale"],
            None,
            true,
        );
        assert!(
            !schema["result"]["capabilities"]["primitiveTypes"]
                .as_array()
                .unwrap()
                .iter()
                .any(|choice| choice["default"]["kind"] == wire)
        );
        let input = json!({"schemaVersion":1,"request":{"owner":"document:Sale","snapshot":schema["result"]["snapshot"],"kind":"attribute","name":"NewField","types":[{"kind":wire}]}});
        json_output(
            &root,
            "en",
            &[
                "add",
                "--input",
                "-",
                "--dry-run",
                "--no-input",
                "--format",
                "json",
            ],
            Some(&input),
            false,
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
    }
}

#[test]
fn recorder_direct_numbers_require_verified_period_flags_not_named_types() {
    let root = fixture();
    let owner = declare_codes_register(&root, "");
    let base = fs::read_to_string(&owner).unwrap().replace("Independent", "RecorderSubordinate").replace("</WriteMode>", "</WriteMode><MainFilterOnPeriod>false</MainFilterOnPeriod><EnableTotalsSliceFirst>false</EnableTotalsSliceFirst><EnableTotalsSliceLast>false</EnableTotalsSliceLast>");
    let args = direct_resource_args(&[
        "--type",
        "number",
        "--digits",
        "15",
        "--fraction-digits",
        "2",
        "--nonnegative",
    ]);
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    for period in [
        "Nonperiodical",
        "Day",
        "Month",
        "RecorderPosition",
        "Second",
    ] {
        let before = base.replace("Nonperiodical", period);
        fs::write(&owner, &before).unwrap();
        let schema = json_output(&root, "en", DIRECT_RESOURCE_SCHEMA, None, true);
        let choices = schema["result"]["capabilities"]["primitiveTypes"]
            .as_array()
            .unwrap();
        assert_eq!(choices.len(), 4);
        assert!(
            choices
                .iter()
                .any(|choice| choice["default"]["kind"] == "number")
        );
        assert!(
            choices
                .iter()
                .any(|choice| choice["default"]["kind"] == "date")
        );
        assert_eq!(schema["result"]["writable"], true);
        assert_eq!(
            schema["result"]["capabilities"]["limits"]["numberDigitsMin"],
            1
        );
        for values in [
            vec!["--type", "string", "--length", "10", "--fixed-length"],
            vec!["--type", "number", "--digits", "0"],
            vec![
                "--type",
                "number",
                "--digits",
                "1",
                "--fraction-digits",
                "2",
            ],
        ] {
            json_output(&root, "en", &direct_resource_args(&values), None, false);
            assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        }
        let plan = json_output(&root, "en", &args, None, true);
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        assert!(
            plan["result"]["prepared"]
                .get("definedTypeSnapshot")
                .is_none()
        );
        json_output(&root, "en", &apply, Some(&plan), true);
        let after = fs::read_to_string(&owner).unwrap();
        assert!(
            after.contains("<v8:Type>xs:decimal</v8:Type>")
                && after.contains("<v8:AllowedSign>Nonnegative</v8:AllowedSign>")
        );
        assert!(!after.contains("TypeSet"));
    }
    for marker in [
        "MainFilterOnPeriod",
        "EnableTotalsSliceFirst",
        "EnableTotalsSliceLast",
    ] {
        let changed = base.replace(&format!("<{marker}>false"), &format!("<{marker}>true"));
        fs::write(&owner, &changed).unwrap();
        json_output(&root, "en", &args, None, false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), changed);
    }
    fs::write(&owner, &base).unwrap();
    let config = root.0.join("src/Configuration.xml");
    let source = fs::read_to_string(&config).unwrap();
    fs::write(&config, source.replace("2.20", "2.22")).unwrap();
    json_output(&root, "en", &args, None, false);
    assert_eq!(fs::read_to_string(&owner).unwrap(), base);
}

#[test]
fn recorder_direct_dates_require_exact_owner_and_root_profiles() {
    let root = fixture();
    let owner = declare_codes_register(&root, "");
    let config = root.0.join("src/Configuration.xml");
    let configuration = fs::read_to_string(&config).unwrap();
    let base = fs::read_to_string(&owner).unwrap().replace("Independent", "RecorderSubordinate").replace("</WriteMode>", "</WriteMode><MainFilterOnPeriod>false</MainFilterOnPeriod><EnableTotalsSliceFirst>false</EnableTotalsSliceFirst><EnableTotalsSliceLast>false</EnableTotalsSliceLast>");
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    for period in [
        "Nonperiodical",
        "Day",
        "Month",
        "RecorderPosition",
        "Second",
    ] {
        let before = base.replace(">Nonperiodical<", &format!(">{period}<"));
        for (fractions, native) in [
            ("date", "Date"),
            ("time", "Time"),
            ("date-time", "DateTime"),
        ] {
            fs::write(&owner, &before).unwrap();
            let schema = json_output(&root, "en", DIRECT_RESOURCE_SCHEMA, None, true);
            let choices = schema["result"]["capabilities"]["primitiveTypes"]
                .as_array()
                .unwrap();
            assert_eq!(choices.len(), 4);
            assert!(
                choices
                    .iter()
                    .any(|choice| choice["default"]["kind"] == "date")
            );
            let args = direct_resource_args(&["--type", "date", "--date-fractions", fractions]);
            let plan = json_output(&root, "en", &args, None, true);
            assert_eq!(fs::read_to_string(&owner).unwrap(), before);
            let stale = format!("{before}<!-- stale -->");
            fs::write(&owner, &stale).unwrap();
            json_output(&root, "en", &apply, Some(&plan), false);
            assert_eq!(fs::read_to_string(&owner).unwrap(), stale);
            fs::write(&owner, &before).unwrap();
            json_output(&root, "en", &apply, Some(&plan), true);
            let after = fs::read_to_string(&owner).unwrap();
            assert!(
                after.contains("<v8:Type>xs:dateTime</v8:Type>")
                    && after.contains(&format!("<v8:DateFractions>{native}</v8:DateFractions>"))
                    && after.contains("<Indexing>DontIndex</Indexing>")
                    && !after.contains("TypeSet")
            );
        }
    }
    let args = direct_resource_args(&["--type", "date"]);
    for invalid in [
        base.replace("MainFilterOnPeriod>false", "MainFilterOnPeriod>true"),
        base.replace(
            "EnableTotalsSliceFirst>false",
            "EnableTotalsSliceFirst>true",
        ),
        base.replace("EnableTotalsSliceLast>false", "EnableTotalsSliceLast>true"),
        base.replace("2.20", "2.22"),
        base.replace(">Nonperiodical<", ">Year<"),
    ] {
        fs::write(&owner, &invalid).unwrap();
        json_output(&root, "en", &args, None, false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), invalid);
    }
    fs::write(&owner, &base).unwrap();
    fs::write(&config, configuration.replace("2.20", "2.22")).unwrap();
    json_output(&root, "en", &args, None, false);
    assert_eq!(fs::read_to_string(&owner).unwrap(), base);
}

#[test]
fn xml_220_recorder_nonperiodical_composite_dimensions_exact_members() {
    let root = fixture();
    let refs = declare_reference_members(&root, 66);
    let owner = declare_codes_register(&root, DIRECT_RESOURCE_DIMENSION);
    let before = periodic_attribute_xml(
        &fs::read_to_string(&owner).unwrap(),
        "RecorderSubordinate",
        "Nonperiodical",
        [false; 3],
    );
    fs::write(&owner, &before).unwrap();
    let query = [
        "create-schema",
        "--owner",
        "information-register:Codes",
        "--kind",
        "dimension",
    ];
    let schema = json_output(&root, "en", &query, None, true);
    let groups = schema["result"]["capabilities"]["sameFamilyReferenceCombinations"]
        .as_array()
        .unwrap();
    assert_eq!(groups.len(), 2);
    for group in groups {
        assert_eq!(
            group["maxMembers"],
            if group["kind"] == "Document" { 32 } else { 4 }
        );
    }
    let docs: Vec<_> = refs
        .iter()
        .filter(|(_, id, _)| id.starts_with("document:"))
        .collect();
    let cats: Vec<_> = refs
        .iter()
        .filter(|(_, id, _)| id.starts_with("catalog:"))
        .collect();
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    let mut request = json!({"schemaVersion":1,"request":{"owner":"information-register:Codes","snapshot":schema["result"]["snapshot"],"kind":"dimension","name":"Composite","types":[]}});
    for (members, count) in [(&docs, 1), (&docs, 2), (&docs, 32), (&cats, 2), (&cats, 4)] {
        request["request"]["types"] = json!(
            members[..count]
                .iter()
                .map(|(_, id, _)| json!({"kind":"reference","object":id}))
                .collect::<Vec<_>>()
        );
        let plan = json_output(&root, "en", &preview, Some(&request), true);
        let fragment = plan["result"]["changes"][0]["replacement"]
            .as_str()
            .unwrap();
        assert_eq!(fragment.matches("<v8:Type>").count(), count);
        assert!(
            fragment.contains("<FillChecking>DontCheck</FillChecking>")
                && fragment.contains("<Indexing>DontIndex</Indexing>")
        );
        assert_eq!(
            plan["result"]["prepared"]["referenceSnapshots"]
                .as_object()
                .unwrap()
                .len(),
            count
        );
        let last = &members[count - 1].2;
        let original = fs::read_to_string(last).unwrap();
        fs::write(last, format!("{original}<!-- stale -->")).unwrap();
        json_output(&root, "en", &apply, Some(&plan), false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        let adopted = original.replace(
            "</Document>",
            "<ObjectBelonging>Adopted</ObjectBelonging></Document>",
        );
        if adopted != original {
            fs::write(last, &adopted).unwrap();
            json_output(&root, "en", &preview, Some(&request), false);
            json_output(&root, "en", &apply, Some(&plan), false);
            assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        }
        fs::write(last, original).unwrap();
        json_output(&root, "en", &apply, Some(&plan), true);
        assert!(fs::read_to_string(&owner).unwrap().contains(fragment));
        fs::write(&owner, &before).unwrap();
    }
    reject_recorder_nonperiodical_composites(&root, &owner, &before, &request, &refs);
}

fn reject_recorder_nonperiodical_composites(
    root: &TestDir,
    owner: &std::path::Path,
    before: &str,
    request: &Value,
    refs: &[(String, String, std::path::PathBuf)],
) {
    let docs: Vec<_> = refs
        .iter()
        .filter(|(_, id, _)| id.starts_with("document:"))
        .map(|(_, id, _)| json!({"kind":"reference","object":id}))
        .collect();
    let cats: Vec<_> = refs
        .iter()
        .filter(|(_, id, _)| id.starts_with("catalog:"))
        .take(5)
        .map(|(_, id, _)| json!({"kind":"reference","object":id}))
        .collect();
    let mut req = request.clone();
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    for types in [
        docs.clone(),
        cats.clone(),
        vec![docs[0].clone(), cats[0].clone()],
        vec![docs[0].clone(), docs[0].clone()],
    ] {
        req["request"]["types"] = json!(types);
        json_output(root, "en", &preview, Some(&req), false);
        assert_eq!(fs::read_to_string(owner).unwrap(), before);
    }
    req["request"]["types"] = json!(docs[..12]);
    for changed in [
        before.replace("MainFilterOnPeriod>false", "MainFilterOnPeriod>true"),
        before.replace("EnableTotalsSliceLast>false", "EnableTotalsSliceLast>true"),
        before.replace(">Nonperiodical<", ">RecorderPosition<"),
        before.replace(
            "</InformationRegister>",
            "<ObjectBelonging>Adopted</ObjectBelonging></InformationRegister>",
        ),
    ] {
        fs::write(owner, &changed).unwrap();
        let schema = json_output(
            root,
            "en",
            &[
                "create-schema",
                "--owner",
                "information-register:Codes",
                "--kind",
                "dimension",
            ],
            None,
            true,
        );
        assert!(
            schema["result"]["capabilities"]
                .get("sameFamilyReferenceCombinations")
                .and_then(Value::as_array)
                .is_none_or(
                    |groups| groups.iter().all(|group| group["kind"] != "Document"
                        || group["maxMembers"].as_u64().unwrap() < 12)
                )
        );
        req["request"]["snapshot"] = schema["result"]["snapshot"].clone();
        json_output(root, "en", &preview, Some(&req), false);
        assert_eq!(fs::read_to_string(owner).unwrap(), changed);
    }
    fs::write(owner, before).unwrap();
}

#[test]
fn xml_220_recorder_position_reference_dimensions_exact_bounds_and_stale() {
    let root = fixture();
    let refs = declare_reference_members(&root, 24);
    let (enum_target, enum_pair_target) = declare_position_enum_members(&root);
    declare_exchange_account_types(&root);
    let account = native_chart_ref_fixture(
        root.0.join("src/ChartsOfAccounts/Accounts.xml"),
        "ChartOfAccounts",
        "Accounts",
        "chart-of-accounts:Accounts",
    );
    fs::write(&account.target, account.xml.replace("2.22", "2.20")).unwrap();
    let owner = declare_codes_register(&root, DIRECT_RESOURCE_DIMENSION);
    let before = periodic_attribute_xml(
        &fs::read_to_string(&owner).unwrap(),
        "RecorderSubordinate",
        "RecorderPosition",
        [false; 3],
    );
    fs::write(&owner, &before).unwrap();
    let schema = json_output(
        &root,
        "en",
        &[
            "create-schema",
            "--owner",
            "information-register:Codes",
            "--kind",
            "dimension",
        ],
        None,
        true,
    );
    let groups = schema["result"]["capabilities"]["sameFamilyReferenceCombinations"]
        .as_array()
        .unwrap();
    assert_eq!(groups.len(), 3);
    assert!(
        groups
            .iter()
            .all(|g| g["maxMembers"] == if g["kind"] == "Document" { 11 } else { 2 })
    );
    assert_eq!(
        schema["result"]["capabilities"]["mixedReferenceCombinations"],
        json!([{"kinds":["Catalog","ChartOfAccounts"],"minMembers":2,"maxMembers":2,"caption":{"ru-RU":"Справочники и планы счетов","en-US":"Catalogs and charts of accounts"}}])
    );
    let docs: Vec<_> = refs
        .iter()
        .filter(|(_, id, _)| id.starts_with("document:"))
        .collect();
    let req = json!({"schemaVersion":1,"request":{"owner":"information-register:Codes","snapshot":schema["result"]["snapshot"],"kind":"dimension","name":"PositionKey","types":[]}});
    for count in [1, 2, 4, 11] {
        let types = json!(
            docs[..count]
                .iter()
                .map(|(_, id, _)| json!({"kind":"reference","object":id}))
                .collect::<Vec<_>>()
        );
        check_direct_recorder_dimension_plan(
            &root,
            &owner,
            &before,
            &req,
            types,
            &docs[count - 1].2,
        );
    }
    let reference = |id: &str| json!({"kind":"reference","object":id});
    for (types, target) in [
        (json!([reference("enum:Status")]), &enum_target),
        (
            json!([reference("enum:Status"), reference("enum:Properties")]),
            &enum_pair_target,
        ),
        (json!([reference(account.id)]), &account.target),
        (
            json!([reference("catalog:Goods"), reference(account.id)]),
            &account.target,
        ),
        (
            json!([reference(account.id), reference("catalog:Goods")]),
            &account.target,
        ),
    ] {
        check_direct_recorder_dimension_plan(&root, &owner, &before, &req, types, target);
    }
    reject_position_reference_dimension_shapes(&root, &owner, &before, &req, &refs);
}

fn declare_position_enum_members(root: &TestDir) -> (std::path::PathBuf, std::path::PathBuf) {
    declare_enum(root);
    declare_properties_reference(root, "Enum", "Enums");
    let config = root.0.join("src/Configuration.xml");
    let raw = fs::read_to_string(&config).unwrap();
    fs::write(
        &config,
        raw.replace(
            "<Enum>Status</Enum>",
            "<Enum>Status</Enum><Enum>Other</Enum>",
        ),
    )
    .unwrap();
    let enum_target = root.0.join("src/Enums/Status.xml");
    let enum_pair_target = root.0.join("src/Enums/Properties.xml");
    for (index, name) in ["Status", "Properties", "Other"].iter().enumerate() {
        let prefix = format!("1111111{}", index + 1);
        let children = format!(
            r#"<EnumValue uuid="{prefix}-1111-4111-8111-000000000010"><Properties><Name>First</Name></Properties></EnumValue><EnumValue uuid="{prefix}-1111-4111-8111-000000000011"><Properties><Name>Second</Name></Properties></EnumValue>"#
        );
        let generated = format!(
            r#"<InternalInfo><xr:GeneratedType name="EnumRef.{name}" category="Ref"><xr:TypeId>{prefix}-1111-4111-8111-000000000012</xr:TypeId><xr:ValueId>{prefix}-1111-4111-8111-000000000013</xr:ValueId></xr:GeneratedType></InternalInfo><Properties>"#
        );
        let xml=descriptor("Enum",name,50+u8::try_from(index).unwrap(),"",&children).replace("version=\"2.20\"",r#"xmlns:cfg="http://v8.1c.ru/8.1/data/enterprise/current-config" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" version="2.20""#).replacen("<Properties>",&generated,1);
        fs::write(root.0.join(format!("src/Enums/{name}.xml")), xml).unwrap();
    }
    (enum_target, enum_pair_target)
}

fn reject_position_reference_dimension_shapes(
    root: &TestDir,
    owner: &std::path::Path,
    before: &str,
    request: &Value,
    refs: &[(String, String, std::path::PathBuf)],
) {
    let docs: Vec<_> = refs
        .iter()
        .filter(|(_, id, _)| id.starts_with("document:"))
        .map(|(_, id, _)| json!({"kind":"reference","object":id}))
        .collect();
    let reference = |id: &str| json!({"kind":"reference","object":id});
    let account = reference("chart-of-accounts:Accounts");
    let catalog = reference("catalog:Goods");
    let enumeration = reference("enum:Status");
    let mut req = request.clone();
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    for invalid in [
        json!(docs[..12]),
        json!([
            enumeration,
            reference("enum:Properties"),
            reference("enum:Other")
        ]),
        json!([account, reference("catalog:Member00"), catalog]),
        json!([catalog, docs[0]]),
        json!([account, docs[0]]),
        json!([account, enumeration]),
        json!([account, account]),
    ] {
        req["request"]["types"] = invalid;
        json_output(root, "en", &preview, Some(&req), false);
        assert_eq!(fs::read_to_string(owner).unwrap(), before);
    }
    req["request"]["types"] = json!([catalog, account]);
    for changed in [
        before.replace(">RecorderPosition<", ">Nonperiodical<"),
        before.replace(">RecorderPosition<", ">Day<"),
        before.replace(">RecorderPosition<", ">Month<"),
        before.replace(">RecorderPosition<", ">Second<"),
        before.replace(">RecorderSubordinate<", ">Independent<"),
        before.replace("MainFilterOnPeriod>false", "MainFilterOnPeriod>true"),
        before.replace(
            "EnableTotalsSliceFirst>false",
            "EnableTotalsSliceFirst>true",
        ),
        before.replace("EnableTotalsSliceLast>false", "EnableTotalsSliceLast>true"),
        before.replace(
            "</InformationRegister>",
            "<ObjectBelonging>Adopted</ObjectBelonging></InformationRegister>",
        ),
    ] {
        fs::write(owner, &changed).unwrap();
        let schema = json_output(
            root,
            "en",
            &[
                "create-schema",
                "--owner",
                "information-register:Codes",
                "--kind",
                "dimension",
            ],
            None,
            true,
        );
        assert!(
            schema["result"]["capabilities"]
                .get("mixedReferenceCombinations")
                .and_then(Value::as_array)
                .is_none_or(|groups| groups
                    .iter()
                    .all(|g| g["kinds"] != json!(["Catalog", "ChartOfAccounts"])))
        );
        req["request"]["snapshot"] = schema["result"]["snapshot"].clone();
        json_output(root, "en", &preview, Some(&req), false);
        assert_eq!(fs::read_to_string(owner).unwrap(), changed);
    }
}

#[test]
fn xml_220_recorder_position_direct_catalog_pair_exact_and_stale() {
    let root = fixture();
    let refs = declare_reference_members(&root, 8);
    let owner = declare_codes_register(&root, DIRECT_RESOURCE_DIMENSION);
    let before = periodic_attribute_xml(
        &fs::read_to_string(&owner).unwrap(),
        "RecorderSubordinate",
        "RecorderPosition",
        [false; 3],
    );
    fs::write(&owner, &before).unwrap();
    let query = [
        "create-schema",
        "--owner",
        "information-register:Codes",
        "--kind",
        "dimension",
    ];
    let schema = json_output(&root, "en", &query, None, true);
    assert!(schema["result"]["capabilities"]["sameFamilyReferenceCombinations"].as_array().unwrap().iter().any(|group|
        group == &json!({"kind":"Catalog","minMembers":2,"maxMembers":2,"caption":{"en-US":"Catalog","ru-RU":"Справочник"}})));
    let cats: Vec<_> = refs
        .iter()
        .filter(|(_, id, _)| id.starts_with("catalog:"))
        .collect();
    let docs: Vec<_> = refs
        .iter()
        .filter(|(_, id, _)| id.starts_with("document:"))
        .collect();
    let pair: Vec<_> = cats[..2]
        .iter()
        .map(|(_, id, _)| json!({"kind":"reference","object":id}))
        .collect();
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    let mut req = json!({"schemaVersion":1,"request":{"owner":"information-register:Codes","snapshot":schema["result"]["snapshot"],"kind":"dimension","name":"PositionCatalogPair","types":pair}});
    let plan = json_output(&root, "en", &preview, Some(&req), true);
    let fragment = plan["result"]["changes"][0]["replacement"]
        .as_str()
        .unwrap();
    assert_eq!(fragment.matches("<v8:Type>").count(), 2);
    assert!(
        fragment.contains("<FillValue xsi:nil=\"true\"/>")
            && fragment.contains("<FillChecking>DontCheck</FillChecking>")
            && fragment.contains("<MainFilter>true</MainFilter>")
            && fragment.contains("<Indexing>DontIndex</Indexing>")
    );
    assert_eq!(
        plan["result"]["prepared"]["referenceSnapshots"]
            .as_object()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(fs::read_to_string(&owner).unwrap(), before);
    for (_, _, target) in &cats[..2] {
        let original = fs::read_to_string(target).unwrap();
        fs::write(target, format!("{original}<!-- stale -->")).unwrap();
        json_output(&root, "en", &apply, Some(&plan), false);
        fs::write(
            target,
            original.replace(
                "</Catalog>",
                "<ObjectBelonging>Adopted</ObjectBelonging></Catalog>",
            ),
        )
        .unwrap();
        json_output(&root, "en", &preview, Some(&req), false);
        json_output(&root, "en", &apply, Some(&plan), false);
        fs::write(target, original).unwrap();
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
    }
    json_output(&root, "en", &apply, Some(&plan), true);
    assert!(fs::read_to_string(&owner).unwrap().contains(fragment));
    fs::write(&owner, &before).unwrap();
    let extra_catalog = json!({"kind":"reference","object":cats[2].1});
    let first_document = json!({"kind":"reference","object":docs[0].1});
    for types in [
        json!([pair[0], pair[1], extra_catalog]),
        json!([pair[0], pair[0]]),
        json!([pair[0], first_document]),
    ] {
        req["request"]["types"] = types;
        json_output(&root, "en", &preview, Some(&req), false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
    }
    req["request"]["types"] = json!(pair);
    reject_position_catalog_pair_owner_profiles(&root, &owner, &before, &req, &query);
}

fn reject_position_catalog_pair_owner_profiles(
    root: &TestDir,
    owner: &std::path::Path,
    before: &str,
    request: &Value,
    query: &[&str],
) {
    let mut req = request.clone();
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    for changed in [
        before.replace("MainFilterOnPeriod>false", "MainFilterOnPeriod>true"),
        before.replace(
            "EnableTotalsSliceFirst>false",
            "EnableTotalsSliceFirst>true",
        ),
        before.replace("EnableTotalsSliceLast>false", "EnableTotalsSliceLast>true"),
        before.replace(">RecorderPosition<", ">Year<"),
        before.replace(">RecorderPosition<", ">Second<"),
        before.replace(
            "</InformationRegister>",
            "<ObjectBelonging>Adopted</ObjectBelonging></InformationRegister>",
        ),
    ] {
        fs::write(owner, &changed).unwrap();
        let unavailable = json_output(root, "en", query, None, true);
        assert!(
            unavailable["result"]["capabilities"]
                .get("sameFamilyReferenceCombinations")
                .is_none()
        );
        req["request"]["snapshot"] = unavailable["result"]["snapshot"].clone();
        json_output(root, "en", &preview, Some(&req), false);
        assert_eq!(fs::read_to_string(owner).unwrap(), changed);
    }
}

#[test]
fn xml_220_recorder_day_direct_reference_dimensions_exact_and_stale() {
    let root = fixture();
    let refs = declare_reference_members(&root, 8);
    declare_enum(&root);
    let enum_target = root.0.join("src/Enums/Status.xml");
    let enum_xml=descriptor("Enum","Status",7,"",r#"<EnumValue uuid="11111111-1111-4111-8111-000000000010"><Properties><Name>First</Name></Properties></EnumValue><EnumValue uuid="11111111-1111-4111-8111-000000000011"><Properties><Name>Second</Name></Properties></EnumValue>"#)
        .replace("version=\"2.20\"",r#"xmlns:cfg="http://v8.1c.ru/8.1/data/enterprise/current-config" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" version="2.20""#)
        .replacen("<Properties>",r#"<InternalInfo><xr:GeneratedType name="EnumRef.Status" category="Ref"><xr:TypeId>11111111-1111-4111-8111-000000000012</xr:TypeId><xr:ValueId>11111111-1111-4111-8111-000000000013</xr:ValueId></xr:GeneratedType></InternalInfo><Properties>"#,1);
    fs::write(&enum_target, &enum_xml).unwrap();
    let owner = declare_codes_register(&root, DIRECT_RESOURCE_DIMENSION);
    let before = periodic_attribute_xml(
        &fs::read_to_string(&owner).unwrap(),
        "RecorderSubordinate",
        "Day",
        [false; 3],
    );
    fs::write(&owner, &before).unwrap();
    let schema = json_output(
        &root,
        "en",
        &[
            "create-schema",
            "--owner",
            "information-register:Codes",
            "--kind",
            "dimension",
        ],
        None,
        true,
    );
    let groups = schema["result"]["capabilities"]["sameFamilyReferenceCombinations"]
        .as_array()
        .unwrap();
    assert_eq!(groups.len(), 2);
    assert!(groups.iter().all(
        |g| g["maxMembers"] == 3 && matches!(g["kind"].as_str(), Some("Catalog" | "Document"))
    ));
    assert!(
        schema["result"]["references"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["object"] == "enum:Status")
    );
    let cats: Vec<_> = refs
        .iter()
        .filter(|(_, id, _)| id.starts_with("catalog:"))
        .collect();
    let docs: Vec<_> = refs
        .iter()
        .filter(|(_, id, _)| id.starts_with("document:"))
        .collect();
    let req = json!({"schemaVersion":1,"request":{"owner":"information-register:Codes","snapshot":schema["result"]["snapshot"],"kind":"dimension","name":"DayKey","types":[]}});
    for (members, count) in [(&cats, 2), (&cats, 3), (&docs, 1), (&docs, 2), (&docs, 3)] {
        let types = json!(
            members[..count]
                .iter()
                .map(|(_, id, _)| json!({"kind":"reference","object":id}))
                .collect::<Vec<_>>()
        );
        check_direct_recorder_dimension_plan(
            &root,
            &owner,
            &before,
            &req,
            types,
            &members[count - 1].2,
        );
    }
    check_direct_recorder_dimension_plan(
        &root,
        &owner,
        &before,
        &req,
        json!([{"kind":"reference","object":"enum:Status"}]),
        &enum_target,
    );
    reject_day_dimension_shapes(&root, &owner, &before, &req, &refs);
}

fn check_direct_recorder_dimension_plan(
    root: &TestDir,
    owner: &std::path::Path,
    before: &str,
    request: &Value,
    types: Value,
    target: &std::path::Path,
) {
    let mut req = request.clone();
    req["request"]["types"] = types;
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    let plan = json_output(root, "en", &preview, Some(&req), true);
    let count = req["request"]["types"].as_array().unwrap().len();
    let fragment = plan["result"]["changes"][0]["replacement"]
        .as_str()
        .unwrap();
    assert_eq!(fragment.matches("<v8:Type>").count(), count);
    assert!(
        fragment.contains("<FillValue xsi:nil=\"true\"/>")
            && fragment.contains("<FillChecking>DontCheck</FillChecking>")
            && fragment.contains("<Indexing>DontIndex</Indexing>")
            && fragment.contains("<MainFilter>true</MainFilter>")
    );
    assert_eq!(
        plan["result"]["prepared"]["referenceSnapshots"]
            .as_object()
            .unwrap()
            .len(),
        count
    );
    let xml = fs::read_to_string(target).unwrap();
    fs::write(target, format!("{xml}<!-- stale -->")).unwrap();
    json_output(root, "en", &apply, Some(&plan), false);
    let adopted = xml.replace(
        "</Properties>",
        "<ObjectBelonging>Adopted</ObjectBelonging></Properties>",
    );
    fs::write(target, &adopted).unwrap();
    json_output(root, "en", &preview, Some(&req), false);
    json_output(root, "en", &apply, Some(&plan), false);
    if xml.contains("EnumRef.") || xml.contains("ChartOfAccountsRef.") {
        fs::write(
            target,
            xml.replace("category=\"Ref\"", "category=\"Object\""),
        )
        .unwrap();
        json_output(root, "en", &preview, Some(&req), false);
        json_output(root, "en", &apply, Some(&plan), false);
    }
    assert_eq!(fs::read_to_string(owner).unwrap(), before);
    fs::write(target, xml).unwrap();
    json_output(root, "en", &apply, Some(&plan), true);
    assert!(fs::read_to_string(owner).unwrap().contains(fragment));
    fs::write(owner, before).unwrap();
}

fn reject_day_dimension_shapes(
    root: &TestDir,
    owner: &std::path::Path,
    before: &str,
    request: &Value,
    refs: &[(String, String, std::path::PathBuf)],
) {
    let cats: Vec<_> = refs
        .iter()
        .filter(|(_, id, _)| id.starts_with("catalog:"))
        .map(|(_, id, _)| json!({"kind":"reference","object":id}))
        .collect();
    let docs: Vec<_> = refs
        .iter()
        .filter(|(_, id, _)| id.starts_with("document:"))
        .map(|(_, id, _)| json!({"kind":"reference","object":id}))
        .collect();
    let enumeration = json!({"kind":"reference","object":"enum:Status"});
    let mut req = request.clone();
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    for invalid in [
        json!(cats[..4]),
        json!(docs[..4]),
        json!([cats[0], docs[0]]),
        json!([enumeration, cats[0]]),
        json!([enumeration, enumeration]),
    ] {
        req["request"]["types"] = invalid;
        json_output(root, "en", &preview, Some(&req), false);
        assert_eq!(fs::read_to_string(owner).unwrap(), before);
    }
    req["request"]["types"] = json!([enumeration]);
    for changed in [
        before.replace(">Day<", ">Nonperiodical<"),
        before.replace(">Day<", ">Year<"),
        before.replace(">Day<", ">Second<"),
        before
            .replace(">RecorderSubordinate<", ">Independent<")
            .replace(">Day<", ">Year<"),
        before.replace("MainFilterOnPeriod>false", "MainFilterOnPeriod>true"),
        before.replace(
            "EnableTotalsSliceFirst>false",
            "EnableTotalsSliceFirst>true",
        ),
        before.replace("EnableTotalsSliceLast>false", "EnableTotalsSliceLast>true"),
        before.replace(
            "</InformationRegister>",
            "<ObjectBelonging>Adopted</ObjectBelonging></InformationRegister>",
        ),
    ] {
        fs::write(owner, &changed).unwrap();
        let schema = json_output(
            root,
            "en",
            &[
                "create-schema",
                "--owner",
                "information-register:Codes",
                "--kind",
                "dimension",
            ],
            None,
            true,
        );
        assert!(
            schema["result"]["references"]
                .as_array()
                .unwrap()
                .iter()
                .all(|r| r["object"] != "enum:Status")
        );
        req["request"]["snapshot"] = schema["result"]["snapshot"].clone();
        json_output(root, "en", &preview, Some(&req), false);
        assert_eq!(fs::read_to_string(owner).unwrap(), changed);
    }
}

#[test]
fn xml_220_recorder_month_second_reference_dimensions_exact_bounds() {
    let root = fixture();
    let refs = declare_reference_members(&root, 6);
    let (enum_target, _) = declare_position_enum_members(&root);
    declare_exchange_account_types(&root);
    let account = native_chart_ref_fixture(
        root.0.join("src/ChartsOfAccounts/Accounts.xml"),
        "ChartOfAccounts",
        "Accounts",
        "chart-of-accounts:Accounts",
    );
    fs::write(&account.target, account.xml.replace("2.22", "2.20")).unwrap();
    let owner = declare_codes_register(&root, DIRECT_RESOURCE_DIMENSION);
    let original = fs::read_to_string(&owner).unwrap();
    let cats: Vec<_> = refs
        .iter()
        .filter(|(_, id, _)| id.starts_with("catalog:"))
        .collect();
    let docs: Vec<_> = refs
        .iter()
        .filter(|(_, id, _)| id.starts_with("document:"))
        .collect();
    let reference = |id: &str| json!({"kind":"reference","object":id});
    let catalog = reference(&cats[0].1);
    let second_catalog = reference(&cats[1].1);
    let document = reference(&docs[0].1);
    let second_document = reference(&docs[1].1);
    let enumeration = reference("enum:Status");
    let chart = reference(account.id);
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    for period in ["Month", "Second"] {
        let before = periodic_attribute_xml(&original, "RecorderSubordinate", period, [false; 3]);
        fs::write(&owner, &before).unwrap();
        let schema = json_output(&root, "en", DIMENSION_SCHEMA_ARGS, None, true);
        let groups = schema["result"]["capabilities"]["sameFamilyReferenceCombinations"].as_array();
        if period == "Month" {
            let groups = groups.unwrap();
            assert_eq!(groups.len(), 2);
            assert!(groups.iter().all(|g| g["maxMembers"] == 2
                && matches!(g["kind"].as_str(), Some("Catalog" | "Document"))));
        } else {
            assert!(groups.is_none_or(Vec::is_empty));
        }
        let mut req = json!({"schemaVersion":1,"request":{"owner":"information-register:Codes","snapshot":schema["result"]["snapshot"],"kind":"dimension","name":"PeriodKey","types":[]}});
        check_direct_recorder_dimension_plan(
            &root,
            &owner,
            &before,
            &req,
            json!([document]),
            &docs[0].2,
        );
        if period == "Month" {
            for (types, target) in [
                (json!([catalog, second_catalog]), &cats[1].2),
                (json!([document, second_document]), &docs[1].2),
                (json!([enumeration]), &enum_target),
                (json!([chart]), &account.target),
            ] {
                check_direct_recorder_dimension_plan(&root, &owner, &before, &req, types, target);
            }
        } else {
            for invalid in [
                json!([catalog, second_catalog]),
                json!([document, second_document]),
                json!([enumeration]),
                json!([chart]),
            ] {
                req["request"]["types"] = invalid;
                json_output(&root, "en", &preview, Some(&req), false);
            }
        }
        for invalid in [
            json!([document, second_document, reference(&docs[2].1)]),
            json!([catalog, second_catalog, reference(&cats[2].1)]),
            json!([enumeration, reference("enum:Properties")]),
            json!([catalog, document]),
            json!([catalog, chart]),
            json!([document, document]),
        ] {
            req["request"]["types"] = invalid;
            json_output(&root, "en", &preview, Some(&req), false);
        }
        req["request"]["types"] = json!([document]);
        reject_month_second_owner(&root, &owner, &before, &mut req, &preview);
    }
}

fn reject_month_second_owner(
    root: &TestDir,
    owner: &std::path::Path,
    before: &str,
    req: &mut Value,
    preview: &[&str],
) {
    for changed in [
        before.replace("MainFilterOnPeriod>false", "MainFilterOnPeriod>true"),
        before.replace(
            "EnableTotalsSliceFirst>false",
            "EnableTotalsSliceFirst>true",
        ),
        before.replace("EnableTotalsSliceLast>false", "EnableTotalsSliceLast>true"),
        before.replace(
            "</InformationRegister>",
            "<ObjectBelonging>Adopted</ObjectBelonging></InformationRegister>",
        ),
    ] {
        fs::write(owner, &changed).unwrap();
        let schema = json_output(root, "en", DIMENSION_SCHEMA_ARGS, None, true);
        req["request"]["snapshot"] = schema["result"]["snapshot"].clone();
        json_output(root, "en", preview, Some(req), false);
        assert_eq!(fs::read_to_string(owner).unwrap(), changed);
    }
}

#[test]
fn xml_220_recorder_variable_string_dimensions_exact_bounds() {
    let root = fixture();
    let owner = declare_codes_register(&root, DIRECT_RESOURCE_DIMENSION);
    let original = fs::read_to_string(&owner).unwrap();
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    for (period, max) in [("Nonperiodical", 50), ("RecorderPosition", 100)] {
        let before = periodic_attribute_xml(&original, "RecorderSubordinate", period, [false; 3]);
        fs::write(&owner, &before).unwrap();
        let schema = json_output(&root, "en", DIMENSION_SCHEMA_ARGS, None, true);
        let caps = &schema["result"]["capabilities"];
        assert_eq!(caps["limits"]["stringLengthMin"], 1);
        assert_eq!(caps["limits"]["stringLengthMax"], max);
        assert!(
            caps["primitiveTypes"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c["default"] == json!({"kind":"string","length":50,"fixed":false}))
        );
        assert_eq!(caps["allowedLength"].as_array().unwrap().len(), 1);
        assert_eq!(caps["allowedLength"][0]["value"], false);
        let mut req = json!({"schemaVersion":1,"request":{"owner":"information-register:Codes","snapshot":schema["result"]["snapshot"],"kind":"dimension","name":"TextKey","types":[]}});
        for length in [1, 2, 25, max] {
            req["request"]["types"] = json!([{"kind":"string","length":length,"fixed":false}]);
            let plan = json_output(&root, "en", &preview, Some(&req), true);
            let fragment = plan["result"]["changes"][0]["replacement"]
                .as_str()
                .unwrap();
            assert!(
                fragment.contains("<v8:Type>xs:string</v8:Type>")
                    && fragment.contains(&format!("<v8:Length>{length}</v8:Length>"))
                    && fragment.contains("<v8:AllowedLength>Variable</v8:AllowedLength>")
                    && !fragment.contains("FillValue")
                    && fragment.contains("<FillChecking>DontCheck</FillChecking>")
                    && fragment.contains("<MainFilter>true</MainFilter>")
                    && fragment.contains("<Indexing>DontIndex</Indexing>")
            );
            assert!(
                plan["result"]["prepared"]
                    .get("referenceSnapshots")
                    .is_none()
            );
            fs::write(&owner, format!("{before}<!-- stale -->")).unwrap();
            json_output(&root, "en", &apply, Some(&plan), false);
            fs::write(&owner, &before).unwrap();
            json_output(&root, "en", &apply, Some(&plan), true);
            assert!(fs::read_to_string(&owner).unwrap().contains(fragment));
            fs::write(&owner, &before).unwrap();
        }
        for (length, fixed) in [(0, false), (max + 1, false), (1, true), (max, true)] {
            req["request"]["types"] = json!([{"kind":"string","length":length,"fixed":fixed}]);
            json_output(&root, "en", &preview, Some(&req), false);
        }
        req["request"]["types"] = json!([{"kind":"string","length":1,"fixed":false}]);
        reject_string_dimension_profiles(&root, &owner, &before, &mut req, &preview, period);
    }
}
fn reject_string_dimension_profiles(
    root: &TestDir,
    owner: &std::path::Path,
    before: &str,
    req: &mut Value,
    preview: &[&str],
    period: &str,
) {
    for changed in [
        before.replace("MainFilterOnPeriod>false", "MainFilterOnPeriod>true"),
        before.replace(
            "EnableTotalsSliceFirst>false",
            "EnableTotalsSliceFirst>true",
        ),
        before.replace("EnableTotalsSliceLast>false", "EnableTotalsSliceLast>true"),
        before.replace(
            "</InformationRegister>",
            "<ObjectBelonging>Adopted</ObjectBelonging></InformationRegister>",
        ),
        before.replace(&format!(">{period}<"), ">Day<"),
        before.replace(&format!(">{period}<"), ">Month<"),
        before.replace(&format!(">{period}<"), ">Second<"),
    ] {
        fs::write(owner, &changed).unwrap();
        let schema = json_output(root, "en", DIMENSION_SCHEMA_ARGS, None, true);
        req["request"]["snapshot"] = schema["result"]["snapshot"].clone();
        json_output(root, "en", preview, Some(req), false);
        assert_eq!(fs::read_to_string(owner).unwrap(), changed);
    }
}

#[test]
fn xml_220_recorder_numeric_dimensions_exact_qualifiers() {
    type NumericProfile = (&'static str, &'static [(u32, u32, bool)]);
    let root = fixture();
    let owner = declare_codes_register(&root, DIRECT_RESOURCE_DIMENSION);
    let original = fs::read_to_string(&owner).unwrap();
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let profiles: &[NumericProfile] = &[
        (
            "Nonperiodical",
            &[
                (10, 0, true),
                (3, 0, false),
                (5, 2, true),
                (17, 2, true),
                (3, 2, true),
                (10, 0, false),
                (6, 0, true),
            ],
        ),
        (
            "RecorderPosition",
            &[
                (10, 0, false),
                (10, 0, true),
                (15, 2, false),
                (5, 0, true),
                (1, 0, true),
                (1, 0, false),
                (5, 0, false),
            ],
        ),
        ("Second", &[(10, 0, false)]),
    ];
    for &(period, tuples) in profiles {
        let before = periodic_attribute_xml(&original, "RecorderSubordinate", period, [false; 3]);
        fs::write(&owner, &before).unwrap();
        let schema = json_output(&root, "en", DIMENSION_SCHEMA_ARGS, None, true);
        let caps = &schema["result"]["capabilities"];
        assert_periodic_number_choices(caps, tuples);
        let mut req = json!({"schemaVersion":1,"request":{"owner":"information-register:Codes","snapshot":schema["result"]["snapshot"],"kind":"dimension","name":"NumericKey","types":[]}});
        for &(digits, scale, non_negative) in tuples {
            let value = json!({"kind":"number","digits":digits,"fractionDigits":scale,"nonNegative":non_negative});
            check_numeric_dimension_plan(&root, &owner, &before, &mut req, &value);
        }
        for (digits, scale, sign) in [(2, 1, true), (39, 0, false), (3, 4, false), (10, 1, true)] {
            req["request"]["types"] = json!([{"kind":"number","digits":digits,"fractionDigits":scale,"nonNegative":sign}]);
            json_output(&root, "en", &preview, Some(&req), false);
            assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        }
        req["request"]["types"] =
            json!([{"kind":"number","digits":10,"fractionDigits":0,"nonNegative":false}]);
        for changed in [
            before.replace("MainFilterOnPeriod>false", "MainFilterOnPeriod>true"),
            before.replace(
                "EnableTotalsSliceFirst>false",
                "EnableTotalsSliceFirst>true",
            ),
            before.replace("EnableTotalsSliceLast>false", "EnableTotalsSliceLast>true"),
            before.replace(
                "</InformationRegister>",
                "<ObjectBelonging>Adopted</ObjectBelonging></InformationRegister>",
            ),
            before.replace(&format!(">{period}<"), ">Day<"),
            before.replace(&format!(">{period}<"), ">Month<"),
        ] {
            fs::write(&owner, &changed).unwrap();
            let schema = json_output(&root, "en", DIMENSION_SCHEMA_ARGS, None, true);
            req["request"]["snapshot"] = schema["result"]["snapshot"].clone();
            json_output(&root, "en", &preview, Some(&req), false);
            assert_eq!(fs::read_to_string(&owner).unwrap(), changed);
        }
    }
}

fn check_numeric_dimension_plan(
    root: &TestDir,
    owner: &std::path::Path,
    before: &str,
    req: &mut Value,
    value: &Value,
) {
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    req["request"]["types"] = json!([value]);
    let plan = json_output(root, "en", &preview, Some(req), true);
    let fragment = plan["result"]["changes"][0]["replacement"]
        .as_str()
        .unwrap();
    let digits = value["digits"].as_u64().unwrap();
    let scale = value["fractionDigits"].as_u64().unwrap();
    let sign = if value["nonNegative"] == true {
        "Nonnegative"
    } else {
        "Any"
    };
    for marker in [
        "<v8:Type>xs:decimal</v8:Type>".to_owned(),
        format!("<v8:Digits>{digits}</v8:Digits>"),
        format!("<v8:FractionDigits>{scale}</v8:FractionDigits>"),
        format!("<v8:AllowedSign>{sign}</v8:AllowedSign>"),
        "<FillValue xsi:nil=\"true\"/>".to_owned(),
        "<FillChecking>DontCheck</FillChecking>".to_owned(),
        "<Indexing>DontIndex</Indexing>".to_owned(),
        "<MainFilter>true</MainFilter>".to_owned(),
    ] {
        assert!(fragment.contains(&marker), "{marker}");
    }
    assert!(
        plan["result"]["prepared"]
            .get("referenceSnapshots")
            .is_none()
    );
    fs::write(owner, format!("{before}<!-- stale -->")).unwrap();
    json_output(root, "en", &apply, Some(&plan), false);
    fs::write(owner, before).unwrap();
    json_output(root, "en", &apply, Some(&plan), true);
    assert!(fs::read_to_string(owner).unwrap().contains(fragment));
    fs::write(owner, before).unwrap();
}

#[test]
fn xml_220_recorder_scalar_dimensions_exact_profiles() {
    let root = fixture();
    let owner = declare_codes_register(&root, DIRECT_RESOURCE_DIMENSION);
    let original = fs::read_to_string(&owner).unwrap();
    let configuration = root.0.join("src/Configuration.xml");
    let config = fs::read_to_string(&configuration).unwrap();
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    for period in [
        "Nonperiodical",
        "RecorderPosition",
        "Day",
        "Month",
        "Second",
    ] {
        let before = periodic_attribute_xml(&original, "RecorderSubordinate", period, [false; 3]);
        fs::write(&owner, &before).unwrap();
        let schema = json_output(&root, "en", DIMENSION_SCHEMA_ARGS, None, true);
        let fractions = if period == "Second" {
            "dateTime"
        } else {
            "date"
        };
        let native_fraction = if period == "Second" {
            "DateTime"
        } else {
            "Date"
        };
        let date = json!({"kind":"date","fractions":fractions});
        let boolean = json!({"kind":"boolean"});
        let caps = &schema["result"]["capabilities"];
        let defaults: Vec<_> = caps["primitiveTypes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["default"].clone())
            .collect();
        assert!(defaults.contains(&date));
        assert_eq!(defaults.contains(&boolean), period != "Day");
        let numeric = matches!(period, "Nonperiodical" | "RecorderPosition" | "Second");
        assert_eq!(
            defaults.len(),
            if period == "Day" {
                1
            } else {
                2 + usize::from(numeric)
                    + usize::from(matches!(period, "Nonperiodical" | "RecorderPosition"))
            }
        );
        assert_eq!(caps["dateFractions"].as_array().unwrap().len(), 1);
        let mut req = json!({"schemaVersion":1,"request":{"owner":"information-register:Codes","snapshot":schema["result"]["snapshot"],"kind":"dimension","name":"ScalarKey","types":[]}});
        for value in defaults
            .into_iter()
            .filter(|v| matches!(v["kind"].as_str(), Some("date" | "boolean")))
        {
            check_scalar_dimension_plan(&root, &owner, &before, &mut req, &value, native_fraction);
        }
        for invalid in [
            json!([{"kind":"date","fractions":"time"}]),
            json!([{"kind":"date","fractions":if period=="Second"{"date"}else{"dateTime"}}]),
            json!([date, boolean]),
            json!([{"kind":"number","digits":2,"fractionDigits":1,"nonNegative":true}]),
            json!([{"kind":"string","length":50,"fixed":true}]),
        ] {
            req["request"]["types"] = invalid;
            json_output(&root, "en", &preview, Some(&req), false);
        }
        if period == "Day" {
            req["request"]["types"] = json!([boolean]);
            json_output(&root, "en", &preview, Some(&req), false);
        }
        reject_scalar_dimension_profiles(&root, &owner, &before, &mut req, &preview, &date);
        fs::write(&owner, &before).unwrap();
        fs::write(&configuration, config.replace("2.20", "2.22")).unwrap();
        let mixed = json_output(&root, "en", DIMENSION_SCHEMA_ARGS, None, true);
        req["request"]["snapshot"] = mixed["result"]["snapshot"].clone();
        json_output(&root, "en", &preview, Some(&req), false);
        fs::write(&configuration, &config).unwrap();
    }
}

fn check_scalar_dimension_plan(
    root: &TestDir,
    owner: &std::path::Path,
    before: &str,
    req: &mut Value,
    value: &Value,
    native_fraction: &str,
) {
    let preview = &[
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let apply = &["add", "--plan", "-", "--no-input", "--format", "json"];
    req["request"]["types"] = json!([value]);
    let plan = json_output(root, "en", preview, Some(req), true);
    let fragment = plan["result"]["changes"][0]["replacement"]
        .as_str()
        .unwrap();
    assert!(
        fragment.contains("<FillValue xsi:nil=\"true\"/>")
            && fragment.contains("<FillChecking>DontCheck</FillChecking>")
            && fragment.contains("<Indexing>DontIndex</Indexing>")
            && fragment.contains("<MainFilter>true</MainFilter>")
    );
    if value["kind"] == "date" {
        assert!(
            fragment.contains("<v8:Type>xs:dateTime</v8:Type>")
                && fragment.contains(&format!(
                    "<v8:DateFractions>{native_fraction}</v8:DateFractions>"
                ))
        );
    } else {
        let expected = if value["kind"] == "uuid" {
            "v8:UUID"
        } else {
            "xs:boolean"
        };
        assert!(
            fragment.contains(&format!("<v8:Type>{expected}</v8:Type>"))
                && !fragment.contains("DateQualifiers")
        );
    }
    assert!(
        plan["result"]["prepared"]
            .get("referenceSnapshots")
            .is_none()
    );
    fs::write(owner, format!("{before}<!-- stale -->")).unwrap();
    json_output(root, "en", apply, Some(&plan), false);
    fs::write(owner, before).unwrap();
    json_output(root, "en", apply, Some(&plan), true);
    assert!(fs::read_to_string(owner).unwrap().contains(fragment));
    fs::write(owner, before).unwrap();
}

fn reject_scalar_dimension_profiles(
    root: &TestDir,
    owner: &std::path::Path,
    before: &str,
    req: &mut Value,
    preview: &[&str],
    date: &Value,
) {
    req["request"]["types"] = json!([date]);
    for changed in [
        before.replace("MainFilterOnPeriod>false", "MainFilterOnPeriod>true"),
        before.replace(
            "EnableTotalsSliceFirst>false",
            "EnableTotalsSliceFirst>true",
        ),
        before.replace("EnableTotalsSliceLast>false", "EnableTotalsSliceLast>true"),
        before.replace(
            "</InformationRegister>",
            "<ObjectBelonging>Adopted</ObjectBelonging></InformationRegister>",
        ),
    ] {
        fs::write(owner, &changed).unwrap();
        let schema = json_output(root, "en", DIMENSION_SCHEMA_ARGS, None, true);
        req["request"]["snapshot"] = schema["result"]["snapshot"].clone();
        json_output(root, "en", preview, Some(req), false);
        assert_eq!(fs::read_to_string(owner).unwrap(), changed);
    }
}

#[test]
fn direct_recorder_catalog_dimensions_require_exact_profile_and_snapshots() {
    let root = fixture();
    let owner = declare_codes_register(&root, DIRECT_RESOURCE_DIMENSION);
    let catalog = root.0.join("src/Catalogs/Goods.xml");
    let configuration = root.0.join("src/Configuration.xml");
    let original_catalog = fs::read_to_string(&catalog).unwrap();
    let original_configuration = fs::read_to_string(&configuration).unwrap();
    let base = fs::read_to_string(&owner).unwrap()
        .replace("Independent", "RecorderSubordinate")
        .replace("</WriteMode>", "</WriteMode><MainFilterOnPeriod>false</MainFilterOnPeriod><EnableTotalsSliceFirst>false</EnableTotalsSliceFirst><EnableTotalsSliceLast>false</EnableTotalsSliceLast>");
    let mut args = direct_resource_args(&["--type", "reference", "--reference", "catalog:Goods"]);
    args[1] = "dimension";
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    for period in [
        "Nonperiodical",
        "Day",
        "Month",
        "RecorderPosition",
        "Second",
    ] {
        let before = base.replace(">Nonperiodical<", &format!(">{period}<"));
        fs::write(&owner, &before).unwrap();
        let schema = json_output(&root, "en", DIMENSION_SCHEMA_ARGS, None, true);
        assert_eq!(schema["result"]["writable"], true);
        let refs = schema["result"]["references"].as_array().unwrap();
        assert_eq!(refs.len(), 2);
        assert!(refs.iter().any(|r| r["object"] == "catalog:Goods"));
        assert!(refs.iter().any(|r| r["object"] == "document:Sale"));
        assert_eq!(
            schema["result"]["capabilities"]["primitiveTypes"]
                .as_array()
                .unwrap()
                .len(),
            if period == "Day" {
                1
            } else {
                2 + usize::from(matches!(
                    period,
                    "Nonperiodical" | "RecorderPosition" | "Second"
                )) + usize::from(matches!(period, "Nonperiodical" | "RecorderPosition"))
            }
        );
        let plan = json_output(&root, "en", &args, None, true);
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        fs::write(&catalog, format!("{original_catalog}<!-- stale -->")).unwrap();
        json_output(&root, "en", &apply, Some(&plan), false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        fs::write(&catalog, &original_catalog).unwrap();
        json_output(&root, "en", &apply, Some(&plan), true);
        let after = fs::read_to_string(&owner).unwrap();
        assert!(
            after.contains("<v8:Type>cfg:CatalogRef.Goods</v8:Type>")
                && after.contains(DIRECT_RESOURCE_DIMENSION)
        );
        assert!(after.contains("<Indexing>DontIndex</Indexing>") && !after.contains("TypeSet"));
        fs::write(&owner, &before).unwrap();
        for types in [
            vec!["--type", "reference", "--reference", "document:Sale"],
            vec!["--type", "boolean"],
        ] {
            let mut invalid = direct_resource_args(&types);
            invalid[1] = "dimension";
            let allowed =
                types.contains(&"document:Sale") || (period != "Day" && types.contains(&"boolean"));
            json_output(&root, "en", &invalid, None, allowed);
        }
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
    }
    for invalid in [
        base.replace("MainFilterOnPeriod>false", "MainFilterOnPeriod>true"),
        base.replace(
            "EnableTotalsSliceFirst>false",
            "EnableTotalsSliceFirst>true",
        ),
        base.replace("EnableTotalsSliceLast>false", "EnableTotalsSliceLast>true"),
        base.replace("2.20", "2.22"),
    ] {
        fs::write(&owner, &invalid).unwrap();
        json_output(&root, "en", &args, None, false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), invalid);
    }
    fs::write(&owner, &base).unwrap();
    fs::write(
        &configuration,
        original_configuration.replace("2.20", "2.22"),
    )
    .unwrap();
    json_output(&root, "en", &args, None, false);
    assert_eq!(fs::read_to_string(&owner).unwrap(), base);
}

#[test]
fn direct_recorder_catalog_resources_require_exact_profile_and_snapshots() {
    let root = fixture();
    let owner = declare_codes_register(&root, DIRECT_RESOURCE_DIMENSION);
    let catalog = root.0.join("src/Catalogs/Goods.xml");
    let configuration = root.0.join("src/Configuration.xml");
    let original_catalog = fs::read_to_string(&catalog).unwrap();
    let original_configuration = fs::read_to_string(&configuration).unwrap();
    let base = fs::read_to_string(&owner).unwrap()
        .replace("Independent", "RecorderSubordinate")
        .replace("</WriteMode>", "</WriteMode><MainFilterOnPeriod>false</MainFilterOnPeriod><EnableTotalsSliceFirst>false</EnableTotalsSliceFirst><EnableTotalsSliceLast>false</EnableTotalsSliceLast>");
    let args = direct_resource_args(&["--type", "reference", "--reference", "catalog:Goods"]);
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    for period in [
        "Nonperiodical",
        "Day",
        "Month",
        "RecorderPosition",
        "Second",
    ] {
        let before = base.replace(">Nonperiodical<", &format!(">{period}<"));
        fs::write(&owner, &before).unwrap();
        fs::write(
            &configuration,
            original_configuration.replace("2.20", "2.22"),
        )
        .unwrap();
        let mixed = json_output(&root, "en", DIRECT_RESOURCE_SCHEMA, None, true);
        assert!(
            !mixed["result"]["references"]
                .as_array()
                .unwrap()
                .iter()
                .any(|choice| choice["object"] == "catalog:Goods")
        );
        json_output(&root, "en", &args, None, false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        fs::write(&configuration, &original_configuration).unwrap();
        let schema = json_output(&root, "en", DIRECT_RESOURCE_SCHEMA, None, true);
        assert_eq!(schema["result"]["writable"], true);
        let refs = schema["result"]["references"].as_array().unwrap();
        let direct_document = matches!(period, "Nonperiodical" | "RecorderPosition" | "Second");
        assert_eq!(refs.len(), 1 + usize::from(direct_document));
        assert!(refs.iter().any(|r| r["object"] == "catalog:Goods"));
        assert_eq!(
            schema["result"]["capabilities"]["primitiveTypes"]
                .as_array()
                .unwrap()
                .len(),
            4
        );
        let plan = json_output(&root, "en", &args, None, true);
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        fs::write(&catalog, format!("{original_catalog}<!-- stale -->")).unwrap();
        json_output(&root, "en", &apply, Some(&plan), false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        fs::write(&catalog, &original_catalog).unwrap();
        json_output(&root, "en", &apply, Some(&plan), true);
        let after = fs::read_to_string(&owner).unwrap();
        assert!(
            after.contains("<v8:Type>cfg:CatalogRef.Goods</v8:Type>")
                && after.contains(DIRECT_RESOURCE_DIMENSION)
        );
        assert!(after.contains("<Indexing>DontIndex</Indexing>") && !after.contains("TypeSet"));
        fs::write(&owner, &before).unwrap();
        for types in [
            vec!["--type", "reference", "--reference", "document:Sale"],
            vec!["--type", "string", "--length", "10", "--fixed-length"],
        ] {
            let invalid = direct_resource_args(&types);
            let allowed = direct_document && types.contains(&"document:Sale");
            json_output(&root, "en", &invalid, None, allowed);
        }
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
    }
    for invalid in [
        base.replace("MainFilterOnPeriod>false", "MainFilterOnPeriod>true"),
        base.replace(
            "EnableTotalsSliceFirst>false",
            "EnableTotalsSliceFirst>true",
        ),
        base.replace("EnableTotalsSliceLast>false", "EnableTotalsSliceLast>true"),
        base.replace("2.20", "2.22"),
    ] {
        fs::write(&owner, &invalid).unwrap();
        json_output(&root, "en", &args, None, false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), invalid);
    }
    fs::write(&owner, &base).unwrap();
    fs::write(
        &configuration,
        original_configuration.replace("2.20", "2.22"),
    )
    .unwrap();
    json_output(&root, "en", &args, None, false);
    assert_eq!(fs::read_to_string(&owner).unwrap(), base);
}

#[test]
fn xml_220_independent_second_document_dimensions_exact_and_stale() {
    let root = fixture();
    let refs = declare_reference_members(&root, 12);
    let owner = declare_codes_register(&root, DIRECT_RESOURCE_DIMENSION);
    let original = fs::read_to_string(&owner).unwrap();
    let docs: Vec<_> = refs
        .iter()
        .filter(|(_, id, _)| id.starts_with("document:"))
        .collect();
    let query = [
        "create-schema",
        "--owner",
        "information-register:Codes",
        "--kind",
        "dimension",
    ];
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    for main in [false, true] {
        let before =
            periodic_attribute_xml(&original, "Independent", "Second", [main, false, false]);
        fs::write(&owner, &before).unwrap();
        let schema = json_output(&root, "en", &query, None, true);
        let groups = schema["result"]["capabilities"].get("sameFamilyReferenceCombinations");
        if main {
            assert_eq!(
                groups.unwrap(),
                &json!([{"kind":"Catalog","minMembers":2,"maxMembers":2,"caption":{"en-US":"Catalog","ru-RU":"Справочник"}}])
            );
        } else {
            assert_eq!(
                groups.unwrap(),
                &json!([{"kind":"Document","minMembers":2,"maxMembers":5,"caption":{"en-US":"Document","ru-RU":"Документ"}}])
            );
        }
        let mut request = json!({"schemaVersion":1,"request":{"owner":"information-register:Codes","snapshot":schema["result"]["snapshot"],"kind":"dimension","name":"DocumentKey","types":[]}});
        for size in 1..=if main { 1 } else { 5 } {
            request["request"]["types"] = json!(
                docs[..size]
                    .iter()
                    .map(|(_, id, _)| json!({"kind":"reference","object":id}))
                    .collect::<Vec<_>>()
            );
            let plan = json_output(&root, "en", &preview, Some(&request), true);
            let fragment = plan["result"]["changes"][0]["replacement"]
                .as_str()
                .unwrap();
            assert_eq!(fragment.matches("<v8:Type>").count(), size);
            assert!(
                fragment.contains("<FillValue xsi:nil=\"true\"/>")
                    && fragment.contains("<FillChecking>DontCheck</FillChecking>")
                    && fragment.contains("<Indexing>DontIndex</Indexing>")
                    && fragment.contains("<MainFilter>true</MainFilter>")
            );
            assert_eq!(
                plan["result"]["prepared"]["referenceSnapshots"]
                    .as_object()
                    .unwrap()
                    .len(),
                size
            );
            let last = &docs[size - 1].2;
            let target = fs::read_to_string(last).unwrap();
            fs::write(last, format!("{target}<!-- stale -->")).unwrap();
            json_output(&root, "en", &apply, Some(&plan), false);
            fs::write(
                last,
                target.replace(
                    "</Document>",
                    "<ObjectBelonging>Adopted</ObjectBelonging></Document>",
                ),
            )
            .unwrap();
            json_output(&root, "en", &preview, Some(&request), false);
            json_output(&root, "en", &apply, Some(&plan), false);
            assert_eq!(fs::read_to_string(&owner).unwrap(), before);
            fs::write(last, target).unwrap();
            json_output(&root, "en", &apply, Some(&plan), true);
            assert!(fs::read_to_string(&owner).unwrap().contains(fragment));
            fs::write(&owner, &before).unwrap();
        }
        reject_second_document_dimension_shapes(&root, &owner, &before, &request, &docs, main);
    }
}

fn reject_second_document_dimension_shapes(
    root: &TestDir,
    owner: &std::path::Path,
    before: &str,
    request: &Value,
    docs: &[&(String, String, std::path::PathBuf)],
    main: bool,
) {
    let types: Vec<_> = docs
        .iter()
        .map(|(_, id, _)| json!({"kind":"reference","object":id}))
        .collect();
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let mut req = request.clone();
    for invalid in [
        json!(types[..if main { 2 } else { 6 }]),
        json!([types[0], types[0]]),
        json!([types[0],{"kind":"reference","object":"catalog:Goods"}]),
    ] {
        req["request"]["types"] = invalid;
        json_output(root, "en", &preview, Some(&req), false);
        assert_eq!(fs::read_to_string(owner).unwrap(), before);
    }
    req["request"]["types"] = json!([types[0]]);
    for changed in [
        before.replace(">Second<", ">Month<"),
        before
            .replace(">Second<", ">Quarter<")
            .replace("MainFilterOnPeriod>true", "MainFilterOnPeriod>false"),
        before.replace(">Second<", ">Year<"),
        before
            .replace(">Independent<", ">RecorderSubordinate<")
            .replace(">Second<", ">Year<"),
        before.replace(
            "EnableTotalsSliceFirst>false",
            "EnableTotalsSliceFirst>true",
        ),
        before.replace("EnableTotalsSliceLast>false", "EnableTotalsSliceLast>true"),
        before.replace(
            "</InformationRegister>",
            "<ObjectBelonging>Adopted</ObjectBelonging></InformationRegister>",
        ),
    ] {
        fs::write(owner, &changed).unwrap();
        let schema = json_output(
            root,
            "en",
            &[
                "create-schema",
                "--owner",
                "information-register:Codes",
                "--kind",
                "dimension",
            ],
            None,
            true,
        );
        assert!(
            schema["result"]["references"]
                .as_array()
                .unwrap()
                .iter()
                .all(|r| r["kind"] != "Document")
        );
        req["request"]["snapshot"] = schema["result"]["snapshot"].clone();
        json_output(root, "en", &preview, Some(&req), false);
        assert_eq!(fs::read_to_string(owner).unwrap(), changed);
    }
    fs::write(owner, before).unwrap();
}

#[test]
fn xml_220_independent_day_second_reference_dimensions_exact_profiles() {
    let root = fixture();
    let refs = declare_reference_members(&root, 12);
    let (enum_target, _) = declare_position_enum_members(&root);
    let owner = declare_codes_register(&root, DIRECT_RESOURCE_DIMENSION);
    let original = fs::read_to_string(&owner).unwrap();
    let cats: Vec<_> = refs
        .iter()
        .filter(|(_, id, _)| id.starts_with("catalog:"))
        .collect();
    let docs: Vec<_> = refs
        .iter()
        .filter(|(_, id, _)| id.starts_with("document:"))
        .collect();
    let reference = |id: &str| json!({"kind":"reference","object":id});
    let doc_types: Vec<_> = docs.iter().map(|(_, id, _)| reference(id)).collect();
    for (period, main, doc_max) in [
        ("Day", false, 3),
        ("Day", true, 1),
        ("Second", false, 5),
        ("Second", true, 1),
    ] {
        let before = periodic_attribute_xml(&original, "Independent", period, [main, false, false]);
        fs::write(&owner, &before).unwrap();
        let schema = json_output(&root, "en", DIMENSION_SCHEMA_ARGS, None, true);
        let groups = schema["result"]["capabilities"]["sameFamilyReferenceCombinations"]
            .as_array()
            .unwrap();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0]["kind"], if main { "Catalog" } else { "Document" });
        assert_eq!(groups[0]["maxMembers"], if main { 2 } else { doc_max });
        let mut req = json!({"schemaVersion":1,"request":{"owner":"information-register:Codes","snapshot":schema["result"]["snapshot"],"kind":"dimension","name":"ReferenceKey","types":[]}});
        let sizes: &[usize] = if period == "Day" && !main {
            &[1, 2, 3]
        } else {
            &[1]
        };
        for &size in sizes {
            check_direct_recorder_dimension_plan(
                &root,
                &owner,
                &before,
                &req,
                json!(doc_types[..size]),
                &docs[size - 1].2,
            );
        }
        check_direct_recorder_dimension_plan(
            &root,
            &owner,
            &before,
            &req,
            json!([reference("enum:Status")]),
            &enum_target,
        );
        let cat_pair = json!([reference(&cats[0].1), reference(&cats[1].1)]);
        if main {
            check_direct_recorder_dimension_plan(
                &root,
                &owner,
                &before,
                &req,
                cat_pair.clone(),
                &cats[1].2,
            );
        }
        let preview = [
            "add",
            "--input",
            "-",
            "--dry-run",
            "--no-input",
            "--format",
            "json",
        ];
        if !main {
            req["request"]["types"] = cat_pair;
            json_output(&root, "en", &preview, Some(&req), false);
        }
        for invalid in [
            json!(doc_types[..=doc_max]),
            json!([reference("enum:Status"), reference("enum:Properties")]),
            json!([
                reference(&cats[0].1),
                reference(&cats[1].1),
                reference(&cats[2].1)
            ]),
            json!([doc_types[0], reference(&cats[0].1)]),
            json!([reference("enum:Status"), doc_types[0]]),
        ] {
            req["request"]["types"] = invalid;
            json_output(&root, "en", &preview, Some(&req), false);
        }
        reject_independent_day_second_dimension_owners(&root, &owner, &before, &mut req, &preview);
    }
}

fn reject_independent_day_second_dimension_owners(
    root: &TestDir,
    owner: &std::path::Path,
    before: &str,
    req: &mut Value,
    preview: &[&str],
) {
    req["request"]["types"] = json!([{"kind":"reference","object":"enum:Status"}]);
    for changed in [
        before.replace(
            "EnableTotalsSliceFirst>false",
            "EnableTotalsSliceFirst>true",
        ),
        before.replace("EnableTotalsSliceLast>false", "EnableTotalsSliceLast>true"),
        before.replace(
            "</InformationRegister>",
            "<ObjectBelonging>Adopted</ObjectBelonging></InformationRegister>",
        ),
    ] {
        fs::write(owner, &changed).unwrap();
        let schema = json_output(root, "en", DIMENSION_SCHEMA_ARGS, None, true);
        req["request"]["snapshot"] = schema["result"]["snapshot"].clone();
        json_output(root, "en", preview, Some(req), false);
        assert_eq!(fs::read_to_string(owner).unwrap(), changed);
    }
}
#[test]
fn xml_220_independent_calendar_reference_dimensions_exact_profiles() {
    let root = fixture();
    let refs = declare_reference_members(&root, 14);
    let (enum_target, _) = declare_position_enum_members(&root);
    declare_exchange_account_types(&root);
    let chart = native_chart_ref_fixture(
        root.0.join("src/ChartsOfAccounts/Accounts.xml"),
        "ChartOfAccounts",
        "Accounts",
        "chart-of-accounts:Accounts",
    );
    fs::write(&chart.target, chart.xml.replace("2.22", "2.20")).unwrap();
    let owner = declare_codes_register(&root, DIRECT_RESOURCE_DIMENSION);
    let original = fs::read_to_string(&owner).unwrap();
    let cats: Vec<_> = refs
        .iter()
        .filter(|(_, id, _)| id.starts_with("catalog:"))
        .collect();
    let docs: Vec<_> = refs
        .iter()
        .filter(|(_, id, _)| id.starts_with("document:"))
        .collect();
    let reference = |id: &str| json!({"kind":"reference","object":id});
    let doc_types: Vec<_> = docs.iter().map(|(_, id, _)| reference(id)).collect();
    for (period, main, doc_max, enum_allowed, cat_max, chart_allowed) in [
        ("Month", true, 0, true, 2, true),
        ("Month", false, 0, false, 1, false),
        ("Quarter", true, 6, false, 1, false),
        ("Quarter", false, 0, true, 1, false),
        ("Year", true, 0, true, 1, false),
        ("Year", false, 0, false, 1, false),
    ] {
        let before = periodic_attribute_xml(&original, "Independent", period, [main, false, false]);
        fs::write(&owner, &before).unwrap();
        let schema = json_output(&root, "en", DIMENSION_SCHEMA_ARGS, None, true);
        let groups = schema["result"]["capabilities"]["sameFamilyReferenceCombinations"].as_array();
        let limit = |kind| {
            groups
                .and_then(|g| g.iter().find(|v| v["kind"] == kind))
                .and_then(|v| v["maxMembers"].as_u64())
        };
        assert_eq!(limit("Document"), (doc_max > 1).then_some(doc_max as u64));
        assert_eq!(limit("Catalog"), (cat_max > 1).then_some(2));
        let mut req = json!({"schemaVersion":1,"request":{"owner":"information-register:Codes","snapshot":schema["result"]["snapshot"],"kind":"dimension","name":"ReferenceKey","types":[]}});
        for size in 1..=doc_max {
            check_direct_recorder_dimension_plan(
                &root,
                &owner,
                &before,
                &req,
                json!(doc_types[..size]),
                &docs[size - 1].2,
            );
        }
        if enum_allowed {
            check_direct_recorder_dimension_plan(
                &root,
                &owner,
                &before,
                &req,
                json!([reference("enum:Status")]),
                &enum_target,
            );
        }
        if cat_max == 2 {
            check_direct_recorder_dimension_plan(
                &root,
                &owner,
                &before,
                &req,
                json!([reference(&cats[0].1), reference(&cats[1].1)]),
                &cats[1].2,
            );
        }
        if chart_allowed {
            check_direct_recorder_dimension_plan(
                &root,
                &owner,
                &before,
                &req,
                json!([reference("chart-of-accounts:Accounts")]),
                &chart.target,
            );
        }
        let invalid = calendar_invalid_cases(
            &doc_types[..=doc_max],
            &[
                reference(&cats[0].1),
                reference(&cats[1].1),
                reference(&cats[2].1),
            ],
            (enum_allowed, chart_allowed, cat_max == 2),
        );
        reject_calendar_dimension_plans(&root, &owner, &before, &mut req, invalid);
    }
}

fn calendar_invalid_cases(
    excess_docs: &[Value],
    cats: &[Value; 3],
    (enum_allowed, chart_allowed, catalog_pair): (bool, bool, bool),
) -> [(bool, Value); 8] {
    let reference = |id: &str| json!({"kind":"reference","object":id});
    [
        (false, json!(excess_docs)),
        (
            false,
            json!([reference("enum:Status"), reference("enum:Properties")]),
        ),
        (false, json!(cats)),
        (false, json!([excess_docs[0], cats[0]])),
        (
            false,
            json!([reference("chart-of-accounts:Accounts"), cats[0]]),
        ),
        (enum_allowed, json!([reference("enum:Status")])),
        (
            chart_allowed,
            json!([reference("chart-of-accounts:Accounts")]),
        ),
        (catalog_pair, json!(cats[..2])),
    ]
}

fn reject_calendar_dimension_plans(
    root: &TestDir,
    owner: &std::path::Path,
    before: &str,
    req: &mut Value,
    invalid: [(bool, Value); 8],
) {
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    for (allowed, types) in invalid {
        if !allowed {
            req["request"]["types"] = types;
            json_output(root, "en", &preview, Some(req), false);
        }
    }
    reject_independent_day_second_dimension_owners(root, owner, before, req, &preview);
}

#[test]
fn xml_220_independent_periodic_scalar_dimensions_exact_profiles() {
    let root = fixture();
    let owner = declare_codes_register(&root, DIRECT_RESOURCE_DIMENSION);
    let original = fs::read_to_string(&owner).unwrap();
    let date = json!({"kind":"date","fractions":"date"});
    let datetime = json!({"kind":"date","fractions":"dateTime"});
    let boolean = json!({"kind":"boolean"});
    let uuid = json!({"kind":"uuid"});
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    for (period, main) in [
        ("Day", false),
        ("Day", true),
        ("Second", false),
        ("Second", true),
        ("Month", true),
        ("Quarter", false),
        ("Quarter", true),
        ("Year", true),
    ] {
        let before = periodic_attribute_xml(&original, "Independent", period, [main, false, false]);
        fs::write(&owner, &before).unwrap();
        let schema = json_output(&root, "en", DIMENSION_SCHEMA_ARGS, None, true);
        let caps = &schema["result"]["capabilities"];
        let defaults = caps["primitiveTypes"].as_array().unwrap();
        let dates = caps["dateFractions"].as_array();
        let allowed_bool = (period == "Day" && main) || (period == "Quarter" && !main);
        assert_eq!(
            defaults.iter().any(|c| c["default"] == boolean),
            allowed_bool
        );
        assert_eq!(
            defaults.iter().any(|c| c["default"] == uuid),
            period == "Second"
        );
        if period == "Second" {
            assert_eq!(
                dates
                    .unwrap()
                    .iter()
                    .map(|d| d["value"].as_str().unwrap())
                    .collect::<Vec<_>>(),
                if main {
                    vec!["dateTime"]
                } else {
                    vec!["date", "dateTime"]
                }
            );
        }
        let mut req = json!({"schemaVersion":1,"request":{"owner":"information-register:Codes","snapshot":schema["result"]["snapshot"],"kind":"dimension","name":"ScalarKey","types":[]}});
        for (allowed, value, fraction) in [
            (period == "Second" && !main, &date, "Date"),
            (period == "Second", &datetime, "DateTime"),
            (period == "Second", &uuid, ""),
            (allowed_bool, &boolean, ""),
        ] {
            if allowed {
                check_scalar_dimension_plan(&root, &owner, &before, &mut req, value, fraction);
            } else {
                req["request"]["types"] = json!([value]);
                json_output(&root, "en", &preview, Some(&req), false);
            }
        }
        for invalid in [
            json!([{"kind":"date","fractions":"time"}]),
            json!([uuid, boolean]),
            json!([{"kind":"valueStorage"}]),
            json!([{"kind":"string","length":5,"fixed":false}]),
        ] {
            req["request"]["types"] = invalid;
            json_output(&root, "en", &preview, Some(&req), false);
        }
        let value = if period == "Second" { &uuid } else { &boolean };
        reject_independent_scalar_dimension_owners(
            &root, &owner, &before, &mut req, &preview, value,
        );
    }
}

fn reject_independent_scalar_dimension_owners(
    root: &TestDir,
    owner: &std::path::Path,
    before: &str,
    req: &mut Value,
    preview: &[&str],
    value: &Value,
) {
    for changed in [
        before.replace(
            "EnableTotalsSliceFirst>false",
            "EnableTotalsSliceFirst>true",
        ),
        before.replace("EnableTotalsSliceLast>false", "EnableTotalsSliceLast>true"),
        before.replace(
            "</InformationRegister>",
            "<ObjectBelonging>Adopted</ObjectBelonging></InformationRegister>",
        ),
    ] {
        fs::write(owner, &changed).unwrap();
        let schema = json_output(root, "en", DIMENSION_SCHEMA_ARGS, None, true);
        req["request"]["snapshot"] = schema["result"]["snapshot"].clone();
        req["request"]["types"] = json!([value]);
        json_output(root, "en", preview, Some(req), false);
        assert_eq!(fs::read_to_string(owner).unwrap(), changed);
    }
}

#[test]
fn direct_independent_periodic_catalog_dimensions_require_exact_profile_and_snapshots() {
    let root = fixture();
    let owner = declare_codes_register(&root, DIRECT_RESOURCE_DIMENSION);
    let catalog = root.0.join("src/Catalogs/Goods.xml");
    let configuration = root.0.join("src/Configuration.xml");
    let original_catalog = fs::read_to_string(&catalog).unwrap();
    let original_configuration = fs::read_to_string(&configuration).unwrap();
    let base = fs::read_to_string(&owner).unwrap()
        .replace("</WriteMode>", "</WriteMode><MainFilterOnPeriod>false</MainFilterOnPeriod><EnableTotalsSliceFirst>false</EnableTotalsSliceFirst><EnableTotalsSliceLast>false</EnableTotalsSliceLast>");
    let mut args = direct_resource_args(&["--type", "reference", "--reference", "catalog:Goods"]);
    args[1] = "dimension";
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    for period in ["Day", "Month", "Year", "Quarter", "Second"] {
        for main in ["true", "false"] {
            let before = base
                .replace(">Nonperiodical<", &format!(">{period}<"))
                .replace(
                    "MainFilterOnPeriod>false",
                    &format!("MainFilterOnPeriod>{main}"),
                );
            fs::write(&owner, &before).unwrap();
            let schema = json_output(&root, "en", DIMENSION_SCHEMA_ARGS, None, true);
            assert_eq!(schema["result"]["writable"], true);
            let refs = schema["result"]["references"].as_array().unwrap();
            let document_allowed =
                matches!(period, "Day" | "Second") || (period == "Quarter" && main == "true");
            let boolean_allowed =
                (period == "Day" && main == "true") || (period == "Quarter" && main == "false");
            assert_eq!(refs.len(), 1 + usize::from(document_allowed));
            assert!(
                refs.iter()
                    .any(|reference| reference["object"] == "catalog:Goods")
            );
            assert_eq!(
                schema["result"]["capabilities"]["primitiveTypes"]
                    .as_array()
                    .unwrap()
                    .len(),
                if period == "Second" {
                    2
                } else {
                    usize::from(boolean_allowed)
                }
            );
            let plan = json_output(&root, "en", &args, None, true);
            assert_eq!(fs::read_to_string(&owner).unwrap(), before);
            fs::write(&catalog, format!("{original_catalog}<!-- stale -->")).unwrap();
            json_output(&root, "en", &apply, Some(&plan), false);
            assert_eq!(fs::read_to_string(&owner).unwrap(), before);
            fs::write(&catalog, &original_catalog).unwrap();
            json_output(&root, "en", &apply, Some(&plan), true);
            let after = fs::read_to_string(&owner).unwrap();
            assert!(
                after.contains("<v8:Type>cfg:CatalogRef.Goods</v8:Type>")
                    && after.contains(DIRECT_RESOURCE_DIMENSION)
            );
            assert!(after.contains("<Indexing>DontIndex</Indexing>") && !after.contains("TypeSet"));
            fs::write(&owner, &before).unwrap();
            for types in [
                vec!["--type", "reference", "--reference", "document:Sale"],
                vec!["--type", "boolean"],
            ] {
                let mut invalid = direct_resource_args(&types);
                invalid[1] = "dimension";
                let allowed = document_allowed && invalid.contains(&"document:Sale")
                    || boolean_allowed && invalid.contains(&"boolean");
                json_output(&root, "en", &invalid, None, allowed);
            }
            assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        }
    }
    let base = base.replace(">Nonperiodical<", ">Day<");
    for invalid in [
        base.replace(">Day<", ">RecorderPosition<"),
        base.replace(
            "EnableTotalsSliceFirst>false",
            "EnableTotalsSliceFirst>true",
        ),
        base.replace("EnableTotalsSliceLast>false", "EnableTotalsSliceLast>true"),
        base.replace("2.20", "2.22"),
    ] {
        fs::write(&owner, &invalid).unwrap();
        json_output(&root, "en", &args, None, false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), invalid);
    }
    fs::write(&owner, &base).unwrap();
    fs::write(
        &configuration,
        original_configuration.replace("2.20", "2.22"),
    )
    .unwrap();
    json_output(&root, "en", &args, None, false);
    assert_eq!(fs::read_to_string(&owner).unwrap(), base);
}

#[test]
fn xml_220_independent_periodic_reference_resources_exact_profiles() {
    let root = fixture();
    let refs = declare_reference_members(&root, 12);
    let docs: Vec<_> = refs
        .iter()
        .filter(|(_, id, _)| id.starts_with("document:"))
        .collect();
    let (_, enum_target) = declare_position_enum_members(&root);
    declare_exchange_account_types(&root);
    let chart = native_chart_ref_fixture(
        root.0.join("src/ChartsOfAccounts/Accounts.xml"),
        "ChartOfAccounts",
        "Accounts",
        "chart-of-accounts:Accounts",
    );
    fs::write(&chart.target, chart.xml.replace("2.22", "2.20")).unwrap();
    let owner = declare_codes_register(&root, DIRECT_RESOURCE_DIMENSION);
    let original = fs::read_to_string(&owner).unwrap();
    let reference = |id: &str| json!({"kind":"reference","object":id});
    let types: Vec<_> = docs.iter().map(|(_, id, _)| reference(id)).collect();
    for (period, main, max) in [
        ("Day", false, 5),
        ("Day", true, 1),
        ("Second", false, 3),
        ("Second", true, 3),
        ("Month", true, 0),
        ("Quarter", false, 0),
    ] {
        let before = periodic_attribute_xml(&original, "Independent", period, [main, false, false]);
        fs::write(&owner, &before).unwrap();
        let schema = json_output(&root, "en", DIRECT_RESOURCE_SCHEMA, None, true);
        let groups = schema["result"]["capabilities"]["sameFamilyReferenceCombinations"].as_array();
        let doc_max = groups
            .and_then(|gs| gs.iter().find(|g| g["kind"] == "Document"))
            .and_then(|g| g["maxMembers"].as_u64());
        assert_eq!(doc_max, (max > 1).then_some(max as u64));
        let enum_max = groups
            .and_then(|gs| gs.iter().find(|g| g["kind"] == "Enum"))
            .and_then(|g| g["maxMembers"].as_u64());
        assert_eq!(enum_max, (period == "Second" && !main).then_some(2));
        let mut req = json!({"schemaVersion":1,"request":{"owner":"information-register:Codes","snapshot":schema["result"]["snapshot"],"kind":"resource","name":"NewResource","types":[]}});
        for size in 1..=max {
            check_periodic_reference_resource(
                &root,
                &owner,
                &before,
                &mut req,
                json!(types[..size]),
                &docs[size - 1].2,
            );
        }
        if period == "Second" && !main {
            check_periodic_reference_resource(
                &root,
                &owner,
                &before,
                &mut req,
                json!([reference("enum:Status"), reference("enum:Properties")]),
                &enum_target,
            );
        }
        if max == 0 {
            check_periodic_reference_resource(
                &root,
                &owner,
                &before,
                &mut req,
                json!([reference(chart.id)]),
                &chart.target,
            );
        }
        reject_periodic_reference_resource_shapes(
            &root,
            &owner,
            &before,
            &mut req,
            &types,
            max,
            period == "Second" && !main,
        );
    }
}

fn check_periodic_reference_resource(
    root: &TestDir,
    owner: &std::path::Path,
    before: &str,
    req: &mut Value,
    types: Value,
    target: &std::path::Path,
) {
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    req["request"]["types"] = types;
    let plan = json_output(root, "en", &preview, Some(req), true);
    let count = req["request"]["types"].as_array().unwrap().len();
    let fragment = plan["result"]["changes"][0]["replacement"]
        .as_str()
        .unwrap();
    assert_eq!(fragment.matches("<v8:Type>").count(), count);
    assert!(
        fragment.contains("<FillValue xsi:nil=\"true\"/>")
            && fragment.contains("<FillChecking>DontCheck</FillChecking>")
            && fragment.contains("<Indexing>DontIndex</Indexing>")
    );
    assert_eq!(
        plan["result"]["prepared"]["referenceSnapshots"]
            .as_object()
            .unwrap()
            .len(),
        count
    );
    let xml = fs::read_to_string(target).unwrap();
    for changed in [
        format!("{xml}<!-- stale -->"),
        xml.replace(
            "</Properties>",
            "<ObjectBelonging>Adopted</ObjectBelonging></Properties>",
        ),
    ] {
        fs::write(target, &changed).unwrap();
        json_output(root, "en", &apply, Some(&plan), false);
        if !changed.ends_with("<!-- stale -->") {
            json_output(root, "en", &preview, Some(req), false);
        }
        assert_eq!(fs::read_to_string(owner).unwrap(), before);
    }
    if xml.contains("EnumRef.") || xml.contains("ChartOfAccountsRef.") {
        fs::write(
            target,
            xml.replace("category=\"Ref\"", "category=\"Object\""),
        )
        .unwrap();
        json_output(root, "en", &preview, Some(req), false);
    }
    fs::write(target, xml).unwrap();
    json_output(root, "en", &apply, Some(&plan), true);
    assert!(fs::read_to_string(owner).unwrap().contains(fragment));
    fs::write(owner, before).unwrap();
}

fn reject_periodic_reference_resource_shapes(
    root: &TestDir,
    owner: &std::path::Path,
    before: &str,
    req: &mut Value,
    types: &[Value],
    max: usize,
    enum_pair: bool,
) {
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    for invalid in [
        json!(types[..=max]),
        json!([types[0], types[0]]),
        json!([types[0],{"kind":"reference","object":"catalog:Goods"}]),
        json!([{"kind":"reference","object":"enum:Status"},{"kind":"reference","object":"enum:Properties"},{"kind":"reference","object":"enum:Other"}]),
    ] {
        req["request"]["types"] = invalid;
        json_output(root, "en", &preview, Some(req), false);
        assert_eq!(fs::read_to_string(owner).unwrap(), before);
    }
    if !enum_pair {
        req["request"]["types"] = json!([{"kind":"reference","object":"enum:Status"},{"kind":"reference","object":"enum:Properties"}]);
        json_output(root, "en", &preview, Some(req), false);
    }
    for changed in [
        before.replace(
            "EnableTotalsSliceFirst>false",
            "EnableTotalsSliceFirst>true",
        ),
        before.replace("EnableTotalsSliceLast>false", "EnableTotalsSliceLast>true"),
        before.replace(
            "</InformationRegister>",
            "<ObjectBelonging>Adopted</ObjectBelonging></InformationRegister>",
        ),
    ] {
        fs::write(owner, &changed).unwrap();
        let schema = json_output(root, "en", DIRECT_RESOURCE_SCHEMA, None, true);
        req["request"]["snapshot"] = schema["result"]["snapshot"].clone();
        req["request"]["types"] = if max == 0 {
            json!([{"kind":"reference","object":"chart-of-accounts:Accounts"}])
        } else {
            json!([types[0]])
        };
        json_output(root, "en", &preview, Some(req), false);
        assert_eq!(fs::read_to_string(owner).unwrap(), changed);
    }
}

fn independent_date_resource_count(period: &str, main: &str) -> usize {
    3 + usize::from(
        matches!(period, "Day" | "Month" | "Second") || (period == "Year" && main == "true"),
    )
}

fn assert_borrowed_characteristic_rejected(
    root: &TestDir,
    chart: &std::path::Path,
    owner: &std::path::Path,
    xml: &str,
    before: &str,
    plan: &Value,
) {
    let reference = "chart-of-characteristic-types:Properties";
    let args = direct_resource_args(&["--type", "characteristic-value", "--reference", reference]);
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    // Both legal locations of ownership markers invalidate the exact own
    // characteristic profile, including a previously reviewed write.
    for invalid in [
        xml.replace(
            "</ChartOfCharacteristicTypes>",
            "<ObjectBelonging>Adopted</ObjectBelonging></ChartOfCharacteristicTypes>",
        ),
        xml.replace(
            "</Properties>",
            "<ExtendedConfigurationObject/></Properties>",
        ),
    ] {
        fs::write(chart, &invalid).unwrap();
        let fresh = json_output(root, "en", DIRECT_RESOURCE_SCHEMA, None, true);
        assert!(
            fresh["result"]["references"]
                .as_array()
                .unwrap()
                .iter()
                .all(|r| r["object"] != reference)
        );
        json_output(root, "en", &args, None, false);
        json_output(root, "en", &apply, Some(plan), false);
        assert_eq!(fs::read_to_string(owner).unwrap(), before);
    }
}

#[test]
fn xml_220_characteristic_value_resource_is_not_a_chart_reference() {
    let root = fixture();
    let chart = declare_properties_reference(
        &root,
        "ChartOfCharacteristicTypes",
        "ChartsOfCharacteristicTypes",
    );
    let fixture = native_chart_ref_fixture(
        chart.clone(),
        "ChartOfCharacteristicTypes",
        "Properties",
        "chart-of-characteristic-types:Properties",
    );
    let xml=fixture.xml.replace("2.22","2.20").replace("</InternalInfo>",r#"<xr:GeneratedType name="Characteristic.Properties" category="Characteristic"><xr:TypeId>11111111-1111-4111-8111-000000000031</xr:TypeId><xr:ValueId>11111111-1111-4111-8111-000000000032</xr:ValueId></xr:GeneratedType></InternalInfo>"#).replace("</Properties>","<Type><v8:Type>xs:string</v8:Type><v8:Type>xs:decimal</v8:Type><v8:NumberQualifiers><v8:Digits>10</v8:Digits><v8:FractionDigits>2</v8:FractionDigits><v8:AllowedSign>Any</v8:AllowedSign></v8:NumberQualifiers><v8:StringQualifiers><v8:Length>30</v8:Length><v8:AllowedLength>Variable</v8:AllowedLength></v8:StringQualifiers></Type></Properties>");
    fs::write(&chart, &xml).unwrap();
    let owner = declare_codes_register(&root, DIRECT_RESOURCE_DIMENSION);
    let original = fs::read_to_string(&owner).unwrap();
    let reference = "chart-of-characteristic-types:Properties";
    let args = direct_resource_args(&["--type", "characteristic-value", "--reference", reference]);
    let wrong = direct_resource_args(&["--type", "reference", "--reference", reference]);
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    for (period, main, allowed) in [
        ("Month", true, true),
        ("Quarter", false, true),
        ("Second", true, true),
        ("Day", true, false),
        ("Month", false, false),
        ("Quarter", true, false),
        ("Second", false, false),
    ] {
        let before = periodic_attribute_xml(&original, "Independent", period, [main, false, false]);
        fs::write(&owner, &before).unwrap();
        let schema = json_output(&root, "en", DIRECT_RESOURCE_SCHEMA, None, true);
        let candidate = schema["result"]["references"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["object"] == reference);
        assert_eq!(candidate.is_some(), allowed);
        json_output(&root, "en", &wrong, None, false);
        let plan = json_output(&root, "en", &args, None, allowed);
        if !allowed {
            continue;
        }
        let candidate = candidate.unwrap();
        assert_eq!(candidate["key"]["name"], "Characteristic.Properties");
        assert_eq!(candidate["singleOnly"], true);
        assert_eq!(
            plan["result"]["prepared"]["request"]["types"],
            json!([{"kind":"characteristicValue","object":reference}])
        );
        assert_eq!(
            plan["result"]["prepared"]["referenceSnapshots"]
                .as_object()
                .unwrap()
                .len(),
            1
        );
        assert!(
            plan["result"]["prepared"]
                .get("definedTypeSnapshot")
                .is_none()
        );
        let fragment = plan["result"]["changes"][0]["replacement"]
            .as_str()
            .unwrap();
        for marker in [
            "<v8:TypeSet>cfg:Characteristic.Properties</v8:TypeSet>",
            "<FillValue xsi:nil=\"true\"/>",
            "<FillChecking>DontCheck</FillChecking>",
            "<Indexing>DontIndex</Indexing>",
        ] {
            assert!(
                fragment.contains(marker),
                "marker {marker}, fragment {fragment}"
            );
        }
        assert_borrowed_characteristic_rejected(&root, &chart, &owner, &xml, &before, &plan);
        let invalid = xml.replace("Characteristic.Properties", "Characteristic.Other");
        fs::write(&chart, &invalid).unwrap();
        json_output(&root, "en", &apply, Some(&plan), false);
        json_output(&root, "en", &args, None, false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        fs::write(&chart, &xml).unwrap();
        json_output(&root, "en", &apply, Some(&plan), true);
        assert!(fs::read_to_string(&owner).unwrap().contains(fragment));
    }
}

#[test]
fn xml_220_independent_periodic_date_resources_exact_profiles() {
    let root = fixture();
    let owner = declare_codes_register(&root, DIRECT_RESOURCE_DIMENSION);
    let original = fs::read_to_string(&owner).unwrap();
    let config = root.0.join("src/Configuration.xml");
    let orig_config = fs::read_to_string(&config).unwrap();
    for (period, main) in [
        ("Day", false),
        ("Day", true),
        ("Month", false),
        ("Month", true),
        ("Second", false),
        ("Second", true),
        ("Year", false),
        ("Year", true),
        ("Quarter", false),
        ("Quarter", true),
    ] {
        let before = periodic_attribute_xml(&original, "Independent", period, [main, false, false]);
        fs::write(&owner, &before).unwrap();
        let schema = json_output(&root, "en", DIRECT_RESOURCE_SCHEMA, None, true);
        let caps = &schema["result"]["capabilities"];
        let allow_date = matches!(period, "Day" | "Month" | "Second") || (period == "Year" && main);
        let allow_datetime = period == "Second" || (period == "Day" && main);
        assert_eq!(
            caps["primitiveTypes"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c["default"]["kind"] == "date"),
            allow_date
        );
        if allow_date {
            let fractions: Vec<_> = caps["dateFractions"]
                .as_array()
                .unwrap()
                .iter()
                .map(|c| c["value"].as_str().unwrap())
                .collect();
            assert_eq!(
                fractions,
                if allow_datetime {
                    vec!["date", "dateTime"]
                } else {
                    vec!["date"]
                }
            );
        }
        for (allowed, fraction, native) in [
            (allow_date, "date", "Date"),
            (allow_datetime, "date-time", "DateTime"),
            (false, "time", "Time"),
        ] {
            let args = direct_resource_args(&["--type", "date", "--date-fractions", fraction]);
            let plan = json_output(&root, "en", &args, None, allowed);
            if allowed {
                let fragment = plan["result"]["changes"][0]["replacement"]
                    .as_str()
                    .unwrap();
                assert!(
                    fragment.contains(&format!("<v8:DateFractions>{native}</v8:DateFractions>"))
                );
                for marker in [
                    "<FillValue xsi:nil=\"true\"/>",
                    "<FillChecking>DontCheck</FillChecking>",
                    "<Indexing>DontIndex</Indexing>",
                ] {
                    assert!(fragment.contains(marker));
                }
                let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
                fs::write(&owner, format!("{before}<!-- stale -->")).unwrap();
                json_output(&root, "en", &apply, Some(&plan), false);
                fs::write(&owner, &before).unwrap();
                json_output(&root, "en", &apply, Some(&plan), true);
                assert!(fs::read_to_string(&owner).unwrap().contains(fragment));
                fs::write(&owner, &before).unwrap();
            }
            assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        }
        let args = direct_resource_args(&["--type", "date", "--date-fractions", "date"]);
        for changed in [
            before.replace(
                "EnableTotalsSliceFirst>false",
                "EnableTotalsSliceFirst>true",
            ),
            before.replace("EnableTotalsSliceLast>false", "EnableTotalsSliceLast>true"),
            before.replace(
                "</InformationRegister>",
                "<ObjectBelonging>Adopted</ObjectBelonging></InformationRegister>",
            ),
        ] {
            fs::write(&owner, &changed).unwrap();
            json_output(&root, "en", &args, None, false);
            assert_eq!(fs::read_to_string(&owner).unwrap(), changed);
        }
        fs::write(&owner, &before).unwrap();
        fs::write(&config, orig_config.replace("2.20", "2.22")).unwrap();
        json_output(&root, "en", &args, None, false);
        fs::write(&config, &orig_config).unwrap();
    }
}

#[test]
fn direct_independent_periodic_catalog_resources_require_exact_profile_and_snapshots() {
    let root = fixture();
    let owner = declare_codes_register(&root, DIRECT_RESOURCE_DIMENSION);
    let catalog = root.0.join("src/Catalogs/Goods.xml");
    let configuration = root.0.join("src/Configuration.xml");
    let original_catalog = fs::read_to_string(&catalog).unwrap();
    let original_configuration = fs::read_to_string(&configuration).unwrap();
    let base = fs::read_to_string(&owner).unwrap()
        .replace("</WriteMode>", "</WriteMode><MainFilterOnPeriod>false</MainFilterOnPeriod><EnableTotalsSliceFirst>false</EnableTotalsSliceFirst><EnableTotalsSliceLast>false</EnableTotalsSliceLast>");
    let args = direct_resource_args(&["--type", "reference", "--reference", "catalog:Goods"]);
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    for period in ["Day", "Month", "Year", "Quarter", "Second"] {
        for main in ["true", "false"] {
            let before = base
                .replace(">Nonperiodical<", &format!(">{period}<"))
                .replace(
                    "MainFilterOnPeriod>false",
                    &format!("MainFilterOnPeriod>{main}"),
                );
            fs::write(&owner, &before).unwrap();
            fs::write(
                &configuration,
                original_configuration.replace("2.20", "2.22"),
            )
            .unwrap();
            let mixed = json_output(&root, "en", DIRECT_RESOURCE_SCHEMA, None, true);
            assert!(
                !mixed["result"]["references"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|r| r["object"] == "catalog:Goods")
            );
            json_output(&root, "en", &args, None, false);
            assert_eq!(fs::read_to_string(&owner).unwrap(), before);
            fs::write(&configuration, &original_configuration).unwrap();
            let schema = json_output(&root, "en", DIRECT_RESOURCE_SCHEMA, None, true);
            assert_eq!(schema["result"]["writable"], true);
            let refs = schema["result"]["references"].as_array().unwrap();
            let direct_document = matches!(period, "Day" | "Second");
            assert_eq!(refs.len(), 1 + usize::from(direct_document));
            assert!(refs.iter().any(|r| r["object"] == "catalog:Goods"));
            assert_eq!(
                schema["result"]["capabilities"]["primitiveTypes"]
                    .as_array()
                    .unwrap()
                    .len(),
                independent_date_resource_count(period, main)
            );
            let plan = json_output(&root, "en", &args, None, true);
            assert_eq!(fs::read_to_string(&owner).unwrap(), before);
            fs::write(&catalog, format!("{original_catalog}<!-- stale -->")).unwrap();
            json_output(&root, "en", &apply, Some(&plan), false);
            assert_eq!(fs::read_to_string(&owner).unwrap(), before);
            fs::write(&catalog, &original_catalog).unwrap();
            json_output(&root, "en", &apply, Some(&plan), true);
            let after = fs::read_to_string(&owner).unwrap();
            assert!(
                after.contains("<v8:Type>cfg:CatalogRef.Goods</v8:Type>")
                    && after.contains(DIRECT_RESOURCE_DIMENSION)
            );
            assert!(after.contains("<Indexing>DontIndex</Indexing>") && !after.contains("TypeSet"));
            fs::write(&owner, &before).unwrap();
            for types in [
                vec!["--type", "reference", "--reference", "document:Sale"],
                vec!["--type", "date", "--date-fractions", "time"],
            ] {
                let invalid = direct_resource_args(&types);
                let allowed = direct_document && types.contains(&"document:Sale");
                json_output(&root, "en", &invalid, None, allowed);
            }
            assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        }
    }
    let base = base.replace(">Nonperiodical<", ">Day<");
    for invalid in [
        base.replace(">Day<", ">RecorderPosition<"),
        base.replace(
            "EnableTotalsSliceFirst>false",
            "EnableTotalsSliceFirst>true",
        ),
        base.replace("EnableTotalsSliceLast>false", "EnableTotalsSliceLast>true"),
        base.replace("2.20", "2.22"),
    ] {
        fs::write(&owner, &invalid).unwrap();
        json_output(&root, "en", &args, None, false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), invalid);
    }
    fs::write(&owner, &base).unwrap();
    fs::write(
        &configuration,
        original_configuration.replace("2.20", "2.22"),
    )
    .unwrap();
    json_output(&root, "en", &args, None, false);
    assert_eq!(fs::read_to_string(&owner).unwrap(), base);
}

#[test]
fn direct_independent_periodic_enum_resources_require_exact_profile_and_snapshots() {
    let root = fixture();
    declare_enum(&root);
    let owner = declare_codes_register(&root, DIRECT_RESOURCE_DIMENSION);
    let target = root.0.join("src/Enums/Status.xml");
    let configuration = root.0.join("src/Configuration.xml");
    let original_target = fs::read_to_string(&target).unwrap();
    let original_configuration = fs::read_to_string(&configuration).unwrap();
    let base = fs::read_to_string(&owner).unwrap()
        .replace("</WriteMode>", "</WriteMode><MainFilterOnPeriod>false</MainFilterOnPeriod><EnableTotalsSliceFirst>false</EnableTotalsSliceFirst><EnableTotalsSliceLast>false</EnableTotalsSliceLast>");
    let args = direct_resource_args(&["--type", "reference", "--reference", "enum:Status"]);
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    for period in ["Day", "Month", "Year", "Quarter", "Second"] {
        for main in ["true", "false"] {
            let before = base
                .replace(">Nonperiodical<", &format!(">{period}<"))
                .replace(
                    "MainFilterOnPeriod>false",
                    &format!("MainFilterOnPeriod>{main}"),
                );
            fs::write(&owner, &before).unwrap();
            fs::write(
                &configuration,
                original_configuration.replace("2.20", "2.22"),
            )
            .unwrap();
            let mixed = json_output(&root, "en", DIRECT_RESOURCE_SCHEMA, None, true);
            assert!(
                !mixed["result"]["references"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|r| r["object"] == "enum:Status")
            );
            json_output(&root, "en", &args, None, false);
            assert_eq!(fs::read_to_string(&owner).unwrap(), before);
            fs::write(&configuration, &original_configuration).unwrap();
            let schema = json_output(&root, "en", DIRECT_RESOURCE_SCHEMA, None, true);
            assert_eq!(schema["result"]["writable"], true);
            let refs = schema["result"]["references"].as_array().unwrap();
            let direct_document = matches!(period, "Day" | "Second");
            assert_eq!(refs.len(), 2 + usize::from(direct_document));
            for object in ["catalog:Goods", "enum:Status"] {
                assert!(refs.iter().any(|r| r["object"] == object));
            }
            assert_eq!(
                schema["result"]["capabilities"]["primitiveTypes"]
                    .as_array()
                    .unwrap()
                    .len(),
                independent_date_resource_count(period, main)
            );
            let plan = json_output(&root, "en", &args, None, true);
            assert_eq!(fs::read_to_string(&owner).unwrap(), before);
            fs::write(&target, format!("{original_target}<!-- stale -->")).unwrap();
            json_output(&root, "en", &apply, Some(&plan), false);
            assert_eq!(fs::read_to_string(&owner).unwrap(), before);
            fs::write(&target, &original_target).unwrap();
            json_output(&root, "en", &apply, Some(&plan), true);
            let after = fs::read_to_string(&owner).unwrap();
            assert!(
                after.contains("<v8:Type>cfg:EnumRef.Status</v8:Type>")
                    && after.contains(DIRECT_RESOURCE_DIMENSION)
            );
            assert!(after.contains("<Indexing>DontIndex</Indexing>") && !after.contains("TypeSet"));
            fs::write(&owner, &before).unwrap();
            for types in [
                vec!["--type", "reference", "--reference", "document:Sale"],
                vec!["--type", "date", "--date-fractions", "time"],
            ] {
                let invalid = direct_resource_args(&types);
                let allowed = direct_document && types.contains(&"document:Sale");
                json_output(&root, "en", &invalid, None, allowed);
            }
            assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        }
    }
    let base = base.replace(">Nonperiodical<", ">Day<");
    for invalid in [
        base.replace(">Day<", ">RecorderPosition<"),
        base.replace(
            "EnableTotalsSliceFirst>false",
            "EnableTotalsSliceFirst>true",
        ),
        base.replace("EnableTotalsSliceLast>false", "EnableTotalsSliceLast>true"),
        base.replace("2.20", "2.22"),
    ] {
        fs::write(&owner, &invalid).unwrap();
        json_output(&root, "en", &args, None, false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), invalid);
    }
    fs::write(&owner, &base).unwrap();
    fs::write(
        &configuration,
        original_configuration.replace("2.20", "2.22"),
    )
    .unwrap();
    json_output(&root, "en", &args, None, false);
    assert_eq!(fs::read_to_string(&owner).unwrap(), base);
}

#[test]
fn independent_periodic_boolean_resources_require_exact_owner_and_root_profiles() {
    let root = fixture();
    let owner = declare_codes_register(&root, DIRECT_RESOURCE_DIMENSION);
    let configuration = root.0.join("src/Configuration.xml");
    let original_configuration = fs::read_to_string(&configuration).unwrap();
    let base = fs::read_to_string(&owner).unwrap().replace(
        "</WriteMode>",
        "</WriteMode><MainFilterOnPeriod>false</MainFilterOnPeriod><EnableTotalsSliceFirst>false</EnableTotalsSliceFirst><EnableTotalsSliceLast>false</EnableTotalsSliceLast>",
    );
    let args = direct_resource_args(&["--type", "boolean"]);
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    for period in ["Day", "Month", "Year", "Quarter", "Second"] {
        for main in ["true", "false"] {
            let before = base
                .replace(">Nonperiodical<", &format!(">{period}<"))
                .replace(
                    "MainFilterOnPeriod>false",
                    &format!("MainFilterOnPeriod>{main}"),
                );
            fs::write(&owner, &before).unwrap();
            let schema = json_output(&root, "en", DIRECT_RESOURCE_SCHEMA, None, true);
            assert_eq!(schema["result"]["writable"], true);
            let choices = schema["result"]["capabilities"]["primitiveTypes"]
                .as_array()
                .unwrap();
            assert_eq!(choices.len(), independent_date_resource_count(period, main));
            for kind in ["boolean", "number"] {
                assert!(
                    choices
                        .iter()
                        .any(|choice| choice["default"]["kind"] == kind)
                );
            }
            for values in [
                vec!["--type", "reference", "--reference", "document:Sale"],
                vec!["--type", "number", "--digits", "39"],
                vec!["--type", "date", "--date-fractions", "time"],
            ] {
                let allowed =
                    matches!(period, "Day" | "Second") && values.contains(&"document:Sale");
                json_output(&root, "en", &direct_resource_args(&values), None, allowed);
                assert_eq!(fs::read_to_string(&owner).unwrap(), before);
            }
            let plan = json_output(&root, "en", &args, None, true);
            assert_eq!(fs::read_to_string(&owner).unwrap(), before);
            let stale = format!("{before}<!-- stale -->");
            fs::write(&owner, &stale).unwrap();
            json_output(&root, "en", &apply, Some(&plan), false);
            assert_eq!(fs::read_to_string(&owner).unwrap(), stale);
            fs::write(&owner, &before).unwrap();
            json_output(&root, "en", &apply, Some(&plan), true);
            let after = fs::read_to_string(&owner).unwrap();
            assert!(
                after.contains("<v8:Type>xs:boolean</v8:Type>")
                    && after.contains(DIRECT_RESOURCE_DIMENSION)
            );
            assert!(after.contains("<Indexing>DontIndex</Indexing>") && !after.contains("TypeSet"));
        }
    }
    let day = base.replace(">Nonperiodical<", ">Day<");
    for invalid in [
        day.replace(
            "EnableTotalsSliceFirst>false",
            "EnableTotalsSliceFirst>true",
        ),
        day.replace("EnableTotalsSliceLast>false", "EnableTotalsSliceLast>true"),
        day.replace("Independent", "RecorderSubordinate")
            .replace("MainFilterOnPeriod>false", "MainFilterOnPeriod>true"),
        day.replace("2.20", "2.22"),
        day.replace(">Day<", ">RecorderPosition<"),
    ] {
        fs::write(&owner, &invalid).unwrap();
        json_output(&root, "en", &args, None, false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), invalid);
    }
    fs::write(&owner, &day).unwrap();
    fs::write(
        &configuration,
        original_configuration.replace("2.20", "2.22"),
    )
    .unwrap();
    json_output(&root, "en", &args, None, false);
    assert_eq!(fs::read_to_string(&owner).unwrap(), day);
}

#[test]
fn independent_periodic_number_resources_require_exact_profiles_and_qualifiers() {
    let root = fixture();
    let owner = declare_codes_register(&root, DIRECT_RESOURCE_DIMENSION);
    let configuration = root.0.join("src/Configuration.xml");
    let original_configuration = fs::read_to_string(&configuration).unwrap();
    let base = fs::read_to_string(&owner).unwrap().replace(
        "</WriteMode>", "</WriteMode><MainFilterOnPeriod>false</MainFilterOnPeriod><EnableTotalsSliceFirst>false</EnableTotalsSliceFirst><EnableTotalsSliceLast>false</EnableTotalsSliceLast>");
    let args = direct_resource_args(&[
        "--type",
        "number",
        "--digits",
        "5",
        "--fraction-digits",
        "2",
        "--nonnegative",
    ]);
    for period in ["Day", "Month", "Year", "Quarter", "Second"] {
        for main in ["true", "false"] {
            let before = base
                .replace(">Nonperiodical<", &format!(">{period}<"))
                .replace(
                    "MainFilterOnPeriod>false",
                    &format!("MainFilterOnPeriod>{main}"),
                );
            fs::write(&owner, &before).unwrap();
            fs::write(
                &configuration,
                original_configuration.replace("2.20", "2.22"),
            )
            .unwrap();
            let mixed = json_output(&root, "en", DIRECT_RESOURCE_SCHEMA, None, true);
            assert!(
                !mixed["result"]["capabilities"]["primitiveTypes"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|choice| choice["default"]["kind"] == "number")
            );
            json_output(&root, "en", &args, None, false);
            assert_eq!(fs::read_to_string(&owner).unwrap(), before);
            fs::write(&configuration, &original_configuration).unwrap();
            assert_periodic_number_qualifiers(&root, &owner, &before);
            for invalid in [
                vec!["--type", "number", "--digits", "0"],
                vec!["--type", "number", "--digits", "39"],
                vec![
                    "--type",
                    "number",
                    "--digits",
                    "5",
                    "--fraction-digits",
                    "6",
                ],
                vec!["--type", "date", "--date-fractions", "time"],
            ] {
                json_output(&root, "en", &direct_resource_args(&invalid), None, false);
                assert_eq!(fs::read_to_string(&owner).unwrap(), before);
            }
        }
    }
    let day = base.replace(">Nonperiodical<", ">Day<");
    for invalid in [
        day.replace(
            "EnableTotalsSliceFirst>false",
            "EnableTotalsSliceFirst>true",
        ),
        day.replace("EnableTotalsSliceLast>false", "EnableTotalsSliceLast>true"),
        day.replace("2.20", "2.22"),
        day.replace(">Day<", ">RecorderPosition<"),
    ] {
        fs::write(&owner, &invalid).unwrap();
        json_output(&root, "en", &args, None, false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), invalid);
    }
}

fn assert_periodic_number_qualifiers(root: &TestDir, owner: &std::path::Path, before: &str) {
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    for (digits, fraction, nonnegative) in [
        ("15", "2", false),
        ("15", "2", true),
        ("10", "0", false),
        ("10", "0", true),
        ("1", "0", false),
        ("38", "0", false),
        ("38", "38", false),
        ("5", "2", true),
    ] {
        let mut values = vec![
            "--type",
            "number",
            "--digits",
            digits,
            "--fraction-digits",
            fraction,
        ];
        if nonnegative {
            values.push("--nonnegative");
        }
        let plan = json_output(root, "en", &direct_resource_args(&values), None, true);
        assert_eq!(fs::read_to_string(owner).unwrap(), before);
        json_output(root, "en", &apply, Some(&plan), true);
        let after = fs::read_to_string(owner).unwrap();
        assert!(
            after.contains("<v8:Type>xs:decimal</v8:Type>")
                && after.contains(DIRECT_RESOURCE_DIMENSION)
                && after.contains("<Indexing>DontIndex</Indexing>")
                && !after.contains("TypeSet")
        );
        for (tag, value) in [
            ("Digits", digits),
            ("FractionDigits", fraction),
            (
                "AllowedSign",
                if nonnegative { "Nonnegative" } else { "Any" },
            ),
        ] {
            assert!(after.contains(&format!("<v8:{tag}>{value}</v8:{tag}>")));
        }
        fs::write(owner, before).unwrap();
    }
}

#[test]
fn direct_recorder_enum_resources_require_exact_profile_and_snapshots() {
    let root = fixture();
    declare_enum(&root);
    let owner = declare_codes_register(&root, DIRECT_RESOURCE_DIMENSION);
    let target = root.0.join("src/Enums/Status.xml");
    let configuration = root.0.join("src/Configuration.xml");
    let original_target = fs::read_to_string(&target).unwrap();
    let original_configuration = fs::read_to_string(&configuration).unwrap();
    let base = fs::read_to_string(&owner).unwrap()
        .replace("Independent", "RecorderSubordinate")
        .replace("</WriteMode>", "</WriteMode><MainFilterOnPeriod>false</MainFilterOnPeriod><EnableTotalsSliceFirst>false</EnableTotalsSliceFirst><EnableTotalsSliceLast>false</EnableTotalsSliceLast>");
    let args = direct_resource_args(&["--type", "reference", "--reference", "enum:Status"]);
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    for period in [
        "Nonperiodical",
        "Day",
        "Month",
        "RecorderPosition",
        "Second",
    ] {
        let before = base.replace(">Nonperiodical<", &format!(">{period}<"));
        fs::write(&owner, &before).unwrap();
        fs::write(
            &configuration,
            original_configuration.replace("2.20", "2.22"),
        )
        .unwrap();
        let mixed = json_output(&root, "en", DIRECT_RESOURCE_SCHEMA, None, true);
        assert!(
            !mixed["result"]["references"]
                .as_array()
                .unwrap()
                .iter()
                .any(|choice| choice["object"] == "enum:Status")
        );
        json_output(&root, "en", &args, None, false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        fs::write(&configuration, &original_configuration).unwrap();
        let schema = json_output(&root, "en", DIRECT_RESOURCE_SCHEMA, None, true);
        assert_eq!(schema["result"]["writable"], true);
        let refs = schema["result"]["references"].as_array().unwrap();
        let direct_document = matches!(period, "Nonperiodical" | "RecorderPosition" | "Second");
        assert_eq!(refs.len(), 2 + usize::from(direct_document));
        for object in ["catalog:Goods", "enum:Status"] {
            assert!(refs.iter().any(|r| r["object"] == object));
        }
        assert_eq!(
            schema["result"]["capabilities"]["primitiveTypes"]
                .as_array()
                .unwrap()
                .len(),
            4
        );
        let plan = json_output(&root, "en", &args, None, true);
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        fs::write(&target, format!("{original_target}<!-- stale -->")).unwrap();
        json_output(&root, "en", &apply, Some(&plan), false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        fs::write(&target, &original_target).unwrap();
        json_output(&root, "en", &apply, Some(&plan), true);
        let after = fs::read_to_string(&owner).unwrap();
        assert!(
            after.contains("<v8:Type>cfg:EnumRef.Status</v8:Type>")
                && after.contains(DIRECT_RESOURCE_DIMENSION)
        );
        assert!(after.contains("<Indexing>DontIndex</Indexing>") && !after.contains("TypeSet"));
        fs::write(&owner, &before).unwrap();
        for types in [
            vec!["--type", "reference", "--reference", "document:Sale"],
            vec!["--type", "string", "--length", "10", "--fixed-length"],
        ] {
            let invalid = direct_resource_args(&types);
            let allowed = direct_document && types.contains(&"document:Sale");
            json_output(&root, "en", &invalid, None, allowed);
        }
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
    }
    for invalid in [
        base.replace("MainFilterOnPeriod>false", "MainFilterOnPeriod>true"),
        base.replace(
            "EnableTotalsSliceFirst>false",
            "EnableTotalsSliceFirst>true",
        ),
        base.replace("EnableTotalsSliceLast>false", "EnableTotalsSliceLast>true"),
        base.replace("2.20", "2.22"),
    ] {
        fs::write(&owner, &invalid).unwrap();
        json_output(&root, "en", &args, None, false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), invalid);
    }
    fs::write(&owner, &base).unwrap();
    fs::write(
        &configuration,
        original_configuration.replace("2.20", "2.22"),
    )
    .unwrap();
    json_output(&root, "en", &args, None, false);
    assert_eq!(fs::read_to_string(&owner).unwrap(), base);
}

#[test]
fn direct_recorder_boolean_resources_require_exact_profile_and_stale_owner_guard() {
    let root = fixture();
    declare_enum(&root);
    let owner = declare_codes_register(&root, DIRECT_RESOURCE_DIMENSION);
    let config = root.0.join("src/Configuration.xml");
    let configuration = fs::read_to_string(&config).unwrap();
    let base = fs::read_to_string(&owner).unwrap().replace("Independent", "RecorderSubordinate").replace("</WriteMode>", "</WriteMode><MainFilterOnPeriod>false</MainFilterOnPeriod><EnableTotalsSliceFirst>false</EnableTotalsSliceFirst><EnableTotalsSliceLast>false</EnableTotalsSliceLast>");
    let args = direct_resource_args(&["--type", "boolean"]);
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    for period in [
        "Nonperiodical",
        "Day",
        "Month",
        "RecorderPosition",
        "Second",
    ] {
        let before = base.replace(">Nonperiodical<", &format!(">{period}<"));
        fs::write(&owner, &before).unwrap();
        let schema = json_output(&root, "en", DIRECT_RESOURCE_SCHEMA, None, true);
        let choices = schema["result"]["capabilities"]["primitiveTypes"]
            .as_array()
            .unwrap();
        assert_eq!(choices.len(), 4);
        for kind in ["boolean", "number", "date", "string"] {
            assert!(choices.iter().any(|c| c["default"]["kind"] == kind));
        }
        let refs = schema["result"]["references"].as_array().unwrap();
        for target in ["catalog:Goods", "enum:Status"] {
            assert!(refs.iter().any(|c| c["object"] == target));
        }
        let plan = json_output(&root, "en", &args, None, true);
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        let stale = format!("{before}<!-- stale -->");
        fs::write(&owner, &stale).unwrap();
        json_output(&root, "en", &apply, Some(&plan), false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), stale);
        fs::write(&owner, &before).unwrap();
        json_output(&root, "en", &apply, Some(&plan), true);
        let after = fs::read_to_string(&owner).unwrap();
        assert!(
            after.contains("<v8:Type>xs:boolean</v8:Type>")
                && after.contains("<Indexing>DontIndex</Indexing>")
                && after.contains(DIRECT_RESOURCE_DIMENSION)
        );
        assert!(!after.contains("TypeSet"));
        fs::write(&owner, &before).unwrap();
        let mut dimension = args.clone();
        dimension[1] = "dimension";
        json_output(&root, "en", &dimension, None, period != "Day");
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
    }
    for invalid in [
        base.replace("MainFilterOnPeriod>false", "MainFilterOnPeriod>true"),
        base.replace(
            "EnableTotalsSliceFirst>false",
            "EnableTotalsSliceFirst>true",
        ),
        base.replace("EnableTotalsSliceLast>false", "EnableTotalsSliceLast>true"),
        base.replace("2.20", "2.22"),
        base.replace(">Nonperiodical<", ">Year<"),
    ] {
        fs::write(&owner, &invalid).unwrap();
        json_output(&root, "en", &args, None, false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), invalid);
    }
    fs::write(&owner, &base).unwrap();
    fs::write(config, configuration.replace("2.20", "2.22")).unwrap();
    json_output(&root, "en", &args, None, false);
    assert_eq!(fs::read_to_string(&owner).unwrap(), base);
}

#[test]
fn independent_periodic_variable_strings_are_scoped_and_bounded() {
    let root = fixture();
    declare_enum(&root);
    let owner = declare_codes_register(&root, DIRECT_RESOURCE_DIMENSION);
    let config = root.0.join("src/Configuration.xml");
    let config_xml = fs::read_to_string(&config).unwrap();
    let base = fs::read_to_string(&owner).unwrap().replace("</WriteMode>", "</WriteMode><MainFilterOnPeriod>false</MainFilterOnPeriod><EnableTotalsSliceFirst>false</EnableTotalsSliceFirst><EnableTotalsSliceLast>false</EnableTotalsSliceLast>");
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    for period in ["Day", "Month", "Year", "Quarter", "Second"] {
        for main in ["true", "false"] {
            let before = base
                .replace(">Nonperiodical<", &format!(">{period}<"))
                .replace(
                    "MainFilterOnPeriod>false",
                    &format!("MainFilterOnPeriod>{main}"),
                );
            fs::write(&owner, &before).unwrap();
            let schema = json_output(&root, "en", DIRECT_RESOURCE_SCHEMA, None, true);
            let caps = &schema["result"]["capabilities"];
            assert_eq!(caps["stringFixedSupported"], false);
            assert_eq!(caps["limits"]["stringLengthMin"], 0);
            assert_eq!(caps["limits"]["stringLengthMax"], 1024);
            let supported = caps["primitiveTypes"].as_array().unwrap();
            assert_eq!(
                supported.len(),
                independent_date_resource_count(period, main)
            );
            for kind in ["string", "boolean", "number"] {
                assert!(supported.iter().any(|c| c["default"]["kind"] == kind));
            }
            let refs = schema["result"]["references"].as_array().unwrap();
            for target in ["catalog:Goods", "enum:Status"] {
                assert!(refs.iter().any(|c| c["object"] == target));
            }
            for length in ["0", "1", "1024"] {
                let args = direct_resource_args(&["--type", "string", "--length", length]);
                let plan = json_output(&root, "en", &args, None, true);
                assert_eq!(fs::read_to_string(&owner).unwrap(), before);
                json_output(&root, "en", &apply, Some(&plan), true);
                let after = fs::read_to_string(&owner).unwrap();
                assert!(
                    after.contains("<v8:Type>xs:string</v8:Type>")
                        && after.contains(&format!("<v8:Length>{length}</v8:Length>"))
                        && after.contains("<v8:AllowedLength>Variable</v8:AllowedLength>")
                        && after.contains(DIRECT_RESOURCE_DIMENSION)
                );
                fs::write(&owner, &before).unwrap();
            }
            for args in [
                direct_resource_args(&["--type", "string", "--length", "1025"]),
                direct_resource_args(&["--type", "string", "--length", "20", "--fixed-length"]),
            ] {
                json_output(&root, "en", &args, None, false);
                assert_eq!(fs::read_to_string(&owner).unwrap(), before);
            }
            fs::write(&config, config_xml.replace("2.20", "2.22")).unwrap();
            let args = direct_resource_args(&["--type", "string", "--length", "10"]);
            json_output(&root, "en", &args, None, false);
            assert_eq!(fs::read_to_string(&owner).unwrap(), before);
            fs::write(&config, &config_xml).unwrap();
        }
    }
    let day = base.replace(">Nonperiodical<", ">Day<");
    let args = direct_resource_args(&["--type", "string", "--length", "10"]);
    for invalid in [
        day.replace(
            "EnableTotalsSliceFirst>false",
            "EnableTotalsSliceFirst>true",
        ),
        day.replace("EnableTotalsSliceLast>false", "EnableTotalsSliceLast>true"),
        day.replace("Independent", "RecorderSubordinate")
            .replace("MainFilterOnPeriod>false", "MainFilterOnPeriod>true"),
        day.replace("2.20", "2.22"),
    ] {
        fs::write(&owner, &invalid).unwrap();
        json_output(&root, "en", &args, None, false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), invalid);
    }
}

#[test]
fn recorder_string_resources_require_one_variable_string_and_a_current_profile() {
    let root = fixture();
    let owner = declare_codes_register(&root, DIRECT_RESOURCE_DIMENSION);
    let base = fs::read_to_string(&owner)
        .unwrap()
        .replace("Independent", "RecorderSubordinate")
        .replace(
            "</WriteMode>",
            concat!(
                "</WriteMode><MainFilterOnPeriod>false</MainFilterOnPeriod>",
                "<EnableTotalsSliceFirst>false</EnableTotalsSliceFirst>",
                "<EnableTotalsSliceLast>false</EnableTotalsSliceLast>"
            ),
        );
    for period in [
        "Nonperiodical",
        "Day",
        "Month",
        "RecorderPosition",
        "Second",
    ] {
        let before = base.replace(">Nonperiodical<", &format!(">{period}<"));
        check_variable_string_plan(&root, &owner, &before, "resource");
    }
    let args = direct_resource_args(&["--type", "string"]);
    for invalid in [
        base.replace(
            "EnableTotalsSliceFirst>false",
            "EnableTotalsSliceFirst>true",
        ),
        base.replace("EnableTotalsSliceLast>false", "EnableTotalsSliceLast>true"),
        base.replace("MainFilterOnPeriod>false", "MainFilterOnPeriod>true"),
        base.replace("2.20", "2.22"),
        base.replace(">Nonperiodical<", ">Year<"),
    ] {
        fs::write(&owner, &invalid).unwrap();
        json_output(&root, "en", &args, None, false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), invalid);
    }
}

fn reject_unverified_string_requests(root: &TestDir, request: &Value) {
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let mut input = json!({"schemaVersion":1,"request":request});
    input["request"]["types"][0]["fixed"] = json!(true);
    json_output(root, "en", &preview, Some(&input), false);
    input["request"]["types"] = json!([{"kind":"string","length":1},{"kind":"boolean"}]);
    json_output(root, "ru", &preview, Some(&input), false);
}

#[test]
fn periodic_attribute_strings_require_exact_profiles_and_current_root() {
    let root = fixture();
    let owner = declare_codes_register(&root, DIRECT_RESOURCE_DIMENSION);
    let day = periodic_attribute_xml(
        &fs::read_to_string(&owner).unwrap(),
        "Independent",
        "Day",
        [false; 3],
    );
    let recorder = day.replace("Independent", "RecorderSubordinate");
    for before in [&day, &recorder] {
        check_variable_string_plan(&root, &owner, before, "attribute");
        let args = direct_register_args(
            "attribute",
            &["--type", "string", "--length", "10", "--fixed-length"],
        );
        json_output(&root, "en", &args, None, false);
        assert_eq!(&fs::read_to_string(&owner).unwrap(), before);
    }

    let mut invalid_profiles = vec![
        day.replace(">Day<", ">Month<"),
        day.replace(">Day<", ">Year<"),
        day.replace(">Day<", ">Quarter<"),
        day.replace(">Day<", ">RecorderPosition<"),
        recorder.replace(">Day<", ">Second<"),
        recorder.replace(">Day<", ">Nonperiodical<"),
        recorder.replace("MainFilterOnPeriod>false", "MainFilterOnPeriod>true"),
        day.replace("Independent", "Unknown"),
        day.replace("<WriteMode>Independent</WriteMode>", ""),
        day.replace("2.20", "2.22"),
        day.replacen(
            "</Properties>",
            "<ObjectBelonging>Adopted</ObjectBelonging></Properties>",
            1,
        ),
        day.replacen(
            "</Properties>",
            "<ExtendedConfigurationObject/></Properties>",
            1,
        ),
    ];
    for flag in [
        "MainFilterOnPeriod",
        "EnableTotalsSliceFirst",
        "EnableTotalsSliceLast",
    ] {
        let element = format!("<{flag}>false</{flag}>");
        invalid_profiles.push(day.replace(&element, ""));
        invalid_profiles.push(day.replace(&element, &element.repeat(2)));
        invalid_profiles.push(day.replace(&element, &format!("<{flag}>invalid</{flag}>")));
        if flag != "MainFilterOnPeriod" {
            invalid_profiles.push(day.replace(&element, &format!("<{flag}>true</{flag}>")));
        }
    }
    let args = direct_register_args("attribute", &["--type", "string"]);
    for invalid in invalid_profiles {
        fs::write(&owner, &invalid).unwrap();
        json_output(&root, "ru", &args, None, false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), invalid);
    }
}

fn check_variable_string_plan(root: &TestDir, owner: &std::path::Path, before: &str, kind: &str) {
    let config = root.0.join("src/Configuration.xml");
    let configuration = fs::read_to_string(&config).unwrap();
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    fs::write(owner, before).unwrap();
    let schema_args = [
        "create-schema",
        "--owner",
        "information-register:Codes",
        "--kind",
        kind,
    ];
    let schema = json_output(root, "ru", &schema_args, None, true);
    assert_eq!(schema, json_output(root, "en", &schema_args, None, true));
    let caps = &schema["result"]["capabilities"];
    assert_eq!(schema["result"]["writable"], true);
    assert_eq!(caps["stringFixedSupported"], false);
    assert_eq!(caps["allowedLength"].as_array().unwrap().len(), 1);
    assert_eq!(caps["allowedLength"][0]["value"], false);
    if kind == "attribute" {
        let choices = caps["primitiveTypes"].as_array().unwrap();
        assert_eq!(
            choices[0]["default"],
            json!({"kind":"string","length":0,"fixed":false})
        );
        let references = schema["result"]["references"].as_array().unwrap();
        if before.contains("<WriteMode>RecorderSubordinate</WriteMode>") {
            assert_eq!(choices.len(), 2);
            assert_eq!(references.len(), 1);
            assert_eq!(references[0]["object"], "catalog:Goods");
        } else {
            assert_eq!(choices.len(), 3);
            assert_eq!(
                choices
                    .iter()
                    .find(|choice| choice["default"]["kind"] == "date")
                    .unwrap()["default"],
                json!({"kind":"date","fractions":"date"})
            );
            assert_eq!(references.as_slice(), &[] as &[serde_json::Value]);
        }
    }
    assert_eq!(caps["limits"]["stringLengthMin"], 0);
    assert_eq!(caps["limits"]["stringLengthMax"], 1024);
    for length in [0, 1, 1024] {
        let text = length.to_string();
        let args = direct_register_args(kind, &["--type", "string", "--length", &text]);
        let plan = json_output(root, "ru", &args, None, true);
        assert_eq!(fs::read_to_string(owner).unwrap(), before);
        let prepared = &plan["result"]["prepared"];
        assert!(prepared.get("referenceSnapshots").is_none());
        assert!(prepared.get("definedTypeSnapshot").is_none());
        assert_eq!(
            prepared["request"]["types"],
            json!([{"kind":"string","length":length,"fixed":false}])
        );
        if length == 1 {
            reject_unverified_string_requests(root, &prepared["request"]);
            fs::write(&config, configuration.replace("2.20", "2.22")).unwrap();
            json_output(root, "en", &args, None, false);
            json_output(root, "ru", &apply, Some(&plan), false);
            assert_eq!(fs::read_to_string(owner).unwrap(), before);
            fs::write(&config, &configuration).unwrap();
        }
        json_output(root, "en", &apply, Some(&plan), true);
        let after = fs::read_to_string(owner).unwrap();
        let field = after
            .split_once("<Name>NewValue</Name>")
            .unwrap()
            .1
            .split_once(if kind == "attribute" {
                "</Attribute>"
            } else {
                "</Resource>"
            })
            .unwrap()
            .0;
        assert!(field.contains("<v8:Type>xs:string</v8:Type>"));
        assert!(field.contains(&format!("<v8:Length>{length}</v8:Length>")));
        assert!(field.contains("<v8:AllowedLength>Variable</v8:AllowedLength>"));
        assert!(field.contains("<Indexing>DontIndex</Indexing>"));
        assert!(!field.contains("TypeSet"));
        assert!(after.contains(DIRECT_RESOURCE_DIMENSION));
        fs::write(owner, before).unwrap();
    }
    let too_long = direct_register_args(kind, &["--type", "string", "--length", "1025"]);
    json_output(root, "en", &too_long, None, false);
    assert_eq!(fs::read_to_string(owner).unwrap(), before);
}

fn periodic_attribute_xml(
    original: &str,
    mode: &str,
    period: &str,
    [main, first, last]: [bool; 3],
) -> String {
    original
        .replace("Independent", mode)
        .replace(">Nonperiodical<", &format!(">{period}<"))
        .replace(
            "</WriteMode>",
            &format!(
                "</WriteMode><MainFilterOnPeriod>{main}</MainFilterOnPeriod>\
                 <EnableTotalsSliceFirst>{first}</EnableTotalsSliceFirst>\
                 <EnableTotalsSliceLast>{last}</EnableTotalsSliceLast>"
            ),
        )
}

#[test]
fn periodic_attribute_month_offers_only_declared_documents_and_applies_one_reference() {
    const ID: &str = "document:Sale";
    let root = fixture();
    declare_shared_reference_type(&root, "DocumentRef.Sale");
    declare_properties_reference(&root, "Enum", "Enums");
    let owner = declare_codes_register(&root, DIRECT_RESOURCE_DIMENSION);
    let before = periodic_attribute_xml(
        &fs::read_to_string(&owner).unwrap(),
        "Independent",
        "Month",
        [false; 3],
    );
    fs::write(&owner, &before).unwrap();
    let schema_args = [
        "create-schema",
        "--owner",
        "information-register:Codes",
        "--kind",
        "attribute",
    ];
    let schema = json_output(&root, "ru", &schema_args, None, true);
    assert_eq!(schema, json_output(&root, "en", &schema_args, None, true));
    let result = &schema["result"];
    assert_eq!(result["writable"], true);
    assert_eq!(result["capabilities"]["primitiveTypes"], json!([]));
    assert_eq!(result["references"].as_array().unwrap().len(), 1);
    assert_eq!(result["references"][0]["object"], ID);
    assert_eq!(result["references"][0]["key"]["name"], "DocumentRef.Sale");

    let args = direct_register_args("attribute", &["--type", "reference", "--reference", ID]);
    let plan = json_output(&root, "ru", &args, None, true);
    let target = fs::read_to_string(root.0.join("src/Documents/Sale.xml")).unwrap();
    let prepared = &plan["result"]["prepared"];
    assert_eq!(
        prepared["request"]["types"],
        json!([{"kind":"reference","object":ID}])
    );
    assert_eq!(
        prepared["referenceSnapshots"],
        json!({"document:Sale":eska_project_core::project::metadata_edit::snapshot(&target)})
    );
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    for types in [
        json!([{"kind":"reference","object":"defined-type:SharedReference"}]),
        json!([{"kind":"reference","object":"catalog:Goods"}]),
        json!([{"kind":"reference","object":"enum:Properties"}]),
        json!([{"kind":"reference","object":ID},{"kind":"boolean"}]),
        json!([{"kind":"reference","object":ID},{"kind":"reference","object":"catalog:Goods"}]),
        json!([{"kind":"string","length":10,"fixed":false}]),
    ] {
        let mut input = json!({"schemaVersion":1,"request":prepared["request"]});
        input["request"]["types"] = types;
        json_output(&root, "en", &preview, Some(&input), false);
    }
    let main = before.replace("MainFilterOnPeriod>false", "MainFilterOnPeriod>true");
    fs::write(&owner, &main).unwrap();
    let schema = json_output(&root, "en", &schema_args, None, true);
    let choices = schema["result"]["references"].as_array().unwrap();
    assert_eq!(choices.len(), 1);
    assert_eq!(choices[0]["object"], "enum:Properties");
    assert_eq!(choices[0]["key"]["name"], "EnumRef.Properties");
    for invalid in [
        main,
        before.replace(
            "EnableTotalsSliceFirst>false",
            "EnableTotalsSliceFirst>true",
        ),
        before.replace("EnableTotalsSliceLast>false", "EnableTotalsSliceLast>true"),
        before.replace("Independent", "RecorderSubordinate"),
        before.replace(">Month<", ">Second<"),
    ] {
        fs::write(&owner, &invalid).unwrap();
        json_output(&root, "en", &args, None, false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), invalid);
    }
    fs::write(&owner, &before).unwrap();
    apply_periodic_attribute(&root, &owner, &before, &plan, None);
    let published = fs::read(&owner).unwrap();
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    json_output(&root, "ru", &apply, Some(&plan), false);
    assert_eq!(fs::read(&owner).unwrap(), published);
}

#[test]
fn daily_attribute_with_last_slice_totals_accepts_only_variable_120() {
    let root = fixture();
    let owner = declare_codes_register(&root, DIRECT_RESOURCE_DIMENSION);
    let original = fs::read_to_string(&owner).unwrap();
    let before = periodic_attribute_xml(&original, "Independent", "Day", [true, false, true]);
    fs::write(&owner, &before).unwrap();
    let schema_args = [
        "create-schema",
        "--owner",
        "information-register:Codes",
        "--kind",
        "attribute",
    ];
    let schema = json_output(&root, "ru", &schema_args, None, true);
    assert_eq!(schema, json_output(&root, "en", &schema_args, None, true));
    assert_eq!(schema["result"]["writable"], true);
    assert_eq!(schema["result"]["references"], json!([]));
    let caps = &schema["result"]["capabilities"];
    let string = json!({"kind":"string","length":120,"fixed":false});
    assert_eq!(caps["primitiveTypes"].as_array().unwrap().len(), 1);
    assert_eq!(caps["primitiveTypes"][0]["default"], string);
    assert_eq!(caps["limits"]["stringLengthMin"], 120);
    assert_eq!(caps["limits"]["stringLengthMax"], 120);
    assert_eq!(caps["stringFixedSupported"], false);

    let args = direct_register_args("attribute", &["--type", "string"]);
    let plan = json_output(&root, "ru", &args, None, true);
    assert_eq!(
        plan["result"]["prepared"]["request"]["types"],
        json!([string])
    );
    for length in ["0", "119", "121", "1024"] {
        let bad = direct_register_args("attribute", &["--type", "string", "--length", length]);
        let error = json_output(&root, "en", &bad, None, false);
        assert_eq!(error["error"]["details"]["reason"], "string_length");
    }
    for rejected in [
        direct_register_args("attribute", &["--type", "string", "--fixed-length"]),
        direct_register_args("attribute", &["--type", "date"]),
        direct_register_args("attribute", &["--type", "boolean"]),
        direct_register_args("attribute", &["--type", "number"]),
    ] {
        json_output(&root, "ru", &rejected, None, false);
    }
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    let mut altered = plan.clone();
    altered["result"]["prepared"]["request"]["types"][0]["length"] = json!(119);
    json_output(&root, "ru", &apply, Some(&altered), false);
    assert_eq!(fs::read_to_string(&owner).unwrap(), before);
    for invalid in [
        periodic_attribute_xml(&original, "Independent", "Day", [false, false, true]),
        periodic_attribute_xml(&original, "Independent", "Day", [true, true, true]),
        periodic_attribute_xml(&original, "Independent", "Month", [true, false, true]),
        periodic_attribute_xml(&original, "RecorderSubordinate", "Day", [true, false, true]),
        before.replace("2.20", "2.22"),
        before.replace("<EnableTotalsSliceLast>true</EnableTotalsSliceLast>", ""),
    ] {
        fs::write(&owner, &invalid).unwrap();
        json_output(&root, "en", &args, None, false);
        json_output(&root, "ru", &apply, Some(&plan), false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), invalid);
    }
    fs::write(&owner, &before).unwrap();
    let config = root.0.join("src/Configuration.xml");
    let configuration = fs::read_to_string(&config).unwrap();
    fs::write(&config, configuration.replace("2.20", "2.22")).unwrap();
    json_output(&root, "en", &args, None, false);
    json_output(&root, "ru", &apply, Some(&plan), false);
    assert_eq!(fs::read_to_string(&owner).unwrap(), before);
    fs::write(&config, configuration).unwrap();
    apply_periodic_attribute(&root, &owner, &before, &plan, None);
}

#[test]
fn periodic_attribute_catalog_references_require_the_seven_native_profiles() {
    let root = fixture();
    let owner = declare_codes_register(&root, DIRECT_RESOURCE_DIMENSION);
    let original = fs::read_to_string(&owner).unwrap();
    let args = direct_register_args(
        "attribute",
        &["--type", "reference", "--reference", "catalog:Goods"],
    );
    let schema_args = [
        "create-schema",
        "--owner",
        "information-register:Codes",
        "--kind",
        "attribute",
    ];
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    for (mode, period, flags, supported) in [
        ("Independent", "Day", [true, false, false], true),
        ("RecorderSubordinate", "Day", [false; 3], true),
        ("RecorderSubordinate", "Month", [false; 3], true),
        ("RecorderSubordinate", "Second", [false; 3], true),
        ("RecorderSubordinate", "RecorderPosition", [false; 3], true),
        (
            "RecorderSubordinate",
            "RecorderPosition",
            [false, true, false],
            true,
        ),
        (
            "RecorderSubordinate",
            "RecorderPosition",
            [false, false, true],
            true,
        ),
        ("Independent", "Day", [false; 3], false),
        ("Independent", "Month", [true, false, false], false),
        ("Independent", "Second", [false; 3], false),
        ("RecorderSubordinate", "Nonperiodical", [false; 3], false),
        ("RecorderSubordinate", "Year", [false; 3], false),
        ("RecorderSubordinate", "Day", [true, false, false], false),
        ("RecorderSubordinate", "Day", [false, true, false], false),
        ("RecorderSubordinate", "Day", [false, false, true], false),
        (
            "RecorderSubordinate",
            "RecorderPosition",
            [false, true, true],
            false,
        ),
    ] {
        let before = periodic_attribute_xml(&original, mode, period, flags);
        fs::write(&owner, &before).unwrap();
        let schema = json_output(&root, "ru", &schema_args, None, true);
        assert_eq!(schema, json_output(&root, "en", &schema_args, None, true));
        let references = schema["result"]["references"].as_array().unwrap();
        assert_eq!(
            references.len(),
            usize::from(supported),
            "{mode}/{period}/{flags:?}"
        );
        let plan = json_output(&root, "ru", &args, None, supported);
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        if !supported {
            continue;
        }
        assert_eq!(references[0]["object"], "catalog:Goods");
        let prepared = &plan["result"]["prepared"];
        let snapshots = prepared["referenceSnapshots"].as_object().unwrap();
        assert_eq!(snapshots.len(), 1);
        assert!(snapshots["catalog:Goods"].is_string());
        assert!(prepared.get("definedTypeSnapshot").is_none());
        json_output(&root, "en", &apply, Some(&plan), true);
        let after = fs::read_to_string(&owner).unwrap();
        let field = after
            .split_once("<Name>NewValue</Name>")
            .unwrap()
            .1
            .split_once("</Attribute>")
            .unwrap()
            .0;
        assert_eq!(field.matches("<v8:Type>").count(), 1);
        assert!(field.contains("<v8:Type>cfg:CatalogRef.Goods</v8:Type>"));
        assert!(field.contains("<Indexing>DontIndex</Indexing>"));
        assert!(field.contains("<FillChecking>DontCheck</FillChecking>"));
        assert!(!field.contains("TypeSet") && !field.contains("Qualifiers"));
        assert!(after.contains(DIRECT_RESOURCE_DIMENSION));
    }
}

#[test]
fn periodic_attribute_catalog_reference_guards_owner_root_target_and_saved_plan() {
    check_periodic_reference_guards(
        "RecorderSubordinate",
        "Day",
        "catalog:Goods",
        "Catalog",
        "Goods",
    );
}

#[test]
fn periodic_attribute_document_reference_guards_owner_root_target_and_saved_plan() {
    check_periodic_reference_guards("Independent", "Month", "document:Sale", "Document", "Sale");
}

fn check_periodic_reference_guards(mode: &str, period: &str, id: &str, tag: &str, name: &str) {
    let root = fixture();
    let owner = declare_codes_register(&root, DIRECT_RESOURCE_DIMENSION);
    let config = root.0.join("src/Configuration.xml");
    let descriptor = root.0.join(format!("src/{tag}s/{name}.xml"));
    let configuration = fs::read_to_string(&config).unwrap();
    let target = fs::read_to_string(&descriptor).unwrap();
    let before = periodic_attribute_xml(
        &fs::read_to_string(&owner).unwrap(),
        mode,
        period,
        [false; 3],
    );
    fs::write(&owner, &before).unwrap();
    let args = direct_register_args("attribute", &["--type", "reference", "--reference", id]);
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    let plan = json_output(&root, "en", &args, None, true);
    let mut stripped = plan.clone();
    stripped["result"]["prepared"]
        .as_object_mut()
        .unwrap()
        .remove("referenceSnapshots");
    json_output(&root, "ru", &apply, Some(&stripped), false);
    let mut mutations = vec![
        (owner.clone(), before.replace("2.20", "2.22")),
        (
            owner.clone(),
            before.replace("<Name>Codes</Name>", "<Name>Other</Name>"),
        ),
        (owner.clone(), format!("{before}<!-- stale -->")),
        (config.clone(), configuration.replace("2.20", "2.22")),
        (
            config.clone(),
            configuration.replace(&format!("<{tag}>{name}</{tag}>"), ""),
        ),
        (
            config.clone(),
            configuration.replace("<InformationRegister>Codes</InformationRegister>", ""),
        ),
        (descriptor.clone(), target.replace("2.20", "2.22")),
        (
            descriptor.clone(),
            target.replace(&format!("<Name>{name}</Name>"), "<Name>Other</Name>"),
        ),
        (descriptor.clone(), format!("{target}<!-- stale -->")),
    ];
    for (path, xml) in [
        (&owner, &before),
        (&descriptor, &target),
        (&config, &configuration),
    ] {
        for marker in [
            "<ObjectBelonging>Adopted</ObjectBelonging>",
            "<ExtendedConfigurationObject/>",
        ] {
            mutations.push((
                path.clone(),
                xml.replacen("</Properties>", &format!("{marker}</Properties>"), 1),
            ));
        }
    }
    for flag in [
        "MainFilterOnPeriod",
        "EnableTotalsSliceFirst",
        "EnableTotalsSliceLast",
    ] {
        let element = format!("<{flag}>false</{flag}>");
        for replacement in [
            String::new(),
            element.repeat(2),
            format!("<{flag}>invalid</{flag}>"),
        ] {
            mutations.push((owner.clone(), before.replace(&element, &replacement)));
        }
    }
    for (path, invalid) in mutations {
        let original = fs::read_to_string(&path).unwrap();
        assert_ne!(original, invalid);
        fs::write(&path, &invalid).unwrap();
        // A changed target remains discoverable, but selection must validate its descriptor.
        if !invalid.ends_with("<!-- stale -->") {
            json_output(&root, "ru", &args, None, false);
        }
        json_output(&root, "en", &apply, Some(&plan), false);
        assert_eq!(fs::read_to_string(&path).unwrap(), invalid);
        if path != owner {
            assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        }
        fs::write(&path, original).unwrap();
    }
    json_output(&root, "ru", &apply, Some(&plan), true);
    assert_eq!(fs::read_to_string(&config).unwrap(), configuration);
    assert_eq!(fs::read_to_string(&descriptor).unwrap(), target);
}

fn declare_properties_reference(root: &TestDir, tag: &str, folder: &str) -> std::path::PathBuf {
    let source = root.0.join("src");
    let config = source.join("Configuration.xml");
    fs::write(
        &config,
        fs::read_to_string(&config).unwrap().replace(
            "</ChildObjects>",
            &format!("<{tag}>Properties</{tag}></ChildObjects>"),
        ),
    )
    .unwrap();
    fs::create_dir_all(source.join(folder)).unwrap();
    let file = source.join(folder).join("Properties.xml");
    fs::write(&file, descriptor(tag, "Properties", 10, "", "")).unwrap();
    file
}

#[test]
fn periodic_attribute_characteristic_reference_requires_the_declared_own_chart() {
    check_periodic_attribute_reference(
        "RecorderSubordinate",
        "RecorderPosition",
        "ChartOfCharacteristicTypes",
        "ChartsOfCharacteristicTypes",
        "chart-of-characteristic-types:Properties",
    );
}

#[test]
fn periodic_attribute_enum_reference_requires_the_declared_own_enum() {
    check_periodic_attribute_reference("Independent", "Second", "Enum", "Enums", "enum:Properties");
}

fn check_periodic_attribute_reference(mode: &str, period: &str, tag: &str, folder: &str, id: &str) {
    let root = fixture();
    let owner = declare_codes_register(&root, DIRECT_RESOURCE_DIMENSION);
    let before = periodic_attribute_xml(
        &fs::read_to_string(&owner).unwrap(),
        mode,
        period,
        [false; 3],
    );
    fs::write(&owner, &before).unwrap();
    let config = root.0.join("src/Configuration.xml");
    let undeclared = fs::read_to_string(&config).unwrap();
    let file = declare_properties_reference(&root, tag, folder);
    let target = fs::read_to_string(&file).unwrap();
    let declaration = fs::read_to_string(&config).unwrap();
    let reference = ["--type", "reference", "--reference", id];
    let args = direct_register_args("attribute", &reference);
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    let plan = json_output(&root, "ru", &args, None, true);
    check_reference_target_snapshot(&root, &file, &target, id, &args, &apply, &plan);
    assert_eq!(fs::read_to_string(&owner).unwrap(), before);
    let manifest = root.0.join("eska.toml");
    for (path, invalid) in [
        (&manifest, "[project]\ntype='extension'\n".to_owned()),
        (&config, undeclared),
        (&config, declaration.replace("2.20", "2.22")),
        (
            &config,
            declaration.replace(
                "</Properties>",
                "<ExtendedConfigurationObject/></Properties>",
            ),
        ),
        (&file, target.replace("2.20", "2.22")),
        (&file, target.replace(tag, "Catalog")),
        (&file, target.replace(">Properties<", ">Other<")),
        (
            &file,
            target.replace(
                "</Properties>",
                "<ObjectBelonging>Adopted</ObjectBelonging></Properties>",
            ),
        ),
        (&owner, before.replace("2.20", "2.22")),
        (
            &owner,
            before.replacen(
                "</Properties>",
                "<ObjectBelonging>Adopted</ObjectBelonging></Properties>",
                1,
            ),
        ),
        (&owner, before.replace(period, "Quarter")),
        (
            &owner,
            before.replace(
                "EnableTotalsSliceFirst>false",
                "EnableTotalsSliceFirst>true",
            ),
        ),
        (
            &owner,
            before.replace("EnableTotalsSliceLast>false", "EnableTotalsSliceLast>true"),
        ),
    ] {
        let original = fs::read_to_string(path).unwrap();
        assert_ne!(original, invalid);
        fs::write(path, &invalid).unwrap();
        json_output(&root, "ru", &args, None, false);
        json_output(&root, "en", &apply, Some(&plan), false);
        assert_eq!(fs::read_to_string(path).unwrap(), invalid);
        fs::write(path, original).unwrap();
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
    }
    if tag == "ChartOfCharacteristicTypes" {
        for kind in ["resource", "dimension"] {
            let other = direct_register_args(kind, &reference);
            json_output(&root, "ru", &other, None, false);
        }
    }
    for (key, value) in [("indexing", "Index"), ("fillChecking", "ShowError")] {
        let mut changed = plan.clone();
        changed["result"]["prepared"]["request"][key] = json!(value);
        let rejected = json_output(&root, "en", &apply, Some(&changed), false);
        assert_eq!(rejected["error"]["kind"], "creation_input_invalid");
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
    }
    apply_periodic_attribute(&root, &owner, &before, &plan, None);
    let published = fs::read(&owner).unwrap();
    json_output(&root, "ru", &apply, Some(&plan), false);
    assert_eq!(fs::read(&owner).unwrap(), published);
    assert_eq!(fs::read_to_string(file).unwrap(), target);
    assert_eq!(fs::read_to_string(config).unwrap(), declaration);
}

fn check_reference_target_snapshot(
    root: &TestDir,
    file: &std::path::Path,
    target: &str,
    id: &str,
    args: &[&str],
    apply: &[&str],
    plan: &Value,
) {
    let prepared = &plan["result"]["prepared"];
    assert_eq!(
        prepared["request"]["types"],
        json!([{"kind":"reference","object":id}])
    );
    let snapshots = prepared["referenceSnapshots"].as_object().unwrap();
    assert_eq!(snapshots.len(), 1);
    assert_eq!(
        snapshots[id],
        eska_project_core::project::metadata_edit::snapshot(target)
    );
    assert!(prepared.get("definedTypeSnapshot").is_none());
    let mut stripped = plan.clone();
    stripped["result"]["prepared"]["referenceSnapshots"] = json!({});
    let rejected = json_output(root, "en", apply, Some(&stripped), false);
    assert_eq!(rejected["error"]["kind"], "property_conflict");
    let stale = format!("{target}<!-- stale target -->");
    fs::write(file, &stale).unwrap();
    let rejected = json_output(root, "en", apply, Some(plan), false);
    assert_eq!(rejected["error"]["kind"], "property_conflict");
    assert_eq!(fs::read_to_string(file).unwrap(), stale);
    fs::remove_file(file).unwrap();
    json_output(root, "ru", args, None, false);
    json_output(root, "en", apply, Some(plan), false);
    fs::write(file, target).unwrap();
}

#[test]
fn periodic_attribute_catalog_references_reject_named_and_compound_types() {
    let root = fixture();
    declare_enum(&root);
    declare_shared_reference_type(&root, "CatalogRef.Goods");
    let owner = declare_codes_register(&root, DIRECT_RESOURCE_DIMENSION);
    let before = periodic_attribute_xml(
        &fs::read_to_string(&owner).unwrap(),
        "RecorderSubordinate",
        "Day",
        [false; 3],
    );
    fs::write(&owner, &before).unwrap();
    declare_reference_members(&root, 1);
    declare_properties_reference(
        &root,
        "ChartOfCharacteristicTypes",
        "ChartsOfCharacteristicTypes",
    );
    for id in [
        "document:Sale",
        "enum:Status",
        "chart-of-characteristic-types:Properties",
        "defined-type:SharedReference",
    ] {
        let invalid =
            direct_register_args("attribute", &["--type", "reference", "--reference", id]);
        json_output(&root, "en", &invalid, None, false);
    }
    let args = direct_register_args(
        "attribute",
        &["--type", "reference", "--reference", "catalog:Goods"],
    );
    let plan = json_output(&root, "en", &args, None, true);
    let second = direct_register_args(
        "attribute",
        &["--type", "reference", "--reference", "catalog:Member00"],
    );
    json_output(&root, "en", &second, None, true);
    let mut input = json!({"schemaVersion":1,"request":plan["result"]["prepared"]["request"]});
    for extra in [
        json!({"kind":"boolean"}),
        json!({"kind":"reference","object":"catalog:Member00"}),
    ] {
        input["request"]["types"] = json!([{"kind":"reference","object":"catalog:Goods"}, extra]);
        json_output(
            &root,
            "ru",
            &[
                "add",
                "--input",
                "-",
                "--dry-run",
                "--no-input",
                "--format",
                "json",
            ],
            Some(&input),
            false,
        );
    }
    assert_eq!(fs::read_to_string(&owner).unwrap(), before);
}

#[test]
fn periodic_attribute_dates_expose_only_native_fractions_and_apply_exact_plans() {
    let root = fixture();
    let owner = declare_codes_register(&root, DIRECT_RESOURCE_DIMENSION);
    let original = fs::read_to_string(&owner).unwrap();
    let schema_args = [
        "create-schema",
        "--owner",
        "information-register:Codes",
        "--kind",
        "attribute",
    ];
    for (mode, period, main, fractions) in [
        ("Independent", "Day", false, &["date"][..]),
        ("Independent", "Day", true, &["date", "dateTime"][..]),
        ("Independent", "Month", true, &["date"][..]),
        ("Independent", "Quarter", true, &["date"][..]),
        ("Independent", "Second", false, &["dateTime"][..]),
        (
            "RecorderSubordinate",
            "RecorderPosition",
            false,
            &["date", "dateTime"][..],
        ),
    ] {
        let before = periodic_attribute_xml(&original, mode, period, [main, false, false]);
        fs::write(&owner, &before).unwrap();
        let schema = json_output(&root, "ru", &schema_args, None, true);
        assert_eq!(schema, json_output(&root, "en", &schema_args, None, true));
        assert_eq!(schema["result"]["writable"], true);
        let caps = &schema["result"]["capabilities"];
        let choices = caps["primitiveTypes"].as_array().unwrap();
        if period == "Quarter" {
            assert_eq!(choices.len(), 1);
            assert_eq!(schema["result"]["references"], json!([]));
        }
        let choice = choices
            .iter()
            .find(|choice| choice["default"]["kind"] == "date")
            .unwrap();
        let default = if fractions.contains(&"dateTime") {
            "dateTime"
        } else {
            "date"
        };
        assert_eq!(
            choice["default"],
            json!({"kind":"date","fractions":default})
        );
        let offered: Vec<_> = caps["dateFractions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|choice| {
                for locale in ["ru-RU", "en-US"] {
                    assert_ne!(choice["caption"][locale].as_str().unwrap(), "");
                }
                choice["value"].as_str().unwrap()
            })
            .collect();
        assert_eq!(offered, fractions);
        let default_args = direct_register_args("attribute", &["--type", "date"]);
        let plan = json_output(&root, "en", &default_args, None, true);
        assert_eq!(
            plan["result"]["prepared"]["request"]["types"],
            json!([choice["default"]])
        );
        for (fraction, option, token) in [
            ("date", "date", "Date"),
            ("time", "time", "Time"),
            ("dateTime", "date-time", "DateTime"),
        ] {
            let args =
                direct_register_args("attribute", &["--type", "date", "--date-fractions", option]);
            let supported = fractions.contains(&fraction);
            let plan = json_output(&root, "ru", &args, None, supported);
            assert_eq!(fs::read_to_string(&owner).unwrap(), before);
            if supported {
                assert_eq!(
                    plan["result"]["prepared"]["request"]["types"],
                    json!([{"kind":"date","fractions":fraction}])
                );
                apply_periodic_attribute(&root, &owner, &before, &plan, Some(token));
                fs::write(&owner, &before).unwrap();
            } else {
                assert_eq!(plan["error"]["kind"], "creation_invalid");
            }
        }
    }
}

fn apply_periodic_attribute(
    root: &TestDir,
    owner: &std::path::Path,
    before: &str,
    plan: &Value,
    date_fraction: Option<&str>,
) {
    let prepared = &plan["result"]["prepared"];
    let field_type = &prepared["request"]["types"][0];
    if field_type["kind"] != "reference" {
        assert!(prepared.get("referenceSnapshots").is_none());
    }
    assert!(prepared.get("definedTypeSnapshot").is_none());
    let replay = [
        "add",
        "--plan",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    assert_eq!(&json_output(root, "en", &replay, Some(plan), true), plan);
    let changes = plan["result"]["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 1);
    let range = &changes[0]["range"];
    assert_eq!(range["start"], range["end"]);
    let start = usize::try_from(range["start"].as_u64().unwrap()).unwrap();
    let field = changes[0]["replacement"].as_str().unwrap();
    assert!(field.contains("<Attribute uuid="));
    assert!(field.contains("<Name>NewValue</Name>"));
    assert_eq!(field.matches("<v8:Type>").count(), 1);
    if let Some(token) = date_fraction {
        assert!(field.contains("<v8:Type>xs:dateTime</v8:Type>"));
        assert!(field.contains(&format!("<v8:DateFractions>{token}</v8:DateFractions>")));
    } else if field_type["kind"] == "string" {
        assert!(field.contains("<v8:Type>xs:string</v8:Type>"));
        assert!(field.contains("<v8:Length>120</v8:Length>"));
        assert!(field.contains("<v8:AllowedLength>Variable</v8:AllowedLength>"));
    } else if field_type["kind"] == "reference" {
        let token = match field_type["object"].as_str().unwrap() {
            "document:Sale" => "DocumentRef.Sale",
            "enum:Properties" => "EnumRef.Properties",
            "chart-of-characteristic-types:Properties" => {
                "ChartOfCharacteristicTypesRef.Properties"
            }
            other => panic!("unexpected reference {other}"),
        };
        assert!(field.contains(&format!("<v8:Type>cfg:{token}</v8:Type>")));
        assert!(!field.contains("Qualifiers"));
    } else if field_type["kind"] == "number" {
        let number = field_type;
        let sign = if number["nonNegative"] == true {
            "Nonnegative"
        } else {
            "Any"
        };
        assert!(field.contains("<v8:Type>xs:decimal</v8:Type>"));
        assert_eq!(field.matches("<v8:NumberQualifiers>").count(), 1);
        assert!(field.contains(&format!("<v8:Digits>{}</v8:Digits>", number["digits"])));
        assert!(field.contains(&format!(
            "<v8:FractionDigits>{}</v8:FractionDigits>",
            number["fractionDigits"]
        )));
        assert!(field.contains(&format!("<v8:AllowedSign>{sign}</v8:AllowedSign>")));
    } else {
        assert!(field.contains("<v8:Type>xs:boolean</v8:Type>"));
        assert!(!field.contains("Qualifiers"));
    }
    assert!(field.contains("<Indexing>DontIndex</Indexing>"));
    assert!(field.contains("<FillChecking>DontCheck</FillChecking>"));
    assert!(!field.contains("TypeSet"));
    let mut expected = before.to_owned();
    expected.insert_str(start, field);
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    let applied = json_output(root, "en", &apply, Some(plan), true);
    assert_eq!(applied["result"]["uuid"], prepared["identity"]["uuid"]);
    assert_eq!(
        applied["result"]["snapshot"],
        prepared["expectedOutputSnapshot"]
    );
    assert_eq!(fs::read_to_string(owner).unwrap(), expected);
}

#[test]
fn periodic_attribute_dates_reject_unverified_profiles_and_changed_sources() {
    let root = fixture();
    declare_shared_reference_type(&root, "CatalogRef.Goods");
    let owner = declare_codes_register(&root, DIRECT_RESOURCE_DIMENSION);
    let original = fs::read_to_string(&owner).unwrap();
    let config = root.0.join("src/Configuration.xml");
    let configuration = fs::read_to_string(&config).unwrap();
    let args = direct_register_args("attribute", &["--type", "date", "--date-fractions", "date"]);
    let before = periodic_attribute_xml(&original, "Independent", "Day", [false; 3]);
    fs::write(&owner, &before).unwrap();
    let plan = json_output(&root, "en", &args, None, true);
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    for xml in unverified_date_owners(&original, &before) {
        fs::write(&owner, &xml).unwrap();
        json_output(&root, "ru", &args, None, false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), xml);
    }
    let stale = format!("{before}<!-- stale -->");
    fs::write(&owner, &stale).unwrap();
    json_output(&root, "ru", &apply, Some(&plan), false);
    assert_eq!(fs::read_to_string(&owner).unwrap(), stale);
    fs::write(&owner, &before).unwrap();
    fs::write(&config, configuration.replace("2.20", "2.22")).unwrap();
    json_output(&root, "en", &args, None, false);
    json_output(&root, "ru", &apply, Some(&plan), false);
    assert_eq!(fs::read_to_string(&owner).unwrap(), before);
    fs::write(&config, &configuration).unwrap();
    let named = direct_register_args(
        "attribute",
        &[
            "--type",
            "reference",
            "--reference",
            "defined-type:SharedReference",
        ],
    );
    json_output(&root, "en", &named, None, false);
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let mut request = json!({"schemaVersion":1,"request":plan["result"]["prepared"]["request"]});
    json_output(&root, "en", &preview, Some(&request), true);
    for types in [
        json!([{"kind":"date","fractions":"date"},{"kind":"string","length":0,"fixed":false}]),
        json!([{"kind":"date","fractions":"time"}]),
        json!([{"kind":"date"}]),
    ] {
        request["request"]["types"] = types;
        json_output(&root, "ru", &preview, Some(&request), false);
    }
    assert_eq!(fs::read_to_string(&owner).unwrap(), before);
}

fn unverified_date_owners(original: &str, before: &str) -> Vec<String> {
    let mut invalid = Vec::new();
    for (mode, period, main) in [
        ("Independent", "Month", false),
        ("Independent", "Quarter", false),
        ("Independent", "Year", false),
        ("Independent", "Year", true),
        ("Independent", "Second", true),
        ("Independent", "RecorderPosition", false),
        ("RecorderSubordinate", "Day", false),
        ("RecorderSubordinate", "Month", false),
        ("RecorderSubordinate", "Quarter", false),
        ("RecorderSubordinate", "Second", false),
        ("RecorderSubordinate", "Nonperiodical", false),
        ("RecorderSubordinate", "RecorderPosition", true),
    ] {
        invalid.push(periodic_attribute_xml(
            original,
            mode,
            period,
            [main, false, false],
        ));
    }
    invalid.extend(invalid_periodic_attribute_owners(before));
    invalid
}

fn invalid_periodic_attribute_owners(before: &str) -> Vec<String> {
    let mut invalid = vec![before.replace("2.20", "2.22")];
    for marker in [
        "<ObjectBelonging>Adopted</ObjectBelonging>",
        "<ExtendedConfigurationObject/>",
    ] {
        invalid.push(before.replacen("</Properties>", &format!("{marker}</Properties>"), 1));
    }
    for (flag, value) in [
        ("WriteMode", "Independent"),
        ("InformationRegisterPeriodicity", "Day"),
        (
            "MainFilterOnPeriod",
            if before.contains("<MainFilterOnPeriod>true</MainFilterOnPeriod>") {
                "true"
            } else {
                "false"
            },
        ),
        ("EnableTotalsSliceFirst", "false"),
        ("EnableTotalsSliceLast", "false"),
    ] {
        let element = format!("<{flag}>{value}</{flag}>");
        assert!(before.contains(&element));
        for replacement in [
            String::new(),
            element.repeat(2),
            format!("<{flag}>invalid</{flag}>"),
        ] {
            invalid.push(before.replace(&element, &replacement));
        }
        if flag.starts_with("EnableTotals") {
            invalid.push(before.replace(&element, &format!("<{flag}>true</{flag}>")));
        }
    }
    invalid
}

#[test]
fn periodic_attribute_scalar_human_preview_uses_the_owner_default_in_both_locales() {
    let root = fixture();
    let owner = declare_codes_register(&root, DIRECT_RESOURCE_DIMENSION);
    let original = fs::read_to_string(&owner).unwrap();
    for (period, kind, ru, en) in [
        ("Quarter", "date", "Дата (Дата)", "Date (Date)"),
        ("Day", "boolean", "Булево", "Boolean"),
        (
            "Month",
            "number",
            "Число (5, 2, Неотрицательный)",
            "Number (5, 2, Nonnegative)",
        ),
    ] {
        let before = periodic_attribute_xml(&original, "Independent", period, [true, false, false]);
        fs::write(&owner, &before).unwrap();
        let args = [
            "add",
            "attribute",
            "--owner",
            "information-register:Codes",
            "--name",
            "NewValue",
            "--type",
            kind,
            "--dry-run",
            "--no-input",
        ];
        for (lang, caption) in [("ru", ru), ("en", en)] {
            let result = output(&root, lang, &args, None);
            assert_eq!(result.status.code(), Some(0));
            assert_eq!(result.stderr, [] as [u8; 0]);
            assert!(String::from_utf8(result.stdout).unwrap().contains(caption));
            assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        }
    }
}

#[test]
fn periodic_attribute_booleans_offer_only_verified_profiles_and_apply_exact_plans() {
    let root = fixture();
    let owner = declare_codes_register(&root, DIRECT_RESOURCE_DIMENSION);
    let original = fs::read_to_string(&owner).unwrap();
    let config = root.0.join("src/Configuration.xml");
    let configuration = fs::read_to_string(&config).unwrap();
    let args = direct_register_args("attribute", &["--type", "boolean"]);
    let schema_args = [
        "create-schema",
        "--owner",
        "information-register:Codes",
        "--kind",
        "attribute",
    ];
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    for &(mode, period, main, supported, _) in periodic_sample::SCALARS {
        let before = periodic_attribute_xml(&original, mode, period, [main, false, false]);
        fs::write(&owner, &before).unwrap();
        let schema = json_output(&root, "ru", &schema_args, None, true);
        assert_eq!(schema, json_output(&root, "en", &schema_args, None, true));
        let all = json_output(
            &root,
            "en",
            &[
                "create-schema",
                "--owner",
                "information-register:Codes",
                "--all-kinds",
            ],
            None,
            true,
        );
        periodic_sample::assert_all_kinds(&schema["result"], &all["result"]);
        let choices = schema["result"]["capabilities"]["primitiveTypes"]
            .as_array()
            .unwrap();
        let choice = choices
            .iter()
            .find(|choice| choice["default"]["kind"] == "boolean");
        assert_eq!(choice.is_some(), supported, "{mode} {period} main={main}");
        let plan = json_output(&root, "ru", &args, None, supported);
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        let Some(choice) = choice else {
            assert_eq!(plan["error"]["details"]["reason"], "unsupported_type");
            continue;
        };
        assert_eq!(schema["result"]["writable"], true);
        assert_eq!(choice["default"], json!({"kind":"boolean"}));
        for locale in ["ru-RU", "en-US"] {
            assert_ne!(choice["caption"][locale].as_str().unwrap(), "");
        }
        assert_eq!(
            plan["result"]["prepared"]["request"]["types"],
            json!([{"kind":"boolean"}])
        );
        let mut altered = plan.clone();
        altered["result"]["prepared"]["request"]["name"] = json!("Altered");
        json_output(&root, "en", &apply, Some(&altered), false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        let stale = format!("{before}<!-- stale -->");
        fs::write(&owner, &stale).unwrap();
        json_output(&root, "en", &apply, Some(&plan), false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), stale);
        fs::write(&owner, &before).unwrap();
        fs::write(&config, configuration.replace("2.20", "2.22")).unwrap();
        json_output(&root, "en", &args, None, false);
        json_output(&root, "en", &apply, Some(&plan), false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        fs::write(&config, &configuration).unwrap();
        apply_periodic_attribute(&root, &owner, &before, &plan, None);
    }
}

#[test]
fn periodic_attribute_booleans_reject_malformed_flags_and_compound_requests() {
    let root = fixture();
    let owner = declare_codes_register(&root, DIRECT_RESOURCE_DIMENSION);
    let before = periodic_attribute_xml(
        &fs::read_to_string(&owner).unwrap(),
        "Independent",
        "Day",
        [false; 3],
    );
    let args = direct_register_args("attribute", &["--type", "boolean"]);
    fs::write(&owner, &before).unwrap();
    let plan = json_output(&root, "en", &args, None, true);
    let mut request = json!({"schemaVersion":1,"request":plan["result"]["prepared"]["request"]});
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    json_output(&root, "en", &preview, Some(&request), true);
    for types in [
        json!([{"kind":"boolean"},{"kind":"string","length":0,"fixed":false}]),
        json!([{"kind":"boolean"},{"kind":"boolean"}]),
        json!([{"kind":"boolean","length":1}]),
    ] {
        request["request"]["types"] = types;
        json_output(&root, "ru", &preview, Some(&request), false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
    }
    for xml in invalid_periodic_attribute_owners(&before) {
        fs::write(&owner, &xml).unwrap();
        json_output(&root, "ru", &args, None, false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), xml);
    }
}

fn assert_periodic_number_choices(caps: &Value, tuples: &[(u32, u32, bool)]) -> Value {
    let choices: Vec<_> = caps["primitiveTypes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|choice| choice["default"]["kind"] == "number")
        .collect();
    assert_eq!(choices.len(), 1);
    let qualifiers: Vec<_> = tuples
        .iter()
        .map(|&(digits, scale, sign)| {
            json!({"digits":digits,"fractionDigits":scale,"nonNegative":sign})
        })
        .collect();
    assert_eq!(caps["numberQualifiers"], json!(qualifiers));
    let signs: Vec<_> = caps["allowedSign"]
        .as_array()
        .unwrap()
        .iter()
        .map(|choice| choice["value"].as_bool().unwrap())
        .collect();
    let expected_signs: Vec<_> = [false, true]
        .into_iter()
        .filter(|sign| tuples.iter().any(|q| q.2 == *sign))
        .collect();
    assert_eq!(signs, expected_signs);
    assert_eq!(
        caps["limits"]["numberDigitsMin"],
        tuples.iter().map(|q| q.0).min().unwrap()
    );
    assert_eq!(
        caps["limits"]["numberDigitsMax"],
        tuples.iter().map(|q| q.0).max().unwrap()
    );
    let mut default = qualifiers[0].clone();
    default["kind"] = json!("number");
    assert_eq!(choices[0]["default"], default);
    default
}

#[test]
fn periodic_attribute_numbers_offer_exact_qualifiers_and_apply_reviewed_bytes() {
    let root = fixture();
    let owner = declare_codes_register(&root, DIRECT_RESOURCE_DIMENSION);
    let original = fs::read_to_string(&owner).unwrap();
    let schema_args = [
        "create-schema",
        "--owner",
        "information-register:Codes",
        "--kind",
        "attribute",
    ];
    for &(mode, period, main, _, tuples) in periodic_sample::SCALARS {
        if tuples.is_empty() {
            continue;
        }
        let before = periodic_attribute_xml(&original, mode, period, [main, false, false]);
        fs::write(&owner, &before).unwrap();
        let schema = json_output(&root, "ru", &schema_args, None, true);
        assert_eq!(schema, json_output(&root, "en", &schema_args, None, true));
        let caps = &schema["result"]["capabilities"];
        let default = assert_periodic_number_choices(caps, tuples);
        if mode == "RecorderSubordinate" {
            let (digits, fraction, _) = periodic_sample::INVALID_NUMBER_TUPLE;
            let digits = digits.to_string();
            let fraction = fraction.to_string();
            let invalid = direct_register_args(
                "attribute",
                &[
                    "--type",
                    "number",
                    "--digits",
                    &digits,
                    "--fraction-digits",
                    &fraction,
                ],
            );
            let error = json_output(&root, "en", &invalid, None, false);
            assert_eq!(error["error"]["details"]["reason"], "number_qualifiers");
            assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        }
        let args = direct_register_args("attribute", &["--type", "number"]);
        let plan = json_output(&root, "en", &args, None, true);
        assert_eq!(
            plan["result"]["prepared"]["request"]["types"],
            json!([default])
        );
        for &(digits, fraction, nonnegative) in tuples {
            let digits_text = digits.to_string();
            let fraction_text = fraction.to_string();
            let mut options = vec![
                "--type",
                "number",
                "--digits",
                &digits_text,
                "--fraction-digits",
                &fraction_text,
            ];
            if nonnegative {
                options.push("--nonnegative");
            }
            let args = direct_register_args("attribute", &options);
            let plan = json_output(&root, "ru", &args, None, true);
            assert_eq!(fs::read_to_string(&owner).unwrap(), before);
            assert_eq!(
                plan["result"]["prepared"]["request"]["types"],
                json!([{"kind":"number","digits":digits,"fractionDigits":fraction,"nonNegative":nonnegative}])
            );
            apply_periodic_attribute(&root, &owner, &before, &plan, None);
            fs::write(&owner, &before).unwrap();
        }
    }
}

#[test]
fn periodic_attribute_numbers_reject_unverified_qualifiers_and_changed_plans() {
    let root = fixture();
    let owner = declare_codes_register(&root, DIRECT_RESOURCE_DIMENSION);
    let original = fs::read_to_string(&owner).unwrap();
    let args = direct_register_args("attribute", &["--type", "number"]);
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let month = periodic_attribute_xml(&original, "Independent", "Month", [true, false, false]);
    fs::write(&owner, &month).unwrap();
    let plan = json_output(&root, "ru", &args, None, true);
    let mut request = json!({"schemaVersion":1,"request":plan["result"]["prepared"]["request"]});
    request["request"]["types"][0]["nonNegative"] = json!(false);
    for lang in ["ru", "en"] {
        let error = json_output(&root, lang, &preview, Some(&request), false);
        assert_eq!(error["error"]["kind"], "creation_invalid");
        assert_eq!(
            error["error"]["details"],
            json!({"field":"types","reason":"number_qualifiers"})
        );
    }
    assert_eq!(fs::read_to_string(&owner).unwrap(), month);
    let before = periodic_attribute_xml(&original, "Independent", "Day", [true, false, false]);
    fs::write(&owner, &before).unwrap();
    let plan = json_output(&root, "en", &args, None, true);
    let mut altered = plan.clone();
    altered["result"]["prepared"]["request"]["types"][0]["digits"] = json!(15);
    json_output(&root, "ru", &apply, Some(&altered), false);
    for (key, value) in [("indexing", "Index"), ("fillChecking", "ShowError")] {
        let mut altered = plan.clone();
        altered["result"]["prepared"]["request"][key] = json!(value);
        let error = json_output(&root, "en", &apply, Some(&altered), false);
        assert_eq!(
            error["error"]["details"]["reason"],
            "invalid_prepared_request"
        );
    }
    let mut mixed = json!({"schemaVersion":1,"request":plan["result"]["prepared"]["request"]});
    mixed["request"]["types"]
        .as_array_mut()
        .unwrap()
        .push(json!({"kind":"boolean"}));
    json_output(&root, "en", &preview, Some(&mixed), false);
    assert_eq!(fs::read_to_string(&owner).unwrap(), before);
    let stale = format!("{before}<!-- stale -->");
    fs::write(&owner, &stale).unwrap();
    json_output(&root, "en", &apply, Some(&plan), false);
    assert_eq!(fs::read_to_string(&owner).unwrap(), stale);
    fs::write(&owner, &before).unwrap();
    let config = root.0.join("src/Configuration.xml");
    let configuration = fs::read_to_string(&config).unwrap();
    for changed in [
        configuration.replace("2.20", "2.22"),
        configuration.replace(
            "</Properties>",
            "<ExtendedConfigurationObject/></Properties>",
        ),
    ] {
        fs::write(&config, &changed).unwrap();
        json_output(&root, "en", &args, None, false);
        json_output(&root, "ru", &apply, Some(&plan), false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        assert_eq!(fs::read_to_string(&config).unwrap(), changed);
    }
    fs::write(&config, configuration).unwrap();
    for xml in invalid_periodic_attribute_owners(&before) {
        fs::write(&owner, &xml).unwrap();
        json_output(&root, "ru", &args, None, false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), xml);
    }
}

#[test]
fn periodic_attribute_enum_references_apply_only_exact_verified_profiles() {
    for (mode, period, flags, allowed) in [
        ("Independent", "Second", [false, false, false], true),
        ("Independent", "Day", [true, false, false], true),
        ("Independent", "Month", [true, false, false], true),
        ("Independent", "Day", [false, false, false], true),
        ("Independent", "Month", [false, false, false], false),
        ("Independent", "Second", [true, false, false], false),
        ("Independent", "Quarter", [true, false, false], false),
        ("Independent", "Year", [true, false, false], false),
        ("Independent", "Second", [false, true, false], false),
        ("Independent", "Second", [false, false, true], false),
        (
            "RecorderSubordinate",
            "RecorderPosition",
            [false, false, false],
            false,
        ),
    ] {
        let root = fixture();
        let owner = declare_codes_register(&root, DIRECT_RESOURCE_DIMENSION);
        let before =
            periodic_attribute_xml(&fs::read_to_string(&owner).unwrap(), mode, period, flags);
        fs::write(&owner, &before).unwrap();
        declare_properties_reference(&root, "Enum", "Enums");
        let args = direct_register_args(
            "attribute",
            &["--type", "reference", "--reference", "enum:Properties"],
        );
        let plan = json_output(&root, "ru", &args, None, allowed);
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        if allowed {
            assert_eq!(
                plan["result"]["prepared"]["request"]["types"],
                json!([{"kind":"reference","object":"enum:Properties"}])
            );
            apply_periodic_attribute(&root, &owner, &before, &plan, None);
        }
    }
}

#[test]
fn periodic_attribute_enum_reference_respects_readonly_owner_after_preview() {
    let root = fixture();
    let owner = declare_codes_register(&root, DIRECT_RESOURCE_DIMENSION);
    declare_properties_reference(&root, "Enum", "Enums");
    let before = periodic_attribute_xml(
        &fs::read_to_string(&owner).unwrap(),
        "Independent",
        "Day",
        [false; 3],
    );
    fs::write(&owner, &before).unwrap();
    let args = direct_register_args(
        "attribute",
        &["--type", "reference", "--reference", "enum:Properties"],
    );
    let plan = json_output(&root, "en", &args, None, true);
    let permissions = fs::metadata(&owner).unwrap().permissions();
    let mut readonly = permissions.clone();
    readonly.set_readonly(true);
    fs::set_permissions(&owner, readonly).unwrap();
    let schema = json_output(
        &root,
        "ru",
        &[
            "create-schema",
            "--owner",
            "information-register:Codes",
            "--kind",
            "attribute",
            "--format",
            "json",
        ],
        None,
        true,
    );
    assert_eq!(schema["result"]["writable"], false);
    assert_eq!(schema["result"]["references"], json!([]));
    json_output(&root, "en", &args, None, false);
    json_output(
        &root,
        "ru",
        &["add", "--plan", "-", "--no-input", "--format", "json"],
        Some(&plan),
        false,
    );
    assert_eq!(fs::read_to_string(&owner).unwrap(), before);
    fs::set_permissions(&owner, permissions).unwrap();
}

#[test]
fn direct_enum_attribute_exposes_indexing_immediately_in_both_locales() {
    for locale in ["ru", "en"] {
        let root = fixture();
        declare_enum(&root);
        let owner = root.0.join("src/Documents/Sale.xml");
        let before = fs::read_to_string(&owner).unwrap();
        let args = [
            "add",
            "attribute",
            "--owner",
            "document:Sale",
            "--name",
            "NewField",
            "--type",
            "reference",
            "--reference",
            "enum:Status",
            "--dry-run",
            "--no-input",
            "--format",
            "json",
        ];
        let plan = json_output(&root, locale, &args, None, true);
        let insertion = plan["result"]["changes"][0]["replacement"]
            .as_str()
            .unwrap();
        assert!(insertion.contains("<v8:Type>cfg:EnumRef.Status</v8:Type>"));
        assert_eq!(
            insertion.matches("<Indexing>DontIndex</Indexing>").count(),
            1
        );
        assert!(insertion.find("</FillChecking>").unwrap() < insertion.find("<Indexing>").unwrap());
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        json_output(
            &root,
            locale,
            &["add", "--plan", "-", "--no-input", "--format", "json"],
            Some(&plan),
            true,
        );
        let created = fs::read_to_string(&owner).unwrap();
        let view = json_output(
            &root,
            locale,
            &[
                "inspect",
                "--object",
                "document:Sale/attribute:NewField",
                "--format",
                "json",
            ],
            None,
            true,
        );
        let editing = &view["result"]["editing"];
        let field = editing["fields"]
            .as_array()
            .unwrap()
            .iter()
            .find(|field| field["schema"]["domain"] == "Indexing")
            .unwrap();
        assert_eq!(field["value"], "DontIndex");
        assert_eq!(
            field["discovery"]["values"],
            json!(["DontIndex", "Index", "IndexWithAdditionalOrder"])
        );
        let request = json!({"schemaVersion":1,"objectId":"document:Sale/attribute:NewField",
            "snapshot":editing["snapshot"],"path":field["path"],"change":{"kind":"text","value":"Index"}});
        let preview = json_output(
            &root,
            locale,
            &["check", "-", "--format", "json"],
            Some(&request),
            true,
        );
        assert_eq!(preview["result"]["changes"].as_array().unwrap().len(), 1);
        assert_eq!(fs::read_to_string(&owner).unwrap(), created);
        json_output(
            &root,
            locale,
            &["apply", "-", "--format", "json"],
            Some(&request),
            true,
        );
        assert_eq!(
            fs::read_to_string(&owner).unwrap(),
            created.replace(
                "<Indexing>DontIndex</Indexing>",
                "<Indexing>Index</Indexing>"
            )
        );
    }
}

fn direct_dimension_attribute_fixture_222() -> (TestDir, std::path::PathBuf) {
    let (root, owner) = direct_resource_fixture_222();
    let before = fs::read_to_string(&owner).unwrap();
    fs::write(&owner, before.replace(
        "<WriteMode>Independent</WriteMode>",
        "<WriteMode>Independent</WriteMode><MainFilterOnPeriod>false</MainFilterOnPeriod><EnableTotalsSliceFirst>false</EnableTotalsSliceFirst><EnableTotalsSliceLast>false</EnableTotalsSliceLast>",
    )).unwrap();
    (root, owner)
}

fn independent_composite_fixture_222() -> (TestDir, std::path::PathBuf) {
    use std::fmt::Write as _;
    let (root, owner, enum_file) = native_enum_fixture_222();
    let members = declare_reference_members(&root, 8);
    for (_, _, file) in &members {
        fs::write(
            file,
            fs::read_to_string(file).unwrap().replace("2.20", "2.22"),
        )
        .unwrap();
    }
    let original = fs::read_to_string(&enum_file).unwrap();
    let mut declarations = String::new();
    for i in 0..4 {
        let name = format!("EnumMember{i:02}");
        let mut xml = original.replace("Status", &name);
        for id in [7, 10, 11, 12, 13] {
            let start = format!("11111111-1111-4111-8111-{id:012}");
            assert_eq!(xml.matches(&start).count(), 1);
            xml = xml.replace(
                &start,
                &format!("11111111-1111-4111-8111-{:012}", 2000 + i * 20 + id),
            );
        }
        fs::write(enum_file.with_file_name(format!("{name}.xml")), xml).unwrap();
        write!(declarations, "<Enum>{name}</Enum>").unwrap();
    }
    let config = root.0.join("src/Configuration.xml");
    let original = fs::read_to_string(&config).unwrap();
    assert_eq!(original.matches("<Enum>Status</Enum>").count(), 1);
    fs::write(
        &config,
        original.replace(
            "<Enum>Status</Enum>",
            &format!("<Enum>Status</Enum>{declarations}"),
        ),
    )
    .unwrap();
    (root, owner)
}

fn assert_independent_reference_limits(caps: &Value) {
    let groups = caps["sameFamilyReferenceCombinations"].as_array().unwrap();
    let mixed = caps["mixedReferenceCombinations"].as_array().unwrap();
    assert_eq!(mixed.len(), 1);
    assert_eq!(mixed[0]["kinds"], json!(["Catalog", "Document"]));
    assert_eq!(mixed[0]["minMembers"], 2);
    assert_eq!(mixed[0]["maxMembers"], 5);
    assert_eq!(groups.len(), 3);
    for (group, family) in groups.iter().zip(["Catalog", "Document", "Enum"]) {
        assert_eq!(group["kind"], family);
        assert_eq!(group["minMembers"], 2);
        assert_eq!(group["maxMembers"], 4);
    }
}

#[test]
fn xml_222_independent_nonperiodical_reference_with_bounded_string() {
    let (root, owner) = independent_composite_fixture_222();
    let before = fs::read_to_string(&owner).unwrap();
    for kind in ["dimension", "attribute", "resource"] {
        let max = if kind == "dimension" { 255 } else { 1024 };
        let schema = json_output(
            &root,
            "en",
            &[
                "create-schema",
                "--owner",
                "information-register:Codes",
                "--kind",
                kind,
            ],
            None,
            true,
        );
        let caps = &schema["result"]["capabilities"];
        let pair = &caps["referenceStringCombination"];
        assert_eq!(pair["kinds"], json!(["Catalog", "Enum"]));
        assert_eq!(pair["minLength"], 1);
        assert_eq!(pair["maxLength"], max);
        assert_independent_reference_limits(caps);
        for (id, middle) in [
            ("catalog:Goods", if kind == "attribute" { 100 } else { 36 }),
            ("enum:Status", if kind == "attribute" { 10 } else { 100 }),
        ] {
            check_reference_string_types(
                &root,
                &owner,
                &before,
                &schema,
                kind,
                id,
                [1, middle, max],
            );
        }
        reject_reference_string_shapes(&root, &owner, &before, &schema, kind, max);
    }
}

fn check_reference_string_types(
    root: &TestDir,
    owner: &std::path::Path,
    before: &str,
    schema: &Value,
    kind: &str,
    id: &str,
    lengths: [u32; 3],
) {
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    let reference = json!({"kind":"reference","object":id});
    for length in lengths {
        let string = json!({"kind":"string","length":length,"fixed":false});
        let types = if length == 1 {
            json!([string, reference])
        } else {
            json!([reference, string])
        };
        let request = json!({"schemaVersion":1,"request":{"owner":"information-register:Codes","snapshot":schema["result"]["snapshot"],"kind":kind,"name":"PairString","types":types}});
        let plan = json_output(root, "en", &preview, Some(&request), true);
        assert_eq!(plan["result"]["prepared"]["request"]["types"], types);
        let snapshots = plan["result"]["prepared"]["referenceSnapshots"]
            .as_object()
            .unwrap();
        assert_eq!(snapshots.len(), 1);
        assert!(snapshots.contains_key(id));
        let fragment = plan["result"]["changes"][0]["replacement"]
            .as_str()
            .unwrap();
        let marker = if id.starts_with("catalog:") {
            "cfg:CatalogRef.Goods"
        } else {
            "cfg:EnumRef.Status"
        };
        let reference_pos = fragment.find(marker).unwrap();
        let string_pos = fragment.find("xs:string").unwrap();
        assert_eq!(string_pos < reference_pos, length == 1);
        assert!(fragment.contains(&format!("<v8:Length>{length}</v8:Length>")));
        assert!(fragment.contains("<v8:AllowedLength>Variable</v8:AllowedLength>"));
        assert!(
            fragment.contains("<FillChecking>DontCheck</FillChecking>")
                && fragment.contains("<Indexing>DontIndex</Indexing>")
                && !fragment.contains("TypeSet")
        );
        assert_eq!(fs::read_to_string(owner).unwrap(), before);
        if length == 1 {
            let target = root.0.join(if id.starts_with("catalog:") {
                "src/Catalogs/Goods.xml"
            } else {
                "src/Enums/Status.xml"
            });
            let original = fs::read_to_string(&target).unwrap();
            fs::write(&target, format!("{original}<!-- stale -->")).unwrap();
            json_output(root, "en", &apply, Some(&plan), false);
            assert_eq!(fs::read_to_string(owner).unwrap(), before);
            fs::write(target, original).unwrap();
        }
        json_output(root, "en", &apply, Some(&plan), true);
        assert!(fs::read_to_string(owner).unwrap().contains(fragment));
        fs::write(owner, before).unwrap();
    }
}

fn reject_reference_string_shapes(
    root: &TestDir,
    owner: &std::path::Path,
    before: &str,
    schema: &Value,
    kind: &str,
    max: u32,
) {
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let reference = |id: &str| json!({"kind":"reference","object":id});
    let string = |length, fixed| json!({"kind":"string","length":length,"fixed":fixed});
    let mut request = json!({"schemaVersion":1,"request":{"owner":"information-register:Codes","snapshot":schema["result"]["snapshot"],"kind":kind,"name":"PairString","types":[]}});
    for invalid in [
        json!([reference("catalog:Goods"), string(0, false)]),
        json!([reference("enum:Status"), string(max + 1, false)]),
        json!([reference("catalog:Goods"), string(1, true)]),
        json!([reference("document:Sale"), string(1, false)]),
        json!([
            reference("catalog:Goods"),
            reference("catalog:Member00"),
            string(1, false)
        ]),
        json!([
            reference("catalog:Goods"),
            string(1, false),
            json!({"kind":"boolean"})
        ]),
    ] {
        request["request"]["types"] = invalid;
        json_output(root, "en", &preview, Some(&request), false);
        assert_eq!(fs::read_to_string(owner).unwrap(), before);
    }
    request["request"]["types"] = json!([reference("catalog:Goods"), string(1, false)]);
    for changed in [
        before.replace(">Nonperiodical<", ">Month<"),
        before.replace("MainFilterOnPeriod>false", "MainFilterOnPeriod>true"),
        before.replace(">Independent<", ">RecorderSubordinate<"),
    ] {
        fs::write(owner, &changed).unwrap();
        let schema = json_output(
            root,
            "en",
            &[
                "create-schema",
                "--owner",
                "information-register:Codes",
                "--kind",
                kind,
            ],
            None,
            true,
        );
        assert!(
            schema["result"]["capabilities"]
                .get("referenceStringCombination")
                .is_none()
        );
        request["request"]["snapshot"] = schema["result"]["snapshot"].clone();
        json_output(root, "en", &preview, Some(&request), false);
        assert_eq!(fs::read_to_string(owner).unwrap(), changed);
    }
    fs::write(owner, before).unwrap();
}

#[test]
fn xml_222_independent_nonperiodical_mixed_catalog_document_two_to_five() {
    let (root, owner) = independent_composite_fixture_222();
    let before = fs::read_to_string(&owner).unwrap();
    let catalog = [
        "catalog:Goods",
        "catalog:Member00",
        "catalog:Member02",
        "catalog:Member04",
    ];
    let document = [
        "document:Sale",
        "document:Member01",
        "document:Member03",
        "document:Member05",
    ];
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    for kind in ["dimension", "attribute", "resource"] {
        let schema = json_output(
            &root,
            "en",
            &[
                "create-schema",
                "--owner",
                "information-register:Codes",
                "--kind",
                kind,
            ],
            None,
            true,
        );
        assert_independent_reference_limits(&schema["result"]["capabilities"]);
        for width in 2..=5 {
            for catalogs in 1..width {
                let documents = width - catalogs;
                let ids: Vec<_> = document[..documents]
                    .iter()
                    .chain(&catalog[..catalogs])
                    .copied()
                    .collect();
                let types: Vec<_> = ids
                    .iter()
                    .map(|id| json!({"kind":"reference","object":id}))
                    .collect();
                let request = json!({"schemaVersion":1,"request":{"owner":"information-register:Codes","snapshot":schema["result"]["snapshot"],"kind":kind,"name":"Mixed","types":types}});
                let plan = json_output(&root, "en", &preview, Some(&request), true);
                assert_eq!(plan["result"]["prepared"]["request"]["types"], json!(types));
                assert_eq!(
                    plan["result"]["prepared"]["referenceSnapshots"]
                        .as_object()
                        .unwrap()
                        .len(),
                    width
                );
                let fragment = plan["result"]["changes"][0]["replacement"]
                    .as_str()
                    .unwrap();
                assert!(
                    fragment.contains("<FillChecking>DontCheck</FillChecking>")
                        && !fragment.contains("TypeSet")
                );
                let mut position = 0;
                for id in ids {
                    let (family, name) = id.split_once(':').unwrap();
                    let family = if family == "catalog" {
                        "Catalog"
                    } else {
                        "Document"
                    };
                    let marker = format!("cfg:{family}Ref.{name}");
                    let found = fragment.find(&marker).unwrap();
                    assert!(found >= position);
                    position = found;
                }
                assert_eq!(fs::read_to_string(&owner).unwrap(), before);
                json_output(&root, "en", &apply, Some(&plan), true);
                assert!(fs::read_to_string(&owner).unwrap().contains(fragment));
                fs::write(&owner, &before).unwrap();
            }
        }
    }
}

#[test]
fn xml_222_independent_nonperiodical_catalog_pair_exact_and_stale_targets() {
    check_independent_pair("Catalog", ["catalog:Goods", "catalog:Member00"]);
}

#[test]
fn xml_222_independent_nonperiodical_document_pair_exact_and_stale_targets() {
    check_independent_pair("Document", ["document:Sale", "document:Member01"]);
}

#[test]
fn xml_222_independent_nonperiodical_enum_pair_exact_and_stale_targets() {
    check_independent_pair("Enum", ["enum:Status", "enum:EnumMember00"]);
}

fn check_independent_pair(family: &str, pair: [&str; 2]) {
    let (root, owner) = independent_composite_fixture_222();
    let before = fs::read_to_string(&owner).unwrap();
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    let ref_type = |id: &str| json!({"kind":"reference","object":id});
    for kind in ["dimension", "attribute", "resource"] {
        for locale in ["ru", "en"] {
            fs::write(&owner, &before).unwrap();
            let schema = json_output(
                &root,
                locale,
                &[
                    "create-schema",
                    "--owner",
                    "information-register:Codes",
                    "--kind",
                    kind,
                ],
                None,
                true,
            );
            assert_independent_reference_limits(&schema["result"]["capabilities"]);
            let ids = if locale == "ru" {
                pair
            } else {
                [pair[1], pair[0]]
            };
            let types = json!([ref_type(ids[0]), ref_type(ids[1])]);
            let request = json!({"schemaVersion":1,"request":{"owner":"information-register:Codes","snapshot":schema["result"]["snapshot"],"kind":kind,"name":"Pair","types":types}});
            let plan = json_output(&root, locale, &preview, Some(&request), true);
            assert_eq!(plan["result"]["prepared"]["request"]["types"], types);
            let snapshots = plan["result"]["prepared"]["referenceSnapshots"]
                .as_object()
                .unwrap();
            assert_eq!(snapshots.len(), 2);
            assert!(ids.iter().all(|id| snapshots.contains_key(*id)));
            let fragment = plan["result"]["changes"][0]["replacement"]
                .as_str()
                .unwrap();
            let markers =
                ids.map(|id| format!("cfg:{family}Ref.{}", id.split(':').nth(1).unwrap()));
            assert!(fragment.find(&markers[0]).unwrap() < fragment.find(&markers[1]).unwrap());
            assert!(
                fragment.contains("<FillChecking>DontCheck</FillChecking>")
                    && fragment.contains("<Indexing>DontIndex</Indexing>")
                    && !fragment.contains("TypeSet")
            );
            assert_eq!(fs::read_to_string(&owner).unwrap(), before);
            reject_independent_pair_targets(
                &root, locale, &owner, &before, &request, &plan, family,
            );
            reject_independent_pair_shapes(&root, locale, kind, &owner, &before, &request, &plan);
            fs::write(&owner, &before).unwrap();
            json_output(&root, locale, &apply, Some(&plan), true);
            assert!(fs::read_to_string(&owner).unwrap().contains(fragment));
        }
    }
}

#[test]
fn xml_222_independent_nonperiodical_catalog_three_four_exact_and_stale_last() {
    check_independent_wide(
        "Catalog",
        [
            "catalog:Goods",
            "catalog:Member00",
            "catalog:Member02",
            "catalog:Member04",
        ],
    );
}

#[test]
fn xml_222_independent_nonperiodical_document_three_four_exact_and_stale_last() {
    check_independent_wide(
        "Document",
        [
            "document:Sale",
            "document:Member01",
            "document:Member03",
            "document:Member05",
        ],
    );
}

#[test]
fn xml_222_independent_nonperiodical_enum_three_four_exact_and_stale_last() {
    check_independent_wide(
        "Enum",
        [
            "enum:Status",
            "enum:EnumMember00",
            "enum:EnumMember01",
            "enum:EnumMember02",
        ],
    );
}

fn check_independent_wide(family: &str, members: [&str; 4]) {
    let ids = members;
    let (root, owner) = independent_composite_fixture_222();
    let before = fs::read_to_string(&owner).unwrap();
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    for kind in ["dimension", "attribute", "resource"] {
        for width in [3, 4] {
            fs::write(&owner, &before).unwrap();
            let locale = if width == 3 { "ru" } else { "en" };
            let schema = json_output(
                &root,
                locale,
                &[
                    "create-schema",
                    "--owner",
                    "information-register:Codes",
                    "--kind",
                    kind,
                ],
                None,
                true,
            );
            assert_independent_reference_limits(&schema["result"]["capabilities"]);
            let ids = &ids[..width];
            let types = ids
                .iter()
                .map(|id| json!({"kind":"reference","object":id}))
                .collect::<Vec<_>>();
            let request = json!({"schemaVersion":1,"request":{"owner":"information-register:Codes","snapshot":schema["result"]["snapshot"],"kind":kind,"name":"Wide","types":types}});
            let plan = json_output(&root, locale, &preview, Some(&request), true);
            assert_eq!(plan["result"]["prepared"]["request"]["types"], json!(types));
            let snapshots = plan["result"]["prepared"]["referenceSnapshots"]
                .as_object()
                .unwrap();
            assert_eq!(snapshots.len(), width);
            assert!(ids.iter().all(|id| snapshots.contains_key(*id)));
            let fragment = plan["result"]["changes"][0]["replacement"]
                .as_str()
                .unwrap();
            let positions = ids
                .iter()
                .map(|id| {
                    fragment
                        .find(&format!(
                            "cfg:{family}Ref.{}</v8:Type>",
                            id.split(':').nth(1).unwrap()
                        ))
                        .unwrap()
                })
                .collect::<Vec<_>>();
            assert!(positions.windows(2).all(|pair| pair[0] < pair[1]));
            assert!(
                fragment.contains("<FillChecking>DontCheck</FillChecking>")
                    && fragment.contains("<Indexing>DontIndex</Indexing>")
                    && !fragment.contains("TypeSet")
            );
            assert_eq!(fs::read_to_string(&owner).unwrap(), before);
            let last = ids.last().unwrap().split(':').nth(1).unwrap();
            let target = root.0.join(format!("src/{family}s/{last}.xml"));
            let target_before = fs::read_to_string(&target).unwrap();
            fs::write(&target, format!("{target_before}<!-- stale last -->")).unwrap();
            json_output(&root, locale, &apply, Some(&plan), false);
            assert_eq!(fs::read_to_string(&owner).unwrap(), before);
            fs::write(&target, target_before.replace("2.22", "2.20")).unwrap();
            json_output(&root, locale, &preview, Some(&request), false);
            json_output(&root, locale, &apply, Some(&plan), false);
            assert_eq!(fs::read_to_string(&owner).unwrap(), before);
            fs::write(&target, target_before).unwrap();
            json_output(&root, locale, &apply, Some(&plan), true);
            assert!(fs::read_to_string(&owner).unwrap().contains(fragment));
        }
    }
}

fn reject_independent_pair_targets(
    root: &TestDir,
    locale: &str,
    owner: &std::path::Path,
    before: &str,
    request: &Value,
    plan: &Value,
    family: &str,
) {
    let source = root.0.join("src");
    let config = source.join("Configuration.xml");
    let config_before = fs::read_to_string(&config).unwrap();
    let types = request["request"]["types"].as_array().unwrap();
    let names = types
        .iter()
        .map(|ty| ty["object"].as_str().unwrap().split(':').nth(1).unwrap())
        .collect::<Vec<_>>();
    let target_a = source.join(format!("{family}s/{}.xml", names[0]));
    let target_b = source.join(format!("{family}s/{}.xml", names[1]));
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    for file in [&target_a, &target_b] {
        let original = fs::read_to_string(file).unwrap();
        for changed in [
            format!("{original}<!-- stale -->"),
            original.replace("2.22", "2.20"),
            original.replace(
                "</Properties>",
                "<ObjectBelonging>Adopted</ObjectBelonging></Properties>",
            ),
            original.replace(
                &format!("</{family}>"),
                &format!("<ObjectBelonging>Adopted</ObjectBelonging></{family}>"),
            ),
        ] {
            fs::write(file, &changed).unwrap();
            if !changed.ends_with("<!-- stale -->") {
                json_output(root, locale, &preview, Some(request), false);
            }
            json_output(root, locale, &apply, Some(plan), false);
            assert_eq!(fs::read_to_string(owner).unwrap(), before);
        }
        fs::write(file, original).unwrap();
    }
    fs::write(
        &config,
        config_before.replace(&format!("<{family}>{}</{family}>", names[1]), ""),
    )
    .unwrap();
    json_output(root, locale, &preview, Some(request), false);
    json_output(root, locale, &apply, Some(plan), false);
    assert_eq!(fs::read_to_string(owner).unwrap(), before);
    fs::write(&config, &config_before).unwrap();
}

fn reject_independent_pair_shapes(
    root: &TestDir,
    locale: &str,
    kind: &str,
    owner: &std::path::Path,
    before: &str,
    request: &Value,
    plan: &Value,
) {
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    let ref_type = |id: &str| json!({"kind":"reference","object":id});
    for invalid in [
        json!([ref_type("catalog:Goods"), ref_type("catalog:Goods")]),
        json!([
            ref_type("catalog:Goods"),
            ref_type("catalog:Member00"),
            ref_type("catalog:Member02"),
            ref_type("document:Sale"),
            ref_type("document:Member01"),
            ref_type("document:Member03")
        ]),
        json!([ref_type("catalog:Goods"), json!({"kind":"boolean"})]),
        json!([
            ref_type("catalog:Goods"),
            ref_type("catalog:Member00"),
            ref_type("catalog:Member02"),
            ref_type("catalog:Member04"),
            ref_type("catalog:Member06")
        ]),
        json!([ref_type("enum:Status"), ref_type("enum:Status")]),
        json!([ref_type("enum:Status"), ref_type("document:Sale")]),
        json!([ref_type("enum:Status"), ref_type("catalog:Goods")]),
        json!([ref_type("enum:Status"), json!({"kind":"boolean"})]),
        json!([
            ref_type("enum:Status"),
            ref_type("enum:EnumMember00"),
            ref_type("enum:EnumMember01"),
            ref_type("enum:EnumMember02"),
            ref_type("enum:EnumMember03")
        ]),
        json!([ref_type("document:Sale"), ref_type("document:Sale")]),
        json!([ref_type("document:Sale"), json!({"kind":"boolean"})]),
        json!([
            ref_type("document:Sale"),
            ref_type("document:Member01"),
            ref_type("document:Member03"),
            ref_type("document:Member05"),
            ref_type("document:Member07")
        ]),
    ] {
        let mut req = request.clone();
        req["request"]["types"] = invalid;
        json_output(root, locale, &preview, Some(&req), false);
        assert_eq!(fs::read_to_string(owner).unwrap(), before);
    }
    for changed in [
        before.replace("MainFilterOnPeriod>false", "MainFilterOnPeriod>true"),
        before.replace(
            "EnableTotalsSliceFirst>false",
            "EnableTotalsSliceFirst>true",
        ),
        before.replace("EnableTotalsSliceLast>false", "EnableTotalsSliceLast>true"),
        before.replace(">Nonperiodical<", ">Day<"),
        before.replace(">Independent<", ">RecorderSubordinate<"),
        before.replace(
            "</InformationRegister>",
            "<ObjectBelonging>Adopted</ObjectBelonging></InformationRegister>",
        ),
    ] {
        fs::write(owner, &changed).unwrap();
        let fresh = json_output(
            root,
            locale,
            &[
                "create-schema",
                "--owner",
                "information-register:Codes",
                "--kind",
                kind,
            ],
            None,
            true,
        );
        let mut req = request.clone();
        req["request"]["snapshot"] = fresh["result"]["snapshot"].clone();
        json_output(root, locale, &preview, Some(&req), false);
        json_output(root, locale, &apply, Some(plan), false);
        assert_eq!(fs::read_to_string(owner).unwrap(), changed);
    }
    fs::write(owner, before).unwrap();
}

struct NativeChartRefFixture {
    target: std::path::PathBuf,
    tag: &'static str,
    name: &'static str,
    id: &'static str,
    xml: String,
}

fn native_chart_ref_fixture(
    target: std::path::PathBuf,
    tag: &'static str,
    name: &'static str,
    id: &'static str,
) -> NativeChartRefFixture {
    let generated = format!(
        r#"<InternalInfo><xr:GeneratedType name="{tag}Ref.{name}" category="Ref"><xr:TypeId>11111111-1111-4111-8111-000000000021</xr:TypeId><xr:ValueId>11111111-1111-4111-8111-000000000022</xr:ValueId></xr:GeneratedType></InternalInfo><Properties>"#
    );
    let xml=fs::read_to_string(&target).unwrap()
        .replace("2.20","2.22")
        .replace(r#"version="2.22""#,r#"xmlns:cfg="http://v8.1c.ru/8.1/data/enterprise/current-config" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" version="2.22""#)
        .replacen("<Properties>",&generated,1);
    fs::write(&target, &xml).unwrap();
    NativeChartRefFixture {
        target,
        tag,
        name,
        id,
        xml,
    }
}

#[test]
fn xml_222_independent_nonperiodical_chart_of_accounts_ref_exact_and_stale() {
    let (root, owner, _) = native_enum_fixture_222();
    let target = root.0.join("src/ChartsOfAccounts/Accounts.xml");
    let fixture = native_chart_ref_fixture(
        target,
        "ChartOfAccounts",
        "Accounts",
        "chart-of-accounts:Accounts",
    );
    check_native_chart_ref(&root, &owner, &fixture);
}

#[test]
fn xml_222_independent_nonperiodical_characteristic_ref_exact_and_stale() {
    let (root, owner, _) = native_enum_fixture_222();
    let target = declare_properties_reference(
        &root,
        "ChartOfCharacteristicTypes",
        "ChartsOfCharacteristicTypes",
    );
    let fixture = native_chart_ref_fixture(
        target,
        "ChartOfCharacteristicTypes",
        "Properties",
        "chart-of-characteristic-types:Properties",
    );
    check_native_chart_ref(&root, &owner, &fixture);
}

fn check_native_chart_ref(
    root: &TestDir,
    owner: &std::path::Path,
    fixture: &NativeChartRefFixture,
) {
    let before = fs::read_to_string(owner).unwrap();
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    let marker = format!("<v8:Type>cfg:{}Ref.{}</v8:Type>", fixture.tag, fixture.name);
    for kind in ["dimension", "attribute", "resource"] {
        for locale in ["ru", "en"] {
            fs::write(owner, &before).unwrap();
            let schema = json_output(
                root,
                locale,
                &[
                    "create-schema",
                    "--owner",
                    "information-register:Codes",
                    "--kind",
                    kind,
                ],
                None,
                true,
            );
            assert_independent_reference_limits(&schema["result"]["capabilities"]);
            assert!(
                schema["result"]["references"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|r| r["object"] == fixture.id)
            );
            let args =
                direct_register_args(kind, &["--type", "reference", "--reference", fixture.id]);
            let plan = json_output(root, locale, &args, None, true);
            let fragment = plan["result"]["changes"][0]["replacement"]
                .as_str()
                .unwrap();
            assert!(fragment.contains(&marker));
            for marker in [
                "<FillChecking>DontCheck</FillChecking>",
                "<Indexing>DontIndex</Indexing>",
            ] {
                assert!(fragment.contains(marker));
            }
            assert!(!fragment.contains("TypeSet"));
            assert_eq!(
                plan["result"]["prepared"]["referenceSnapshots"]
                    .as_object()
                    .unwrap()
                    .len(),
                1
            );
            assert!(
                plan["result"]["prepared"]["referenceSnapshots"]
                    .get(fixture.id)
                    .is_some()
            );
            assert_eq!(fs::read_to_string(owner).unwrap(), before);
            reject_native_chart_ref_targets(root, locale, owner, &before, fixture, &plan, &args);
            reject_native_chart_ref_profiles(root, locale, kind, owner, &before, &plan, &args);
            json_output(root, locale, &apply, Some(&plan), true);
            assert!(fs::read_to_string(owner).unwrap().contains(fragment));
        }
    }
}

fn reject_native_chart_ref_targets(
    root: &TestDir,
    locale: &str,
    owner: &std::path::Path,
    before: &str,
    fixture: &NativeChartRefFixture,
    plan: &Value,
    args: &[&str],
) {
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    let chart = &fixture.xml;
    let reference = format!("{}Ref.{}", fixture.tag, fixture.name);
    let wrong = format!("{}Ref.Wrong", fixture.tag);
    let closing = format!("</{}>", fixture.tag);
    let type_id = chart
        .split_once("<xr:TypeId>")
        .unwrap()
        .1
        .split_once("</xr:TypeId>")
        .unwrap()
        .0;
    let value_id = chart
        .split_once("<xr:ValueId>")
        .unwrap()
        .1
        .split_once("</xr:ValueId>")
        .unwrap()
        .0;
    for changed in [
        chart.replace("2.22", "2.20"),
        chart.replace(&reference, &wrong),
        chart.replace("<xr:TypeId>", "<xr:TypeId/><xr:TypeId>"),
        chart.replace(value_id, type_id),
        chart.replace(
            &closing,
            &format!("<ObjectBelonging>Adopted</ObjectBelonging>{closing}"),
        ),
        chart.replace(
            "</Properties>",
            "<ObjectBelonging>Adopted</ObjectBelonging></Properties>",
        ),
        format!("{chart}<!-- stale -->"),
    ] {
        fs::write(&fixture.target, &changed).unwrap();
        if !changed.ends_with("<!-- stale -->") {
            json_output(root, locale, args, None, false);
        }
        json_output(root, locale, &apply, Some(plan), false);
        assert_eq!(fs::read_to_string(owner).unwrap(), before);
    }
    fs::write(&fixture.target, chart).unwrap();
    let config = root.0.join("src/Configuration.xml");
    let original = fs::read_to_string(&config).unwrap();
    let registration = format!("<{0}>{1}</{0}>", fixture.tag, fixture.name);
    fs::write(&config, original.replace(&registration, "")).unwrap();
    json_output(root, locale, args, None, false);
    json_output(root, locale, &apply, Some(plan), false);
    assert_eq!(fs::read_to_string(owner).unwrap(), before);
    fs::write(config, original).unwrap();
}

fn reject_native_chart_ref_profiles(
    root: &TestDir,
    locale: &str,
    kind: &str,
    owner: &std::path::Path,
    before: &str,
    plan: &Value,
    args: &[&str],
) {
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    for changed in [
        before.replace("MainFilterOnPeriod>false", "MainFilterOnPeriod>true"),
        before.replace(
            "EnableTotalsSliceFirst>false",
            "EnableTotalsSliceFirst>true",
        ),
        before.replace("EnableTotalsSliceLast>false", "EnableTotalsSliceLast>true"),
        before.replace(">Nonperiodical<", ">Day<"),
        before.replace(">Independent<", ">RecorderSubordinate<"),
        before.replace(
            "</InformationRegister>",
            "<ObjectBelonging>Adopted</ObjectBelonging></InformationRegister>",
        ),
    ] {
        fs::write(owner, &changed).unwrap();
        let recorder_chart = kind == "dimension"
            && args.contains(&"chart-of-accounts:Accounts")
            && changed == before.replace(">Independent<", ">RecorderSubordinate<");
        json_output(root, locale, args, None, recorder_chart);
        json_output(root, locale, &apply, Some(plan), false);
        assert_eq!(fs::read_to_string(owner).unwrap(), changed);
    }
    fs::write(owner, before).unwrap();
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let types = plan["result"]["prepared"]["request"]["types"]
        .as_array()
        .unwrap();
    let mut mixed = types.clone();
    mixed.push(json!({"kind":"reference","object":"catalog:Goods"}));
    let input = json!({"schemaVersion":1,"request":{"owner":"information-register:Codes","snapshot":plan["result"]["prepared"]["request"]["snapshot"],"kind":kind,"name":"Mixed","types":mixed}});
    json_output(root, locale, &preview, Some(&input), false);
    assert_eq!(fs::read_to_string(owner).unwrap(), before);
}

#[test]
fn xml_222_direct_dimension_attribute_reference_preview_exact_xml() {
    let (root, owner) = direct_dimension_attribute_fixture_222();
    let before = fs::read_to_string(&owner).unwrap();
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    for kind in ["dimension", "attribute"] {
        fs::write(&owner, &before).unwrap();
        let schema = json_output(
            &root,
            "en",
            &[
                "create-schema",
                "--owner",
                "information-register:Codes",
                "--kind",
                kind,
            ],
            None,
            true,
        );
        let result = &schema["result"];
        assert_eq!(result["writable"], true);
        assert_eq!(
            result["capabilities"]["primitiveTypes"]
                .as_array()
                .unwrap()
                .len(),
            if kind == "dimension" { 5 } else { 6 }
        );
        let targets = result["references"].as_array().unwrap();
        // Discovery lists declared targets without reading every descriptor.
        // The 2.20 enum and chart descriptors in this fixture are rejected by preview.
        assert_eq!(targets.len(), 4);
        assert!(
            targets
                .iter()
                .any(|item| item["object"] == "chart-of-accounts:Accounts")
        );
        assert!(targets.iter().any(|item| item["object"] == "enum:Status"));
        assert!(targets.iter().any(|item| item["object"] == "catalog:Goods"));
        assert!(targets.iter().any(|item| item["object"] == "document:Sale"));
        assert_independent_reference_limits(&result["capabilities"]);
        for (id, marker) in [
            ("catalog:Goods", "CatalogRef.Goods"),
            ("document:Sale", "DocumentRef.Sale"),
        ] {
            fs::write(&owner, &before).unwrap();
            let args = direct_register_args(kind, &["--type", "reference", "--reference", id]);
            let plan = json_output(&root, "en", &args, None, true);
            assert_eq!(fs::read_to_string(&owner).unwrap(), before);
            assert!(plan["result"]["prepared"]["referenceSnapshots"][id].is_string());
            json_output(&root, "en", &apply, Some(&plan), true);
            let after = fs::read_to_string(&owner).unwrap();
            assert!(after.contains(&format!("<v8:Type>cfg:{marker}</v8:Type>")));
            assert!(after.contains(DIRECT_RESOURCE_DIMENSION));
            assert!(
                after.contains("<Indexing>DontIndex</Indexing>")
                    && after.contains("<FillChecking>DontCheck</FillChecking>")
            );
            assert!(!after.contains("TypeSet"));
            if kind == "dimension" {
                assert!(
                    after.contains("<Master>false</Master>")
                        && after.contains("<MainFilter>true</MainFilter>")
                        && after.contains("<DenyIncompleteValues>false</DenyIncompleteValues>")
                );
            }
        }
    }
}

#[test]
fn xml_222_direct_dimension_attribute_reference_rejects_unverified_variants() {
    let (root, owner) = direct_dimension_attribute_fixture_222();
    let source = root.0.join("src");
    let before = fs::read_to_string(&owner).unwrap();
    let target = source.join("Catalogs/Goods.xml");
    let target_before = fs::read_to_string(&target).unwrap();
    let config = source.join("Configuration.xml");
    let config_before = fs::read_to_string(&config).unwrap();
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    for kind in ["dimension", "attribute"] {
        let args = direct_register_args(
            kind,
            &["--type", "reference", "--reference", "catalog:Goods"],
        );
        let plan = json_output(&root, "en", &args, None, true);
        for types in [
            json!([{"kind":"reference","object":"catalog:Goods"},{"kind":"boolean"}]),
            json!([{"kind":"reference","object":"enum:Status"}]),
            json!([{"kind":"uuid"},{"kind":"boolean"}]),
        ] {
            let input = json!({"schemaVersion":1,"request":{"owner":"information-register:Codes","snapshot":plan["result"]["prepared"]["request"]["snapshot"],"kind":kind,"name":"Bad","types":types}});
            json_output(&root, "en", &preview, Some(&input), false);
        }
        let changed_mode = before.replace(">Independent<", ">RecorderSubordinate<");
        fs::write(&owner, &changed_mode).unwrap();
        json_output(&root, "en", &args, None, true);
        json_output(&root, "en", &apply, Some(&plan), false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), changed_mode);
        let changed_period = before.replace("Nonperiodical", "Second");
        fs::write(&owner, &changed_period).unwrap();
        json_output(&root, "en", &args, None, true);
        json_output(&root, "en", &apply, Some(&plan), false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), changed_period);
        let changed_quarter = before.replace("Nonperiodical", "Quarter");
        fs::write(&owner, &changed_quarter).unwrap();
        json_output(&root, "en", &args, None, true);
        json_output(&root, "en", &apply, Some(&plan), false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), changed_quarter);
        for changed in [
            before.replace("Nonperiodical", "RecorderPosition"),
            before.replace(
                "<MainFilterOnPeriod>false</MainFilterOnPeriod>",
                "<MainFilterOnPeriod>true</MainFilterOnPeriod>",
            ),
            before.replace("<EnableTotalsSliceLast>false</EnableTotalsSliceLast>", ""),
        ] {
            fs::write(&owner, &changed).unwrap();
            json_output(&root, "en", &args, None, false);
            json_output(&root, "en", &apply, Some(&plan), false);
            assert_eq!(fs::read_to_string(&owner).unwrap(), changed);
        }
        fs::write(&owner, &before).unwrap();
        for changed in [
            target_before.replace("2.22", "2.20"),
            target_before.replace(
                "</Properties>",
                "<ObjectBelonging>Adopted</ObjectBelonging></Properties>",
            ),
            format!("{target_before}<!-- changed -->"),
        ] {
            fs::write(&target, &changed).unwrap();
            if !changed.ends_with("<!-- changed -->") {
                json_output(&root, "en", &args, None, false);
            }
            json_output(&root, "en", &apply, Some(&plan), false);
            assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        }
        fs::write(&target, &target_before).unwrap();
        for changed in [
            config_before.replace("2.22", "2.20"),
            config_before.replace(
                "</Properties>",
                "<ObjectBelonging>Adopted</ObjectBelonging></Properties>",
            ),
        ] {
            fs::write(&config, &changed).unwrap();
            json_output(&root, "en", &args, None, false);
            json_output(&root, "en", &apply, Some(&plan), false);
            assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        }
        fs::write(&config, &config_before).unwrap();
    }
}

fn native_enum_fixture_222() -> (TestDir, std::path::PathBuf, std::path::PathBuf) {
    let (root, owner) = direct_dimension_attribute_fixture_222();
    let target = root.0.join("src/Enums/Status.xml");
    let xml = descriptor("Enum", "Status", 7, "", r#"<EnumValue uuid="11111111-1111-4111-8111-000000000010"><Properties><Name>First</Name></Properties></EnumValue><EnumValue uuid="11111111-1111-4111-8111-000000000011"><Properties><Name>Second</Name></Properties></EnumValue>"#)
        .replace("2.20", "2.22")
        .replace("version=\"2.22\"", r#"xmlns:cfg="http://v8.1c.ru/8.1/data/enterprise/current-config" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" version="2.22""#)
        .replacen("<Properties>", r#"<InternalInfo><xr:GeneratedType name="EnumRef.Status" category="Ref"><xr:TypeId>11111111-1111-4111-8111-000000000012</xr:TypeId><xr:ValueId>11111111-1111-4111-8111-000000000013</xr:ValueId></xr:GeneratedType></InternalInfo><Properties>"#, 1);
    fs::write(&target, xml).unwrap();
    (root, owner, target)
}

#[test]
fn xml_222_direct_enum_fields_preserve_target_and_exact_native_shape() {
    let (root, owner, target) = native_enum_fixture_222();
    let before = fs::read_to_string(&owner).unwrap();
    let target_before = fs::read_to_string(&target).unwrap();
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    for kind in ["dimension", "attribute", "resource"] {
        fs::write(&owner, &before).unwrap();
        let result = json_output(
            &root,
            "ru",
            &[
                "create-schema",
                "--owner",
                "information-register:Codes",
                "--kind",
                kind,
            ],
            None,
            true,
        );
        let refs = result["result"]["references"].as_array().unwrap();
        for expected in [
            "catalog:Goods",
            "document:Sale",
            "enum:Status",
            "chart-of-accounts:Accounts",
        ] {
            assert!(refs.iter().any(|entry| entry["object"] == expected));
        }
        assert_eq!(refs.len(), 4);
        assert_independent_reference_limits(&result["result"]["capabilities"]);
        let args =
            direct_register_args(kind, &["--type", "reference", "--reference", "enum:Status"]);
        let plan = json_output(&root, "en", &args, None, true);
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        assert!(plan["result"]["prepared"]["referenceSnapshots"]["enum:Status"].is_string());
        let fragment = plan["result"]["changes"][0]["replacement"]
            .as_str()
            .unwrap();
        for marker in [
            "<v8:Type>cfg:EnumRef.Status</v8:Type>",
            "<Indexing>DontIndex</Indexing>",
            "<FillChecking>DontCheck</FillChecking>",
        ] {
            assert!(fragment.contains(marker), "{fragment}");
        }
        assert!(!fragment.contains("TypeSet"));
        json_output(&root, "en", &apply, Some(&plan), true);
        assert!(fs::read_to_string(&owner).unwrap().contains(fragment));
        assert_eq!(fs::read_to_string(&target).unwrap(), target_before);
    }
}

#[test]
fn xml_222_direct_enum_fields_fail_closed_on_flags_and_target_identity() {
    let (root, owner, target) = native_enum_fixture_222();
    let before = fs::read_to_string(&owner).unwrap();
    let target_before = fs::read_to_string(&target).unwrap();
    let config = root.0.join("src/Configuration.xml");
    let config_before = fs::read_to_string(&config).unwrap();
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    for kind in ["dimension", "attribute", "resource"] {
        let args =
            direct_register_args(kind, &["--type", "reference", "--reference", "enum:Status"]);
        let plan = json_output(&root, "en", &args, None, true);
        let input = json!({"schemaVersion":1,"request":{"owner":"information-register:Codes","snapshot":plan["result"]["prepared"]["request"]["snapshot"],"kind":kind,"name":"Bad","types":[{"kind":"reference","object":"enum:Status"},{"kind":"reference","object":"catalog:Goods"}]}});
        json_output(&root, "en", &preview, Some(&input), false);
        let changed_mode = before.replace(">Independent<", ">RecorderSubordinate<");
        fs::write(&owner, &changed_mode).unwrap();
        json_output(&root, "en", &args, None, true);
        json_output(&root, "en", &apply, Some(&plan), false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), changed_mode);
        let changed_period = before.replace("Nonperiodical", "Second");
        fs::write(&owner, &changed_period).unwrap();
        json_output(&root, "en", &args, None, true);
        json_output(&root, "en", &apply, Some(&plan), false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), changed_period);
        let changed_quarter = before.replace("Nonperiodical", "Quarter");
        fs::write(&owner, &changed_quarter).unwrap();
        json_output(&root, "en", &args, None, true);
        json_output(&root, "en", &apply, Some(&plan), false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), changed_quarter);
        for changed in [
            before.replace("Nonperiodical", "RecorderPosition"),
            before.replace("<EnableTotalsSliceLast>false</EnableTotalsSliceLast>", ""),
            before.replace(
                "<EnableTotalsSliceFirst>false",
                "<EnableTotalsSliceFirst>true",
            ),
            before.replace(
                "</InformationRegister>",
                "<ObjectBelonging>Adopted</ObjectBelonging></InformationRegister>",
            ),
        ] {
            fs::write(&owner, &changed).unwrap();
            json_output(&root, "en", &args, None, false);
            json_output(&root, "en", &apply, Some(&plan), false);
            assert_eq!(fs::read_to_string(&owner).unwrap(), changed);
        }
        fs::write(&owner, &before).unwrap();
        for changed in [
            target_before.replace("2.22", "2.20"),
            target_before.replace("<Name>Status</Name>", "<Name>Different</Name>"),
            target_before.replace(
                "</Enum>",
                "<ObjectBelonging>Adopted</ObjectBelonging></Enum>",
            ),
            target_before.replace(
                "</Properties>",
                "<ObjectBelonging>Adopted</ObjectBelonging></Properties>",
            ),
            target_before.replace("<Name>Second</Name>", "<Name>first</Name>"),
            target_before.replace("000000000013", "000000000012"),
            format!("{target_before}<!-- changed -->"),
        ] {
            fs::write(&target, &changed).unwrap();
            if !changed.ends_with("<!-- changed -->") {
                json_output(&root, "en", &args, None, false);
            }
            json_output(&root, "en", &apply, Some(&plan), false);
            assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        }
        fs::write(&target, &target_before).unwrap();
        for changed in [
            config_before.replace("2.22", "2.20"),
            config_before.replace(
                "</Properties>",
                "<ObjectBelonging>Adopted</ObjectBelonging></Properties>",
            ),
            config_before.replace(
                "</Configuration>",
                "<ObjectBelonging>Adopted</ObjectBelonging></Configuration>",
            ),
            config_before.replace("<Enum>Status</Enum>", ""),
        ] {
            fs::write(&config, &changed).unwrap();
            json_output(&root, "en", &args, None, false);
            json_output(&root, "en", &apply, Some(&plan), false);
            assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        }
        fs::write(&config, &config_before).unwrap();
    }
}

fn native_222_primitive_cases(kind: &str) -> Vec<(Value, &'static str)> {
    let mut types = vec![
        (json!({"kind":"boolean"}), "<v8:Type>xs:boolean</v8:Type>"),
        (
            json!({"kind":"date","fractions":"date"}),
            "<v8:DateFractions>Date</v8:DateFractions>",
        ),
        (
            json!({"kind":"date","fractions":"dateTime"}),
            "<v8:DateFractions>DateTime</v8:DateFractions>",
        ),
        (
            json!({"kind":"date","fractions":"time"}),
            "<v8:DateFractions>Time</v8:DateFractions>",
        ),
        (json!({"kind":"uuid"}), "<v8:Type>v8:UUID</v8:Type>"),
    ];
    for (digits, scale) in [(1, 0), (1, 1), (38, 0), (38, 38), (15, 2), (10, 0)] {
        for nonnegative in [false, true] {
            types.push((
                json!({"kind":"number","digits":digits,"fractionDigits":scale,"nonNegative":nonnegative}),
                if nonnegative { "<v8:AllowedSign>Nonnegative</v8:AllowedSign>" } else { "<v8:AllowedSign>Any</v8:AllowedSign>" },
            ));
        }
    }
    types.extend([
        (
            json!({"kind":"string","length":1,"fixed":false}),
            "<v8:Length>1</v8:Length>",
        ),
        (
            json!({"kind":"string","length":1,"fixed":true}),
            "<v8:AllowedLength>Fixed</v8:AllowedLength>",
        ),
        (
            json!({"kind":"string","length":100,"fixed":true}),
            "<v8:Length>100</v8:Length>",
        ),
    ]);
    if kind == "dimension" {
        types.extend([
            (
                json!({"kind":"string","length":50,"fixed":false}),
                "<v8:Length>50</v8:Length>",
            ),
            (
                json!({"kind":"string","length":255,"fixed":false}),
                "<v8:Length>255</v8:Length>",
            ),
        ]);
    } else {
        types.push((
            json!({"kind":"valueStorage"}),
            "<v8:Type>v8:ValueStorage</v8:Type>",
        ));
        types.extend([
            (
                json!({"kind":"string","length":0,"fixed":false}),
                "<v8:Length>0</v8:Length>",
            ),
            (
                json!({"kind":"string","length":64,"fixed":true}),
                "<v8:AllowedLength>Fixed</v8:AllowedLength>",
            ),
            (
                json!({"kind":"string","length":1024,"fixed":false}),
                "<v8:Length>1024</v8:Length>",
            ),
        ]);
    }
    types
}

#[test]
fn xml_222_direct_primitive_fields_discover_and_create_exact_native_shapes() {
    let (root, owner) = direct_dimension_attribute_fixture_222();
    let before = fs::read_to_string(&owner).unwrap();
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    for kind in ["dimension", "attribute"] {
        fs::write(&owner, &before).unwrap();
        let schema = json_output(
            &root,
            "en",
            &[
                "create-schema",
                "--owner",
                "information-register:Codes",
                "--kind",
                kind,
            ],
            None,
            true,
        );
        let result = &schema["result"];
        let caps = &result["capabilities"];
        let limits = &caps["limits"];
        let (min, max) = if kind == "dimension" {
            (1, 255)
        } else {
            (0, 1024)
        };
        assert_eq!(limits["stringLengthMin"], min);
        assert_eq!(limits["stringLengthMax"], max);
        assert_eq!(caps["stringFixedSupported"], true);
        assert_eq!(limits["stringFixedLengthMin"], 1);
        assert_eq!(limits["stringFixedLengthMax"], 100);
        assert!(caps.get("numberQualifiers").is_none());
        assert_eq!(limits["numberDigitsMin"], 1);
        assert_eq!(limits["numberDigitsMax"], 38);
        assert!(caps["primitiveTypes"].as_array().unwrap().iter().any(|entry| {
            entry["default"] == json!({"kind":"number","digits":10,"fractionDigits":0,"nonNegative":true})
        }));
        let fractions = caps["dateFractions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x["value"].as_str().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(fractions, ["date", "dateTime", "time"]);
        for (ty, marker) in native_222_primitive_cases(kind) {
            fs::write(&owner, &before).unwrap();
            let request = json!({"schemaVersion":1,"request":{"owner":"information-register:Codes","snapshot":result["snapshot"],"kind":kind,"name":"PrimitiveField","types":[ty]}});
            let plan = json_output(&root, "en", &preview, Some(&request), true);
            assert_eq!(fs::read_to_string(&owner).unwrap(), before);
            json_output(&root, "en", &apply, Some(&plan), true);
            let after = fs::read_to_string(&owner).unwrap();
            let field = after.split("<Name>PrimitiveField</Name>").nth(1).unwrap();
            let field = field
                .split(if kind == "dimension" {
                    "</Dimension>"
                } else {
                    "</Attribute>"
                })
                .next()
                .unwrap();
            assert!(field.contains(marker), "{marker}");
            if ty["kind"] == "number" {
                assert!(field.contains(&format!("<v8:Digits>{}</v8:Digits>", ty["digits"])));
                assert!(field.contains(&format!(
                    "<v8:FractionDigits>{}</v8:FractionDigits>",
                    ty["fractionDigits"]
                )));
            }
            assert!(after.contains(DIRECT_RESOURCE_DIMENSION));
            assert!(
                after.contains("<FillChecking>DontCheck</FillChecking>")
                    && after.contains("<Indexing>DontIndex</Indexing>")
            );
        }
    }
}

#[test]
fn xml_222_direct_primitive_fields_reject_unverified_qualifiers() {
    let (root, owner) = direct_dimension_attribute_fixture_222();
    let before = fs::read_to_string(&owner).unwrap();
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    for kind in ["dimension", "attribute"] {
        let schema = json_output(
            &root,
            "en",
            &[
                "create-schema",
                "--owner",
                "information-register:Codes",
                "--kind",
                kind,
            ],
            None,
            true,
        );
        let mut invalid = vec![
            json!({"kind":"date","fractions":"invalid"}),
            json!({"kind":"number","digits":0,"fractionDigits":0,"nonNegative":false}),
            json!({"kind":"number","digits":39,"fractionDigits":0,"nonNegative":true}),
            json!({"kind":"number","digits":15,"fractionDigits":16,"nonNegative":true}),
            json!({"kind":"uuid","length":1}),
            json!({"kind":"valueStorage","length":1}),
        ];
        if kind == "dimension" {
            invalid.extend([
                json!({"kind":"valueStorage"}),
                json!({"kind":"string","length":0,"fixed":false}),
                json!({"kind":"string","length":256,"fixed":false}),
                json!({"kind":"string","length":101,"fixed":true}),
            ]);
        } else {
            invalid.extend([
                json!({"kind":"string","length":1025,"fixed":false}),
                json!({"kind":"string","length":0,"fixed":true}),
                json!({"kind":"string","length":101,"fixed":true}),
            ]);
        }
        for ty in invalid {
            let input = json!({"schemaVersion":1,"request":{"owner":"information-register:Codes","snapshot":schema["result"]["snapshot"],"kind":kind,"name":"BadPrimitive","types":[ty]}});
            json_output(&root, "en", &preview, Some(&input), false);
            assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        }
    }
}

fn special_222_invalid_owner_profiles(before: &str) -> [String; 5] {
    [
        before.replace("Nonperiodical", "Day"),
        before.replace("Independent", "RecorderSubordinate"),
        before.replace("<EnableTotalsSliceLast>false</EnableTotalsSliceLast>", ""),
        before.replace(
            "<EnableTotalsSliceFirst>false",
            "<EnableTotalsSliceFirst>true",
        ),
        before.replace(
            "</InformationRegister>",
            "<ObjectBelonging>Adopted</ObjectBelonging></InformationRegister>",
        ),
    ]
}

#[test]
fn xml_222_direct_special_fields_use_exact_single_types_and_own_profile() {
    let (root, owner) = direct_dimension_attribute_fixture_222();
    let before = fs::read_to_string(&owner).unwrap();
    let config = root.0.join("src/Configuration.xml");
    let config_before = fs::read_to_string(&config).unwrap();
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    for kind in ["dimension", "attribute", "resource"] {
        let schema = json_output(
            &root,
            "en",
            &[
                "create-schema",
                "--owner",
                "information-register:Codes",
                "--kind",
                kind,
            ],
            None,
            true,
        );
        let types = schema["result"]["capabilities"]["primitiveTypes"]
            .as_array()
            .unwrap();
        assert!(
            types
                .iter()
                .any(|choice| choice["default"]["kind"] == "uuid")
        );
        assert_eq!(
            types
                .iter()
                .any(|choice| choice["default"]["kind"] == "valueStorage"),
            kind != "dimension"
        );
        for (ty, cli, key) in [
            ("uuid", "uuid", "UUID"),
            ("valueStorage", "value-storage", "ValueStorage"),
        ] {
            let supported = kind != "dimension" || ty == "uuid";
            fs::write(&owner, &before).unwrap();
            let args = direct_register_args(kind, &["--type", cli]);
            let plan = json_output(&root, "en", &args, None, supported);
            for invalid in [
                json!([{"kind":ty},{"kind":"boolean"}]),
                json!([{"kind":ty,"length":1}]),
            ] {
                let request = json!({"schemaVersion":1,"request":{"owner":"information-register:Codes","snapshot":schema["result"]["snapshot"],"kind":kind,"name":"BadSpecial","types":invalid}});
                json_output(&root, "en", &preview, Some(&request), false);
                assert_eq!(fs::read_to_string(&owner).unwrap(), before);
            }
            if !supported {
                continue;
            }
            let fragment = plan["result"]["changes"][0]["replacement"]
                .as_str()
                .unwrap();
            assert!(fragment.contains(&format!("<v8:Type>v8:{key}</v8:Type>")));
            assert!(fragment.contains("<FillChecking>DontCheck</FillChecking>"));
            assert!(fragment.contains("<Indexing>DontIndex</Indexing>"));
            assert!(!fragment.contains("TypeSet"));
            for changed in special_222_invalid_owner_profiles(&before) {
                fs::write(&owner, &changed).unwrap();
                json_output(&root, "en", &args, None, false);
                json_output(&root, "en", &apply, Some(&plan), false);
                assert_eq!(fs::read_to_string(&owner).unwrap(), changed);
            }
            fs::write(&owner, &before).unwrap();
            for changed in [
                config_before.replace("2.22", "2.20"),
                config_before.replace(
                    "</Configuration>",
                    "<ObjectBelonging>Adopted</ObjectBelonging></Configuration>",
                ),
            ] {
                fs::write(&config, &changed).unwrap();
                json_output(&root, "en", &args, None, false);
                json_output(&root, "en", &apply, Some(&plan), false);
                assert_eq!(fs::read_to_string(&owner).unwrap(), before);
            }
            fs::write(&config, &config_before).unwrap();
            json_output(&root, "en", &apply, Some(&plan), true);
            assert!(fs::read_to_string(&owner).unwrap().contains(fragment));
        }
        fs::write(&owner, &before).unwrap();
    }
}

fn native_register_fixture_222(
    mode: &str,
    period: &str,
    filter_on_period: bool,
) -> (TestDir, std::path::PathBuf, std::path::PathBuf) {
    native_register_fixture_with_total_222(mode, period, filter_on_period, false)
}

fn native_register_fixture_with_total_222(
    mode: &str,
    period: &str,
    filter_on_period: bool,
    last_total: bool,
) -> (TestDir, std::path::PathBuf, std::path::PathBuf) {
    let (root, owner, enum_target) = native_enum_fixture_222();
    let before = fs::read_to_string(&owner).unwrap();
    fs::write(
        &owner,
        before
            .replace("Nonperiodical", period)
            .replace(
                "<MainFilterOnPeriod>false",
                &format!("<MainFilterOnPeriod>{filter_on_period}"),
            )
            .replace(">Independent<", &format!(">{mode}<"))
            .replace(
                "<EnableTotalsSliceLast>false",
                &format!("<EnableTotalsSliceLast>{last_total}"),
            ),
    )
    .unwrap();
    (root, owner, enum_target)
}

#[test]
fn xml_222_direct_day_independent_references_exact_native_shapes() {
    native_register_references_exact_shapes("Independent", "Day", true);
}
#[test]
fn xml_222_direct_month_independent_references_exact_native_shapes() {
    native_register_references_exact_shapes("Independent", "Month", true);
}

fn native_register_references_exact_shapes(mode: &str, period: &str, filter_on_period: bool) {
    native_register_references_with_total(mode, period, filter_on_period, false);
}

fn native_scalar_fields_222(
    mode: &str,
    period: &str,
    filter_on_period: bool,
    last_total: bool,
) -> bool {
    !last_total
        && ((mode == "RecorderSubordinate"
            && !filter_on_period
            && matches!(period, "Nonperiodical" | "RecorderPosition"))
            || matches!(
                (mode, period),
                (
                    "Independent",
                    "Day" | "Month" | "Quarter" | "Second" | "Year"
                )
            ))
}

fn native_register_references_with_total(
    mode: &str,
    period: &str,
    filter_on_period: bool,
    last_total: bool,
) {
    let (root, owner, _) =
        native_register_fixture_with_total_222(mode, period, filter_on_period, last_total);
    let before = fs::read_to_string(&owner).unwrap();
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    for kind in ["dimension", "attribute", "resource"] {
        fs::write(&owner, &before).unwrap();
        let result = json_output(
            &root,
            "ru",
            &[
                "create-schema",
                "--owner",
                "information-register:Codes",
                "--kind",
                kind,
            ],
            None,
            true,
        );
        assert_eq!(result["result"]["writable"], true);
        assert_eq!(
            result["result"]["capabilities"]["primitiveTypes"]
                .as_array()
                .unwrap()
                .len(),
            if kind == "resource"
                || native_scalar_fields_222(mode, period, filter_on_period, last_total)
            {
                4
            } else {
                0
            }
        );
        let targets = result["result"]["references"].as_array().unwrap();
        let chart = (mode == "RecorderSubordinate"
            && !filter_on_period
            && !last_total
            && ((matches!(period, "Nonperiodical" | "RecorderPosition") && kind == "dimension")
                || (period == "RecorderPosition" && kind == "resource")))
            || (mode == "Independent"
                && period == "Month"
                && filter_on_period
                && !last_total
                && kind == "resource");
        assert_eq!(targets.len(), if chart { 4 } else { 3 });
        assert_eq!(
            targets
                .iter()
                .any(|x| x["object"] == "chart-of-accounts:Accounts"),
            chart
        );
        assert!(
            result["result"]["capabilities"]
                .get("sameFamilyReferenceCombinations")
                .is_none()
        );
        for (id, marker) in [
            ("catalog:Goods", "CatalogRef.Goods"),
            ("document:Sale", "DocumentRef.Sale"),
            ("enum:Status", "EnumRef.Status"),
        ] {
            fs::write(&owner, &before).unwrap();
            assert!(targets.iter().any(|item| item["object"] == id));
            let args = direct_register_args(kind, &["--type", "reference", "--reference", id]);
            let plan = json_output(&root, "en", &args, None, true);
            assert_eq!(fs::read_to_string(&owner).unwrap(), before);
            assert!(plan["result"]["prepared"]["referenceSnapshots"][id].is_string());
            let fragment = plan["result"]["changes"][0]["replacement"]
                .as_str()
                .unwrap();
            for required in [
                format!("<v8:Type>cfg:{marker}</v8:Type>"),
                "<Indexing>DontIndex</Indexing>".to_owned(),
                "<FillChecking>DontCheck</FillChecking>".to_owned(),
            ] {
                assert!(fragment.contains(&required), "{fragment}");
            }
            assert!(!fragment.contains("TypeSet"));
            json_output(&root, "en", &apply, Some(&plan), true);
            let after = fs::read_to_string(&owner).unwrap();
            assert!(after.contains(fragment) && after.contains(DIRECT_RESOURCE_DIMENSION));
            assert!(after.contains(&format!(
                "<MainFilterOnPeriod>{filter_on_period}</MainFilterOnPeriod>"
            )));
        }
    }
}

#[test]
fn xml_222_direct_day_independent_rejects_other_profiles_and_targets() {
    native_register_rejects_other_profiles_and_targets("Independent", "Day", true);
}
#[test]
fn xml_222_direct_month_independent_rejects_other_profiles_and_targets() {
    native_register_rejects_other_profiles_and_targets("Independent", "Month", true);
}

fn native_register_rejects_other_profiles_and_targets(
    mode: &str,
    period: &str,
    filter_on_period: bool,
) {
    native_register_rejects_with_total(mode, period, filter_on_period, false);
}

fn native_register_rejects_with_total(
    mode: &str,
    period: &str,
    filter_on_period: bool,
    last_total: bool,
) {
    let (root, owner, target) =
        native_register_fixture_with_total_222(mode, period, filter_on_period, last_total);
    let before = fs::read_to_string(&owner).unwrap();
    let target_before = fs::read_to_string(&target).unwrap();
    let config = root.0.join("src/Configuration.xml");
    let config_before = fs::read_to_string(&config).unwrap();
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let flag_switch_admitted =
        mode == "Independent" && matches!(period, "Day" | "Month" | "Quarter" | "Second" | "Year");
    let mode_switch_admitted = (mode == "RecorderSubordinate" && period == "Nonperiodical")
        || (matches!(period, "Day" | "Month" | "Second") && !filter_on_period);
    for kind in ["dimension", "attribute", "resource"] {
        let args =
            direct_register_args(kind, &["--type", "reference", "--reference", "enum:Status"]);
        let plan = json_output(&root, "en", &args, None, true);
        for types in [
            json!([{"kind":"boolean"}]),
            json!([{"kind":"uuid"}]),
            json!([{"kind":"reference","object":"defined-type:Unknown"}]),
            json!([{"kind":"reference","object":"catalog:Goods"},{"kind":"reference","object":"document:Sale"}]),
        ] {
            let input = json!({"schemaVersion":1,"request":{"owner":"information-register:Codes","snapshot":plan["result"]["prepared"]["request"]["snapshot"],"kind":kind,"name":"BadField","types":types}});
            if input["request"]["types"] != json!([{"kind":"boolean"}])
                || (kind != "resource"
                    && !native_scalar_fields_222(mode, period, filter_on_period, last_total))
            {
                json_output(&root, "en", &preview, Some(&input), false);
            }
        }
        let flag = format!("<MainFilterOnPeriod>{filter_on_period}</MainFilterOnPeriod>");
        let changed = before.replace(
            &flag,
            &format!(
                "<MainFilterOnPeriod>{}</MainFilterOnPeriod>",
                !filter_on_period
            ),
        );
        fs::write(&owner, &changed).unwrap();
        json_output(&root, "en", &args, None, flag_switch_admitted);
        json_output(&root, "en", &apply, Some(&plan), false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), changed);
        let other_mode = if mode == "Independent" {
            "RecorderSubordinate"
        } else {
            "Independent"
        };
        let changed_mode = before.replace(&format!(">{mode}<"), &format!(">{other_mode}<"));
        fs::write(&owner, &changed_mode).unwrap();
        json_output(&root, "en", &args, None, mode_switch_admitted);
        json_output(&root, "en", &apply, Some(&plan), false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), changed_mode);
        for (changed, admitted) in calendar_owner_variants(&before, mode, period, &flag, last_total)
        {
            fs::write(&owner, &changed).unwrap();
            json_output(&root, "en", &args, None, admitted);
            json_output(&root, "en", &apply, Some(&plan), false);
            assert_eq!(fs::read_to_string(&owner).unwrap(), changed);
        }
        fs::write(&owner, &before).unwrap();
        for changed in [
            target_before.replace("2.22", "2.20"),
            target_before.replace(
                "</Enum>",
                "<ObjectBelonging>Adopted</ObjectBelonging></Enum>",
            ),
            target_before.replace("<Name>Second</Name>", "<Name>first</Name>"),
            format!("{target_before}<!-- changed -->"),
        ] {
            fs::write(&target, &changed).unwrap();
            if !changed.ends_with("<!-- changed -->") {
                json_output(&root, "en", &args, None, false);
            }
            json_output(&root, "en", &apply, Some(&plan), false);
            assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        }
        fs::write(&target, &target_before).unwrap();
        for changed in [
            config_before.replace("2.22", "2.20"),
            config_before.replace(
                "</Configuration>",
                "<ObjectBelonging>Adopted</ObjectBelonging></Configuration>",
            ),
            config_before.replace("<Enum>Status</Enum>", ""),
        ] {
            fs::write(&config, &changed).unwrap();
            json_output(&root, "en", &args, None, false);
            json_output(&root, "en", &apply, Some(&plan), false);
            assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        }
        fs::write(&config, &config_before).unwrap();
    }
}

fn calendar_owner_variants(
    before: &str,
    mode: &str,
    period: &str,
    flag: &str,
    last_total: bool,
) -> [(String, bool); 7] {
    let alternate_period = if period == "Quarter" {
        "Year"
    } else {
        "Quarter"
    };
    let period_switch_admitted = mode == "Independent" && !last_total;
    let invalid_period = if mode == "Independent" {
        "RecorderPosition"
    } else {
        "Year"
    };
    [
        (
            before.replace(&format!(">{period}<"), &format!(">{alternate_period}<")),
            period_switch_admitted,
        ),
        (
            before.replace(&format!(">{period}<"), &format!(">{invalid_period}<")),
            false,
        ),
        (before.replace(flag, ""), false),
        (before.replace(flag, &format!("{flag}{flag}")), false),
        (
            before.replace(
                "<EnableTotalsSliceFirst>false",
                "<EnableTotalsSliceFirst>true",
            ),
            false,
        ),
        (
            before.replace(
                &format!("<EnableTotalsSliceLast>{last_total}"),
                &format!("<EnableTotalsSliceLast>{}", !last_total),
            ),
            mode == "RecorderSubordinate" && period == "RecorderPosition",
        ),
        (
            before.replace(
                "</InformationRegister>",
                "<ObjectBelonging>Adopted</ObjectBelonging></InformationRegister>",
            ),
            false,
        ),
    ]
}

#[test]
fn xml_222_day_independent_resources_offer_only_exact_native_primitives() {
    native_register_resources_offer_only_exact_primitives("Independent", "Day", true, 50);
}
#[test]
fn xml_222_month_independent_resources_offer_only_exact_native_primitives() {
    native_register_resources_offer_only_exact_primitives("Independent", "Month", true, 20);
}

fn native_register_resources_offer_only_exact_primitives(
    mode: &str,
    period: &str,
    filter_on_period: bool,
    length: u32,
) {
    native_register_resources_with_total(mode, period, filter_on_period, length, false);
}

fn native_register_resources_with_total(
    mode: &str,
    period: &str,
    filter_on_period: bool,
    length: u32,
    last_total: bool,
) {
    let (root, owner, _) =
        native_register_fixture_with_total_222(mode, period, filter_on_period, last_total);
    let before = fs::read_to_string(&owner).unwrap();
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let schema_args = [
        "create-schema",
        "--owner",
        "information-register:Codes",
        "--kind",
        "resource",
    ];
    let schema = json_output(&root, "ru", &schema_args, None, true);
    assert_calendar_resource_caps(&schema["result"]["capabilities"], length);
    let length_marker = format!("<v8:Length>{length}</v8:Length>");
    for (ty, marker) in calendar_resource_cases(length, &length_marker) {
        fs::write(&owner, &before).unwrap();
        let input = json!({"schemaVersion":1,"request":{"owner":"information-register:Codes","snapshot":schema["result"]["snapshot"],"kind":"resource","name":"DailyPrimitive","types":[ty]}});
        let plan = json_output(&root, "en", &preview, Some(&input), true);
        let fragment = plan["result"]["changes"][0]["replacement"]
            .as_str()
            .unwrap();
        for required in [
            marker,
            "<FillChecking>DontCheck</FillChecking>",
            "<Indexing>DontIndex</Indexing>",
        ] {
            assert!(fragment.contains(required), "{fragment}");
        }
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        json_output(&root, "en", &apply, Some(&plan), true);
        assert!(fs::read_to_string(&owner).unwrap().contains(fragment));
    }
    fs::write(&owner, &before).unwrap();
    for ty in calendar_invalid_resource_types() {
        let input = json!({"schemaVersion":1,"request":{"owner":"information-register:Codes","snapshot":schema["result"]["snapshot"],"kind":"resource","name":"BadDailyPrimitive","types":[ty]}});
        json_output(&root, "en", &preview, Some(&input), false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
    }
}

fn calendar_resource_cases(length: u32, length_marker: &str) -> Vec<(Value, &str)> {
    let mut cases = vec![
        (json!({"kind":"boolean"}), "<v8:Type>xs:boolean</v8:Type>"),
        (
            json!({"kind":"string","length":length,"fixed":false}),
            length_marker,
        ),
        (
            json!({"kind":"number","digits":15,"fractionDigits":2,"nonNegative":false}),
            "<v8:AllowedSign>Any</v8:AllowedSign>",
        ),
        (
            json!({"kind":"number","digits":10,"fractionDigits":0,"nonNegative":true}),
            "<v8:AllowedSign>Nonnegative</v8:AllowedSign>",
        ),
        (
            json!({"kind":"date","fractions":"date"}),
            "<v8:DateFractions>Date</v8:DateFractions>",
        ),
        (
            json!({"kind":"date","fractions":"dateTime"}),
            "<v8:DateFractions>DateTime</v8:DateFractions>",
        ),
        (
            json!({"kind":"date","fractions":"time"}),
            "<v8:DateFractions>Time</v8:DateFractions>",
        ),
    ];
    cases.push((
        json!({"kind":"number","digits":2,"fractionDigits":0,"nonNegative":true}),
        "<v8:Digits>2</v8:Digits>",
    ));
    cases.extend([
        (
            json!({"kind":"string","length":0,"fixed":false}),
            "<v8:Length>0</v8:Length>",
        ),
        (
            json!({"kind":"string","length":1024,"fixed":false}),
            "<v8:Length>1024</v8:Length>",
        ),
        (
            json!({"kind":"string","length":1,"fixed":true}),
            "<v8:AllowedLength>Fixed</v8:AllowedLength>",
        ),
        (
            json!({"kind":"string","length":100,"fixed":true}),
            "<v8:Length>100</v8:Length>",
        ),
        (
            json!({"kind":"number","digits":1,"fractionDigits":1,"nonNegative":false}),
            "<v8:Digits>1</v8:Digits>",
        ),
        (
            json!({"kind":"number","digits":38,"fractionDigits":38,"nonNegative":true}),
            "<v8:FractionDigits>38</v8:FractionDigits>",
        ),
    ]);
    cases
}

fn calendar_invalid_resource_types() -> Vec<Value> {
    vec![
        json!({"kind":"uuid"}),
        json!({"kind":"valueStorage"}),
        json!({"kind":"string","length":1025,"fixed":false}),
        json!({"kind":"string","length":0,"fixed":true}),
        json!({"kind":"string","length":101,"fixed":true}),
        json!({"kind":"number","digits":0,"fractionDigits":0,"nonNegative":true}),
        json!({"kind":"number","digits":39,"fractionDigits":0,"nonNegative":false}),
        json!({"kind":"number","digits":15,"fractionDigits":16,"nonNegative":false}),
    ]
}

fn assert_calendar_resource_caps(caps: &Value, length: u32) {
    assert_eq!(caps["primitiveTypes"].as_array().unwrap().len(), 4);

    assert!(caps.get("numberQualifiers").is_none());
    assert_eq!(caps["limits"]["numberDigitsMin"], 1);
    assert_eq!(caps["limits"]["numberDigitsMax"], 38);
    assert_eq!(caps["limits"]["stringLengthMin"], 0);
    assert_eq!(caps["limits"]["stringLengthMax"], 1024);
    assert_eq!(caps["limits"]["stringFixedLengthMin"], 1);
    assert_eq!(caps["limits"]["stringFixedLengthMax"], 100);
    assert!(
        caps["primitiveTypes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|choice| choice["default"]
                == json!({"kind":"string","length":length,"fixed":false}))
    );
}

#[test]
fn xml_222_direct_day_filter_off_references_exact_native_shapes() {
    native_register_references_exact_shapes("Independent", "Day", false);
}
#[test]
fn xml_222_direct_day_filter_off_rejects_other_profiles_and_targets() {
    native_register_rejects_other_profiles_and_targets("Independent", "Day", false);
}
#[test]
fn xml_222_day_filter_off_resources_offer_only_exact_native_primitives() {
    native_register_resources_offer_only_exact_primitives("Independent", "Day", false, 50);
}

#[test]
fn xml_222_direct_second_independent_references_exact_native_shapes() {
    native_register_references_exact_shapes("Independent", "Second", true);
}

#[test]
fn xml_222_direct_second_independent_rejects_other_profiles_and_targets() {
    native_register_rejects_other_profiles_and_targets("Independent", "Second", true);
}

#[test]
fn xml_222_second_independent_resources_offer_only_exact_native_primitives() {
    native_register_resources_offer_only_exact_primitives("Independent", "Second", true, 50);
}

#[test]
fn xml_222_direct_second_filter_off_references_exact_native_shapes() {
    native_register_references_exact_shapes("Independent", "Second", false);
}
#[test]
fn xml_222_direct_second_filter_off_rejects_other_profiles_and_targets() {
    native_register_rejects_other_profiles_and_targets("Independent", "Second", false);
}
#[test]
fn xml_222_second_filter_off_resources_offer_only_exact_native_primitives() {
    native_register_resources_offer_only_exact_primitives("Independent", "Second", false, 50);
}

#[test]
fn xml_222_direct_recorder_position_references_exact_native_shapes() {
    native_register_references_exact_shapes("RecorderSubordinate", "RecorderPosition", false);
}

#[test]
fn xml_222_direct_recorder_position_rejects_other_profiles_and_targets() {
    native_register_rejects_other_profiles_and_targets(
        "RecorderSubordinate",
        "RecorderPosition",
        false,
    );
}

#[test]
fn xml_222_recorder_position_resources_offer_only_exact_native_primitives() {
    native_register_resources_offer_only_exact_primitives(
        "RecorderSubordinate",
        "RecorderPosition",
        false,
        50,
    );
}

#[test]
fn xml_222_recorder_position_last_total_references_exact_native_shapes() {
    native_register_references_with_total("RecorderSubordinate", "RecorderPosition", false, true);
}
#[test]
fn xml_222_recorder_position_last_total_rejects_other_profiles_and_targets() {
    native_register_rejects_with_total("RecorderSubordinate", "RecorderPosition", false, true);
}
#[test]
fn xml_222_recorder_position_last_total_resources_offer_only_exact_native_primitives() {
    native_register_resources_with_total(
        "RecorderSubordinate",
        "RecorderPosition",
        false,
        50,
        true,
    );
}

#[test]
fn xml_222_recorder_nonperiodical_chart_dimension_exact_and_stale() {
    let (root, owner, _) =
        native_register_fixture_222("RecorderSubordinate", "Nonperiodical", false);
    let fixture = native_chart_ref_fixture(
        root.0.join("src/ChartsOfAccounts/Accounts.xml"),
        "ChartOfAccounts",
        "Accounts",
        "chart-of-accounts:Accounts",
    );
    let before = fs::read_to_string(&owner).unwrap();
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    for locale in ["ru", "en"] {
        fs::write(&owner, &before).unwrap();
        for kind in ["dimension", "attribute", "resource"] {
            let schema = json_output(
                &root,
                locale,
                &[
                    "create-schema",
                    "--owner",
                    "information-register:Codes",
                    "--kind",
                    kind,
                ],
                None,
                true,
            );
            assert_eq!(
                schema["result"]["references"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|r| r["object"] == fixture.id),
                kind == "dimension"
            );
            assert!(
                schema["result"]["capabilities"]
                    .get("sameFamilyReferenceCombinations")
                    .is_none()
            );
            if kind != "dimension" {
                let args =
                    direct_register_args(kind, &["--type", "reference", "--reference", fixture.id]);
                json_output(&root, locale, &args, None, false);
            }
        }
        let args = direct_register_args(
            "dimension",
            &["--type", "reference", "--reference", fixture.id],
        );
        let plan = json_output(&root, locale, &args, None, true);
        let fragment = plan["result"]["changes"][0]["replacement"]
            .as_str()
            .unwrap();
        for marker in [
            "<v8:Type>cfg:ChartOfAccountsRef.Accounts</v8:Type>",
            "<FillChecking>DontCheck</FillChecking>",
            "<Indexing>DontIndex</Indexing>",
        ] {
            assert!(fragment.contains(marker), "{fragment}");
        }
        assert!(
            fragment.contains("FillValue")
                && fragment.contains("nil=\"true\"")
                && !fragment.contains("TypeSet")
        );
        assert_eq!(
            plan["result"]["prepared"]["referenceSnapshots"]
                .as_object()
                .unwrap()
                .len(),
            1
        );
        assert!(plan["result"]["prepared"]["referenceSnapshots"][fixture.id].is_string());
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        reject_native_chart_ref_targets(&root, locale, &owner, &before, &fixture, &plan, &args);
        reject_recorder_chart_owner_profiles(&root, locale, &owner, &before, &plan, &args);
        for target in ["catalog:Goods", fixture.id] {
            let mut req =
                json!({"schemaVersion":1,"request":plan["result"]["prepared"]["request"].clone()});
            req["request"]["types"]
                .as_array_mut()
                .unwrap()
                .push(json!({"kind":"reference","object":target}));
            json_output(&root, locale, &preview, Some(&req), false);
            assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        }
        json_output(&root, locale, &apply, Some(&plan), true);
        assert!(fs::read_to_string(&owner).unwrap().contains(fragment));
        assert_eq!(fs::read_to_string(&fixture.target).unwrap(), fixture.xml);
    }
}

fn reject_recorder_chart_owner_profiles(
    root: &TestDir,
    locale: &str,
    owner: &std::path::Path,
    before: &str,
    plan: &Value,
    args: &[&str],
) {
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    let (period, other) = if before.contains(">Nonperiodical<") {
        ("Nonperiodical", "RecorderPosition")
    } else {
        ("RecorderPosition", "Nonperiodical")
    };
    let other_profile = before.replace(&format!(">{period}<"), &format!(">{other}<"));
    for changed in [
        before.replace("MainFilterOnPeriod>false", "MainFilterOnPeriod>true"),
        before.replace(
            "EnableTotalsSliceFirst>false",
            "EnableTotalsSliceFirst>true",
        ),
        before.replace("EnableTotalsSliceLast>false", "EnableTotalsSliceLast>true"),
        before.replace("<MainFilterOnPeriod>false</MainFilterOnPeriod>", ""),
        before.replace(&format!(">{period}<"), ">Day<"),
        other_profile.clone(),
        before.replace(
            "</InformationRegister>",
            "<ObjectBelonging>Adopted</ObjectBelonging></InformationRegister>",
        ),
    ] {
        fs::write(owner, &changed).unwrap();
        let other_admitted = changed == other_profile
            && args.contains(&"dimension")
            && args.contains(&"chart-of-accounts:Accounts");
        json_output(root, locale, args, None, other_admitted);
        json_output(root, locale, &apply, Some(plan), false);
        assert_eq!(fs::read_to_string(owner).unwrap(), changed);
    }
    fs::write(owner, before).unwrap();
}

#[test]
fn xml_220_recorder_document_resources_exact_bounds_and_stale_targets() {
    let root = fixture();
    let refs = declare_reference_members(&root, 72);
    let docs: Vec<_> = refs
        .iter()
        .filter(|(_, id, _)| id.starts_with("document:"))
        .collect();
    let types: Vec<_> = docs
        .iter()
        .map(|(_, id, _)| json!({"kind":"reference","object":id}))
        .collect();
    let owner = declare_codes_register(&root, DIRECT_RESOURCE_DIMENSION);
    let original = fs::read_to_string(&owner).unwrap();
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    for period in ["RecorderPosition", "Nonperiodical", "Second"] {
        let before = periodic_attribute_xml(&original, "RecorderSubordinate", period, [false; 3]);
        fs::write(&owner, &before).unwrap();
        let schema = json_output(&root, "en", DIRECT_RESOURCE_SCHEMA, None, true);
        let groups = schema["result"]["capabilities"]["sameFamilyReferenceCombinations"].as_array();
        if period == "RecorderPosition" {
            assert_eq!(groups.unwrap().len(), 1);
            assert_eq!(groups.unwrap()[0]["kind"], "Document");
            assert_eq!(groups.unwrap()[0]["maxMembers"], 35);
        } else {
            assert!(groups.is_none_or(Vec::is_empty));
        }
        let mut req = json!({"schemaVersion":1,"request":{"owner":"information-register:Codes","snapshot":schema["result"]["snapshot"],"kind":"resource","name":"DocumentResource","types":[]}});
        let sizes: &[usize] = if period == "RecorderPosition" {
            &[1, 2, 4, 8, 16, 35]
        } else {
            &[1]
        };
        for &size in sizes {
            req["request"]["types"] = json!(types[..size]);
            let plan = json_output(&root, "en", &preview, Some(&req), true);
            let fragment = plan["result"]["changes"][0]["replacement"]
                .as_str()
                .unwrap();
            assert_eq!(fragment.matches("<v8:Type>").count(), size);
            assert!(
                fragment.contains("<FillValue xsi:nil=\"true\"/>")
                    && fragment.contains("<FillChecking>DontCheck</FillChecking>")
                    && fragment.contains("<Indexing>DontIndex</Indexing>")
                    && !fragment.contains("TypeSet")
            );
            assert_eq!(
                plan["result"]["prepared"]["referenceSnapshots"]
                    .as_object()
                    .unwrap()
                    .len(),
                size
            );
            let last = &docs[size - 1].2;
            let xml = fs::read_to_string(last).unwrap();
            fs::write(last, format!("{xml}<!-- stale -->")).unwrap();
            json_output(&root, "en", &apply, Some(&plan), false);
            fs::write(
                last,
                xml.replace(
                    "</Document>",
                    "<ObjectBelonging>Adopted</ObjectBelonging></Document>",
                ),
            )
            .unwrap();
            json_output(&root, "en", &preview, Some(&req), false);
            json_output(&root, "en", &apply, Some(&plan), false);
            assert_eq!(fs::read_to_string(&owner).unwrap(), before);
            fs::write(last, xml).unwrap();
            json_output(&root, "en", &apply, Some(&plan), true);
            assert!(fs::read_to_string(&owner).unwrap().contains(fragment));
            fs::write(&owner, &before).unwrap();
        }
        for invalid in [
            json!(types[..if period == "RecorderPosition" { 36 } else { 2 }]),
            json!([types[0], types[0]]),
            json!([types[0],{"kind":"reference","object":"catalog:Goods"}]),
        ] {
            req["request"]["types"] = invalid;
            json_output(&root, "en", &preview, Some(&req), false);
        }
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        req["request"]["types"] = json!([types[0]]);
        reject_document_resource_owner_profiles(&root, &owner, &before, &mut req, &preview);
    }
}

fn reject_document_resource_owner_profiles(
    root: &TestDir,
    owner: &std::path::Path,
    before: &str,
    req: &mut Value,
    preview: &[&str],
) {
    for changed in [
        before.replace("MainFilterOnPeriod>false", "MainFilterOnPeriod>true"),
        before.replace(
            "EnableTotalsSliceFirst>false",
            "EnableTotalsSliceFirst>true",
        ),
        before.replace("EnableTotalsSliceLast>false", "EnableTotalsSliceLast>true"),
        before.replace(
            "</InformationRegister>",
            "<ObjectBelonging>Adopted</ObjectBelonging></InformationRegister>",
        ),
    ] {
        fs::write(owner, &changed).unwrap();
        let schema = json_output(root, "en", DIRECT_RESOURCE_SCHEMA, None, true);
        req["request"]["snapshot"] = schema["result"]["snapshot"].clone();
        json_output(root, "en", preview, Some(req), false);
        assert_eq!(fs::read_to_string(owner).unwrap(), changed);
    }
}

#[test]
fn xml_220_recorder_position_account_resources_exact_shapes() {
    let root = fixture();
    declare_reference_members(&root, 4);
    declare_enum(&root);
    declare_exchange_account_types(&root);
    let chart = native_chart_ref_fixture(
        root.0.join("src/ChartsOfAccounts/Accounts.xml"),
        "ChartOfAccounts",
        "Accounts",
        "chart-of-accounts:Accounts",
    );
    let chart_xml = chart.xml.replace("2.22", "2.20");
    fs::write(&chart.target, &chart_xml).unwrap();
    let owner = declare_codes_register(&root, DIRECT_RESOURCE_DIMENSION);
    let before = periodic_attribute_xml(
        &fs::read_to_string(&owner).unwrap(),
        "RecorderSubordinate",
        "RecorderPosition",
        [false; 3],
    );
    fs::write(&owner, &before).unwrap();
    let query = [
        "create-schema",
        "--owner",
        "information-register:Codes",
        "--kind",
        "resource",
    ];
    let schema = json_output(&root, "en", &query, None, true);
    let groups = schema["result"]["capabilities"]["mixedReferenceCombinations"]
        .as_array()
        .unwrap();
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0]["kinds"], json!(["Catalog", "Enum"]));
    assert_eq!(groups[0]["maxMembers"], 3);
    assert_eq!(
        groups[1],
        json!({"kinds":["Catalog","ChartOfAccounts"],"minMembers":2,"maxMembers":2,"caption":{"ru-RU":"Справочники и планы счетов","en-US":"Catalogs and charts of accounts"}})
    );
    let reference = |id: &str| json!({"kind":"reference","object":id});
    let chart_type = reference(chart.id);
    let catalog = reference("catalog:Goods");
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    let mut req = json!({"schemaVersion":1,"request":{"owner":"information-register:Codes","snapshot":schema["result"]["snapshot"],"kind":"resource","name":"ChartResource","types":[]}});
    for types in [
        json!([chart_type]),
        json!([catalog, chart_type]),
        json!([chart_type, catalog]),
    ] {
        req["request"]["types"] = types;
        let plan = json_output(&root, "en", &preview, Some(&req), true);
        let fragment = plan["result"]["changes"][0]["replacement"]
            .as_str()
            .unwrap();
        assert!(
            fragment.contains("<v8:Type>cfg:ChartOfAccountsRef.Accounts</v8:Type>")
                && fragment.contains("<FillValue xsi:nil=\"true\"/>")
                && fragment.contains("<FillChecking>DontCheck</FillChecking>")
                && fragment.contains("<Indexing>DontIndex</Indexing>")
                && !fragment.contains("TypeSet")
        );
        assert_eq!(
            plan["result"]["prepared"]["referenceSnapshots"]
                .as_object()
                .unwrap()
                .len(),
            req["request"]["types"].as_array().unwrap().len()
        );
        for changed in [
            format!("{chart_xml}<!-- stale -->"),
            chart_xml.replace("category=\"Ref\"", "category=\"Object\""),
            chart_xml.replace(
                "</ChartOfAccounts>",
                "<ObjectBelonging>Adopted</ObjectBelonging></ChartOfAccounts>",
            ),
        ] {
            fs::write(&chart.target, &changed).unwrap();
            json_output(&root, "en", &apply, Some(&plan), false);
            assert_eq!(fs::read_to_string(&owner).unwrap(), before);
            if !changed.ends_with("<!-- stale -->") {
                json_output(&root, "en", &preview, Some(&req), false);
            }
        }
        fs::write(&chart.target, &chart_xml).unwrap();
        json_output(&root, "en", &apply, Some(&plan), true);
        assert!(fs::read_to_string(&owner).unwrap().contains(fragment));
        fs::write(&owner, &before).unwrap();
    }
    reject_recorder_position_account_resource_shapes(&root, &owner, &before, &req, chart.id);
}

fn reject_recorder_position_account_resource_shapes(
    root: &TestDir,
    owner: &std::path::Path,
    before: &str,
    request: &Value,
    chart_id: &str,
) {
    let reference = |id: &str| json!({"kind":"reference","object":id});
    let chart = reference(chart_id);
    let catalog = reference("catalog:Goods");
    let enumeration = reference("enum:Status");
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let mut req = request.clone();
    for types in [
        json!([catalog, chart, reference("catalog:Member00")]),
        json!([chart, enumeration]),
        json!([catalog, chart, enumeration]),
        json!([chart, chart]),
        json!([chart, reference("document:Sale")]),
        json!([chart,{"kind":"number","digits":15,"fractionDigits":2,"nonNegative":false}]),
    ] {
        req["request"]["types"] = types;
        json_output(root, "en", &preview, Some(&req), false);
        assert_eq!(fs::read_to_string(owner).unwrap(), before);
    }
    req["request"]["types"] = json!([chart]);
    for changed in [
        before.replace(">RecorderPosition<", ">Nonperiodical<"),
        before.replace(">RecorderPosition<", ">Day<"),
        before.replace(">RecorderPosition<", ">Month<"),
        before.replace(">RecorderPosition<", ">Second<"),
        before.replace("MainFilterOnPeriod>false", "MainFilterOnPeriod>true"),
        before.replace(
            "EnableTotalsSliceFirst>false",
            "EnableTotalsSliceFirst>true",
        ),
        before.replace("EnableTotalsSliceLast>false", "EnableTotalsSliceLast>true"),
        before.replace(
            "</InformationRegister>",
            "<ObjectBelonging>Adopted</ObjectBelonging></InformationRegister>",
        ),
    ] {
        fs::write(owner, &changed).unwrap();
        let schema = json_output(
            root,
            "en",
            &[
                "create-schema",
                "--owner",
                "information-register:Codes",
                "--kind",
                "resource",
            ],
            None,
            true,
        );
        assert!(
            schema["result"]["references"]
                .as_array()
                .unwrap()
                .iter()
                .all(|r| r["object"] != chart_id)
        );
        req["request"]["snapshot"] = schema["result"]["snapshot"].clone();
        json_output(root, "en", &preview, Some(&req), false);
        assert_eq!(fs::read_to_string(owner).unwrap(), changed);
    }
}

#[test]
fn xml_220_recorder_catalog_enum_resources_exact_shapes() {
    let root = fixture();
    declare_reference_members(&root, 4);
    declare_enum(&root);
    let last = declare_properties_reference(&root, "Enum", "Enums");
    let owner = declare_codes_register(&root, DIRECT_RESOURCE_DIMENSION);
    let original = fs::read_to_string(&owner).unwrap();
    let query = [
        "create-schema",
        "--owner",
        "information-register:Codes",
        "--kind",
        "resource",
    ];
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    let rf = |id: &str| json!({"kind":"reference","object":id});
    for period in ["Nonperiodical", "RecorderPosition"] {
        let before = periodic_attribute_xml(&original, "RecorderSubordinate", period, [false; 3]);
        fs::write(&owner, &before).unwrap();
        let schema = json_output(&root, "en", &query, None, true);
        let groups = schema["result"]["capabilities"]["mixedReferenceCombinations"]
            .as_array()
            .unwrap();
        assert_eq!(
            groups.len(),
            if period == "RecorderPosition" { 2 } else { 1 }
        );
        assert_eq!(groups[0]["kinds"], json!(["Catalog", "Enum"]));
        assert_eq!(groups[0]["maxMembers"], 3);
        assert_eq!(
            groups[0]["caption"],
            json!({"ru-RU":"Справочники и перечисления","en-US":"Catalogs and enums"})
        );
        assert_eq!(
            schema["result"]["capabilities"]
                .get("referenceNumberCombination")
                .is_some(),
            period == "RecorderPosition"
        );
        let mut req = json!({"schemaVersion":1,"request":{"owner":"information-register:Codes","snapshot":schema["result"]["snapshot"],"kind":"resource","name":"Mixed","types":[]}});
        for types in [
            json!([rf("catalog:Goods"), rf("enum:Properties")]),
            json!([
                rf("catalog:Goods"),
                rf("catalog:Member00"),
                rf("enum:Properties")
            ]),
            json!([
                rf("enum:Properties"),
                rf("enum:Status"),
                rf("catalog:Goods")
            ]),
        ] {
            req["request"]["types"] = types.clone();
            let plan = json_output(&root, "en", &preview, Some(&req), true);
            let prepared = &plan["result"]["prepared"];
            assert_eq!(prepared["request"]["types"], types);
            assert_eq!(
                prepared["referenceSnapshots"].as_object().unwrap().len(),
                types.as_array().unwrap().len()
            );
            let fragment = plan["result"]["changes"][0]["replacement"]
                .as_str()
                .unwrap();
            assert!(
                fragment.contains("<FillChecking>DontCheck</FillChecking>")
                    && fragment.contains("<Indexing>DontIndex</Indexing>")
                    && !fragment.contains("TypeSet")
            );
            let target = fs::read_to_string(&last).unwrap();
            fs::write(&last, format!("{target}<!-- stale -->")).unwrap();
            json_output(&root, "en", &apply, Some(&plan), false);
            assert_eq!(fs::read_to_string(&owner).unwrap(), before);
            fs::write(&last, target).unwrap();
            json_output(&root, "en", &apply, Some(&plan), true);
            assert!(fs::read_to_string(&owner).unwrap().contains(fragment));
            fs::write(&owner, &before).unwrap();
        }
        reject_recorder_catalog_enum_shapes(&root, &owner, &before, &req);
    }
}

fn reject_recorder_catalog_enum_shapes(
    root: &TestDir,
    owner: &std::path::Path,
    before: &str,
    request: &Value,
) {
    let rf = |id: &str| json!({"kind":"reference","object":id});
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let mut req = request.clone();
    for types in [
        json!([rf("catalog:Goods"), rf("catalog:Member00")]),
        json!([rf("enum:Properties"), rf("enum:Status")]),
        json!([
            rf("catalog:Goods"),
            rf("enum:Properties"),
            rf("catalog:Member00"),
            rf("enum:Status")
        ]),
        json!([
            rf("catalog:Goods"),
            rf("enum:Properties"),
            rf("catalog:Goods")
        ]),
        json!([rf("document:Sale"), rf("enum:Properties")]),
    ] {
        req["request"]["types"] = types;
        json_output(root, "en", &preview, Some(&req), false);
        assert_eq!(fs::read_to_string(owner).unwrap(), before);
    }
    req["request"]["types"] = json!([rf("catalog:Goods"), rf("enum:Properties")]);
    for changed in [
        before.replace("EnableTotalsSliceLast>false", "EnableTotalsSliceLast>true"),
        before.replace("MainFilterOnPeriod>false", "MainFilterOnPeriod>true"),
        before
            .replace(">Nonperiodical<", ">Day<")
            .replace(">RecorderPosition<", ">Day<"),
        before.replace(
            "</InformationRegister>",
            "<ObjectBelonging>Adopted</ObjectBelonging></InformationRegister>",
        ),
    ] {
        fs::write(owner, &changed).unwrap();
        let schema = json_output(
            root,
            "en",
            &[
                "create-schema",
                "--owner",
                "information-register:Codes",
                "--kind",
                "resource",
            ],
            None,
            true,
        );
        assert!(
            schema["result"]["capabilities"]
                .get("mixedReferenceCombinations")
                .is_none()
        );
        req["request"]["snapshot"] = schema["result"]["snapshot"].clone();
        json_output(root, "en", &preview, Some(&req), false);
        assert_eq!(fs::read_to_string(owner).unwrap(), changed);
    }
    fs::write(owner, before).unwrap();
}

#[test]
fn xml_222_recorder_position_catalog_number_resource_exact_bounds() {
    recorder_position_catalog_number_resource_exact_bounds("2.22");
}

#[test]
fn xml_220_recorder_position_catalog_number_resource_exact_bounds() {
    recorder_position_catalog_number_resource_exact_bounds("2.20");
}

#[test]
fn xml_220_recorder_position_catalog_number_requires_main_configuration() {
    let (root, owner) = recorder_position_catalog_number_fixture("2.20");
    let before = fs::read_to_string(&owner).unwrap();
    let query = [
        "create-schema",
        "--owner",
        "information-register:Codes",
        "--kind",
        "resource",
    ];
    let schema = json_output(&root, "en", &query, None, true);
    let request = json!({"schemaVersion":1,"request":{"owner":"information-register:Codes","snapshot":schema["result"]["snapshot"],"kind":"resource","name":"MixedNumber","types":[{"kind":"reference","object":"catalog:Goods"},{"kind":"number","digits":15,"fractionDigits":5,"nonNegative":false}]}});
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    let plan = json_output(&root, "en", &preview, Some(&request), true);
    let manifest = root.0.join("eska.toml");
    let config = root.0.join("src/Configuration.xml");
    let original = fs::read_to_string(&config).unwrap();
    for (file, invalid) in [
        (&manifest, "[project]\ntype='extension'\n".to_owned()),
        (
            &config,
            original.replace(
                "</Properties>",
                "<ExtendedConfigurationObject/></Properties>",
            ),
        ),
        (&config, original.replace("2.20", "2.22")),
    ] {
        let old = fs::read_to_string(file).unwrap();
        fs::write(file, invalid).unwrap();
        let schema = json_output(&root, "en", &query, None, file != &manifest);
        if file == &manifest {
            assert_eq!(schema["error"]["kind"], "source_invalid");
        } else {
            assert!(
                schema["result"]["capabilities"]
                    .get("referenceNumberCombination")
                    .is_none()
            );
        }
        json_output(&root, "en", &preview, Some(&request), false);
        json_output(&root, "en", &apply, Some(&plan), false);
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
        fs::write(file, old).unwrap();
    }
    let all = json_output(
        &root,
        "en",
        &[
            "create-schema",
            "--owner",
            "information-register:Codes",
            "--all-kinds",
        ],
        None,
        true,
    );
    for option in all["result"]["kindOptions"].as_array().unwrap() {
        let set = &all["result"]["typeSets"]
            [usize::try_from(option["typeSet"].as_u64().unwrap()).unwrap()];
        assert_eq!(
            set["capabilities"]
                .get("referenceNumberCombination")
                .is_some(),
            option["value"] == "resource"
        );
    }
}

fn recorder_position_catalog_number_fixture(version: &str) -> (TestDir, std::path::PathBuf) {
    let (root, owner, enum_target) =
        native_register_fixture_222("RecorderSubordinate", "RecorderPosition", false);
    if version == "2.20" {
        for path in [
            root.0.join("src/Configuration.xml"),
            root.0.join("src/Catalogs/Goods.xml"),
            root.0.join("src/Documents/Sale.xml"),
            enum_target,
            owner.clone(),
        ] {
            fs::write(
                &path,
                fs::read_to_string(&path).unwrap().replace("2.22", "2.20"),
            )
            .unwrap();
        }
    }
    (root, owner)
}

fn recorder_position_catalog_number_resource_exact_bounds(version: &str) {
    let (root, owner) = recorder_position_catalog_number_fixture(version);
    let before = fs::read_to_string(&owner).unwrap();
    let schema = json_output(
        &root,
        "en",
        &[
            "create-schema",
            "--owner",
            "information-register:Codes",
            "--kind",
            "resource",
        ],
        None,
        true,
    );
    let capability = &schema["result"]["capabilities"]["referenceNumberCombination"];
    assert_eq!(capability["kinds"], json!(["Catalog"]));
    assert_eq!(capability["minDigits"], 1);
    assert_eq!(capability["maxDigits"], 38);
    assert_eq!(capability["allowedSigns"], json!([false, true]));
    assert_eq!(
        capability["default"],
        json!({"digits":15,"fractionDigits":5,"nonNegative":false})
    );
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    for (digits, fraction) in [(15, 5), (1, 0), (38, 0), (38, 38)] {
        for sign in [false, true] {
            let reference = json!({"kind":"reference","object":"catalog:Goods"});
            let number = json!({"kind":"number","digits":digits,"fractionDigits":fraction,"nonNegative":sign});
            let types = if sign {
                json!([number, reference])
            } else {
                json!([reference, number])
            };
            let request = json!({"schemaVersion":1,"request":{"owner":"information-register:Codes","snapshot":schema["result"]["snapshot"],"kind":"resource","name":"MixedNumber","types":types}});
            let plan = json_output(&root, "en", &preview, Some(&request), true);
            assert_eq!(plan["result"]["prepared"]["request"]["types"], types);
            let snapshots = plan["result"]["prepared"]["referenceSnapshots"]
                .as_object()
                .unwrap();
            assert_eq!(snapshots.len(), 1);
            assert!(snapshots.contains_key("catalog:Goods"));
            let fragment = plan["result"]["changes"][0]["replacement"]
                .as_str()
                .unwrap();
            assert_eq!(
                fragment.find("xs:decimal").unwrap()
                    < fragment.find("cfg:CatalogRef.Goods").unwrap(),
                sign
            );
            assert!(
                fragment.contains(&format!("<v8:Digits>{digits}</v8:Digits>"))
                    && fragment.contains(&format!(
                        "<v8:FractionDigits>{fraction}</v8:FractionDigits>"
                    ))
                    && fragment.contains(if sign {
                        "<v8:AllowedSign>Nonnegative</v8:AllowedSign>"
                    } else {
                        "<v8:AllowedSign>Any</v8:AllowedSign>"
                    })
                    && fragment.contains("<FillChecking>DontCheck</FillChecking>")
                    && fragment.contains("<Indexing>DontIndex</Indexing>")
                    && !fragment.contains("TypeSet")
            );
            assert_eq!(fs::read_to_string(&owner).unwrap(), before);
            if digits == 1 {
                let target = root.0.join("src/Catalogs/Goods.xml");
                let old = fs::read_to_string(&target).unwrap();
                fs::write(&target, format!("{old}<!-- stale -->")).unwrap();
                json_output(&root, "en", &apply, Some(&plan), false);
                assert_eq!(fs::read_to_string(&owner).unwrap(), before);
                fs::write(target, old).unwrap();
            }
            json_output(&root, "en", &apply, Some(&plan), true);
            assert!(fs::read_to_string(&owner).unwrap().contains(fragment));
            fs::write(&owner, &before).unwrap();
        }
    }
    reject_recorder_position_catalog_number_shapes(&root, &owner, &before, &schema);
}

fn reject_recorder_position_catalog_number_shapes(
    root: &TestDir,
    owner: &std::path::Path,
    before: &str,
    schema: &Value,
) {
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let reference = |id: &str| json!({"kind":"reference","object":id});
    let number = |digits, fraction| json!({"kind":"number","digits":digits,"fractionDigits":fraction,"nonNegative":false});
    let mut request = json!({"schemaVersion":1,"request":{"owner":"information-register:Codes","snapshot":schema["result"]["snapshot"],"kind":"resource","name":"MixedNumber","types":[]}});
    for invalid in [
        json!([reference("catalog:Goods"), number(0, 0)]),
        json!([reference("catalog:Goods"), number(39, 0)]),
        json!([reference("catalog:Goods"), number(15, 16)]),
        json!([reference("enum:Status"), number(15, 5)]),
        json!([reference("document:Sale"), number(15, 5)]),
        json!([
            reference("catalog:Goods"),
            number(15, 5),
            json!({"kind":"boolean"})
        ]),
    ] {
        request["request"]["types"] = invalid;
        json_output(root, "en", &preview, Some(&request), false);
        assert_eq!(fs::read_to_string(owner).unwrap(), before);
    }
    request["request"]["types"] = json!([reference("catalog:Goods"), number(15, 5)]);
    for kind in ["attribute", "dimension"] {
        request["request"]["kind"] = json!(kind);
        let schema = json_output(
            root,
            "en",
            &[
                "create-schema",
                "--owner",
                "information-register:Codes",
                "--kind",
                kind,
            ],
            None,
            true,
        );
        assert!(
            schema["result"]["capabilities"]
                .get("referenceNumberCombination")
                .is_none()
        );
        json_output(root, "en", &preview, Some(&request), false);
    }
    request["request"]["kind"] = json!("resource");
    for changed in [
        before.replace(">RecorderPosition<", ">Nonperiodical<"),
        before.replace(">RecorderPosition<", ">Month<"),
        before.replace("EnableTotalsSliceLast>false", "EnableTotalsSliceLast>true"),
    ] {
        fs::write(owner, &changed).unwrap();
        let schema = json_output(
            root,
            "en",
            &[
                "create-schema",
                "--owner",
                "information-register:Codes",
                "--kind",
                "resource",
            ],
            None,
            true,
        );
        assert!(
            schema["result"]["capabilities"]
                .get("referenceNumberCombination")
                .is_none()
        );
        request["request"]["snapshot"] = schema["result"]["snapshot"].clone();
        json_output(root, "en", &preview, Some(&request), false);
        assert_eq!(fs::read_to_string(owner).unwrap(), changed);
    }
    fs::write(owner, before).unwrap();
}

#[test]
fn xml_222_recorder_position_chart_fields_exact_and_stale() {
    let (root, owner, _) =
        native_register_fixture_222("RecorderSubordinate", "RecorderPosition", false);
    let accounts = native_chart_ref_fixture(
        root.0.join("src/ChartsOfAccounts/Accounts.xml"),
        "ChartOfAccounts",
        "Accounts",
        "chart-of-accounts:Accounts",
    );
    let target = declare_properties_reference(
        &root,
        "ChartOfCharacteristicTypes",
        "ChartsOfCharacteristicTypes",
    );
    let mut characteristics = native_chart_ref_fixture(
        target,
        "ChartOfCharacteristicTypes",
        "Properties",
        "chart-of-characteristic-types:Properties",
    );
    characteristics.xml = characteristics
        .xml
        .replace("000000000021", "000000000031")
        .replace("000000000022", "000000000032");
    fs::write(&characteristics.target, &characteristics.xml).unwrap();
    let before = fs::read_to_string(&owner).unwrap();
    for kind in ["dimension", "resource", "attribute"] {
        let (fixture, opposite) = if kind == "attribute" {
            (&characteristics, &accounts)
        } else {
            (&accounts, &characteristics)
        };
        for locale in ["ru", "en"] {
            fs::write(&owner, &before).unwrap();
            check_recorder_position_chart_field(&root, &owner, kind, locale, fixture, opposite);
        }
    }
}

fn check_recorder_position_chart_field(
    root: &TestDir,
    owner: &std::path::Path,
    kind: &str,
    locale: &str,
    fixture: &NativeChartRefFixture,
    opposite: &NativeChartRefFixture,
) {
    let before = fs::read_to_string(owner).unwrap();
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let schema = json_output(
        root,
        locale,
        &[
            "create-schema",
            "--owner",
            "information-register:Codes",
            "--kind",
            kind,
        ],
        None,
        true,
    );
    let refs = schema["result"]["references"].as_array().unwrap();
    assert!(refs.iter().any(|r| r["object"] == fixture.id));
    assert!(!refs.iter().any(|r| r["object"] == opposite.id));
    assert!(
        schema["result"]["capabilities"]
            .get("sameFamilyReferenceCombinations")
            .is_none()
    );
    let bad = direct_register_args(kind, &["--type", "reference", "--reference", opposite.id]);
    json_output(root, locale, &bad, None, false);
    let args = direct_register_args(kind, &["--type", "reference", "--reference", fixture.id]);
    let plan = json_output(root, locale, &args, None, true);
    let fragment = plan["result"]["changes"][0]["replacement"]
        .as_str()
        .unwrap();
    let marker = format!("<v8:Type>cfg:{}Ref.{}</v8:Type>", fixture.tag, fixture.name);
    assert!(fragment.contains(&marker));
    assert!(
        fragment.contains("<FillChecking>DontCheck</FillChecking>")
            && fragment.contains("<Indexing>DontIndex</Indexing>")
            && !fragment.contains("TypeSet")
    );
    assert_eq!(
        plan["result"]["prepared"]["referenceSnapshots"]
            .as_object()
            .unwrap()
            .len(),
        1
    );
    assert!(plan["result"]["prepared"]["referenceSnapshots"][fixture.id].is_string());
    assert_eq!(fs::read_to_string(owner).unwrap(), before);
    reject_native_chart_ref_targets(root, locale, owner, &before, fixture, &plan, &args);
    reject_recorder_chart_owner_profiles(root, locale, owner, &before, &plan, &args);
    for target in ["catalog:Goods", fixture.id, opposite.id] {
        let mut req =
            json!({"schemaVersion":1,"request":plan["result"]["prepared"]["request"].clone()});
        req["request"]["types"]
            .as_array_mut()
            .unwrap()
            .push(json!({"kind":"reference","object":target}));
        json_output(root, locale, &preview, Some(&req), false);
        assert_eq!(fs::read_to_string(owner).unwrap(), before);
    }
    json_output(root, locale, &apply, Some(&plan), true);
    assert!(fs::read_to_string(owner).unwrap().contains(fragment));
    assert_eq!(fs::read_to_string(&fixture.target).unwrap(), fixture.xml);
    assert_eq!(fs::read_to_string(&opposite.target).unwrap(), opposite.xml);
}

#[test]
fn xml_222_independent_month_chart_resource_exact_and_stale() {
    let (root, owner, _) = native_register_fixture_222("Independent", "Month", true);
    let fixture = native_chart_ref_fixture(
        root.0.join("src/ChartsOfAccounts/Accounts.xml"),
        "ChartOfAccounts",
        "Accounts",
        "chart-of-accounts:Accounts",
    );
    let before = fs::read_to_string(&owner).unwrap();
    for locale in ["ru", "en"] {
        fs::write(&owner, &before).unwrap();
        for kind in ["dimension", "attribute", "resource"] {
            let schema = json_output(
                &root,
                locale,
                &[
                    "create-schema",
                    "--owner",
                    "information-register:Codes",
                    "--kind",
                    kind,
                ],
                None,
                true,
            );
            assert_eq!(
                schema["result"]["references"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|r| r["object"] == fixture.id),
                kind == "resource"
            );
            assert!(
                schema["result"]["capabilities"]
                    .get("sameFamilyReferenceCombinations")
                    .is_none()
            );
            if kind != "resource" {
                let args =
                    direct_register_args(kind, &["--type", "reference", "--reference", fixture.id]);
                json_output(&root, locale, &args, None, false);
            }
        }
        check_month_chart_resource(&root, &owner, &fixture, locale);
    }
}

fn check_month_chart_resource(
    root: &TestDir,
    owner: &std::path::Path,
    fixture: &NativeChartRefFixture,
    locale: &str,
) {
    let before = fs::read_to_string(owner).unwrap();
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    let args = direct_register_args(
        "resource",
        &["--type", "reference", "--reference", fixture.id],
    );
    let plan = json_output(root, locale, &args, None, true);
    let fragment = plan["result"]["changes"][0]["replacement"]
        .as_str()
        .unwrap();
    for marker in [
        "<v8:Type>cfg:ChartOfAccountsRef.Accounts</v8:Type>",
        "<FillChecking>DontCheck</FillChecking>",
        "<Indexing>DontIndex</Indexing>",
    ] {
        assert!(fragment.contains(marker), "{fragment}");
    }
    assert!(
        fragment.contains("FillValue")
            && fragment.contains("nil=\"true\"")
            && !fragment.contains("TypeSet")
    );
    assert_eq!(
        plan["result"]["prepared"]["referenceSnapshots"]
            .as_object()
            .unwrap()
            .len(),
        1
    );
    assert!(plan["result"]["prepared"]["referenceSnapshots"][fixture.id].is_string());
    assert_eq!(fs::read_to_string(owner).unwrap(), before);
    reject_native_chart_ref_targets(root, locale, owner, &before, fixture, &plan, &args);
    for changed in [
        before.replace("MainFilterOnPeriod>true", "MainFilterOnPeriod>false"),
        before.replace(
            "EnableTotalsSliceFirst>false",
            "EnableTotalsSliceFirst>true",
        ),
        before.replace("EnableTotalsSliceLast>false", "EnableTotalsSliceLast>true"),
        before.replace("<MainFilterOnPeriod>true</MainFilterOnPeriod>", ""),
        before.replace(">Month<", ">Day<"),
        before.replace(">Month<", ">Quarter<"),
        before.replace(">Independent<", ">RecorderSubordinate<"),
        before.replace(
            "</InformationRegister>",
            "<ObjectBelonging>Adopted</ObjectBelonging></InformationRegister>",
        ),
    ] {
        fs::write(owner, &changed).unwrap();
        json_output(root, locale, &args, None, false);
        json_output(root, locale, &apply, Some(&plan), false);
        assert_eq!(fs::read_to_string(owner).unwrap(), changed);
    }
    fs::write(owner, &before).unwrap();
    for target in ["catalog:Goods", fixture.id] {
        let mut req =
            json!({"schemaVersion":1,"request":plan["result"]["prepared"]["request"].clone()});
        req["request"]["types"]
            .as_array_mut()
            .unwrap()
            .push(json!({"kind":"reference","object":target}));
        json_output(root, locale, &preview, Some(&req), false);
        assert_eq!(fs::read_to_string(owner).unwrap(), before);
    }
    json_output(root, locale, &apply, Some(&plan), true);
    assert!(fs::read_to_string(owner).unwrap().contains(fragment));
    assert_eq!(fs::read_to_string(&fixture.target).unwrap(), fixture.xml);
}

#[test]
fn xml_222_direct_recorder_nonperiodical_references_exact_native_shapes() {
    native_register_references_exact_shapes("RecorderSubordinate", "Nonperiodical", false);
}
#[test]
fn xml_222_direct_recorder_nonperiodical_rejects_other_profiles_and_targets() {
    native_register_rejects_other_profiles_and_targets(
        "RecorderSubordinate",
        "Nonperiodical",
        false,
    );
}
#[test]
fn xml_222_recorder_nonperiodical_resources_offer_only_exact_native_primitives() {
    native_register_resources_offer_only_exact_primitives(
        "RecorderSubordinate",
        "Nonperiodical",
        false,
        50,
    );
}

#[test]
fn xml_222_recorder_nonperiodical_scalar_keys_and_attributes() {
    native_register_scalar_keys_and_attributes("RecorderSubordinate", "Nonperiodical", false);
}

#[test]
fn xml_222_recorder_position_scalar_keys_and_attributes() {
    native_register_scalar_keys_and_attributes("RecorderSubordinate", "RecorderPosition", false);
}

#[test]
fn xml_222_independent_second_filter_off_scalar_keys_and_attributes() {
    native_register_scalar_keys_and_attributes("Independent", "Second", false);
}

#[test]
fn xml_222_independent_second_filter_on_scalar_keys_and_attributes() {
    native_register_scalar_keys_and_attributes("Independent", "Second", true);
}

#[test]
fn xml_222_independent_day_filter_off_scalar_keys_and_attributes() {
    native_register_scalar_keys_and_attributes("Independent", "Day", false);
}

#[test]
fn xml_222_independent_day_filter_on_scalar_keys_and_attributes() {
    native_register_scalar_keys_and_attributes("Independent", "Day", true);
}

#[test]
fn xml_222_independent_month_filter_off_scalar_keys_and_attributes() {
    native_register_scalar_keys_and_attributes("Independent", "Month", false);
}

#[test]
fn xml_222_independent_month_filter_on_scalar_keys_and_attributes() {
    native_register_scalar_keys_and_attributes("Independent", "Month", true);
}

#[test]
fn xml_222_direct_month_filter_off_references_exact_native_shapes() {
    native_register_references_exact_shapes("Independent", "Month", false);
}

#[test]
fn xml_222_direct_month_filter_off_rejects_other_profiles_and_targets() {
    native_register_rejects_other_profiles_and_targets("Independent", "Month", false);
}

#[test]
fn xml_222_month_filter_off_resources_offer_only_exact_native_primitives() {
    native_register_resources_offer_only_exact_primitives("Independent", "Month", false, 20);
}

#[test]
fn xml_222_independent_year_filter_off_scalar_keys_and_attributes() {
    native_register_scalar_keys_and_attributes("Independent", "Year", false);
}

#[test]
fn xml_222_independent_year_filter_on_scalar_keys_and_attributes() {
    native_register_scalar_keys_and_attributes("Independent", "Year", true);
}

#[test]
fn xml_222_direct_year_filter_off_references_exact_native_shapes() {
    native_register_references_exact_shapes("Independent", "Year", false);
}

#[test]
fn xml_222_direct_year_filter_off_rejects_other_profiles_and_targets() {
    native_register_rejects_other_profiles_and_targets("Independent", "Year", false);
}

#[test]
fn xml_222_year_filter_off_resources_offer_only_exact_native_primitives() {
    native_register_resources_offer_only_exact_primitives("Independent", "Year", false, 50);
}

#[test]
fn xml_222_independent_quarter_filter_off_scalar_keys_and_attributes() {
    native_register_scalar_keys_and_attributes("Independent", "Quarter", false);
}

#[test]
fn xml_222_independent_quarter_filter_on_scalar_keys_and_attributes() {
    native_register_scalar_keys_and_attributes("Independent", "Quarter", true);
}

#[test]
fn xml_222_direct_quarter_filter_off_references_exact_native_shapes() {
    native_register_references_exact_shapes("Independent", "Quarter", false);
}

#[test]
fn xml_222_direct_quarter_filter_off_rejects_other_profiles_and_targets() {
    native_register_rejects_other_profiles_and_targets("Independent", "Quarter", false);
}

#[test]
fn xml_222_quarter_filter_off_resources_offer_only_exact_native_primitives() {
    native_register_resources_offer_only_exact_primitives("Independent", "Quarter", false, 50);
}

fn assert_register_scalar_ranges(caps: &Value, kind: &str) {
    let (min, max) = if kind == "dimension" {
        (1, 255)
    } else {
        (0, 1024)
    };
    assert_eq!(caps["limits"]["stringLengthMin"], min);
    assert_eq!(caps["limits"]["stringLengthMax"], max);
    assert_eq!(caps["limits"]["stringFixedLengthMin"], 1);
    assert_eq!(caps["limits"]["stringFixedLengthMax"], 100);
    assert_eq!(caps["limits"]["numberDigitsMin"], 1);
    assert_eq!(caps["limits"]["numberDigitsMax"], 38);
    let defaults = caps["primitiveTypes"].as_array().unwrap();
    assert!(defaults.iter().any(|choice| choice["default"]
        == json!({"kind":"number","digits":10,"fractionDigits":0,"nonNegative":true})));
    assert!(defaults.iter().any(|choice| choice["default"]
        == json!({"kind":"string","length":if kind=="dimension"{50}else{0},"fixed":false})));
}

fn native_register_scalar_keys_and_attributes(mode: &str, period: &str, filter_on_period: bool) {
    let (root, owner, _) = native_register_fixture_222(mode, period, filter_on_period);
    let before = fs::read_to_string(&owner).unwrap();
    let apply = ["add", "--plan", "-", "--no-input", "--format", "json"];
    let preview = [
        "add",
        "--input",
        "-",
        "--dry-run",
        "--no-input",
        "--format",
        "json",
    ];
    for kind in ["dimension", "attribute"] {
        fs::write(&owner, &before).unwrap();
        let schema = json_output(
            &root,
            "ru",
            &[
                "create-schema",
                "--owner",
                "information-register:Codes",
                "--kind",
                kind,
            ],
            None,
            true,
        );
        let caps = &schema["result"]["capabilities"];
        assert_eq!(caps["primitiveTypes"].as_array().unwrap().len(), 4);
        let fractions: Vec<_> = caps["dateFractions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|choice| choice["value"].as_str().unwrap())
            .collect();
        assert_eq!(fractions, ["date", "dateTime", "time"]);
        let mut cases = calendar_resource_cases(50, "<v8:Length>50</v8:Length>");
        cases.extend([
            (
                json!({"kind":"string","length":255,"fixed":false}),
                "<v8:Length>255</v8:Length>",
            ),
            (
                json!({"kind":"string","length":256,"fixed":false}),
                "<v8:Length>256</v8:Length>",
            ),
        ]);
        assert_register_scalar_ranges(caps, kind);
        for (ty, marker) in cases {
            fs::write(&owner, &before).unwrap();
            let admitted = match ty["kind"].as_str() {
                Some("boolean" | "date" | "number") => true,
                Some("string") => {
                    kind != "dimension"
                        || ty["fixed"] == true
                        || (1..=255).contains(&ty["length"].as_u64().unwrap())
                }
                _ => false,
            };
            let input = json!({"schemaVersion":1,"request":{"owner":"information-register:Codes","snapshot":schema["result"]["snapshot"],"kind":kind,"name":"NativePrimitive","types":[ty]}});
            let plan = json_output(&root, "en", &preview, Some(&input), admitted);
            assert_eq!(fs::read_to_string(&owner).unwrap(), before);
            if admitted {
                let fragment = plan["result"]["changes"][0]["replacement"]
                    .as_str()
                    .unwrap();
                assert!(fragment.contains(marker));
                assert!(fragment.contains("<FillChecking>DontCheck</FillChecking>"));
                assert!(fragment.contains("<Indexing>DontIndex</Indexing>"));
                assert_eq!(
                    fragment.contains(r#"<FillValue xsi:nil="true"/>"#),
                    ty["kind"] == "string"
                );
                json_output(&root, "en", &apply, Some(&plan), true);
                assert!(fs::read_to_string(&owner).unwrap().contains(fragment));
            }
        }
        fs::write(&owner, &before).unwrap();
        let mut invalid = calendar_invalid_resource_types();
        invalid.push(json!({"kind":"reference","object":"defined-type:Unknown"}));
        for ty in invalid {
            let input = json!({"schemaVersion":1,"request":{"owner":"information-register:Codes","snapshot":schema["result"]["snapshot"],"kind":kind,"name":"BadPrimitive","types":[ty]}});
            json_output(&root, "en", &preview, Some(&input), false);
        }
        assert_eq!(fs::read_to_string(&owner).unwrap(), before);
    }
}

#[test]
fn xml_222_direct_recorder_month_references_exact_native_shapes() {
    native_register_references_exact_shapes("RecorderSubordinate", "Month", false);
}
#[test]
fn xml_222_direct_recorder_month_rejects_other_profiles_and_targets() {
    native_register_rejects_other_profiles_and_targets("RecorderSubordinate", "Month", false);
}
#[test]
fn xml_222_recorder_month_resources_offer_only_exact_native_primitives() {
    native_register_resources_offer_only_exact_primitives(
        "RecorderSubordinate",
        "Month",
        false,
        20,
    );
}

#[test]
fn xml_222_direct_recorder_day_references_exact_native_shapes() {
    native_register_references_exact_shapes("RecorderSubordinate", "Day", false);
}
#[test]
fn xml_222_direct_recorder_day_rejects_other_profiles_and_targets() {
    native_register_rejects_other_profiles_and_targets("RecorderSubordinate", "Day", false);
}
#[test]
fn xml_222_recorder_day_resources_offer_only_exact_native_primitives() {
    native_register_resources_offer_only_exact_primitives("RecorderSubordinate", "Day", false, 50);
}

#[test]
fn xml_222_direct_quarter_independent_references_exact_native_shapes() {
    native_register_references_exact_shapes("Independent", "Quarter", true);
}
#[test]
fn xml_222_direct_quarter_independent_rejects_other_profiles_and_targets() {
    native_register_rejects_other_profiles_and_targets("Independent", "Quarter", true);
}
#[test]
fn xml_222_quarter_independent_resources_offer_only_exact_native_primitives() {
    native_register_resources_offer_only_exact_primitives("Independent", "Quarter", true, 50);
}

#[test]
fn xml_222_direct_year_independent_references_exact_native_shapes() {
    native_register_references_exact_shapes("Independent", "Year", true);
}
#[test]
fn xml_222_direct_year_independent_rejects_other_profiles_and_targets() {
    native_register_rejects_other_profiles_and_targets("Independent", "Year", true);
}
#[test]
fn xml_222_year_independent_resources_offer_only_exact_native_primitives() {
    native_register_resources_offer_only_exact_primitives("Independent", "Year", true, 50);
}

#[test]
fn xml_222_direct_recorder_second_references_exact_native_shapes() {
    native_register_references_exact_shapes("RecorderSubordinate", "Second", false);
}
#[test]
fn xml_222_direct_recorder_second_rejects_other_profiles_and_targets() {
    native_register_rejects_other_profiles_and_targets("RecorderSubordinate", "Second", false);
}
#[test]
fn xml_222_recorder_second_resources_offer_only_exact_native_primitives() {
    native_register_resources_offer_only_exact_primitives(
        "RecorderSubordinate",
        "Second",
        false,
        50,
    );
}
