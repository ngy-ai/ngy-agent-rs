//! Turning a tool call into commits on a task's branch, from
//! `agent/checkpoints/snapshot.py`.

use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use crate::git::{GitError, GitRepo, timeout};
use crate::layout::{base_branch_ref, branch_ref, normalized};

pub const FILE_TOOLS: [(&str, &str); 3] = [
    ("write_file", "file_path"),
    ("edit_file", "file_path"),
    ("delete_file", "file_path"),
];
pub const TREE_TOOLS: [&str; 3] = ["exec_command", "write_stdin", "code_interpreter"];
pub const EXCLUDED_DIRS: [&str; 1] = ["__pycache__"];
pub const EXCLUDED_SUFFIXES: [&str; 2] = [".pyc", ".pyo"];

/// Which paths a tool call may have changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pathspec {
    /// A read: no files can be touched.
    Nothing,
    /// A tool that can do anything: snapshot the whole tree.
    WholeTree,
    /// File tools: one path relative to the workspace.
    Paths(Vec<String>),
}

pub struct SnapshotWriter {
    repo: GitRepo,
    workspace: PathBuf,
}

impl SnapshotWriter {
    pub fn new(repo: GitRepo, workspace: PathBuf) -> Self {
        Self { repo, workspace }
    }

    pub fn base_ref(&self, task_id: &str) -> Result<Option<String>, GitError> {
        self.repo.rev(&base_branch_ref(task_id))
    }

    pub fn tip_ref(&self, task_id: &str) -> Result<Option<String>, GitError> {
        self.repo.rev(&branch_ref(task_id))
    }

    /// Make sure this task has a baseline, captured before the tool runs.
    pub fn begin(&self, task_id: &str, index_task: &mut Option<String>) -> Result<(), GitError> {
        if self.base_ref(task_id)?.is_some() {
            return Ok(());
        }
        if self.base_ref(task_id)?.is_none() {
            self.record_base(task_id, index_task)?;
        }
        Ok(())
    }

    /// Commit what the tool changed after it ran.
    pub fn end(
        &self,
        task_id: &str,
        tool: &str,
        pathspec: &Pathspec,
        index_task: &mut Option<String>,
    ) -> Result<(), GitError> {
        let base = match self.base_ref(task_id)? {
            Some(base) => base,
            None => self.record_base(task_id, index_task)?,
        };
        self.prepare_index(task_id, &base, pathspec, index_task)?;
        self.stage(pathspec)?;
        let committed = self.commit(tool)?;
        *index_task = if committed {
            Some(task_id.to_string())
        } else {
            None
        };
        Ok(())
    }

    /// Delete both of the task's branches; the history is no longer reachable.
    pub fn forget(&self, task_id: &str, index_task: &mut Option<String>) -> Result<(), GitError> {
        for ref_name in [branch_ref(task_id), base_branch_ref(task_id)] {
            self.repo.run(
                &["update-ref".to_string(), "-d".to_string(), ref_name],
                timeout(),
                false,
            )?;
        }
        *index_task = None;
        Ok(())
    }

    /// Which paths this tool call may have changed.
    pub fn pathspec(&self, tool: &str, arguments: &Map<String, Value>) -> Pathspec {
        if TREE_TOOLS.contains(&tool) {
            return Pathspec::WholeTree;
        }
        let Some((_, argument)) = FILE_TOOLS.iter().find(|(name, _)| *name == tool) else {
            return Pathspec::Nothing;
        };
        match self.relative(arguments.get(*argument)) {
            Some(path) => Pathspec::Paths(vec![path]),
            None => Pathspec::Nothing,
        }
    }

    fn relative(&self, raw: Option<&Value>) -> Option<String> {
        let text = raw?.as_str()?.trim();
        if text.is_empty() {
            return None;
        }
        let candidate = Path::new(text);
        let candidate = if candidate.is_absolute() {
            candidate.to_path_buf()
        } else {
            self.workspace.join(candidate)
        };
        let resolved = normalized(&candidate);
        relative_to(&self.workspace, &resolved)
    }

    fn stage(&self, pathspec: &Pathspec) -> Result<(), GitError> {
        let mut args = vec!["add".to_string(), "-A".to_string(), "--".to_string()];
        if let Pathspec::Paths(paths) = pathspec {
            args.extend(paths.iter().cloned());
        }
        self.repo.run(&args, timeout(), true)?;
        Ok(())
    }

    fn commit(&self, tool: &str) -> Result<bool, GitError> {
        let staged = self.repo.run(
            &[
                "diff".to_string(),
                "--cached".to_string(),
                "--quiet".to_string(),
            ],
            timeout(),
            false,
        )?;
        if staged.status == 0 {
            return Ok(false);
        }
        self.repo.run(
            &[
                "commit".to_string(),
                "--quiet".to_string(),
                "--no-verify".to_string(),
                "-m".to_string(),
                format!("checkpoint: {tool}"),
            ],
            timeout(),
            true,
        )?;
        Ok(true)
    }

    fn prepare_index(
        &self,
        task_id: &str,
        base: &str,
        pathspec: &Pathspec,
        index_task: &mut Option<String>,
    ) -> Result<(), GitError> {
        self.repo.run(
            &[
                "symbolic-ref".to_string(),
                "HEAD".to_string(),
                branch_ref(task_id),
            ],
            timeout(),
            true,
        )?;
        let tip = match self.tip_ref(task_id)? {
            Some(tip) => tip,
            None => {
                self.repo.run(
                    &[
                        "update-ref".to_string(),
                        branch_ref(task_id),
                        base.to_string(),
                    ],
                    timeout(),
                    true,
                )?;
                *index_task = None;
                base.to_string()
            }
        };
        if matches!(pathspec, Pathspec::WholeTree) {
            *index_task = None;
            return Ok(());
        }
        if index_task.as_deref() == Some(task_id) {
            return Ok(());
        }
        self.repo.run(
            &[
                "reset".to_string(),
                "--mixed".to_string(),
                "--quiet".to_string(),
                tip,
            ],
            timeout(),
            true,
        )?;
        *index_task = Some(task_id.to_string());
        Ok(())
    }

    fn record_base(
        &self,
        task_id: &str,
        index_task: &mut Option<String>,
    ) -> Result<String, GitError> {
        let mut head = self.repo.run(
            &[
                "rev-parse".to_string(),
                "--verify".to_string(),
                "--quiet".to_string(),
                "HEAD".to_string(),
            ],
            timeout(),
            false,
        )?;
        let dirty = self.repo.run(
            &[
                "status".to_string(),
                "--porcelain".to_string(),
                "--untracked-files=all".to_string(),
            ],
            timeout(),
            false,
        )?;
        let dirty_text = String::from_utf8_lossy(&dirty.stdout);
        if head.status != 0 || !dirty_text.trim().is_empty() {
            self.repo
                .run(&["add".to_string(), "-A".to_string()], timeout(), true)?;
            self.repo.run(
                &[
                    "commit".to_string(),
                    "--quiet".to_string(),
                    "--no-verify".to_string(),
                    "--allow-empty".to_string(),
                    "-m".to_string(),
                    "baseline".to_string(),
                ],
                timeout(),
                true,
            )?;
            *index_task = None;
            head = self.repo.run(
                &["rev-parse".to_string(), "HEAD".to_string()],
                timeout(),
                true,
            )?;
        }
        let base = String::from_utf8_lossy(&head.stdout).trim().to_string();
        self.repo.run(
            &[
                "update-ref".to_string(),
                base_branch_ref(task_id),
                base.clone(),
            ],
            timeout(),
            true,
        )?;
        Ok(base)
    }
}

fn relative_to(workspace: &Path, candidate: &Path) -> Option<String> {
    let relative = candidate.strip_prefix(workspace).ok()?;
    let parts: Vec<String> = relative
        .components()
        .map(|component| component.as_os_str().to_string_lossy().into_owned())
        .collect();
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("/"))
    }
}

/// Whether `path` is a build product the change list should hide.
pub fn excluded(path: &str) -> bool {
    let parts: Vec<&str> = path.split('/').collect();
    if parts
        .iter()
        .take(parts.len().saturating_sub(1))
        .any(|part| EXCLUDED_DIRS.contains(part))
    {
        return true;
    }
    EXCLUDED_SUFFIXES
        .iter()
        .any(|suffix| path.ends_with(suffix))
}

/// The ignore rules this store writes into the repository's `info/exclude`.
pub fn exclude_lines() -> Vec<String> {
    let mut lines = vec!["# ngy-py-agent: build products are not task changes".to_string()];
    lines.extend(EXCLUDED_DIRS.iter().map(|name| format!("{name}/")));
    lines.extend(EXCLUDED_SUFFIXES.iter().map(|suffix| format!("*{suffix}")));
    lines
}
