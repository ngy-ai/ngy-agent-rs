//! 本地检查脚本（ADR-286 / ADR-291）：`tools/check.ps1` 串起 fmt / check / clippy / test / build。

#[test]
fn local_check_script_runs_every_gate() {
    let script = include_str!("../../tools/check.ps1");
    for needle in [
        "\"fmt\", \"--all\", \"--\", \"--check\"",
        "\"check\", \"--workspace\", \"--all-targets\"",
        "\"clippy\", \"--workspace\", \"--all-targets\", \"--\", \"-D\", \"warnings\"",
        "\"test\", \"--workspace\"",
        "\"build\"",
    ] {
        assert!(script.contains(needle), "tools/check.ps1 missing {needle}");
    }
    let readme = include_str!("../../README.md");
    assert!(
        readme.contains("tools\\check.ps1"),
        "README.md missing tools\\check.ps1"
    );
}
