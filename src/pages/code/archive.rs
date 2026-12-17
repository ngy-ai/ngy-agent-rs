//! 归档页签：`archive-rs` 确认过字节的 Chromium pak / Electron asar。
//!
//! pak 的索引里只有数字资源 ID，列表就显示 ID；asar 保留完整路径与层级。
//! 行用 `uniform_list` 只画可见的一段（asar 常有 2 万多个节点），筛选框按
//! 路径、十进制 ID 与十六进制 ID 过滤。选中一条后按偏移读最多 256 KB：
//! 能当 UTF-8 读的进只读编辑器，二进制的只画前 8 KB 十六进制。

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable as _;
use gpui_kit::{ScrollStrategy, UniformListScrollHandle, uniform_list};

use super::archive_rows::code_archive_row;
use crate::*;

pub(crate) use super::archive_rows::code_archive_hex_dump;

const ARCHIVE_PREVIEW_BYTES: usize = 256 * 1024;
const ARCHIVE_HEX_BYTES: usize = 8 * 1024;
const ARCHIVE_PREVIEW_HEIGHT: f32 = 220.;
const ARCHIVE_PREVIEW_MIN_HEIGHT: f32 = 96.;
const ARCHIVE_LIST_MIN_HEIGHT: f32 = 96.;

/// 拖动归档页签上下两栏之间分隔线时的拖拽载荷（`ResizeHandle::on_drag`
/// 要一个 `T: Clone`），同时也是它生成的拖拽预览实体（`Render` 什么都不画）。
#[derive(Clone)]
pub(crate) struct CodeArchiveDrag;

impl Render for CodeArchiveDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// 预览高度夹在「预览至少 96」与「列表至少 96」之间；可用高度不足时先保
/// 预览下限，避免 `clamp` 的下限高于上限。
pub(crate) fn clamp_code_archive_preview_height(height: f32, area_height: f32) -> f32 {
    let floor = ARCHIVE_PREVIEW_MIN_HEIGHT;
    let ceiling = (area_height - ARCHIVE_LIST_MIN_HEIGHT).max(floor);
    height.clamp(floor, ceiling)
}

/// 一个归档页签的全部状态。`listing` 与 `rows` 用 `Rc` 是因为列表闭包是
/// `'static`：每帧只克隆两个指针，不克隆两万多条索引。
pub(crate) struct CodeArchiveTab {
    pub(crate) listing: Rc<archive_rs::ArchiveListing>,
    pub(crate) rows: Rc<Vec<usize>>,
    pub(crate) filter: Entity<InputState>,
    pub(crate) scroll: UniformListScrollHandle,
    pub(crate) selected: Option<usize>,
    pub(crate) preview: Option<CodeArchivePreview>,
    pub(crate) preview_height: f32,
    pub(crate) _filter_subscription: Subscription,
}

pub(crate) enum CodeArchivePreview {
    Editor {
        editor: Entity<EditorState>,
        binary: bool,
        truncated: bool,
        bytes: usize,
    },
    Note(String),
    Error(String),
}

impl Shell {
    pub(crate) fn new_code_archive_tab(
        &mut self,
        listing: archive_rs::ArchiveListing,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> CodeArchiveTab {
        let lang = self.lang;
        let filter = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(lang, "codeArchiveFilter"))
        });
        let subscription = cx.subscribe(&filter, move |this, emitter, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.refilter_code_archive(&emitter, cx);
            }
        });
        let rows = Rc::new(listing.filter(""));
        CodeArchiveTab {
            listing: Rc::new(listing),
            rows,
            filter,
            scroll: UniformListScrollHandle::new(),
            selected: None,
            preview: None,
            preview_height: ARCHIVE_PREVIEW_HEIGHT,
            _filter_subscription: subscription,
        }
    }

    pub(crate) fn push_code_archive_tab(
        &mut self,
        path: &str,
        listing: archive_rs::ArchiveListing,
        size: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = self.new_code_archive_tab(listing, window, cx);
        self.code.tabs.push(CodeTab {
            path: path.to_string(),
            saved: String::new(),
            content: CodeTabContent::Archive(Box::new(view)),
            size,
            read_only: false,
            pinned: false,
        });
        self.code.active_tab = Some(path.to_string());
        self.code.file_error = None;
        self.code.notice = None;
        self.reveal_active_code_tab();
        self.sync_code_media_for_active_tab(cx);
        cx.notify();
    }

    /// 筛选框变了：只重算那一个归档页签的可见行，并把列表滚回顶部。
    pub(crate) fn refilter_code_archive(
        &mut self,
        emitter: &Entity<InputState>,
        cx: &mut Context<Self>,
    ) {
        let query = emitter.read(cx).value().to_string();
        for tab in &mut self.code.tabs {
            let CodeTabContent::Archive(view) = &mut tab.content else {
                continue;
            };
            if &view.filter != emitter {
                continue;
            }
            view.rows = Rc::new(view.listing.filter(&query));
            if !view.rows.is_empty() {
                view.scroll.scroll_to_item(0, ScrollStrategy::Top);
            }
            break;
        }
        cx.notify();
    }

    /// 选中一行：目录 / 链接只给一句说明；文件按偏移读一段预览。读取失败
    /// 留在预览区里显示，不把整个页签变成错误页。
    pub(crate) fn select_code_archive_entry(
        &mut self,
        path: &str,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((listing, entry)) = self
            .code
            .tabs
            .iter()
            .find(|tab| tab.path == path)
            .and_then(|tab| match &tab.content {
                CodeTabContent::Archive(view) => view
                    .listing
                    .entries
                    .get(index)
                    .cloned()
                    .map(|entry| (view.listing.clone(), entry)),
                _ => None,
            })
        else {
            return;
        };
        let lang = self.lang;
        let preview = match entry.kind {
            archive_rs::ArchiveEntryKind::Directory => {
                CodeArchivePreview::Note(tr(lang, "codeArchiveDirectory").to_string())
            }
            archive_rs::ArchiveEntryKind::Link => CodeArchivePreview::Note(format!(
                "{} \u{2192} {}",
                tr(lang, "codeArchiveLink"),
                entry.link.clone().unwrap_or_default()
            )),
            archive_rs::ArchiveEntryKind::File => {
                let Some(absolute) = self.code_media_abs_path(path) else {
                    return;
                };
                match archive_rs::read_entry(&absolute, &listing, index, ARCHIVE_PREVIEW_BYTES) {
                    Ok(read) => {
                        let binary = read.bytes.contains(&0)
                            || std::str::from_utf8(&read.bytes).is_err();
                        let text = if binary {
                            code_archive_hex_dump(&read.bytes[..read.bytes.len().min(ARCHIVE_HEX_BYTES)])
                        } else {
                            String::from_utf8_lossy(&read.bytes).into_owned()
                        };
                        let language = if binary {
                            "plaintext"
                        } else {
                            code_grammar_for_path(&entry.path)
                        };
                        let editor = cx.new(|cx| {
                            let state = EditorState::new(window, cx)
                                .folding(true)
                                .default_value(text.clone());
                            if language != "plaintext" {
                                state.language(language)
                            } else {
                                state
                            }
                        });
                        CodeArchivePreview::Editor {
                            editor,
                            binary,
                            truncated: read.truncated,
                            bytes: read.bytes.len(),
                        }
                    }
                    Err(error) => CodeArchivePreview::Error(format!(
                        "{}: {error}",
                        tr(lang, "codeArchiveReadFailed")
                    )),
                }
            }
        };
        for tab in &mut self.code.tabs {
            if tab.path != path {
                continue;
            }
            if let CodeTabContent::Archive(view) = &mut tab.content {
                view.selected = Some(index);
                view.preview = Some(preview);
            }
            break;
        }
        cx.notify();
    }

    pub(crate) fn clear_code_archive_preview(
        &mut self,
        path: &str,
        cx: &mut Context<Self>,
    ) {
        for tab in &mut self.code.tabs {
            if tab.path != path {
                continue;
            }
            if let CodeTabContent::Archive(view) = &mut tab.content {
                view.selected = None;
                view.preview = None;
            }
            break;
        }
        cx.notify();
    }

    pub(crate) fn code_archive_view(
        &self,
        cx: &mut Context<Self>,
        theme: &Theme,
        tab: &CodeTab,
        view: &CodeArchiveTab,
    ) -> AnyElement {
        let lang = self.lang;
        let listing = view.listing.clone();
        let pak = listing.format == archive_rs::ArchiveFormat::Pak;

        let mut facts = h_flex().w_full().gap_6().items_start().flex_wrap();
        facts = facts
            .child(fact(
                theme,
                tr(lang, "codeArchiveFactFormat"),
                match listing.version {
                    Some(version) => format!(
                        "{} v{version}",
                        tr(
                            lang,
                            if pak {
                                "codeArchiveKindPak"
                            } else {
                                "codeArchiveKindAsar"
                            }
                        )
                    ),
                    None => tr(lang, "codeArchiveKindAsar").to_string(),
                },
            ))
            .child(fact(
                theme,
                tr(lang, "codeArchiveFactEntries"),
                if pak {
                    format!(
                        "{} \u{00b7} {} {} \u{00b7} {} {}",
                        listing.files,
                        listing.aliases,
                        tr(lang, "codeArchiveFactAliases"),
                        listing.compressed,
                        tr(lang, "codeArchiveStorageGzip")
                    )
                } else {
                    format!(
                        "{} {} \u{00b7} {} {} \u{00b7} {} {}",
                        listing.files,
                        tr(lang, "codeArchiveFactFiles"),
                        listing.dirs,
                        tr(lang, "codeArchiveFactDirs"),
                        listing.unpacked,
                        tr(lang, "codeArchiveFactUnpacked")
                    )
                },
            ))
            .child(fact(
                theme,
                tr(lang, "codeArchiveFactData"),
                code_format_bytes(listing.data_offset),
            ))
            .child(fact(
                theme,
                tr(lang, "codeArchiveFactSize"),
                code_format_bytes(listing.file_size),
            ));

        let mut panel = v_flex()
            .flex_1()
            .min_h(px(0.))
            .min_w(px(0.))
            .w_full()
            .child(
                v_flex()
                    .flex_shrink_0()
                    .w_full()
                    .gap_2()
                    .p_3()
                    .border_b_1()
                    .border_color(theme.border)
                    .child(facts)
                    .when(pak, |el| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(tr(lang, "codeArchivePakNote")),
                        )
                    }),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .px_2()
                    .py_1()
                    .child(Input::new(&view.filter).w_full()),
            )
            .child(self.code_archive_columns(theme, lang, pak));

        let list_area = if view.rows.is_empty() {
            v_flex()
                // 弹性基准取列表下限：空间不足时冻结在 96，亏空由可收缩的
                // 预览让出，而不是让列表先被压到 0 再把预览挤出版面。
                .flex_grow(1.)
                .flex_shrink(1.)
                .flex_basis(px(ARCHIVE_LIST_MIN_HEIGHT))
                .min_h(px(ARCHIVE_LIST_MIN_HEIGHT))
                .w_full()
                .items_center()
                .justify_center()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(tr(lang, "codeArchiveNoMatch"))
                .into_any_element()
        } else {
            let rows = view.rows.clone();
            let listing = listing.clone();
            let selected = view.selected;
            let weak = cx.weak_entity();
            let row_path = tab.path.clone();
            let row_theme = (*theme).clone();
            let row_lang = lang;
            let row_prefix = tab.path.clone();
            let list = uniform_list(
                SharedString::from(format!("code-archive-list-{}", tab.path)),
                rows.len(),
                move |range, _, _| {
                    range
                        .map(|row_index| {
                            let entry_index = rows[row_index];
                            code_archive_row(
                                &row_theme,
                                row_lang,
                                &listing,
                                selected,
                                entry_index,
                                &row_prefix,
                                weak.clone(),
                                row_path.clone(),
                            )
                        })
                        .collect::<Vec<_>>()
                },
            )
            .size_full()
            .track_scroll(&view.scroll);
            div()
                .relative()
                .flex_grow(1.)
                .flex_shrink(1.)
                .flex_basis(px(ARCHIVE_LIST_MIN_HEIGHT))
                .min_h(px(ARCHIVE_LIST_MIN_HEIGHT))
                .w_full()
                .child(list)
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .right_0()
                        .bottom_0()
                        .w(Scrollbar::width())
                        .child(
                            Scrollbar::vertical(&view.scroll).mode(ScrollbarMode::Always),
                        ),
                )
                .into_any_element()
        };

        // 列表与预览包在同一个弹性列里：拖动分隔线时 `event.bounds` 就是这
        // 一列的实际高度，预览高度按它的下缘减指针位置算，列表由弹性吸收。
        let mut split = v_flex()
            .flex_1()
            .min_h(px(0.))
            .w_full()
            .child(list_area);
        if view.preview.is_some() {
            split = split.child(self.code_archive_preview_pane(cx, theme, tab, view));
        }
        let drag_target = cx.weak_entity();
        let drag_path = tab.path.clone();
        split = split.on_drag_move::<CodeArchiveDrag>(move |event, window, cx| {
            let height = clamp_code_archive_preview_height(
                (event.bounds.bottom() - event.event.position.y).as_f32(),
                event.bounds.size.height.as_f32(),
            );
            let target = drag_target.clone();
            let path = drag_path.clone();
            let _ = target.update(cx, |this, cx| {
                let Some(tab) = this.code.tabs.iter_mut().find(|tab| tab.path == path) else {
                    return;
                };
                let CodeTabContent::Archive(view) = &mut tab.content else {
                    return;
                };
                if (view.preview_height - height).abs() > 0.5 {
                    view.preview_height = height;
                    cx.notify();
                }
            });
            window.refresh();
        });
        panel = panel.child(split);
        panel.into_any_element()
    }

    fn code_archive_columns(&self, theme: &Theme, lang: Lang, pak: bool) -> AnyElement {
        let caption = |text: &'static str| {
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(text)
        };
        h_flex()
            .flex_shrink_0()
            .h(px(24.))
            .w_full()
            .gap_2()
            .pl_2()
            .pr_3()
            .border_b_1()
            .border_color(theme.border)
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .child(caption(tr(
                        lang,
                        if pak {
                            "codeArchiveColumnId"
                        } else {
                            "codeArchiveColumnPath"
                        },
                    ))),
            )
            .child(
                div()
                    .w(px(72.))
                    .flex_shrink_0()
                    .text_right()
                    .child(caption(tr(lang, "codeArchiveColumnSize"))),
            )
            .child(
                div()
                    .w(px(64.))
                    .flex_shrink_0()
                    .child(caption(tr(
                        lang,
                        if pak {
                            "codeArchiveColumnStorage"
                        } else {
                            "codeArchiveColumnState"
                        },
                    ))),
            )
            .when(pak, |el| {
                el.child(
                    div()
                        .w(px(84.))
                        .flex_shrink_0()
                        .text_right()
                        .child(caption(tr(lang, "codeArchiveColumnOffset"))),
                )
            })
            .into_any_element()
    }

    fn code_archive_preview_pane(
        &self,
        cx: &mut Context<Self>,
        theme: &Theme,
        tab: &CodeTab,
        view: &CodeArchiveTab,
    ) -> AnyElement {
        let lang = self.lang;
        let Some(entry) = view.selected.and_then(|index| view.listing.entries.get(index)) else {
            return div().into_any_element();
        };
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
            _ => storage.clone(),
        };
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
