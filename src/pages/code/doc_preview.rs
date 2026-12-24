//! 文件编辑区的文档预览：Markdown 用窗口自己的 Markdown 渲染器，HTML 用
//! 内嵌的 WebView2 子窗口（ADR-147）。
//!
//! 源页面的 HTML 预览是沙箱 iframe，Markdown 走 `MarkdownView`；GPUI 没有
//! HTML 引擎，Windows 上的等价物是系统自带的 Edge WebView2 运行时（经
//! `lb-wry`）。WebView2 是挂在 GPUI 窗口下的原生子窗口：元素在 `prepaint`
//! 里按自己的布局框摆放子窗口、`paint` 里把子窗口外部的点击焦点还给宿主，
//! 切回源码 / 别的页签 / 离开代码上下文时由窗口显式隐藏，否则它会浮在
//! GPUI 画出的别的页面内容之上。预览正文经 `ngypreview` 自定义协议整份返回，
//! 不经过 WebView2 `NavigateToString` 的 2 MB 限制（ADR-198）。

use std::sync::{Arc, Mutex};

use gpui_kit::{Window, div};
use wry::WebViewBuilder;

use super::live_preview::live_preview_protocol_response;
use crate::*;

pub(crate) use super::preview_protocol::*;

mod webview;
pub(crate) use webview::*;

impl Shell {
    /// 当前页签是否正在以文档预览方式阅读；是则返回预览种类。
    fn active_code_preview_kind(&self, tab: &CodeTab) -> Option<CodePreviewKind> {
        if !matches!(tab.content, CodeTabContent::Text { .. }) {
            return None;
        }
        let kind = tab.open_mode.preview_kind()?;
        (self.code_path_preview_kind(&tab.path) == Some(kind)).then_some(kind)
    }

    /// HTML 预览此时是否真的显示在屏幕上（编辑区在整页模式或停靠文件列里
    /// 画出来了，且活动页签正是那个 HTML 页签的预览）。窗口 `render` 用它
    /// 决定要不要把原生子窗口藏起来（ADR-147）。
    pub(crate) fn code_html_preview_shown(&self) -> bool {
        let Some(tab) = self.active_tab_ref() else {
            return false;
        };
        if self.active_code_preview_kind(tab) != Some(CodePreviewKind::Html) {
            return false;
        }
        // 任何挂在窗口根上的模态层 / 全屏覆盖层开着时，原生子窗口都会盖住
        // 它们，弹层期间先让位（ADR-156）。
        if self.window_modal_open() {
            return false;
        }
        if self.code.open {
            return true;
        }
        workbench_file_column_visible(
            self.workbench.management_view,
            self.workbench.right_panel,
            self.workbench.dock_note.as_deref(),
            true,
            self.workbench.file_pane_visible,
        )
    }

    /// 是否有窗口根上的模态层 / 全屏覆盖层正开着。HTML 预览是压在 GPUI 画布
    /// 之上的原生 WebView2 子窗口，这些层画在画布上会被它盖住（ADR-156）。
    pub(crate) fn window_modal_open(&self) -> bool {
        self.code.prompt.is_some()
            || self.code.delete_pending.is_some()
            || self.code.leave_action.is_some()
            || self.code.pending_close.is_some()
            || self.code.outside_prompt.is_some()
            || self.provider_form_open
            || self.provider_delete_pending.is_some()
            || self.provider_view.is_some()
            || self.deny_form_open
            || self.deny_delete_pending.is_some()
            || self.permission_form_open
            || self.permission_delete_pending.is_some()
            || self.model_form_open
            || self.model_delete_pending.is_some()
            || self.model_view.is_some()
            || self.mcp_form_open
            || self.mcp_delete_pending.is_some()
            || self.mcp_view.is_some()
            || self.mcp_probe.is_some()
            || self.agent_form_open
            || self.agent_item_detail.is_some()
            || self.agent_delete_pending.is_some()
            || self.agent_view.is_some()
            || self.workspace_form_open
            || self.workspace_delete_pending.is_some()
            || self.workspace_view.is_some()
            || self.workspace_menu.rename_workspace.is_some()
            || self.workspace_menu.root_view.is_some()
            || self.session_menu.rename_session.is_some()
            || self.session_menu.delete_pending.is_some()
            || self.task_batch_delete_pending
            || self.memory_form_open
            || self.memory_delete_pending.is_some()
            || self.confirm_memory_batch
            || self.memory_config_open
            || self.open_memory.is_some()
            || self.skill_add_open
            || self.skill_delete_pending.is_some()
            || self.skill_view.is_some()
            || self.task_delete_pending.is_some()
            || self.event_fullscreen.is_some()
            || self.event_clean.is_some()
            || self.task_pane.result_fullscreen
            || self.task_pane.panel_fullscreen
            || self.schedule_form_open
            || self.schedule_delete_pending.is_some()
            || self.schedule_view.is_some()
            || self.file_editor_form.is_some()
            || self.tool_detail.is_some()
            || self.tool_test.confirm.is_some()
            || self.update_notes.is_some()
            || self.code.open_with_menu_open
            || self.code.open_with_palette_open
    }

    pub(crate) fn hide_code_html_preview(&self) {
        if let Some(preview) = &self.code.html_preview {
            preview.hide();
        }
        self.hide_inactive_code_web_views();
    }

    /// 按当前编辑器缓冲区里的 HTML 建 WebView2（异步，免得同步创建里套的
    /// 消息泵重入窗口过程）；建好后窗体重绘，HTML 预览区域从占位切到实窗。
    pub(crate) fn ensure_code_html_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_code_live_preview_html_suffixes();
        if self.code.html_preview.is_some() || self.code.html_preview_loading {
            return;
        }
        let Some(parent) = preview_parent_window(window) else {
            eprintln!("[code] html preview unavailable: no Win32 window handle");
            self.code.html_preview_error = Some(tr(self.lang, "codeFileOpenFailed").to_string());
            return;
        };
        let Some(path) = self.code.active_tab.clone() else {
            return;
        };
        if self.code_path_preview_kind(&path) != Some(CodePreviewKind::Html) {
            return;
        }
        let html = self
            .code
            .tabs
            .iter()
            .find(|tab| tab.key == path)
            .and_then(|tab| match &tab.content {
                CodeTabContent::Text { editor } => Some(editor.read(cx).value().to_string()),
                _ => None,
            });
        let Some(html) = html else {
            return;
        };
        let live = self
            .active_tab_ref()
            .is_some_and(|tab| tab.open_mode == CodeOpenMode::LivePreview);
        let saved = self
            .code
            .tabs
            .iter()
            .find(|tab| tab.key == path)
            .map(|tab| tab.saved.clone())
            .unwrap_or_default();
        let initial_live_revision = if live {
            if code_tab_dirty(&html, &saved) {
                self.code.live_preview_shared.set_buffer(&path, &html);
            } else {
                self.code.live_preview_shared.remove_buffer(&path);
            }
            self.code.live_preview_shared.revision()
        } else {
            0
        };
        let initial_live_url = live.then(|| code_rs::live_preview_url(&path));
        let initial_url = match &initial_live_url {
            Some(url) => live_preview_reload_url(url, 0),
            None => preview_document_url(0),
        };
        self.code.html_preview_loading = true;
        self.code.html_preview_error = None;
        self.code.html_preview_generation += 1;
        let generation = self.code.html_preview_generation;
        let document = Arc::new(Mutex::new(html));
        let protocol_document = document.clone();
        let live_state = self.code.live_preview_shared.clone();
        // `gpui_kit::open_window` 把应用视图包在 `base::Root` 里，窗口根视图类型
        // 是 `Root` 而不是 `Shell`，`downcast::<Shell>()` 永远找不到它（ADR-153）。
        // 直接记下当前窗口的 gpui 句柄，IPC 回来时只在这扇窗里取 `Window`，再经
        // `this` 更新对应的 `Shell`。
        let window_handle = window.window_handle();
        let (tx, rx) = flume::unbounded::<String>();
        let ipc_tx = tx.clone();
        drop(tx);
        let builder = WebViewBuilder::new()
            .with_visible(false)
            .with_background_color((255, 255, 255, 255))
            .with_url(initial_url)
            .with_initialization_script(PREVIEW_BRIDGE_SCRIPT)
            .with_ipc_handler(move |request| {
                let _ = ipc_tx.send(request.body().clone());
            })
            .with_navigation_handler(|url| preview_navigation_allowed(&url))
            .with_custom_protocol(PREVIEW_PROTOCOL.into(), move |_, request| {
                let document = protocol_document
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                preview_protocol_response(request.uri().path(), document.as_str())
            })
            .with_custom_protocol(code_rs::LIVE_PREVIEW_PROTOCOL.into(), move |_, request| {
                live_preview_protocol_response(&live_state, request.uri().path())
            });
        eprintln!("[code] html preview create {path}");
        cx.spawn(async move |this, cx| {
            let built = builder.build_as_child_async(&parent).await;
            let preview = match built {
                Ok(webview) => {
                    CodeHtmlPreview::new(webview, document, initial_live_url, initial_live_revision)
                }
                Err(error) => {
                    let message = error.to_string();
                    eprintln!("[code] html preview failed: {message}");
                    if let Some(shell) = this.upgrade() {
                        shell.update(cx, |this, cx| {
                            if this.code.html_preview_generation != generation {
                                return;
                            }
                            this.code.html_preview_loading = false;
                            this.code.html_preview_error = Some(message);
                            cx.notify();
                        });
                    }
                    return;
                }
            };
            let mut preview = Some(preview);
            let mut alive = true;
            if let Some(shell) = this.upgrade() {
                shell.update(cx, |this, cx| {
                    if this.code.html_preview_generation != generation {
                        alive = false;
                        return;
                    }
                    this.code.html_preview_loading = false;
                    this.code.html_preview_error = None;
                    this.code.html_preview = preview.take();
                    eprintln!("[code] html preview ready");
                    cx.notify();
                });
            } else {
                return;
            }
            if !alive {
                return;
            }
            while let Ok(body) = rx.recv_async().await {
                let request = if let Some(href) = live_preview_navigate_href(&body) {
                    Some((true, href))
                } else {
                    preview_navigate_href(&body).map(|href| (false, href))
                };
                let Some((live, href)) = request else {
                    continue;
                };
                let Some(shell) = this.upgrade() else {
                    break;
                };
                let _ = window_handle.update(cx, |_, window, app| {
                    shell.update(app, |this, cx| {
                        if this.code.html_preview_generation != generation {
                            return;
                        }
                        if live {
                            this.navigate_code_live_preview(&href, window, cx);
                        } else {
                            this.navigate_code_preview(&href, window, cx);
                        }
                    });
                });
            }
        })
        .detach();
    }

    /// 解析预览里点到的链接：网页地址在文件编辑区开网页页签；其余外链
    /// （如 `mailto:`）交给系统默认程序；相对链接按被预览文件所在目录解析
    /// 成工作区路径；指到工作区外的先过确认层。
    pub(crate) fn code_preview_link_target(
        &mut self,
        href: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let from = self.active_tab_ref()?.path.clone();
        if let Some(url) = code_web_url_from_href(href) {
            self.open_code_web_tab(&url, window, cx);
            return None;
        }
        if is_external_code_href(href) {
            if let Err(error) = code_rs::open_url_in_default_app(href) {
                eprintln!("[code] preview link {href} refused: {}", error.detail);
            }
            return None;
        }
        let target = resolve_code_preview_path(&from, href)?;
        if target == from {
            return None;
        }
        // 预览里的链接指到工作区外（ADR-181）：和拖入一样先过确认层，不直接读。
        if code_path_is_outside(&target) {
            eprintln!("[code] preview link {from} -> outside {target}");
            self.request_open_outside_files(vec![target], window, cx);
            return None;
        }
        eprintln!("[code] preview link {from} -> {target}");
        Some(target)
    }

    /// 受限 HTML 预览里的链接点击：把目标文件按默认预览方式打开（源
    /// `CodeEditorPane.jsx` 的 `navigatePreview`）。实时预览的链接走
    /// `live_preview.rs::navigate_code_live_preview`。
    pub(crate) fn navigate_code_preview(
        &mut self,
        href: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(target) = self.code_preview_link_target(href, window, cx) else {
            return;
        };
        let target_mode = code_default_preview_mode(&target);
        self.open_code_file(&target, window, cx);
        if let Some(mode) = target_mode {
            self.set_code_open_mode(&target, mode, window, cx);
        }
    }

    /// 把缓冲区里的 HTML 写到临时文件交给系统浏览器（源
    /// `openHtmlPreviewTab`：同一份文档在浏览器自己的标签页里读）。
    pub(crate) fn open_code_html_preview_tab(&mut self, path: &str, cx: &mut Context<Self>) {
        let html = self
            .code
            .tabs
            .iter()
            .find(|tab| tab.key == path)
            .and_then(|tab| match &tab.content {
                CodeTabContent::Text { editor } => Some(editor.read(cx).value().to_string()),
                _ => None,
            });
        let Some(html) = html else {
            return;
        };
        match code_rs::open_html_preview_in_default_app(&html) {
            Ok(()) => {
                eprintln!("[code] html preview opened in browser {path}");
                self.code.file_error = None;
            }
            Err(error) => {
                eprintln!(
                    "[code] html preview open in browser {path} failed: {}",
                    error.detail
                );
                self.code.file_error = Some(error.detail);
            }
        }
        cx.notify();
    }

    /// 活动页签若是按预览读的 Markdown / HTML，就返回编辑区主体的元素；
    /// 否则返回 `None`，由编辑区照常画 `Editor`（编辑器实体一直留着，切回
    /// 源码时撤销栈还在，源里同样是隐藏而不是卸载）。
    pub(crate) fn code_doc_preview_body(
        &self,
        cx: &mut Context<Self>,
        theme: &Theme,
        tab: &CodeTab,
    ) -> Option<AnyElement> {
        let kind = self.active_code_preview_kind(tab)?;
        let CodeTabContent::Text { editor } = &tab.content else {
            return None;
        };
        let text = editor.read(cx).value().to_string();
        let body = match kind {
            CodePreviewKind::Markdown => v_flex()
                .id("code-markdown-preview")
                .flex_1()
                .min_h(px(0.))
                .min_w(px(0.))
                .w_full()
                .overflow_y_scroll()
                .p_3()
                .child(code_markdown_preview(cx.weak_entity(), &text))
                .into_any_element(),
            CodePreviewKind::Html => {
                if tab.open_mode == CodeOpenMode::LivePreview {
                    self.code_live_preview_body(theme, tab, &text)
                } else {
                    self.code_html_preview_body(theme, &text)
                }
            }
        };
        Some(body)
    }

    fn code_html_preview_body(&self, theme: &Theme, html: &str) -> AnyElement {
        let lang = self.lang;
        // 模态层开着时不能画原生元素：`CodeHtmlPreviewElement::prepaint` 每帧
        // 都会 `show_at` 把它重新显示出来，单靠 `render` 开头隐藏会被这一帧
        // 抵消。留一个同尺寸的空盒子，等弹层关掉下一帧再挂回子窗口（ADR-156）。
        if !self.code_html_preview_shown() {
            return v_flex()
                .id("code-html-preview")
                .flex_1()
                .min_h(px(0.))
                .min_w(px(0.))
                .w_full()
                .into_any_element();
        }
        if let Some(preview) = &self.code.html_preview {
            preview.load(html);
            return v_flex()
                .id("code-html-preview")
                .flex_1()
                .min_h(px(0.))
                .min_w(px(0.))
                .w_full()
                // 工作台停靠态的文件列左缘挂着 5px 宽的拖动手柄（resize_handle
                // inside Leading）。WebView2 是原生子窗口、永远盖在 GPUI 之上，
                // 预览让开这条带子，手柄才收得到鼠标、分隔线才拖得动（ADR-155）。
                .when(!self.code.open, |el| {
                    el.pl(px(FILE_COLUMN_HANDLE_BAND_WIDTH))
                })
                .child(CodeHtmlPreviewElement::new(preview.clone()))
                .into_any_element();
        }
        let (title, detail) = match &self.code.html_preview_error {
            Some(error) => (
                tr(lang, "codeFileOpenFailed").to_string(),
                Some(error.clone()),
            ),
            None => (tr(lang, "codeLoading").to_string(), None),
        };
        let mut placeholder = v_flex()
            .id("code-html-preview-placeholder")
            .flex_1()
            .min_h(px(0.))
            .min_w(px(0.))
            .w_full()
            .items_center()
            .justify_center()
            .gap_1()
            .text_color(theme.muted_foreground)
            .child(div().text_sm().child(title));
        if let Some(detail) = detail {
            placeholder = placeholder.child(
                div()
                    .text_xs()
                    .max_w(px(520.))
                    .text_color(theme.red)
                    .child(detail),
            );
        }
        placeholder.into_any_element()
    }
}
