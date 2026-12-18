//! 独立归档条目窗口：归档预览标题栏「在新窗口打开」开出的第二个窗口（ADR-200）。
//!
//! 和事件 / 任务窗口一样是快照式窗口：打开时抄下当前条目的标题、存储 / 大小 /
//! 偏移与预览文本（最多 256 KB；二进制是前 8 KB 的十六进制），之后不跟随主窗，
//! 也不写回归档。

use super::CodeArchivePreview;
use super::preview::code_archive_entry_heading;
use crate::*;

const ARCHIVE_WINDOW_WIDTH: f32 = 900.;
const ARCHIVE_WINDOW_HEIGHT: f32 = 660.;

/// 独立窗口打开时抄下的一份归档条目快照。
pub(crate) struct CodeArchiveWindowPayload {
    pub(crate) title: String,
    pub(crate) archive_name: String,
    pub(crate) detail: String,
    pub(crate) truncated: bool,
    pub(crate) binary: bool,
    pub(crate) bytes: usize,
    pub(crate) text: String,
    pub(crate) language: &'static str,
    pub(crate) lang: Lang,
}

impl CodeArchiveWindowPayload {
    /// 标题与明细沿用预览标题栏同一套口径；只有带内容的文件预览才调用这里。
    pub(crate) fn new(
        lang: Lang,
        archive_path: &str,
        entry: &archive_rs::ArchiveEntry,
        text: String,
        binary: bool,
        truncated: bool,
        bytes: usize,
    ) -> Self {
        let (title, detail) = code_archive_entry_heading(lang, entry);
        Self {
            title,
            archive_name: archive_file_name(archive_path),
            detail,
            truncated,
            binary,
            bytes,
            text,
            language: if binary {
                "plaintext"
            } else {
                code_grammar_for_path(&entry.path)
            },
            lang,
        }
    }
}

fn archive_file_name(path: &str) -> String {
    path.rsplit(|c| c == '/' || c == '\\')
        .next()
        .unwrap_or(path)
        .to_string()
}

/// 一扇独立窗口里的只读条目预览。
pub(crate) struct CodeArchiveWindow {
    payload: CodeArchiveWindowPayload,
    editor: Entity<EditorState>,
}

impl CodeArchiveWindow {
    pub(crate) fn new(
        payload: CodeArchiveWindowPayload,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let text = payload.text.clone();
        let language = payload.language;
        let editor = cx.new(|cx| {
            let state = EditorState::new(window, cx)
                .folding(true)
                .default_value(text);
            if language != "plaintext" {
                state.language(language)
            } else {
                state
            }
        });
        Self { payload, editor }
    }
}

impl Shell {
    /// 把选中的归档条目预览开进独立窗口：只带一份快照，不复制条目列表；
    /// 目录 / 链接说明与读取错误没有可读内容，不在这里开窗。
    pub(super) fn open_code_archive_window(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(tab) = self.code.tabs.iter().find(|tab| tab.key == key) else {
            return;
        };
        let CodeTabContent::Archive(view) = &tab.content else {
            return;
        };
        let Some(entry) = view
            .selected
            .and_then(|index| view.listing.entries.get(index))
        else {
            return;
        };
        let Some(CodeArchivePreview::Editor {
            editor,
            binary,
            truncated,
            bytes,
        }) = &view.preview
        else {
            return;
        };
        let payload = CodeArchiveWindowPayload::new(
            self.lang,
            &tab.path,
            entry,
            editor.read(cx).value().to_string(),
            *binary,
            *truncated,
            *bytes,
        );
        // 标题栏带上归档文件名：同一条路径在 pak / asar 里可能同名，多开几扇
        // 窗时任务栏还能分出是谁。
        let title = format!("{} \u{2014} {}", payload.title, payload.archive_name);
        let bounds = Bounds::centered(
            None,
            size(px(ARCHIVE_WINDOW_WIDTH), px(ARCHIVE_WINDOW_HEIGHT)),
            cx,
        );
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some(title.into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, move |window, cx| {
            cx.new(|cx| CodeArchiveWindow::new(payload, window, cx))
        })
        .detach_and_log_err(cx);
    }
}

impl Render for CodeArchiveWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let payload = &self.payload;
        let lang = payload.lang;
        let mut header = h_flex()
            .flex_shrink_0()
            .w_full()
            .items_center()
            .gap_3()
            .px_4()
            .py_2()
            .border_b_1()
            .border_color(theme.border)
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(payload.title.clone()),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .px_1()
                    .rounded_sm()
                    .border_1()
                    .border_color(theme.border)
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(payload.archive_name.clone()),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(payload.detail.clone()),
            );
        if payload.truncated {
            header = header.child(
                div()
                    .flex_shrink_0()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr(lang, "codeArchivePreviewTruncated")),
            );
        }
        if payload.binary {
            header = header.child(
                div()
                    .flex_shrink_0()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr(lang, "codeArchivePreviewBinary")),
            );
        }
        v_flex()
            .id("code-archive-window")
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(header)
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.))
                    .min_w(px(0.))
                    .w_full()
                    .child(Editor::new(&self.editor).readonly(true).w_full().h_full()),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .px_4()
                    .py_1()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(code_format_bytes(payload.bytes as u64)),
            )
    }
}
