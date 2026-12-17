//! 归档页签底部的只读预览：标题栏（条目标题、存储 / 大小 / 偏移、截断与
//! 二进制提示、关闭按钮）、正文（只读编辑器 / 说明 / 错误），以及把预览与
//! 列表分开的可拖动分隔线。

use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable as _;

use super::{ARCHIVE_PREVIEW_MIN_HEIGHT, CodeArchiveDrag, CodeArchivePreview, CodeArchiveTab};
use crate::*;

/// 条目在预览标题栏与独立窗口里共用的抬头：标题（asar 路径或 pak 的 `#id`）
/// 与「存储 · 大小 · 偏移」明细，两处必须说同一句话。
pub(super) fn code_archive_entry_heading(
    lang: Lang,
    entry: &archive_rs::ArchiveEntry,
) -> (String, String) {
    let title = if let Some(id) = entry.id {
        format!("#{id}")
    } else {
        entry.path.clone()
    };
    let storage = match entry.kind {
        archive_rs::ArchiveEntryKind::Directory => tr(lang, "codeArchiveDirectory").to_string(),
        archive_rs::ArchiveEntryKind::Link => tr(lang, "codeArchiveLink").to_string(),
        archive_rs::ArchiveEntryKind::File => match entry.storage {
            archive_rs::ArchiveStorage::Gzip => tr(lang, "codeArchiveStorageGzip").to_string(),
            archive_rs::ArchiveStorage::Png => "PNG".to_string(),
            archive_rs::ArchiveStorage::Jpeg => "JPEG".to_string(),
            archive_rs::ArchiveStorage::External => {
                tr(lang, "codeArchiveStorageExternal").to_string()
            }
            archive_rs::ArchiveStorage::Raw => tr(lang, "codeArchiveStorageRaw").to_string(),
        },
    };
    let detail = match entry.kind {
        archive_rs::ArchiveEntryKind::File => match entry.offset {
            Some(offset) => format!(
                "{} \u{00b7} {} \u{00b7} {offset}",
                storage,
                code_format_bytes(entry.size)
            ),
            None => format!("{} \u{00b7} {}", storage, code_format_bytes(entry.size)),
        },
        _ => storage,
    };
    (title, detail)
}

impl Shell {
    pub(super) fn code_archive_preview_pane(
        &self,
        cx: &mut Context<Self>,
        theme: &Theme,
        tab: &CodeTab,
        view: &CodeArchiveTab,
    ) -> AnyElement {
        let lang = self.lang;
        let Some(entry) = view
            .selected
            .and_then(|index| view.listing.entries.get(index))
        else {
            return div().into_any_element();
        };
        let (title, detail) = code_archive_entry_heading(lang, entry);
        let mut header = h_flex()
            .flex_shrink_0()
            .w_full()
            .items_center()
            .gap_3()
            .px_2()
            .py_1()
            .border_b_1()
            .border_color(theme.border)
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(title),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(detail),
            );
        if let Some(CodeArchivePreview::Editor { truncated, .. }) = &view.preview
            && *truncated
        {
            header = header.child(
                div()
                    .flex_shrink_0()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr(lang, "codeArchivePreviewTruncated")),
            );
        }
        if let Some(CodeArchivePreview::Editor { binary, .. }) = &view.preview
            && *binary
        {
            header = header.child(
                div()
                    .flex_shrink_0()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr(lang, "codeArchivePreviewBinary")),
            );
        }
        // 只有带内容的文件预览才开得了独立窗口：目录 / 链接说明与错误提示
        // 本身就是一句短话，没有第二扇窗要展示的东西。
        if matches!(view.preview, Some(CodeArchivePreview::Editor { .. })) {
            let window_target = cx.weak_entity();
            let window_path = tab.path.clone();
            header = header.child(
                Button::new("code-archive-preview-window")
                    .ghost()
                    .small()
                    .icon(IconName::ExternalLink)
                    .tooltip(tr(lang, "eventOpenInNewTab"))
                    .on_click(move |_, _, cx| {
                        let target = window_target.clone();
                        let path = window_path.clone();
                        let _ = target.update(cx, |this, cx| {
                            this.open_code_archive_window(&path, cx);
                        });
                    }),
            );
        }
        let close_target = cx.weak_entity();
        let close_path = tab.path.clone();
        header = header.child(
            Button::new("code-archive-preview-close")
                .ghost()
                .small()
                .icon(IconName::X)
                .on_click(move |_, _, cx| {
                    let target = close_target.clone();
                    let path = close_path.clone();
                    let _ = target.update(cx, |this, cx| {
                        this.clear_code_archive_preview(&path, cx);
                    });
                }),
        );

        let body: AnyElement = match &view.preview {
            Some(CodeArchivePreview::Editor { editor, bytes, .. }) => v_flex()
                .flex_1()
                .min_h(px(0.))
                .w_full()
                .child(
                    div()
                        .flex_1()
                        .min_h(px(0.))
                        .w_full()
                        .child(Editor::new(editor).readonly(true).w_full().h_full()),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .px_2()
                        .py_1()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(code_format_bytes(*bytes as u64)),
                )
                .into_any_element(),
            Some(CodeArchivePreview::Note(note)) => v_flex()
                .flex_1()
                .min_h(px(0.))
                .w_full()
                .p_2()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(note.clone())
                .into_any_element(),
            Some(CodeArchivePreview::Error(error)) => v_flex()
                .flex_1()
                .min_h(px(0.))
                .w_full()
                .p_2()
                .text_xs()
                .text_color(theme.red)
                .child(error.clone())
                .into_any_element(),
            None => div().into_any_element(),
        };
        // 分隔线是 `resize_handle` 的静态细线：原来的 `border_t_1` 换成手柄后
        // 不再重复画一条。预览去掉 `flex_shrink_0`，窗口变矮时只缩到下限，
        // 列表的 `min_h` 保住自己的 96。
        v_flex()
            .relative()
            .w_full()
            .h(px(view.preview_height.max(ARCHIVE_PREVIEW_MIN_HEIGHT)))
            .min_h(px(ARCHIVE_PREVIEW_MIN_HEIGHT))
            .child(header)
            .child(body)
            .child(
                resize_handle::<CodeArchiveDrag, CodeArchiveDrag>(
                    SharedString::from(format!("code-archive-handle-{}", tab.path)),
                    Axis::Vertical,
                )
                .inside(HandleEdge::Leading)
                .on_drag(CodeArchiveDrag, |drag, _, _, cx| cx.new(|_| drag.clone())),
            )
            .into_any_element()
    }
}
