//! WebView2 子窗口底座：创建 / 摆放 / 显隐生命周期与原生子窗口元素。
//!
//! 文档预览和普通网页页签共用这份实现；它只关心一只 WebView2 窗口
//! 如何贴在 GPUI 元素布局框里，不决定装载哪份内容。

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use gpui_kit::{
    App, ContentMask, Element, ElementId, GlobalElementId, Hitbox, HitboxBehavior,
    InspectorElementId, LayoutId, MouseDownEvent, Pixels, Size, Style, Window,
};
use wry::{
    Rect,
    dpi::{self, LogicalPosition, LogicalSize},
};

use super::super::preview_protocol::{live_preview_reload_url, preview_document_url};
use crate::*;

/// 从 gpui `Window` 复制出的原生句柄，供异步创建 WebView2 的 future 使用。
pub(crate) struct PreviewParentWindow(raw_window_handle::Win32WindowHandle);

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

pub(crate) fn preview_parent_window(window: &Window) -> Option<PreviewParentWindow> {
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
    loaded_url: RefCell<Option<String>>,
    live_state_revision: Cell<u64>,
    visible: Cell<bool>,
    revision: Cell<u64>,
    bounds: Cell<Option<Bounds<Pixels>>>,
}

impl CodeHtmlPreview {
    pub(crate) fn new(
        webview: wry::WebView,
        document: Arc<Mutex<String>>,
        loaded_url: Option<String>,
        live_state_revision: u64,
    ) -> Rc<Self> {
        let webview = Rc::new(webview);
        let _ = webview.set_visible(false);
        Rc::new(Self {
            webview,
            document,
            loaded_url: RefCell::new(loaded_url),
            live_state_revision: Cell::new(live_state_revision),
            visible: Cell::new(false),
            revision: Cell::new(0),
            bounds: Cell::new(None),
        })
    }

    /// 普通网页页签的 WebView2：初始导航就是目标网址，没有缓冲区文档。
    pub(crate) fn new_web(webview: wry::WebView, url: &str) -> Rc<Self> {
        Self::new(
            webview,
            Arc::new(Mutex::new(String::new())),
            Some(url.to_string()),
            0,
        )
    }

    /// 装进编辑器缓冲区的当前文字；内容没变就不重新导航（源 `srcDoc={html}`）。
    pub(crate) fn load(&self, html: &str) {
        let mut document = self
            .document
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if document.as_str() == html && self.loaded_url.borrow().is_none() {
            return;
        }
        *document = html.to_string();
        drop(document);
        self.loaded_url.replace(None);
        let revision = self.revision.get().saturating_add(1);
        self.revision.set(revision);
        if let Err(error) = self.webview.load_url(&preview_document_url(revision)) {
            eprintln!("[code] html preview reload failed: {error}");
        }
    }

    /// 切到实时预览的地址；同一个地址不重复导航，保留用户在预览里点的链接。
    /// 首次导航也带上 `live=<rev>`，否则 WebView2 会复用上次运行缓存的自定义
    /// 协议响应（和 `preview_document_url` 的 `rev=` 同一个原因）。
    pub(crate) fn load_url(&self, url: &str, live_state_revision: u64) {
        if self.loaded_url.borrow().as_deref() == Some(url) {
            return;
        }
        self.loaded_url.replace(Some(url.to_string()));
        self.live_state_revision.set(live_state_revision);
        let revision = self.revision.get().saturating_add(1);
        self.revision.set(revision);
        let next = live_preview_reload_url(url, revision);
        if let Err(error) = self.webview.load_url(&next) {
            eprintln!("[code] live preview load failed: {error}");
        }
    }

    /// 重新进入实时预览时清掉「已加载」标记，下一帧 `load_url` 会重新导航。
    pub(crate) fn clear_loaded_url(&self) {
        self.loaded_url.replace(None);
    }

    /// 最近一次实际装载的实时预览状态版本；轮询循环用它判断磁盘或编辑器
    /// 缓冲区是否有新变化需要重载（同地址 `load_url` 不重复导航，因此不会
    /// 在这里误报已更新）。
    pub(crate) fn live_revision(&self) -> u64 {
        self.live_state_revision.get()
    }

    /// 文件监视器发现变化后重载当前页面（保留用户已经点到的子页面）。
    pub(crate) fn reload(&self, live_state_revision: u64) {
        self.live_state_revision.set(live_state_revision);
        let revision = self.revision.get().saturating_add(1);
        self.revision.set(revision);
        let next = self
            .webview
            .url()
            .ok()
            .filter(|url| !url.is_empty())
            .map(|url| live_preview_reload_url(&url, revision));
        let result = match next {
            Some(url) => self.webview.load_url(&url),
            None => self.webview.reload(),
        };
        if let Err(error) = result {
            eprintln!("[code] live preview reload failed: {error}");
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
pub(crate) struct CodeHtmlPreviewElement {
    view: Rc<CodeHtmlPreview>,
}

impl CodeHtmlPreviewElement {
    pub(crate) fn new(view: Rc<CodeHtmlPreview>) -> Self {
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
