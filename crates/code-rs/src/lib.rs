//! Coding-mode backend: the workspace viewed as an editor.
//!
//! Port of `routes/code_paths.py` and `routes/code_api.py`. Every path a request
//! hands in is resolved against one workspace root and refused when it escapes
//! it; folders and files are listed, read, written, renamed, deleted, searched,
//! and a repository's working tree is read through `git status`.

pub mod error;
pub mod fileops;
pub mod git;
pub mod live_preview;
pub mod paths;
pub mod reveal;
pub mod search;
pub mod which;

pub use error::CodeError;
pub use fileops::{
    CodeCopy, CodeEntry, CodeEntryCreate, CodeFile, CodeFileStat, CodeFileWrite, CodeRename,
    TreeListing, copy_files_into, create_entry, delete_file, read_absolute_file, read_file,
    read_tree, rename_entry, stat_absolute_file, stat_file, write_absolute_file, write_file,
};
pub use git::{CodeGitChange, CodeGitResponse, git_status, parse_git_status};
pub use live_preview::{
    LIVE_PREVIEW_ORIGIN, LIVE_PREVIEW_PROTOCOL, LivePreviewResponse, LivePreviewState,
    LivePreviewWatch, live_preview_entry, live_preview_mime, live_preview_response,
    live_preview_url,
};
pub use paths::{
    absolute_code_path, is_absolute_code_path, relative_from_absolute, relative_to_root,
    resolve_in_workspace, workspace_root,
};
pub use reveal::{
    OpenCommand, RevealCommand, open_absolute_in_default_app, open_command,
    open_html_preview_in_default_app, open_in_default_app, open_url_in_default_app,
    reveal_absolute_in_file_manager, reveal_command, reveal_in_file_manager,
    write_html_preview_file,
};
pub use search::{CodeSearchMatch, CodeSearchResponse, search_files};

/// Folders an IDE tree should not walk into. The list is about noise and cost,
/// not security: everything here is still readable when asked for by path.
pub const SKIP_DIRS: [&str; 16] = [
    ".git",
    ".hg",
    ".svn",
    ".venv",
    ".mypy_cache",
    ".pytest_cache",
    ".ruff_cache",
    ".turbo",
    ".gradle",
    ".tox",
    "__pycache__",
    "node_modules",
    "dist",
    "build",
    "target",
    ".next",
];

/// Search is a convenience, so it reads small files only and stops early.
pub const MAX_SEARCH_FILE_BYTES: u64 = 512_000;
pub const MAX_SEARCH_FILES: usize = 3000;
pub const DEFAULT_SEARCH_RESULTS: usize = 100;

pub const GIT_TIMEOUT_SECONDS: u64 = 20;
