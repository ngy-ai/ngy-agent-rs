//! 任务窗口 `@` 候选用的工作区文件索引（ADR-194）。
//!
//! 资源管理器一次列一个文件夹，因为树就是这样看的；补全需要反过来——用户
//! 打一个名字，期望整个工作区里匹配。这里从根遍历一次、过滤成内存列表，之后
//! 每键只做字符串比较。
//!
//! 噪音目录沿用 `code_rs::SKIP_DIRS`；符号链接不跟（junction 可以指回祖先，
//! 一个补全面板不该因此转圈）；结果按路径排序，同一工作区每次列出同一顺序。

use std::fs;
use std::path::Path;

/// 一个工作区最多收这么多文件；monorepo 可能更多，封顶防止第一次 `@` 走太久。
pub(crate) const MAX_INDEXED_FILES: usize = 20_000;

/// `root` 下所有普通文件，写成正斜杠相对路径。
///
/// 读不了的文件夹直接跳过：补全只是便利，一个锁住的目录不该藏起其余文件。
pub(crate) fn list_workspace_files(root: &Path, max_files: usize) -> Vec<String> {
    let mut files = Vec::new();
    if max_files == 0 || !root.is_dir() {
        return files;
    }
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        let Ok(read) = fs::read_dir(&folder) else {
            continue;
        };
        let mut entries: Vec<_> = read.flatten().collect();
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let path = entry.path();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_symlink() {
                continue;
            }
            if kind.is_dir() {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                if !code_rs::SKIP_DIRS
                    .iter()
                    .any(|skip| skip.eq_ignore_ascii_case(&name))
                {
                    folders.push(path);
                }
                continue;
            }
            if !kind.is_file() {
                continue;
            }
            let Some(relative) = path.strip_prefix(root).ok() else {
                continue;
            };
            let relative = relative.to_string_lossy().replace('\\', "/");
            if relative.is_empty() {
                continue;
            }
            files.push(relative);
            if files.len() >= max_files {
                files.sort();
                return files;
            }
        }
    }
    files.sort();
    files
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn scratch(name: &str) -> std::path::PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "ngy-composer-index-{name}-{}-{stamp}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_index_is_relative_sorted_and_skips_noise_folders() {
        let root = scratch("basic");
        fs::create_dir_all(root.join("src/nested")).unwrap();
        fs::create_dir_all(root.join("target/debug")).unwrap();
        fs::create_dir_all(root.join(".git/objects")).unwrap();
        fs::write(root.join("src/main.rs"), "fn main() {}").unwrap();
        fs::write(root.join("src/nested/mod.rs"), "").unwrap();
        fs::write(root.join("README.md"), "").unwrap();
        fs::write(root.join("target/debug/app.exe"), "").unwrap();
        fs::write(root.join(".git/objects/blob"), "").unwrap();

        let files = list_workspace_files(&root, MAX_INDEXED_FILES);
        assert_eq!(
            files,
            vec!["README.md", "src/main.rs", "src/nested/mod.rs"]
        );
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn the_cap_stops_the_walk_and_a_missing_root_is_empty() {
        let root = scratch("cap");
        for index in 0..5 {
            fs::write(root.join(format!("f{index}.txt")), "").unwrap();
        }
        assert_eq!(list_workspace_files(&root, 3).len(), 3);
        assert!(list_workspace_files(&root.join("missing"), 10).is_empty());
        assert!(list_workspace_files(&root, 0).is_empty());
        fs::remove_dir_all(&root).ok();
    }
}
