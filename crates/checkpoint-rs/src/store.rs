//! Recording what a task changed and putting it back, from
//! `agent/checkpoints/store.py`.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use pycompat::json_dumps;
use serde_json::{Map, Value, json};

use crate::git::{self, GitError, GitRepo, timeout};
use crate::layout::{self, normalized, ref_component, store_root, workspace_key, workspace_path};
use crate::records::{Change, RevertResult, parse_name_status, parse_numstat, status_of};
use crate::snapshot::{Pathspec, SnapshotWriter, exclude_lines, excluded};

/// Past this size a side-by-side view stops helping; the patch is the summary.
pub const MAX_SIDE_BYTES: usize = 512 * 1024;

fn locks() -> &'static Mutex<HashMap<String, Arc<Mutex<()>>>> {
    static LOCKS: OnceLock<Mutex<HashMap<String, Arc<Mutex<()>>>>> = OnceLock::new();
    LOCKS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn lock_for(key: &str) -> Arc<Mutex<()>> {
    let mut map = locks().lock().unwrap_or_else(|error| error.into_inner());
    map.entry(key.to_string())
        .or_insert_with(|| Arc::new(Mutex::new(())))
        .clone()
}

/// Which paths of a task have already been put back. A forgiving sidecar file
/// next to the repository: missing or damaged reads as "nothing reverted".
struct RevertLog {
    repo_dir: PathBuf,
}

impl RevertLog {
    fn new(repo_dir: PathBuf) -> Self {
        Self { repo_dir }
    }

    fn paths(&self, task_id: &str) -> HashSet<String> {
        let Ok(text) = fs::read_to_string(self.path(task_id)) else {
            return HashSet::new();
        };
        let Ok(value) = serde_json::from_str::<Value>(&text) else {
            return HashSet::new();
        };
        value
            .get("reverted")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default()
    }

    fn mark(&self, task_id: &str, paths: &[String]) {
        let mut reverted: Vec<String> = self.paths(task_id).into_iter().collect();
        reverted.extend(paths.iter().cloned());
        reverted.sort();
        reverted.dedup();
        let text = json_dumps(&json!({"reverted": reverted}));
        let _ = fs::write(self.path(task_id), text);
    }

    fn drop(&self, task_id: &str) {
        let _ = fs::remove_file(self.path(task_id));
    }

    fn path(&self, task_id: &str) -> PathBuf {
        self.repo_dir
            .join(format!("{}.json", ref_component(task_id)))
    }
}

#[derive(Default)]
struct StoreState {
    ready: Option<bool>,
    error: String,
    index_task: Option<String>,
}

/// What the file before and after this task look like.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sides {
    pub before: Option<String>,
    pub after: Option<String>,
}

/// One workspace's checkpoint history, shared by every task that runs in it.
pub struct CheckpointStore {
    workspace: PathBuf,
    root: PathBuf,
    repo_dir: PathBuf,
    git_dir: PathBuf,
    repo: GitRepo,
    snapshots: SnapshotWriter,
    reverts: RevertLog,
    lock: Arc<Mutex<()>>,
    state: Mutex<StoreState>,
}

impl CheckpointStore {
    /// Construct an explicit store (used by tests and callers with a root).
    pub fn new(workspace: &Path, root: Option<&Path>) -> Self {
        let workspace = normalized(workspace);
        let root = match root {
            Some(root) => normalized(root),
            None => normalized(&store_root()),
        };
        let repo_dir = root.join(workspace_key(&workspace));
        let git_dir = repo_dir.join("repo");
        let repo = GitRepo::new(git_dir.clone(), workspace.clone());
        let snapshots = SnapshotWriter::new(repo.clone(), workspace.clone());
        let lock = lock_for(&repo_dir.to_string_lossy());
        let reverts = RevertLog::new(repo_dir.clone());
        Self {
            workspace,
            root,
            repo_dir,
            git_dir,
            repo,
            snapshots,
            reverts,
            lock,
            state: Mutex::new(StoreState::default()),
        }
    }

    /// The store for one task, or `None` when there is nothing to record:
    /// checkpointing disabled, no task id, or no workspace directory.
    pub fn for_run(base_dir: Option<&str>, task_id: &str) -> Option<Self> {
        Self::for_run_in(base_dir, task_id, None)
    }

    /// Same with an explicit repository root (tests and embedding callers).
    pub fn for_run_in(base_dir: Option<&str>, task_id: &str, root: Option<&Path>) -> Option<Self> {
        if !layout::enabled() {
            return None;
        }
        if task_id.trim().is_empty() {
            return None;
        }
        let workspace = workspace_path(base_dir)?;
        Some(Self::new(&workspace, root))
    }

    pub fn workspace(&self) -> &Path {
        &self.workspace
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn repo_dir(&self) -> &Path {
        &self.repo_dir
    }

    pub fn unavailable_reason(&self) -> String {
        self.state
            .lock()
            .map(|state| state.error.clone())
            .unwrap_or_default()
    }

    fn enable_locked(&self, state: &mut StoreState) -> bool {
        if let Some(ready) = state.ready {
            return ready;
        }
        if !git::available() {
            state.error = "git was not found on this machine".to_string();
            state.ready = Some(false);
            return false;
        }
        match self.repo.init() {
            Ok(()) => {
                self.write_workspace_marker();
                self.write_excludes();
                state.ready = Some(true);
                true
            }
            Err(error) => {
                state.error = error.to_string();
                state.ready = Some(false);
                false
            }
        }
    }

    /// Create the private repository if needed; `false` when unavailable.
    pub fn enable(&self) -> bool {
        let _guard = self.lock.lock().unwrap_or_else(|error| error.into_inner());
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        self.enable_locked(&mut state)
    }

    /// Called before a tool runs: make sure this task has a baseline.
    pub fn begin(&self, task_id: &str, tool: &str, arguments: &Map<String, Value>) {
        let pathspec = self.snapshots.pathspec(tool, arguments);
        if matches!(pathspec, Pathspec::Nothing) {
            return;
        }
        let _guard = self.lock.lock().unwrap_or_else(|error| error.into_inner());
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        if !self.enable_locked(&mut state) {
            return;
        }
        if let Err(error) = self.snapshots.begin(task_id, &mut state.index_task) {
            state.error = error.to_string();
        }
    }

    /// Called after a tool ran: commit what it changed. Never a gate.
    pub fn end(&self, task_id: &str, tool: &str, arguments: &Map<String, Value>) {
        let pathspec = self.snapshots.pathspec(tool, arguments);
        if matches!(pathspec, Pathspec::Nothing) {
            return;
        }
        let _guard = self.lock.lock().unwrap_or_else(|error| error.into_inner());
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        if !self.enable_locked(&mut state) {
            return;
        }
        if let Err(error) = self
            .snapshots
            .end(task_id, tool, &pathspec, &mut state.index_task)
        {
            state.error = error.to_string();
            state.index_task = None;
        }
    }

    /// The files this task changed, minus the ones already reverted.
    pub fn changes(&self, task_id: &str) -> Vec<Change> {
        let _guard = self.lock.lock().unwrap_or_else(|error| error.into_inner());
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        self.changes_locked(&mut state, task_id)
    }

    fn changes_locked(&self, state: &mut StoreState, task_id: &str) -> Vec<Change> {
        if !self.enable_locked(state) {
            return Vec::new();
        }
        let (base, tip) = match (
            self.snapshots.base_ref(task_id),
            self.snapshots.tip_ref(task_id),
        ) {
            (Ok(Some(base)), Ok(Some(tip))) => (base, tip),
            (Ok(_), Ok(_)) => return Vec::new(),
            (Err(error), _) | (_, Err(error)) => {
                state.error = error.to_string();
                return Vec::new();
            }
        };
        let entries_raw = match self.repo.diff_bytes("--name-status", &base, &tip) {
            Ok(bytes) => bytes,
            Err(error) => {
                state.error = error.to_string();
                return Vec::new();
            }
        };
        let counts_raw = match self.repo.diff_bytes("--numstat", &base, &tip) {
            Ok(bytes) => bytes,
            Err(error) => {
                state.error = error.to_string();
                return Vec::new();
            }
        };
        let entries = parse_name_status(&entries_raw);
        let counts = parse_numstat(&counts_raw);
        let reverted = self.reverts.paths(task_id);
        let mut changes = Vec::new();
        for (status_code, path) in entries {
            if reverted.contains(&path) || excluded(&path) {
                continue;
            }
            let (additions, deletions) = counts.get(&path).copied().unwrap_or((0, 0));
            let conflict = match self.path_conflicts(&tip, &path) {
                Ok(value) => value,
                Err(error) => {
                    state.error = error.to_string();
                    return Vec::new();
                }
            };
            changes.push(Change {
                path,
                status: status_of(&status_code).to_string(),
                additions,
                deletions,
                conflict,
            });
        }
        changes
    }

    fn path_conflicts(&self, tip: &str, path: &str) -> Result<bool, GitError> {
        let current = read_bytes(&self.workspace.join(path));
        let expected = self.repo.blob(tip, path)?;
        Ok(current != expected)
    }

    /// The unified diff of one file, for the confirmation dialog.
    pub fn diff(&self, task_id: &str, path: &str) -> String {
        let _guard = self.lock.lock().unwrap_or_else(|error| error.into_inner());
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        let Ok(Some(base)) = self.snapshots.base_ref(task_id) else {
            return String::new();
        };
        let Ok(Some(tip)) = self.snapshots.tip_ref(task_id) else {
            return String::new();
        };
        match self.repo.run(
            &[
                "diff".to_string(),
                "--no-color".to_string(),
                "--no-renames".to_string(),
                base,
                tip,
                "--".to_string(),
                path.to_string(),
            ],
            timeout(),
            false,
        ) {
            Ok(output) => String::from_utf8_lossy(&output.stdout).into_owned(),
            Err(error) => {
                state.error = error.to_string();
                String::new()
            }
        }
    }

    /// The file before and after this task, for a side-by-side diff.
    pub fn sides(&self, task_id: &str, path: &str) -> Sides {
        let empty = Sides {
            before: None,
            after: None,
        };
        let _guard = self.lock.lock().unwrap_or_else(|error| error.into_inner());
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        let (Ok(Some(base)), Ok(Some(tip))) = (
            self.snapshots.base_ref(task_id),
            self.snapshots.tip_ref(task_id),
        ) else {
            return empty;
        };
        let before = match self.repo.blob(&base, path) {
            Ok(blob) => side_text(blob.as_deref()),
            Err(error) => {
                state.error = error.to_string();
                return empty;
            }
        };
        let after = match self.repo.blob(&tip, path) {
            Ok(blob) => side_text(blob.as_deref()),
            Err(error) => {
                state.error = error.to_string();
                return empty;
            }
        };
        if before.is_none() || after.is_none() {
            return empty;
        }
        Sides { before, after }
    }

    /// Put `paths` (or every changed file) back to the task's baseline.
    pub fn revert(&self, task_id: &str, paths: Option<&[String]>, force: bool) -> RevertResult {
        let mut result = RevertResult::default();
        let wanted: Option<HashSet<&str>> =
            paths.map(|items| items.iter().map(String::as_str).collect());
        let _guard = self.lock.lock().unwrap_or_else(|error| error.into_inner());
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        if !self.enable_locked(&mut state) {
            return result;
        }
        let (Ok(Some(base)), Ok(Some(tip))) = (
            self.snapshots.base_ref(task_id),
            self.snapshots.tip_ref(task_id),
        ) else {
            return result;
        };
        let targets: Vec<Change> = self
            .changes_locked(&mut state, task_id)
            .into_iter()
            .filter(|change| {
                wanted
                    .as_ref()
                    .is_none_or(|wanted| wanted.contains(change.path.as_str()))
            })
            .collect();
        for change in targets {
            match self.revert_one(&change, &base, &tip, force, &mut result) {
                Ok(()) => {}
                Err(error) => {
                    state.error = error.to_string();
                    return result;
                }
            }
        }
        state.index_task = None;
        drop(state);
        if !result.restored.is_empty() {
            self.reverts.mark(task_id, &result.restored);
        }
        result
    }

    fn revert_one(
        &self,
        change: &Change,
        base: &str,
        tip: &str,
        force: bool,
        result: &mut RevertResult,
    ) -> Result<(), GitError> {
        let target = self.workspace.join(&change.path);
        let expected = self.repo.blob(tip, &change.path)?;
        let current = read_bytes(&target);
        if !force && current != expected {
            result.conflicts.push(change.path.clone());
            return Ok(());
        }
        let base_blob = self.repo.blob(base, &change.path)?;
        if base_blob.is_none() {
            match fs::remove_file(&target) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(GitError(error.to_string())),
            }
            result.restored.push(change.path.clone());
            return Ok(());
        }
        let restored = self.repo.run(
            &[
                "checkout".to_string(),
                base.to_string(),
                "--".to_string(),
                change.path.clone(),
            ],
            timeout(),
            false,
        )?;
        if restored.status != 0 {
            result.skipped.push(change.path.clone());
        } else {
            result.restored.push(change.path.clone());
        }
        Ok(())
    }

    /// Drop this task's history. Called when the task itself is deleted.
    pub fn forget(&self, task_id: &str) {
        let _guard = self.lock.lock().unwrap_or_else(|error| error.into_inner());
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        if !self.enable_locked(&mut state) {
            return;
        }
        let _ = self.snapshots.forget(task_id, &mut state.index_task);
        self.reverts.drop(task_id);
    }

    fn write_excludes(&self) {
        let target = self.git_dir.join("info").join("exclude");
        if let Some(parent) = target.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = fs::write(target, format!("{}\n", exclude_lines().join("\n")));
    }

    fn write_workspace_marker(&self) {
        let marker = self.repo_dir.join("workspace.txt");
        if marker.exists() {
            return;
        }
        let _ = fs::write(marker, self.workspace.to_string_lossy().as_ref());
    }
}

fn side_text(data: Option<&[u8]>) -> Option<String> {
    let Some(bytes) = data else {
        return Some(String::new());
    };
    if bytes.len() > MAX_SIDE_BYTES || bytes.contains(&0) {
        return None;
    }
    Some(String::from_utf8_lossy(bytes).into_owned())
}

fn read_bytes(path: &Path) -> Option<Vec<u8>> {
    if !path.is_file() {
        return None;
    }
    fs::read(path).ok()
}
