#![cfg(unix)]

#[path = "../../../tests/support/mod.rs"]
mod support;

use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};

use serde_json::{Value, json};
use support::TestDir;

fn apply(root: &Path, lang: &str, args: &[&str]) -> (Output, Value) {
    let output = Command::new(env!("CARGO_BIN_EXE_eska-build"))
        .current_dir(root)
        .env("TMPDIR", root)
        .args(["--lang", lang, "apply", "--format", "json"])
        .args(args)
        .output()
        .unwrap();
    let value = serde_json::from_slice(&output.stdout).unwrap();
    (output, value)
}

fn prepare(root: &Path) -> PathBuf {
    for name in [".eska", "src", "test-base"] {
        fs::create_dir(root.join(name)).unwrap();
    }
    fs::write(root.join("test-base/1Cv8.1CD"), "").unwrap();
    fs::write(root.join("eska.toml"), "[project]\ntype = 'configuration'").unwrap();
    fs::write(root.join("src/Configuration.xml"), "<configuration/>").unwrap();
    let module = root.join("src/Module.bsl");
    fs::write(&module, "A = 1;").unwrap();
    let platform = root.join("ibcmd");
    fs::write(
        &platform,
        r#"#!/bin/sh
case "$1:$2:$3" in
  --version::) printf '8.3.27.2342\n' ;;
  infobase:config:generation-id)
    if test -f track-generations; then printf 'generation-id\n' >> generation-calls; fi
    if test -f edit-after-staging; then printf 'A = 3;' > src/Module.bsl; fi
    if test -f generation-unavailable; then exit 3; fi
    if test -f generation-override; then
      cat generation-override
    else
      printf '0123456789012345678901234567890123456789\n'
    fi ;;
  infobase:config:checksum)
    checksum_file=main-checksum
    for argument in "$@"; do
      if test "$argument" = --db; then checksum_file=database-checksum; fi
    done
    test -f "$checksum_file" || exit 2
    cat "$checksum_file" ;;
  infobase:config:apply)
    if test -f record-apply-arguments; then printf '%s\n' "$@" > apply-arguments; fi
    if test -f progress-log; then
      cat progress-log >&2
      attempts=0
      while test ! -f release-apply && test "$attempts" -lt 100; do
        sleep 0.1
        attempts=$((attempts + 1))
      done
      test -f release-apply || exit 3
    fi
    if test -f require-restructuring-confirmation; then
      confirmed=no
      for argument in "$@"; do
        if test "$argument" = --force; then confirmed=yes; fi
      done
      test "$confirmed" = yes || exit 255
    fi
    if test -f pause-apply; then
      touch apply-ready
      exec sleep 30
    fi
    test ! -f fail-apply || exit 1
    if test -f next-generation; then cp next-generation generation-override; fi
    if test -f replacement-database-checksum; then cp replacement-database-checksum database-checksum; fi
    if test -f apply-generation-output; then cat apply-generation-output; fi ;;
  infobase:config:import)
    if test "$4" = files; then
      dir=$(dirname "$0")
      cat > "$dir/import-files"
      if test -f "$dir/edit-after-staging"; then
        find . -type f | LC_ALL=C sort > "$dir/staged-files"
        cat Module.bsl > "$dir/staged-module"
      fi
    fi ;;
  *) exit 2 ;;
esac
"#,
    )
    .unwrap();
    fs::set_permissions(&platform, fs::Permissions::from_mode(0o700)).unwrap();
    let path = serde_json::to_string(&platform).unwrap();
    fs::write(
        root.join(".eska/settings_local.toml"),
        format!(
            "[test.infobase]\nkind='file'\npath='test-base'\n[test.runner]\nkind='local'\nversion='8.3.27.2342'\nibcmd={path}\n"
        ),
    )
    .unwrap();
    module
}

fn initialize(root: &Path) {
    let (_, initial) = apply(root, "en-US", &["--initialize"]);
    let token = initial["plan"]["confirmation"].as_str().unwrap();
    assert!(
        apply(root, "en-US", &["--initialize", "--confirm", token])
            .0
            .status
            .success()
    );
}

#[test]
fn full_restructuring_requires_the_reviewed_initialize_plan() {
    let directory = TestDir::new();
    let root = &directory.0;
    let module = prepare(root);
    let arguments = root.join("apply-arguments");
    let needs_confirmation = root.join("require-restructuring-confirmation");
    fs::write(root.join("record-apply-arguments"), "").unwrap();
    fs::write(&needs_confirmation, "").unwrap();

    let (output, preview) = apply(root, "en-US", &["--initialize"]);
    assert!(output.status.success(), "{preview}");
    assert_eq!(preview["plan"]["mode"], "initialize");
    assert!(!arguments.exists());
    let token = preview["plan"]["confirmation"].as_str().unwrap();
    let (output, applied) = apply(root, "en-US", &["--initialize", "--confirm", token]);
    assert!(output.status.success(), "{applied}");
    assert!(
        fs::read_to_string(&arguments)
            .unwrap()
            .lines()
            .any(|argument| argument == "--force")
    );

    fs::remove_file(needs_confirmation).unwrap();
    fs::write(module, "A = 2;").unwrap();
    let (_, preview) = apply(root, "en-US", &[]);
    assert_eq!(preview["plan"]["mode"], "incremental");
    let token = preview["plan"]["confirmation"].as_str().unwrap();
    let (output, applied) = apply(root, "en-US", &["--confirm", token]);
    assert!(output.status.success(), "{applied}");
    assert!(
        !fs::read_to_string(arguments)
            .unwrap()
            .lines()
            .any(|argument| argument == "--force")
    );
}

#[test]
fn confirmed_apply_streams_sanitized_restructuring_before_the_process_exits() {
    for (locale, structure, object, accept) in [
        (
            "ru",
            "Обработка структуры базы данных...",
            "Обработка данных Реструктуризация",
            "Принятие изменений...",
        ),
        (
            "en",
            "Process database structure...",
            "Processing data Restructuring",
            "Accepting changes...",
        ),
    ] {
        let directory = TestDir::new();
        let root = &directory.0;
        prepare(root);
        fs::write(root.join("progress-log"), format!(
            "[INFO] {structure}\n[INFO] {object} Catalog.First\n[INFO] {object} Catalog.Last\n[INFO] password=private-text\n[INFO] {accept}\n"
        )).unwrap();
        let (_, preview) = apply(root, locale, &["--initialize"]);
        let token = preview["plan"]["confirmation"].as_str().unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_eska-build"))
            .current_dir(root)
            .env("TMPDIR", root)
            .env("ESKA_OPERATION_PROGRESS", "1")
            .args([
                "--lang",
                locale,
                "apply",
                "--initialize",
                "--confirm",
                token,
                "--format",
                "json",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let stderr = BufReader::new(child.stderr.take().unwrap());
        let mut steps = Vec::new();
        let mut verified = false;
        for line in stderr.lines() {
            let line = line.unwrap();
            assert!(!line.contains("private-text"));
            let row: Value = serde_json::from_str(&line).unwrap();
            if row["kind"] != "operation_progress" {
                continue;
            }
            assert_eq!(row["schema_version"], 1);
            assert!(
                row["stage_elapsed_ms"].as_u64().unwrap() <= row["elapsed_ms"].as_u64().unwrap()
            );
            if row["phase"] == "verify" {
                verified = true;
            }
            if row["phase"] != "apply" || row["event"] != "native" {
                continue;
            }
            let step = row["step"].as_str().unwrap();
            if step == "accept_changes" {
                assert_eq!(row["objects_seen"], 2);
                assert_eq!(row["native_lines"], 5);
                assert!(child.try_wait().unwrap().is_none());
                fs::write(root.join("release-apply"), "").unwrap();
            }
            steps.push((step.to_owned(), row["object"].as_str().map(str::to_owned)));
        }
        assert_eq!(
            steps,
            [
                ("process_database_structure".into(), None),
                ("object_restructuring".into(), Some("Catalog.First".into())),
                ("object_restructuring".into(), Some("Catalog.Last".into())),
                ("accept_changes".into(), None),
            ]
        );
        assert!(verified);
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success());
        let result: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(result["kind"], "apply");
        assert_eq!(result["status"], "applied");
    }
}

#[test]
fn human_restructuring_progress_uses_the_info_prefix() {
    let directory = TestDir::new();
    let root = &directory.0;
    prepare(root);
    fs::write(
        root.join("progress-log"),
        "[INFO] Processing data Restructuring Catalog.Goods\n",
    )
    .unwrap();
    fs::write(root.join("release-apply"), "").unwrap();
    let (_, preview) = apply(root, "en", &["--initialize"]);
    let token = preview["plan"]["confirmation"].as_str().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_eska-build"))
        .current_dir(root)
        .env("TMPDIR", root)
        .env_remove("ESKA_OPERATION_PROGRESS")
        .args(["--lang", "en", "apply", "--initialize", "--confirm", token])
        .output()
        .unwrap();
    assert!(output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.lines().any(|line| {
            line.starts_with("[INFO] Applying the database configuration")
                && line.contains("Catalog.Goods")
        }),
        "{stderr}"
    );
    assert!(!stderr.contains('\x1b'), "{stderr}");
}

#[test]
fn full_file_apply_records_the_new_generation_only_if_the_imported_contents_match() {
    let directory = TestDir::new();
    let root = &directory.0;
    let module = prepare(root);
    for file in [root.join("ibcmd"), root.join(".eska/settings_local.toml")] {
        let content = fs::read_to_string(&file).unwrap();
        fs::write(file, content.replace("8.3.27.2342", "8.5.4.3000")).unwrap();
    }
    let checksum = "c".repeat(64);
    for file in ["main-checksum", "database-checksum"] {
        fs::write(root.join(file), format!("{checksum}\n")).unwrap();
    }
    let logged = "a".repeat(40);
    let published = "b".repeat(40);
    fs::write(
        root.join("apply-generation-output"),
        format!("[INFO] Configuration generation is created: {logged}\n"),
    )
    .unwrap();
    fs::write(root.join("next-generation"), format!("{published}\n")).unwrap();
    initialize(root);
    let (output, unchanged) = apply(root, "en-US", &[]);
    assert!(output.status.success(), "{unchanged}");
    assert_eq!(unchanged["plan"]["mode"], "unchanged");
    assert_eq!(
        unchanged["plan"]["inspection"]["baseline_generation"],
        published
    );

    fs::write(module, "A = 2;").unwrap();
    fs::write(root.join("replacement-database-checksum"), "d".repeat(64)).unwrap();
    fs::write(root.join("next-generation"), "e".repeat(40)).unwrap();
    let (_, preview) = apply(root, "en-US", &["--initialize"]);
    let token = preview["plan"]["confirmation"].as_str().unwrap();
    let (output, error) = apply(root, "en-US", &["--initialize", "--confirm", token]);
    assert!(!output.status.success(), "{error}");
    assert_eq!(error["error"]["code"], "stale_preview");
    let (_, preview) = apply(root, "en-US", &["--initialize"]);
    assert_eq!(
        preview["plan"]["inspection"]["baseline_generation"],
        published
    );
    assert_eq!(preview["plan"]["inspection"]["pending_apply"], true);
}

#[test]
fn full_file_apply_without_checksum_does_not_save_an_unverified_generation() {
    for checksum in [None, Some("invalid checksum")] {
        let directory = TestDir::new();
        let root = &directory.0;
        prepare(root);
        for file in [root.join("ibcmd"), root.join(".eska/settings_local.toml")] {
            let content = fs::read_to_string(&file).unwrap();
            fs::write(file, content.replace("8.3.27.2342", "8.5.4.3000")).unwrap();
        }
        if let Some(checksum) = checksum {
            fs::write(root.join("main-checksum"), checksum).unwrap();
        }
        let original = "0123456789012345678901234567890123456789";
        fs::write(
            root.join("apply-generation-output"),
            format!("[INFO] Configuration generation is created: {original}\n"),
        )
        .unwrap();
        // A matching observed generation needs no checksum fallback.
        initialize(root);
        fs::write(root.join("next-generation"), "b".repeat(40)).unwrap();
        let (_, preview) = apply(root, "en-US", &["--initialize"]);
        let token = preview["plan"]["confirmation"].as_str().unwrap();
        let (output, error) = apply(root, "ru-RU", &["--initialize", "--confirm", token]);
        assert!(!output.status.success(), "{error}");
        assert_eq!(error["error"]["code"], "stale_preview");
        let (_, pending) = apply(root, "en-US", &["--initialize"]);
        assert_eq!(
            pending["plan"]["inspection"]["baseline_generation"],
            original
        );
        assert_eq!(pending["plan"]["inspection"]["pending_apply"], true);
    }
}

fn probe(root: &Path, language: &str, input: Option<&[u8]>) -> (Output, Value) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_eska-build"));
    command
        .current_dir(root)
        .args([
            "--lang",
            language,
            "probe",
            "--profile",
            "test",
            "--format",
            "json",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if input.is_some() {
        command.arg("--stdin").stdin(Stdio::piped());
    }
    let mut child = command.spawn().unwrap();
    if let Some(input) = input {
        child.stdin.take().unwrap().write_all(input).unwrap();
    }
    let output = child.wait_with_output().unwrap();
    let value = serde_json::from_slice(&output.stdout).unwrap();
    (output, value)
}

#[test]
fn runtime_without_a_version_reuses_the_verified_inventory_installation() {
    let directory = TestDir::new();
    let root = &directory.0;
    prepare(root);
    let settings = root.join(".eska/settings_local.toml");
    let content = fs::read_to_string(&settings).unwrap();
    fs::write(settings, content.replace("version='8.3.27.2342'\n", "")).unwrap();
    let ibcmd = root.join("ibcmd");
    let content = fs::read_to_string(&ibcmd).unwrap();
    fs::write(
        ibcmd,
        content.replace(
            "--version::) printf",
            "--version::) printf 'probe\\n' >> version-calls; printf",
        ),
    )
    .unwrap();
    fs::write(root.join("1cv8c"), "").unwrap();
    let (output, report) = probe(root, "en-US", None);
    assert!(output.status.success(), "{report}");
    assert_eq!(report["status"], "ready");
    assert_eq!(
        fs::read_to_string(root.join("version-calls")).unwrap(),
        "probe\n"
    );
}

#[test]
fn probe_checks_the_submitted_profile_without_loading_or_writing_saved_settings() {
    let root = TestDir::new();
    let root = &root.0;
    prepare(root);
    let client = root.join("1cv8c");
    fs::write(&client, "#!/bin/sh\nexit 99\n").unwrap();
    fs::set_permissions(&client, fs::Permissions::from_mode(0o700)).unwrap();
    let file = root.join(".eska/settings_local.toml");
    let saved = fs::read(&file).unwrap();
    let (output, ready) = probe(root, "en-US", None);
    assert!(output.status.success());
    assert_eq!(
        ready,
        json!({"schema_version":1,"kind":"runtime_probe","status":"ready"})
    );
    assert_eq!(output.stderr, [] as [u8; 0]);

    // A draft can repair an invalid saved profile and be checked before it is written.
    let invalid_file = b"invalid saved TOML";
    fs::write(&file, invalid_file).unwrap();
    assert_eq!(
        probe(root, "en-US", None).1["error"]["code"],
        "invalid_settings"
    );
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut draft = json!({
        "infobase":{"kind":"file","path":"test-base"},
        "runner":{"kind":"local","ibcmd":root.join("ibcmd"),"version":"8.3.27.2342"},
        "debug":{"url":format!("http://{}", listener.local_addr().unwrap())},
        "authentication":{"user":"Test","password_env":"ESKA_TEST_PROBE_MISSING_SECRET"},
    });
    for language in ["ru-RU", "en-US"] {
        let (output, result) = probe(root, language, Some(draft.to_string().as_bytes()));
        assert!(output.status.success(), "{result}");
        assert_eq!(result, ready);
        assert_eq!(output.stderr, [] as [u8; 0]);
    }
    draft["infobase"]["path"] = json!("not-the-saved-base");
    let (output, unavailable) = probe(root, "en-US", Some(draft.to_string().as_bytes()));
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(unavailable["error"]["code"], "infobase_unavailable");

    draft["debug"]["url"] = json!("https://example.invalid");
    let draft = draft.to_string();
    let (english, error) = probe(root, "en-US", Some(draft.as_bytes()));
    let (russian, translated) = probe(root, "ru-RU", Some(draft.as_bytes()));
    assert_eq!(english.status.code(), Some(1));
    assert_eq!(russian.status.code(), Some(1));
    assert_eq!(error, translated);
    assert_eq!(
        error["error"],
        json!({"code":"invalid_field","data":{"profile":"test","field":"debug.url"}})
    );
    assert!(String::from_utf8_lossy(&english.stderr).contains("invalid value"));
    assert!(String::from_utf8_lossy(&russian.stderr).contains("недопустимое значение"));
    assert!(!String::from_utf8_lossy(&english.stderr).contains("example.invalid"));
    assert_eq!(
        probe(root, "en-US", Some(b"{}")).1["error"]["code"],
        "invalid_settings"
    );
    assert_eq!(
        probe(root, "en-US", Some(&vec![b' '; 128 * 1024 + 1])).1["error"]["code"],
        "settings_too_large"
    );
    assert_eq!(fs::read(&file).unwrap(), invalid_file);
    fs::write(&file, saved).unwrap();
    assert_eq!(probe(root, "en-US", None).1, ready);
}

#[test]
fn file_apply_uses_one_valid_generation_record_and_rechecks_ambiguous_output() {
    let root = TestDir::new();
    let root = &root.0;
    let module = prepare(root);
    initialize(root);
    fs::write(root.join("track-generations"), "").unwrap();
    let calls = root.join("generation-calls");
    let initial = "a".repeat(40);
    let second = "b".repeat(40);
    let third = "c".repeat(40);
    let prefix = "[INFO] Configuration generation is created:";
    for (source, output, generation, expected_calls) in [
        ("A = 2;", format!("{prefix} {initial}\n"), initial, 1),
        (
            "A = 3;",
            format!("{prefix} {second}\n{prefix} {third}\n"),
            second,
            2,
        ),
        ("A = 4;", String::new(), third, 2),
    ] {
        fs::write(&module, source).unwrap();
        let (_, preview) = apply(root, "en-US", &[]);
        let token = preview["plan"]["confirmation"].as_str().unwrap();
        fs::write(&calls, "").unwrap();
        fs::write(root.join("next-generation"), format!("{generation}\n")).unwrap();
        fs::write(root.join("apply-generation-output"), output).unwrap();

        let (output, applied) = apply(root, "ru-RU", &["--confirm", token]);
        assert!(output.status.success(), "{applied}");
        assert_eq!(
            fs::read_to_string(&calls).unwrap().lines().count(),
            expected_calls
        );
        let (_, unchanged) = apply(root, "en-US", &[]);
        assert_eq!(unchanged["plan"]["mode"], "unchanged");
        assert_eq!(
            unchanged["plan"]["inspection"]["baseline_generation"],
            generation
        );
    }

    fs::write(&module, "A = 5;").unwrap();
    let (_, preview) = apply(root, "en-US", &[]);
    let token = preview["plan"]["confirmation"].as_str().unwrap();
    let applied = "d".repeat(40);
    let external = "e".repeat(40);
    fs::write(
        root.join("apply-generation-output"),
        format!("{prefix} {applied}\n"),
    )
    .unwrap();
    fs::write(root.join("next-generation"), format!("{external}\n")).unwrap();
    assert!(
        apply(root, "en-US", &["--confirm", token])
            .0
            .status
            .success()
    );

    let (output, review) = apply(root, "ru-RU", &[]);
    assert!(!output.status.success());
    assert_eq!(review["error"]["code"], "baseline_changed");
    let inspection = &review["review"]["inspection"];
    assert_eq!(inspection["baseline_generation"], applied);
    assert_eq!(inspection["database_generation"], external);
}

#[test]
fn apply_stages_only_the_reviewed_module_and_imports_its_frozen_bytes() {
    let root = TestDir::new();
    let root = &root.0;
    let module = prepare(root);
    fs::write(
        root.join("src/Configuration.xml"),
        r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses"><Configuration><Properties><DefaultLanguage>Language.Russian</DefaultLanguage></Properties><ChildObjects><Language>Russian</Language></ChildObjects></Configuration></MetaDataObject>"#,
    )
    .unwrap();
    fs::write(root.join("src/Other.bsl"), "B = 1;").unwrap();
    initialize(root);
    fs::write(&module, "A = 2;").unwrap();
    let (_, preview) = apply(root, "en-US", &[]);
    let token = preview["plan"]["confirmation"].as_str().unwrap();
    assert_eq!(
        preview["plan"]["import_files"],
        serde_json::json!(["Module.bsl"])
    );

    fs::write(root.join("edit-after-staging"), "").unwrap();
    let (output, applied) = apply(root, "ru-RU", &["--confirm", token]);
    assert!(output.status.success(), "{applied}");
    assert_eq!(
        fs::read_to_string(root.join("staged-files")).unwrap(),
        "./Module.bsl\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("staged-module")).unwrap(),
        "A = 2;"
    );
    assert_eq!(fs::read_to_string(&module).unwrap(), "A = 3;");
    fs::remove_file(root.join("edit-after-staging")).unwrap();

    let (_, next) = apply(root, "en-US", &[]);
    assert_eq!(
        next["plan"]["changes"],
        serde_json::json!({"Module.bsl":"modified"})
    );
    assert_ne!(next["plan"]["confirmation"], token);
}

#[test]
fn run_rejects_a_test_infobase_that_changed_after_apply() {
    let root = TestDir::new();
    let root = &root.0;
    prepare(root);
    initialize(root);
    let (_, unchanged) = apply(root, "en-US", &[]);
    let launch = &unchanged["plan"]["launch"];
    assert_eq!(launch["project_dir"], root.to_str().unwrap());
    let expected = launch["fingerprint"].as_str().unwrap();
    let client = root.join("1cv8c");
    fs::write(
        &client,
        "#!/bin/sh\nprintf '%s\\n' \"$2\" \"$3\" > \"$(dirname \"$0\")/launched\"\n",
    )
    .unwrap();
    fs::set_permissions(&client, fs::Permissions::from_mode(0o700)).unwrap();
    let run = |lang| {
        Command::new(env!("CARGO_BIN_EXE_eska-build"))
            .current_dir(root)
            .args([
                "--lang",
                lang,
                "run",
                "--format",
                "json",
                "--expected-infobase",
                expected,
            ])
            .output()
            .unwrap()
    };
    let output = run("en-US");
    assert!(output.status.success(), "{output:?}");
    let marker = root.join("launched");
    assert_eq!(
        fs::read_to_string(&marker).unwrap(),
        format!("/F\n{}\n", root.join("test-base").display())
    );
    fs::remove_file(&marker).unwrap();
    fs::create_dir(root.join("other-base")).unwrap();
    fs::write(root.join("other-base/1Cv8.1CD"), "").unwrap();
    let settings = root.join(".eska/settings_local.toml");
    let original = fs::read_to_string(&settings).unwrap();
    fs::write(settings, original.replace("test-base", "other-base")).unwrap();
    for lang in ["en-US", "ru-RU"] {
        let output = run(lang);
        assert!(!output.status.success());
        let error: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(error["error"]["code"], "launch_target_changed");
    }
    assert!(!marker.exists());
}

const EXTENSION_IBCMD: &str = r#"#!/bin/sh
dir=$(dirname "$0")
name=base
standalone=false
case "$1" in
    --pid=*) standalone=true; shift ;;
esac
for arg in "$@"; do
    last=$arg
    case "$arg" in
        --extension=*) name=${arg#--extension=} ;;
        --name=*) name=${arg#--name=} ;;
        --out=*) out=${arg#--out=} ;;
    esac
done
case "$1:$2:$3" in
    --version::) printf '8.3.27.2342\n' ;;
    infobase:config:generation-id) cat "$dir/generation-$name" ;;
    infobase:config:export)
        case "$standalone:$4:$5" in
            true:objects:Configuration) cp "$dir/installed-root-$name.xml" "$out/Configuration.xml" ;;
            true:info:*) exit 0 ;;
            false:info:*) cp "$dir/installed-$name.xml" "$out/ConfigDumpInfo.xml" ;;
            *) mkdir -p "$last" && cp "$dir/installed-root-$name.xml" "$last/Configuration.xml" ;;
        esac ;;
    infobase:config:extension)
        if test "$4" = delete; then
            printf 'delete:%s\n' "$name" >> "$dir/writes"
            cp "$dir/list-after-delete" "$dir/extension-list" || exit 5
            test ! -f "$dir/fail-after-delete"
            exit $?
        fi
        test "$4" = list && test -f "$dir/extension-list" || exit 2
        if test -f "$dir/extension-list-error"; then cat "$dir/extension-list-error" >&2; fi
        cat "$dir/extension-list" ;;
    infobase:config:import|infobase:config:apply)
        printf '%s:%s\n' "$3" "$name" >> "$dir/writes"
        if test "$3" = import && test -f "$dir/list-after-import"; then
            cp "$dir/list-after-import" "$dir/extension-list" || exit 5
        fi
        if test "$3" = apply; then
            if test -f "$dir/fail-$name"; then exit 4; fi
            if test -f "$dir/advance-generations"; then
                tr 0123456789abcdef 123456789abcdef0 < "$dir/generation-$name" > "$dir/next-generation"
                mv "$dir/next-generation" "$dir/generation-$name"
            fi
        fi
        if test "$4" = files; then cat > "$dir/import-files"; fi ;;
    *) exit 2 ;;
esac
"#;

fn prepare_extensions(root: &Path) -> (PathBuf, PathBuf) {
    let base = root.join("base");
    let one = root.join("one");
    let two = root.join("two");
    fs::create_dir(&base).unwrap();
    prepare(&base);
    fs::write(
        base.join("eska.toml"),
        "[project]\nname='base'\ntype='configuration'\n",
    )
    .unwrap();
    fs::write(
        base.join("src/Configuration.xml"),
        r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses"><Configuration uuid="eec8818c-9361-478d-b14f-01d342006de0"><Properties><Name>Base</Name></Properties></Configuration></MetaDataObject>"#,
    )
    .unwrap();
    fs::write(
        root.join("eska.toml"),
        "[workspace.members.probe]\nconfiguration='base'\nextensions=[{path='one', depends_on=['two']}, {path='two'}]\n",
    )
    .unwrap();
    for (member, id, name, uuid) in [
        (&one, "one", "One", "eec8818c-9361-478d-b14f-01d342006de1"),
        (&two, "two", "Two", "eec8818c-9361-478d-b14f-01d342006de2"),
    ] {
        fs::create_dir_all(member.join("src")).unwrap();
        fs::write(
            member.join("eska.toml"),
            format!("[project]\nname='{id}'\ntype='extension'\n"),
        )
        .unwrap();
        fs::write(
            member.join("src/Configuration.xml"),
            format!(
                r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses"><Configuration uuid="{uuid}"><Properties><Name>{name}</Name><ConfigurationExtensionPurpose>Customization</ConfigurationExtensionPurpose></Properties></Configuration></MetaDataObject>"#
            ),
        )
        .unwrap();
        fs::write(member.join("src/Module.bsl"), "A = 1;").unwrap();
        fs::copy(
            member.join("src/Configuration.xml"),
            base.join(format!("installed-root-{name}.xml")),
        )
        .unwrap();
        fs::write(
            base.join(format!("installed-{name}.xml")),
            format!(
                r#"<ConfigDumpInfo xmlns="http://v8.1c.ru/8.3/xcf/dumpinfo"><ConfigVersions><Metadata name="Configuration.{name}" id="{uuid}"/></ConfigVersions></ConfigDumpInfo>"#
            ),
        )
        .unwrap();
    }
    fs::write(base.join("ibcmd"), EXTENSION_IBCMD).unwrap();
    for (name, digit) in [("base", "0"), ("One", "1"), ("Two", "2")] {
        fs::write(base.join(format!("generation-{name}")), digit.repeat(40)).unwrap();
    }
    (base, one)
}

fn apply_application(root: &Path, lang: &str, args: &[&str]) -> (Output, Value) {
    let mut command = vec!["--application", "probe"];
    command.extend_from_slice(args);
    apply(root, lang, &command)
}

fn extension_record(name: &str) -> String {
    format!(
        "name : \"{name}\"\nversion : \nactive : yes\npurpose : customization\nsafe-mode : yes\nsecurity-profile-name : \nunsafe-action-protection : yes\nused-in-distributed-infobase : no\nscope : infobase\nhash-sum : \"AAAAAAAAAAAAAAAAAAAAAAAAAAA=\"\n"
    )
}

fn remove_extension(root: &Path, lang: &str, args: &[&str]) -> (Output, Value) {
    extension_operation(root, lang, "remove", args)
}

fn extension_operation(root: &Path, lang: &str, action: &str, args: &[&str]) -> (Output, Value) {
    let output = Command::new(env!("CARGO_BIN_EXE_eska-build"))
        .current_dir(root)
        .env("TMPDIR", root)
        .args(["--lang", lang, "extension", action, "--format", "json"])
        .args(args)
        .output()
        .unwrap();
    let value = serde_json::from_slice(&output.stdout).unwrap();
    (output, value)
}

#[test]
fn extension_install_checks_the_catalog_dependencies_and_installed_identities() {
    let fixture = TestDir::new();
    let (base, one) = prepare_extensions(&fixture.0);
    let inventory = base.join("extension-list");
    let install = |lang, args: &[&str]| extension_operation(&one, lang, "install", args);
    fs::write(
        &inventory,
        extension_record("One") + &extension_record("Two"),
    )
    .unwrap();
    let (output, installed) = install("en-US", &[]);
    assert!(!output.status.success());
    assert_eq!(installed["error"]["code"], "extension_already_installed");
    let (output, prod) = install("ru-RU", &["--profile", "prod"]);
    assert!(!output.status.success());
    assert_eq!(prod["error"]["code"], "forbidden_action");

    let dependency = base.join("installed-Two.xml");
    let metadata = fs::read(&dependency).unwrap();
    fs::remove_file(&dependency).unwrap();
    fs::write(&inventory, "").unwrap();
    assert_eq!(
        install("ru-RU", &[]).1["error"],
        serde_json::json!({"code":"extension_not_installed","extension":"Two"})
    );
    fs::write(&dependency, metadata).unwrap();
    let alias = fs::read_to_string(base.join("installed-One.xml"))
        .unwrap()
        .replace("Configuration.One", "Configuration.Alias");
    fs::write(base.join("installed-Alias.xml"), alias).unwrap();
    fs::write(
        &inventory,
        extension_record("Two") + &extension_record("Alias"),
    )
    .unwrap();
    assert_eq!(
        install("en-US", &[]).1["error"],
        serde_json::json!({"code":"extension_uuid_in_use","extension":"Alias"})
    );

    fs::write(&inventory, extension_record("Two")).unwrap();
    let (output, preview) = install("en-US", &[]);
    assert!(output.status.success(), "{preview}");
    assert_eq!(preview, install("ru-RU", &[]).1);
    assert_eq!(
        preview["plan"]["dependency_generations"]["Two"],
        "2".repeat(40)
    );
    assert_eq!(
        preview["plan"]["import_files"],
        serde_json::json!(["Configuration.xml", "Module.bsl"])
    );
    let token = preview["plan"]["confirmation"].as_str().unwrap();
    let module = one.join("src/Module.bsl");
    fs::write(&module, "A = 2;").unwrap();
    assert_eq!(
        install("en-US", &["--confirm", token]).1["error"]["code"],
        "stale_preview"
    );
    assert!(!base.join("writes").exists());
    fs::write(&module, "A = 1;").unwrap();
    fs::write(
        base.join("list-after-import"),
        extension_record("Two") + &extension_record("One"),
    )
    .unwrap();
    let (output, installed) = install("ru-RU", &["--confirm", token]);
    assert!(output.status.success(), "{installed}");
    assert_eq!(installed["status"], "installed");
    assert_eq!(
        fs::read_to_string(base.join("writes")).unwrap(),
        "import:One\napply:One\n"
    );
    assert_eq!(apply(&one, "ru-RU", &[]).1["plan"]["mode"], "unchanged");
}

#[test]
fn failed_extension_install_can_be_completed_by_explicit_full_apply() {
    let fixture = TestDir::new();
    let (base, one) = prepare_extensions(&fixture.0);
    fs::write(base.join("extension-list"), extension_record("Two")).unwrap();
    fs::write(
        base.join("list-after-import"),
        extension_record("Two") + &extension_record("One"),
    )
    .unwrap();
    fs::write(base.join("fail-One"), "").unwrap();
    let install = |args: &[&str]| extension_operation(&one, "en-US", "install", args);
    let (_, preview) = install(&[]);
    let token = preview["plan"]["confirmation"].as_str().unwrap();
    let (output, failed) = install(&["--confirm", token]);
    assert!(!output.status.success());
    assert_eq!(failed["error"]["code"], "apply_failed");
    assert_eq!(
        install(&[]).1["error"]["code"],
        "extension_installation_incomplete"
    );
    assert_eq!(
        apply(&one, "en-US", &[]).1["error"]["code"],
        "incomplete_apply"
    );
    fs::remove_file(base.join("fail-One")).unwrap();
    initialize(&one);
    assert_eq!(apply(&one, "en-US", &[]).1["plan"]["mode"], "unchanged");
    assert_eq!(
        install(&[]).1["error"]["code"],
        "extension_already_installed"
    );
}

#[test]
fn extension_removal_proves_identity_dependencies_and_current_native_contents() {
    let fixture = TestDir::new();
    let (base, one) = prepare_extensions(&fixture.0);
    let two = fixture.0.join("two");
    let inventory = base.join("extension-list");
    fs::write(
        &inventory,
        extension_record("One") + &extension_record("Two"),
    )
    .unwrap();
    fs::write(base.join("list-after-delete"), extension_record("Two")).unwrap();

    let (output, denied) = remove_extension(&two, "ru-RU", &[]);
    assert!(!output.status.success());
    assert_eq!(
        denied["error"],
        serde_json::json!({"code":"extension_has_dependent","dependent":"One"})
    );
    let (output, prod) = remove_extension(&one, "en-US", &["--profile", "prod"]);
    assert!(!output.status.success());
    assert_eq!(prod["error"]["code"], "forbidden_action");

    let (output, preview) = remove_extension(&one, "en-US", &[]);
    assert!(output.status.success(), "{preview}");
    assert_eq!(preview, remove_extension(&one, "ru-RU", &[]).1);
    assert_eq!(preview["plan"]["extension"]["name"], "One");
    let token = preview["plan"]["confirmation"].as_str().unwrap();
    let (output, refused) = remove_extension(&one, "ru-RU", &["--confirm", token]);
    assert!(!output.status.success());
    assert_eq!(refused["error"]["code"], "force_required");

    let descriptor = base.join("installed-root-One.xml");
    let original = fs::read_to_string(&descriptor).unwrap();
    fs::write(
        &descriptor,
        original.replace(
            "<Name>One</Name>",
            "<Name>One</Name><Comment>External edit</Comment>",
        ),
    )
    .unwrap();
    let (output, stale) = remove_extension(&one, "en-US", &["--confirm", token, "--force"]);
    assert!(!output.status.success());
    assert_eq!(stale["error"]["code"], "stale_preview");
    assert!(!base.join("writes").exists());

    fs::write(&descriptor, original).unwrap();
    let lock = fs::File::create(base.join("test-base/.eska-apply.lock")).unwrap();
    lock.try_lock().unwrap();
    let (output, busy) = remove_extension(&one, "en-US", &["--confirm", token, "--force"]);
    assert!(!output.status.success());
    assert_eq!(busy["error"]["code"], "busy");
    drop(lock);
    let (output, removed) = remove_extension(&one, "ru-RU", &["--confirm", token, "--force"]);
    assert!(output.status.success(), "{removed}");
    assert_eq!(removed["status"], "removed");
    assert_eq!(
        fs::read_to_string(base.join("writes")).unwrap(),
        "delete:One\n"
    );
    assert_eq!(
        fs::read_to_string(inventory).unwrap(),
        extension_record("Two")
    );
}

#[test]
fn extension_removal_finalizes_a_platform_failure_after_deletion() {
    let fixture = TestDir::new();
    let (base, one) = prepare_extensions(&fixture.0);
    initialize(&one);
    fs::remove_file(base.join("writes")).unwrap();
    fs::write(
        base.join("extension-list"),
        extension_record("One") + &extension_record("Two"),
    )
    .unwrap();
    fs::write(base.join("list-after-delete"), extension_record("Two")).unwrap();
    fs::write(base.join("fail-after-delete"), "").unwrap();
    let (_, preview) = remove_extension(&one, "en-US", &[]);
    let token = preview["plan"]["confirmation"].as_str().unwrap();
    let (output, failed) = remove_extension(&one, "en-US", &["--confirm", token, "--force"]);
    assert!(!output.status.success());
    assert_eq!(failed["error"]["code"], "remove_failed");

    let (output, recovery) = remove_extension(&one, "en-US", &[]);
    assert!(output.status.success(), "{recovery}");
    assert!(recovery["plan"]["extension_generation"].is_null());
    assert_eq!(recovery["plan"]["pending_operation"], true);
    let token = recovery["plan"]["confirmation"].as_str().unwrap();
    let (output, recovered) = remove_extension(&one, "ru-RU", &["--confirm", token, "--force"]);
    assert!(output.status.success(), "{recovered}");
    assert_eq!(output.stderr, [] as [u8; 0]);
    assert_eq!(
        fs::read_to_string(base.join("writes")).unwrap(),
        "delete:One\n"
    );
    assert!(fs::read_dir(base.join(".eska")).unwrap().all(|entry| {
        let path = entry.unwrap().path();
        !matches!(
            path.extension().and_then(|ext| ext.to_str()),
            Some("pending" | "json")
        )
    }));
    assert_eq!(
        remove_extension(&one, "en-US", &[]).1["error"]["code"],
        "extension_not_installed"
    );
}

#[test]
fn apply_application_orders_components_and_resumes_after_partial_success() {
    let root = TestDir::new();
    let root = &root.0;
    let (base, one) = prepare_extensions(root);
    let two = root.join("two");
    fs::write(base.join("advance-generations"), "").unwrap();
    let writes = base.join("writes");
    let (output, prod) = apply_application(root, "ru-RU", &["--profile", "prod", "--initialize"]);
    assert!(!output.status.success());
    assert_eq!(prod["error"]["code"], "forbidden_action");
    assert!(!writes.exists());
    let (_, blocked) = apply_application(root, "en-US", &[]);
    assert!(blocked["plan"]["confirmation"].is_null());
    assert_eq!(
        blocked["plan"]["components"][0]["review"]["reason"],
        "baseline_required"
    );

    let (output, initial) = apply_application(root, "en-US", &["--initialize"]);
    assert!(output.status.success(), "{initial}");
    assert_eq!(
        initial,
        apply_application(root, "ru-RU", &["--initialize"]).1
    );
    let token = initial["plan"]["confirmation"].as_str().unwrap();
    let (output, applied) = apply_application(root, "en-US", &["--initialize", "--confirm", token]);
    assert!(output.status.success(), "{applied}");
    assert_eq!(
        fs::read_to_string(&writes).unwrap(),
        "import:base\napply:base\nimport:Two\napply:Two\nimport:One\napply:One\n"
    );
    let (_, unchanged) = apply_application(root, "en-US", &["--initialize"]);
    assert!(unchanged["plan"]["confirmation"].is_null());
    assert_eq!(
        unchanged["plan"]["components"][1]["plan"]["mode"],
        "unchanged"
    );

    fs::remove_file(&writes).unwrap();
    for member in [&base, &one, &two] {
        fs::write(member.join("src/Module.bsl"), "A = 2;").unwrap();
    }
    let (_, preview) = apply_application(root, "en-US", &[]);
    let token = preview["plan"]["confirmation"].as_str().unwrap();
    fs::write(one.join("src/Module.bsl"), "A = 3;").unwrap();
    let (output, stale) = apply_application(root, "en-US", &["--confirm", token]);
    assert!(!output.status.success());
    assert_eq!(stale["error"]["code"], "stale_preview");
    assert!(!writes.exists());

    let failure = base.join("fail-Two");
    fs::write(&failure, "").unwrap();
    let (_, preview) = apply_application(root, "en-US", &[]);
    let token = preview["plan"]["confirmation"].as_str().unwrap();
    let (output, failed) = apply_application(root, "en-US", &["--confirm", token]);
    assert!(!output.status.success());
    assert_eq!(failed["error"]["code"], "apply_failed");
    assert_eq!(failed["error"]["component"], "two");
    assert_eq!(
        failed["outcomes"],
        serde_json::json!([
            {"member":"base","status":"applied"},
            {"member":"two","status":"failed"},
            {"member":"one","status":"not_started"}
        ])
    );

    fs::remove_file(failure).unwrap();
    let (_, blocked) = apply_application(root, "en-US", &[]);
    assert_eq!(
        blocked["plan"]["components"][1]["review"]["reason"],
        "incomplete"
    );
    assert!(blocked["plan"]["confirmation"].is_null());
    let (_, recovery) = apply_application(root, "en-US", &["--initialize"]);
    let components = &recovery["plan"]["components"];
    assert_eq!(components[0]["plan"]["mode"], "unchanged");
    assert_eq!(components[1]["plan"]["mode"], "initialize");
    assert_eq!(components[2]["plan"]["mode"], "incremental");
    let token = recovery["plan"]["confirmation"].as_str().unwrap();
    let (output, resumed) = apply_application(root, "en-US", &["--initialize", "--confirm", token]);
    assert!(output.status.success(), "{resumed}");
    assert_eq!(
        fs::read_to_string(writes).unwrap(),
        "import:base\napply:base\nimport:Two\napply:Two\nimport:Two\napply:Two\nimport:One\napply:One\n"
    );
}

#[test]
fn apply_extension_uses_the_base_profile_and_revalidates_native_identity_and_dependencies() {
    let root = TestDir::new();
    let (base, one) = prepare_extensions(&root.0);
    let (output, initial) = apply(&one, "en-US", &["--initialize"]);
    assert!(output.status.success(), "{initial}");
    assert_eq!(apply(&one, "ru-RU", &["--initialize"]).1, initial);
    assert_eq!(initial["plan"]["extension"]["name"], "One");
    assert_eq!(
        initial["plan"]["launch"]["project_dir"],
        base.to_str().unwrap()
    );
    assert_eq!(
        initial["plan"]["extension"]["uuid"],
        "eec8818c-9361-478d-b14f-01d342006de1"
    );
    let inspection = &initial["plan"]["inspection"];
    assert_eq!(inspection["configuration_generation"], "0".repeat(40));
    assert_eq!(inspection["dependency_generations"]["Two"], "2".repeat(40));
    let token = initial["plan"]["confirmation"].as_str().unwrap();
    let (output, wrong_target) = apply(
        &root.0.join("two"),
        "en-US",
        &["--initialize", "--confirm", token],
    );
    assert!(!output.status.success());
    assert_eq!(wrong_target["error"]["code"], "stale_preview");

    fs::write(base.join("generation-Two"), "3".repeat(40)).unwrap();
    let (output, stale) = apply(&one, "en-US", &["--initialize", "--confirm", token]);
    assert!(!output.status.success());
    assert_eq!(stale["error"]["code"], "stale_preview");
    assert!(!base.join("writes").exists());
    initialize(&one);
    assert!(!one.join(".eska").exists());

    fs::write(one.join("src/Module.bsl"), "A = 2;").unwrap();
    let (_, incremental) = apply(&one, "en-US", &[]);
    assert_eq!(incremental["plan"]["mode"], "incremental");
    assert_eq!(incremental["plan"]["import_files"][0], "Module.bsl");
    let token = incremental["plan"]["confirmation"].as_str().unwrap();
    let descriptor = base.join("installed-Two.xml");
    let verified = fs::read_to_string(&descriptor).unwrap();
    fs::write(&descriptor, verified.replace("6de2", "6de3")).unwrap();
    let (output, mismatch) = apply(&one, "en-US", &["--confirm", token]);
    assert!(!output.status.success());
    assert_eq!(mismatch["error"]["code"], "extension_identity_mismatch");
    let writes = base.join("writes");
    assert_eq!(
        fs::read_to_string(&writes).unwrap(),
        "import:One\napply:One\n"
    );
    fs::write(&descriptor, verified).unwrap();
    assert!(
        apply(&one, "en-US", &["--confirm", token])
            .0
            .status
            .success()
    );
    assert_eq!(
        fs::read_to_string(writes).unwrap(),
        "import:One\napply:One\nimport:One\napply:One\n"
    );
}

#[test]
fn apply_distinguishes_absent_extensions_from_failed_inspection() {
    let root = TestDir::new();
    let (base, one) = prepare_extensions(&root.0);
    let inventory = base.join("extension-list");
    let two = base.join("installed-Two.xml");
    let original = fs::read(&two).unwrap();
    fs::remove_file(&two).unwrap();
    fs::write(&inventory, extension_record("One")).unwrap();
    let (en, absent) = apply(&one, "en-US", &[]);
    let (ru, localized) = apply(&one, "ru-RU", &[]);
    assert!(!en.status.success() && !ru.status.success());
    assert_eq!(absent, localized);
    assert_eq!(
        absent["error"],
        serde_json::json!({"code":"extension_not_installed","extension":"Two"})
    );
    let en = String::from_utf8(en.stderr).unwrap();
    let ru = String::from_utf8(ru.stderr).unwrap();
    assert!(en.contains("Two") && en.contains("is not installed"));
    assert!(ru.contains("Two") && ru.contains("отсутствует"));
    let (output, application) = apply_application(&root.0, "en-US", &[]);
    assert!(!output.status.success());
    assert_eq!(
        application["error"],
        serde_json::json!({"code":"extension_not_installed","extension":"Two","component":"two"})
    );

    for listed in [extension_record("Two"), "name : \"One\"\n".to_owned()] {
        fs::write(&inventory, listed).unwrap();
        assert_eq!(
            apply(&one, "en-US", &[]).1["error"]["code"],
            "extension_unavailable"
        );
    }
    fs::write(&inventory, "").unwrap();
    let error = base.join("extension-list-error");
    fs::write(&error, "platform diagnostic").unwrap();
    assert_eq!(
        apply(&one, "en-US", &[]).1["error"]["code"],
        "extension_unavailable"
    );
    fs::remove_file(error).unwrap();
    fs::write(two, original).unwrap();
    fs::remove_file(base.join("installed-One.xml")).unwrap();
    assert_eq!(
        apply(&one, "en-US", &["--initialize"]).1["error"]["extension"],
        "One"
    );
    assert!(!base.join("writes").exists());
}

#[test]
fn apply_extension_checks_the_standalone_configuration_object() {
    let root = TestDir::new();
    let (base, one) = prepare_extensions(&root.0);
    let settings = base.join(".eska/settings_local.toml");
    let original = fs::read_to_string(&settings).unwrap();
    fs::write(
        settings,
        original.replace(
            "kind='file'\npath='test-base'",
            "kind='standalone'\nurl='http://127.0.0.1:8314'\nname='eska-test'\nadmin_pid=1",
        ),
    )
    .unwrap();
    let (output, plan) = apply(&one, "en-US", &["--initialize"]);
    assert!(output.status.success(), "{plan}");
    let token = plan["plan"]["confirmation"].as_str().unwrap();

    let installed = base.join("installed-root-One.xml");
    let descriptor = fs::read_to_string(&installed).unwrap();
    fs::write(
        &installed,
        descriptor.replace("<Name>One</Name>", "<Name>Wrong</Name>"),
    )
    .unwrap();
    let (output, mismatch) = apply(&one, "en-US", &["--initialize", "--confirm", token]);
    assert!(!output.status.success());
    assert_eq!(mismatch["error"]["code"], "extension_identity_mismatch");
    assert!(!base.join("writes").exists());

    fs::write(installed, descriptor).unwrap();
    assert!(
        apply(&one, "en-US", &["--initialize", "--confirm", token])
            .0
            .status
            .success()
    );
}

#[test]
fn apply_extension_imports_only_an_existing_role_descriptor_without_resources() {
    let root = TestDir::new();
    let (base, one) = prepare_extensions(&root.0);
    let roles = one.join("src/Roles");
    fs::create_dir(&roles).unwrap();
    let role = roles.join("One_DefaultRole.xml");
    let descriptor = r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses"><Role uuid="97bcf1fc-5482-4ff0-b651-876c772bd338"><Properties><Name>One_DefaultRole</Name><Comment/></Properties></Role></MetaDataObject>"#;
    fs::write(&role, descriptor).unwrap();
    initialize(&one);

    let edited = descriptor.replace("<Comment/>", "<Comment>Updated</Comment>");
    fs::write(&role, &edited).unwrap();
    let (output, incremental) = apply(&one, "en-US", &[]);
    assert!(output.status.success(), "{incremental}");
    assert_eq!(incremental["plan"]["mode"], "incremental");
    assert_eq!(
        incremental["plan"]["import_files"],
        serde_json::json!(["Roles/One_DefaultRole.xml"])
    );
    let token = incremental["plan"]["confirmation"].as_str().unwrap();
    assert!(
        apply(&one, "en-US", &["--confirm", token])
            .0
            .status
            .success()
    );
    assert_eq!(
        fs::read_to_string(base.join("import-files")).unwrap(),
        "Roles/One_DefaultRole.xml\n"
    );
    fs::write(&role, edited.replace("72bd338", "72bd339")).unwrap();
    let (_, replaced) = apply(&one, "en-US", &[]);
    assert_eq!(replaced["plan"]["mode"], "unsupported");
    assert!(replaced["plan"]["confirmation"].is_null());

    fs::write(&role, &edited).unwrap();
    let resources = roles.join("One_DefaultRole/Ext");
    fs::create_dir_all(&resources).unwrap();
    fs::write(resources.join("Rights.xml"), "<Rights/>").unwrap();
    initialize(&one);
    fs::write(&role, descriptor).unwrap();
    let (_, with_resources) = apply(&one, "en-US", &[]);
    assert_eq!(with_resources["plan"]["mode"], "unsupported");
}

#[test]
fn apply_extension_groups_owned_role_changes_and_keeps_the_default_role() {
    let root = TestDir::new();
    let (_, one) = prepare_extensions(&root.0);
    let source = one.join("src");
    let roles = source.join("Roles");
    fs::create_dir(&roles).unwrap();
    let configuration = source.join("Configuration.xml");
    let original = fs::read_to_string(&configuration)
        .unwrap()
        .replace(
            "</Properties>",
            r#"<DefaultRoles><xr:Item xmlns:xr="http://v8.1c.ru/8.3/xcf/readable">Role.One_Default</xr:Item></DefaultRoles></Properties>"#,
        );
    let with_roles = |additional: &str| {
        original.replace(
            "</Configuration>",
            &format!(
                "<ChildObjects><Role>One_Default</Role>{additional}</ChildObjects></Configuration>"
            ),
        )
    };
    let role = |name, uuid| {
        format!(
            r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses"><Role uuid="{uuid}"><Properties><Name>{name}</Name><Comment/></Properties></Role></MetaDataObject>"#
        )
    };
    let default_uuid = "97bcf1fc-5482-4ff0-b651-876c772bd338";
    let uuid = "97bcf1fc-5482-4ff0-b651-876c772bd339";
    let added = roles.join("One_Added.xml");
    let renamed = roles.join("One_Renamed.xml");
    fs::write(
        roles.join("One_Default.xml"),
        role("One_Default", default_uuid),
    )
    .unwrap();
    fs::write(&configuration, with_roles("")).unwrap();
    initialize(&one);

    let root_with_added = with_roles("<Role>One_Added</Role>");
    let added_role = role("One_Added", uuid);
    fs::write(&configuration, &root_with_added).unwrap();
    fs::write(
        &added,
        added_role.replace("<Comment/>", "<ObjectBelonging>Adopted</ObjectBelonging>"),
    )
    .unwrap();
    assert_eq!(apply(&one, "en-US", &[]).1["plan"]["mode"], "unsupported");
    fs::write(&added, &added_role).unwrap();
    let rights = roles.join("One_Added/Ext");
    fs::create_dir_all(&rights).unwrap();
    fs::write(rights.join("Rights.xml"), "<Rights/>").unwrap();
    assert_eq!(apply(&one, "en-US", &[]).1["plan"]["mode"], "unsupported");
    fs::remove_dir_all(roles.join("One_Added")).unwrap();

    for (operation, name, previous, descriptor) in [
        ("added", "One_Added", None, "Roles/One_Added.xml"),
        (
            "renamed",
            "One_Renamed",
            Some("One_Added"),
            "Roles/One_Renamed.xml",
        ),
        ("removed", "One_Renamed", None, "Roles/One_Default.xml"),
    ] {
        if operation == "renamed" {
            fs::remove_file(&added).unwrap();
            fs::write(&renamed, role("One_Renamed", uuid)).unwrap();
            fs::write(&configuration, with_roles("<Role>One_Renamed</Role>")).unwrap();
        } else if operation == "removed" {
            fs::remove_file(&renamed).unwrap();
            fs::write(&configuration, with_roles("")).unwrap();
        }
        let (output, preview) = apply(&one, "en-US", &[]);
        assert!(output.status.success(), "{preview}");
        assert_eq!(preview, apply(&one, "ru-RU", &[]).1);
        let plan = &preview["plan"];
        assert_eq!(plan["mode"], "incremental");
        assert_eq!(
            plan["import_files"],
            serde_json::json!(["Configuration.xml", descriptor])
        );
        let group = &plan["object_changes"][0];
        assert_eq!(group["kind"], "role");
        assert_eq!(group["operation"], operation);
        assert_eq!(group["name"], name);
        assert_eq!(group["previous_name"], serde_json::json!(previous));
        let token = plan["confirmation"].as_str().unwrap();
        assert!(
            apply(&one, "ru-RU", &["--confirm", token])
                .0
                .status
                .success()
        );
    }
    assert_eq!(apply(&one, "en-US", &[]).1["plan"]["mode"], "unchanged");
    fs::remove_file(roles.join("One_Default.xml")).unwrap();
    fs::write(
        &configuration,
        with_roles("").replace("<Role>One_Default</Role>", ""),
    )
    .unwrap();
    assert_eq!(apply(&one, "en-US", &[]).1["plan"]["mode"], "unsupported");
}

#[test]
fn apply_extension_groups_common_module_and_code_by_uuid() {
    let root = TestDir::new();
    let (_, one) = prepare_extensions(&root.0);
    let source = one.join("src");
    let configuration = source.join("Configuration.xml");
    let original = fs::read_to_string(&configuration).unwrap().replace(
        "</Properties>",
        r#"<DefaultRoles><xr:Item xmlns:xr="http://v8.1c.ru/8.3/xcf/readable">Role.One_Default</xr:Item></DefaultRoles></Properties>"#,
    );
    let write_root = |module: &str| {
        fs::write(
            &configuration,
            original.replace(
                "</Configuration>",
                &format!(
                    "<ChildObjects><Role>One_Default</Role>{module}</ChildObjects></Configuration>"
                ),
            ),
        )
        .unwrap();
    };
    fs::create_dir(source.join("Roles")).unwrap();
    fs::write(
        source.join("Roles/One_Default.xml"),
        r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses"><Role uuid="97bcf1fc-5482-4ff0-b651-876c772bd338"><Properties><Name>One_Default</Name></Properties></Role></MetaDataObject>"#,
    )
    .unwrap();
    write_root("");
    initialize(&one);

    let modules = source.join("CommonModules");
    let added = modules.join("One_Added");
    let renamed = modules.join("One_Renamed");
    let xml = r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses"><CommonModule uuid="97bcf1fc-5482-4ff0-b651-876c772bd339"><Properties><Name>One_Added</Name><Server>true</Server></Properties></CommonModule></MetaDataObject>"#;
    fs::create_dir_all(added.join("Ext")).unwrap();
    fs::write(added.with_extension("xml"), xml).unwrap();
    write_root("<CommonModule>One_Added</CommonModule>");
    assert_eq!(apply(&one, "en-US", &[]).1["plan"]["mode"], "unsupported");
    fs::write(added.join("Ext/Module.bsl"), "A = 1;").unwrap();
    fs::write(
        added.with_extension("xml"),
        xml.replace(
            "<Server>",
            "<ObjectBelonging>Adopted</ObjectBelonging><Server>",
        ),
    )
    .unwrap();
    assert_eq!(apply(&one, "en-US", &[]).1["plan"]["mode"], "unsupported");
    fs::write(added.with_extension("xml"), xml).unwrap();

    for (operation, name, previous) in [
        ("added", "One_Added", None),
        ("renamed", "One_Renamed", Some("One_Added")),
        ("removed", "One_Renamed", None),
    ] {
        if operation == "renamed" {
            fs::remove_file(added.with_extension("xml")).unwrap();
            fs::rename(&added, &renamed).unwrap();
            fs::write(
                renamed.with_extension("xml"),
                xml.replace("One_Added", name),
            )
            .unwrap();
            write_root("<CommonModule>One_Renamed</CommonModule>");
        } else if operation == "removed" {
            fs::remove_file(renamed.with_extension("xml")).unwrap();
            fs::remove_dir_all(&renamed).unwrap();
            write_root("");
        }
        let (output, preview) = apply(&one, "en-US", &[]);
        assert!(output.status.success(), "{preview}");
        let plan = &preview["plan"];
        assert_eq!(plan["mode"], "incremental");
        let expected = if operation == "removed" {
            serde_json::json!(["Configuration.xml", "Roles/One_Default.xml"])
        } else {
            serde_json::json!([
                "Configuration.xml",
                format!("CommonModules/{name}.xml"),
                format!("CommonModules/{name}/Ext/Module.bsl")
            ])
        };
        assert_eq!(plan["import_files"], expected);
        let group = &plan["object_changes"][0];
        assert_eq!(group["kind"], "common_module");
        assert_eq!(group["operation"], operation);
        assert_eq!(group["previous_name"], serde_json::json!(previous));
        let token = plan["confirmation"].as_str().unwrap();
        assert!(
            apply(&one, "ru-RU", &["--confirm", token])
                .0
                .status
                .success()
        );
    }
    assert_eq!(apply(&one, "en-US", &[]).1["plan"]["mode"], "unchanged");
}

#[test]
fn apply_proves_structural_identity_and_keeps_unrelated_root_xml_out_of_the_plan() {
    let root = TestDir::new();
    let root = &root.0;
    prepare(root);
    let source = root.join("src");
    let languages = source.join("Languages");
    fs::create_dir(&languages).unwrap();
    let default = "9830bf6c-f182-4be1-9d98-642d2985cbca";
    let new = "1130bf6c-f182-4be1-9d98-642d2985cbca";
    let language = |name, uuid| {
        format!(
            r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses"><Language uuid="{uuid}"><Properties><Name>{name}</Name></Properties></Language></MetaDataObject>"#
        )
    };
    let configuration = |name, children| {
        format!(
            r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses"><Configuration uuid="{default}"><Properties><Name>{name}</Name><DefaultLanguage>Language.Default</DefaultLanguage></Properties><ChildObjects><Language>Default</Language>{children}</ChildObjects></Configuration></MetaDataObject>"#
        )
    };
    let main = source.join("Configuration.xml");
    fs::write(languages.join("Default.xml"), language("Default", default)).unwrap();
    fs::write(&main, configuration("Base", "")).unwrap();
    initialize(root);

    let added = languages.join("Added.xml");
    fs::write(&added, language("Added", default)).unwrap();
    fs::write(&main, configuration("Base", "<Language>Added</Language>")).unwrap();
    let (_, preview) = apply(root, "en-US", &[]);
    assert_eq!(preview["plan"]["mode"], "unsupported");

    fs::write(&added, language("Added", new)).unwrap();
    fs::write(&main, configuration("Other", "<Language>Added</Language>")).unwrap();
    let (_, preview) = apply(root, "en-US", &[]);
    assert_eq!(preview["plan"]["mode"], "unsupported");
    fs::write(&main, configuration("Base", "<Language>Added</Language>")).unwrap();

    for (operation, name, previous, expected) in [
        ("added", "Added", None, "Languages/Added.xml"),
        ("renamed", "Renamed", Some("Added"), "Languages/Renamed.xml"),
        ("removed", "Renamed", None, "Languages/Default.xml"),
    ] {
        if operation == "renamed" {
            fs::remove_file(&added).unwrap();
            fs::write(languages.join("Renamed.xml"), language("Renamed", new)).unwrap();
            fs::write(&main, configuration("Base", "<Language>Renamed</Language>")).unwrap();
        } else if operation == "removed" {
            fs::remove_file(languages.join("Renamed.xml")).unwrap();
            fs::write(&main, configuration("Base", "")).unwrap();
        }
        let (out, preview) = apply(root, "en-US", &[]);
        assert!(out.status.success());
        assert_eq!(preview, apply(root, "ru-RU", &[]).1);
        let plan = &preview["plan"];
        assert_eq!(plan["mode"], "incremental");
        assert_eq!(
            plan["import_files"],
            serde_json::json!(["Configuration.xml", expected])
        );
        let group = &plan["object_changes"][0];
        assert_eq!(group["kind"], "language");
        assert_eq!(group["operation"], operation);
        assert_eq!(group["name"], name);
        assert_eq!(group["previous_name"], serde_json::json!(previous));
        let token = plan["confirmation"].as_str().unwrap();
        assert!(
            apply(root, "ru-RU", &["--confirm", token])
                .0
                .status
                .success()
        );
        assert_eq!(apply(root, "en-US", &[]).1["plan"]["mode"], "unchanged");
    }
}

fn prepare_picture_apply(
    fixture: &Path,
    extension: bool,
) -> (PathBuf, PathBuf, String, &'static str) {
    if extension {
        let (base, root) = prepare_extensions(fixture);
        let source = root.join("src");
        fs::create_dir(source.join("Roles")).unwrap();
        fs::write(source.join("Roles/One_Default.xml"), r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses"><Role uuid="97bcf1fc-5482-4ff0-b651-876c772bd338"><Properties><Name>One_Default</Name></Properties></Role></MetaDataObject>"#).unwrap();
        let root_xml = fs::read_to_string(source.join("Configuration.xml")).unwrap()
        .replace("</Properties>", r#"<DefaultRoles><xr:Item xmlns:xr="http://v8.1c.ru/8.3/xcf/readable">Role.One_Default</xr:Item></DefaultRoles></Properties>"#)
        .replace("</Configuration>", "<ChildObjects><Role>One_Default</Role></ChildObjects></Configuration>");
        (base, root, root_xml, "Roles/One_Default.xml")
    } else {
        prepare(fixture);
        fs::create_dir(fixture.join("src/Languages")).unwrap();
        fs::write(fixture.join("src/Languages/Русский.xml"), include_bytes!("../../../tests/fixtures/forms/native-picture-composition/base/Languages/Русский.xml")).unwrap();
        let root_xml = include_str!(
            "../../../tests/fixtures/forms/native-picture-composition/base/Configuration.xml"
        )
        .replace("<CommonPicture>ProbeIcon</CommonPicture>", "")
        .replace("<CommonForm>ProbePicture</CommonForm>", "");
        (
            fixture.to_path_buf(),
            fixture.to_path_buf(),
            root_xml,
            "Languages/Русский.xml",
        )
    }
}

fn confirm_picture_plan(
    base: &Path,
    root: &Path,
    expected: &[String],
    operation: Option<(&str, &str, Option<&str>)>,
) {
    let (output, preview) = apply(root, "en-US", &[]);
    assert!(output.status.success(), "{preview}");
    assert_eq!(preview, apply(root, "ru-RU", &[]).1);
    let plan = &preview["plan"];
    assert_eq!(plan["mode"], "incremental", "{plan}");
    assert_eq!(plan["import_files"], serde_json::json!(expected));
    if let Some((operation, name, previous)) = operation {
        assert_eq!(plan["object_changes"][0]["kind"], "common_picture");
        assert_eq!(plan["object_changes"][0]["operation"], operation);
        assert_eq!(plan["object_changes"][0]["name"], name);
        assert_eq!(
            plan["object_changes"][0]["previous_name"],
            serde_json::json!(previous)
        );
    }
    let token = plan["confirmation"].as_str().unwrap();
    assert!(
        apply(root, "ru-RU", &["--confirm", token])
            .0
            .status
            .success()
    );
    assert_eq!(
        fs::read_to_string(base.join("import-files")).unwrap(),
        expected.join("\n") + "\n"
    );
    assert_eq!(apply(root, "en-US", &[]).1["plan"]["mode"], "unchanged");
}

const TEST_PICTURE_SVG: &str = include_str!(
    "../../../tests/fixtures/forms/native-picture-composition/base/CommonPictures/ProbeIcon/Ext/Picture/Picture.svg"
);

fn picture_paths(name: &str) -> [String; 3] {
    [
        format!("CommonPictures/{name}.xml"),
        format!("CommonPictures/{name}/Ext/Picture.xml"),
        format!("CommonPictures/{name}/Ext/Picture/Picture.svg"),
    ]
}

fn write_test_picture(source: &Path, name: &str) {
    let original = include_str!(
        "../../../tests/fixtures/forms/native-picture-composition/base/CommonPictures/ProbeIcon.xml"
    );
    let package = include_bytes!(
        "../../../tests/fixtures/forms/native-picture-composition/base/CommonPictures/ProbeIcon/Ext/Picture.xml"
    );

    let [owner, wrapper, payload] = picture_paths(name).map(|path| source.join(path));
    fs::create_dir_all(payload.parent().unwrap()).unwrap();
    fs::write(owner, original.replace("ProbeIcon", name)).unwrap();
    fs::write(wrapper, package).unwrap();
    fs::write(payload, TEST_PICTURE_SVG).unwrap();
}

fn change_picture_payload(source: &Path, name: &str, file: &str, contents: &[u8]) -> [String; 2] {
    let [_, package, svg] = picture_paths(name);
    let payload = svg.replace("Picture.svg", file);
    fs::write(source.join(&payload), contents).unwrap();
    let path = source.join(&package);
    let xml = fs::read_to_string(&path).unwrap();
    fs::write(path, xml.replace("Picture.svg", file)).unwrap();
    [package, payload]
}

#[test]
fn apply_reviews_and_imports_a_complete_common_picture() {
    for extension in [false, true] {
        let fixture = TestDir::new();
        let (base, root, original_root, anchor) = prepare_picture_apply(&fixture.0, extension);
        let source = root.join("src");
        let write_root = |name: Option<&str>| {
            let entry = name.map_or_else(String::new, |name| {
                format!("<CommonPicture>{name}</CommonPicture>")
            });
            fs::write(
                source.join("Configuration.xml"),
                original_root.replace("</ChildObjects>", &format!("{entry}</ChildObjects>")),
            )
            .unwrap();
        };
        write_root(None);
        initialize(&root);

        let name = if extension { "One_Icon" } else { "Icon" };
        let renamed = if extension {
            "One_RenamedIcon"
        } else {
            "RenamedIcon"
        };
        let remove_picture = |name: &str| {
            let owner = source.join(&picture_paths(name)[0]);
            fs::remove_file(&owner).unwrap();
            fs::remove_dir_all(owner.with_extension("")).unwrap();
        };
        write_root(Some(name));
        write_test_picture(&source, name);
        let [owner, wrapper, payload] = picture_paths(name);
        fs::remove_file(source.join(&payload)).unwrap();
        assert_eq!(apply(&root, "en-US", &[]).1["plan"]["mode"], "unsupported");
        write_test_picture(&source, name);
        if extension {
            let path = source.join(&owner);
            let xml = fs::read_to_string(&path).unwrap();
            fs::write(
                &path,
                xml.replace(
                    "<Properties>",
                    "<Properties><ObjectBelonging>Adopted</ObjectBelonging>",
                ),
            )
            .unwrap();
            assert_eq!(apply(&root, "en-US", &[]).1["plan"]["mode"], "unsupported");
            fs::write(&path, xml).unwrap();
        }
        let structural = |name: &str| {
            std::iter::once("Configuration.xml".to_owned())
                .chain(picture_paths(name))
                .collect::<Vec<_>>()
        };
        confirm_picture_plan(&base, &root, &structural(name), Some(("added", name, None)));

        let changed_svg = TEST_PICTURE_SVG.replace("#E02020", "#104090");
        fs::write(source.join(&payload), changed_svg).unwrap();
        confirm_picture_plan(&base, &root, &picture_paths(name)[1..], None);
        let path = source.join(&wrapper);
        let wrapper = fs::read_to_string(&path).unwrap();
        fs::write(&path, wrapper.replace("Picture.svg", "../Picture.svg")).unwrap();
        assert_eq!(apply(&root, "en-US", &[]).1["plan"]["mode"], "unsupported");
        fs::write(&path, wrapper).unwrap();
        let path = source.join(&owner);
        let descriptor = fs::read_to_string(&path).unwrap();
        let descriptor = descriptor.replace("<Comment/>", "<Comment>Updated picture</Comment>");
        fs::write(&path, &descriptor).unwrap();
        confirm_picture_plan(&base, &root, &picture_paths(name), None);
        fs::write(&path, descriptor.replace("44adb23b", "54adb23b")).unwrap();
        assert_eq!(apply(&root, "en-US", &[]).1["plan"]["mode"], "unsupported");
        fs::write(&path, descriptor).unwrap();

        let raster = change_picture_payload(&source, name, "Picture.png", b"PNG sample");
        assert_eq!(apply(&root, "en-US", &[]).1["plan"]["mode"], "unsupported");
        fs::remove_file(source.join(&payload)).unwrap();
        confirm_picture_plan(&base, &root, &raster, None);

        remove_picture(name);
        write_test_picture(&source, renamed);
        let [renamed_package, archive] =
            change_picture_payload(&source, renamed, "Picture.zip", b"");
        let [renamed_owner, _, renamed_svg] = picture_paths(renamed);
        fs::remove_file(source.join(&renamed_svg)).unwrap();
        write_root(Some(renamed));
        confirm_picture_plan(
            &base,
            &root,
            &[
                "Configuration.xml".to_owned(),
                renamed_owner,
                renamed_package,
                archive,
            ],
            Some(("renamed", renamed, Some(name))),
        );
        remove_picture(renamed);
        write_root(None);
        confirm_picture_plan(
            &base,
            &root,
            &["Configuration.xml".to_owned(), anchor.to_owned()],
            Some(("removed", renamed, None)),
        );
    }
}

#[test]
fn apply_transitions_a_name_mapped_borrowed_picture_without_replacing_its_identity() {
    let temp = TestDir::new();
    let (base, extension) = prepare_extensions(&temp.0);
    let source = extension.join("src");
    let root = source.join("Configuration.xml");
    let xml = fs::read_to_string(&root).unwrap().replace(
        "</Properties></Configuration>",
        "<KeepMappingToExtendedConfigurationObjectsByIDs>false</KeepMappingToExtendedConfigurationObjectsByIDs></Properties><ChildObjects><CommonPicture>ProbeIcon</CommonPicture></ChildObjects></Configuration>",
    );
    fs::write(&root, xml).unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/forms/native-picture-composition");
    let paths = picture_paths("ProbeIcon");
    let [descriptor, package, svg] = paths.each_ref().map(|path| source.join(path));
    fs::create_dir_all(svg.parent().unwrap()).unwrap();
    for path in &paths {
        fs::copy(fixture.join("second").join(path), source.join(path)).unwrap();
    }
    initialize(&extension);

    let original_svg = fs::read_to_string(&svg).unwrap();
    fs::write(&svg, original_svg.replace("#2050EE", "#A820E0")).unwrap();
    confirm_picture_plan(&base, &extension, &paths[1..], None);
    let raster = change_picture_payload(&source, "ProbeIcon", "Picture.png", b"PNG sample");
    fs::remove_file(&svg).unwrap();
    confirm_picture_plan(&base, &extension, &raster, None);
    fs::remove_file(source.join(&raster[1])).unwrap();
    assert_eq!(
        apply(&extension, "en-US", &[]).1["plan"]["mode"],
        "unsupported"
    );
    fs::remove_file(&package).unwrap();
    confirm_picture_plan(&base, &extension, &paths[..1], None);

    let inherited = fs::read_to_string(fixture.join("variants/SecondBorrowedPicture.xml")).unwrap();
    fs::write(&descriptor, inherited.replace("8f813e76", "9f813e76")).unwrap();
    assert_eq!(
        apply(&extension, "en-US", &[]).1["plan"]["mode"],
        "unsupported"
    );
    fs::write(&descriptor, inherited).unwrap();
    confirm_picture_plan(&base, &extension, &paths[..1], None);

    for path in &paths {
        fs::copy(fixture.join("second").join(path), source.join(path)).unwrap();
    }
    confirm_picture_plan(&base, &extension, &paths, None);
}

#[test]
fn apply_reviews_unchanged_form_references_before_renaming_a_picture() {
    let root = TestDir::new();
    let root = &root.0;
    prepare(root);
    let source = root.join("src");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/forms/native-picture-composition/base");
    let layout = "CommonForms/ProbePicture/Ext/Form.xml";
    for path in [
        "Configuration.xml",
        "Languages/Русский.xml",
        "CommonForms/ProbePicture.xml",
        layout,
        "CommonPictures/ProbeIcon.xml",
        "CommonPictures/ProbeIcon/Ext/Picture.xml",
        "CommonPictures/ProbeIcon/Ext/Picture/Picture.svg",
    ] {
        let destination = source.join(path);
        fs::create_dir_all(destination.parent().unwrap()).unwrap();
        fs::copy(fixture.join(path), destination).unwrap();
    }
    initialize(root);

    for path in ["Configuration.xml", "CommonPictures/ProbeIcon.xml"] {
        let path = source.join(path);
        let xml = fs::read_to_string(&path).unwrap();
        fs::write(&path, xml.replace("ProbeIcon", "RenamedIcon")).unwrap();
    }
    for suffix in ["", ".xml"] {
        fs::rename(
            source.join(format!("CommonPictures/ProbeIcon{suffix}")),
            source.join(format!("CommonPictures/RenamedIcon{suffix}")),
        )
        .unwrap();
    }
    let (_, preview) = apply(root, "en-US", &[]);
    assert_eq!(preview, apply(root, "ru-RU", &[]).1);
    assert_eq!(preview["plan"]["mode"], "unsupported");
    assert_eq!(
        preview["plan"]["picture_references"],
        serde_json::json!([layout])
    );
    assert!(preview["plan"]["confirmation"].is_null());
    assert!(!root.join("import-files").exists());

    let xml = fs::read_to_string(source.join(layout)).unwrap();
    fs::write(
        source.join(layout),
        xml.replace("CommonPicture.ProbeIcon", "CommonPicture.RenamedIcon"),
    )
    .unwrap();
    let (_, preview) = apply(root, "en-US", &[]);
    assert_eq!(preview["plan"]["mode"], "incremental", "{preview}");
    assert!(preview["plan"].get("picture_references").is_none());
    assert!(
        preview["plan"]["import_files"]
            .as_array()
            .unwrap()
            .contains(&serde_json::json!(layout))
    );
    let token = preview["plan"]["confirmation"].as_str().unwrap();
    assert!(
        apply(root, "ru-RU", &["--confirm", token])
            .0
            .status
            .success()
    );
}

#[test]
fn apply_imports_existing_metadata_properties_and_their_form_resource() {
    let root = TestDir::new();
    let root = &root.0;
    prepare(root);
    let source = root.join("src");
    let descriptor = "CommonForms/ProbeButtons.xml";
    let form = "CommonForms/ProbeButtons/Ext/Form.xml";
    let original = include_str!(
        "../../../tests/fixtures/forms/native-button-rows/source/CommonForms/ProbeButtons.xml"
    );
    fs::create_dir_all(source.join(form).parent().unwrap()).unwrap();
    fs::write(source.join(descriptor), original).unwrap();
    fs::write(source.join(form), "<Form/>").unwrap();
    initialize(root);
    let edited = original.replace("<Comment/>", "<Comment>Updated</Comment>");
    assert_ne!(edited, original);
    fs::write(source.join(descriptor), &edited).unwrap();
    fs::write(source.join(form), "<Form><Title>Updated</Title></Form>").unwrap();
    let (_, preview) = apply(root, "en-US", &[]);
    assert_eq!(preview["plan"]["mode"], "incremental");
    let token = preview["plan"]["confirmation"].as_str().unwrap();
    let (_, localized) = apply(root, "ru-RU", &[]);
    assert_eq!(preview, localized);
    let list = root.join("import-files");
    assert!(!list.exists());
    assert!(
        apply(root, "en-US", &["--confirm", token])
            .0
            .status
            .success()
    );
    let files = fs::read_to_string(&list).unwrap();
    assert_eq!(
        files.lines().collect::<std::collections::BTreeSet<_>>(),
        [descriptor, form].into_iter().collect()
    );

    let renamed = edited.replace("<Name>ProbeButtons</Name>", "<Name>Another</Name>");
    assert_ne!(renamed, edited);
    fs::write(source.join(descriptor), renamed).unwrap();
    let (_, preview) = apply(root, "en-US", &[]);
    assert_eq!(preview["plan"]["mode"], "unsupported");
    assert!(preview["plan"]["confirmation"].is_null());

    let structure = edited.replace(
        "</CommonForm>",
        "<ChildObjects><Form>NewChild</Form></ChildObjects></CommonForm>",
    );
    assert_ne!(structure, edited);
    fs::write(source.join(descriptor), structure).unwrap();
    let (_, preview) = apply(root, "en-US", &[]);
    assert_eq!(preview["plan"]["mode"], "unsupported");
}

#[test]
fn apply_reviews_and_imports_unchanged_catalog_companions_in_platform_order() {
    let root = TestDir::new();
    let root = &root.0;
    prepare(root);
    let source = root.join("src");
    let catalog = "Catalogs/ProbeOwner.xml";
    let catalog_form = "Catalogs/ProbeOwner/Forms/ProbeObject.xml";
    let catalog_layout = "Catalogs/ProbeOwner/Forms/ProbeObject/Ext/Form.xml";
    let catalog_original = include_str!(
        "../../../tests/fixtures/forms/native-owner-composition/base/Catalogs/ProbeOwner.xml"
    );
    fs::create_dir_all(source.join(catalog_layout).parent().unwrap()).unwrap();
    fs::write(source.join(catalog), catalog_original).unwrap();
    fs::write(
        source.join(catalog_form),
        include_str!(
            "../../../tests/fixtures/forms/native-owner-composition/base/Catalogs/ProbeOwner/Forms/ProbeObject.xml"
        ),
    )
    .unwrap();
    fs::write(source.join(catalog_layout), "<Form/>").unwrap();
    initialize(root);
    let list = root.join("import-files");
    fs::write(
        source.join(catalog),
        catalog_original.replace("<Comment/>", "<Comment>Catalog property</Comment>"),
    )
    .unwrap();
    let (_, preview) = apply(root, "ru-RU", &[]);
    assert_eq!(preview["plan"]["mode"], "incremental");
    assert_eq!(
        preview["plan"]["changes"],
        serde_json::json!({(catalog):"modified"})
    );
    assert_eq!(
        preview["plan"]["import_files"],
        serde_json::json!([catalog, catalog_form, catalog_layout])
    );
    let token = preview["plan"]["confirmation"].as_str().unwrap();
    assert!(
        apply(root, "en-US", &["--confirm", token])
            .0
            .status
            .success()
    );
    assert_eq!(
        fs::read_to_string(list)
            .unwrap()
            .lines()
            .collect::<Vec<_>>(),
        [catalog, catalog_form, catalog_layout]
    );
}

#[test]
fn apply_reports_saved_source_and_database_changes_independently() {
    let root = TestDir::new();
    let root = &root.0;
    let module = prepare(root);

    let (output, no_baseline) = apply(root, "en-US", &[]);
    assert!(!output.status.success());
    assert_eq!(no_baseline["error"]["code"], "baseline_required");
    assert_eq!(
        no_baseline["review"]["inspection"]["status"],
        "unknown_baseline"
    );
    assert_eq!(no_baseline["review"]["inspection"]["sources"], "unknown");
    assert!(no_baseline["review"]["inspection"]["database_generation"].is_string());
    assert!(no_baseline["review"]["changes"].is_null());

    let (_, initial) = apply(root, "en-US", &["--initialize"]);
    let token = initial["plan"]["confirmation"].as_str().unwrap();
    assert!(
        apply(root, "en-US", &["--initialize", "--confirm", token])
            .0
            .status
            .success()
    );
    let (_, unchanged) = apply(root, "en-US", &[]);
    assert_eq!(unchanged["plan"]["inspection"]["status"], "up_to_date");
    assert_eq!(
        unchanged["plan"]["inspection"]["baseline_generation"],
        unchanged["plan"]["inspection"]["database_generation"]
    );
    let generation = root.join("generation-override");
    fs::write(&generation, "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\n").unwrap();
    let (_, external) = apply(root, "en-US", &[]);
    assert_eq!(external["error"]["code"], "baseline_changed");
    assert_eq!(
        external["review"]["inspection"]["status"],
        "database_changed"
    );
    assert_eq!(external["review"]["changes"], serde_json::json!({}));

    let modified = fs::metadata(&module).unwrap().modified().unwrap();
    fs::write(&module, "A = 2;").unwrap();
    fs::File::options()
        .write(true)
        .open(&module)
        .unwrap()
        .set_times(fs::FileTimes::new().set_modified(modified))
        .unwrap();
    let (english, both) = apply(root, "en-US", &[]);
    let (russian, localized) = apply(root, "ru-RU", &[]);
    assert!(!english.status.success() && !russian.status.success());
    assert_ne!(english.stderr, russian.stderr);
    assert_eq!(both, localized);
    assert_eq!(both["error"]["code"], "baseline_changed");
    assert_eq!(both["review"]["inspection"]["status"], "both_changed");
    assert_eq!(both["review"]["inspection"]["sources"], "changed");
    assert_eq!(both["review"]["inspection"]["database"], "changed");
    assert_eq!(both["review"]["changes"]["Module.bsl"], "modified");

    fs::remove_file(generation).unwrap();
    let (_, local) = apply(root, "en-US", &[]);
    assert_eq!(local["plan"]["inspection"]["status"], "local_changes");
    assert_eq!(local["plan"]["inspection"]["database"], "unchanged");
    fs::write(root.join("generation-unavailable"), "").unwrap();
    let (_, unavailable) = apply(root, "en-US", &[]);
    assert_eq!(unavailable["error"]["code"], "generation_failed");
    assert_eq!(
        unavailable["review"]["inspection"]["status"],
        "database_unavailable"
    );
    assert_eq!(unavailable["review"]["inspection"]["sources"], "changed");
    assert_eq!(unavailable["review"]["inspection"]["database"], "unknown");
    assert!(unavailable["review"]["inspection"]["database_generation"].is_null());
    assert_eq!(unavailable["review"]["changes"]["Module.bsl"], "modified");
}

#[test]
fn full_import_confirmation_requires_reviewing_a_new_pending_operation() {
    let root = TestDir::new();
    let root = &root.0;
    prepare(root);
    let (_, preview) = apply(root, "en-US", &["--initialize"]);
    let token = preview["plan"]["confirmation"].as_str().unwrap();
    fs::write(root.join("fail-apply"), "").unwrap();
    let (_, failed) = apply(root, "en-US", &["--initialize", "--confirm", token]);
    assert_eq!(failed["error"]["code"], "apply_failed");
    fs::remove_file(root.join("fail-apply")).unwrap();
    let (output, stale) = apply(root, "en-US", &["--initialize", "--confirm", token]);
    assert!(!output.status.success());
    assert_eq!(stale["error"]["code"], "stale_preview");
    let (_, recovery) = apply(root, "en-US", &["--initialize"]);
    assert_eq!(recovery["plan"]["inspection"]["status"], "incomplete");
    assert_ne!(recovery["plan"]["confirmation"], token);
}

#[test]
fn failed_apply_preserves_the_last_snapshot_and_requires_review() {
    let root = TestDir::new();
    let root = &root.0;
    let module = prepare(root);

    let (output, initial) = apply(root, "en-US", &["--initialize"]);
    assert!(output.status.success(), "{output:?}");
    let token = initial["plan"]["confirmation"].as_str().unwrap();
    let (output, _) = apply(root, "ru-RU", &["--initialize", "--confirm", token]);
    assert!(output.status.success(), "{output:?}");
    let phases: Vec<Value> = String::from_utf8(output.stderr)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(phases[0]["phase"], "import");
    assert_eq!(phases[1]["phase"], "apply");

    let snapshot = fs::read_dir(root.join(".eska"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
        })
        .unwrap();
    let before = fs::read(&snapshot).unwrap();
    fs::write(&module, "A = 2;").unwrap();
    let (_, plan) = apply(root, "en-US", &[]);
    assert_eq!(plan["plan"]["mode"], "incremental");
    let token = plan["plan"]["confirmation"].as_str().unwrap();
    fs::write(root.join("fail-apply"), "").unwrap();
    let (output, failure) = apply(root, "en-US", &["--confirm", token]);
    assert!(!output.status.success());
    assert_eq!(failure["error"]["code"], "apply_failed");
    assert_eq!(fs::read(&snapshot).unwrap(), before);

    let (english, error) = apply(root, "en-US", &[]);
    let (russian, localized_error) = apply(root, "ru-RU", &[]);
    assert!(!english.status.success() && !russian.status.success());
    assert_ne!(english.stderr, russian.stderr);
    assert_eq!(error, localized_error);
    assert_eq!(error["error"]["code"], "incomplete_apply");
    assert_eq!(error["review"]["inspection"]["status"], "incomplete");
    assert_eq!(error["review"]["inspection"]["pending_apply"], true);
    assert_eq!(error["review"]["inspection"]["sources"], "changed");

    fs::remove_file(root.join("fail-apply")).unwrap();
    let (_, plan) = apply(root, "ru-RU", &["--initialize"]);
    let token = plan["plan"]["confirmation"].as_str().unwrap();
    let (output, _) = apply(root, "en-US", &["--initialize", "--confirm", token]);
    assert!(output.status.success(), "{output:?}");
    let (_, unchanged) = apply(root, "ru-RU", &[]);
    assert_eq!(unchanged["plan"]["mode"], "unchanged");

    let applied = fs::read(&snapshot).unwrap();
    fs::write(module, "A = 3;").unwrap();
    fs::write(root.join("pause-apply"), "").unwrap();
    let (_, plan) = apply(root, "en-US", &[]);
    let token = plan["plan"]["confirmation"].as_str().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_eska-build"))
        .current_dir(root)
        .args([
            "--lang",
            "en-US",
            "apply",
            "--format",
            "json",
            "--confirm",
            token,
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !root.join("apply-ready").is_file() {
        if Instant::now() >= deadline || child.try_wait().unwrap().is_some() {
            let _ = child.kill();
            let _ = child.wait();
            panic!("the first apply did not reach the mutation phase");
        }
        thread::sleep(Duration::from_millis(25));
    }
    let (_, concurrent) = apply(root, "en-US", &["--confirm", token]);
    let signalled = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .unwrap();
    let cancelled = child.wait_with_output().unwrap();
    assert!(signalled.success());
    assert_eq!(concurrent["error"]["code"], "busy");
    assert!(!cancelled.status.success());
    let cancelled: Value = serde_json::from_slice(&cancelled.stdout).unwrap();
    assert_eq!(cancelled["error"]["code"], "cancelled");
    assert_eq!(fs::read(snapshot).unwrap(), applied);
    let (_, pending) = apply(root, "en-US", &[]);
    assert_eq!(pending["error"]["code"], "incomplete_apply");
}

#[test]
fn noisy_full_apply_keeps_unique_generation_evidence_without_optional_checksum() {
    let generation = "0123456789012345678901234567890123456789";
    for lang in ["en-US", "ru-RU"] {
        for duplicate in [false, true] {
            let fixture = TestDir::new();
            let root = &fixture.0;
            prepare(root);
            for file in [root.join("ibcmd"), root.join(".eska/settings_local.toml")] {
                let content = fs::read_to_string(&file).unwrap();
                fs::write(file, content.replace("8.3.27.2342", "8.5.4.3000")).unwrap();
            }
            let prefix = if lang == "ru-RU" {
                "[INFO] Создано поколение конфигурации:"
            } else {
                "[INFO] Created configuration generation:"
            };
            let record = format!("{prefix} {generation}\n");
            let mut log = format!(
                "{}\n{record}{}\n",
                "x".repeat(1024 * 1024 + 1),
                "y".repeat(1024 * 1024 + 1)
            );
            if duplicate {
                log.push_str(&record);
            }
            fs::write(root.join("apply-generation-output"), log).unwrap();
            let (_, plan) = apply(root, lang, &["--initialize"]);
            let token = plan["plan"]["confirmation"].as_str().unwrap();
            let (output, result) = apply(root, lang, &["--initialize", "--confirm", token]);
            assert_eq!(output.status.success(), !duplicate, "{result}");
            if duplicate {
                assert_eq!(result["error"]["code"], "stale_preview");
            } else {
                assert_eq!(result["status"], "applied");
                // Even the observed 8.5 wording cannot skip checksum proof when
                // restructuring publishes a generation different from the logged one.
                fs::write(root.join("next-generation"), "b".repeat(40)).unwrap();
                let (_, plan) = apply(root, lang, &["--initialize"]);
                let token = plan["plan"]["confirmation"].as_str().unwrap();
                let (output, result) = apply(root, lang, &["--initialize", "--confirm", token]);
                assert!(!output.status.success(), "{result}");
                assert_eq!(result["error"]["code"], "stale_preview");
            }
        }
    }
}

#[test]
fn noisy_export_remains_file_authoritative_but_oversized_inventory_is_refused() {
    for lang in ["en-US", "ru-RU"] {
        let fixture = TestDir::new();
        let (base, one) = prepare_extensions(&fixture.0);
        fs::write(base.join("noisy-export"), vec![b'x'; 1024 * 1024 + 1]).unwrap();
        let platform = base.join("ibcmd");
        fs::write(&platform, EXTENSION_IBCMD.replace("infobase:config:export)", "infobase:config:export)\n        cat \"$dir/noisy-export\"\n        cat \"$dir/noisy-export\" >&2")).unwrap();
        let (output, result) = apply(&one, lang, &["--initialize"]);
        assert!(output.status.success(), "{result}");
        let mut inventory = extension_record("One");
        inventory.push_str(&" ".repeat(1024 * 1024 + 1));
        fs::write(base.join("extension-list"), inventory).unwrap();
        let (output, result) = remove_extension(&one, lang, &[]);
        assert!(!output.status.success(), "{result}");
        assert!(!base.join("writes").exists());
    }
}
