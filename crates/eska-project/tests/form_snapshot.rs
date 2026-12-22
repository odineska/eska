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

#[test]
fn large_repository_form_uses_exact_owner_and_explicit_commands_without_enumerating_toolbar_candidates()
 {
    use std::{fmt::Write as _, path::Path};

    fn descriptor(inner: &str) -> Vec<u8> {
        format!(r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" xmlns:v8="http://v8.1c.ru/8.1/data/core" xmlns:cfg="http://v8.1c.ru/8.1/data/enterprise/current-config" version="2.20">{inner}</MetaDataObject>"#).into_bytes()
    }

    let path = "src/Catalogs/Demo/Forms/Item/Ext/Form.xml";
    let mut files = SideFiles::from([
        ("eska.toml".into(), b"[project]\ntype='configuration'\n".to_vec()),
        ("src/Catalogs/Demo.xml".into(), descriptor(r#"<Catalog uuid="demo"><Properties><Name>Demo</Name></Properties><ChildObjects><Form>Item</Form><Attribute uuid="attr"><Properties><Name>RawName</Name><Synonym><v8:item><v8:lang>ru</v8:lang><v8:content>Удобное имя</v8:content></v8:item></Synonym></Properties></Attribute></ChildObjects></Catalog>"#)),
        ("src/Catalogs/Demo/Forms/Item.xml".into(), descriptor(r#"<Form uuid="item"><Properties><Name>Item</Name><FormType>Managed</FormType></Properties></Form>"#)),
        ("src/CommonCommands/Explicit.xml".into(), descriptor(r#"<CommonCommand uuid="explicit"><Properties><Name>Explicit</Name><Group>FormCommandBarImportant</Group><CommandParameterType><v8:Type>cfg:CatalogRef.Demo</v8:Type></CommandParameterType></Properties></CommonCommand>"#)),
        ("src/CommonCommands/Implicit0.xml".into(), descriptor(r#"<CommonCommand uuid="implicit"><Properties><Name>Implicit0</Name><Group>FormCommandBarImportant</Group><CommandParameterType><v8:Type>cfg:CatalogRef.Demo</v8:Type></CommandParameterType></Properties></CommonCommand>"#)),
        (path.into(), "<Form xmlns='http://v8.1c.ru/8.3/xcf/logform' xmlns:v8='http://v8.1c.ru/8.1/data/core' xmlns:cfg='http://v8.1c.ru/8.1/data/enterprise/current-config'><AutoCommandBar name='Bar' id='-1'/><ChildItems><InputField name='RawName' id='2'><DataPath>Object.RawName</DataPath></InputField><Button name='Go' id='3'><CommandName>CommonCommand.Explicit</CommandName></Button></ChildItems><Attributes><Attribute name='Object' id='1'><Type><v8:Type>cfg:CatalogObject.Demo</v8:Type></Type><MainAttribute>true</MainAttribute></Attribute></Attributes></Form>".as_bytes().to_vec()),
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
