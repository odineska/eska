use std::{
    env,
    ffi::{OsStr, OsString},
    io::{self, BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    thread,
    time::Duration,
};

#[cfg(unix)]
use std::sync::Arc;

use super::PlatformVersion;

#[cfg(unix)]
mod probe;

const IBCMD_ENV: &str = "ESKA_IBCMD";
const ARCH_ENV: &str = "ESKA_PLATFORM_ARCH";
const DISTROBOX_ENV: &str = "ESKA_DISTROBOX";

/// Native cancellation shares signal-hook subscriptions with short component queries on Unix.
#[cfg(unix)]
#[derive(Debug, Default)]
struct Cancellation {
    interrupted: Arc<AtomicBool>,
    handlers: OnceLock<Result<Vec<signal_hook::SigId>, String>>,
}

#[cfg(all(test, unix))]
mod cancellation_tests {
    use super::Cancellation;
    use signal_hook::consts::signal::{SIGINT, SIGTERM};
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    /// Native operation setup must neither replace nor lose component-query subscriptions.
    #[test]
    fn cancellation_coexists_with_queries_and_has_operation_ownership() {
        let before = Arc::new(AtomicBool::new(false));
        let first = signal_hook::flag::register(SIGINT, Arc::clone(&before)).unwrap();
        let native = Cancellation::default();
        native.begin().unwrap();
        let after = Arc::new(AtomicBool::new(false));
        let second = signal_hook::flag::register(SIGINT, Arc::clone(&after)).unwrap();
        signal_hook::low_level::raise(SIGINT).unwrap();
        assert!(before.load(Ordering::SeqCst));
        assert!(after.load(Ordering::SeqCst));
        assert!(native.interrupted.load(Ordering::SeqCst));
        native.begin().unwrap();
        assert!(!native.interrupted.load(Ordering::SeqCst));
        assert!(before.load(Ordering::SeqCst));
        signal_hook::low_level::unregister(first);
        signal_hook::low_level::unregister(second);
        drop(native);
        // Releasing a native context must keep another subscriber functional.
        let alive = Arc::new(AtomicBool::new(false));
        let handler = signal_hook::flag::register(SIGTERM, Arc::clone(&alive)).unwrap();
        let native = Cancellation::default();
        native.begin().unwrap();
        drop(native);
        signal_hook::low_level::raise(SIGTERM).unwrap();
        assert!(alive.load(Ordering::SeqCst));
        signal_hook::low_level::unregister(handler);
    }
}

#[cfg(unix)]
impl Cancellation {
    /// Clear only this tool's operation state; existing IPC subscriptions remain registered.
    fn begin(&self) -> Result<(), RunError> {
        self.handlers
            .get_or_init(|| self.install())
            .as_ref()
            .map_err(|error| RunError::SignalHandler(error.clone()))?;
        self.interrupted.store(false, Ordering::SeqCst);
        Ok(())
    }

    /// Register safe atomic callbacks without replacing another consumer's signal handlers.
    fn install(&self) -> Result<Vec<signal_hook::SigId>, String> {
        use signal_hook::consts::signal::{SIGHUP, SIGINT, SIGTERM};
        let mut handlers = Vec::new();
        for signal in [SIGINT, SIGTERM, SIGHUP] {
            match signal_hook::flag::register(signal, Arc::clone(&self.interrupted)) {
                Ok(handler) => handlers.push(handler),
                Err(error) => {
                    for handler in handlers {
                        signal_hook::low_level::unregister(handler);
                    }
                    return Err(error.to_string());
                }
            }
        }
        Ok(handlers)
    }
}

#[cfg(unix)]
impl Drop for Cancellation {
    /// The last native tool clone releases only its own callbacks.
    fn drop(&mut self) {
        if let Some(Ok(handlers)) = self.handlers.get() {
            for handler in handlers {
                signal_hook::low_level::unregister(*handler);
            }
        }
    }
}

#[cfg(windows)]
static INTERRUPTED: AtomicBool = AtomicBool::new(false);
#[cfg(windows)]
static SIGNAL_HANDLER: OnceLock<Result<(), String>> = OnceLock::new();

#[derive(Clone, Debug, Default)]
pub struct ToolOptions {
    #[cfg(unix)]
    inventory_deadline: Option<std::time::Instant>,
    #[cfg(unix)]
    cancellation: Option<eska_tool_runtime::Operation>,
    ibcmd: Option<PathBuf>,
    platform_arch: Option<String>,
    distrobox: Option<String>,
    runner: RunnerPreference,
    project_local: bool,
    ibcmd_in_container: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum RunnerPreference {
    #[default]
    Auto,
    Host,
    Distrobox,
}

impl ToolOptions {
    /// Create machine-local tool overrides supplied by the CLI.
    #[must_use]
    pub const fn new(
        ibcmd: Option<PathBuf>,
        platform_arch: Option<String>,
        distrobox: Option<String>,
    ) -> Self {
        Self {
            ibcmd_in_container: ibcmd.is_some() && distrobox.is_some(),
            #[cfg(unix)]
            inventory_deadline: None,
            #[cfg(unix)]
            cancellation: None,
            ibcmd,
            platform_arch,
            distrobox,
            runner: RunnerPreference::Auto,
            project_local: false,
        }
    }

    /// Inspect one inventory source without process or machine runner overrides.
    #[must_use]
    pub fn inventory_source(&self, container: Option<String>) -> Self {
        Self {
            #[cfg(unix)]
            inventory_deadline: Some(std::time::Instant::now() + std::time::Duration::from_secs(5)),
            ibcmd: None,
            ibcmd_in_container: false,
            runner: if container.is_some() {
                RunnerPreference::Distrobox
            } else {
                RunnerPreference::Host
            },
            distrobox: container,
            project_local: true,
            ..self.clone()
        }
    }

    /// A saved runner takes precedence over machine-wide process overrides.
    pub(crate) fn project_profile(ibcmd: Option<PathBuf>, distrobox: Option<String>) -> Self {
        let runner = if distrobox.is_some() {
            RunnerPreference::Distrobox
        } else {
            RunnerPreference::Host
        };
        Self {
            runner,
            project_local: true,
            ..Self::new(ibcmd, None, distrobox)
        }
    }

    fn explicit_ibcmd(&self) -> Option<PathBuf> {
        self.ibcmd.clone().or_else(|| {
            if self.project_local {
                None
            } else {
                env::var_os(IBCMD_ENV).map(PathBuf::from)
            }
        })
    }

    /// Resolve the configured container using the runner override precedence.
    #[must_use]
    pub fn distrobox_name(&self) -> Option<String> {
        self.distrobox.clone().or_else(|| {
            if self.project_local {
                None
            } else {
                env::var(DISTROBOX_ENV).ok()
            }
        })
    }

    /// Construct a terminal-free query from the home directory of an existing container.
    ///
    /// # Errors
    /// Rejects container names using the same rules as platform execution.
    pub fn distrobox_query(
        container: &str,
        program: &str,
        arguments: &[OsString],
    ) -> Result<Command, ToolError> {
        validate_component(container)
            .map_err(|()| ToolError::InvalidContainer(container.to_owned()))?;
        let mut command = Command::new("distrobox");
        // EOF at the creation prompt prevents Distrobox from creating a missing container.
        command
            .env("DBX_NON_INTERACTIVE", "0")
            .stdin(Stdio::null())
            .args([
                "enter",
                "--name",
                container,
                "--no-tty",
                "--no-workdir",
                "--",
            ])
            .arg(program)
            .args(arguments);
        Ok(command)
    }

    fn explicit_runner(&self, path: PathBuf) -> Result<(Runner, ToolSource), ToolError> {
        // Only a path paired with a selected container belongs to the container filesystem.
        if self.ibcmd_in_container
            && let Some(container) = &self.distrobox
        {
            validate_component(container)
                .map_err(|()| ToolError::InvalidContainer(container.clone()))?;
            return Ok((
                Runner::Distrobox {
                    container: container.clone(),
                    path: path.clone(),
                },
                ToolSource::Distrobox {
                    container: container.clone(),
                    path,
                },
            ));
        }
        validate_executable(&path)?;
        Ok((Runner::Host(path.clone()), ToolSource::Explicit(path)))
    }

    /// Preserve the caller's sticky Unix state before any discovery subprocess starts.
    #[cfg(unix)]
    #[must_use]
    pub fn with_cancellation(mut self, scope: eska_tool_runtime::Operation) -> Self {
        self.cancellation = Some(scope);
        self
    }

    /// Add machine-local defaults loaded from the global config.
    #[must_use]
    pub fn with_machine_defaults(
        mut self,
        runner: RunnerPreference,
        platform_arch: Option<String>,
        distrobox: Option<String>,
    ) -> Self {
        self.runner = runner;
        if self.platform_arch.is_none() && env::var_os(ARCH_ENV).is_none() {
            self.platform_arch = platform_arch;
        }
        if self.distrobox.is_none() && env::var_os(DISTROBOX_ENV).is_none() {
            self.distrobox = distrobox;
        }
        self
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ToolSource {
    Explicit(PathBuf),
    Path(PathBuf),
    Standard(PathBuf),
    Distrobox { container: String, path: PathBuf },
}

impl ToolSource {
    fn runner(&self) -> Runner {
        match self {
            Self::Explicit(path) | Self::Path(path) | Self::Standard(path) => {
                Runner::Host(path.clone())
            }
            Self::Distrobox { container, path } => Runner::Distrobox {
                container: container.clone(),
                path: path.clone(),
            },
        }
    }

    /// Return the stable runner kind represented by this discovered tool source.
    #[must_use]
    pub const fn runner_kind(&self) -> &'static str {
        match self {
            Self::Explicit(_) | Self::Path(_) | Self::Standard(_) => "host",
            Self::Distrobox { .. } => "distrobox",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum Runner {
    Host(PathBuf),
    Distrobox { container: String, path: PathBuf },
}

#[derive(Clone, Debug)]
pub struct Ibcmd {
    #[cfg(unix)]
    cancellation: Arc<Cancellation>,
    #[cfg(unix)]
    outer_cancellation: Option<eska_tool_runtime::Operation>,
    runner: Runner,
    source: ToolSource,
    version: PlatformVersion,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InstalledPlatform {
    version: PlatformVersion,
    source: ToolSource,
}

impl InstalledPlatform {
    #[must_use]
    pub const fn version(&self) -> &PlatformVersion {
        &self.version
    }

    #[must_use]
    pub const fn source(&self) -> &ToolSource {
        &self.source
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProcessStream {
    Stdout,
    Stderr,
}

impl Ibcmd {
    /// Return the stable kind of runner used for this platform installation.
    #[must_use]
    pub const fn runner_kind(&self) -> &'static str {
        self.source.runner_kind()
    }

    /// Check whether the matching Designer executable required by `eska patch` exists.
    ///
    /// # Errors
    /// Returns an I/O error when the configured Distrobox runner cannot be inspected.
    pub fn designer_available(&self) -> Result<bool, io::Error> {
        self.program_available("1cv8")
    }

    pub(crate) fn program_available(&self, name: &str) -> Result<bool, io::Error> {
        let program = self.sibling_program(name);
        let path = match program.runner {
            Runner::Host(path) | Runner::Distrobox { path, .. } => path,
        };
        match &self.runner {
            Runner::Host(_) => Ok(path.is_file()),
            Runner::Distrobox { container, .. } => {
                let options = ToolOptions::default();
                #[cfg(unix)]
                let options = ToolOptions {
                    cancellation: self.outer_cancellation.clone(),
                    ..options
                };
                let runner = Runner::Distrobox {
                    container: container.clone(),
                    path: "test".into(),
                };
                probe_runner(&runner, &["-f".into(), path.into_os_string()], &options)
                    .map(|output| output.status.success())
            }
        }
    }

    /// Run the matching Designer executable through the same interruptible runner.
    ///
    /// # Errors
    /// Returns native process, output or cancellation errors while reaping the owned runner.
    pub fn run_designer(
        &self,
        arguments: Vec<OsString>,
        pid_file: &Path,
    ) -> Result<Output, RunError> {
        self.sibling_program("1cv8")
            .run_interruptible(arguments, pid_file, &mut |_, _| {})
    }

    pub(crate) fn sibling_program(&self, name: &str) -> Self {
        let mut program = self.clone();
        let path = match &mut program.runner {
            Runner::Host(path) | Runner::Distrobox { path, .. } => path,
        };
        let filename = if path.extension() == Some(OsStr::new("exe")) {
            format!("{name}.exe")
        } else {
            name.to_owned()
        };
        path.set_file_name(filename);
        program
    }
    /// Discover `ibcmd` for a project series or an exact platform request.
    ///
    /// Explicit CLI values take precedence over environment values. Distrobox is
    /// considered only when its container is explicitly configured.
    ///
    /// # Errors
    /// Returns a structured error when an override is unsafe, the executable is
    /// unavailable, its version cannot be read, or no installed build matches.
    pub fn discover(expected: &PlatformVersion, options: &ToolOptions) -> Result<Self, ToolError> {
        if expected.is_series() && options.explicit_ibcmd().is_none() {
            return discover_series(expected, options)
                .map(|platform| Self::from_installation(platform, options));
        }

        let arch = options
            .platform_arch
            .clone()
            .or_else(|| env::var(ARCH_ENV).ok())
            .unwrap_or_else(default_architecture);
        validate_component(&arch).map_err(|()| ToolError::InvalidArchitecture(arch.clone()))?;

        let distrobox_override = options.distrobox_name();
        let runner_preference = if distrobox_override.is_some() {
            RunnerPreference::Distrobox
        } else {
            options.runner
        };

        let (runner, source) = if let Some(path) = options.explicit_ibcmd() {
            options.explicit_runner(path)?
        } else if runner_preference != RunnerPreference::Distrobox
            && let Some(path) = find_on_path("ibcmd")
        {
            return discover_host_path(expected, options, path, standard_path(&arch, expected))
                .map(|platform| Self::from_installation(platform, options));
        } else {
            let standard = standard_path(&arch, expected);
            if runner_preference != RunnerPreference::Distrobox && standard.is_file() {
                (
                    Runner::Host(standard.clone()),
                    ToolSource::Standard(standard),
                )
            } else if runner_preference != RunnerPreference::Host
                && let Some(container) = distrobox_override
            {
                validate_component(&container)
                    .map_err(|()| ToolError::InvalidContainer(container.clone()))?;
                let path = PathBuf::from(format!("/opt/1cv8/{arch}/{}/ibcmd", expected.as_str()));
                (
                    Runner::Distrobox {
                        container: container.clone(),
                        path: path.clone(),
                    },
                    ToolSource::Distrobox { container, path },
                )
            } else {
                return Err(ToolError::NotFound {
                    expected: expected.clone(),
                    standard,
                });
            }
        };

        let platform = platform_from_runner(&runner, source, options)?;
        if !expected.matches_installation(platform.version()) {
            return Err(ToolError::VersionMismatch {
                expected: expected.clone(),
                actual: platform.version,
                source: Box::new(platform.source),
            });
        }
        Ok(Self::from_installation(platform, options))
    }

    pub(crate) fn from_installation(platform: InstalledPlatform, options: &ToolOptions) -> Self {
        let runner = platform.source.runner();
        #[cfg(not(unix))]
        let _ = options;
        Self {
            #[cfg(unix)]
            cancellation: Arc::new(Cancellation::default()),
            #[cfg(unix)]
            outer_cancellation: options.cancellation.clone(),
            runner,
            source: platform.source,
            version: platform.version,
        }
    }

    /// Scan platform installations available through the effective runner.
    ///
    /// # Errors
    /// Returns a structured error when the runner cannot be inspected or a candidate is invalid.
    pub fn installed(options: &ToolOptions) -> Result<Vec<InstalledPlatform>, ToolError> {
        let mut installed = Vec::new();
        for candidate in installation_candidates(options)? {
            let version = candidate.version.clone();
            let container = matches!(candidate.source, ToolSource::Distrobox { .. });
            let platform = candidate.verify(options)?;
            if !container || version.is_none() || version.as_ref() == Some(platform.version()) {
                installed.push(platform);
            }
        }
        installed.sort_by(|left, right| right.version.cmp(&left.version));
        installed.dedup_by(|left, right| left.version == right.version);
        Ok(installed)
    }

    #[must_use]
    pub const fn source(&self) -> &ToolSource {
        &self.source
    }

    #[must_use]
    pub const fn version(&self) -> &PlatformVersion {
        &self.version
    }

    /// Standalone file import and export were introduced for the 8.5.4 series.
    #[must_use]
    pub(crate) fn supports_standalone_config_files(&self) -> bool {
        self.version.series_components() >= [8, 5, 4]
    }

    /// Share a caller's Unix cancellation lifetime across process queries and native setup.
    #[cfg(unix)]
    #[must_use]
    pub fn with_cancellation(mut self, operation: eska_tool_runtime::Operation) -> Self {
        self.outer_cancellation = Some(operation);
        self
    }

    /// Clear only native state; cancellation from the surrounding operation remains sticky.
    ///
    /// # Errors
    /// Returns an error if the OS cannot register cancellation handlers.
    pub fn begin_interruptible_operation(&self) -> Result<(), RunError> {
        #[cfg(unix)]
        {
            self.cancellation.begin()?;
            if self.was_interrupted() {
                Err(RunError::Interrupted)
            } else {
                Ok(())
            }
        }
        #[cfg(windows)]
        {
            install_signal_handler()?;
            INTERRUPTED.store(false, Ordering::SeqCst);
            Ok(())
        }
    }

    #[must_use]
    pub fn was_interrupted(&self) -> bool {
        #[cfg(unix)]
        {
            self.cancellation.interrupted.load(Ordering::SeqCst)
                || self
                    .outer_cancellation
                    .as_ref()
                    .is_some_and(eska_tool_runtime::Operation::is_cancelled)
        }
        #[cfg(windows)]
        {
            INTERRUPTED.load(Ordering::SeqCst)
        }
    }

    /// Run one verified `ibcmd` command without invoking a shell for host paths.
    ///
    /// # Errors
    /// Returns an I/O error if the selected process cannot be started or waited for.
    pub fn run<I, S>(&self, arguments: I) -> Result<Output, io::Error>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        run_runner(&self.runner, arguments)
    }

    /// Run a build command and terminate its exact child process after Ctrl+C or termination.
    ///
    /// # Errors
    /// Returns a structured error when the signal handler or process lifecycle fails.
    pub fn run_interruptible<I, S, F>(
        &self,
        arguments: I,
        pid_file: &Path,
        on_output: &mut F,
    ) -> Result<Output, RunError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
        F: FnMut(ProcessStream, &[u8]),
    {
        self.run_owned(arguments, pid_file, None, None, on_output, None)
    }

    pub(crate) fn run_owned<I, S, F>(
        &self,
        arguments: I,
        pid_file: &Path,
        cwd: Option<&Path>,
        input: Option<std::fs::File>,
        on_output: &mut F,
        cancelled: Option<&AtomicBool>,
    ) -> Result<Output, RunError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
        F: FnMut(ProcessStream, &[u8]),
    {
        self.run_owned_bounded(
            arguments,
            pid_file,
            cwd,
            input,
            on_output,
            (cancelled, usize::MAX, None),
        )
    }

    pub(crate) fn run_owned_bounded<I, S, F>(
        &self,
        arguments: I,
        pid_file: &Path,
        cwd: Option<&Path>,
        input: Option<std::fs::File>,
        on_output: &mut F,
        options: (Option<&AtomicBool>, usize, Option<&mut dyn FnMut()>),
    ) -> Result<Output, RunError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
        F: FnMut(ProcessStream, &[u8]),
    {
        let (cancelled, output_limit, mut on_tick) = options;
        let arguments: Vec<_> = arguments
            .into_iter()
            .map(|argument| argument.as_ref().to_os_string())
            .collect();
        let mut command = interruptible_runner_command(&self.runner, &arguments, pid_file);
        if let Err(error) = std::fs::remove_file(pid_file)
            && error.kind() != io::ErrorKind::NotFound
        {
            return Err(RunError::Io(error));
        }
        if let Some(cwd) = cwd {
            command.current_dir(cwd);
        }
        command.stdin(input.map_or_else(Stdio::null, Stdio::from));
        let mut child = command
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(RunError::Io)?;
        let stdout = child.stdout.take().ok_or(RunError::MissingPipe)?;
        let stderr = child.stderr.take().ok_or(RunError::MissingPipe)?;
        let (sender, receiver) = mpsc::sync_channel(64);
        let stdout_sender = sender.clone();
        let stdout = thread::spawn(move || {
            read_pipe(stdout, ProcessStream::Stdout, &stdout_sender, output_limit)
        });
        let stderr =
            thread::spawn(move || read_pipe(stderr, ProcessStream::Stderr, &sender, output_limit));
        let mut stdout_bytes = Vec::new();
        let mut stderr_bytes = Vec::new();
        let mut overflow = [false; 2];
        let (status, interrupted) = loop {
            if let Some(tick) = &mut on_tick {
                tick();
            }
            let saturated = drain_output(
                &receiver,
                &mut stdout_bytes,
                &mut stderr_bytes,
                on_output,
                output_limit,
                &mut overflow,
            );
            if self.was_interrupted() || cancelled.is_some_and(|flag| flag.load(Ordering::Acquire))
            {
                terminate_distrobox_process(&self.runner, pid_file);
                child.kill().map_err(RunError::Io)?;
                break (child.wait().map_err(RunError::Io)?, true);
            }
            if let Some(status) = child.try_wait().map_err(RunError::Io)? {
                break (status, false);
            }
            if !saturated {
                thread::sleep(Duration::from_millis(25));
            }
        };
        // Readers may still be draining a final burst after process exit. Keep
        // receiving until both stop so bounded queues cannot deadlock their join.
        while !stdout.is_finished() || !stderr.is_finished() {
            let saturated = drain_output(
                &receiver,
                &mut stdout_bytes,
                &mut stderr_bytes,
                on_output,
                output_limit,
                &mut overflow,
            );
            if !saturated {
                thread::sleep(Duration::from_millis(1));
            }
        }
        join_reader(stdout)?;
        join_reader(stderr)?;
        drain_output(
            &receiver,
            &mut stdout_bytes,
            &mut stderr_bytes,
            on_output,
            output_limit,
            &mut overflow,
        );
        let output = Output {
            status,
            stdout: stdout_bytes,
            stderr: stderr_bytes,
        };
        if interrupted {
            Err(RunError::Interrupted)
        } else {
            Ok(output)
        }
    }

    pub(crate) fn spawn_managed_debug_server(
        &self,
        mut arguments: Vec<OsString>,
        pid_file: &Path,
        notification_arg: OsString,
    ) -> io::Result<DebugServerChild> {
        let program = self.sibling_program("dbgs");
        if matches!(program.runner, Runner::Host(_)) {
            arguments.push(format!("--ownerPID={}", std::process::id()).into());
        }
        arguments.push(notification_arg.clone());
        let child = interruptible_runner_command(&program.runner, &arguments, pid_file)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        Ok(DebugServerChild {
            child,
            runner: program.runner,
            pid_file: pid_file.to_path_buf(),
            notification_arg,
        })
    }
}

#[derive(Debug)]
pub enum RunError {
    SignalHandler(String),
    Io(io::Error),
    MissingPipe,
    ReaderPanicked,
    Interrupted,
}

#[derive(Debug)]
pub enum ToolError {
    InvalidArchitecture(String),
    InvalidContainer(String),
    InvalidExecutable(PathBuf),
    DistroboxContainerRequired,
    Scan {
        path: PathBuf,
        source: io::Error,
    },
    ScanCommandFailed {
        container: String,
        stderr: String,
    },
    NotFound {
        expected: PlatformVersion,
        standard: PathBuf,
    },
    SeriesNotFound {
        expected: PlatformVersion,
        available: Vec<PlatformVersion>,
    },
    Run(io::Error),
    VersionCommandFailed {
        source: ToolSource,
        stderr: String,
    },
    VersionUnreadable(ToolSource),
    VersionMismatch {
        expected: PlatformVersion,
        actual: PlatformVersion,
        source: Box<ToolSource>,
    },
}

/// A PATH wrapper may target another version even when the requested installation exists.
fn discover_host_path(
    expected: &PlatformVersion,
    options: &ToolOptions,
    path: PathBuf,
    standard: PathBuf,
) -> Result<InstalledPlatform, ToolError> {
    let verify = |source: ToolSource| {
        let platform = platform_from_runner(&source.runner(), source, options)?;
        if !expected.matches_installation(platform.version()) {
            return Err(ToolError::VersionMismatch {
                expected: expected.clone(),
                actual: platform.version,
                source: Box::new(platform.source),
            });
        }
        Ok(platform)
    };
    match verify(ToolSource::Path(path)) {
        Err(
            ToolError::VersionCommandFailed { .. }
            | ToolError::VersionUnreadable(_)
            | ToolError::VersionMismatch { .. },
        ) if standard.is_file() => verify(ToolSource::Standard(standard)),
        result => result,
    }
}

/// Select a series without probing unrelated installations or hiding process errors.
fn discover_series(
    expected: &PlatformVersion,
    options: &ToolOptions,
) -> Result<InstalledPlatform, ToolError> {
    select_series(expected, options, installation_candidates(options)?)
}

fn select_series(
    expected: &PlatformVersion,
    options: &ToolOptions,
    mut candidates: Vec<InstallationCandidate>,
) -> Result<InstalledPlatform, ToolError> {
    // PATH has no reliable version hint. Inspect it before pruning standard builds.
    let path = candidates
        .iter()
        .position(|candidate| candidate.version.is_none())
        .map(|index| candidates.remove(index).verify(options));
    let (path, path_error) = match path {
        Some(Ok(platform)) => (Some(platform), None),
        Some(Err(
            error @ (ToolError::VersionCommandFailed { .. } | ToolError::VersionUnreadable(_)),
        )) => (None, Some(error)),
        Some(Err(error)) => return Err(error),
        None => (None, None),
    };
    candidates.sort_by(|left, right| right.version.cmp(&left.version));
    let mut available: Vec<_> = candidates
        .iter()
        .filter_map(|candidate| candidate.version.clone())
        .collect();
    if let Some(platform) = &path {
        available.push(platform.version.clone());
    }
    let selected = path.filter(|platform| expected.matches_installation(platform.version()));
    let mut candidate_error = None;
    for candidate in candidates {
        let Some(version) = &candidate.version else {
            continue;
        };
        if !expected.matches_installation(version)
            || selected
                .as_ref()
                .is_some_and(|platform| version < platform.version())
        {
            continue;
        }
        if let Some(platform) = &selected
            && version == platform.version()
            && same_host_executable(&candidate.source, &platform.source)
        {
            return Ok(InstalledPlatform {
                version: version.clone(),
                source: candidate.source,
            });
        }
        let platform = match candidate.verify(options) {
            Ok(platform) => platform,
            Err(
                error @ (ToolError::VersionCommandFailed { .. } | ToolError::VersionUnreadable(_)),
            ) => {
                candidate_error.get_or_insert(error);
                continue;
            }
            Err(error) => return Err(error),
        };
        if &platform.version != version {
            candidate_error.get_or_insert_with(|| ToolError::VersionMismatch {
                expected: version.clone(),
                actual: platform.version,
                source: Box::new(platform.source),
            });
            continue;
        }
        return Ok(platform);
    }
    if let Some(platform) = selected {
        return Ok(platform);
    }
    if let Some(error) = candidate_error.or(path_error) {
        return Err(error);
    }
    available.sort_by(|left, right| right.cmp(left));
    available.dedup();
    Err(ToolError::SeriesNotFound {
        expected: expected.clone(),
        available,
    })
}

fn same_host_executable(left: &ToolSource, right: &ToolSource) -> bool {
    match (left.runner(), right.runner()) {
        (Runner::Host(left), Runner::Host(right)) => {
            left == right
                || left
                    .canonicalize()
                    .ok()
                    .zip(right.canonicalize().ok())
                    .is_some_and(|(left, right)| left == right)
        }
        _ => false,
    }
}

/// An unverified location; standard directory names provide a version hint only.
struct InstallationCandidate {
    source: ToolSource,
    version: Option<PlatformVersion>,
}

impl InstallationCandidate {
    fn verify(&self, options: &ToolOptions) -> Result<InstalledPlatform, ToolError> {
        platform_from_runner(&self.source.runner(), self.source.clone(), options)
    }
}

fn installation_candidates(options: &ToolOptions) -> Result<Vec<InstallationCandidate>, ToolError> {
    let arch = options
        .platform_arch
        .clone()
        .or_else(|| env::var(ARCH_ENV).ok())
        .unwrap_or_else(default_architecture);
    validate_component(&arch).map_err(|()| ToolError::InvalidArchitecture(arch.clone()))?;
    if let Some(path) = options.explicit_ibcmd() {
        let (_, source) = options.explicit_runner(path)?;
        return Ok(vec![InstallationCandidate {
            source,
            version: None,
        }]);
    }
    if let Some(container) = options.distrobox_name() {
        return scan_distrobox(&container, &arch, options);
    }
    if options.runner == RunnerPreference::Distrobox {
        return Err(ToolError::DistroboxContainerRequired);
    }
    scan_host(&arch)
}

/// Enumerate standard host installation directories without starting their executables.
fn scan_host(arch: &str) -> Result<Vec<InstallationCandidate>, ToolError> {
    let mut installed = Vec::new();
    for root in standard_roots(arch) {
        let entries = match std::fs::read_dir(&root) {
            Ok(entries) => entries,
            Err(source) if source.kind() == io::ErrorKind::NotFound => continue,
            Err(source) => return Err(ToolError::Scan { path: root, source }),
        };
        for entry in entries {
            let entry = entry.map_err(|source| ToolError::Scan {
                path: root.clone(),
                source,
            })?;
            let Some(version) = entry
                .file_name()
                .to_str()
                .and_then(|value| PlatformVersion::parse_exact(value).ok())
            else {
                continue;
            };
            let path = standard_executable(&entry.path());
            if path.is_file() {
                installed.push(InstallationCandidate {
                    source: ToolSource::Standard(path),
                    version: Some(version),
                });
            }
        }
    }
    if let Some(path) = find_on_path("ibcmd") {
        installed.push(InstallationCandidate {
            source: ToolSource::Path(path),
            version: None,
        });
    }
    Ok(installed)
}

/// Enumerate standard Linux installations inside a Distrobox container.
fn scan_distrobox(
    container: &str,
    arch: &str,
    options: &ToolOptions,
) -> Result<Vec<InstallationCandidate>, ToolError> {
    validate_component(container)
        .map_err(|()| ToolError::InvalidContainer(container.to_owned()))?;
    let root = format!("/opt/1cv8/{arch}");
    let runner = Runner::Distrobox {
        container: container.to_owned(),
        path: "find".into(),
    };
    let arguments = [
        root.as_str(),
        "-mindepth",
        "2",
        "-maxdepth",
        "2",
        "-type",
        "f",
        "-name",
        "ibcmd",
    ]
    .map(OsString::from);
    let output = probe_runner(&runner, &arguments, options)?;
    if !output.status.success() {
        return Err(ToolError::ScanCommandFailed {
            container: container.to_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        });
    }
    let mut installed = Vec::new();
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        let path = PathBuf::from(line.trim());
        let Some(version) = path
            .parent()
            .and_then(Path::file_name)
            .and_then(OsStr::to_str)
            .and_then(|value| PlatformVersion::parse_exact(value).ok())
        else {
            continue;
        };
        let source = ToolSource::Distrobox {
            container: container.to_owned(),
            path,
        };
        installed.push(InstallationCandidate {
            source,
            version: Some(version),
        });
    }
    Ok(installed)
}

/// Read and validate the version reported by one candidate executable.
fn platform_from_runner(
    runner: &Runner,
    source: ToolSource,
    options: &ToolOptions,
) -> Result<InstalledPlatform, ToolError> {
    let output = probe_runner(runner, &["--version".into()], options)?;
    if !output.status.success() {
        return Err(ToolError::VersionCommandFailed {
            source,
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        });
    }
    let version = parse_version(&output.stdout, &output.stderr)
        .ok_or_else(|| ToolError::VersionUnreadable(source.clone()))?;
    Ok(InstalledPlatform { version, source })
}

/// Discovery probes share caller cancellation and bounded process ownership before verification.
fn probe_runner(
    runner: &Runner,
    arguments: &[OsString],
    options: &ToolOptions,
) -> Result<Output, io::Error> {
    #[cfg(unix)]
    {
        probe::output(
            runner,
            arguments,
            options.cancellation.as_ref(),
            options.inventory_deadline,
        )
    }
    #[cfg(not(unix))]
    {
        let _ = options;
        run_runner(runner, arguments)
    }
}

/// Run either the host executable or Distrobox with values passed as distinct arguments.
fn run_runner<I, S>(runner: &Runner, arguments: I) -> Result<Output, io::Error>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let arguments: Vec<OsString> = arguments
        .into_iter()
        .map(|argument| argument.as_ref().to_os_string())
        .collect();
    runner_command(runner, &arguments).output()
}

/// Construct a command without concatenating user-controlled values into shell text.
fn runner_command(runner: &Runner, arguments: &[OsString]) -> Command {
    match runner {
        Runner::Host(path) => {
            let mut command = Command::new(path);
            command.args(arguments);
            command
        }
        Runner::Distrobox { container, path } => {
            let mut command = Command::new("distrobox");
            command
                .args(["enter", "--name", container, "--"])
                .arg(path)
                .args(arguments);
            command
        }
    }
}

/// Wrap Distrobox commands so the exact container-side ibcmd PID is observable.
fn interruptible_runner_command(
    runner: &Runner,
    arguments: &[OsString],
    pid_file: &Path,
) -> Command {
    match runner {
        Runner::Host(_) => runner_command(runner, arguments),
        Runner::Distrobox { container, path } => {
            let mut command = Command::new("distrobox");
            command.args(["enter", "--name", container, "--no-tty", "--"]);
            command.args(recorded_arguments(path, arguments, pid_file));
            command
        }
    }
}

/// Record the container-side process before replacing the wrapper with the requested tool.
fn recorded_arguments(path: &Path, arguments: &[OsString], pid_file: &Path) -> Vec<OsString> {
    [
        OsString::from("sh"),
        OsString::from("-c"),
        OsString::from("printf '%s\\n' \"$$\" > \"$1\" || exit 1; shift; exec \"$@\""),
        OsString::from("sh"),
        pid_file.as_os_str().to_owned(),
        path.as_os_str().to_owned(),
    ]
    .into_iter()
    .chain(arguments.iter().cloned())
    .collect()
}

/// Signal only the recorded container-side ibcmd process before stopping the adapter.
fn terminate_distrobox_process(runner: &Runner, pid_file: &Path) {
    let Runner::Distrobox { container, .. } = runner else {
        return;
    };
    let Ok(pid) = std::fs::read_to_string(pid_file) else {
        return;
    };
    let pid = pid.trim();
    if pid.is_empty() || !pid.bytes().all(|byte| byte.is_ascii_digit()) {
        return;
    }
    let _ = Command::new("distrobox")
        .args([
            "enter",
            "--name",
            container,
            "--",
            "sh",
            "-c",
            "kill -TERM \"$1\"",
            "sh",
            pid,
        ])
        .output();
}

pub struct DebugServerChild {
    child: std::process::Child,
    runner: Runner,
    pid_file: PathBuf,
    notification_arg: OsString,
}

impl DebugServerChild {
    pub(crate) fn stopped(&mut self) -> io::Result<bool> {
        self.child.try_wait().map(|status| status.is_some())
    }
}

impl Drop for DebugServerChild {
    fn drop(&mut self) {
        if let Runner::Distrobox { container, .. } = &self.runner
            && let Ok(pid) = std::fs::read_to_string(&self.pid_file)
            && let Ok(pid) = pid.trim().parse::<u32>()
            && pid > 1
        {
            // The notification path is unique to this spawn. Verify it before signaling a
            // container PID, even when the runner exited first or a PID was reused.
            if let Ok(mut stop) = Command::new("distrobox")
                .args(["enter", "--name", container, "--no-tty", "--", "sh", "-c",
                    "tr '\\000' '\\n' < \"/proc/$1/cmdline\" | grep -Fqx -- \"$2\" && kill -KILL \"$1\"", "sh"])
                .arg(pid.to_string())
                .arg(&self.notification_arg)
                .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()
            {
                let deadline = std::time::Instant::now() + Duration::from_secs(2);
                while matches!(stop.try_wait(), Ok(None)) && std::time::Instant::now() < deadline {
                    thread::sleep(Duration::from_millis(20));
                }
                let _ = stop.kill();
                let _ = stop.wait();
            }
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Install one Windows console handler that records cancellation for the active build command.
#[cfg(windows)]
fn install_signal_handler() -> Result<(), RunError> {
    SIGNAL_HANDLER
        .get_or_init(|| {
            ctrlc::set_handler(|| INTERRUPTED.store(true, Ordering::SeqCst))
                .map_err(|error| error.to_string())
        })
        .clone()
        .map_err(RunError::SignalHandler)
}

#[derive(Debug)]
struct ProcessLine {
    stream: ProcessStream,
    bytes: Vec<u8>,
}

/// Read complete diagnostic lines without requiring UTF-8 or process completion.
fn read_pipe(
    pipe: impl io::Read,
    stream: ProcessStream,
    sender: &SyncSender<ProcessLine>,
    output_limit: usize,
) -> io::Result<()> {
    let mut reader = BufReader::new(pipe);
    loop {
        let mut bytes = Vec::new();
        if output_limit == usize::MAX {
            if reader.read_until(b'\n', &mut bytes)? == 0 {
                return Ok(());
            }
        } else {
            let mut chunk = [0_u8; 8192];
            let count = io::Read::read(&mut reader, &mut chunk)?;
            if count == 0 {
                return Ok(());
            }
            bytes.extend_from_slice(&chunk[..count]);
        }
        if sender.send(ProcessLine { stream, bytes }).is_err() {
            return Ok(());
        }
    }
}

/// Deliver available lines and retain complete stdout/stderr for structured errors.
fn drain_output<F>(
    receiver: &Receiver<ProcessLine>,
    stdout: &mut Vec<u8>,
    stderr: &mut Vec<u8>,
    on_output: &mut F,
    limit: usize,
    overflow: &mut [bool; 2],
) -> bool
where
    F: FnMut(ProcessStream, &[u8]),
{
    let mut delivered = 0;
    for line in receiver.try_iter().take(64) {
        delivered += 1;
        let (retained, exceeded) = match line.stream {
            ProcessStream::Stdout => (&mut *stdout, &mut overflow[0]),
            ProcessStream::Stderr => (&mut *stderr, &mut overflow[1]),
        };
        if !*exceeded {
            if retained.len().saturating_add(line.bytes.len()) <= limit {
                retained.extend_from_slice(&line.bytes);
            } else {
                // A truncated prefix could hide duplicate generation records. Discard
                // the entire stream so callers must perform authoritative inspection.
                retained.clear();
                *exceeded = true;
            }
        }
        on_output(line.stream, &line.bytes);
    }
    delivered == 64
}

/// Convert a pipe reader thread into a structured process error.
fn join_reader(handle: thread::JoinHandle<io::Result<()>>) -> Result<(), RunError> {
    handle
        .join()
        .map_err(|_| RunError::ReaderPanicked)?
        .map_err(RunError::Io)
}

/// Reject values that could be interpreted as paths or command options.
fn validate_component(value: &str) -> Result<(), ()> {
    if value.is_empty()
        || value.starts_with('-')
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
    {
        return Err(());
    }
    Ok(())
}

/// Require an explicit path to name an existing regular file.
fn validate_executable(path: &Path) -> Result<(), ToolError> {
    if path.is_file() {
        Ok(())
    } else {
        Err(ToolError::InvalidExecutable(path.to_owned()))
    }
}

/// Return the first regular file matching an executable name on PATH.
fn find_on_path(name: &str) -> Option<PathBuf> {
    env::var_os("PATH").and_then(|paths| {
        env::split_paths(&paths)
            .map(|directory| directory.join(executable_name(name)))
            .find(|candidate| candidate.is_file())
    })
}

#[cfg(windows)]
/// Add the native executable suffix on Windows.
fn executable_name(name: &str) -> String {
    format!("{name}.exe")
}

#[cfg(not(windows))]
/// Preserve executable names on Unix-like hosts.
const fn executable_name(name: &str) -> &str {
    name
}

#[cfg(windows)]
/// Resolve the standard Windows 1C installation path.
fn standard_path(arch: &str, version: &PlatformVersion) -> PathBuf {
    standard_executable(&standard_roots(arch)[0].join(version.as_str()))
}

#[cfg(windows)]
/// Return the native Windows installation root for the selected architecture.
fn standard_roots(arch: &str) -> Vec<PathBuf> {
    let root = if arch == "i386" {
        env::var_os("ProgramFiles(x86)")
    } else {
        env::var_os("ProgramFiles")
    }
    .map_or_else(|| PathBuf::from(r"C:\Program Files"), PathBuf::from);
    vec![root.join("1cv8")]
}

#[cfg(windows)]
/// Append the Windows ibcmd location below a version directory.
fn standard_executable(version_directory: &Path) -> PathBuf {
    version_directory.join("bin").join("ibcmd.exe")
}

#[cfg(not(windows))]
/// Resolve the standard Linux 1C installation path.
fn standard_path(arch: &str, version: &PlatformVersion) -> PathBuf {
    PathBuf::from("/opt/1cv8")
        .join(arch)
        .join(version.as_str())
        .join("ibcmd")
}

#[cfg(not(windows))]
/// Return the standard Linux installation root for the selected architecture.
fn standard_roots(arch: &str) -> Vec<PathBuf> {
    vec![PathBuf::from("/opt/1cv8").join(arch)]
}

#[cfg(not(windows))]
/// Append the Linux ibcmd location below a version directory.
fn standard_executable(version_directory: &Path) -> PathBuf {
    version_directory.join("ibcmd")
}

/// Map Rust target architectures to 1C distribution directory names.
fn default_architecture() -> String {
    match env::consts::ARCH {
        "x86" => "i386".to_owned(),
        "aarch64" => "arm64".to_owned(),
        arch => arch.to_owned(),
    }
}

/// Extract exactly one four-component numeric version token from command output.
fn parse_version(stdout: &[u8], stderr: &[u8]) -> Option<PlatformVersion> {
    String::from_utf8_lossy(stdout)
        .split_whitespace()
        .chain(String::from_utf8_lossy(stderr).split_whitespace())
        .find_map(|token| {
            let token = token
                .trim_matches(|character: char| !character.is_ascii_digit() && character != '.');
            PlatformVersion::parse_exact(token).ok()
        })
}

impl From<io::Error> for ToolError {
    /// Preserve process startup and wait failures as structured tool errors.
    fn from(value: io::Error) -> Self {
        Self::Run(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn saturated_output_requests_another_batch_without_a_polling_pause() {
        let (sender, receiver) = mpsc::sync_channel(64);
        for _ in 0..64 {
            sender
                .send(ProcessLine {
                    stream: ProcessStream::Stdout,
                    bytes: vec![b'x'],
                })
                .unwrap();
        }
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut overflow = [false; 2];
        let mut notifications = 0;
        assert!(drain_output(
            &receiver,
            &mut stdout,
            &mut stderr,
            &mut |_, _| notifications += 1,
            1024,
            &mut overflow
        ));
        assert_eq!(notifications, 64);
        assert!(!drain_output(
            &receiver,
            &mut stdout,
            &mut stderr,
            &mut |_, _| {},
            1024,
            &mut overflow
        ));
    }

    #[test]
    fn bounded_pipe_delivers_cr_activity_before_eof() {
        struct Pipe(Receiver<Vec<u8>>);
        impl io::Read for Pipe {
            fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
                let Ok(bytes) = self.0.recv() else {
                    return Ok(0);
                };
                buffer[..bytes.len()].copy_from_slice(&bytes);
                Ok(bytes.len())
            }
        }
        let (writer, input) = mpsc::channel();
        let (sender, receiver) = mpsc::sync_channel(64);
        let worker =
            thread::spawn(move || read_pipe(Pipe(input), ProcessStream::Stdout, &sender, 1024));
        writer
            .send(b"[INFO] Accepting changes...\r".to_vec())
            .unwrap();
        let notification = receiver.recv_timeout(Duration::from_secs(2));
        drop(writer);
        worker.join().unwrap().unwrap();
        assert_eq!(
            notification.unwrap().bytes,
            b"[INFO] Accepting changes...\r"
        );
    }

    #[test]
    fn bounded_capture_discards_truncated_stream_without_losing_notifications() {
        let (sender, receiver) = mpsc::sync_channel(8);
        for (stream, bytes) in [
            (ProcessStream::Stdout, b"1234".as_slice()),
            (ProcessStream::Stderr, b"err".as_slice()),
            (ProcessStream::Stdout, b"5678".as_slice()),
            (ProcessStream::Stdout, b"x".as_slice()),
        ] {
            sender
                .send(ProcessLine {
                    stream,
                    bytes: bytes.to_vec(),
                })
                .unwrap();
        }
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut overflow = [false; 2];
        let mut delivered = 0;
        drain_output(
            &receiver,
            &mut stdout,
            &mut stderr,
            &mut |_, bytes| delivered += bytes.len(),
            5,
            &mut overflow,
        );
        assert_eq!(stdout, [] as [u8; 0]);
        assert_eq!(stderr, b"err");
        assert_eq!(overflow, [true, false]);
        assert_eq!(delivered, 12);
    }

    #[test]
    fn equal_series_versions_prefer_the_standard_installation_with_its_designer() {
        #[cfg(windows)]
        let (ibcmd, script) = (
            "ibcmd.cmd",
            "@echo off\r\necho probe>>\"%~dp0ibcmd.calls\"\r\necho 8.5.4.2072\r\n",
        );
        #[cfg(unix)]
        let (ibcmd, script) = (
            "ibcmd",
            "#!/bin/sh\nprintf 'probe\\n' >> \"$0.calls\"\nprintf '8.5.4.2072\\n'\n",
        );

        let root = env::var_os("ESKA_TEST_ROOT").expect("ESKA_TEST_ROOT");
        for same_executable in [false, true] {
            let directory = tempfile::tempdir_in(&root).unwrap();
            let standard = directory.path().join("installation");
            let path_bin = directory.path().join("bin");
            std::fs::create_dir(&standard).unwrap();
            std::fs::create_dir(&path_bin).unwrap();
            let standard_ibcmd = standard.join(ibcmd);
            std::fs::write(&standard_ibcmd, script).unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                std::fs::set_permissions(&standard_ibcmd, std::fs::Permissions::from_mode(0o755))
                    .unwrap();
            }
            std::fs::write(standard.join("1cv8"), "").unwrap();
            let path_ibcmd = if same_executable {
                #[cfg(unix)]
                {
                    let alias = path_bin.join(ibcmd);
                    std::os::unix::fs::symlink(&standard_ibcmd, &alias).unwrap();
                    alias
                }
                #[cfg(windows)]
                {
                    // A distinct spelling of the same executable needs no symlink privilege.
                    path_bin.join("..").join("installation").join(ibcmd)
                }
            } else {
                let other = path_bin.join(ibcmd);
                std::fs::copy(&standard_ibcmd, &other).unwrap();
                other
            };
            let options = ToolOptions::default();
            let platform = select_series(
                &PlatformVersion::parse("8.5.4").unwrap(),
                &options,
                vec![
                    InstallationCandidate {
                        source: ToolSource::Standard(standard_ibcmd.clone()),
                        version: Some(PlatformVersion::parse_exact("8.5.4.2072").unwrap()),
                    },
                    InstallationCandidate {
                        source: ToolSource::Path(path_ibcmd),
                        version: None,
                    },
                ],
            )
            .unwrap();
            assert_eq!(platform.source, ToolSource::Standard(standard_ibcmd));
            let tool = Ibcmd::from_installation(platform, &options);
            assert!(tool.designer_available().unwrap());
            let probes: usize = [&standard, &path_bin]
                .into_iter()
                .map(|path| {
                    std::fs::read_to_string(path.join("ibcmd.calls"))
                        .map_or(0, |calls| calls.lines().count())
                })
                .sum();
            assert_eq!(probes, if same_executable { 1 } else { 2 });
        }
    }

    #[cfg(unix)]
    #[test]
    fn exact_host_lookup_uses_standard_only_after_a_local_path_version_failure() {
        use std::os::unix::fs::PermissionsExt as _;

        let root = env::var_os("ESKA_TEST_ROOT").expect("ESKA_TEST_ROOT");
        for path_output in ["8.5.4.2072", "8.3.27.2325", "unreadable", "failed"] {
            let directory = tempfile::tempdir_in(&root).unwrap();
            let path_bin = directory.path().join("bin");
            let standard_bin = directory.path().join("standard");
            std::fs::create_dir(&path_bin).unwrap();
            std::fs::create_dir(&standard_bin).unwrap();
            let path = path_bin.join("ibcmd");
            let standard = standard_bin.join("ibcmd");
            for (path, output) in [(&path, path_output), (&standard, "8.5.4.2072")] {
                let script = format!(
                    "#!/bin/sh\nprintf 'probe\\n' >> \"$0.calls\"\nprintf '{output}\\n'\n{}\n",
                    if output == "failed" {
                        "exit 2"
                    } else {
                        "exit 0"
                    }
                );
                std::fs::write(path, script).unwrap();
                std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
            std::fs::write(standard_bin.join("1cv8"), "").unwrap();
            let options = ToolOptions::default();
            let expected = PlatformVersion::parse_exact("8.5.4.2072").unwrap();
            let platform =
                discover_host_path(&expected, &options, path.clone(), standard.clone()).unwrap();
            let matching_path = path_output == "8.5.4.2072";
            assert_eq!(
                platform.source,
                if matching_path {
                    ToolSource::Path(path.clone())
                } else {
                    ToolSource::Standard(standard.clone())
                }
            );
            let tool = Ibcmd::from_installation(platform, &options);
            assert_eq!(tool.designer_available().unwrap(), !matching_path);
            assert_eq!(
                std::fs::read_to_string(path.with_file_name("ibcmd.calls")).unwrap(),
                "probe\n"
            );
            let standard_calls = standard.with_file_name("ibcmd.calls");
            assert_eq!(standard_calls.exists(), !matching_path);
            if !matching_path {
                assert_eq!(std::fs::read_to_string(&standard_calls).unwrap(), "probe\n");
            }
            std::fs::remove_file(&standard).unwrap();
            let result = discover_host_path(&expected, &options, path.clone(), standard.clone());
            match path_output {
                "8.5.4.2072" => assert!(result.is_ok()),
                "8.3.27.2325" => assert!(matches!(result, Err(ToolError::VersionMismatch { .. }))),
                "unreadable" => assert!(matches!(result, Err(ToolError::VersionUnreadable(_)))),
                _ => assert!(matches!(
                    result,
                    Err(ToolError::VersionCommandFailed { .. })
                )),
            }
            // A runner startup error is not a local version refusal.
            std::fs::write(&standard, "").unwrap();
            std::fs::remove_file(&path).unwrap();
            assert!(matches!(
                discover_host_path(&expected, &options, path, standard),
                Err(ToolError::Run(_))
            ));
        }
    }

    #[test]
    /// Read a platform version without accepting partial or malformed tokens.
    fn parses_exact_version_token() {
        assert_eq!(
            parse_version(b"1C ibcmd version 8.3.27.2325\n", b"")
                .expect("version")
                .as_str(),
            "8.3.27.2325"
        );
        assert!(parse_version(b"version 8.3.27", b"").is_none());
    }

    #[test]
    /// Reject option-like and path-like architecture and container names.
    fn machine_components_are_single_safe_values() {
        for value in ["", "--help", "../box", "box/name", "box name"] {
            assert!(validate_component(value).is_err());
        }
        assert!(validate_component("1c-ubuntu_env.1").is_ok());
    }

    #[test]
    fn machine_container_default_does_not_reinterpret_an_explicit_host_path() {
        let root = env::var_os("ESKA_TEST_ROOT").expect("ESKA_TEST_ROOT");
        let directory = tempfile::tempdir_in(root).unwrap();
        let path = directory.path().join("ibcmd");
        std::fs::write(&path, "").unwrap();
        let options = ToolOptions::new(Some(path.clone()), None, None).with_machine_defaults(
            RunnerPreference::Distrobox,
            None,
            Some("default-box".into()),
        );
        let (runner, source) = options.explicit_runner(path.clone()).unwrap();
        assert!(matches!(runner, Runner::Host(executable) if executable == path));
        assert_eq!(source, ToolSource::Explicit(path));
    }
}
