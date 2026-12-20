//! One OS handle per command, so a command and everything it started can stop,
//! from `agent/tools/process_group.py` and `exec_command/containment.py`.
//!
//! Windows gets a Job Object with a process-count cap, a job-wide memory cap and
//! `KILL_ON_JOB_CLOSE`; POSIX gets a process group. A job that cannot be created
//! or attached degrades to `Plain` and stops only the direct child. Commands are
//! never confined to the workspace, so the containment report says so in as many
//! words.

use std::collections::HashMap;
use std::process::{Child, Command};
use std::sync::OnceLock;

use regex::Regex;
use serde_json::{Value, json};

pub const DEFAULT_ACTIVE_PROCESS_LIMIT: u32 = 64;
pub const DEFAULT_JOB_MEMORY_LIMIT_MB: u64 = 2048;
pub const ACTIVE_PROCESS_LIMIT_ENV: &str = "EXEC_ACTIVE_PROCESS_LIMIT";
pub const JOB_MEMORY_LIMIT_MB_ENV: &str = "EXEC_JOB_MEMORY_LIMIT_MB";
pub const PASS_SECRET_ENV_FLAG: &str = "EXEC_PASS_SECRET_ENV";
pub const SECRET_ENV_PATTERN: &str = r"(?i)(API_?KEY|TOKEN|SECRET|PASSWORD|CREDENTIAL|PASSWD)";
pub const INTEGRITY_UNCHANGED: &str = "unchanged";
pub const CONTAINMENT_NOTE: &str = "Resource limits and process-tree termination only; commands are not confined to the workspace and this is not a security boundary.";

#[cfg(windows)]
pub const WINDOWS_CREATE_NO_WINDOW: u32 = 0x0800_0000;
#[cfg(windows)]
const WINDOWS_CREATE_SUSPENDED: u32 = 0x0000_0004;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobLimits {
    pub active_process_limit: u32,
    pub job_memory_limit_mb: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TreeKind {
    JobObject,
    #[cfg_attr(windows, allow(dead_code))]
    ProcessGroup,
    Plain,
}

pub struct ProcessTree {
    pid: u32,
    kind: TreeKind,
    limits: Option<JobLimits>,
    #[cfg(windows)]
    job: Option<windows::Win32::Foundation::HANDLE>,
}

// Kernel job handles are process-wide objects with no thread affinity. The
// handle is only terminated or closed through the owning session's mutex.
unsafe impl Send for ProcessTree {}
unsafe impl Sync for ProcessTree {}

impl Drop for ProcessTree {
    fn drop(&mut self) {
        self.release();
    }
}

impl ProcessTree {
    /// Put `pid` into a capped job (Windows) or remember its new process group
    /// (POSIX). Failure to create or attach a job is not fatal: the command
    /// still runs, just without tree-wide resource limits.
    pub fn attach(pid: u32) -> Self {
        #[cfg(windows)]
        {
            match windows_job::create_and_attach(pid) {
                Some((job, limits)) => Self {
                    pid,
                    kind: TreeKind::JobObject,
                    limits: Some(limits),
                    job: Some(job),
                },
                None => Self {
                    pid,
                    kind: TreeKind::Plain,
                    limits: None,
                    job: None,
                },
            }
        }
        #[cfg(unix)]
        {
            Self {
                pid,
                kind: TreeKind::ProcessGroup,
                limits: None,
            }
        }
        #[cfg(not(any(windows, unix)))]
        {
            Self {
                pid,
                kind: TreeKind::Plain,
                limits: None,
            }
        }
    }

    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// The `kind` written into a background command's pid file.
    pub fn kind_label(&self) -> &'static str {
        match self.kind {
            TreeKind::JobObject => "windows-job",
            TreeKind::ProcessGroup => "posix",
            TreeKind::Plain => "plain",
        }
    }

    pub fn process_tree_name(&self) -> &'static str {
        match self.kind {
            TreeKind::JobObject => "job-object",
            TreeKind::ProcessGroup | TreeKind::Plain => "process-group",
        }
    }

    pub fn containment_report(&self, disabled_by_caller: bool) -> Value {
        containment_value(self.kind_label(), self.limits.as_ref(), disabled_by_caller)
    }

    /// Ask the tree to stop: SIGTERM on POSIX, hard job termination on Windows.
    /// `false` means there is no OS handle and the caller must stop the direct
    /// child itself.
    pub fn stop(&self) -> bool {
        self.signal_term()
    }

    /// Force the whole tree down.
    pub fn kill(&self) -> bool {
        self.signal_kill()
    }

    /// Ctrl-C: SIGINT to the POSIX process group, hard stop on Windows.
    pub fn interrupt(&self) -> bool {
        self.signal_interrupt()
    }

    /// Close the OS handle without stopping anything. A Windows job is created
    /// with `KILL_ON_JOB_CLOSE`, so dropping it kills survivors; background
    /// sessions deliberately keep their handle until they are stopped.
    pub fn release(&mut self) {
        #[cfg(windows)]
        {
            if let Some(handle) = self.job.take() {
                unsafe {
                    let _ = windows::Win32::Foundation::CloseHandle(handle);
                }
            }
        }
    }

    #[cfg(windows)]
    fn signal_term(&self) -> bool {
        windows_job::terminate(self.job)
    }

    #[cfg(unix)]
    fn signal_term(&self) -> bool {
        if self.kind != TreeKind::ProcessGroup {
            return false;
        }
        unsafe { libc::killpg(self.pid as libc::pid_t, libc::SIGTERM) == 0 }
    }

    #[cfg(not(any(windows, unix)))]
    fn signal_term(&self) -> bool {
        false
    }

    #[cfg(windows)]
    fn signal_kill(&self) -> bool {
        windows_job::terminate(self.job)
    }

    #[cfg(unix)]
    fn signal_kill(&self) -> bool {
        if self.kind != TreeKind::ProcessGroup {
            return false;
        }
        unsafe { libc::killpg(self.pid as libc::pid_t, libc::SIGKILL) == 0 }
    }

    #[cfg(not(any(windows, unix)))]
    fn signal_kill(&self) -> bool {
        false
    }

    #[cfg(windows)]
    fn signal_interrupt(&self) -> bool {
        // Windows has no graceful signal for a job.
        windows_job::terminate(self.job)
    }

    #[cfg(unix)]
    fn signal_interrupt(&self) -> bool {
        if self.kind != TreeKind::ProcessGroup {
            return false;
        }
        unsafe { libc::killpg(self.pid as libc::pid_t, libc::SIGINT) == 0 }
    }

    #[cfg(not(any(windows, unix)))]
    fn signal_interrupt(&self) -> bool {
        false
    }
}

/// Spawn a `std::process::Command` with the OS process tree already attached.
///
/// Windows starts the process suspended, assigns it to the Job Object, and only
/// then resumes its main thread. Starting it first leaves a window in which the
/// child can launch grandchildren before `AssignProcessToJobObject` runs; those
/// grandchildren would escape `TerminateJobObject` and survive a task stop.
/// POSIX does the same job with `process_group(0)` before the exec.
pub fn spawn_with_tree(command: &mut Command) -> std::io::Result<(Child, ProcessTree)> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(WINDOWS_CREATE_NO_WINDOW | WINDOWS_CREATE_SUSPENDED);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = command.spawn()?;
    let tree = ProcessTree::attach(child.id());
    #[cfg(windows)]
    if !windows_job::resume_process(child.id()) {
        let _ = child.kill();
        let _ = child.wait();
        return Err(std::io::Error::other(
            "could not resume the command after attaching it to a job object",
        ));
    }
    Ok((child, tree))
}

fn env_positive(name: &str, default: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|value| value.trim().parse::<u64>().ok())
        .filter(|value| *value > 0)
        .unwrap_or(default)
}

pub fn job_limits() -> JobLimits {
    JobLimits {
        active_process_limit: env_positive(
            ACTIVE_PROCESS_LIMIT_ENV,
            u64::from(DEFAULT_ACTIVE_PROCESS_LIMIT),
        )
        .min(u64::from(u32::MAX)) as u32,
        job_memory_limit_mb: env_positive(JOB_MEMORY_LIMIT_MB_ENV, DEFAULT_JOB_MEMORY_LIMIT_MB),
    }
}

/// The environment for a command, with credential-looking names withheld
/// unless `EXEC_PASS_SECRET_ENV=1`. The count is reported in tool details.
pub fn child_env() -> (HashMap<String, String>, usize) {
    let pass_secrets = std::env::var(PASS_SECRET_ENV_FLAG)
        .map(|value| value.trim() == "1")
        .unwrap_or(false);
    let mut env = HashMap::new();
    let mut withheld = 0;
    for (key, value) in std::env::vars() {
        if !pass_secrets && is_secret_env_name(&key) {
            withheld += 1;
            continue;
        }
        env.insert(key, value);
    }
    (env, withheld)
}

pub fn is_secret_env_name(name: &str) -> bool {
    secret_env_pattern().is_match(name)
}

/// Render the containment report from the source's `kind` / `limits` values.
pub fn containment_value(
    kind_label: &str,
    limits: Option<&JobLimits>,
    disabled_by_caller: bool,
) -> Value {
    let process_tree = if kind_label == "windows-job" {
        "job-object"
    } else {
        "process-group"
    };
    let resource_limits = limits.map(|limits| {
        json!({
            "active_process_limit": limits.active_process_limit,
            "job_memory_limit_mb": limits.job_memory_limit_mb,
        })
    });
    json!({
        "process_tree": process_tree,
        "resource_limits": resource_limits.unwrap_or(Value::Null),
        "integrity_level": INTEGRITY_UNCHANGED,
        "disabled_by_caller": disabled_by_caller,
        "note": CONTAINMENT_NOTE,
    })
}

fn secret_env_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(SECRET_ENV_PATTERN).expect("secret env regex"))
}

#[cfg(windows)]
mod windows_job {
    use std::ffi::c_void;
    use std::mem::size_of;

    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_ACTIVE_PROCESS,
        JOB_OBJECT_LIMIT_JOB_MEMORY, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject, TerminateJobObject,
    };
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_SET_QUOTA, PROCESS_TERMINATE};
    use windows::core::PCWSTR;

    use super::{JobLimits, job_limits};

    struct OwnedProcess(HANDLE);

    impl Drop for OwnedProcess {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }

    pub(super) fn create_and_attach(pid: u32) -> Option<(HANDLE, JobLimits)> {
        let limits = job_limits();
        let job = unsafe { CreateJobObjectW(None, PCWSTR::null()).ok()? };
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
            | JOB_OBJECT_LIMIT_ACTIVE_PROCESS
            | JOB_OBJECT_LIMIT_JOB_MEMORY;
        info.BasicLimitInformation.ActiveProcessLimit = limits.active_process_limit;
        info.JobMemoryLimit =
            usize::try_from(limits.job_memory_limit_mb.saturating_mul(1024 * 1024))
                .unwrap_or(usize::MAX);
        let configured = unsafe {
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast::<c_void>(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        };
        if configured.is_err() {
            close(job);
            return None;
        }
        let process =
            match unsafe { OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, false, pid) } {
                Ok(process) => process,
                Err(_) => {
                    close(job);
                    return None;
                }
            };
        let process = OwnedProcess(process);
        if unsafe { AssignProcessToJobObject(job, process.0) }.is_err() {
            close(job);
            return None;
        }
        drop(process);
        Some((job, limits))
    }

    pub(super) fn terminate(job: Option<HANDLE>) -> bool {
        let Some(job) = job else {
            return false;
        };
        unsafe { TerminateJobObject(job, 1).is_ok() }
    }

    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn NtResumeProcess(process_handle: *mut c_void) -> i32;
    }

    pub(super) fn resume_process(pid: u32) -> bool {
        let Ok(process) = (unsafe {
            OpenProcess(
                windows::Win32::System::Threading::PROCESS_SUSPEND_RESUME,
                false,
                pid,
            )
        }) else {
            return false;
        };
        let process = OwnedProcess(process);
        unsafe { NtResumeProcess(process.0.0) >= 0 }
    }

    fn close(handle: HANDLE) {
        unsafe {
            let _ = CloseHandle(handle);
        }
    }
}
