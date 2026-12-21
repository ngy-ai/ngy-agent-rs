//! The version-control panel's data: branch plus working-tree changes from
//! `git status --porcelain=v1 -b --untracked-files=all`.

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::GIT_TIMEOUT_SECONDS;
use crate::which::which;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodeGitChange {
    pub status: String,
    pub path: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodeGitResponse {
    pub is_repo: bool,
    #[serde(default)]
    pub branch: String,
    #[serde(default)]
    pub changes: Vec<CodeGitChange>,
    #[serde(default)]
    pub message: String,
}

impl CodeGitResponse {
    pub fn clean(&self) -> bool {
        self.is_repo && self.message.is_empty() && self.changes.is_empty()
    }
}

/// Parse `git status --porcelain=v1 -b --untracked-files=all` output.
pub fn parse_git_status(output: &str) -> CodeGitResponse {
    let lines: Vec<&str> = output.lines().collect();
    let mut branch = String::new();
    let mut changes = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        if index == 0 && line.starts_with("## ") {
            let head = line[3..].trim();
            if let Some(rest) = head.strip_prefix("No commits yet on ") {
                branch = rest.trim().to_string();
            } else {
                branch = head
                    .split("...")
                    .next()
                    .unwrap_or("")
                    .split(' ')
                    .next()
                    .unwrap_or("")
                    .trim()
                    .to_string();
            }
            continue;
        }
        if line.chars().count() < 4 {
            continue;
        }
        let code: String = line.chars().take(2).collect();
        let status = {
            let trimmed = code.trim();
            if trimmed.is_empty() {
                code.clone()
            } else {
                trimmed.to_string()
            }
        };
        let mut path: String = line.chars().skip(3).collect();
        if let Some((_, after)) = path.split_once(" -> ") {
            path = after.to_string();
        }
        changes.push(CodeGitChange {
            status,
            path: path.trim().trim_matches('"').to_string(),
        });
    }
    CodeGitResponse {
        is_repo: true,
        branch,
        changes,
        message: String::new(),
    }
}

/// Branch plus working-tree changes; "not a repo" is a normal answer.
pub fn git_status(root: &Path) -> CodeGitResponse {
    if !root.join(".git").exists() {
        return CodeGitResponse {
            message: "Workspace is not a git repository.".to_string(),
            ..CodeGitResponse::default()
        };
    }
    if which("git").is_none() {
        return CodeGitResponse {
            message: "git is not installed on this machine.".to_string(),
            ..CodeGitResponse::default()
        };
    }
    run_git_status(root)
}

fn run_git_status(root: &Path) -> CodeGitResponse {
    let mut child = match Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["status", "--porcelain=v1", "-b", "--untracked-files=all"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(child) => child,
        Err(error) => {
            return CodeGitResponse {
                is_repo: true,
                message: format!("git status failed: {error}"),
                ..CodeGitResponse::default()
            };
        }
    };
    let stdout_handle = child.stdout.take().map(|mut pipe| {
        std::thread::spawn(move || {
            let mut buffer = Vec::new();
            let _ = pipe.read_to_end(&mut buffer);
            buffer
        })
    });
    let stderr_handle = child.stderr.take().map(|mut pipe| {
        std::thread::spawn(move || {
            let mut buffer = Vec::new();
            let _ = pipe.read_to_end(&mut buffer);
            buffer
        })
    });
    let deadline = Instant::now() + Duration::from_secs(GIT_TIMEOUT_SECONDS);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return CodeGitResponse {
                    is_repo: true,
                    message: format!("git status failed: {error}"),
                    ..CodeGitResponse::default()
                };
            }
        }
    };
    let stdout = stdout_handle
        .and_then(|handle| handle.join().ok())
        .unwrap_or_default();
    let stderr = stderr_handle
        .and_then(|handle| handle.join().ok())
        .unwrap_or_default();
    let Some(status) = status else {
        return CodeGitResponse {
            is_repo: true,
            message: format!("git status failed: timed out after {GIT_TIMEOUT_SECONDS}s"),
            ..CodeGitResponse::default()
        };
    };
    if !status.success() {
        let message = String::from_utf8_lossy(&stderr).trim().to_string();
        return CodeGitResponse {
            is_repo: true,
            message: if message.is_empty() {
                "git status failed.".to_string()
            } else {
                message
            },
            ..CodeGitResponse::default()
        };
    }
    parse_git_status(&String::from_utf8_lossy(&stdout))
}
