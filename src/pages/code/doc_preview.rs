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

use std::borrow::Cow;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable as _;
use gpui_kit::{
    App, ContentMask, Element, ElementId, GlobalElementId, Hitbox, HitboxBehavior,
    InspectorElementId, LayoutId, MouseDownEvent, Pixels, Size, Style, Window, div,
};
use wry::{
    Rect, WebViewBuilder,
    dpi::{self, LogicalPosition, LogicalSize},
    http::{
        Response, StatusCode,
        header::{CACHE_CONTROL, CONTENT_TYPE},
    },
};

use crate::*;

/// 预览里的链接桥：源 `CodeHtmlPreview.jsx` 的 `BRIDGE_SCRIPT` 改走 wry 的
/// `window.ipc.postMessage`。桌面端没有控制台的 URL 可做基址，点到的链接先
/// 拦下来交给窗口，由窗口按被预览文件所在目录解析成工作区路径。
const PREVIEW_NAVIGATE_TYPE: &str = "code-preview-navigate";

/// WebView2 的 `NavigateToString` 最多只能接收 2 MB 的 HTML，超过会在建窗时
/// 返回 `E_INVALIDARG (0x80070057)`——15 MB 的 `LICENSES.chromium.html` 就是
/// 这样失败的（ADR-198）。改用自定义协议把缓冲区里的整份 HTML 交给 WebView2；
/// 在 Windows 上 wry 用 `http://<scheme>.localhost/...` 注册资源拦截器，初始
/// 加载和后续重载都直接走这条固定地址。
const PREVIEW_PROTOCOL: &str = "ngypreview";
const PREVIEW_DOCUMENT_URL: &str = "http://ngypreview.localhost/index.html";

const PREVIEW_BRIDGE_SCRIPT: &str = r##"
document.addEventListener("click", function (event) {
  var anchor = event.target && event.target.closest ? event.target.closest("a") : null;
  if (!anchor) return;
  var href = anchor.getAttribute("href") || "";
  if (!href || href.charAt(0) === "#") return;
  event.preventDefault();
  window.ipc.postMessage(JSON.stringify({ type: "code-preview-navigate", href: href }));
}, true);
"##;

/// 从 WebView2 的 IPC 正文里读出一次链接跳转请求；其它消息忽略。
pub(crate) fn preview_navigate_href(body: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(body).ok()?;
    if value.get("type")?.as_str()? != PREVIEW_NAVIGATE_TYPE {
        return None;
    }
    let href = value.get("href")?.as_str()?.trim();
    if href.is_empty() {
        None
    } else {
        Some(href.to_string())
    }
}

/// 主框架的导航放行规则：`about:` / `data:` / `blob:` 是页面自身的地址，
/// `PREVIEW_DOCUMENT_URL` 是自定义协议提供的预览正文；别的导航交给系统默认
/// 浏览器并拦在当前预览里，免得子窗口离开这份文档后回不到源码视图。
pub(crate) fn preview_navigation_allowed(url: &str) -> bool {
    if url.is_empty()
        || url.starts_with("about:")
        || url.starts_with("data:")
        || url.starts_with("blob:")
        || url.starts_with(PREVIEW_DOCUMENT_URL)
    {
        return true;
    }
    if is_external_code_href(url) {
        let _ = code_rs::open_url_in_default_app(url);
    }
    false
}

/// 每次重载递增查询参数，让 WebView2 重新向自定义协议取正文，而不是复用旧
/// 导航结果。初始加载也走同一个地址形状。
pub(crate) fn preview_document_url(revision: u64) -> String {
    format!("{PREVIEW_DOCUMENT_URL}?rev={revision}")
}

/// 自定义协议响应：整份 HTML 直接作为响应体返回，不再经过
/// `NavigateToString` 的 2 MB 限制；只有非文档资源（如 favicon）返回 404。
pub(crate) fn preview_protocol_response(path: &str, html: &str) -> Response<Cow<'static, [u8]>> {
    if !matches!(path, "/" | "/index.html") {
        return Response::builder()
            .status(StatusCode::NOT_FOUND)
            .body(Cow::Owned(Vec::new()))
            .unwrap_or_else(|_| Response::new(Cow::Owned(Vec::new())));
    }
    Response::builder()
        .status(StatusCode::OK)
        .header(CONTENT_TYPE, "text/html; charset=utf-8")
        .header(CACHE_CONTROL, "no-store")
        .body(Cow::Owned(html.as_bytes().to_vec()))
        .unwrap_or_else(|_| Response::new(Cow::Owned(Vec::new())))
}

/// 从 gpui `Window` 复制出的原生句柄，供异步创建 WebView2 的 future 使用。
struct PreviewParentWindow(raw_window_handle::Win32WindowHandle);

impl raw_window_handle::HasWindowHandle for PreviewParentWindow {
    fn window_handle(
        &self,
    ) -> Result<raw_window_handle::WindowHandle<'_>, raw_window_handle::HandleError> {
        // SAFETY: `Win32WindowHandle` 是从当前仍活着的 GPUI 窗口复制来的；创建
        // 只在代码上下文存活期间进行，窗口销毁后 Shell 会按代号丢弃结果。
        Ok(unsafe {
            raw_window_handle::WindowHandle::borrow_raw(raw_window_handle::RawWindowHandle::Win32(
                self.0,
            ))
        })
    }
}

fn preview_parent_window(window: &Window) -> Option<PreviewParentWindow> {
    let handle = raw_window_handle::HasWindowHandle::window_handle(window).ok()?;
    match handle.as_raw() {
        raw_window_handle::RawWindowHandle::Win32(win32) => Some(PreviewParentWindow(win32)),
        _ => None,
    }
}

/// 一只活着的 WebView2 子窗口：记录是否已显示、装的是哪份 HTML，以及最近
/// 一次摆放的布局框（避免每帧重复 `SetWindowPos` / `SetIsVisible`）。
pub(crate) struct CodeHtmlPreview {
    webview: Rc<wry::WebView>,
    document: Arc<Mutex<String>>,
    visible: Cell<bool>,
    revision: Cell<u64>,
    bounds: Cell<Option<Bounds<Pixels>>>,
}

impl CodeHtmlPreview {
    fn new(webview: wry::WebView, document: Arc<Mutex<String>>) -> Rc<Self> {
        let webview = Rc::new(webview);
        let _ = webview.set_visible(false);
        Rc::new(Self {
            webview,
            document,
            visible: Cell::new(false),
            revision: Cell::new(0),
            bounds: Cell::new(None),
        })
    }

    /// 装进编辑器缓冲区的当前文字；内容没变就不重新导航（源 `srcDoc={html}`）。
    pub(crate) fn load(&self, html: &str) {
        let mut document = self
            .document
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if document.as_str() == html {
            return;
        }
        *document = html.to_string();
        drop(document);
        let revision = self.revision.get().saturating_add(1);
        self.revision.set(revision);
        if let Err(error) = self.webview.load_url(&preview_document_url(revision)) {
            eprintln!("[code] html preview reload failed: {error}");
        }
    }

    /// 隐藏子窗口并把焦点还给宿主窗口。
    pub(crate) fn hide(&self) {
        if self.visible.replace(false) {
            let _ = self.webview.focus_parent();
            let _ = self.webview.set_visible(false);
        }
    }

    fn show_at(&self, bounds: Bounds<Pixels>) {
        if self.bounds.get() != Some(bounds) {
            self.bounds.set(Some(bounds));
            let _ = self.webview.set_bounds(Rect {
                position: dpi::Position::Logical(LogicalPosition::new(
                    bounds.origin.x.into(),
                    bounds.origin.y.into(),
                )),
                size: dpi::Size::Logical(LogicalSize {
                    width: bounds.size.width.into(),
                    height: bounds.size.height.into(),
                }),
            });
        }
        if !self.visible.replace(true) {
            let _ = self.webview.set_visible(true);
        }
    }
}

/// 把 WebView2 子窗口摆到元素布局框里的 gpui 元素（形状照 gpui-wry 的
/// `WebViewElement`，接口按 0.3.16 的 `Element` 接上）。
struct CodeHtmlPreviewElement {
    view: Rc<CodeHtmlPreview>,
}

impl CodeHtmlPreviewElement {
    fn new(view: Rc<CodeHtmlPreview>) -> Self {
        Self { view }
    }
}

impl Element for CodeHtmlPreviewElement {
    type RequestLayoutState = ();
    type PrepaintState = Option<Hitbox>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let style = Style {
            size: Size::full(),
            flex_grow: 1.,
            flex_shrink: 1.,
            ..Default::default()
        };
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        _: &mut App,
    ) -> Self::PrepaintState {
        self.view.show_at(bounds);
        Some(window.insert_hitbox(bounds, HitboxBehavior::Normal))
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        hitbox: &mut Self::PrepaintState,
        window: &mut Window,
        _: &mut App,
    ) {
        let bounds = hitbox.clone().map(|hitbox| hitbox.bounds).unwrap_or(bounds);
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            let webview = self.view.webview.clone();
            window.on_mouse_event(move |event: &MouseDownEvent, _, _, _| {
                if !bounds.contains(&event.position) {
                    // 点子窗口外面时把键盘焦点还给宿主窗口。
                    let _ = webview.focus_parent();
                }
            });
        });
    }
}

impl Shell {
    /// 当前页签是否正在以文档预览方式阅读；是则返回预览种类。
    fn active_code_preview_kind(&self, tab: &CodeTab) -> Option<CodePreviewKind> {
        if self.code.preview_path.as_deref() != Some(tab.path.as_str()) {
            return None;
        }
        if !matches!(tab.content, CodeTabContent::Text { .. }) {
            return None;
        }
        code_preview_kind_for_path(&tab.path)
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
        !self.workbench.management_view
            && self.workbench.right_panel.is_some()
            && self.workbench.dock_note.is_none()
    }

    /// 是否有窗口根上的模态层 / 全屏覆盖层正开着。HTML 预览是压在 GPUI 画布
    /// 之上的原生 WebView2 子窗口，这些层画在画布上会被它盖住（ADR-156）。
    pub(crate) fn window_modal_open(&self) -> bool {
        self.code.prompt.is_some()
            || self.code.delete_pending.is_some()
            || self.code.confirm_leave
            || self.code.outside_prompt.is_some()
            || self.provider_form_open
            || self.provider_delete_pending.is_some()
            || self.deny_form_open
            || self.deny_delete_pending.is_some()
            || self.permission_form_open
            || self.permission_delete_pending.is_some()
            || self.model_form_open
            || self.model_delete_pending.is_some()
            || self.mcp_form_open
            || self.mcp_delete_pending.is_some()
            || self.mcp_probe.is_some()
            || self.agent_form_open
            || self.agent_delete_pending.is_some()
            || self.workspace_form_open
            || self.workspace_delete_pending.is_some()
            || self.workspace_menu.rename_workspace.is_some()
            || self.workspace_menu.root_view.is_some()
            || self.session_menu.rename_session.is_some()
            || self.session_menu.delete_pending.is_some()
            || self.task_batch_delete_pending
            || self.memory_form_open
            || self.memory_delete_pending.is_some()
            || self.confirm_memory_batch
            || self.memory_config_open
            || self.skill_add_open
            || self.skill_delete_pending.is_some()
            || self.task_delete_pending.is_some()
            || self.event_fullscreen
            || self.task_pane.result_fullscreen
            || self.task_pane.panel_fullscreen
            || self.schedule_form_open
            || self.schedule_delete_pending.is_some()
            || self.tool_detail.is_some()
            || self.tool_test.confirm.is_some()
    }

    pub(crate) fn hide_code_html_preview(&self) {
        if let Some(preview) = &self.code.html_preview {
            preview.hide();
        }
    }

    /// 页签条右侧的「源码 / 预览」切换按钮：单枚图标按钮，点击在源码与预览
    /// 之间来回切（连同 HTML 的「在新标签页中打开预览」）；只有 Markdown /
    /// HTML 文本页签才有。
    pub(crate) fn code_doc_preview_controls(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let tab = self.active_tab_ref()?;
        if !matches!(tab.content, CodeTabContent::Text { .. }) {
            return None;
        }
        let kind = code_preview_kind_for_path(&tab.path)?;
        let lang = self.lang;
        let shown = self.code.preview_path.as_deref() == Some(tab.path.as_str());
        let weak = cx.weak_entity();
        let toggle_target = weak.clone();
        let toggle_path = tab.path.clone();
        let toggle = Button::new("code-editor-view-toggle")
            .ghost()
            .small()
            .icon(if shown { IconName::Code } else { IconName::Eye })
            .tooltip(tr(
                lang,
                if shown {
                    "codeEditorSource"
                } else {
                    "codeEditorPreview"
                },
            ))
            .when(shown, |button| button.primary())
            .on_click(move |_, window, cx| {
                let target = toggle_target.clone();
                let path = toggle_path.clone();
                let _ = target.update(cx, |this, cx| {
                    let show = this.code.preview_path.as_deref() != Some(path.as_str());
                    this.set_code_doc_preview(&path, show, show.then_some(window), cx);
                });
            });
        let mut group = h_flex().items_center().gap_0().child(toggle);
        if kind == CodePreviewKind::Html {
            let tab_target = weak;
            let tab_path = tab.path.clone();
            group = group.child(
                Button::new("code-editor-preview-tab")
                    .ghost()
                    .small()
                    .icon(IconName::ExternalLink)
                    .tooltip(tr(lang, "codeEditorPreviewTab"))
                    .on_click(move |_, _, cx| {
                        let target = tab_target.clone();
                        let path = tab_path.clone();
                        let _ = target.update(cx, |this, cx| {
                            this.open_code_html_preview_tab(&path, cx);
                        });
                    }),
            );
        }
        Some(group.into_any_element())
    }

    /// 切换当前页签的阅读方式（源 `previewPath`）：`show=false` 清空按预览读
    /// 的路径；`show=true` 把它指向这个页签，HTML 第一次进入预览时顺手建好
    /// WebView2。切到别的页签不用调这里：`preview_path` 不等于那个页签，
    /// 预览自然不显示。
    pub(crate) fn set_code_doc_preview(
        &mut self,
        path: &str,
        show: bool,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        if !show {
            self.code.preview_path = None;
            self.code.html_preview_error = None;
            self.hide_code_html_preview();
            cx.notify();
            return;
        }
        if code_preview_kind_for_path(path).is_none() {
            return;
        }
        self.code.preview_path = Some(path.to_string());
        if code_preview_kind_for_path(path) == Some(CodePreviewKind::Html)
            && let Some(window) = window
        {
            self.ensure_code_html_preview(window, cx);
        }
        cx.notify();
    }

    /// 按当前编辑器缓冲区里的 HTML 建 WebView2（异步，免得同步创建里套的
    /// 消息泵重入窗口过程）；建好后窗体重绘，HTML 预览区域从占位切到实窗。
    fn ensure_code_html_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.code.html_preview.is_some() || self.code.html_preview_loading {
            return;
        }
        let Some(parent) = preview_parent_window(window) else {
            eprintln!("[code] html preview unavailable: no Win32 window handle");
            self.code.html_preview_error = Some(tr(self.lang, "codeFileOpenFailed").to_string());
            return;
        };
        let Some(path) = self.code.preview_path.clone() else {
            return;
        };
        let html = self
            .code
            .tabs
            .iter()
            .find(|tab| tab.path == path)
            .and_then(|tab| match &tab.content {
                CodeTabContent::Text { editor } => Some(editor.read(cx).value().to_string()),
                _ => None,
            });
        let Some(html) = html else {
            return;
        };
        self.code.html_preview_loading = true;
        self.code.html_preview_error = None;
        self.code.html_preview_generation += 1;
        let generation = self.code.html_preview_generation;
        let document = Arc::new(Mutex::new(html));
        let protocol_document = document.clone();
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
            .with_url(preview_document_url(0))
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
            });
        eprintln!("[code] html preview create {path}");
        cx.spawn(async move |this, cx| {
            let built = builder.build_as_child_async(&parent).await;
            let preview = match built {
                Ok(webview) => CodeHtmlPreview::new(webview, document),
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
                let Some(href) = preview_navigate_href(&body) else {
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
                        this.navigate_code_preview(&href, window, cx);
                    });
                });
            }
        })
        .detach();
    }

    /// 预览里的链接点击：外链交给系统默认程序；相对链接按被预览文件所在
    /// 目录解析成工作区路径，像点资源管理器一样打开那个文件并继续预览
    /// （源 `CodeEditorPane.jsx` 的 `navigatePreview`）。
    pub(crate) fn navigate_code_preview(
        &mut self,
        href: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(from) = self.code.preview_path.clone() else {
            return;
        };
        if is_external_code_href(href) {
            if let Err(error) = code_rs::open_url_in_default_app(href) {
                eprintln!("[code] preview link {href} refused: {}", error.detail);
            }
            return;
        }
        let Some(target) = resolve_code_preview_path(&from, href) else {
            return;
        };
        if target == from {
            return;
        }
        // 预览里的链接指到工作区外（ADR-181）：和拖入一样先过确认层，不直接读。
        if code_path_is_outside(&target) {
            eprintln!("[code] preview link {from} -> outside {target}");
            self.request_open_outside_files(vec![target], window, cx);
            return;
        }
        eprintln!("[code] preview link {from} -> {target}");
        self.code.preview_path = Some(target.clone());
        self.open_code_file(&target, window, cx);
    }

    /// 把缓冲区里的 HTML 写到临时文件交给系统浏览器（源
    /// `openHtmlPreviewTab`：同一份文档在浏览器自己的标签页里读）。
    pub(crate) fn open_code_html_preview_tab(&mut self, path: &str, cx: &mut Context<Self>) {
        let html = self
            .code
            .tabs
            .iter()
            .find(|tab| tab.path == path)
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
                .child(markdown_view(theme, &text, false))
                .into_any_element(),
            CodePreviewKind::Html => self.code_html_preview_body(theme, &text),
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
