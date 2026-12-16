use super::{TestDir, command, fs, success};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::path::Path;

const OBJECT: &str = "common-picture:Logo";
const PNG_A: &str = "iVBORw0KGgoAAAANSUhEUgAAABAAAAAQCAYAAAAf8/9hAAAAG0lEQVR4nGO4IK/9nxTMgA5GDRg1YJgYMAoYAGugLiDhQUo8AAAAAElFTkSuQmCC";
const PNG_B: &str = "iVBORw0KGgoAAAANSUhEUgAAABAAAAAQCAYAAAAf8/9hAAAAGklEQVR4nGNgGAUYQLQn4T8peNSAUQOGiQEAJCMgEOHR2kkAAAAASUVORK5CYII=";

#[test]
fn picture_attaches_png_and_replaces_exact_bytes_on_two_profiles() {
    for version in ["2.20", "2.22"] {
        let stand = TestDir::new();
        let source = setup(&stand.0, version);
        let desc = source.join("CommonPictures/Logo.xml");
        let body = source.join("CommonPictures/Logo/Ext/Picture/Picture.png");
        let wrapper = source.join("CommonPictures/Logo/Ext/Picture.xml");
        let file = stand.0.join("chosen.png");
        let before = fs::read_to_string(&desc).unwrap();
        assert!(before.contains(&format!("version=\"{version}\"")));
        assert!(before.contains("<AvailabilityForAppearance>false</AvailabilityForAppearance>"));
        let start = state(&stand.0);
        assert!(start["image"].is_null());
        assert_eq!(start["writable"], true);
        let mut req = json!({"schemaVersion":1,"objectId":OBJECT,"snapshot":start["snapshot"]});
        let first = STANDARD.decode(PNG_A).unwrap();
        let second = STANDARD.decode(PNG_B).unwrap();
        let mut corrupt = first.clone();
        corrupt[48] ^= 1;
        fs::write(&file, corrupt).unwrap();
        assert!(
            !run(&stand.0, "common-picture-preview", &req)
                .status
                .success()
        );
        assert!(!wrapper.exists());
        fs::write(&file, &first).unwrap();
        let preview = success(&run(&stand.0, "common-picture-preview", &req));
        assert_eq!(preview["result"]["paths"].as_array().unwrap().len(), 2);
        assert!(!body.exists() && !wrapper.exists());
        req["outputSnapshot"] = preview["result"]["outputSnapshot"].clone();
        fs::write(&file, &second).unwrap();
        assert!(!run(&stand.0, "common-picture-apply", &req).status.success());
        fs::write(&file, &first).unwrap();
        success(&run(&stand.0, "common-picture-apply", &req));
        assert_eq!(fs::read(&body).unwrap(), first);
        let initial_wrapper = fs::read_to_string(&wrapper).unwrap();
        assert!(initial_wrapper.contains(&format!("version=\"{version}\"")));
        assert!(initial_wrapper.contains("<xr:Abs>Picture.png</xr:Abs>"));
        assert!(!run(&stand.0, "common-picture-apply", &req).status.success());

        let populated = state(&stand.0);
        assert_eq!(populated["image"], json!({"width":16,"height":16}));
        req["snapshot"] = populated["snapshot"].clone();
        let no_op = success(&run(&stand.0, "common-picture-preview", &req));
        assert_eq!(no_op["result"]["changed"], false);
        fs::write(&file, &second).unwrap();
        let preview = success(&run(&stand.0, "common-picture-preview", &req));
        assert_eq!(preview["result"]["paths"].as_array().unwrap().len(), 1);
        req["outputSnapshot"] = preview["result"]["outputSnapshot"].clone();
        let unexpected = body.with_file_name("Another.png");
        fs::write(&unexpected, b"preserve").unwrap();
        assert!(!run(&stand.0, "common-picture-apply", &req).status.success());
        assert_eq!(fs::read(&unexpected).unwrap(), b"preserve");
        assert_eq!(fs::read(&body).unwrap(), first);
        fs::remove_file(unexpected).unwrap();
        fs::write(&wrapper, initial_wrapper.replace(">false<", ">true<")).unwrap();
        assert!(!run(&stand.0, "common-picture-apply", &req).status.success());
        assert_eq!(fs::read(&body).unwrap(), first);
        fs::write(&wrapper, &initial_wrapper).unwrap();
        success(&run(&stand.0, "common-picture-apply", &req));
        assert_eq!(fs::read(&body).unwrap(), second);
        assert_eq!(fs::read_to_string(&wrapper).unwrap(), initial_wrapper);
        assert_eq!(fs::read_to_string(&desc).unwrap(), before);
    }
}

fn setup(root: &Path, version: &str) -> std::path::PathBuf {
    let source = root.join("src");
    fs::create_dir_all(&source).unwrap();
    fs::write(root.join("eska.toml"), "[project]\ntype='configuration'\n").unwrap();
    fs::write(source.join("Configuration.xml"), format!("<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses' version='{version}'><Configuration uuid='11111111-1111-4111-8111-111111111111'><Properties><Name>Demo</Name></Properties><ChildObjects/></Configuration></MetaDataObject>")).unwrap();
    success(
        &command(root, "en")
            .args([
                "metadata",
                "create",
                "--kind",
                "common-picture",
                "--name",
                "Logo",
                "--format",
                "json",
                "--no-input",
            ])
            .output()
            .unwrap(),
    );
    source
}

fn state(root: &Path) -> Value {
    success(
        &command(root, "ru")
            .args(["metadata", "common-picture", "--object", OBJECT])
            .output()
            .unwrap(),
    )["result"]
        .clone()
}

fn run(root: &Path, subcommand: &str, request: &Value) -> std::process::Output {
    let json = root.join("request.json");
    fs::write(&json, request.to_string()).unwrap();
    command(root, "en")
        .args(["metadata", subcommand])
        .arg(json)
        .arg("--png")
        .arg(root.join("chosen.png"))
        .output()
        .unwrap()
}

#[test]
fn extension_own_picture_replaces_only_png_and_rejects_mixed_wrapper() {
    let stand = TestDir::new();
    let source = stand.0.join("src");
    let dir = source.join("CommonPictures/F_OwnIcon/Ext/Picture");
    fs::create_dir_all(&dir).unwrap();
    fs::write(stand.0.join("eska.toml"), "[project]\ntype='extension'\n").unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/forms/native-picture-composition/first");
    let root = fs::read(fixture.join("Configuration.xml")).unwrap();
    fs::write(source.join("Configuration.xml"), &root).unwrap();
    let object = "common-picture:F_OwnIcon";
    let desc = fs::read(fixture.join("CommonPictures/F_OwnIcon.xml")).unwrap();
    let desc_path = source.join("CommonPictures/F_OwnIcon.xml");
    fs::write(&desc_path, &desc).unwrap();
    let wrapper = dir.with_extension("xml");
    let good = fs::read_to_string(fixture.join("CommonPictures/F_OwnIcon/Ext/Picture.xml"))
        .unwrap()
        .replace("Picture.svg", "Picture.png");
    let image = dir.join("Picture.png");
    let before = STANDARD.decode(PNG_A).unwrap();
    let after = STANDARD.decode(PNG_B).unwrap();
    fs::write(&image, &before).unwrap();
    fs::write(&wrapper, &good).unwrap();
    fs::write(stand.0.join("chosen.png"), &after).unwrap();
    let state = || {
        command(&stand.0, "en")
            .args([
                "metadata",
                "common-picture",
                "--object",
                object,
                "--format",
                "json",
            ])
            .output()
            .unwrap()
    };
    let initial = success(&state());
    assert_eq!(initial["result"]["writable"], true);
    let mut req =
        json!({"schemaVersion":1,"objectId":object,"snapshot":initial["result"]["snapshot"]});
    let preview = success(&run(&stand.0, "common-picture-preview", &req));
    req["outputSnapshot"] = preview["result"]["outputSnapshot"].clone();
    assert_eq!(preview["result"]["paths"].as_array().unwrap().len(), 1);
    fs::write(
        &wrapper,
        good.replace("version=\"2.20\"", "version=\"2.21\""),
    )
    .unwrap();
    assert!(!state().status.success());
    assert!(!run(&stand.0, "common-picture-apply", &req).status.success());
    assert_eq!(fs::read(&image).unwrap(), before);
    fs::write(&wrapper, &good).unwrap();
    success(&run(&stand.0, "common-picture-apply", &req));
    assert_eq!(fs::read(&image).unwrap(), after);
    assert_eq!(fs::read_to_string(&wrapper).unwrap(), good);
    assert_eq!(fs::read(desc_path).unwrap(), desc);
    assert_eq!(fs::read(source.join("Configuration.xml")).unwrap(), root);
}
