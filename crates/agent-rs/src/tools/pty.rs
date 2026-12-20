//! One child process attached to a pseudo terminal, from
//! `agent/tools/pty_session.py` and `agent/tools/exec_command/tty.py`.
//!
//! Windows drives ConPTY through `terminal-rs`; POSIX opens a pty pair with
//! `libc::openpty`. Output is pumped on its own thread into an in-memory sink
//! (foreground) or the session's log file (background), so the session store's
//! offset read contract is unchanged. Lifecycle order is fixed: settle the tail,
//! close the terminal, join the pump, then release the process-tree handle.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::tools::process_group::ProcessTree;

pub const DEFAULT_ROWS: u16 = 24;
pub const DEFAULT_COLS: u16 = 80;
const POLL_INTERVAL: Duration = Duration::from_millis(20);
const SETTLE_QUIET: Duration = Duration::from_millis(300);
const SETTLE_MAX: Duration = Duration::from_secs(3);
const CLOSE_GRACE: Duration = Duration::from_secs(1);

/// Turn line feeds into the carriage return ConPTY treats as Enter.
pub fn normalize_windows_input(data: &[u8]) -> Vec<u8> {
    terminal_rs::normalize_windows_input(data)
}

/// CRLF -> LF, for text a terminal produced and the model is about to read.
pub fn normalize_line_endings(text: &str) -> String {
    text.replace("\r\n", "\n")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PtyError {
    pub message: String,
    pub reason: &'static str,
}

impl PtyError {
    fn new(message: impl Into<String>, reason: &'static str) -> Self {
        Self {
            message: message.into(),
            reason,
        }
    }
}

impl std::fmt::Display for PtyError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}", self.message)
    }
}

impl std::error::Error for PtyError {}

/// Whether this machine can allocate a pseudo terminal. A missing terminal is
/// refused with `tty_unavailable` instead of silently running on pipes.
pub fn availability() -> Result<(), PtyError> {
    #[cfg(any(windows, unix))]
    {
        Ok(())
    }
    #[cfg(not(any(windows, unix)))]
    {
        Err(PtyError::new(
            "This platform has no pseudo terminal.",
            "tty_unavailable",
        ))
    }
}

#[derive(Clone)]
pub enum PtySink {
    Memory(Arc<Mutex<Vec<u8>>>),
    File(Arc<Mutex<File>>),
}

impl PtySink {
    pub fn memory() -> Self {
        Self::Memory(Arc::new(Mutex::new(Vec::new())))
    }

    pub fn file(file: File) -> Self {
        Self::File(Arc::new(Mutex::new(file)))
    }

    pub fn bytes(&self) -> Vec<u8> {
        match self {
            Self::Memory(buffer) => buffer
                .lock()
                .map(|buffer| buffer.clone())
                .unwrap_or_default(),
            Self::File(_) => Vec::new(),
        }
    }

    fn write(&self, chunk: &[u8]) {
        match self {
            Self::Memory(buffer) => {
                if let Ok(mut buffer) = buffer.lock() {
                    buffer.extend_from_slice(chunk);
                }
            }
            Self::File(file) => {
                if let Ok(mut file) = file.lock() {
                    let _ = file.write_all(chunk);
                }
            }
        }
    }
}

pub struct PtyProcess {
    pid: u32,
    sink: PtySink,
    output_size: Arc<AtomicUsize>,
    pump_done: Arc<AtomicBool>,
    closing: Arc<AtomicBool>,
    released: AtomicBool,
    pump: Mutex<Option<JoinHandle<()>>>,
    exit_code: Mutex<Option<i32>>,
    tree: Mutex<ProcessTree>,
    #[cfg(windows)]
    terminal: Arc<Mutex<Option<terminal_rs::Terminal>>>,
    #[cfg(unix)]
    master: Arc<File>,
    #[cfg(unix)]
    child: Mutex<Option<std::process::Child>>,
}

impl PtyProcess {
    /// Start `argv` on a fresh pseudo terminal. A failure to allocate or spawn
    /// is an error; this never falls back to pipes.
    pub fn spawn(
        argv: &[String],
        cwd: &Path,
        env: &HashMap<String, String>,
        sink: PtySink,
    ) -> Result<Self, PtyError> {
        #[cfg(windows)]
        {
            let mut terminal =
                terminal_rs::Terminal::spawn_suspended(argv, cwd, env, DEFAULT_ROWS, DEFAULT_COLS)
                    .map_err(|error| PtyError::new(error.message, "tty_spawn_failed"))?;
            let pid = terminal.pid().ok_or_else(|| {
                PtyError::new(
                    "The command could not be attached to a ConPTY: no process id",
                    "tty_spawn_failed",
                )
            })?;
            let tree = ProcessTree::attach(pid);
            if let Err(error) = terminal.resume() {
                terminal.terminate();
                return Err(PtyError::new(error.message, "tty_spawn_failed"));
            }
            let terminal = Arc::new(Mutex::new(Some(terminal)));
            let output_size = Arc::new(AtomicUsize::new(0));
            let pump_done = Arc::new(AtomicBool::new(false));
            let closing = Arc::new(AtomicBool::new(false));
            let pump = {
                let terminal = terminal.clone();
                let sink = sink.clone();
                let output_size = output_size.clone();
                let pump_done = pump_done.clone();
                let closing = closing.clone();
                thread::Builder::new()
                    .name("exec-pty-reader".to_string())
                    .spawn(move || {
                        loop {
                            if closing.load(Ordering::SeqCst) {
                                break;
                            }
                            let event = {
                                let mut guard =
                                    terminal.lock().unwrap_or_else(|error| error.into_inner());
                                let Some(terminal) = guard.as_mut() else {
                                    break;
                                };
                                terminal.poll_timeout(POLL_INTERVAL)
                            };
                            match event {
                                Some(terminal_rs::PtyEvent::Output(bytes)) => {
                                    if !bytes.is_empty() {
                                        sink.write(&bytes);
                                        output_size.fetch_add(bytes.len(), Ordering::SeqCst);
                                    }
                                }
                                Some(terminal_rs::PtyEvent::Closed) => break,
                                None => {}
                            }
                        }
                        pump_done.store(true, Ordering::SeqCst);
                    })
                    .map_err(|error| {
                        PtyError::new(
                            format!("The command could not be attached to a ConPTY: {error}"),
                            "tty_spawn_failed",
                        )
                    })?
            };
            Ok(Self {
                pid,
                sink,
                output_size,
                pump_done,
                closing,
                released: AtomicBool::new(false),
                pump: Mutex::new(Some(pump)),
                exit_code: Mutex::new(None),
                tree: Mutex::new(tree),
                terminal,
            })
        }
        #[cfg(unix)]
        {
            unix::spawn(argv, cwd, env, sink)
        }
        #[cfg(not(any(windows, unix)))]
        {
            let _ = (argv, cwd, env, sink);
            Err(PtyError::new(
                "This platform has no pseudo terminal.",
                "tty_unavailable",
            ))
        }
    }

    pub fn pid(&self) -> u32 {
        self.pid
    }

    pub fn is_tty(&self) -> bool {
        true
    }

    pub fn sink(&self) -> &PtySink {
        &self.sink
    }

    /// The exit code once the command is gone; `None` while it runs.
    pub fn poll(&self) -> Option<i32> {
        {
            let cached = self
                .exit_code
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            if let Some(code) = *cached {
                return Some(code);
            }
        }
        #[cfg(windows)]
        {
            let guard = self
                .terminal
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            let Some(terminal) = guard.as_ref() else {
                return None;
            };
            if let Some(code) = terminal.exit_code() {
                *self
                    .exit_code
                    .lock()
                    .unwrap_or_else(|error| error.into_inner()) = Some(code);
                return Some(code);
            }
            if !terminal.alive() {
                *self
                    .exit_code
                    .lock()
                    .unwrap_or_else(|error| error.into_inner()) = Some(-1);
                return Some(-1);
            }
            None
        }
        #[cfg(unix)]
        {
            unix::poll(self)
        }
    }

    pub fn running(&self) -> bool {
        self.poll().is_none()
    }

    pub fn wait_timeout(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            if self.poll().is_some() {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            thread::sleep(POLL_INTERVAL);
        }
    }

    pub fn has_stdin(&self) -> bool {
        #[cfg(windows)]
        {
            self.terminal
                .lock()
                .map(|guard| guard.is_some())
                .unwrap_or(false)
        }
        #[cfg(unix)]
        {
            self.child
                .lock()
                .map(|guard| guard.is_some())
                .unwrap_or(false)
        }
        #[cfg(not(any(windows, unix)))]
        {
            false
        }
    }

    /// Type into the terminal. Windows line feeds are turned into the carriage
    /// return ConPTY treats as Enter.
    pub fn write_input(&self, bytes: &[u8]) -> io::Result<()> {
        #[cfg(windows)]
        {
            let mut guard = self
                .terminal
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            let Some(terminal) = guard.as_mut() else {
                return Err(io::Error::other("The terminal is no longer writable."));
            };
            terminal
                .write(bytes)
                .map_err(|error| io::Error::other(error.message))
        }
        #[cfg(unix)]
        {
            let mut file = &*self.master;
            file.write_all(bytes)?;
            file.flush()
        }
        #[cfg(not(any(windows, unix)))]
        {
            let _ = bytes;
            Err(io::Error::other("The terminal is no longer writable."))
        }
    }

    pub fn close_input(&self) {
        // A terminal is closed with the command, not alone.
    }

    /// Stop the process tree (or the direct child when there is no job/group).
    pub fn stop(&self) {
        if !self
            .tree
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .stop()
        {
            self.terminate_direct();
        }
    }

    pub fn kill(&self) {
        if !self
            .tree
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .kill()
        {
            self.terminate_direct();
        }
    }

    pub fn interrupt(&self) {
        if !self
            .tree
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .interrupt()
        {
            self.stop();
        }
    }

    pub fn containment_report(&self, disabled_by_caller: bool) -> serde_json::Value {
        self.tree
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .containment_report(disabled_by_caller)
    }

    pub fn kind_label(&self) -> &'static str {
        self.tree
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .kind_label()
    }

    /// Settle the buffered tail, close the terminal and join the pump. This is
    /// the only place the blocking read is ended.
    pub fn release(&self) {
        if self.released.swap(true, Ordering::SeqCst) {
            return;
        }
        self.settle();
        self.closing.store(true, Ordering::SeqCst);
        #[cfg(windows)]
        {
            let mut guard = self
                .terminal
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            if let Some(mut terminal) = guard.take() {
                terminal.close();
            }
        }
        self.join_pump();
        #[cfg(unix)]
        {
            let mut guard = self.child.lock().unwrap_or_else(|error| error.into_inner());
            if let Some(child) = guard.as_mut() {
                let _ = child.try_wait();
            }
        }
        self.tree
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .release();
    }

    fn settle(&self) {
        let deadline = Instant::now() + SETTLE_MAX;
        let mut last = self.output_size.load(Ordering::SeqCst);
        let mut quiet_since = Instant::now();
        while Instant::now() < deadline {
            if self.pump_done.load(Ordering::SeqCst) {
                return;
            }
            let current = self.output_size.load(Ordering::SeqCst);
            if current != last {
                last = current;
                quiet_since = Instant::now();
            } else if quiet_since.elapsed() >= SETTLE_QUIET {
                return;
            }
            thread::sleep(POLL_INTERVAL);
        }
    }

    fn join_pump(&self) {
        let handle = self
            .pump
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take();
        let Some(handle) = handle else {
            return;
        };
        let deadline = Instant::now() + CLOSE_GRACE;
        while !self.pump_done.load(Ordering::SeqCst) && Instant::now() < deadline {
            thread::sleep(POLL_INTERVAL);
        }
        if self.pump_done.load(Ordering::SeqCst) {
            let _ = handle.join();
        }
    }

    #[cfg(windows)]
    fn terminate_direct(&self) {
        let mut guard = self
            .terminal
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if let Some(terminal) = guard.as_mut() {
            terminal.terminate();
        }
    }

    #[cfg(unix)]
    fn terminate_direct(&self) {
        let mut guard = self.child.lock().unwrap_or_else(|error| error.into_inner());
        if let Some(child) = guard.as_mut() {
            let _ = child.kill();
        }
    }

    #[cfg(not(any(windows, unix)))]
    fn terminate_direct(&self) {}
}

#[cfg(unix)]
mod unix;
