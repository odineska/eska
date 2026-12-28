use std::process::{Command, Output};

use crate::support;

fn eska(args: &[&str], eska_lang: Option<&str>) -> Output {
    let directory = support::TestDir::new();
    let mut command = Command::new(env!("CARGO_BIN_EXE_eska"));
    command
        .current_dir(&directory.0)
        .args(args)
        .env_remove("ESKA_LANG");
    if let Some(locale) = eska_lang {
        command.env("ESKA_LANG", locale);
    }
    command.output().expect("failed to run eska")
}

fn stdout(output: &Output) -> String {
    assert!(
        output.status.success(),
        "eska failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout.clone()).expect("help output must be UTF-8")
}

#[test]
fn russian_help_is_fully_localized() {
    let help = stdout(&eska(&["--lang", "ru", "--help"], None));

    for expected in [
        "Использование",
        "Параметры",
        "Показать справку",
        "Показать версию",
        "--project-dir <КАТАЛОГ>",
        "Искать проект из указанного каталога",
    ] {
        assert!(help.contains(expected), "missing `{expected}` in:\n{help}");
    }
    for unexpected in ["Usage:", "Options:", "Print help", "Print version"] {
        assert!(
            !help.contains(unexpected),
            "found `{unexpected}` in:\n{help}"
        );
    }
}

#[test]
fn english_help_is_fully_localized() {
    let help = stdout(&eska(&["--lang", "en", "--help"], None));

    for expected in [
        "Usage",
        "Options",
        "Print help",
        "Print version",
        "--project-dir <DIRECTORY>",
        "Search for a project from this directory",
    ] {
        assert!(help.contains(expected), "missing `{expected}` in:\n{help}");
    }
    assert!(!help.contains("Использование"));
}

#[test]
fn discovery_help_is_localized_and_needs_no_project() {
    for (locale, help_label, register, template) in [
        (
            "ru",
            "Показать справку",
            "регистр сведений",
            "макета отчёта",
        ),
        (
            "en",
            "Print help",
            "information register",
            "report text template",
        ),
    ] {
        let tools = stdout(&eska(&["--lang", locale, "tools", "--help"], None));
        for token in [
            "workflow",
            "outcomes",
            "kind=attribute",
            "requestSchemas.add",
            "metadata.add_preview",
            "metadata.add_apply",
            "create-module",
            "metadata.object_schema",
            "moduleRoles",
            "metadata.create_preview",
            "metadata.create_apply",
            if locale == "ru" {
                "ID владельца"
            } else {
                "owner ID"
            },
            "writeOutcomeUnknown",
            "_committed_refresh_required",
        ] {
            assert!(tools.contains(token), "{tools}");
        }
        for (group, name, expected) in [
            ("tools", "list", "preview"),
            ("tools", "call", "result.tools[].name"),
            ("metadata", "create-schema", register),
            ("metadata", "object-schema", "--kind form"),
            ("metadata", "rename-apply", "reviewedUncertain"),
            ("metadata", "report-text-template-preview", template),
            (
                "metadata",
                "form-edit",
                "metadata form-edit --dry-run --format json",
            ),
        ] {
            let output = eska(&["--lang", locale, group, name, "--help"], None);
            let text = stdout(&output);
            assert!(output.stderr.is_empty(), "{text}");
            if name == "create-schema" {
                assert!(
                    text.contains("--all-kinds") && text.contains("--kind"),
                    "{text}"
                );
            }
            assert!(
                text.contains(help_label) && text.contains(expected),
                "{text}"
            );
        }
    }
}

#[test]
fn reference_lists_the_tools_exposed_by_the_cli() {
    let output = eska(&["tools", "list"], None);
    let catalog: serde_json::Value = serde_json::from_str(&stdout(&output)).expect("catalog JSON");
    let reference = include_str!("../../docs/cli-reference.md");
    for tool in catalog["result"]["tools"].as_array().expect("tools") {
        let name = tool["name"].as_str().expect("tool name");
        assert!(reference.contains(&format!("`{name}`")), "{name}");
    }
    assert!(include_str!("../../README.md").contains("`eska tools list`"));
}

#[test]
fn environment_selects_russian() {
    let help = stdout(&eska(&["--help"], Some("ru")));
    assert!(help.contains("Использование"));
}

#[test]
fn cli_locale_has_priority_over_environment() {
    let help = stdout(&eska(&["--lang", "ru", "--help"], Some("en")));
    assert!(help.contains("Использование"));
    assert!(!help.contains("Usage:"));
}

#[test]
fn usage_syntax_is_localized_for_both_help_flags() {
    for (locale, expected, unexpected) in [
        (
            "ru",
            "Использование: eska [ПАРАМЕТРЫ] [КОМАНДА]",
            "[OPTIONS]",
        ),
        ("en", "Usage: eska [OPTIONS] [COMMAND]", "[ПАРАМЕТРЫ]"),
    ] {
        for flag in ["--help", "-h"] {
            let output = eska(&["--lang", locale, flag], None);
            let help = stdout(&output);

            assert_eq!(output.stderr, [] as [u8; 0]);
            assert!(help.lines().any(|line| line == expected), "{help}");
            assert!(!help.contains(unexpected), "{help}");
        }
    }
}
