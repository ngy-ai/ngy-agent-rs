//! Where one workflow run lives on disk, and the lock that keeps it
//! single-writer, from `agent/workflows/store.py`.
//!
//! Layout under `<workspace>/.ngy-agent/.workflows` (ADR 0023, ADR 0040):
//!
//! ```text
//! <runId>.json           snapshot: workflow name, args and the task state
//! <runId>.journal.jsonl  append-only log of every agent() result, for resume
//! <runId>.output.json    the script's own result
//! <runId>.lock           advisory lock, held for the run's whole lifecycle
//! ```
//!
//! The snapshot file is reserved with an exclusive create *before* the journal
//! is opened, so a fresh run can never truncate a journal another run is about
//! to own. The lock is two layers because the runtime is re-entrant in one
//! process but not two: a process-local set catches a second thread, and an OS
//! advisory lock catches a second process.

use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use regex::Regex;
use serde_json::{Map, Value};
use uuid::Uuid;

use crate::jsonutil::dumps_pretty;
use crate::output_store::{ensure_result_directory, workspace_workflow_directory};
use crate::workflow::errors::WorkflowError;
use crate::workflow::meta::valid_workflow_name;

pub const RUN_ID_PATTERN: &str = r"^wf_([A-Za-z0-9][A-Za-z0-9._-]{0,63})_[0-9a-f]{16}$";
const RESERVE_ATTEMPTS: usize = 32;

fn os_error(error: std::io::Error) -> WorkflowError {
    WorkflowError::other("OSError", error.to_string())
}

/// The run store for this workspace; not created.
pub fn workflow_directory(base_dir: Option<&str>) -> PathBuf {
    workspace_workflow_directory(base_dir)
}

/// The run store, created and ignored in git (same treatment as tool results).
pub fn ensure_workflow_directory(base_dir: Option<&str>) -> Result<PathBuf, WorkflowError> {
    ensure_result_directory(&workflow_directory(base_dir)).map_err(os_error)
}

pub fn snapshot_path(directory: &Path, run_id: &str) -> PathBuf {
    directory.join(format!("{run_id}.json"))
}

pub fn journal_path(directory: &Path, run_id: &str) -> PathBuf {
    directory.join(format!("{run_id}.journal.jsonl"))
}

pub fn output_path(directory: &Path, run_id: &str) -> PathBuf {
    directory.join(format!("{run_id}.output.json"))
}

pub fn lock_path(directory: &Path, run_id: &str) -> PathBuf {
    directory.join(format!("{run_id}.lock"))
}

pub fn create_run_id(workflow_name: &str) -> String {
    let random = Uuid::new_v4().simple().to_string();
    format!("wf_{workflow_name}_{}", &random[..16])
}

/// A run id the runtime will use in file names; a foreign string is refused.
pub fn validate_run_id(run_id: &str) -> Result<(), WorkflowError> {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    let pattern = PATTERN.get_or_init(|| Regex::new(RUN_ID_PATTERN).expect("run id regex"));
    if pattern.is_match(run_id) {
        Ok(())
    } else {
        Err(WorkflowError::input(
            "resume_from_run_id must be a run id returned by an earlier workflow call",
        ))
    }
}

/// Create the snapshot file exclusively, so a fresh run owns its id before
/// writing anything else.
pub fn reserve_run_id(workflow_name: &str, directory: &Path) -> Result<String, WorkflowError> {
    if !valid_workflow_name(workflow_name) {
        return Err(WorkflowError::input(
            "workflow name cannot be used in a run id",
        ));
    }
    for _ in 0..RESERVE_ATTEMPTS {
        let run_id = create_run_id(workflow_name);
        validate_run_id(&run_id)?;
        let path = snapshot_path(directory, &run_id);
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(handle) => {
                drop(handle);
                return Ok(run_id);
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(os_error(error)),
        }
    }
    Err(WorkflowError::input(
        "could not allocate a unique workflow run id",
    ))
}

/// Write `value` atomically: a crash never leaves a half-written snapshot.
pub fn write_json(path: &Path, value: &Value) -> Result<(), WorkflowError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(os_error)?;
    }
    let mut temporary = path.as_os_str().to_os_string();
    temporary.push(".tmp");
    let temporary = PathBuf::from(temporary);
    fs::write(&temporary, dumps_pretty(value)).map_err(os_error)?;
    fs::rename(&temporary, path).map_err(os_error)?;
    Ok(())
}

pub fn read_json(path: &Path) -> Result<Map<String, Value>, WorkflowError> {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    if !path.exists() {
        return Err(WorkflowError::input(format!(
            "workflow run file not found: {name}"
        )));
    }
    let text = fs::read_to_string(path)
        .map_err(|_| WorkflowError::input(format!("workflow run file is unreadable: {name}")))?;
    let value: Value = serde_json::from_str(&text)
        .map_err(|_| WorkflowError::input(format!("workflow run file is unreadable: {name}")))?;
    match value {
        Value::Object(map) => Ok(map),
        _ => Err(WorkflowError::input(format!(
            "workflow run file is not an object: {name}"
        ))),
    }
}

fn local_locks() -> &'static Mutex<HashSet<String>> {
    static LOCKS: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    LOCKS.get_or_init(|| Mutex::new(HashSet::new()))
}

fn release_local(run_id: &str) {
    if let Ok(mut locks) = local_locks().lock() {
        locks.remove(run_id);
    }
}

/// Holds one run across threads and host processes for its whole lifecycle.
/// Both layers are non-blocking and both are released however the run ends;
/// dropping the guard releases them.
pub struct RunLock {
    run_id: String,
    file: File,
}

pub fn run_lock(run_id: &str, directory: &Path) -> Result<RunLock, WorkflowError> {
    {
        let mut locks = local_locks()
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if !locks.insert(run_id.to_string()) {
            return Err(WorkflowError::input(format!(
                "workflow run {run_id} is already active"
            )));
        }
    }
    let path = lock_path(directory, run_id);
    let file = match OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
    {
        Ok(file) => file,
        Err(error) => {
            release_local(run_id);
            return Err(os_error(error));
        }
    };
    if let Err(error) = lock_file(&file) {
        release_local(run_id);
        return Err(error);
    }
    Ok(RunLock {
        run_id: run_id.to_string(),
        file,
    })
}

impl Drop for RunLock {
    fn drop(&mut self) {
        unlock_file(&self.file);
        release_local(&self.run_id);
    }
}

#[cfg(windows)]
fn lock_file(file: &File) -> Result<(), WorkflowError> {
    use std::io::Write;
    use std::os::windows::io::AsRawHandle;

    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{
        LOCKFILE_EXCLUSIVE_LOCK, LOCKFILE_FAIL_IMMEDIATELY, LockFileEx,
    };
    use windows::Win32::System::IO::OVERLAPPED;

    // Windows can only lock bytes that exist, so the first holder writes one
    // byte; later holders reuse it instead of appending on every run.
    if file.metadata().map(|meta| meta.len()).unwrap_or(0) == 0 {
        let mut handle = file;
        let _ = handle.write_all(b"1");
        let _ = handle.flush();
    }
    let handle = HANDLE(file.as_raw_handle());
    let mut overlapped = OVERLAPPED::default();
    let result = unsafe {
        LockFileEx(
            handle,
            LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY,
            None,
            1,
            0,
            &mut overlapped,
        )
    };
    if result.is_ok() {
        Ok(())
    } else {
        Err(WorkflowError::input("workflow run is already active"))
    }
}

#[cfg(windows)]
fn unlock_file(file: &File) {
    use std::os::windows::io::AsRawHandle;

    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::UnlockFileEx;
    use windows::Win32::System::IO::OVERLAPPED;

    let handle = HANDLE(file.as_raw_handle());
    let mut overlapped = OVERLAPPED::default();
    unsafe {
        let _ = UnlockFileEx(handle, None, 1, 0, &mut overlapped);
    }
}

#[cfg(unix)]
fn lock_file(file: &File) -> Result<(), WorkflowError> {
    use std::os::unix::io::AsRawFd;

    let result = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if result == 0 {
        Ok(())
    } else {
        Err(WorkflowError::input("workflow run is already active"))
    }
}

#[cfg(unix)]
fn unlock_file(file: &File) {
    use std::os::unix::io::AsRawFd;

    unsafe {
        let _ = libc::flock(file.as_raw_fd(), libc::LOCK_UN);
    }
}

#[cfg(not(any(windows, unix)))]
fn lock_file(_file: &File) -> Result<(), WorkflowError> {
    Ok(())
}

#[cfg(not(any(windows, unix)))]
fn unlock_file(_file: &File) {}
