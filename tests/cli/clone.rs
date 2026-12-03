use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    path::Path,
    process::{Command, Output},
    thread,
    time::{Duration, Instant},
};

use crate::support::TestDir;
use gix::bstr::ByteSlice;

const PROJECT_CONFIG: &str = "[project]\ntype = \"configuration\"\n";

/// Run Git only to construct and inspect isolated test repositories.
fn git(root: &Path, args: &[&str]) -> Output {
    Command::new("git")
        .current_dir(root)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", root.join("absent-global-config"))
        .env("GIT_AUTHOR_NAME", "Eska Test")
        .env("GIT_AUTHOR_EMAIL", "eska@example.invalid")
        .env("GIT_COMMITTER_NAME", "Eska Test")
        .env("GIT_COMMITTER_EMAIL", "eska@example.invalid")
        .env("GIT_AUTHOR_DATE", "2026-01-01T00:00:00+00:00")
        .env("GIT_COMMITTER_DATE", "2026-01-01T00:00:00+00:00")
        .args(["-c", "core.hooksPath=", "-c", "commit.gpgsign=false"])
        .args(
            args.iter()
                .map(|argument| eska_vcs::vcs::git::native_path(Path::new(argument)).into_owned()),
        )
        .output()
        .expect("run Git fixture command")
}

/// Require a successful fixture Git command.
fn git_ok(root: &Path, args: &[&str]) {
    let output = git(root, args);
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// Create a committed local clone source with an optional project manifest.
fn source_repository(config: Option<&str>) -> (TestDir, std::path::PathBuf) {
    let fixture = TestDir::new();
    let root = fixture.0.join("source project.git");
    fs::create_dir(&root).expect("source directory");
    git_ok(&root, &["init", "--initial-branch=main", "--template="]);
    fs::create_dir(root.join("src")).expect("source tree");
    fs::write(root.join("src/object.xml"), "<object/>\n").expect("source file");
    if let Some(config) = config {
        fs::write(root.join("eska.toml"), config).expect("project config");
    }
    git_ok(&root, &["add", "."]);
    git_ok(&root, &["commit", "-m", "fixture"]);
    (fixture, root)
}

/// Render a local repository either as a path or as a canonical file URL.
fn repository_address(source: &Path, as_url: bool) -> String {
    if as_url {
        gix::Url::try_from(eska_vcs::vcs::git::native_path(source).as_ref())
            .expect("local repository URL")
            .with_request_alternate_form(false)
            .to_string()
    } else {
        source.to_str().expect("UTF-8 source path").to_owned()
    }
}

/// Run eska with a deterministic locale.
fn eska(base: &Path, locale: &str, args: &[&str]) -> Output {
    Command::new(crate::vcs_cli())
        .current_dir(base)
        .env_remove("ESKA_LANG")
        .args(["--lang", locale])
        .args(args)
        .output()
        .expect("run eska")
}

/// Run eska without protocol helpers available in `PATH`.
fn eska_without_helpers(base: &Path, locale: &str, args: &[&str]) -> Output {
    Command::new(crate::vcs_cli())
        .current_dir(base)
        .env_remove("ESKA_LANG")
        .env("PATH", "")
        .args(["--lang", locale])
        .args(args)
        .output()
        .expect("run eska")
}

#[test]
fn workspace_clone_validates_members_without_reading_the_parent_workspace() {
    for (locale, expected) in [("ru", "Проект клонирован"), ("en", "Project cloned")]
    {
        let (_source_fixture, source) = source_repository(Some(
            "[workspace]\n[workspace.members.app]\nconfiguration = 'member'\n",
        ));
        fs::create_dir_all(source.join("member/src")).expect("member sources");
        fs::write(source.join("member/src/object.xml"), "<object/>\n").expect("member source");
        fs::write(
            source.join("member/eska.toml"),
            "[project]\nname = 'member'\ntype = 'configuration'\n",
        )
        .expect("member manifest");
        git_ok(&source, &["add", "."]);
        git_ok(&source, &["commit", "-m", "workspace member"]);
        let destination_fixture = TestDir::new();
        git_ok(
            &destination_fixture.0,
            &["init", "--initial-branch=main", "--template="],
        );
        fs::write(
            destination_fixture.0.join("eska.toml"),
            "invalid parent workspace = [",
        )
        .expect("parent workspace");
        let output = eska(
            &destination_fixture.0,
            locale,
            &["clone", source.to_str().expect("source path"), "nested"],
        );
        assert!(output.status.success(), "{}", text(&output.stderr));
        assert_eq!(output.stderr, [] as [u8; 0]);
        assert!(text(&output.stdout).contains(expected));
        assert!(
            destination_fixture
                .0
                .join("nested/member/src/object.xml")
                .is_file()
        );
        assert!(gix::open(destination_fixture.0.join("nested")).is_ok());
    }
}

#[test]
fn invalid_workspace_member_warns_and_preserves_clone() {
    for locale in ["ru", "en"] {
        let (_source_fixture, source) = source_repository(Some(
            "[workspace]\n[workspace.members.app]\nconfiguration = 'missing-member'\n",
        ));
        let destination_fixture = TestDir::new();
        let output = eska(
            &destination_fixture.0,
            locale,
            &[
                "clone",
                source.to_str().expect("source path"),
                "invalid-workspace",
            ],
        );
        assert!(output.status.success(), "{}", text(&output.stderr));
        assert!(text(&output.stderr).starts_with("WARN "));
        let destination = destination_fixture.0.join("invalid-workspace");
        assert!(destination.join("eska.toml").is_file());
        assert!(gix::open(destination).is_ok());
    }
}

#[test]
fn clones_local_path_and_file_url_in_both_locales() {
    for (locale, expected, as_url) in [
        ("ru", "Проект клонирован", false),
        ("en", "Project cloned", true),
    ] {
        let (_source_fixture, source) = source_repository(Some(PROJECT_CONFIG));
        let destination_fixture = TestDir::new();
        let source = repository_address(&source, as_url);
        let output = eska(&destination_fixture.0, locale, &["clone", &source]);

        assert!(output.status.success(), "{}", text(&output.stderr));
        assert_eq!(output.stderr, [] as [u8; 0]);
        assert!(text(&output.stdout).contains(expected));
        let destination = destination_fixture.0.join("source project");
        assert_eq!(
            fs::read_to_string(destination.join("src/object.xml")).expect("checked out file"),
            "<object/>\n"
        );
        let repository = gix::open(&destination).expect("cloned repository");
        let head = repository.head().expect("HEAD");
        assert_eq!(
            head.referent_name().map(gix::refs::FullNameRef::as_bstr),
            Some(b"refs/heads/main".as_bstr())
        );
        assert!(repository.find_remote("origin").is_ok());
    }
}

#[test]
fn authentication_required_is_localized_and_rolls_back_without_a_prompt() {
    let fixture = TestDir::new();
    let config = fixture.0.join("git-config");
    fs::write(&config, "[credential]\nhelper =\n").expect("isolated credential config");
    for (locale, expected) in [
        ("ru", "Не удалось войти в репозиторий"),
        ("en", "Could not authenticate to the repository"),
    ] {
        let listener = TcpListener::bind("127.0.0.1:0").expect("local Git HTTP fixture");
        let address = listener.local_addr().expect("fixture address");
        listener.set_nonblocking(true).expect("bounded accept");
        let challenge = thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(10);
            let mut stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(error)
                        if error.kind() == std::io::ErrorKind::WouldBlock
                            && Instant::now() < deadline =>
                    {
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(error) => {
                        panic!("Git client must reach the authentication fixture: {error}")
                    }
                }
            };
            // Accepted sockets can inherit the listener's nonblocking mode on Windows.
            stream
                .set_nonblocking(false)
                .expect("blocking request stream");
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .expect("bounded request");
            let mut request = BufReader::new(&mut stream);
            let mut line = String::new();
            loop {
                assert_ne!(request.read_line(&mut line).expect("request header"), 0);
                if line == "\r\n" {
                    break;
                }
                assert!(!line.to_ascii_lowercase().starts_with("authorization:"));
                line.clear();
            }
            stream
                .write_all(b"HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"fixture\"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .expect("authentication challenge");
        });
        let url = format!("http://{address}/private.git");
        let output = Command::new(crate::vcs_cli())
            .current_dir(&fixture.0)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", &config)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("NO_PROXY", "127.0.0.1")
            .env("no_proxy", "127.0.0.1")
            .env_remove("GIT_CONFIG_COUNT")
            .env_remove("GIT_CONFIG_PARAMETERS")
            .env_remove("GIT_ASKPASS")
            .env_remove("SSH_ASKPASS")
            .args(["--lang", locale, "clone", &url])
            .output()
            .expect("clone with noninteractive credentials");
        challenge.join().expect("authentication fixture");
        assert_eq!(output.status.code(), Some(1));
        assert_eq!(output.stdout, [] as [u8; 0]);
        let diagnostic = text(&output.stderr);
        assert!(diagnostic.contains(expected), "{diagnostic}");
        assert!(!diagnostic.contains(&url));
        assert!(!fixture.0.join("private").exists());
    }
}

#[test]
fn missing_local_transport_helper_is_localized_and_rolls_back() {
    for (locale, expected) in [
        ("ru", "Не удалось клонировать репозиторий через gix"),
        ("en", "Could not clone the repository with gix"),
    ] {
        let (_source_fixture, source) = source_repository(Some(PROJECT_CONFIG));
        let destination_fixture = TestDir::new();
        let output = eska_without_helpers(
            &destination_fixture.0,
            locale,
            &[
                "clone",
                source.to_str().expect("UTF-8 source path"),
                "missing-helper",
            ],
        );

        assert_eq!(output.status.code(), Some(1));
        assert_eq!(output.stdout, [] as [u8; 0]);
        assert!(text(&output.stderr).contains(expected));
        assert!(!destination_fixture.0.join("missing-helper").exists());
    }
}

#[test]
fn custom_remote_and_explicit_directory_are_persisted() {
    let (_source_fixture, source) = source_repository(Some(PROJECT_CONFIG));
    let destination_fixture = TestDir::new();
    let output = eska(
        &destination_fixture.0,
        "en",
        &[
            "clone",
            source.to_str().expect("UTF-8 source path"),
            "working-copy",
            "--remote",
            "upstream",
        ],
    );

    assert!(output.status.success(), "{}", text(&output.stderr));
    let repository = gix::open(destination_fixture.0.join("working-copy")).expect("repository");
    assert!(repository.find_remote("upstream").is_ok());
    assert!(repository.find_remote("origin").is_err());
}

#[test]
fn missing_project_warns_and_keeps_clone_inside_a_parent_project() {
    let (_source_fixture, source) = source_repository(None);
    let destination_fixture = TestDir::new();
    fs::create_dir(destination_fixture.0.join("src")).expect("parent sources");
    fs::write(destination_fixture.0.join("eska.toml"), PROJECT_CONFIG).expect("parent manifest");
    let source = repository_address(&source, false);
    for (locale, success, warning) in [
        (
            "ru",
            "Репозиторий клонирован",
            "WARN Файл eska.toml не найден в корне репозитория",
        ),
        (
            "en",
            "Repository cloned",
            "WARN No eska.toml found at the repository root",
        ),
    ] {
        let output = eska(&destination_fixture.0, locale, &["clone", &source, locale]);
        let stdout = text(&output.stdout);
        let stderr = text(&output.stderr);
        let destination = destination_fixture.0.join(locale);

        assert_eq!(output.status.code(), Some(0), "{stderr}");
        assert!(stdout.starts_with(success), "{stdout}");
        assert!(stdout.contains(destination.to_str().expect("destination path")));
        assert!(stderr.starts_with(warning), "{stderr}");
        assert!(!destination.join("eska.toml").exists());
        assert!(
            gix::open(&destination)
                .expect("cloned repository")
                .head_id()
                .is_ok()
        );
        assert_eq!(
            fs::read_to_string(destination.join("src/object.xml")).expect("checked out file"),
            "<object/>\n"
        );
    }
}

#[test]
fn invalid_project_warns_and_keeps_clone() {
    const INVALID_CONFIG: &str = "[project]\ntype = \"unknown\"\n";
    let (_source_fixture, source) = source_repository(Some(INVALID_CONFIG));
    let source = repository_address(&source, false);
    for (locale, success, warning) in [
        (
            "ru",
            "Репозиторий клонирован",
            "WARN Неизвестный тип проекта",
        ),
        ("en", "Repository cloned", "WARN Unknown project type"),
    ] {
        let destination_fixture = TestDir::new();
        let output = eska(
            &destination_fixture.0,
            locale,
            &["clone", &source, "invalid-project"],
        );

        let stdout = text(&output.stdout);
        let stderr = text(&output.stderr);
        let destination = destination_fixture.0.join("invalid-project");
        assert_eq!(output.status.code(), Some(0), "{stderr}");
        assert!(stdout.starts_with(success), "{stdout}");
        assert!(stderr.starts_with(warning), "{stderr}");
        assert!(gix::open(&destination).is_ok());
        assert_eq!(
            fs::read_to_string(destination.join("eska.toml")).expect("checked out manifest"),
            INVALID_CONFIG
        );
    }
}

#[test]
fn existing_destination_and_help_are_localized() {
    for (locale, help, exists) in [
        ("ru", "Клонировать Git-репозиторий", "уже существует"),
        ("en", "Clone a Git repository", "already exists"),
    ] {
        let help_output = eska(Path::new("."), locale, &["clone", "--help"]);
        assert!(help_output.status.success());
        assert!(text(&help_output.stdout).contains(help));

        let (_source_fixture, source) = source_repository(Some(PROJECT_CONFIG));
        let destination_fixture = TestDir::new();
        let destination = destination_fixture.0.join("occupied");
        fs::create_dir(&destination).expect("existing destination");
        fs::write(destination.join("user-file"), "preserved").expect("user file");
        let output = eska(
            &destination_fixture.0,
            locale,
            &[
                "clone",
                source.to_str().expect("UTF-8 source path"),
                "occupied",
            ],
        );

        assert_eq!(output.status.code(), Some(1));
        assert!(text(&output.stderr).contains(exists));
        assert_eq!(
            fs::read_to_string(destination.join("user-file")).expect("user file"),
            "preserved"
        );
    }
}

/// Normalize Fluent isolation marks for readable assertions.
fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).replace(['\u{2068}', '\u{2069}'], "")
}
