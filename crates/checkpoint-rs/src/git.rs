//! A guarded wrapper over the `git` binary, from `agent/checkpoints/git.py`.
//!
//! Every call names the private repository with an explicit `--git-dir` /
//! `--work-tree` pair, disables line-ending conversion and signing, removes
//! inherited repository variables and imposes a timeout and no-prompt policy.

use std::env;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

pub const GIT_TIMEOUT_SECONDS: f64 = 60.0;
pub const GIT_BINARY_ENV: &str = "CHECKPOINT_GIT";

const CONFIG: [&str; 8] = [
    "user.name=ngy-py-agent checkpoint",
    "user.email=checkpoint@localhost",
    "core.bare=false",
    "core.autocrlf=false",
    "core.safecrlf=false",
    "core.fileMode=false",
    "core.quotepath=false",
    "commit.gpgsign=false",
];

/// A git call the store could not complete.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitError(pub String);

impl std::fmt::Display for GitError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for GitError {}

pub fn timeout() -> Duration {
    Duration::from_secs_f64(GIT_TIMEOUT_SECONDS)
}

fn binary() -> String {
    env::var(GIT_BINARY_ENV)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "git".to_string())
}

#[derive(Debug, Clone)]
pub struct GitOutput {
    pub status: i32,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

fn invoke(
    program: &str,
    args: &[String],
    cwd: Option<&Path>,
    timeout: Duration,
) -> Result<GitOutput, GitError> {
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(work_tree) = cwd {
        command.current_dir(work_tree);
    }
    command
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_ASKPASS", "")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE");
    let mut child = command
        .spawn()
        .map_err(|error| GitError(format!("{program} could not run: {error}")))?;
    let mut stdout_pipe = child.stdout.take();
    let mut stderr_pipe = child.stderr.take();
    let out_reader = thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(pipe) = stdout_pipe.as_mut() {
            let _ = pipe.read_to_end(&mut bytes);
        }
        bytes
    });
    let err_reader = thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(pipe) = stderr_pipe.as_mut() {
            let _ = pipe.read_to_end(&mut bytes);
        }
        bytes
    });
    let started = Instant::now();
    let mut timed_out = false;
    let mut status_code = -1;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                status_code = status.code().unwrap_or(-1);
                break;
            }
            Ok(None) => {
                if started.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    timed_out = true;
                    break;
                }
                thread::sleep(Duration::from_millis(5));
            }
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(GitError(format!("{program} could not run: {error}")));
            }
        }
    }
    let stdout = out_reader.join().unwrap_or_default();
    let stderr = err_reader.join().unwrap_or_default();
    if timed_out {
        return Err(GitError(format!(
            "{program} could not run: timed out after {:.1}s",
            timeout.as_secs_f64()
        )));
    }
    Ok(GitOutput {
        status: status_code,
        stdout,
        stderr,
    })
}

fn availability() -> &'static Mutex<Option<bool>> {
    static AVAILABLE: OnceLock<Mutex<Option<bool>>> = OnceLock::new();
    AVAILABLE.get_or_init(|| Mutex::new(None))
}

/// Whether a usable git binary is on this machine. Probed once and remembered.
pub fn available() -> bool {
    if let Ok(guard) = availability().lock()
        && let Some(value) = *guard
    {
        return value;
    }
    let program = binary();
    let result = invoke(&program, &["--version".to_string()], None, timeout())
        .map(|output| output.status == 0)
        .unwrap_or(false);
    if let Ok(mut guard) = availability().lock() {
        *guard = Some(result);
    }
    result
}

/// Forget the probe result (tests that swap the binary or its absence).
pub fn reset_availability_cache() {
    if let Ok(mut guard) = availability().lock() {
        *guard = None;
    }
}

fn config_args(git_dir: &Path, work_tree: &Path, args: &[String]) -> Vec<String> {
    let mut command = Vec::with_capacity(2 + CONFIG.len() * 2 + args.len());
    command.push(format!("--git-dir={}", git_dir.display()));
    command.push(format!("--work-tree={}", work_tree.display()));
    for setting in CONFIG {
        command.push("-c".to_string());
        command.push(setting.to_string());
    }
    command.extend(args.iter().cloned());
    command
}

/// Run one git command against the store's repository.
pub fn run(
    git_dir: &Path,
    work_tree: &Path,
    args: &[String],
    timeout_value: Duration,
    check: bool,
) -> Result<GitOutput, GitError> {
    let program = binary();
    let command = config_args(git_dir, work_tree, args);
    let completed = invoke(&program, &command, Some(work_tree), timeout_value)?;
    if check && completed.status != 0 {
        let detail = String::from_utf8_lossy(&completed.stderr)
            .trim()
            .to_string();
        let reason = if detail.is_empty() {
            completed.status.to_string()
        } else {
            detail
        };
        return Err(GitError(format!("git {} failed: {reason}", args.join(" "))));
    }
    Ok(completed)
}

/// Create the store's repository if it is not there yet.
pub fn init(git_dir: &Path) -> Result<(), GitError> {
    if git_dir.join("HEAD").exists() {
        return Ok(());
    }
    if let Some(parent) = git_dir.parent() {
        fs::create_dir_all(parent).map_err(|error| GitError(error.to_string()))?;
    }
    let program = binary();
    let args = vec![
        "init".to_string(),
        "--bare".to_string(),
        "--quiet".to_string(),
        git_dir.to_string_lossy().into_owned(),
    ];
    let completed = invoke(&program, &args, None, timeout())?;
    if completed.status != 0 {
        let detail = String::from_utf8_lossy(&completed.stderr)
            .trim()
            .to_string();
        let reason = if detail.is_empty() {
            completed.status.to_string()
        } else {
            detail
        };
        return Err(GitError(format!("git init failed: {reason}")));
    }
    Ok(())
}

/// One private repository plus the work tree it reads. The pair travels together
/// so the store can never reach the user's own repository.
#[derive(Debug, Clone)]
pub struct GitRepo {
    pub git_dir: PathBuf,
    pub work_tree: PathBuf,
}

impl GitRepo {
    pub fn new(git_dir: PathBuf, work_tree: PathBuf) -> Self {
        Self { git_dir, work_tree }
    }

    pub fn run(
        &self,
        args: &[String],
        timeout_value: Duration,
        check: bool,
    ) -> Result<GitOutput, GitError> {
        run(&self.git_dir, &self.work_tree, args, timeout_value, check)
    }

    pub fn init(&self) -> Result<(), GitError> {
        init(&self.git_dir)
    }

    /// The commit `ref_name` names, or `None` when it does not exist yet.
    pub fn rev(&self, ref_name: &str) -> Result<Option<String>, GitError> {
        let output = self.run(
            &[
                "rev-parse".to_string(),
                "--verify".to_string(),
                "--quiet".to_string(),
                ref_name.to_string(),
            ],
            timeout(),
            false,
        )?;
        if output.status != 0 {
            return Ok(None);
        }
        let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
        Ok((!text.is_empty()).then_some(text))
    }

    /// The bytes of `path` as of `ref_name`; `None` when it was not there.
    pub fn blob(&self, ref_name: &str, path: &str) -> Result<Option<Vec<u8>>, GitError> {
        let spec = format!("{ref_name}:{path}");
        let output = self.run(&["show".to_string(), spec], timeout(), false)?;
        Ok((output.status == 0).then_some(output.stdout))
    }

    /// `git diff` of two commits in a machine-readable mode (``-z``).
    pub fn diff_bytes(&self, mode: &str, base: &str, tip: &str) -> Result<Vec<u8>, GitError> {
        let output = self.run(
            &[
                "diff".to_string(),
                "--no-renames".to_string(),
                mode.to_string(),
                "-z".to_string(),
                base.to_string(),
                tip.to_string(),
            ],
            timeout(),
            false,
        )?;
        Ok(if output.status == 0 {
            output.stdout
        } else {
            Vec::new()
        })
    }
}
