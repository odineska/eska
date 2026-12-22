//! Explorer's isolated form projection accepts a JSON string without a workspace.
use serde_json::Value;
use std::{
    io::Write,
    process::{Command, Stdio},
};

fn snapshot(body: &str) -> Option<Value> {
    let xml = format!("\u{feff}<Form xmlns='http://v8.1c.ru/8.3/xcf/logform'>{body}</Form>");
    let mut child = Command::new(env!("CARGO_BIN_EXE_eska-project"))
        .arg("__form-snapshot")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(&serde_json::to_vec(&xml).unwrap())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.stderr, [] as [u8; 0]);
    if output.status.success() {
        Some(serde_json::from_slice(&output.stdout).unwrap())
    } else {
        assert_eq!(output.stdout, [] as [u8; 0]);
        None
    }
}

#[test]
fn opaque_edits_and_mapped_extension_edits_remain_distinguishable() {
    for (before, after) in [
        ("<ChildItems custom='one'/>", "<ChildItems custom='two'/>"),
        (
            "<Attributes><ConditionalAppearance>A</ConditionalAppearance></Attributes>",
            "<Attributes><ConditionalAppearance>B</ConditionalAppearance></Attributes>",
        ),
        ("<!--one-->", "<!--two-->"),
        ("<BaseForm/>", "<BaseForm><Title>base</Title></BaseForm>"),
    ] {
        assert_ne!(
            snapshot(before).unwrap()["unmapped"],
            snapshot(after).unwrap()["unmapped"]
        );
    }
    let old = snapshot("<BaseForm/><ChildItems><Button id='1' name='Old'/></ChildItems>").unwrap();
    let new = snapshot("<BaseForm/><ChildItems><Button id='1' name='New'/></ChildItems>").unwrap();
    assert_eq!(old["unmapped"], new["unmapped"]);
    assert_eq!(old["root"]["children"][0]["name"], "Old");
    assert_eq!(new["root"]["children"][0]["name"], "New");
    assert!(snapshot("<ChildItems><Button id='1'/><Button id='1'/></ChildItems>").is_none());
    assert!(snapshot("<Broken>").is_none());
}

type SideFiles = std::collections::BTreeMap<String, Vec<u8>>;

fn workspace_snapshot(files: &SideFiles) -> Option<Value> {
    contextual_snapshot(
        files,
        "first/src/CommonForms/ProbeCompose/Ext/Form.xml",
        &mut Vec::new(),
    )
}

fn contextual_snapshot(files: &SideFiles, form: &str, reads: &mut Vec<String>) -> Option<Value> {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use std::io::{BufRead, BufReader};
    let mut child = Command::new(env!("CARGO_BIN_EXE_eska-project"))
        .arg("__form-snapshot-context")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    writeln!(stdin, "{}", serde_json::to_string(form).unwrap()).unwrap();
    let mut result = None;
    for line in BufReader::new(child.stdout.take().unwrap()).lines() {
        let message: Value = serde_json::from_str(&line.unwrap()).unwrap();
        if message["type"] == "result" {
            result = Some(message);
        } else {
            assert_eq!(message["type"], "read");
            let path = message["path"].as_str().unwrap();
            assert!(!path.starts_with('/') && !path.contains(".."));
            reads.push(path.to_owned());
            let bytes = files.get(path).map(|value| STANDARD.encode(value));
            writeln!(stdin, "{}", serde_json::to_string(&bytes).unwrap()).unwrap();
        }
    }
    assert_eq!(child.wait().unwrap().success(), result.is_some());
    result
}

const ICON_PATH: &str = "CommonPictures/ProbeIcon/Ext/Picture/Picture.svg";
const WORKSPACE_MANIFEST: &str =
    "[workspace.members.review]\nconfiguration='base'\nextensions=[{path='first'}]\n";

fn source(family: &str, file: &str) -> Vec<u8> {
    std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/forms")
            .join(family)
            .join(file),
    )
    .unwrap()
}

fn find<'a>(node: &'a Value, name: &str) -> Option<&'a Value> {
    if node["name"] == name {
        return Some(node);
    }
    node["children"]
        .as_array()?
        .iter()
        .find_map(|child| find(child, name))
}

fn borrowed_fixture() -> SideFiles {
    let compose = "native-extension-composition";
    let pictures = "native-picture-composition";
    let mut files = SideFiles::from([("eska.toml".into(), WORKSPACE_MANIFEST.as_bytes().into())]);
    for (name, kind, prefix) in [
        ("base", "configuration", "Base"),
        ("first", "extension", "First"),
    ] {
        files.insert(
            format!("{name}/eska.toml"),
            format!("[project]\nname='{name}'\ntype='{kind}'\n").into_bytes(),
        );
        let config = String::from_utf8(source(compose, &format!("{prefix}Configuration.xml")))
            .unwrap()
            .replace(
                "<ChildObjects>",
                "<ChildObjects><CommonPicture>ProbeIcon</CommonPicture>",
            );
        files.insert(format!("{name}/src/Configuration.xml"), config.into_bytes());
        files.insert(
            format!("{name}/src/CommonForms/ProbeCompose.xml"),
            source(compose, &format!("{prefix}Descriptor.xml")),
        );
        let form = source(compose, &format!("{prefix}.xml"));
        let form = if name == "first" {
            String::from_utf8(form).unwrap().replacen(
                "<ChildItems>",
                "<ChildItems><PictureDecoration name='PictureFromExtension' id='1043'><Picture><xr:Ref>CommonPicture.ProbeIcon</xr:Ref></Picture></PictureDecoration>",
                1,
            ).into_bytes()
        } else {
            form
        };
        files.insert(
            format!("{name}/src/CommonForms/ProbeCompose/Ext/Form.xml"),
            form,
        );
        for path in [
            "CommonPictures/ProbeIcon.xml",
            "CommonPictures/ProbeIcon/Ext/Picture.xml",
            ICON_PATH,
        ] {
            files.insert(
                format!("{name}/src/{path}"),
                source(pictures, &format!("{name}/{path}")),
            );
        }
    }
    files.insert(
        "base/src/Languages/Русский.xml".into(),
        source(compose, "Language.xml"),
    );
    files
}

#[test]
fn repository_owned_borrowed_form_uses_each_sides_base_profile_and_extension_resource() {
    let mut files = borrowed_fixture();
    let before = workspace_snapshot(&files).unwrap();
    let base_config = "base/src/Configuration.xml";
    let changed = String::from_utf8(files[base_config].clone())
        .unwrap()
        .replace(
            "InterfaceCompatibilityMode>Taxi",
            "InterfaceCompatibilityMode>Version8_5",
        );
    assert_ne!(changed.as_bytes(), files[base_config]);
    files.insert(base_config.into(), changed.into_bytes());
    files.insert(
        "eska.toml".into(),
        format!("[build]\nplatform_version='8.5.4.2072'\n{WORKSPACE_MANIFEST}").into_bytes(),
    );
    let altered = b"<svg xmlns='http://www.w3.org/2000/svg' width='16' height='16'><rect width='16' height='16' fill='blue'/></svg>";
    files.insert(format!("first/src/{ICON_PATH}"), altered.to_vec());
    let after = workspace_snapshot(&files).unwrap();

    assert_eq!(before["profile"], "taxi-8.3.27");
    assert_eq!(after["profile"], "version-8.5");
    assert_eq!(before["limited"], false);
    assert_eq!(after["limited"], false);
    let old = find(&before["model"]["root"], "PictureFromExtension").unwrap();
    let next = find(&after["model"]["root"], "PictureFromExtension").unwrap();
    assert_eq!(
        old["identity"], next["identity"],
        "same extension identity across sides"
    );
    for (snapshot, node, expected) in [
        (
            &before,
            old,
            source("native-picture-composition", &format!("first/{ICON_PATH}")),
        ),
        (&after, next, altered.to_vec()),
    ] {
        use base64::{Engine as _, engine::general_purpose::STANDARD};
        let asset = node["presentation"]["picture"]["source"].as_str().unwrap();
        let image = snapshot["model"]["assets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|image| image["id"] == asset)
            .unwrap();
        assert_eq!(image["picture"]["data"], STANDARD.encode(expected));
    }
    // A configured alternative, even with a default, is not a substitute for
    // an explicit SCM choice: don't pick the wrong base compared with the editor.
    files.insert("eska.toml".into(), format!("[analysis]\ndefault_application='review'\n{WORKSPACE_MANIFEST}\n[workspace.members.other]\nconfiguration='base'\n").into_bytes());
    assert!(workspace_snapshot(&files).is_none());
}

const ITEM_FORM: &str = "src/Catalogs/Demo/Forms/Item/Ext/Form.xml";

fn descriptor(body: &str) -> Vec<u8> {
    format!(r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" xmlns:v8="http://v8.1c.ru/8.1/data/core" xmlns:cfg="http://v8.1c.ru/8.1/data/enterprise/current-config" version="2.20">{body}</MetaDataObject>"#).into_bytes()
}

fn catalog_form_fixture() -> SideFiles {
    SideFiles::from([
        ("eska.toml".into(), b"[project]\ntype='configuration'\n".to_vec()),
        ("src/Catalogs/Demo.xml".into(), descriptor(r#"<Catalog uuid="demo"><Properties><Name>Demo</Name></Properties><ChildObjects><Form>Item</Form><Attribute uuid="attr"><Properties><Name>RawName</Name><Synonym><v8:item><v8:lang>ru</v8:lang><v8:content>Удобное имя</v8:content></v8:item></Synonym></Properties></Attribute></ChildObjects></Catalog>"#)),
        ("src/Catalogs/Demo/Forms/Item.xml".into(), descriptor(r#"<Form uuid="item"><Properties><Name>Item</Name><FormType>Managed</FormType></Properties></Form>"#)),
        (ITEM_FORM.into(), "<Form xmlns='http://v8.1c.ru/8.3/xcf/logform' xmlns:v8='http://v8.1c.ru/8.1/data/core' xmlns:cfg='http://v8.1c.ru/8.1/data/enterprise/current-config'><AutoCommandBar name='Bar' id='-1'/><ChildItems><InputField name='RawName' id='2'><DataPath>Object.RawName</DataPath></InputField><Button name='Go' id='3'><CommandName>CommonCommand.Explicit</CommandName></Button></ChildItems><Attributes><Attribute name='Object' id='1'><Type><v8:Type>cfg:CatalogObject.Demo</v8:Type></Type><MainAttribute>true</MainAttribute></Attribute></Attributes></Form>".as_bytes().to_vec()),
    ])
}

#[test]
fn large_repository_form_uses_exact_owner_and_explicit_commands_without_enumerating_toolbar_candidates()
 {
    use std::{fmt::Write as _, path::Path};

    let path = ITEM_FORM;
    let mut files = catalog_form_fixture();
    files.extend([
        (String::from("src/CommonCommands/Explicit.xml"), descriptor(r#"<CommonCommand uuid="explicit"><Properties><Name>Explicit</Name><Group>FormCommandBarImportant</Group><CommandParameterType><v8:Type>cfg:CatalogRef.Demo</v8:Type></CommandParameterType></Properties></CommonCommand>"#)),
        ("src/CommonCommands/Implicit0.xml".into(), descriptor(r#"<CommonCommand uuid="implicit"><Properties><Name>Implicit0</Name><Group>FormCommandBarImportant</Group><CommandParameterType><v8:Type>cfg:CatalogRef.Demo</v8:Type></CommandParameterType></Properties></CommonCommand>"#)),
    ]);
    for (count, omitted) in [(1, false), (1000, true)] {
        let mut declarations = String::new();
        for n in 0..count {
            let _ = write!(declarations, "<CommonCommand>Implicit{n}</CommonCommand>");
        }
        files.insert("src/Configuration.xml".into(), descriptor(&format!(
            r#"<Configuration uuid="cfg"><Properties><Name>DemoApp</Name></Properties><ChildObjects><Catalog>Demo</Catalog><CommonCommand>Explicit</CommonCommand>{declarations}</ChildObjects></Configuration>"#
        )));
        let mut reads = Vec::new();
        let reply = contextual_snapshot(&files, path, &mut reads).unwrap();
        assert_eq!(reply["automaticCommandsOmitted"], omitted);
        assert!(reads.iter().any(|file| file == "src/Catalogs/Demo.xml"));
        let commands = reads
            .iter()
            .filter(|file| {
                file.starts_with("src/CommonCommands/")
                    && Path::new(file)
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("xml"))
            })
            .collect::<Vec<_>>();
        assert!(
            commands.iter().any(|file| file.ends_with("Explicit.xml")),
            "{reads:?}"
        );
        assert_eq!(
            commands.iter().any(|file| file.ends_with("Implicit0.xml")),
            !omitted
        );
        assert_eq!(commands.len(), if omitted { 1 } else { 2 }, "{reads:?}");
        let field = find(&reply["model"]["root"], "RawName").unwrap();
        assert!(
            field["presentation"].to_string().contains("Удобное имя"),
            "{field}"
        );
    }

    let catalog = files.get_mut("src/Catalogs/Demo.xml").unwrap();
    *catalog = String::from_utf8(catalog.clone())
        .unwrap()
        .replace("<Form>Item</Form>", "")
        .into_bytes();
    let mut reads = Vec::new();
    assert!(contextual_snapshot(&files, path, &mut reads).is_none());
    assert!(!reads.iter().any(|name| name == path));
}

#[test]
fn undeclared_extension_form_is_excluded_from_base_snapshot() {
    let mut files = borrowed_fixture();
    let path = "base/src/CommonForms/ProbeCompose/Ext/Form.xml";
    let before = contextual_snapshot(&files, path, &mut Vec::new()).unwrap();
    assert!(find(&before["model"]["root"], "PictureFromExtension").is_some());
    let config = "first/src/Configuration.xml";
    let original = String::from_utf8(files[config].clone()).unwrap();
    let changed = original.replace("<CommonForm>ProbeCompose</CommonForm>", "");
    assert_ne!(changed, original);
    files.insert(config.into(), changed.into_bytes());
    let mut reads = Vec::new();
    let after = contextual_snapshot(&files, path, &mut reads).unwrap();
    assert!(find(&after["model"]["root"], "PictureFromExtension").is_none());
    assert!(
        !reads
            .iter()
            .any(|name| name.starts_with("first/src/CommonForms/ProbeCompose"))
    );
    // Physical files cannot restore membership even when that layer is selected.
    assert!(workspace_snapshot(&files).is_none());
}

#[test]
fn ambiguous_common_form_declarations_in_any_scm_layer_reject_context() {
    for layer in ["base", "first"] {
        for selected in ["base", "first"] {
            let mut files = borrowed_fixture();
            let config = format!("{layer}/src/Configuration.xml");
            let original = String::from_utf8(files[&config].clone()).unwrap();
            let declaration = "<CommonForm>ProbeCompose</CommonForm>";
            let changed = original.replace(declaration, &declaration.repeat(2));
            assert_ne!(changed, original);
            files.insert(config, changed.into_bytes());
            let path = format!("{selected}/src/CommonForms/ProbeCompose/Ext/Form.xml");
            assert!(
                contextual_snapshot(&files, &path, &mut Vec::new()).is_none(),
                "ambiguous {layer}, selected {selected}"
            );
        }
    }
}

#[test]
fn ambiguous_declarations_at_each_owner_level_reject_scm_context() {
    let path = ITEM_FORM;
    for (owners, forms, accepted) in [
        ("<Catalog>Demo</Catalog>", "<Form>Item</Form>", true),
        (
            "<Catalog>Demo</Catalog><Catalog>Demo</Catalog>",
            "<Form>Item</Form>",
            false,
        ),
        (
            "<Catalog>Demo</Catalog>",
            "<Form>Item</Form><Form>Item</Form>",
            false,
        ),
        // Diagnostics for another identity must not poison the exact requested chain.
        (
            "<Catalog>Demo</Catalog><Catalog>Other</Catalog><Catalog>Other</Catalog>",
            "<Form>Item</Form><Form>Other</Form><Form>Other</Form>",
            true,
        ),
        ("<Catalog>demo</Catalog>", "<Form>Item</Form>", false),
        ("<Catalog>Demo</Catalog>", "<Form>item</Form>", false),
    ] {
        let files = SideFiles::from([
            (
                "eska.toml".into(),
                b"[project]\ntype='configuration'\n".to_vec(),
            ),
            (
                "src/Configuration.xml".into(),
                descriptor(&format!(
                    r#"<Configuration uuid="cfg"><Properties><Name>App</Name></Properties><ChildObjects>{owners}</ChildObjects></Configuration>"#
                )),
            ),
            (
                "src/Catalogs/Demo.xml".into(),
                descriptor(&format!(
                    r#"<Catalog uuid="demo"><Properties><Name>Demo</Name></Properties><ChildObjects>{forms}</ChildObjects></Catalog>"#
                )),
            ),
            (
                "src/Catalogs/Demo/Forms/Item.xml".into(),
                descriptor(
                    r#"<Form uuid="item"><Properties><Name>Item</Name><FormType>Managed</FormType></Properties></Form>"#,
                ),
            ),
            (
                path.into(),
                b"<Form xmlns='http://v8.1c.ru/8.3/xcf/logform'><ChildItems/></Form>".to_vec(),
            ),
        ]);
        let mut reads = Vec::new();
        assert_eq!(
            contextual_snapshot(&files, path, &mut reads).is_some(),
            accepted,
            "owners: {owners}, forms: {forms}"
        );
        if !accepted {
            assert!(!reads.iter().any(|name| name == path));
        }
    }
}

fn command_budget_fixture(definitions: usize) -> SideFiles {
    use std::fmt::Write as _;

    let mut types = String::new();
    for n in 0..definitions {
        write!(
            types,
            "<v8:TypeSet>cfg:DefinedType.Parameter{n}</v8:TypeSet>"
        )
        .unwrap();
    }
    let mut files = catalog_form_fixture();
    files.extend([
        ("src/Configuration.xml".into(), descriptor(r#"<Configuration uuid="cfg"><Properties><Name>DemoApp</Name></Properties><ChildObjects><Catalog>Demo</Catalog><CommonCommand>Explicit</CommonCommand><CommonCommand>Implicit</CommonCommand><CommandGroup>Actions</CommandGroup></ChildObjects></Configuration>"#)),
        (String::from("src/CommonCommands/Explicit.xml"), descriptor(r#"<CommonCommand uuid="explicit"><Properties><Name>Explicit</Name><Synonym><v8:item><v8:lang>ru</v8:lang><v8:content>Явная команда</v8:content></v8:item></Synonym><Group>FormCommandBarImportant</Group><CommandParameterType><v8:Type>cfg:CatalogRef.Demo</v8:Type></CommandParameterType></Properties></CommonCommand>"#)),
        ("src/CommonCommands/Implicit.xml".into(), descriptor(&format!(r#"<CommonCommand uuid="implicit"><Properties><Name>Implicit</Name><Group>CommandGroup.Actions</Group><CommandParameterType>{types}</CommandParameterType></Properties></CommonCommand>"#))),
        ("src/CommandGroups/Actions.xml".into(), descriptor(r#"<CommandGroup uuid="actions"><Properties><Name>Actions</Name><Category>FormCommandBar</Category></Properties></CommandGroup>"#)),
    ]);
    for n in 0..definitions {
        files.insert(
            format!("src/DefinedTypes/Parameter{n}.xml"),
            descriptor(&format!(r#"<DefinedType uuid="type{n}"><Properties><Name>Parameter{n}</Name><Type><v8:Type>cfg:CatalogRef.Demo</v8:Type></Type></Properties></DefinedType>"#)),
        );
    }
    files
}

#[test]
fn scm_command_budget_counts_groups_and_type_sets_without_losing_explicit_context() {
    use std::path::Path;

    for (definitions, omitted) in [
        (1, false),
        (30, false),
        (31, true),
        (40, true),
        (1024, true),
    ] {
        let mut reads = Vec::new();
        let reply =
            contextual_snapshot(&command_budget_fixture(definitions), ITEM_FORM, &mut reads)
                .unwrap();
        assert_eq!(reply["automaticCommandsOmitted"], omitted, "{definitions}");
        assert_eq!(reply["limited"], omitted, "{definitions}");
        assert_eq!(
            reads
                .iter()
                .filter(|path| path.starts_with("src/DefinedTypes/"))
                .count(),
            definitions.min(30),
            "{definitions}: {reads:?}"
        );
        assert!(reads.len() < 50, "{definitions}: {reads:?}");
        assert!(
            reads
                .iter()
                .any(|path| path == "src/CommonCommands/Explicit.xml")
        );
        assert!(
            reads
                .iter()
                .any(|path| path == "src/CommandGroups/Actions.xml")
        );
        assert!(
            reads.iter().all(|path| {
                Path::new(path).file_name().unwrap() == "eska.toml"
                    || Path::new(path).extension().is_some_and(|ext| ext == "xml")
            }),
            "SCM must only read source descriptors: {reads:?}"
        );
        assert_command_budget_context(&reply, omitted);
    }
}

fn assert_command_budget_context(reply: &Value, omitted: bool) {
    assert_eq!(reply["automaticCommandsOmitted"], omitted);
    assert_eq!(reply["limited"], omitted);
    let root = &reply["model"]["root"];
    let field = find(root, "RawName").unwrap();
    assert!(
        field["presentation"].to_string().contains("Удобное имя"),
        "{field}"
    );
    let button = find(root, "Go").unwrap();
    assert!(
        button["presentation"].to_string().contains("Явная команда"),
        "{button}"
    );
    assert_eq!(
        reply["model"]
            .to_string()
            .contains("common-command:Implicit"),
        !omitted
    );
}

#[test]
fn scm_command_budget_covers_direct_matches_recursive_and_missing_type_sets() {
    for definitions in [40, 1024] {
        for mode in ["mixed", "recursive", "missing"] {
            let mut files = command_budget_fixture(definitions);
            if mode == "mixed" {
                let path = "src/CommonCommands/Implicit.xml";
                let xml = String::from_utf8(files[path].clone()).unwrap().replace(
                    "<CommandParameterType>",
                    "<CommandParameterType><v8:Type>cfg:CatalogRef.Demo</v8:Type>",
                );
                files.insert(path.into(), xml.into_bytes());
            } else if mode == "recursive" {
                files.insert("src/CommonCommands/Implicit.xml".into(), descriptor(
                    r#"<CommonCommand uuid="implicit"><Properties><Name>Implicit</Name><Group>CommandGroup.Actions</Group><CommandParameterType><v8:TypeSet>cfg:DefinedType.Parameter0</v8:TypeSet></CommandParameterType></Properties></CommonCommand>"#
                ));
                for n in 0..definitions - 1 {
                    let next = n + 1;
                    files.insert(format!("src/DefinedTypes/Parameter{n}.xml"), descriptor(&format!(
                        r#"<DefinedType uuid="type{n}"><Properties><Name>Parameter{n}</Name><Type><v8:TypeSet>cfg:DefinedType.Parameter{next}</v8:TypeSet></Type></Properties></DefinedType>"#
                    )));
                }
            } else {
                files.retain(|path, _| !path.starts_with("src/DefinedTypes/"));
            }
            let mut reads = Vec::new();
            let reply = contextual_snapshot(&files, ITEM_FORM, &mut reads).unwrap();
            assert_command_budget_context(&reply, true);
            // A direct match promotes all type sets at once. The queue's own dependency
            // limit rejects 1024 pending definitions before any of them reach the reader.
            let expected = if mode == "mixed" && definitions == 1024 {
                0
            } else {
                30
            };
            assert_eq!(
                reads
                    .iter()
                    .filter(|path| path.starts_with("src/DefinedTypes/"))
                    .count(),
                expected,
                "{definitions}/{mode}: {reads:?}"
            );
            assert!(reads.len() < 50, "{definitions}/{mode}: {reads:?}");
        }
    }
}
