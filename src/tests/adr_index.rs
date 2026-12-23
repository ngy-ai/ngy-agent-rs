//! `DECISIONS.md` 索引与 `docs/adr/` 单文件 ADR 的对应关系（ADR-328）。

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

#[test]
fn decision_index_and_adr_files_match() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let decisions = fs::read_to_string(root.join("DECISIONS.md")).expect("read DECISIONS.md");
    let mut linked = BTreeSet::new();
    for line in decisions.lines() {
        if !line.starts_with("| [ADR-") {
            continue;
        }
        let start = line.find("](docs/adr/").expect("adr link") + 2;
        let end = line[start..].find(')').expect("link close") + start;
        let rel = &line[start..end];
        let path = root.join(rel);
        assert!(path.is_file(), "missing ADR file {rel}");
        let text = fs::read_to_string(&path).expect("read adr");
        assert!(
            text.starts_with("# ADR-"),
            "{rel} must start with an H1 ADR heading"
        );
        linked.insert(rel.to_string());
    }
    assert!(linked.len() >= 327, "index should list all ADRs");
    let mut on_disk = BTreeSet::new();
    for entry in fs::read_dir(root.join("docs/adr")).expect("read docs/adr") {
        let name = entry
            .expect("dir entry")
            .file_name()
            .to_string_lossy()
            .to_string();
        if name.ends_with(".md") {
            on_disk.insert(format!("docs/adr/{name}"));
        }
    }
    assert_eq!(
        linked, on_disk,
        "every docs/adr file must be indexed in DECISIONS.md"
    );
}
