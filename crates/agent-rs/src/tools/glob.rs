//! `glob`: find files by pattern, from `agent/tools/glob/`.
//!
//! Kept from the source: nothing is filtered out implicitly (no `.gitignore`, no
//! hidden-file skip), symlinked directories are not descended into, project files
//! rank ahead of generated trees and then newest first, and the result list is
//! bounded with a `truncated` flag. The walk mirrors `agent/tools/file_walk.py`:
//! files in the current directory come before the directories pushed on the
//! stack, so a huge dependency tree (`.venv`, `node_modules`) cannot starve the
//! project files that sit beside it. Pattern matching uses the `glob` crate's
//! matcher with `*` kept inside a path segment and `**` crossing segments.

use std::path::{Path, PathBuf};
use std::time::{Instant, UNIX_EPOCH};

use glob::{MatchOptions, Pattern};
use serde_json::{Value, json};

use crate::file_access::{display_path, is_within};
use crate::tools::file_support::error_payload;
use crate::tools::{ToolEnv, ToolOutcome};

const MAX_RESULTS: usize = 100;
const MAX_SCANNED: usize = 50_000;
const VCS_DIRS: [&str; 6] = [".git", ".svn", ".hg", ".bzr", ".jj", ".sl"];
const GENERATED_DIRS: [&str; 15] = [
    "node_modules",
    "bower_components",
    "jspm_packages",
    "__pycache__",
    ".venv",
    "venv",
    ".tox",
    ".mypy_cache",
    ".pytest_cache",
    ".ruff_cache",
    ".next",
    ".nuxt",
    "dist",
    "build",
    "target",
];
const TRUNCATED_HINT: &str = "Only the newest matches are returned. Use a more specific 'pattern' or a narrower 'path' to see the rest.";
const SCAN_TRUNCATED_HINT: &str = "The search stopped before finishing because the tree is large. Narrow 'path' or use a more specific 'pattern'.";

struct SearchResult {
    files: Vec<String>,
    scanned: usize,
    truncated: bool,
    scan_truncated: bool,
}

fn invalid(message: &str, argument: &str) -> ToolOutcome {
    ToolOutcome::from_payload(&error_payload(
        message,
        "invalid_argument",
        None,
        vec![("argument", json!(argument))],
    ))
}

fn is_generated(relative: &str) -> bool {
    let parts: Vec<&str> = relative.split('/').collect();
    parts[..parts.len().saturating_sub(1)]
        .iter()
        .any(|part| VCS_DIRS.contains(part) || GENERATED_DIRS.contains(part))
}

fn mtime_ns(path: &Path) -> u128 {
    std::fs::metadata(path)
        .ok()
        .and_then(|metadata| metadata.modified().ok())
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_nanos())
        .unwrap_or(0)
}

fn display_root(root: &Path, workspace: Option<&Path>) -> String {
    let display = display_path(root, workspace);
    if display.is_empty() {
        ".".to_string()
    } else {
        display
    }
}

fn search_files(
    root: &Path,
    env: &ToolEnv,
    matcher: &Pattern,
    options: MatchOptions,
    max_results: usize,
    max_scanned: usize,
) -> SearchResult {
    let mut stack: Vec<PathBuf> = vec![root.to_path_buf()];
    let mut matches: Vec<(bool, u128, String)> = Vec::new();
    let mut scanned = 0_usize;
    let mut stopped_early = false;
    while let Some(current) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&current) else {
            continue;
        };
        for entry in entries {
            if scanned >= max_scanned {
                stopped_early = true;
                break;
            }
            scanned += 1;
            let Ok(entry) = entry else {
                continue;
            };
            let path = entry.path();
            if !env.access.is_permitted(&path, "read") {
                continue;
            }
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_dir() {
                stack.push(path);
                continue;
            }
            if !is_within(&path, root) {
                continue;
            }
            let Ok(relative) = path.strip_prefix(root) else {
                continue;
            };
            let relative_text = relative.to_string_lossy().replace('\\', "/");
            let name = entry.file_name();
            let name_text = name.to_string_lossy();
            if !(matcher.matches_with(&relative_text, options)
                || matcher.matches_with(&name_text, options))
            {
                continue;
            }
            let display = display_path(&path, env.access.workspace.as_deref());
            matches.push((is_generated(&relative_text), mtime_ns(&path), display));
        }
        if stopped_early {
            break;
        }
    }
    matches.sort_by(|left, right| {
        left.0
            .cmp(&right.0)
            .then_with(|| right.1.cmp(&left.1))
            .then_with(|| left.2.cmp(&right.2))
    });
    let truncated = stopped_early || matches.len() > max_results;
    let files = matches
        .into_iter()
        .take(max_results)
        .map(|(_, _, display)| display)
        .collect();
    SearchResult {
        files,
        scanned,
        truncated,
        scan_truncated: stopped_early,
    }
}

fn build_payload(pattern: &str, path: &str, result: SearchResult, duration_ms: u64) -> Value {
    let SearchResult {
        files,
        scanned,
        truncated,
        scan_truncated,
    } = result;
    let num_files = files.len();
    let mut payload = json!({
        "pattern": pattern,
        "path": path,
        "filenames": files,
        "num_files": num_files,
        "duration_ms": duration_ms,
        "truncated": truncated,
    });
    if scan_truncated {
        payload["scan_truncated"] = json!(true);
        payload["scanned_entries"] = json!(scanned);
    }
    if truncated {
        payload["hint"] = json!(if scan_truncated {
            SCAN_TRUNCATED_HINT
        } else {
            TRUNCATED_HINT
        });
    }
    payload
}

pub fn execute(env: &ToolEnv, arguments: &Value) -> ToolOutcome {
    let started = Instant::now();
    let pattern = match arguments.get("pattern") {
        Some(Value::String(text)) if !text.trim().is_empty() => text.trim().to_string(),
        Some(Value::String(_)) => return invalid("'pattern' must not be empty.", "pattern"),
        Some(_) => return invalid("'pattern' must be a string.", "pattern"),
        None => return invalid("'pattern' must be a string.", "pattern"),
    };
    let raw_path = arguments
        .get("path")
        .and_then(Value::as_str)
        .filter(|text| !text.trim().is_empty())
        .unwrap_or(".");
    let (root, _) = match env.access.resolve_read_path(raw_path) {
        Ok(resolved) => resolved,
        Err(denied) => return ToolOutcome::from_payload(&denied.to_json()),
    };
    let workspace = env.access.workspace.as_deref();
    let path_display = display_root(&root, workspace);
    if !root.exists() {
        return ToolOutcome::from_payload(&error_payload(
            "Search path not found.",
            "path_not_found",
            Some(&display_path(&root, workspace)),
            vec![],
        ));
    }
    if !root.is_dir() {
        return ToolOutcome::from_payload(&error_payload(
            "Search path is not a directory; pass a directory in 'path' (or drop it) and \
             describe the files with 'pattern'.",
            "not_a_directory",
            Some(&display_path(&root, workspace)),
            vec![],
        ));
    }
    let matcher = match Pattern::new(&pattern) {
        Ok(matcher) => matcher,
        Err(_) => {
            // The source treats a malformed glob as matching nothing, not an error.
            return ToolOutcome::from_payload(&json!({
                "pattern": pattern,
                "path": path_display,
                "filenames": Vec::<String>::new(),
                "num_files": 0,
                "duration_ms": started.elapsed().as_millis() as u64,
                "truncated": false,
            }));
        }
    };
    let options = MatchOptions {
        case_sensitive: !cfg!(windows),
        require_literal_separator: true,
        require_literal_leading_dot: false,
    };
    let result = search_files(&root, env, &matcher, options, MAX_RESULTS, MAX_SCANNED);
    let payload = build_payload(
        &pattern,
        &path_display,
        result,
        started.elapsed().as_millis() as u64,
    );
    ToolOutcome::from_payload(&payload)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    use crate::tools::PermissionMode;

    fn match_options() -> MatchOptions {
        MatchOptions {
            case_sensitive: !cfg!(windows),
            require_literal_separator: true,
            require_literal_leading_dot: false,
        }
    }

    fn dependency_workspace() -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        fs::write(root.join("main.py"), "x").expect("main");
        fs::create_dir_all(root.join("pkg")).expect("pkg");
        fs::write(root.join("pkg/app.py"), "x").expect("app");
        let site = root.join(".venv/Lib/site-packages");
        fs::create_dir_all(&site).expect("site-packages");
        for index in 0..30 {
            fs::write(site.join(format!("dep{index:02}.py")), "x").expect("dep");
        }
        dir
    }

    #[test]
    fn the_walk_visits_project_files_before_a_large_dependency_tree() {
        let dir = dependency_workspace();
        let root = dir.path();
        let env = ToolEnv::new(
            Some(root.to_str().expect("utf8 root")),
            PermissionMode::AutoApprove,
        );
        let matcher = Pattern::new("*.py").expect("pattern");
        let result = search_files(root, &env, &matcher, match_options(), MAX_RESULTS, 8);
        assert_eq!(result.scanned, 8);
        assert!(result.scan_truncated);
        assert!(result.truncated);
        assert_eq!(result.files[0], "pkg/app.py");
        assert_eq!(result.files[1], "main.py");
        assert!(
            result.files[2..]
                .iter()
                .all(|name| name.starts_with(".venv/"))
        );
    }

    #[test]
    fn the_result_limit_and_hints_match_the_source() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        for index in 0..10 {
            fs::write(root.join(format!("f{index:02}.txt")), "x").expect("file");
        }
        let env = ToolEnv::new(
            Some(root.to_str().expect("utf8 root")),
            PermissionMode::AutoApprove,
        );
        let matcher = Pattern::new("*.txt").expect("pattern");
        let result = search_files(root, &env, &matcher, match_options(), 3, MAX_SCANNED);
        assert_eq!(result.files.len(), 3);
        assert!(result.truncated);
        assert!(!result.scan_truncated);
        let payload = build_payload("*.txt", ".", result, 0);
        assert_eq!(payload["num_files"], json!(3));
        assert_eq!(payload["truncated"], json!(true));
        assert_eq!(payload["hint"], json!(TRUNCATED_HINT));
        assert!(payload.get("scan_truncated").is_none());
    }

    #[test]
    fn scan_truncation_is_reported_with_the_scan_hint() {
        let dir = dependency_workspace();
        let root = dir.path();
        let env = ToolEnv::new(
            Some(root.to_str().expect("utf8 root")),
            PermissionMode::AutoApprove,
        );
        let matcher = Pattern::new("*.py").expect("pattern");
        let result = search_files(root, &env, &matcher, match_options(), MAX_RESULTS, 8);
        let payload = build_payload("*.py", ".", result, 0);
        assert_eq!(payload["scan_truncated"], json!(true));
        assert_eq!(payload["scanned_entries"], json!(8));
        assert_eq!(payload["truncated"], json!(true));
        assert_eq!(payload["hint"], json!(SCAN_TRUNCATED_HINT));
    }

    #[test]
    fn generated_ranking_checks_directory_segments_only() {
        assert!(is_generated(".venv/Lib/site-packages/torch/hub.py"));
        assert!(is_generated("node_modules/pkg/index.js"));
        assert!(is_generated(".git/config"));
        assert!(is_generated("bower_components/pkg/x.js"));
        assert!(!is_generated("build"));
        assert!(!is_generated("src/build"));
        assert!(!is_generated("vendor/lib.py"));
        assert_eq!(MAX_RESULTS, 100);
        assert_eq!(MAX_SCANNED, 50_000);
    }
}
