//! 资源管理器「⋯」菜单、HTML 文件右键菜单与打开方式里的 Live Preview
//! （ADR-219 / ADR-224）。
//!
//! 预览走 WebView2 的 `ngylive` 自定义协议（`http://ngylive.localhost/...`），
//! 不监听端口（ADR-001）：`code-rs` 把工作区文件按请求路径返回，本模块持有
//! 文件监视器与 400ms 轮询，把变化重载到编辑区里已经打开的 WebView2。

use std::borrow::Cow;
use std::time::Duration;

use wry::http::{
    Response, StatusCode,
    header::{CACHE_CONTROL, CONTENT_TYPE, LOCATION},
};

use super::doc_preview::CodeHtmlPreviewElement;
use crate::*;

/// 文件监视器合并事件的节拍：一次保存会触发多条通知，页面每 400ms 最多重载一次。
pub(crate) const LIVE_PREVIEW_RELOAD_INTERVAL: Duration = Duration::from_millis(400);

/// 当前代码上下文里的实时预览会话：根目录 + 文件监视器。WebView2 的协议处理器
/// 持有同一个 `LivePreviewState`，切换工作区 / 关闭最后一个实时预览页签时停止。
pub(crate) struct CodeLivePreview {
    pub(crate) root: PathBuf,
    pub(crate) _watch: code_rs::LivePreviewWatch,
}

impl CodeLivePreview {
    pub(crate) fn root(&self) -> &Path {
        &self.root
    }
}

/// 实时预览地址只认自定义协议自己的源，`http://ngylive.localhost.evil` 不算。
pub(crate) fn is_live_preview_url(url: &str) -> bool {
    url.strip_prefix(code_rs::LIVE_PREVIEW_ORIGIN)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

impl Shell {
    /// 资源管理器「⋯」菜单的 Live Preview：选定入口 HTML、启动监视器、打开页签
    /// 并切到实时预览。优先当前活动 HTML 页签，否则根目录 index.html / 第一个 HTML。
    pub(crate) fn start_code_live_preview(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let lang = self.lang;
        let Some(root) = self.code.root.clone() else {
            return;
        };
        let active_html = self.active_tab_ref().and_then(|tab| {
            (matches!(tab.content, CodeTabContent::Text { .. })
                && code_preview_kind_for_path(&tab.path) == Some(CodePreviewKind::Html)
                && !code_path_is_outside(&tab.path))
            .then(|| tab.path.clone())
        });
        let Some(entry) = code_rs::live_preview_entry(&root, active_html.as_deref()) else {
            self.code.explorer.error = Some(tr(lang, "codeLivePreviewNoHtml").to_string());
            cx.notify();
            return;
        };
        if let Err(error) = self.ensure_code_live_preview_watch(&root, cx) {
            self.code.explorer.error = Some(trf(lang, "codeLivePreviewFailed", &[&error]));
            cx.notify();
            return;
        }
        self.enter_code_live_preview(&entry, &root, window, cx);
    }

    /// 资源管理器 HTML 文件右键菜单的「实时预览」（ADR-224）：直接预览被点的
    /// 那个文件，不套用「⋯」菜单的入口挑选顺序。
    pub(crate) fn start_code_live_preview_file(
        &mut self,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let lang = self.lang;
        let Some(root) = self.code.root.clone() else {
            return;
        };
        if code_path_is_outside(path) {
            self.code.explorer.error = Some(tr(lang, "codeLivePreviewWorkspaceOnly").to_string());
            cx.notify();
            return;
        }
        if code_preview_kind_for_path(path) != Some(CodePreviewKind::Html) {
            self.code.explorer.error = Some(tr(lang, "codeLivePreviewNoHtml").to_string());
            cx.notify();
            return;
        }
        if let Err(error) = self.ensure_code_live_preview_watch(&root, cx) {
            self.code.explorer.error = Some(trf(lang, "codeLivePreviewFailed", &[&error]));
            cx.notify();
            return;
        }
        self.enter_code_live_preview(path, &root, window, cx);
    }

    /// 打开目标 HTML 并把活动页签切到实时预览：已经打开的页签沿用编辑器和
    /// 撤销栈，只换读法；新页签走 `open_code_file` 的正常读取与默认方式。
    fn enter_code_live_preview(
        &mut self,
        path: &str,
        root: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let lang = self.lang;
        self.open_code_file(path, window, cx);
        let Some(active) = self.code.active_tab.clone() else {
            self.stop_code_live_preview_if_unused();
            return;
        };
        let Some(tab_index) = self.code.tabs.iter().position(|tab| tab.key == active) else {
            self.stop_code_live_preview_if_unused();
            return;
        };
        if !code_tab_matches_path(root, &self.code.tabs[tab_index].path, path) {
            self.stop_code_live_preview_if_unused();
            return;
        }
        if !matches!(self.code.tabs[tab_index].content, CodeTabContent::Text { .. }) {
            self.code.explorer.error = Some(tr(lang, "codeLivePreviewNoHtml").to_string());
            self.stop_code_live_preview_if_unused();
            cx.notify();
            return;
        }
        self.code.tabs[tab_index].open_mode = CodeOpenMode::LivePreview;
        self.code.explorer.error = None;
        self.code.file_error = None;
        self.reveal_active_code_tab();
        self.ensure_code_html_preview(window, cx);
        if let Some(preview) = &self.code.html_preview {
            preview.clear_loaded_url();
        }
        cx.notify();
    }

    /// 启动 / 复用当前工作区的实时预览监视器；换根时先停掉旧监视器，避免
    /// 旧 `Drop` 把新根清掉。
    pub(crate) fn ensure_code_live_preview_watch(
        &mut self,
        root: &Path,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if self
            .code
            .live_preview
            .as_ref()
            .is_some_and(|live| live.root() == root)
        {
            return Ok(());
        }
        self.code.live_preview = None;
        let watch =
            code_rs::LivePreviewWatch::start(self.code.live_preview_shared.clone(), root)
                .map_err(|error| error.detail)?;
        self.code.live_preview = Some(CodeLivePreview {
            root: root.to_path_buf(),
            _watch: watch,
        });
        self.code.live_preview_reload_gen = self.code.live_preview_reload_gen.wrapping_add(1);
        let generation = self.code.live_preview_reload_gen;
        self.spawn_code_live_preview_reload(generation, cx);
        Ok(())
    }

    /// 没有页签再用实时预览时停掉监视器；WebView2 留在原地，下次再启动。
    pub(crate) fn stop_code_live_preview_if_unused(&mut self) {
        let used = self
            .code
            .tabs
            .iter()
            .any(|tab| tab.open_mode == CodeOpenMode::LivePreview);
        if !used && self.code.live_preview.take().is_some() {
            self.code.live_preview_reload_gen = self.code.live_preview_reload_gen.wrapping_add(1);
        }
    }

    /// 每 400ms 看一次监视器版本；活动页签是实时预览时，有变化就 `reload()`。
    /// 其它页签在前台时只记下版本，等切回来再重载，避免白刷隐藏的 WebView2。
    fn spawn_code_live_preview_reload(&self, generation: u64, cx: &mut Context<Self>) {
        let state = self.code.live_preview_shared.clone();
        cx.spawn(async move |this, cx| {
            let mut seen = state.revision();
            loop {
                cx.background_executor()
                    .timer(LIVE_PREVIEW_RELOAD_INTERVAL)
                    .await;
                let Some(shell) = this.upgrade() else {
                    break;
                };
                let keep = shell.update(cx, |this, _cx| {
                    if this.code.live_preview.is_none()
                        || this.code.live_preview_reload_gen != generation
                    {
                        return false;
                    }
                    let active_live = this.active_tab_ref().is_some_and(|tab| {
                        tab.open_mode == CodeOpenMode::LivePreview
                            && !code_path_is_outside(&tab.path)
                    }) && this.code_html_preview_shown();
                    let current = state.revision();
                    if active_live && current != seen {
                        seen = current;
                        if let Some(preview) = &this.code.html_preview {
                            preview.reload();
                        }
                    }
                    true
                });
                if !keep {
                    break;
                }
            }
        })
        .detach();
    }

    /// 实时预览页签的正文：走 `ngylive` 自定义协议；未就绪或工作区外文件
    /// 显示占位卡，并确保旧的 WebView2 先藏起来。
    pub(crate) fn code_live_preview_body(&self, theme: &Theme, tab: &CodeTab) -> AnyElement {
        let lang = self.lang;
        if !self.code_html_preview_shown() {
            return v_flex()
                .id("code-live-preview")
                .flex_1()
                .min_h(px(0.))
                .min_w(px(0.))
                .w_full()
                .into_any_element();
        }
        if self.code.live_preview.is_some()
            && !code_path_is_outside(&tab.path)
            && let Some(preview) = &self.code.html_preview
        {
            let url = code_rs::live_preview_url(&tab.path);
            preview.load_url(&url);
            return v_flex()
                .id("code-live-preview")
                .flex_1()
                .min_h(px(0.))
                .min_w(px(0.))
                .w_full()
                .when(!self.code.open, |el| {
                    el.pl(px(FILE_COLUMN_HANDLE_BAND_WIDTH))
                })
                .child(CodeHtmlPreviewElement::new(preview.clone()))
                .into_any_element();
        }
        self.hide_code_html_preview();
        let (title, detail) = if code_path_is_outside(&tab.path) {
            (tr(lang, "codeLivePreviewWorkspaceOnly").to_string(), None)
        } else if self.code.live_preview.is_none() {
            (tr(lang, "codeLivePreviewFailed").to_string(), None)
        } else if let Some(error) = &self.code.html_preview_error {
            (
                tr(lang, "codeFileOpenFailed").to_string(),
                Some(error.clone()),
            )
        } else {
            (tr(lang, "codeLoading").to_string(), None)
        };
        let mut placeholder = v_flex()
            .id("code-live-preview-placeholder")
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

/// 把 `code-rs` 的纯响应转换成 wry 的自定义协议响应。
pub(crate) fn live_preview_protocol_response(
    state: &code_rs::LivePreviewState,
    path: &str,
) -> Response<Cow<'static, [u8]>> {
    let Some(root) = state.root() else {
        return Response::builder()
            .status(StatusCode::NOT_FOUND)
            .header(CONTENT_TYPE, "text/plain; charset=utf-8")
            .header(CACHE_CONTROL, "no-store")
            .body(Cow::Borrowed(&b"404 Not Found"[..]))
            .unwrap_or_else(|_| Response::new(Cow::Owned(Vec::new())));
    };
    let response = code_rs::live_preview_response(&root, path);
    let status =
        StatusCode::from_u16(response.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let mut builder = Response::builder()
        .status(status)
        .header(CONTENT_TYPE, response.content_type)
        .header(CACHE_CONTROL, "no-store");
    if let Some(location) = response.location {
        builder = builder.header(LOCATION, location);
    }
    builder
        .body(Cow::Owned(response.body))
        .unwrap_or_else(|_| Response::new(Cow::Owned(Vec::new())))
}
