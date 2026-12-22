//! 任务窗口富输入的窗口侧接线（ADR-194 / ADR-196）：`@` / `/` 面板、chip 插入、
//! 附件按钮、粘贴图片、资源管理器右键加入、点击 chip 打开文件、发送前展开。
//! 纯语义在 `composer_rich.rs`，这里只碰实体、焦点和绘制。

use gpui_kit::ClipboardEntry;
use gpui_kit::Focusable as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{InlineToken, InlineTokenContext, InputToken};

use super::composer::{effective_model_id, skill_label};
use super::composer_rich::*;
use super::file_index::{MAX_INDEXED_FILES, list_workspace_files};
use crate::*;

/// chip 的绘制：文件是文件图标，图片是图片图标，技能是星标；文件 / 图片
/// 可点击打开，悬停显示手型（ADR-217）。
///
/// 其余尺寸与选中态交给 `InputToken::new`，它拿到的是行高与可用宽度——chip
/// 永远占一行，长路径用省略号，不会把输入框挤宽。
pub(crate) fn composer_token_chip(context: &InlineTokenContext) -> InputToken {
    let id = context.token().id().as_ref();
    let icon = if id.starts_with("image:") {
        IconName::Image
    } else if id.starts_with("skill:") {
        IconName::Sparkles
    } else {
        IconName::FileText
    };
    composer_token_chip_cursor(InputToken::new(context).icon(icon), id)
}

/// 悬停光标：`gpui-base` 给 token 外层默认设的是箭头（token 当对象、不当
/// 文字）；可点开文件的 chip 要在自己的内层覆盖成手型，技能 chip 继续保持箭头。
pub(crate) fn composer_token_chip_cursor(chip: InputToken, id: &str) -> InputToken {
    if composer_token_opens_file(id) {
        chip.cursor_pointer()
    } else {
        chip
    }
}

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

    /// 面板开着时的键盘路径。返回 `true` 表示这个键已经被面板消费，调用方
    /// 负责 `stop_propagation`，输入框不会同时移动光标或换行。
    pub(crate) fn handle_composer_mention_key(
        &mut self,
        keystroke: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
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
        let modifiers = keystroke.modifiers;
        if modifiers.control || modifiers.alt || modifiers.platform {
            return false;
        }
        let key = keystroke.key.to_ascii_lowercase();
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

    /// 技能按钮：插入一枚 chip，而不是往正文里塞一行「使用技能 …」。展开成
    /// 那句话发生在发送时，模型收到的仍是源实现的内容。
    pub(crate) fn apply_composer_skill(
        &mut self,
        skill: Skill,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let _ = self.insert_composer_item(ComposerMentionItem::Skill(skill), None, window, cx);
    }

    /// 工具栏的加号：原生文件选择器，按扩展名分流成文件 chip 或图片 chip。
    pub(crate) fn attach_button(&self, weak: WeakEntity<Self>) -> AnyElement {
        let lang = self.lang;
        Button::new("composer-attach")
            .ghost()
            .compact()
            .icon(IconName::Plus)
            .tooltip(tr(lang, "composerAttach"))
            .on_click(move |_, window, cx| {
                // 原生 picker 不能在 on_click 的 App 借用期内阻塞：`IFileOpenDialog::Show`
                // 自己会泵 Windows 消息，跨进程轮询 / live 订阅趁着重入 `shell.update`
                // 会撞上还在借用的 `App`，直接 `RefCell already borrowed`（ADR-167 / ADR-306）。
                // 放到前台任务里，等事件分发把借用还回去后再开；owner 要趁窗口还活着先取好，
                // `Show` 拿到它才会把对话框做成主窗口的模态（ADR-173）。
                let owner = crate::dialogs::owner_hwnd(window);
                let window_handle = window.window_handle();
                let target = weak.clone();
                cx.spawn(async move |cx| {
                    let Some(picked) = crate::dialogs::pick_attachment(owner) else {
                        return;
                    };
                    let _ = window_handle.update(cx, |_, window, app| {
                        let _ = target.update(app, |this, cx| {
                            this.attach_composer_path(PathBuf::from(picked), window, cx);
                            cx.notify();
                        });
                    });
                })
                .detach();
            })
            .into_any_element()
    }

    /// 把一个真实路径变成 chip。工作区内的路径写相对形式，工作区外写绝对路径；
    /// 图片另存成 `Image` 载荷，发送时交给 `agent-rs` 变成 `image_url`。
    pub(crate) fn attach_composer_path(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let item = composer_file_item(self.composer_workspace_root().as_deref(), &path);
        let _ = self.insert_composer_item(item, None, window, cx);
    }

    /// 资源管理器文件右键「添加到当前对话框」：与 `@` 选中整文件走同一个
    /// `composer_file_item`，追加到草稿末尾并展开任务窗口（代码页里展开 AI 列）。
    pub(crate) fn add_code_file_to_composer(
        &mut self,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let absolute = self
            .code
            .root
            .clone()
            .map(|root| root.join(path))
            .unwrap_or_else(|| PathBuf::from(path));
        let item = composer_file_item(self.composer_workspace_root().as_deref(), &absolute);
        let current = self.composer_query.read(cx).value().to_string();
        let prefix = if current.is_empty() { "" } else { "\n\n" };
        let _ = self.append_composer_item(item, prefix, window, cx);
        if self.code.open {
            self.code.ai_open = true;
            self.code.notice = Some(tr(self.lang, "codeTabAddedToChat").to_string());
        } else {
            self.enter_task_workbench();
            self.workbench.console_pane_visible = true;
        }
        cx.notify();
    }

    /// 点击输入框里的文件 / 图片 chip：在编辑区打开它（工作区内同时定位到
    /// 资源管理器，工作区外仍走 ADR-181 的确认层）。技能 chip 没有文件可开。
    pub(crate) fn open_composer_token(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(token) = self.composer_refs.get(id).cloned() else {
            return;
        };
        let path = match token {
            ComposerToken::File { path, .. } | ComposerToken::Image { path, .. } => path,
            ComposerToken::Skill { .. } => return,
        };
        if !self.code.open {
            if self.workbench.right_panel.is_none() {
                self.workbench.right_panel = Some(WorkbenchPanel::Explorer);
            }
            if self.code.root.is_none() {
                self.open_default_workbench_dock(window, cx);
            }
        }
        let Some(root) = self.code.root.clone() else {
            return;
        };
        if let Some(relative) = code_rs::relative_from_absolute(&root, &path) {
            self.open_code_file(&relative, window, cx);
        } else {
            let absolute = code_rs::absolute_code_path(&path)
                .unwrap_or_else(|| path.to_string_lossy().replace('\\', "/"));
            self.request_open_outside_files(vec![absolute], window, cx);
        }
        cx.notify();
    }

    /// 粘贴拦截：截图存到应用数据目录，复制来的文件按原路径；文本仍然交给
    /// `Textarea` 的默认粘贴。返回 `true` 表示这一口粘贴已经被消费。
    pub(crate) fn composer_paste(
        &mut self,
        item: &ClipboardItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut handled = false;
        for entry in &item.entries {
            match entry {
                ClipboardEntry::Image(image) => {
                    let Some(dir) = attachments_dir() else {
                        self.composer_error =
                            Some(tr(self.lang, "composerImageSaveFailed").to_string());
                        continue;
                    };
                    let extension = pasted_image_extension(image.format);
                    match save_pasted_image_in(&dir, &image.bytes, extension) {
                        Ok(path) => {
                            self.attach_composer_path(path, window, cx);
                            self.composer_error = None;
                            handled = true;
                        }
                        Err(_) => {
                            self.composer_error =
                                Some(tr(self.lang, "composerImageSaveFailed").to_string());
                        }
                    }
                }
                ClipboardEntry::ExternalPaths(paths) => {
                    for path in &paths.0 {
                        if path.is_file() {
                            self.attach_composer_path(path.clone(), window, cx);
                            handled = true;
                        }
                    }
                }
                ClipboardEntry::String(_) => {}
            }
        }
        if handled {
            self.composer_query
                .update(cx, |state, cx| state.focus(window, cx));
            cx.notify();
        }
        handled
    }

    /// 面板一行 / 技能按钮 / 附件按钮共用的插入点。`trigger` 是 `@` / `/` 的
    /// 起始字节，`None` 表示插在光标（或选区）处。
    pub(crate) fn insert_composer_item(
        &mut self,
        item: ComposerMentionItem,
        trigger: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let text = item.token_text();
        let label = item.label();
        let (id, payload) = match &item {
            ComposerMentionItem::File { display, path, .. } if is_image_path(path) => (
                format!("image:{}", path.to_string_lossy()),
                ComposerToken::Image {
                    path: path.clone(),
                    display: display.clone(),
                },
            ),
            ComposerMentionItem::File {
                display,
                path,
                from,
                to,
                ..
            } => (
                format!("file:{display}#{from}-{to}"),
                ComposerToken::File {
                    display: display.clone(),
                    path: path.clone(),
                    from: *from,
                    to: *to,
                },
            ),
            ComposerMentionItem::Skill(skill) => (
                format!("skill:{}", skill.path),
                ComposerToken::Skill {
                    label: skill_label(skill),
                    description: skill.description.clone(),
                },
            ),
        };
        let token = InlineToken::new(id.clone(), text).with_label(label);
        let (mut selection, previous, after) = {
            let state = self.composer_query.read(cx);
            let text = state.value().to_string();
            let cursor = state.cursor();
            let range = trigger
                .map(|start| start..cursor)
                .unwrap_or_else(|| state.selected_range());
            let previous = text[..range.start.min(text.len())].chars().next_back();
            let after = text.get(range.end..).and_then(|tail| tail.chars().next());
            (range, previous, after)
        };
        let mut inserted = false;
        self.composer_query.update(cx, |state, cx| {
            if trigger.is_none()
                && selection.is_empty()
                && previous.is_some_and(|ch| !ch.is_whitespace())
            {
                state.set_selected_range(selection.start..selection.start, cx);
                state.insert(" ", window, cx);
                selection = selection.start + 1..selection.start + 1;
            }
            if let Err(error) = state.replace_range_with_token(selection, token, window, cx) {
                eprintln!("[composer-rich] token insert failed: {error}");
                return;
            }
            if after.is_none_or(|ch| !ch.is_whitespace()) {
                state.insert(" ", window, cx);
            }
            inserted = true;
        });
        if inserted {
            self.composer_refs.insert(id, payload);
            self.composer_query
                .update(cx, |state, cx| state.focus(window, cx));
            cx.notify();
        }
        inserted
    }

    /// 「添加到聊天」这类从别处追加的入口：先到末尾，再按同一套 chip 规则插入。
    pub(crate) fn append_composer_item(
        &mut self,
        item: ComposerMentionItem,
        prefix: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.append_composer_text(prefix, window, cx);
        self.insert_composer_item(item, None, window, cx)
    }

    /// 纯文本追加（技能添加对话框的「使用 Agent 创建」需求）也要保住已有 chip。
    pub(crate) fn append_composer_text(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if text.is_empty() {
            return;
        }
        self.composer_query.update(cx, |state, cx| {
            let end = state.value().len();
            state.set_selected_range(end..end, cx);
            state.insert(text, window, cx);
            state.focus(window, cx);
        });
    }

    pub(crate) fn composer_skill_count(&self, cx: &App) -> usize {
        composer_tokens(self.composer_query.read(cx))
            .filter(|span| span.token().id().starts_with("skill:"))
            .count()
    }

    pub(crate) fn composer_has_images(&self, cx: &App) -> bool {
        composer_tokens(self.composer_query.read(cx)).any(|span| {
            self.composer_refs
                .get(span.token().id().as_ref())
                .is_some_and(|token| matches!(token, ComposerToken::Image { .. }))
        })
    }

    pub(crate) fn composer_model_supports_images(&self) -> bool {
        effective_model_id(&self.data.models, self.composer_model.as_deref())
            .and_then(|id| self.data.models.iter().find(|model| model.model_id == id))
            .is_some_and(|model| model.supports_image_input)
    }

    pub(crate) fn composer_prompt(&self, cx: &App) -> (String, Vec<String>) {
        let state = self.composer_query.read(cx);
        compose_composer_prompt(
            state.value().as_ref(),
            &composer_spans(state),
            &self.composer_refs,
            self.lang,
        )
    }
}

pub(crate) fn composer_spans(state: &TextareaState) -> Vec<ComposerSpan> {
    state
        .tokens()
        .iter()
        .map(|span| ComposerSpan {
            range: span.range(),
            id: span.token().id().to_string(),
        })
        .collect()
}

fn composer_tokens(
    state: &TextareaState,
) -> impl Iterator<Item = &gpui_kit::base::input::InlineTokenSpan> {
    state.tokens().iter()
}

fn pasted_image_extension(format: ImageFormat) -> &'static str {
    match format {
        ImageFormat::Png => "png",
        ImageFormat::Jpeg => "jpg",
        ImageFormat::Webp => "webp",
        ImageFormat::Gif => "gif",
        ImageFormat::Svg => "svg",
        ImageFormat::Bmp => "bmp",
        ImageFormat::Tiff => "tiff",
        ImageFormat::Ico => "ico",
        ImageFormat::Pnm => "pnm",
    }
}
