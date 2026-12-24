//! The composer's `@` / `/` mention panel: trigger tracking, candidate loading,
//! keyboard navigation, and insertion. Split from `composer_rich_ui.rs` so the
//! rich-input wiring stays under the file-size rule.

use gpui_kit::Focusable as _;
use gpui_kit::assets::IconName;

use super::composer_rich::*;
use super::composer_rich_ui::composer_spans;
use super::file_index::{MAX_INDEXED_FILES, list_workspace_files};
use crate::*;

impl Shell {
    /// 输入框每次变化后同步两件事：删掉的 chip 从载荷表里剪掉；光标前的触发词
    /// 决定候选面板开不开。候选只在同一根目录里走一次盘，之后都是内存过滤。
    pub(crate) fn sync_composer_mention(&mut self, cx: &Context<Self>) {
        let (text, cursor, spans) = {
            let state = self.composer_query.read(cx);
            (
                state.value().to_string(),
                state.cursor(),
                composer_spans(state),
            )
        };
        self.composer_refs
            .retain(|id, _| spans.iter().any(|span| &span.id == id));
        let Some(trigger) = composer_trigger_at(&text, cursor) else {
            self.composer_mention = None;
            return;
        };
        // chip 里的 `@` / `/` 不是触发词；光标正好停在 chip 尾巴上也不算——
        // 否则刚插进去的 chip 会立刻把自己的面板重新弹开。
        if spans.iter().any(|span| {
            (span.range.start <= trigger.start && trigger.start < span.range.end)
                || span.range.end == cursor
        }) {
            self.composer_mention = None;
            return;
        }
        let items: Vec<ComposerMentionItem> = match trigger.kind {
            ComposerMentionKind::File => {
                let (path_query, range) = split_file_range(&trigger.query);
                let root = self.composer_workspace_root();
                if self.composer_mention_root != root {
                    self.composer_mention_root = root.clone();
                    self.composer_mention_files = root
                        .as_deref()
                        .map(|root| list_workspace_files(root, MAX_INDEXED_FILES))
                        .unwrap_or_default();
                }
                let (from, to) = range.unwrap_or((0, 0));
                let root = root.unwrap_or_default();
                filter_composer_files(
                    &self.composer_mention_files,
                    &path_query,
                    MENTION_ITEM_LIMIT,
                )
                .into_iter()
                .map(|display| ComposerMentionItem::File {
                    path: root.join(&display),
                    display,
                    from,
                    to,
                })
                .collect()
            }
            ComposerMentionKind::Skill => {
                filter_composer_skills(&self.data.skills, &trigger.query, MENTION_ITEM_LIMIT)
                    .into_iter()
                    .map(ComposerMentionItem::Skill)
                    .collect()
            }
        };
        let selected = self
            .composer_mention
            .as_ref()
            .filter(|mention| mention.start == trigger.start && mention.query == trigger.query)
            .map(|mention| mention.selected.min(items.len().saturating_sub(1)))
            .unwrap_or(0);
        self.composer_mention = Some(ComposerMention {
            kind: trigger.kind,
            start: trigger.start,
            query: trigger.query,
            items,
            selected,
        });
    }

    /// 光标所在会话的工作区根。没有工作区的孤儿会话回落到已打开的编程模式根。
    pub(crate) fn composer_workspace_root(&self) -> Option<PathBuf> {
        let workspace_id = self.workspace_scope.clone().or_else(|| {
            let session = self.selected_session.as_ref()?;
            self.data
                .sessions
                .iter()
                .find(|row| &row.session_id == session)
                .and_then(|row| row.workspace_id.clone())
        });
        let workspace = workspace_id.and_then(|id| {
            self.data
                .workspaces
                .iter()
                .find(|workspace| workspace.workspace_id == id)
        });
        if let Some(workspace) = workspace {
            let base = std::env::current_dir().ok()?;
            if let Ok(root) = code_rs::workspace_root(&workspace.root_path, &base) {
                return Some(root);
            }
        }
        self.code.root.clone()
    }

    /// `@` / `/` 面板：候选在上、输入框在下，行为与菜单一致——点一行或
    /// ↑↓ + Enter，Esc 收起。
    pub(crate) fn composer_mention_panel(
        &self,
        theme: &Theme,
        weak: WeakEntity<Self>,
    ) -> AnyElement {
        let lang = self.lang;
        let Some(mention) = self.composer_mention.as_ref() else {
            return div().into_any_element();
        };
        let title = match mention.kind {
            ComposerMentionKind::File => tr(lang, "composerMentionFiles"),
            ComposerMentionKind::Skill => tr(lang, "composerMentionSkills"),
        };
        let mut panel = v_flex()
            .id("composer-mention")
            .w_full()
            .max_h(px(232.))
            .overflow_y_scroll()
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .p_1()
            .gap_1()
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .px_2()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(title.to_string()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(tr(lang, "composerMentionHint").to_string()),
                    ),
            );
        if mention.items.is_empty() {
            let reason = if mention.kind == ComposerMentionKind::File
                && self.composer_workspace_root().is_none()
            {
                tr(lang, "composerMentionNoWorkspace")
            } else {
                tr(lang, "composerMentionEmpty")
            };
            return panel
                .child(
                    div()
                        .px_2()
                        .py_2()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(reason.to_string()),
                )
                .into_any_element();
        }
        for (index, item) in mention.items.iter().enumerate() {
            let selected = index == mention.selected;
            let target = weak.clone();
            let id = format!("composer-mention-{}", item.key());
            let icon = match item {
                ComposerMentionItem::File { path, .. } if is_image_path(path) => IconName::Image,
                ComposerMentionItem::File { .. } => IconName::FileText,
                ComposerMentionItem::Skill(_) => IconName::Sparkles,
            };
            let detail = item.detail();
            let mut row = h_flex()
                .id(id)
                .w_full()
                .items_center()
                .gap_2()
                .px_2()
                .py_1p5()
                .rounded_md()
                .child(Icon::new(icon).size_4().text_color(theme.muted_foreground))
                .child(
                    v_flex()
                        .min_w(px(0.))
                        .flex_1()
                        .child(
                            div()
                                .text_sm()
                                .min_w(px(0.))
                                .text_ellipsis()
                                .child(item.label()),
                        )
                        .when(!detail.is_empty(), |this| {
                            this.child(
                                div()
                                    .text_xs()
                                    .min_w(px(0.))
                                    .text_ellipsis()
                                    .text_color(theme.muted_foreground)
                                    .child(detail),
                            )
                        }),
                );
            if selected {
                row = row.bg(theme.accent);
            }
            panel = panel.child(row.click(theme, move |_, window, cx| {
                let _ = target.update(cx, |this, cx| {
                    this.pick_composer_mention(index, window, cx);
                    cx.notify();
                });
            }));
        }
        panel.into_any_element()
    }

    /// 输入区的键盘路径：Ctrl/Cmd+Enter 提交（源 `onQueryKeyDown`），候选面板
    /// 开着时再处理 Esc / ↑↓ / Enter / Tab。返回 `true` 表示调用方要
    /// `stop_propagation`，输入框不会同时移动光标或换行。
    pub(crate) fn handle_composer_key(
        &mut self,
        keystroke: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let modifiers = keystroke.modifiers;
        let key = keystroke.key.to_ascii_lowercase();
        if (modifiers.control || modifiers.platform)
            && !modifiers.alt
            && !modifiers.shift
            && key == "enter"
        {
            if !self
                .composer_query
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
            {
                return false;
            }
            self.send_composer(window, cx);
            return true;
        }
        let Some(mention) = self.composer_mention.as_mut() else {
            return false;
        };
        if !self
            .composer_query
            .read(cx)
            .focus_handle(cx)
            .is_focused(window)
        {
            return false;
        }
        if modifiers.control || modifiers.alt || modifiers.platform {
            return false;
        }
        match key.as_str() {
            "escape" => {
                self.composer_mention = None;
                true
            }
            "up" | "down" => {
                if mention.items.is_empty() {
                    return false;
                }
                let last = mention.items.len() - 1;
                mention.selected = if key == "up" {
                    if mention.selected == 0 {
                        last
                    } else {
                        mention.selected - 1
                    }
                } else if mention.selected >= last {
                    0
                } else {
                    mention.selected + 1
                };
                true
            }
            "enter" if !modifiers.shift => {
                if mention.items.is_empty() {
                    return false;
                }
                let index = mention.selected;
                self.pick_composer_mention(index, window, cx);
                true
            }
            "tab" => {
                if mention.items.is_empty() {
                    return false;
                }
                let index = mention.selected;
                self.pick_composer_mention(index, window, cx);
                true
            }
            _ => false,
        }
    }

    fn pick_composer_mention(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mention) = self.composer_mention.as_ref() else {
            return;
        };
        let Some(item) = mention.items.get(index).cloned() else {
            return;
        };
        let start = mention.start;
        self.composer_mention = None;
        let _ = self.insert_composer_item(item, Some(start), window, cx);
    }
}
