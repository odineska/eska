use std::{
    env,
    ffi::{OsStr, OsString},
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    process, thread,
    time::Duration,
};

const DEFAULT_VERSION: &str = "8.3.27.2325";

/// Emulate the small `ibcmd` command surface exercised by build integration tests.
fn main() {
    let arguments = env::args_os().skip(1).collect::<Vec<_>>();
    if let Err(error) = run(&arguments) {
        eprintln!("{error}");
        process::exit(9);
    }
}

/// Dispatch one fake command without using a platform shell.
fn run(arguments: &[OsString]) -> Result<(), String> {
    // Real Windows ibcmd rejects canonical Win32 paths even though Rust accepts them.
    #[cfg(windows)]
    if arguments
        .iter()
        .any(|argument| argument.to_string_lossy().contains(r"\\?\"))
    {
        return Err("ibcmd does not accept Win32 verbatim path arguments".to_owned());
    }
    log_invocation(arguments).map_err(|error| format!("log invocation: {error}"))?;
    match arguments {
        [command] if command == "--version" => print_version(),
        [command, rest @ ..] if command == "DESIGNER" => import_with_designer(rest)?,
        [group, command, rest @ ..] if group == "config" && command == "import" => {
            import_configuration(rest);
        }
        [group, command, rest @ ..] if group == "config" && command == "export" => {
            export_configuration(rest)?;
        }
        [group, command, rest @ ..] if group == "infobase" && command == "create" => {
            create_infobase(rest);
        }
        [group, subgroup, command, rest @ ..]
            if group == "infobase" && subgroup == "config" && command == "load" =>
        {
            load_configuration(rest)?;
        }
        [group, subgroup, command, rest @ ..]
            if group == "infobase" && subgroup == "config" && command == "export" =>
        {
            export_configuration(rest)?;
        }
        [group, subgroup, command, rest @ ..]
            if group == "infobase" && subgroup == "config" && command == "import" =>
        {
            import_configuration(rest);
        }
        _ => process::exit(9),
    }
    Ok(())
}

/// Exercise the paired Designer process and its independent result/output contracts.
fn import_with_designer(arguments: &[OsString]) -> Result<(), String> {
    let argument = |name: &str| {
        arguments
            .windows(2)
            .find(|pair| pair[0] == name)
            .map(|pair| PathBuf::from(&pair[1]))
    };
    let descriptor =
        argument("/LoadExternalDataProcessorOrReportFromFiles").ok_or("missing descriptor")?;
    let position = arguments
        .iter()
        .position(|value| value == "/LoadExternalDataProcessorOrReportFromFiles")
        .ok_or("missing import command")?;
    let artifact = arguments
        .get(position + 2)
        .map(PathBuf::from)
        .ok_or("missing artifact")?;
    let log = argument("/Out").ok_or("missing log")?;
    let result = argument("/DumpResult").ok_or("missing result")?;
    let data = argument("/F").ok_or("missing infobase")?;
    if data.file_name() != Some(OsStr::new("db-data")) {
        return Err("Designer did not reuse the prepared database".to_owned());
    }
    wait_for_release("FAKE_DESIGNER_READY", "FAKE_DESIGNER_CONTINUE");
    fs::write(log, b"fixture Designer import\n").map_err(|error| error.to_string())?;
    let code = env::var("FAKE_DESIGNER_RESULT").unwrap_or_else(|_| "0".to_owned());
    if code != "missing" {
        fs::write(result, format!("\u{feff}{code}\r\n")).map_err(|error| error.to_string())?;
    }
    if !env_flag("FAKE_DESIGNER_NO_ARTIFACT") {
        if env_flag("FAKE_DESIGNER_EMPTY_ARTIFACT") {
            fs::write(&artifact, b"").map_err(|error| error.to_string())?;
        } else {
            write_artifact(
                descriptor.parent().ok_or("missing source directory")?,
                &artifact,
            )
            .map_err(|error| error.to_string())?;
        }
    }
    if env_flag("FAKE_DESIGNER_FAIL_PROCESS") {
        process::exit(8);
    }
    Ok(())
}

/// Model CF loading independently from direct export, including failed loads.
fn load_configuration(arguments: &[OsString]) -> Result<(), String> {
    if env_flag("FAKE_IBCMD_ARTIFACT_DIAGNOSTICS") {
        println!("[INFO] Loading fixture CF...");
    }
    if env_flag("FAKE_IBCMD_FAIL_LOAD") {
        return Err("[ERROR] fake load failure".to_owned());
    }
    let data = option_path(arguments, "--data=").ok_or("missing --data")?;
    let source = arguments.last().ok_or("missing file")?;
    fs::copy(source, data.join("loaded.cf")).map_err(|error| error.to_string())?;
    Ok(())
}

/// Unpack fixture XML carried by a native-looking file without depending on a 1C license.
fn export_configuration(arguments: &[OsString]) -> Result<(), String> {
    if env_flag("FAKE_IBCMD_ARTIFACT_DIAGNOSTICS") {
        println!("[INFO] Exporting fixture XML...");
        eprintln!("[WARN] fixture export warning");
    }
    if env_flag("FAKE_IBCMD_FAIL_EXPORT") {
        return Err("[ERROR] fake export failure".to_owned());
    }
    let source = if let Some(source) = option_path(arguments, "--file=") {
        if !env_flag("FAKE_IBCMD_STANDALONE_FILES")
            && source
                .extension()
                .is_some_and(|extension| extension == "cf")
        {
            return Err("direct CF export is unsupported by this fixture".to_owned());
        }
        source
    } else {
        option_path(arguments, "--data=")
            .ok_or("missing --data")?
            .join("loaded.cf")
    };
    let destination = arguments
        .last()
        .map(PathBuf::from)
        .ok_or("missing destination")?;
    let contents = fs::read(&source).map_err(|error| error.to_string())?;
    wait_for_test_release();
    if let Some(project) = env::var_os("FAKE_IBCMD_EDIT_PROJECT") {
        observe_and_edit_source(Path::new(&project))
            .map_err(|error| format!("edit during export: {error}"))?;
    }
    if String::from_utf8_lossy(&contents).contains("<External") {
        fs::write(destination.with_extension("xml"), contents).map_err(|error| error.to_string())
    } else {
        fs::create_dir_all(&destination).map_err(|error| error.to_string())?;
        fs::write(destination.join("Configuration.xml"), contents)
            .map_err(|error| error.to_string())
    }
}

/// Observe the live import and perform the independent edit before returning exported XML.
fn observe_and_edit_source(project: &Path) -> io::Result<()> {
    let observation = env::var_os("FAKE_IBCMD_EDIT_OBSERVATION")
        .map(PathBuf::from)
        .ok_or_else(|| io::Error::other("missing edit observation directory"))?;
    let status = process::Command::new("git")
        .current_dir(project)
        .args(["status", "--porcelain", "--untracked-files=all"])
        .output()?;
    if !status.status.success() {
        return Err(io::Error::other(
            String::from_utf8_lossy(&status.stderr).into_owned(),
        ));
    }
    fs::write(observation.join("git-status"), status.stdout)?;
    fs::copy(project.join(".gitignore"), observation.join("gitignore"))?;
    let entries = fs::read_dir(project.join(".eska/import"))?.collect::<io::Result<Vec<_>>>()?;
    fs::write(
        observation.join("import-entries"),
        entries.len().to_string(),
    )?;
    fs::write(
        project.join("src/Configuration.xml"),
        fs::read(observation.join("replacement.xml"))?,
    )
}

/// Append arguments in the stable form asserted by the parent integration tests.
fn log_invocation(arguments: &[OsString]) -> io::Result<()> {
    let Some(path) = env::var_os("FAKE_IBCMD_LOG") else {
        return Ok(());
    };
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    for (index, argument) in arguments.iter().enumerate() {
        if index != 0 {
            file.write_all(b" ")?;
        }
        file.write_all(argument.to_string_lossy().as_bytes())?;
    }
    file.write_all(b"\n")
}

/// Print a selectable platform version using the real process stdout channel.
fn print_version() {
    wait_for_release("FAKE_IBCMD_VERSION_READY", "FAKE_IBCMD_VERSION_CONTINUE");
    let version = env::var("FAKE_IBCMD_VERSION").unwrap_or_else(|_| DEFAULT_VERSION.to_owned());
    println!("1C ibcmd version {version}");
}

/// Create the data directory passed through `--data`.
fn create_infobase(arguments: &[OsString]) {
    let Some(data) = option_path(arguments, "--data=") else {
        process::exit(9);
    };
    if let Err(error) = fs::create_dir_all(&data) {
        eprintln!("fake infobase creation failed: {error}");
        process::exit(9);
    }
    if let Some(cf) = option_path(arguments, "--load=")
        && let Err(error) = fs::copy(cf, data.join("loaded.cf"))
    {
        eprintln!("fake infobase loading failed: {error}");
        process::exit(9);
    }
}

/// Produce a deterministic artifact or an explicitly requested failure.
fn import_configuration(arguments: &[OsString]) {
    if env_flag("FAKE_IBCMD_SLOW_IMPORT") {
        thread::sleep(Duration::from_secs(30));
        return;
    }
    let Some(output) = option_path(arguments, "--out=") else {
        process::exit(9);
    };
    let Some(source) = arguments.iter().rev().find(|argument| !is_option(argument)) else {
        process::exit(9);
    };
    let source = PathBuf::from(source);

    if env_flag("FAKE_IBCMD_FAIL_IMPORT") {
        if env_flag("FAKE_IBCMD_PARTIAL_IMPORT") {
            fs::write(&output, b"partial failed import").expect("fixture partial artifact");
        }
        eprintln!("fake import failure");
        process::exit(7);
    }
    if env::var_os("FAKE_IBCMD_FAIL_SOURCE_CONTAINS")
        .filter(|needle| !needle.is_empty())
        .is_some_and(|needle| source_contains(&source, &needle))
    {
        eprintln!("fake selective import failure");
        process::exit(7);
    }

    #[cfg(unix)]
    if let Some(target) = env::var_os("FAKE_IBCMD_ARTIFACT_SYMLINK") {
        std::os::unix::fs::symlink(target, &output).expect("fixture artifact symlink");
        return;
    }

    wait_for_test_release();
    stream_test_diagnostic(&source);
    if let Err(error) = write_artifact(&source, &output) {
        eprintln!("fake artifact write failed: {error}");
        process::exit(9);
    }
    println!("[WARN] fake build warning");
}

/// Match either the source path or an immediate descriptor name inside a source directory.
fn source_contains(source: &Path, needle: &OsStr) -> bool {
    let needle = needle.to_string_lossy();
    source.to_string_lossy().contains(needle.as_ref())
        || fs::read_dir(source).is_ok_and(|entries| {
            entries.filter_map(Result::ok).any(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .contains(needle.as_ref())
            })
        })
}

/// Coordinate a source mutation with the manifested-build scenario.
fn wait_for_test_release() {
    wait_for_release("FAKE_IBCMD_IMPORT_READY", "FAKE_IBCMD_IMPORT_CONTINUE");
}

/// Publish the exact fixture PID and wait for a release owned by the current test.
fn wait_for_release(ready_key: &str, continue_key: &str) {
    let Some(ready) = env::var_os(ready_key) else {
        return;
    };
    let Some(proceed) = env::var_os(continue_key) else {
        process::exit(9);
    };
    if let Err(error) = fs::write(&ready, process::id().to_string()) {
        eprintln!("fake ready marker failed: {error}");
        process::exit(9);
    }
    while !Path::new(&proceed).exists() {
        thread::sleep(Duration::from_millis(50));
    }
}

/// Emit a path-bearing line early enough to verify streaming presentation.
fn stream_test_diagnostic(source: &Path) {
    if !env_flag("FAKE_IBCMD_STREAM") {
        return;
    }
    println!(
        "[INFO] File: {}/DataProcessors/РаботаСФайлами/Forms/ПрисоединенныйФайл/Ext/Help/ru.html, checking",
        source.display()
    );
    thread::sleep(Duration::from_secs(2));
}

/// Write either fixed bytes or a file copied from the effective source snapshot.
fn write_artifact(source: &Path, output: &Path) -> io::Result<()> {
    let Some(relative) = env::var_os("FAKE_IBCMD_ARTIFACT_SOURCE_FILE") else {
        return fs::write(output, b"native-artifact");
    };
    let source_root = if source.is_file() {
        source.parent().unwrap_or(source)
    } else {
        source
    };
    fs::copy(source_root.join(relative), output).map(|_| ())
}

/// Return a path option passed as one native process argument.
fn option_path(arguments: &[OsString], prefix: &str) -> Option<PathBuf> {
    arguments.iter().find_map(|argument| {
        let value = argument.to_string_lossy();
        value.strip_prefix(prefix).map(PathBuf::from)
    })
}

/// Report whether an argument belongs to the option namespace used by the fixture.
fn is_option(argument: &OsStr) -> bool {
    argument.to_string_lossy().starts_with("--")
}

/// Interpret fixture feature flags exactly as the previous shell process did.
fn env_flag(name: &str) -> bool {
    env::var_os(name).is_some_and(|value| value == "1")
}
