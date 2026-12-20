//! 归档列表的一行与十六进制预览。拆出来让 `archive.rs` 只留状态与打开 /
//! 选择流程，单文件仍在 700 行以内。

use gpui_kit::assets::IconName;

use crate::*;

const ARCHIVE_ROW_HEIGHT: f32 = 24.;

#[allow(clippy::too_many_arguments)]
pub(crate) fn code_archive_row(
    theme: &Theme,
    lang: Lang,
    listing: &archive_rs::ArchiveListing,
    selected: Option<usize>,
    entry_index: usize,
    prefix: &str,
    weak: WeakEntity<Shell>,
    path: String,
) -> AnyElement {
    let entry = &listing.entries[entry_index];
    let pak = listing.format == archive_rs::ArchiveFormat::Pak;
    let is_selected = selected == Some(entry_index);
    let name: AnyElement = if pak {
        h_flex()
            .items_center()
            .gap_2()
            .child(
                Icon::new(IconName::FileText)
                    .size(px(12.))
                    .text_color(theme.muted_foreground),
            )
            .child(format!("#{}", entry.id.unwrap_or_default()))
            .child(
                div()
                    .text_color(theme.muted_foreground)
                    .child(format!("0x{:x}", entry.id.unwrap_or_default())),
            )
            .into_any_element()
    } else {
        h_flex()
            .items_center()
            .gap_2()
            .pl(px(entry.depth as f32 * 12.))
            .child(
                Icon::new(match entry.kind {
                    archive_rs::ArchiveEntryKind::Directory => IconName::Folder,
                    _ => IconName::FileText,
                })
                .size(px(12.))
                .text_color(theme.muted_foreground),
            )
            .child(
                div()
                    .min_w(px(0.))
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(entry.path.clone()),
            )
            .into_any_element()
    };
    let state = if pak {
        match entry.storage {
            archive_rs::ArchiveStorage::Gzip => tr(lang, "codeArchiveStorageGzip").to_string(),
            archive_rs::ArchiveStorage::Png => "PNG".to_string(),
            archive_rs::ArchiveStorage::Jpeg => "JPEG".to_string(),
            _ => tr(lang, "codeArchiveStorageRaw").to_string(),
        }
    } else {
        match entry.kind {
            archive_rs::ArchiveEntryKind::Directory => tr(lang, "codeArchiveDirectory").to_string(),
            archive_rs::ArchiveEntryKind::Link => tr(lang, "codeArchiveLink").to_string(),
            archive_rs::ArchiveEntryKind::File if entry.unpacked => {
                tr(lang, "codeArchiveStorageExternal").to_string()
            }
            archive_rs::ArchiveEntryKind::File => String::new(),
        }
    };
    let target = weak;
    let click_path = path;
    let mut row = h_flex()
        .id(SharedString::from(format!(
            "code-archive-row-{prefix}-{entry_index}"
        )))
        .h(px(ARCHIVE_ROW_HEIGHT))
        .w_full()
        .gap_2()
        .pl_2()
        .pr_3()
        .items_center()
        .text_xs()
        .when(is_selected, |el| el.bg(theme.accent))
        .child(div().flex_1().min_w(px(0.)).overflow_hidden().child(name))
        .child(
            div()
                .w(px(72.))
                .flex_shrink_0()
                .text_right()
                .whitespace_nowrap()
                .child(
                    if matches!(
                        entry.kind,
                        archive_rs::ArchiveEntryKind::Directory
                            | archive_rs::ArchiveEntryKind::Link
                    ) {
                        String::new()
                    } else {
                        code_format_bytes(entry.size)
                    },
                ),
        )
        .child(
            div()
                .w(px(64.))
                .flex_shrink_0()
                .whitespace_nowrap()
                .text_color(theme.muted_foreground)
                .child(state),
        );
    if pak {
        row = row.child(
            div()
                .w(px(84.))
                .flex_shrink_0()
                .text_right()
                .whitespace_nowrap()
                .text_color(theme.muted_foreground)
                .child(
                    entry
                        .offset
                        .map(|offset| offset.to_string())
                        .unwrap_or_default(),
                ),
        );
    }
    row.click(theme, move |_, window, cx| {
        let target = target.clone();
        let path = click_path.clone();
        let _ = target.update(cx, |this, cx| {
            this.select_code_archive_entry(&path, entry_index, window, cx);
        });
    })
    .into_any_element()
}

/// A compact hex view for entries that are not UTF-8. Pure so the byte layout
/// can be asserted without a window.
pub(crate) fn code_archive_hex_dump(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 4);
    for (row, chunk) in bytes.chunks(16).enumerate() {
        let mut hex = String::with_capacity(48);
        for index in 0..16 {
            match chunk.get(index) {
                Some(byte) => hex.push_str(&format!("{byte:02x} ")),
                None => hex.push_str("   "),
            }
        }
        let ascii: String = chunk
            .iter()
            .map(|byte| {
                if byte.is_ascii_graphic() || *byte == b' ' {
                    *byte as char
                } else {
                    '.'
                }
            })
            .collect();
        out.push_str(&format!("{:08x}  {} |{}|\n", row * 16, hex, ascii));
    }
    out
}
