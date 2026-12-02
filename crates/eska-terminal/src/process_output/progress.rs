//! Lifecycle and synchronized stderr access for the platform spinner.

use std::{
    io::{self, Write as _},
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
        mpsc::{self, Sender},
    },
    thread,
    time::Duration,
};

use crossterm::{
    cursor::MoveToColumn,
    queue,
    terminal::{Clear, ClearType},
};

use super::decorate_status;

const SPINNER_FRAMES: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

struct ProgressState {
    output: Mutex<()>,
    frame: AtomicUsize,
    message: Mutex<String>,
    styled: bool,
}

pub struct ProgressLine {
    state: Arc<ProgressState>,
    stop: Sender<()>,
    worker: Option<thread::JoinHandle<io::Result<()>>>,
    active: bool,
}

impl ProgressLine {
    /// Start a terminal-owned spinner that remains below streamed diagnostics.
    #[must_use]
    pub fn start(message: String, styled: bool) -> Self {
        let state = Arc::new(ProgressState {
            output: Mutex::new(()),
            frame: AtomicUsize::new(0),
            message: Mutex::new(message),
            styled,
        });
        let (stop, receiver) = mpsc::channel();
        let worker_state = Arc::clone(&state);
        let worker = thread::spawn(move || {
            loop {
                draw_progress(&worker_state)?;
                match receiver.recv_timeout(Duration::from_millis(80)) {
                    Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        worker_state.frame.fetch_add(1, Ordering::Relaxed);
                    }
                }
            }
        });
        Self {
            state,
            stop,
            worker: Some(worker),
            active: true,
        }
    }

    /// Update the localized stage label without restarting its animation.
    ///
    /// # Errors
    /// Returns an error if the message lock was poisoned.
    pub fn set_message(&self, message: String) -> io::Result<()> {
        *self
            .state
            .message
            .lock()
            .map_err(|_| io::Error::other("platform progress message lock was poisoned"))? =
            message;
        Ok(())
    }

    /// Clear the spinner, write one complete diagnostic line, then restore it.
    pub(super) fn write_diagnostic(&self, line: &[u8]) -> io::Result<()> {
        let _guard = lock_progress_output(&self.state)?;
        let mut stderr = io::stderr().lock();
        clear_progress(&mut stderr)?;
        stderr.write_all(line)?;
        if !line.ends_with(b"\n") {
            stderr.write_all(b"\n")?;
        }
        draw_progress_locked(&mut stderr, &self.state)?;
        stderr.flush()
    }

    /// Stop animation and remove its final line before result presentation.
    ///
    /// # Errors
    /// Returns a failed worker or terminal output operation.
    pub fn finish(&mut self) -> io::Result<()> {
        if !self.active {
            return Ok(());
        }
        self.active = false;
        let _ = self.stop.send(());
        let worker_result = self
            .worker
            .take()
            .map(|worker| {
                worker
                    .join()
                    .map_err(|_| io::Error::other("platform progress thread panicked"))?
            })
            .transpose();
        let clear_result = {
            let _guard = lock_progress_output(&self.state)?;
            let mut stderr = io::stderr().lock();
            clear_progress(&mut stderr)?;
            stderr.flush()
        };
        worker_result.and(clear_result)
    }
}

impl Drop for ProgressLine {
    /// Stop the worker and restore the prompt line on every exit path.
    fn drop(&mut self) {
        let _ = self.finish();
    }
}

/// Lock the multi-write terminal sequence shared with the animation thread.
fn lock_progress_output(state: &ProgressState) -> io::Result<std::sync::MutexGuard<'_, ()>> {
    state
        .output
        .lock()
        .map_err(|_| io::Error::other("platform progress output lock was poisoned"))
}

/// Draw the current animation frame while acquiring the shared terminal lock.
fn draw_progress(state: &ProgressState) -> io::Result<()> {
    let _guard = lock_progress_output(state)?;
    let mut stderr = io::stderr().lock();
    draw_progress_locked(&mut stderr, state)?;
    stderr.flush()
}

/// Draw the current animation frame as the terminal's last line.
fn draw_progress_locked(stderr: &mut impl io::Write, state: &ProgressState) -> io::Result<()> {
    let frame = state.frame.load(Ordering::Relaxed) % SPINNER_FRAMES.len();
    // Only bundled localized phase/step labels reach this renderer. RU/EN glyphs
    // occupy one cell; keep the last column free to avoid terminal line wrapping.
    let width = crossterm::terminal::size().map_or(80, |(width, _)| width);
    if width < 3 {
        return clear_progress(stderr);
    }
    let label: String = state
        .message
        .lock()
        .map_err(|_| io::Error::other("platform progress message lock was poisoned"))?
        .chars()
        .filter(|ch| !ch.is_control())
        .take(usize::from(width - 3))
        .collect();
    let message = decorate_status(SPINNER_FRAMES[frame], &label, state.styled, "36");
    queue!(
        stderr,
        MoveToColumn(0),
        Clear(ClearType::CurrentLine),
        crossterm::style::Print(message)
    )
}

/// Remove the transient progress line without affecting completed diagnostics.
fn clear_progress(stderr: &mut impl io::Write) -> io::Result<()> {
    queue!(stderr, MoveToColumn(0), Clear(ClearType::CurrentLine))
}
