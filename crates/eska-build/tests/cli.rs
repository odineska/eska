//! Independent process tests use the same portable native fixture as the legacy CLI.

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use eska_project_core::{
    config::ProjectConfig,
    project::{Project, ProjectType, build::BuildSettings, create},
};
use serde_json::Value;

#[path = "build_reference/mod.rs"]
mod build_reference;
#[path = "runtime_base/mod.rs"]
mod runtime_base;

#[path = "../../../tests/support/ibcmd.rs"]
mod ibcmd_fixture;
#[path = "../../../tests/support/mod.rs"]
mod support;

/// Resolve the checkout from the package instead of hardcoding a workspace or playground path.
fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

/// Minimal Designer roots keep BOM and CRLF; native compilation is tested separately with 1C.
fn project(root: &Path, kind: ProjectType) -> Project {
    let config = ProjectConfig::new(kind)
        .with_build_settings(BuildSettings::new("8.3.27.2325", "artifacts".into()).unwrap());
    let project = create::create(root, &config).unwrap();
    let (tag, extra, name) = match kind {
        ProjectType::Configuration => ("Configuration", "", "Configuration.xml"),
        ProjectType::Extension => (
            "Configuration",
            "<ConfigurationExtensionPurpose>Customization</ConfigurationExtensionPurpose>",
            "Configuration.xml",
        ),
        ProjectType::Processing => ("ExternalDataProcessor", "", "Обработка.xml"),
        ProjectType::Report => ("ExternalReport", "", "Отчёт.xml"),
    };
    fs::write(project.source().join(name),format!("\u{feff}<MetaDataObject xmlns=\"http://v8.1c.ru/8.3/MDClasses\"><{tag} uuid=\"11111111-1111-1111-1111-111111111111\"><Properties><Name>Пример</Name>{extra}</Properties><ChildObjects/></{tag}></MetaDataObject>\r\n")).unwrap();
    project
}

/// The standalone executable has no wrapper, project server, analyzer or Git on PATH.
fn command(root: &Path, config: &Path, locale: &str) -> Command {
    command_at(
        Path::new(env!("CARGO_BIN_EXE_eska-build")),
        root,
        config,
        locale,
    )
}

/// Select a test-owned installation while retaining the same isolated machine environment.
fn command_at(binary: &Path, root: &Path, config: &Path, locale: &str) -> Command {
    let mut command = Command::new(binary);
    command
        .current_dir(root)
        .env("PATH", "")
        .env("ESKA_CONFIG_DIR", config)
        .env_remove("ESKA_IBCMD")
        .env_remove("ESKA_DISTROBOX")
        .env_remove("ESKA_PLATFORM_ARCH")
        .env_remove("ESKA_LANG")
        .args(["--lang", locale]);
    command
}

#[test]
fn build_reports_the_installed_build_for_a_series_requirement() {
    let fixture = support::TestDir::new();
    let project = project(&fixture.0.join("series"), ProjectType::Configuration);
    let binary = ibcmd_fixture::executable(&repository());
    let result = command(project.root(), &fixture.0.join("config"), "en-US")
        .args([
            "build",
            "--format",
            "json",
            "--platform-version",
            "8.3.27",
            "--ibcmd",
        ])
        .arg(binary)
        .output()
        .unwrap();
    let report = document(&result, true);
    assert_eq!(report["platform"]["version"], "8.3.27.2325");
}

#[cfg(unix)]
fn prepare_series_distrobox(bin: &Path) {
    use std::os::unix::fs::PermissionsExt as _;

    let distrobox = bin.join("distrobox");
    fs::write(
        &distrobox,
        r#"#!/bin/sh
while [ "$#" -gt 0 ] && [ "$1" != -- ]; do shift; done
[ "$#" -gt 1 ] || exit 2
shift
[ "$1" = sh ] && [ "$2" = -c ] && shift 5
case "$1" in
  find) printf '%s\n' /opt/1cv8/arm64/8.5.4.10000/ibcmd /opt/1cv8/arm64/8.5.5.1/ibcmd /opt/1cv8/arm64/8.5.4.999/ibcmd /opt/1cv8/arm64/8.3.27.2325/ibcmd ;;
  /opt/1cv8/arm64/*/ibcmd)
    printf '%s\n' "$1" >> "$PROBE_LOG"
    case "$1" in
      */8.3.27.2325/ibcmd) exit 2 ;;
      */8.5.4.10000/ibcmd)
        case "$FAIL_NEWEST" in
          yes) exit 2 ;;
          unreadable) printf 'invalid version\n'; exit 0 ;;
        esac ;;
      */8.5.4.999/ibcmd) [ "$FAIL_OLDER" != yes ] || exit 2 ;;
    esac
    version=${1%/ibcmd}; printf '%s\n' "${version##*/}" ;;
  *) exit 2 ;;
esac
"#,
    )
    .unwrap();
    fs::set_permissions(distrobox, fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(unix)]
#[test]
fn distrobox_resolves_series_numerically_and_respects_an_exact_pin() {
    let fixture = support::TestDir::new();
    let project = project(&fixture.0.join("series"), ProjectType::Configuration);
    let bin = fixture.0.join("bin");
    fs::create_dir(&bin).unwrap();
    prepare_series_distrobox(&bin);

    for (requested, found) in [("8.5.4", "8.5.4.10000"), ("8.5.4.999", "8.5.4.999")] {
        let mut previous = None;
        for locale in ["ru-RU", "en-US"] {
            let probes = fixture.0.join("probes");
            fs::write(&probes, "").unwrap();
            let output = command(project.root(), &fixture.0.join("config"), locale)
                .env("PATH", &bin)
                .env("PROBE_LOG", &probes)
                .args([
                    "build",
                    "--dry-run",
                    "--format=json",
                    "--distrobox=box",
                    "--platform-arch=arm64",
                    "--platform-version",
                    requested,
                ])
                .output()
                .unwrap();
            let report = document(&output, true);
            let platform = &report["projects"][0]["platform"];
            assert_eq!(platform["required_version"], requested);
            assert_eq!(platform["found_version"], found);
            assert_eq!(
                fs::read_to_string(probes).unwrap(),
                format!("/opt/1cv8/arm64/{found}/ibcmd\n")
            );
            if let Some(previous) = previous {
                assert_eq!(report, previous);
            }
            previous = Some(report);
        }
    }

    let output = command(project.root(), &fixture.0.join("config"), "en-US")
        .env("PATH", &bin)
        .args([
            "build",
            "--dry-run",
            "--distrobox=box",
            "--platform-arch=arm64",
            "--platform-version=8.3.26",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let message = String::from_utf8_lossy(&output.stderr);
    assert!(
        message.contains("8.3.26") && message.contains("8.5.4.10000"),
        "{message}"
    );

    // A local version failure permits the next build in the same series.
    let probes = fixture.0.join("probes");
    fs::write(&probes, "").unwrap();
    for (failure, error_code) in [
        ("yes", "ibcmd-version-command-failed"),
        ("unreadable", "ibcmd-version-unreadable"),
    ] {
        for fail_older in [false, true] {
            fs::write(&probes, "").unwrap();
            let output = command(project.root(), &fixture.0.join("config"), "en-US")
                .env("PATH", &bin)
                .env("PROBE_LOG", &probes)
                .env("FAIL_NEWEST", failure)
                .env("FAIL_OLDER", if fail_older { "yes" } else { "no" })
                .args([
                    "build",
                    "--dry-run",
                    "--format=json",
                    "--distrobox=box",
                    "--platform-arch=arm64",
                    "--platform-version=8.5.4",
                ])
                .output()
                .unwrap();
            let report = document(&output, !fail_older);
            if fail_older {
                assert_eq!(report["error"]["code"], error_code);
                assert!(String::from_utf8_lossy(&output.stderr).contains("8.5.4.10000"));
            } else {
                assert_eq!(
                    report["projects"][0]["platform"]["found_version"],
                    "8.5.4.999"
                );
            }
            assert_eq!(
                fs::read_to_string(&probes).unwrap(),
                "/opt/1cv8/arm64/8.5.4.10000/ibcmd\n/opt/1cv8/arm64/8.5.4.999/ibcmd\n"
            );
        }
    }
}

#[cfg(unix)]
#[test]
fn explicit_ibcmd_path_is_resolved_inside_the_selected_distrobox() {
    let fixture = support::TestDir::new();
    let project = project(&fixture.0.join("series"), ProjectType::Configuration);
    let bin = fixture.0.join("bin");
    fs::create_dir(&bin).unwrap();
    prepare_series_distrobox(&bin);
    let probes = fixture.0.join("probes");
    let path = "/opt/1cv8/arm64/8.5.4.999/ibcmd";
    let mut previous = None;

    for locale in ["ru-RU", "en-US"] {
        fs::write(&probes, "").unwrap();
        let output = command(project.root(), &fixture.0.join("config"), locale)
            .env("PATH", &bin)
            .env("PROBE_LOG", &probes)
            .args([
                "build",
                "--dry-run",
                "--format=json",
                "--distrobox=box",
                "--platform-version=8.5.4",
                "--ibcmd",
                path,
            ])
            .output()
            .unwrap();
        let report = document(&output, true);
        let platform = &report["projects"][0]["platform"];
        assert_eq!(platform["runner"], "distrobox");
        assert_eq!(platform["required_version"], "8.5.4");
        assert_eq!(platform["found_version"], "8.5.4.999");
        assert_eq!(fs::read_to_string(&probes).unwrap(), format!("{path}\n"));
        assert!(output.stderr.is_empty(), "{:?}", output.stderr);
        if let Some(previous) = previous {
            assert_eq!(report, previous);
        }
        previous = Some(report);
    }
}

#[cfg(unix)]
#[test]
fn series_selection_verifies_the_version_of_ibcmd_on_path() {
    use std::os::unix::fs::PermissionsExt as _;

    let fixture = support::TestDir::new();
    let project = project(&fixture.0.join("series"), ProjectType::Configuration);
    let bin = fixture.0.join("bin");
    fs::create_dir(&bin).unwrap();
    let ibcmd = bin.join("ibcmd");
    fs::write(
        &ibcmd,
        r#"#!/bin/sh
printf '%s\n' probe >> "$PROBE_LOG"
printf '99.99.99.9\n'
"#,
    )
    .unwrap();
    fs::set_permissions(ibcmd, fs::Permissions::from_mode(0o755)).unwrap();
    let probes = fixture.0.join("probes");
    let output = command(project.root(), &fixture.0.join("config"), "en-US")
        .env("PATH", &bin)
        .env("PROBE_LOG", &probes)
        .args([
            "build",
            "--dry-run",
            "--format=json",
            "--platform-version=99.99.99",
        ])
        .output()
        .unwrap();
    let report = document(&output, true);
    assert_eq!(
        report["projects"][0]["platform"]["found_version"],
        "99.99.99.9"
    );
    assert_eq!(fs::read_to_string(probes).unwrap(), "probe\n");
}

/// Only build and VCS executables are installed; imports still preserve consent and source identity.
#[test]
fn import_works_with_only_build_and_vcs_installed() {
    let fixture = support::TestDir::new();
    let bin = fixture.0.join("minimal-bin");
    fs::create_dir(&bin).unwrap();
    let build = Path::new(env!("CARGO_BIN_EXE_eska-build"));
    for name in ["eska-build", "eska-vcs"] {
        let name = format!("{name}{}", std::env::consts::EXE_SUFFIX);
        fs::hard_link(build.parent().unwrap().join(&name), bin.join(name)).unwrap();
    }
    let installed = bin.join(build.file_name().unwrap());
    let native = ibcmd_fixture::executable(&repository());
    for locale in ["ru", "en"] {
        for (index, kind) in [
            ProjectType::Configuration,
            ProjectType::Extension,
            ProjectType::Processing,
            ProjectType::Report,
        ]
        .into_iter()
        .enumerate()
        {
            let project = project(&fixture.0.join(format!("{locale}-{index}")), kind);
            let descriptor = fs::read_dir(project.source())
                .unwrap()
                .map(Result::unwrap)
                .find(|entry| {
                    entry
                        .path()
                        .extension()
                        .is_some_and(|extension| extension == "xml")
                })
                .unwrap()
                .path();
            let before = fs::read(&descriptor).unwrap();
            let config = fs::read(project.root().join("eska.toml")).unwrap();
            let extension = match kind {
                ProjectType::Configuration => "cf",
                ProjectType::Extension => "cfe",
                ProjectType::Processing => "epf",
                ProjectType::Report => "erf",
            };
            let input = fixture.0.join(format!("{locale}-{index}.{extension}"));
            fs::write(&input, &before).unwrap();
            for force in [false, true] {
                let mut command = command_at(
                    &installed,
                    project.root(),
                    &fixture.0.join("config"),
                    locale,
                );
                command
                    .env_remove("ESKA_VCS_BINARY")
                    .args(["import", "--format", "json", "--ibcmd"])
                    .arg(&native)
                    .arg(&input);
                if force {
                    command.arg("--force");
                }
                let result = document(&command.output().unwrap(), force);
                if force {
                    assert_eq!(result["applied"], true);
                    assert_eq!(result["incoming"]["type"], kind.as_str());
                } else {
                    assert_eq!(result["error"]["code"], "confirmation-required");
                    assert_eq!(fs::read(&descriptor).unwrap(), before);
                }
                assert_eq!(fs::read(project.root().join("eska.toml")).unwrap(), config);
            }
            assert!(!project.root().join(".git").exists());
            assert_eq!(
                fs::read_dir(project.root().join(".eska/import"))
                    .unwrap()
                    .count(),
                1
            );
        }
    }
}

/// Machine stdout is exactly one JSON document; native diagnostics are emitted on stderr.
fn document(output: &Output, success: bool) -> Value {
    assert_eq!(output.status.success(), success, "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

/// All supported build types and their manifests work directly, without mandatory VCS discovery.
#[test]
fn standalone_builds_all_types_and_clean_preserves_artifacts() {
    let fixture = support::TestDir::new();
    let binary = ibcmd_fixture::executable(&repository());
    for locale in ["ru", "en"] {
        for (index, kind) in [
            ProjectType::Configuration,
            ProjectType::Extension,
            ProjectType::Processing,
            ProjectType::Report,
        ]
        .into_iter()
        .enumerate()
        {
            let project = project(&fixture.0.join(format!("{locale}-{index}")), kind);
            let output = command(project.root(), &fixture.0.join("config"), locale)
                .args(["build", "--format", "json", "--manifest", "--ibcmd"])
                .arg(&binary)
                .output()
                .unwrap();
            let report = document(&output, true);
            assert_eq!(report["schema_version"], 1);
            let plan = eska_build_runtime::build::BuildPlan::new(&project, None).unwrap();
            let artifact = plan.output();
            assert!(artifact.is_file());
            let manifest = eska_build_runtime::build::manifest_path(artifact);
            let data: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
            assert_eq!(data["source"]["git"]["status"], "unavailable");
            let before = fs::read(artifact).unwrap();
            let output = command(project.root(), &fixture.0.join("config"), locale)
                .arg("clean")
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            assert_eq!(fs::read(artifact).unwrap(), before);
            assert!(manifest.is_file());
            assert!(!project.root().join(".git").exists());
        }
    }
}

/// A selected VCS is optional for standalone, but its broken contract must stop publication.
#[cfg(unix)]
#[test]
fn invalid_vcs_responses_preserve_previous_artifact_and_manifest() {
    let fixture = support::TestDir::new();
    let binary = ibcmd_fixture::executable(&repository());
    let vcs = repository().join("tests/fixtures/component.py");
    for locale in ["ru", "en"] {
        for mode in [
            "bridge-schema",
            "bridge-data",
            "bridge-operation",
            "bridge-extra",
            "bridge-oversized",
            "bridge-failed",
        ] {
            let project = project(
                &fixture.0.join(format!("{locale}-{mode}")),
                ProjectType::Configuration,
            );
            let plan = eska_build_runtime::build::BuildPlan::new(&project, None).unwrap();
            fs::create_dir_all(plan.output().parent().unwrap()).unwrap();
            fs::write(plan.output(), b"previous artifact").unwrap();
            let manifest = eska_build_runtime::build::manifest_path(plan.output());
            fs::write(&manifest, b"previous manifest").unwrap();
            let source = fs::read(project.source().join("Configuration.xml")).unwrap();
            let output = command(project.root(), &fixture.0.join("config"), locale)
                .env("ESKA_COMPONENT_FIXTURE_MODE", mode)
                .arg("--vcs-binary")
                .arg(&vcs)
                .args(["build", "--format", "json", "--manifest", "--ibcmd"])
                .arg(&binary)
                .output()
                .unwrap();
            let report = document(&output, false);
            assert_eq!(report["error"]["code"], "vcs-component", "{report}");
            assert_eq!(report["error"]["stage"], "provenance");
            assert_eq!(fs::read(plan.output()).unwrap(), b"previous artifact");
            assert_eq!(fs::read(manifest).unwrap(), b"previous manifest");
            assert_eq!(
                fs::read(project.source().join("Configuration.xml")).unwrap(),
                source
            );
            assert!(!project.root().join(".eska/build").exists());
        }
    }
}

/// A complete VCS response retains the old manifest schema without linking Git into build.
#[cfg(unix)]
#[test]
fn explicit_vcs_provenance_crosses_the_process_boundary() {
    let fixture = support::TestDir::new();
    let binary = ibcmd_fixture::executable(&repository());
    let vcs = repository().join("tests/fixtures/component.py");
    let project = project(&fixture.0.join("project"), ProjectType::Configuration);
    for locale in ["ru", "en"] {
        let output = command(project.root(), &fixture.0.join("config"), locale)
            .env("ESKA_COMPONENT_FIXTURE_MODE", "bridge-good")
            .arg("--vcs-binary")
            .arg(&vcs)
            .args(["build", "--format", "json", "--manifest", "--ibcmd"])
            .arg(&binary)
            .output()
            .unwrap();
        document(&output, true);
        let plan = eska_build_runtime::build::BuildPlan::new(&project, None).unwrap();
        let manifest: Value = serde_json::from_slice(
            &fs::read(eska_build_runtime::build::manifest_path(plan.output())).unwrap(),
        )
        .unwrap();
        assert_eq!(
            manifest["source"]["git"],
            serde_json::json!({"status":"available","commit":"a".repeat(40),"dirty":false})
        );
    }
}

/// Standalone export creates only XML in a new directory and reports the content's actual type.
#[test]
fn standalone_unpacks_four_types_in_both_languages() {
    let fixture = support::TestDir::new();
    let binary = ibcmd_fixture::executable(&repository());
    for locale in ["ru", "en"] {
        for (extension, tag, kind) in [
            ("cf", "Configuration", "configuration"),
            ("cfe", "Configuration", "extension"),
            ("epf", "ExternalDataProcessor", "processing"),
            ("erf", "ExternalReport", "report"),
        ] {
            let input = fixture.0.join(format!("{locale}.{extension}"));
            let extra = if kind == "extension" {
                "<ConfigurationExtensionPurpose>Customization</ConfigurationExtensionPurpose>"
            } else {
                ""
            };
            fs::write(&input,format!("<MetaDataObject xmlns=\"http://v8.1c.ru/8.3/MDClasses\"><{tag} uuid=\"11111111-1111-1111-1111-111111111111\"><Properties><Name>ИмяИзXML</Name>{extra}</Properties></{tag}></MetaDataObject>")).unwrap();
            let destination = fixture.0.join(format!("{locale}-{extension} XML"));
            let output = command(&fixture.0, &fixture.0.join("config"), locale)
                .arg("unpack")
                .arg(&input)
                .arg(&destination)
                .args([
                    "--format",
                    "json",
                    "--platform-version",
                    "8.3.27.2325",
                    "--ibcmd",
                ])
                .arg(&binary)
                .output()
                .unwrap();
            let report = document(&output, true);
            assert_eq!(report["status"], "unpacked");
            assert_eq!(report["identity"]["project_type"], kind);
            assert_eq!(report["identity"]["name"], "ИмяИзXML");
            assert!(!destination.join("eska.toml").exists());
            assert!(!destination.join(".git").exists());
        }
    }
}

#[test]
fn human_unpack_progress_uses_the_info_prefix() {
    let fixture = support::TestDir::new();
    let binary = ibcmd_fixture::executable(&repository());
    let input = fixture.0.join("project.cf");
    fs::write(&input, r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses"><Configuration uuid="11111111-1111-1111-1111-111111111111"><Properties><Name>Demo</Name></Properties></Configuration></MetaDataObject>"#).unwrap();
    for (locale, label) in [
        ("ru", "Распаковка артефакта"),
        ("en", "Unpacking the artifact"),
    ] {
        let output = command(&fixture.0, &fixture.0.join("config"), locale)
            .env_remove("ESKA_OPERATION_PROGRESS")
            .arg("unpack")
            .arg(&input)
            .arg(fixture.0.join(locale))
            .args(["--platform-version", "8.3.27.2325", "--ibcmd"])
            .arg(&binary)
            .output()
            .unwrap();
        assert!(output.status.success());
        let stderr = String::from_utf8(output.stderr).unwrap();
        let progress: Vec<_> = stderr.lines().filter(|line| line.contains(label)).collect();
        assert!(!progress.is_empty(), "{stderr}");
        assert!(
            progress.iter().all(|line| line.starts_with("[INFO] ")),
            "{stderr}"
        );
        assert!(!stderr.contains('\x1b'), "{stderr}");
    }
}

/// Existing output is rejected before discovering or spawning any platform process.
#[test]
fn unpack_does_not_replace_existing_directories() {
    let fixture = support::TestDir::new();
    let destination = fixture.0.join("existing");
    fs::create_dir(&destination).unwrap();
    fs::write(destination.join("keep"), b"user bytes").unwrap();
    let output = command(&fixture.0, &fixture.0.join("config"), "en")
        .args(["unpack", "missing.cf"])
        .arg(&destination)
        .args(["--format", "json", "--ibcmd", "missing-platform"])
        .output()
        .unwrap();
    let report = document(&output, false);
    assert_eq!(report["error"]["code"], "unsafe-path");
    assert_eq!(fs::read(destination.join("keep")).unwrap(), b"user bytes");
    assert!(!fixture.0.join(".eska").exists());
}

/// Help reflects standalone command paths and remains available before runtime discovery.
#[test]
fn help_uses_the_standalone_name_and_both_locales() {
    let fixture = support::TestDir::new();
    for locale in ["ru", "en"] {
        for action in ["build", "unpack", "clean", "platform", "config"] {
            let output = command(&fixture.0, &fixture.0.join("config"), locale)
                .args([action, "--help"])
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            let help = String::from_utf8(output.stdout).unwrap();
            assert!(help.contains(&format!(
                "eska-build{} {action}",
                std::env::consts::EXE_SUFFIX
            )));
            assert!(help.contains(if locale == "ru" {
                "Использование"
            } else {
                "Usage"
            }));
            assert!(!help.contains(&format!("eska {action}")));
        }
    }
}

/// Extended inventory keeps verified host entries when a container cannot be queried.
#[cfg(unix)]
#[test]
fn platform_inventory_sources_are_partial_and_locale_independent() {
    use std::os::unix::fs::PermissionsExt;
    let fixture = support::TestDir::new();
    let bin = fixture.0.join("bin");
    fs::create_dir(&bin).unwrap();
    let ibcmd = bin.join("ibcmd");
    fs::write(&ibcmd, "#!/bin/sh\necho 8.3.27.2342\n").unwrap();
    fs::set_permissions(&ibcmd, fs::Permissions::from_mode(0o700)).unwrap();
    let marker = fixture.0.join("called");
    let distrobox = bin.join("distrobox");
    fs::write(
        &distrobox,
        "#!/bin/sh\nprintf called > \"$MARKER\"\nexit 1\n",
    )
    .unwrap();
    fs::set_permissions(&distrobox, fs::Permissions::from_mode(0o700)).unwrap();
    let mut previous = None;
    for (locale, tools) in [("ru-RU", Path::new("bin")), ("en-US", bin.as_path())] {
        let output = command(&fixture.0, &fixture.0.join("config"), locale)
            .current_dir(&fixture.0)
            .env("PATH", tools)
            .env("MARKER", &marker)
            .args([
                "platform",
                "list",
                "--include-distrobox",
                "--format",
                "json",
                "--distrobox=bad/name",
            ])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let value: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(value["kind"], "installed-platforms");
        assert_eq!(value["sources"]["distrobox"]["status"], "unavailable");
        assert!(
            value["platforms"]
                .as_array()
                .unwrap()
                .iter()
                .any(|entry| entry["source"]["kind"] == "host"
                    && entry["ibcmd"] == ibcmd.to_string_lossy().as_ref())
        );
        assert!(!marker.exists(), "invalid names must not spawn Distrobox");
        if let Some(previous) = previous {
            assert_eq!(value, previous);
        }
        previous = Some(value);
    }
    fs::write(&distrobox, "#!/bin/sh\n[ \"$4\" = --no-tty ] && [ \"$5\" = --no-workdir ] && [ \"$6\" = -- ] || exit 2\ncase \"$*\" in *find*) echo /opt/1cv8/x86_64/8.3.27.2342/ibcmd;; *) echo 8.3.27.2342;; esac\n").unwrap();
    let output = command(&fixture.0, &fixture.0.join("config"), "en-US")
        .env("PATH", &bin)
        .args([
            "platform",
            "list",
            "--include-distrobox",
            "--format",
            "json",
            "--distrobox=existing-box",
        ])
        .output()
        .unwrap();
    assert!(output.status.success());
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["sources"]["distrobox"]["status"], "ready");
    assert!(value["platforms"].as_array().unwrap().iter().any(
        |entry| entry["source"]["container"] == "existing-box"
            && entry["version"] == "8.3.27.2342"
            && entry["ibcmd"] == "/opt/1cv8/x86_64/8.3.27.2342/ibcmd"
    ));
    assert_legacy_platform_contract(&fixture.0, &ibcmd);
    let start = std::time::Instant::now();
    fs::write(&distrobox, "#!/bin/sh\n[ \"$DBX_NON_INTERACTIVE\" = 0 ] || exit 99\nread answer && exit 98\nfor value; do case \"$value\" in */process.pid) printf 1234 > \"$value\";; esac; done\nexec /bin/sleep 30\n").unwrap();
    let output = command(&fixture.0, &fixture.0.join("config"), "en-US")
        .env("PATH", &bin)
        .args([
            "platform",
            "list",
            "--include-distrobox",
            "--format",
            "json",
            "--distrobox=missing-box",
        ])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(start.elapsed() < std::time::Duration::from_secs(10));
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["sources"]["distrobox"]["status"], "unavailable");
    assert!(
        value["platforms"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["source"]["kind"] == "host")
    );
}

#[cfg(unix)]
#[test]
fn platform_inventory_cancellation_does_not_publish_partial_success() {
    use std::os::unix::fs::PermissionsExt;
    let fixture = support::TestDir::new();
    let bin = fixture.0.join("bin");
    fs::create_dir(&bin).unwrap();
    let marker = fixture.0.join("started");
    let distrobox = bin.join("distrobox");
    fs::write(
        &distrobox,
        "#!/bin/sh\nprintf started > \"$MARKER\"\nexec /bin/sleep 30\n",
    )
    .unwrap();
    fs::set_permissions(&distrobox, fs::Permissions::from_mode(0o700)).unwrap();
    let child = command(&fixture.0, &fixture.0.join("config"), "en-US")
        .env("PATH", &bin)
        .env("MARKER", &marker)
        .args([
            "platform",
            "list",
            "--include-distrobox",
            "--format",
            "json",
            "--distrobox=existing-box",
        ])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let started = std::time::Instant::now();
    while !marker.exists() && started.elapsed() < std::time::Duration::from_secs(3) {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(marker.exists());
    assert!(
        Command::new("/bin/kill")
            .args(["-INT", &child.id().to_string()])
            .status()
            .unwrap()
            .success()
    );
    let output = child.wait_with_output().unwrap();
    assert!(!output.status.success());
    assert_eq!(output.stdout, [] as [u8; 0]);
    assert!(String::from_utf8_lossy(&output.stderr).contains("cancel"));
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
}

#[cfg(unix)]
fn assert_legacy_platform_contract(root: &Path, ibcmd: &Path) {
    let legacy = command(root, &root.join("config"), "en-US")
        .args(["platform", "list", "--format", "json", "--ibcmd"])
        .arg(ibcmd)
        .output()
        .unwrap();
    assert!(legacy.status.success());
    let legacy: Value = serde_json::from_slice(&legacy.stdout).unwrap();
    assert_eq!(legacy["schema_version"], 1);
    assert!(legacy["platforms"][0]["source"].is_string());
    assert!(legacy.get("sources").is_none());
}
