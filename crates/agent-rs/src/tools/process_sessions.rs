//! Live background commands that are still open, keyed by a short session id,
//! from `agent/tools/process_store.py` and the background half of
//! `agent/tools/exec_command/runtime.py`.
//!
//! Ownership is part of the contract: a session belongs to the task and
//! workspace that started it, and a foreign id is answered exactly like an
//! unknown one. A task may hold at most eight sessions; a finished session is
//! swept before the next registration, and sessions older than the TTL are
//! stopped. Both transports share the same store: pipes keep a stdin pipe, and
//! pseudo terminals carry their ConPTY/pty handle and pump output into the log.

use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use uuid::Uuid;

use crate::tools::process_group::{ProcessTree, spawn_with_tree};
use crate::tools::pty::{PtyError, PtyProcess, PtySink};

/// 4 bytes -> 8 hex characters, short enough to read in a prompt.
pub const SESSION_ID_BYTES: usize = 4;
/// A task may hold at most this many live sessions at once.
pub const MAX_LIVE_SESSIONS_PER_TASK: usize = 8;
/// Sessions older than this are stopped and forgotten.
pub const SESSION_TTL_SECONDS: u64 = 30 * 60;
const STOP_GRACE: Duration = Duration::from_secs(3);

/// Why a background start did not become a session: the task's limit, the OS
/// refusing to spawn a pipe process, or ConPTY/pty refusing a terminal.
pub enum BackgroundStartError {
    Limit(usize),
    Io(std::io::Error),
    Pty(PtyError),
}

impl From<std::io::Error> for BackgroundStartError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionMeta {
    pub command: String,
    pub description: String,
    pub cwd: String,
    pub tty: bool,
}

enum SessionCommand {
    Pipe {
        child: Mutex<Child>,
        stdin: Mutex<Option<ChildStdin>>,
        tree: Mutex<ProcessTree>,
    },
    Pty(Arc<PtyProcess>),
}

/// One background command, still reachable by its id.
pub struct BackgroundSession {
    pub process_id: String,
    pub pid: u32,
    pub log_path: PathBuf,
    pub task_id: String,
    pub workspace: String,
    pub meta: SessionMeta,
    command: SessionCommand,
    read_offset: Mutex<u64>,
    created_at: Instant,
}

impl BackgroundSession {
    /// The exit code once the command is gone; `None` while it runs.
    pub fn poll(&self) -> Option<i32> {
        match &self.command {
            SessionCommand::Pipe { child, .. } => {
                let mut child = child.lock().unwrap_or_else(|error| error.into_inner());
                match child.try_wait() {
                    Ok(Some(status)) => Some(status.code().unwrap_or(-1)),
                    Ok(None) => None,
                    Err(_) => Some(-1),
                }
            }
            SessionCommand::Pty(pty) => pty.poll(),
        }
    }

    pub fn running(&self) -> bool {
        self.poll().is_none()
    }

    pub fn exit_code(&self) -> Option<i32> {
        self.poll()
    }

    pub fn is_tty(&self) -> bool {
        matches!(self.command, SessionCommand::Pty(_))
    }

    pub fn kind_label(&self) -> &'static str {
        match &self.command {
            SessionCommand::Pipe { tree, .. } => tree
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .kind_label(),
            SessionCommand::Pty(pty) => pty.kind_label(),
        }
    }

    pub fn containment_report(&self, disabled_by_caller: bool) -> serde_json::Value {
        match &self.command {
            SessionCommand::Pipe { tree, .. } => tree
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .containment_report(disabled_by_caller),
            SessionCommand::Pty(pty) => pty.containment_report(disabled_by_caller),
        }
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
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    pub fn has_stdin(&self) -> bool {
        match &self.command {
            SessionCommand::Pipe { stdin, .. } => {
                stdin.lock().map(|stream| stream.is_some()).unwrap_or(false)
            }
            SessionCommand::Pty(pty) => pty.has_stdin(),
        }
    }

    /// Type into the command's stdin pipe or terminal.
    pub fn write_input(&self, bytes: &[u8]) -> std::io::Result<()> {
        match &self.command {
            SessionCommand::Pipe { stdin, .. } => {
                let mut guard = stdin.lock().unwrap_or_else(|error| error.into_inner());
                let Some(stream) = guard.as_mut() else {
                    return Err(std::io::Error::other("This session has no writable stdin."));
                };
                stream.write_all(bytes)?;
                stream.flush()
            }
            SessionCommand::Pty(pty) => pty.write_input(bytes),
        }
    }

    pub fn close_input(&self) {
        match &self.command {
            SessionCommand::Pipe { stdin, .. } => {
                let mut guard = stdin.lock().unwrap_or_else(|error| error.into_inner());
                if let Some(mut stream) = guard.take() {
                    let _ = stream.flush();
                }
            }
            SessionCommand::Pty(pty) => pty.close_input(),
        }
    }

    /// Stop the process tree (or the direct child when no job/group exists).
    pub fn stop(&self) {
        match &self.command {
            SessionCommand::Pipe { child, tree, .. } => {
                if !tree
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .stop()
                {
                    let mut child = child.lock().unwrap_or_else(|error| error.into_inner());
                    let _ = child.kill();
                }
            }
            SessionCommand::Pty(pty) => pty.stop(),
        }
    }

    /// Ctrl-C style interrupt, escalating to a hard kill after the grace period.
    pub fn interrupt(&self) {
        match &self.command {
            SessionCommand::Pipe { child, tree, .. } => {
                if !tree
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .interrupt()
                {
                    let mut child = child.lock().unwrap_or_else(|error| error.into_inner());
                    let _ = child.kill();
                }
            }
            SessionCommand::Pty(pty) => pty.interrupt(),
        }
        if !self.wait_timeout(STOP_GRACE) {
            self.kill();
        }
    }

    pub fn kill(&self) {
        match &self.command {
            SessionCommand::Pipe { child, tree, .. } => {
                if !tree
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .kill()
                {
                    let mut child = child.lock().unwrap_or_else(|error| error.into_inner());
                    let _ = child.kill();
                }
            }
            SessionCommand::Pty(pty) => pty.kill(),
        }
    }

    /// Release handles without stopping anything: close stdin, drain/close a
    /// terminal, and drop the Job Object / process group.
    pub fn release(&self) {
        self.close_input();
        match &self.command {
            SessionCommand::Pipe { tree, .. } => tree
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .release(),
            SessionCommand::Pty(pty) => pty.release(),
        }
    }

    /// Bytes appended to the log since the last read, advancing the cursor.
    pub fn read_new(&self) -> Vec<u8> {
        let mut offset = self
            .read_offset
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let Ok(mut file) = std::fs::File::open(&self.log_path) else {
            return Vec::new();
        };
        if file.seek(SeekFrom::Start(*offset)).is_err() {
            return Vec::new();
        }
        let mut chunk = Vec::new();
        if file.read_to_end(&mut chunk).is_err() {
            return Vec::new();
        }
        *offset += chunk.len() as u64;
        chunk
    }
}

fn sessions() -> &'static Mutex<HashMap<String, Arc<BackgroundSession>>> {
    static SESSIONS: OnceLock<Mutex<HashMap<String, Arc<BackgroundSession>>>> = OnceLock::new();
    SESSIONS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn new_process_id() -> String {
    Uuid::new_v4().simple().to_string()[..SESSION_ID_BYTES * 2].to_string()
}

/// Start one background command. Pipes append stdout/stderr straight to the log
/// and keep stdin open; terminals pump the ConPTY/pty stream into the same log
/// and accept input through the terminal handle.
#[allow(clippy::too_many_arguments)]
pub fn spawn_background(
    argv: &[String],
    cwd: &Path,
    env: &HashMap<String, String>,
    log_path: &Path,
    task_id: &str,
    workspace: &str,
    meta: SessionMeta,
    tty: bool,
) -> Result<Arc<BackgroundSession>, BackgroundStartError> {
    if argv.is_empty() {
        return Err(BackgroundStartError::Io(std::io::Error::other(
            "empty argv",
        )));
    }
    let (command_session, pid) = if tty {
        let log_file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(log_path)?;
        let pty = PtyProcess::spawn(argv, cwd, env, PtySink::file(log_file))
            .map_err(BackgroundStartError::Pty)?;
        let pid = pty.pid();
        (SessionCommand::Pty(Arc::new(pty)), pid)
    } else {
        let stdout = OpenOptions::new()
            .create(true)
            .append(true)
            .open(log_path)?;
        let stderr = stdout.try_clone()?;
        let mut command = Command::new(&argv[0]);
        command
            .args(&argv[1..])
            .current_dir(cwd)
            .env_clear()
            .envs(env)
            .stdin(Stdio::piped())
            .stdout(Stdio::from(stdout))
            .stderr(Stdio::from(stderr));
        let (mut child, tree) = spawn_with_tree(&mut command)?;
        let stdin = child.stdin.take();
        let pid = child.id();
        (
            SessionCommand::Pipe {
                child: Mutex::new(child),
                stdin: Mutex::new(stdin),
                tree: Mutex::new(tree),
            },
            pid,
        )
    };
    match register(command_session, pid, log_path, task_id, workspace, meta) {
        Ok(session) => Ok(session),
        Err((limit, refused)) => {
            stop_and_release(&refused);
            Err(BackgroundStartError::Limit(limit))
        }
    }
}

fn stop_and_release(command: &SessionCommand) {
    match command {
        SessionCommand::Pipe { child, tree, .. } => {
            if !tree
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .kill()
            {
                let mut child = child.lock().unwrap_or_else(|error| error.into_inner());
                let _ = child.kill();
            }
            tree.lock()
                .unwrap_or_else(|error| error.into_inner())
                .release();
        }
        SessionCommand::Pty(pty) => {
            pty.kill();
            pty.release();
        }
    }
}

fn register(
    command: SessionCommand,
    pid: u32,
    log_path: &Path,
    task_id: &str,
    workspace: &str,
    meta: SessionMeta,
) -> Result<Arc<BackgroundSession>, (usize, SessionCommand)> {
    // Only the registering task's finished sessions are swept here. A global
    // sweep would let task B's new command erase task A's just-finished session
    // before task A's model polls the last output, turning a normal exit into
    // `unknown_session`. Expired sessions are still reaped for every task.
    sweep_for_task(task_id);
    let mut sessions = sessions().lock().unwrap_or_else(|error| error.into_inner());
    let owned = sessions
        .values()
        .filter(|session| session.task_id == task_id)
        .count();
    if owned >= MAX_LIVE_SESSIONS_PER_TASK {
        return Err((MAX_LIVE_SESSIONS_PER_TASK, command));
    }
    let mut process_id = new_process_id();
    while sessions.contains_key(&process_id) {
        process_id = new_process_id();
    }
    let session = Arc::new(BackgroundSession {
        process_id: process_id.clone(),
        pid,
        log_path: log_path.to_path_buf(),
        task_id: task_id.to_string(),
        workspace: workspace.to_string(),
        meta,
        command,
        read_offset: Mutex::new(0),
        created_at: Instant::now(),
    });
    sessions.insert(process_id, session.clone());
    Ok(session)
}

/// The session for `process_id`, or `None`. `task_id` / `workspace` are a
/// capability check: a mismatch reads exactly like "no such session".
pub fn get(
    process_id: &str,
    task_id: Option<&str>,
    workspace: Option<&str>,
) -> Option<Arc<BackgroundSession>> {
    let sessions = sessions().lock().unwrap_or_else(|error| error.into_inner());
    let session = sessions.get(process_id.trim())?.clone();
    if let Some(task_id) = task_id
        && session.task_id != task_id
    {
        return None;
    }
    if let Some(workspace) = workspace
        && session.workspace != workspace
    {
        return None;
    }
    Some(session)
}

pub fn list_sessions() -> Vec<Arc<BackgroundSession>> {
    sessions()
        .lock()
        .map(|sessions| sessions.values().cloned().collect())
        .unwrap_or_default()
}

pub fn find_by_pid(pid: u32) -> Option<Arc<BackgroundSession>> {
    sessions()
        .lock()
        .ok()?
        .values()
        .find(|session| session.pid == pid)
        .cloned()
}

pub fn for_task(task_id: &str) -> Vec<Arc<BackgroundSession>> {
    list_sessions()
        .into_iter()
        .filter(|session| session.task_id == task_id)
        .collect()
}

/// Forget a finished session and release its handles.
pub fn retire(session: &Arc<BackgroundSession>) {
    forget(&session.process_id);
    session.release();
}

pub fn forget(process_id: &str) -> Option<Arc<BackgroundSession>> {
    sessions()
        .lock()
        .ok()
        .and_then(|mut sessions| sessions.remove(process_id))
}

fn stop_session(session: &Arc<BackgroundSession>) {
    forget(&session.process_id);
    session.interrupt();
    session.release();
}

/// Stop and forget every session a task still owns; returns how many.
pub fn stop_task(task_id: &str) -> usize {
    let wanted = task_id.trim();
    if wanted.is_empty() {
        return 0;
    }
    let owned: Vec<Arc<BackgroundSession>> = sessions()
        .lock()
        .map(|sessions| {
            sessions
                .values()
                .filter(|session| session.task_id == wanted)
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    for session in &owned {
        stop_session(session);
    }
    owned.len()
}

/// Forget finished sessions and stop ones past their TTL; runs before every
/// registration so a model that forgets to poll cannot consume the store.
pub fn sweep() -> usize {
    sweep_scope(None)
}

fn sweep_for_task(task_id: &str) -> usize {
    sweep_scope(Some(task_id))
}

fn sweep_scope(owner: Option<&str>) -> usize {
    let now = Instant::now();
    let stale: Vec<Arc<BackgroundSession>> = {
        let Ok(mut sessions) = sessions().lock() else {
            return 0;
        };
        let ids: Vec<String> = sessions
            .values()
            .filter(|session| {
                let expired =
                    now.duration_since(session.created_at).as_secs() > SESSION_TTL_SECONDS;
                let finished_and_owned =
                    !session.running() && owner.is_none_or(|task_id| session.task_id == task_id);
                expired || finished_and_owned
            })
            .map(|session| session.process_id.clone())
            .collect();
        ids.into_iter()
            .filter_map(|id| sessions.remove(&id))
            .collect()
    };
    for session in &stale {
        if session.running() {
            session.interrupt();
        }
        session.release();
    }
    stale.len()
}

/// Stop and forget one session (used by tests and shutdown paths).
pub fn stop(process_id: &str) -> bool {
    let Some(session) = get(process_id, None, None) else {
        return false;
    };
    stop_session(&session);
    true
}
