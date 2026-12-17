//! 独立归档条目窗口：快照沿用预览标题栏的抬头与语法，以及预览标题栏上的
//! 「在新窗口打开」按钮只对文件内容出现（ADR-200）。

use crate::pages::code::archive::CodeArchiveWindowPayload;
use crate::*;
use archive_rs::{ArchiveEntry, ArchiveEntryKind, ArchiveStorage};

fn asar_file() -> ArchiveEntry {
    ArchiveEntry {
        path: "dist-electron/electron/collection.js".to_string(),
        id: None,
        kind: ArchiveEntryKind::File,
        size: 2_662,
        offset: Some(375_672_031),
        storage: ArchiveStorage::Raw,
        unpacked: false,
        link: None,
        depth: 2,
    }
}

#[test]
fn archive_window_snapshot_uses_the_preview_heading_and_asar_grammar() {
    let entry = asar_file();
    let payload = CodeArchiveWindowPayload::new(
        Lang::ZhCn,
        r"E:\dev\elo\resources\app.asar",
        &entry,
        "export function prepare() {}".to_string(),
        false,
        false,
        29,
    );
    assert_eq!(payload.title, "dist-electron/electron/collection.js");
    assert_eq!(payload.archive_name, "app.asar");
    assert_eq!(payload.detail, "原始 \u{00b7} 2.6 KB \u{00b7} 375672031");
    assert_eq!(payload.language, "javascript");
    assert!(!payload.binary);
    assert!(!payload.truncated);
    assert_eq!(payload.bytes, 29);
    assert_eq!(payload.text, "export function prepare() {}");
}

#[test]
fn archive_window_snapshot_marks_binary_pak_entries_as_plaintext_hex() {
    let entry = ArchiveEntry {
        path: "102".to_string(),
        id: Some(102),
        kind: ArchiveEntryKind::File,
        size: 4_096,
        offset: Some(9_646),
        storage: ArchiveStorage::Gzip,
        unpacked: false,
        link: None,
        depth: 0,
    };
    let payload = CodeArchiveWindowPayload::new(
        Lang::En,
        "resources/resources.pak",
        &entry,
        "00000000  1f 8b 08".to_string(),
        true,
        true,
        8_192,
    );
    assert_eq!(payload.title, "#102");
    assert_eq!(payload.archive_name, "resources.pak");
    assert_eq!(payload.detail, "gzip \u{00b7} 4.0 KB \u{00b7} 9646");
    assert_eq!(payload.language, "plaintext");
    assert!(payload.binary);
    assert!(payload.truncated);
    assert_eq!(payload.bytes, 8_192);
}

#[test]
fn archive_preview_header_puts_new_window_beside_close_for_files_only() {
    let preview = include_str!("../pages/code/archive/preview.rs");
    let window = include_str!("../pages/code/archive/window.rs");
    let archive = include_str!("../pages/code/archive.rs");

    assert!(archive.contains("mod window;"), "窗口模块要挂在归档模块下");
    assert!(
        preview.contains("code-archive-preview-window"),
        "预览标题栏要有新窗口按钮"
    );
    assert!(
        preview.contains("IconName::ExternalLink"),
        "与任务 / 事件窗口的「在新窗口打开」用同一枚图标"
    );
    assert!(
        preview.contains("eventOpenInNewTab"),
        "沿用应用里「在新窗口打开」的提示语"
    );
    assert!(
        preview.contains("matches!(view.preview, Some(CodeArchivePreview::Editor { .. }))"),
        "只有文件内容预览才显示新窗口按钮"
    );
    assert!(
        preview.contains("this.open_code_archive_window(&path, cx)"),
        "按钮点击要打开当前归档页签的独立窗口"
    );
    let open_button = preview
        .find("code-archive-preview-window")
        .expect("新窗口按钮");
    let close_button = preview
        .find("code-archive-preview-close")
        .expect("关闭按钮");
    assert!(
        open_button < close_button,
        "新窗口按钮挂进标题栏时要排在关闭按钮左边"
    );

    assert!(
        window.contains("gpui_kit::open_window"),
        "必须经 gpui 打开第二扇独立窗口"
    );
    assert!(
        window.contains("CodeArchiveWindowPayload::new"),
        "窗口只带一份快照，不复制条目列表"
    );
    assert!(
        window.contains("Editor::new(&self.editor).readonly(true)"),
        "独立窗口里的条目预览同样是只读编辑器"
    );
    assert!(
        window.contains("codeArchivePreviewTruncated")
            && window.contains("codeArchivePreviewBinary"),
        "截断与二进制提示要跟着快照进新窗口"
    );
}
