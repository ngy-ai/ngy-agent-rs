//! 文件大小守卫：单个源码文件不得超过 700 行（AGENTS.md「文件大小」）。
//!
//! 规则写在文档里时只靠自觉；这条测试让 CI 直接变红，越线就要求先按职责拆。

use std::fs;
use std::path::{Path, PathBuf};

const LIMIT: usize = 700;

fn collect_rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if path.is_dir() {
            if name == "target" || name == ".git" {
                continue;
            }
            collect_rust_files(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn source_files_stay_within_the_700_line_limit() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    for top in ["src", "crates", "dao-rs", "usage-rs"] {
        collect_rust_files(&root.join(top), &mut files);
    }
    files.sort();
    assert!(!files.is_empty(), "没有找到任何 .rs 文件，守卫不能空跑");

    let mut over: Vec<(usize, PathBuf)> = Vec::new();
    for path in &files {
        let text = fs::read_to_string(path)
            .unwrap_or_else(|error| panic!("读取 {} 失败: {error}", path.display()));
        let lines = text.lines().count();
        if lines > LIMIT {
            over.push((lines, path.strip_prefix(root).unwrap_or(path).to_path_buf()));
        }
    }
    assert!(
        over.is_empty(),
        "以下源码文件超过 {LIMIT} 行，请先按职责拆分再提交：{over:?}"
    );
}
