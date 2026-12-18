//! 文件编辑区里的网页页签（ADR-238）：一个没有磁盘路径的页签可以装任意
//! `http(s)` 地址，用独立的 WebView2 子窗口显示；HTML / 实时预览 / Markdown
//! 预览里的网页链接都在这里打开，而不是跳去系统浏览器。
//!
//! 每个网页页签持有自己的 WebView2，切走只隐藏、不卸载，页面历史与滚动位置
//! 留在各自的子窗口里；关闭页签时随 `CodeWebTab` 一起释放。

use std::rc::Rc;

use gpui_kit::component::text::TextView;
use wry::{NewWindowFeatures, NewWindowResponse, PageLoadEvent, WebViewBuilder};

use super::doc_preview::{CodeHtmlPreview, CodeHtmlPreviewElement, preview_parent_window};
use crate::*;

pub(crate) const CODE_WEB_KEY_PREFIX: &str = "web:";

pub(crate) fn code_web_tab_key(serial: u64) -> String {
    format!("{CODE_WEB_KEY_PREFIX}{serial}")
}

/// 一个网页页签：目标地址、WebView2 页面标题与子窗口生命周期。
pub(crate) struct CodeWebTab {
    pub(crate) url: String,
    pub(crate) title: Option<String>,
    pub(crate) view: Option<Rc<CodeHtmlPreview>>,
    pub(crate) loading: bool,
    pub(crate) error: Option<String>,
}

enum CodeWebEvent {
    Title(String),
    Loaded(String),
    NewWindow(String),
    System(String),
}

/// 网页页签是否是 `CodeTabContent::Web`。
pub(crate) fn code_tab_is_web(tab: &CodeTab) -> bool {
    matches!(&tab.content, CodeTabContent::Web(_))
}

/// 把页面里的链接或用户给出的地址规范化成可放进 WebView2 的 `http(s)` 地址：
/// `//host/...` 按网页语境补 `https:`，其它 scheme（`mailto:`、`javascript:` 等）
/// 与带空格 / 引号的地址一律拒绝。
pub(crate) fn normalize_code_web_url(raw: &str) -> Option<String> {
    let value = raw.trim();
    if value.is_empty()
        || value
            .chars()
            .any(|ch| ch.is_whitespace() || ch.is_control() || ch == '"')
    {
        return None;
    }
    let candidate = if value.starts_with("//") {
        format!("https:{value}")
    } else {
        value.to_string()
    };
    let parsed = url::Url::parse(&candidate).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return None;
    }
    Some(parsed.to_string())
}

/// 只有真正带 `http(s)` scheme（或协议相对地址）的链接才进网页页签；
/// `mailto:` 等其它外链继续交给系统默认程序。
pub(crate) fn code_web_url_from_href(href: &str) -> Option<String> {
    let value = href.trim();
    let lower = value.to_ascii_lowercase();
    if value.starts_with("//") || lower.starts_with("http://") || lower.starts_with("https://") {
        normalize_code_web_url(value)
    } else {
        None
    }
}

/// 网页页签的显示名：优先页面标题，其次主机名，最后退回通用「网页」。
pub(crate) fn code_web_tab_title(web: &CodeWebTab, lang: Lang) -> String {
    if let Some(title) = web
        .title
        .as_deref()
        .map(str::trim)
        .filter(|title| !title.is_empty())
    {
        return title.to_string();
    }
    url::Url::parse(&web.url)
        .ok()
        .and_then(|url| url.host_str().map(str::to_string))
        .unwrap_or_else(|| tr(lang, "guiWebPage").to_string())
}

/// 网页页签自身的主框架导航放行规则：只让 WebView2 走网页地址与页面内建
/// 协议；`mailto:` 交给系统默认程序，其它 navigations 拒绝。
pub(crate) fn code_web_navigation_allowed(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("about:")
        || lower.starts_with("data:")
        || lower.starts_with("blob:")
}

/// Markdown 预览的交互版：复用 gpui-kit `TextView` 的链接命中，点击后交给
/// 编辑区；普通网页链接在文件编辑区新开网页页签，相对链接按当前文件打开。
pub(crate) fn code_markdown_preview(weak: WeakEntity<Shell>, text: &str) -> AnyElement {
    TextView::markdown("code-markdown-preview-text", text.to_string())
        .w_full()
        .min_w(px(0.))
        .text_sm()
        .on_link_click(move |url, _, window, cx| {
            let target = weak.clone();
            let href = url.to_string();
            let _ = target.update(cx, |this, cx| {
                this.navigate_code_preview(&href, window, cx);
            });
        })
        .into_any_element()
}

impl Shell {
    /// 网页页签当前是否真的显示在屏幕上：活动页签是网页、没有模态层，且
    /// 整页编程模式或工作台文件列正在显示。
    pub(crate) fn code_web_tab_shown(&self) -> bool {
        let Some(tab) = self.active_tab_ref() else {
            return false;
        };
        if !code_tab_is_web(tab) || self.window_modal_open() {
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

    /// 在文件编辑区打开一个网页地址；同一地址已经开着时只切回那个页签。
    pub(crate) fn open_code_web_tab(
        &mut self,
        raw_url: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let url = normalize_code_web_url(raw_url)?;
        eprintln!("[code] open web tab {url}");
        if let Some(index) = self
            .code
            .tabs
            .iter()
            .position(|tab| matches!(&tab.content, CodeTabContent::Web(web) if web.url == url))
        {
            let key = self.code.tabs[index].key.clone();
            self.code.active_tab = Some(key.clone());
            self.show_workbench_file_pane();
            self.code.file_error = None;
            self.code.notice = None;
            self.reveal_active_code_tab();
            self.ensure_code_web_tab(&key, window, cx);
            cx.notify();
            return Some(key);
        }
        self.code.web_serial = self.code.web_serial.wrapping_add(1).max(1);
        let key = code_web_tab_key(self.code.web_serial);
        self.code.tabs.push(CodeTab {
            key: key.clone(),
            path: String::new(),
            saved: String::new(),
            content: CodeTabContent::Web(CodeWebTab {
                url,
                title: None,
                view: None,
                loading: false,
                error: None,
            }),
            size: 0,
            pinned: false,
            open_mode: CodeOpenMode::Text,
            editor_subscription: None,
            read_only: false,
            checkpoint_view: false,
        });
        self.code.active_tab = Some(key.clone());
        self.show_workbench_file_pane();
        self.code.file_error = None;
        self.code.notice = None;
        self.reveal_active_code_tab();
        self.ensure_code_web_tab(&key, window, cx);
        cx.notify();
        Some(key)
    }

    /// 网页页签的 WebView2 懒创建：拿到父窗口句柄后异步建子窗口，回调事件
    /// 经通道回到窗口线程更新标题、当前地址与 `window.open` 新页签。
    fn ensure_code_web_tab(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.code.tabs.iter().position(|tab| tab.key == key) else {
            return;
        };
        let CodeTabContent::Web(web) = &self.code.tabs[index].content else {
            return;
        };
        if web.view.is_some() || web.loading {
            return;
        }
        let url = web.url.clone();
        let Some(parent) = preview_parent_window(window) else {
            let error = tr(self.lang, "codeFileOpenFailed").to_string();
            if let CodeTabContent::Web(web) = &mut self.code.tabs[index].content {
                web.error = Some(error);
            }
            cx.notify();
            return;
        };
        if let CodeTabContent::Web(web) = &mut self.code.tabs[index].content {
            web.loading = true;
            web.error = None;
        }
        let initial_url = url.clone();
        let window_handle = window.window_handle();
        let (tx, rx) = flume::unbounded::<CodeWebEvent>();
        let navigation_tx = tx.clone();
        let new_window_tx = tx.clone();
        let title_tx = tx.clone();
        let load_tx = tx;
        let builder = WebViewBuilder::new()
            .with_visible(false)
            .with_background_color((255, 255, 255, 255))
            .with_url(url)
            .with_navigation_handler(move |target| {
                if code_web_navigation_allowed(&target) {
                    return true;
                }
                let lower = target.trim().to_ascii_lowercase();
                if lower.starts_with("mailto:") {
                    let _ = navigation_tx.send(CodeWebEvent::System(target));
                }
                false
            })
            .with_new_window_req_handler(move |target, _features: NewWindowFeatures| {
                let _ = new_window_tx.send(CodeWebEvent::NewWindow(target));
                NewWindowResponse::Deny
            })
            .with_document_title_changed_handler(move |title| {
                let _ = title_tx.send(CodeWebEvent::Title(title));
            })
            .with_on_page_load_handler(move |event, loaded| {
                if matches!(event, PageLoadEvent::Finished) {
                    let _ = load_tx.send(CodeWebEvent::Loaded(loaded));
                }
            });
        let tab_key = key.to_string();
        let error_key = key.to_string();
        cx.spawn(async move |this, cx| {
            let built = builder.build_as_child_async(&parent).await;
            let preview = match built {
                Ok(webview) => Some(CodeHtmlPreview::new_web(webview, &initial_url)),
                Err(error) => {
                    let message = error.to_string();
                    eprintln!("[code] web tab {error_key} failed: {message}");
                    if let Some(shell) = this.upgrade() {
                        shell.update(cx, |this, cx| {
                            if let Some(index) =
                                this.code.tabs.iter().position(|tab| tab.key == error_key)
                                && let CodeTabContent::Web(web) = &mut this.code.tabs[index].content
                            {
                                web.loading = false;
                                web.error = Some(message);
                                cx.notify();
                            }
                        });
                    }
                    return;
                }
            };
            let mut preview = preview;
            let mut alive = false;
            if let Some(shell) = this.upgrade() {
                shell.update(cx, |this, cx| {
                    let Some(index) = this.code.tabs.iter().position(|tab| tab.key == tab_key)
                    else {
                        return;
                    };
                    let CodeTabContent::Web(web) = &mut this.code.tabs[index].content else {
                        return;
                    };
                    web.loading = false;
                    web.error = None;
                    web.view = preview.take();
                    alive = true;
                    eprintln!("[code] web tab ready {tab_key}");
                    cx.notify();
                });
            }
            if !alive {
                return;
            }
            while let Ok(event) = rx.recv_async().await {
                let Some(shell) = this.upgrade() else {
                    break;
                };
                let event_key = tab_key.clone();
                let _ = window_handle.update(cx, |_, window, app| {
                    shell.update(app, |this, cx| {
                        this.handle_code_web_event(&event_key, event, window, cx);
                    });
                });
            }
        })
        .detach();
    }

    fn handle_code_web_event(
        &mut self,
        key: &str,
        event: CodeWebEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            CodeWebEvent::Title(title) => {
                let title = title.trim();
                if title.is_empty() {
                    return;
                }
                let Some(tab) = self.code.tabs.iter_mut().find(|tab| tab.key == key) else {
                    return;
                };
                let CodeTabContent::Web(web) = &mut tab.content else {
                    return;
                };
                if web.title.as_deref() != Some(title) {
                    web.title = Some(title.to_string());
                    cx.notify();
                }
            }
            CodeWebEvent::Loaded(url) => {
                if code_web_url_from_href(&url).is_none() {
                    return;
                }
                let Some(tab) = self.code.tabs.iter_mut().find(|tab| tab.key == key) else {
                    return;
                };
                let CodeTabContent::Web(web) = &mut tab.content else {
                    return;
                };
                if web.url != url {
                    web.url = url;
                    cx.notify();
                }
            }
            CodeWebEvent::NewWindow(url) => {
                if let Some(url) = code_web_url_from_href(&url) {
                    self.open_code_web_tab(&url, window, cx);
                }
            }
            CodeWebEvent::System(url) => {
                if let Err(error) = code_rs::open_url_in_default_app(&url) {
                    eprintln!("[code] open link {url} refused: {}", error.detail);
                }
            }
        }
    }

    /// 把不是当前网页页签的子窗口都藏起来；当前页签由正文元素的 `prepaint`
    /// 重新摆到布局框里并显示。切换页签、打开模态层或收起文件列时调用。
    pub(crate) fn hide_inactive_code_web_views(&self) {
        let keep = if self.code_web_tab_shown() {
            self.code.active_tab.as_deref()
        } else {
            None
        };
        self.hide_code_web_views_except(keep);
    }

    pub(crate) fn hide_all_code_web_views(&self) {
        self.hide_code_web_views_except(None);
    }

    fn hide_code_web_views_except(&self, keep: Option<&str>) {
        for tab in &self.code.tabs {
            let CodeTabContent::Web(web) = &tab.content else {
                continue;
            };
            if keep == Some(tab.key.as_str()) {
                continue;
            }
            if let Some(view) = &web.view {
                view.hide();
            }
        }
    }

    /// 网页页签正文：创建中 / 失败显示居中的状态卡，就绪后把 WebView2 子窗口
    /// 摆进编辑区；不显示（模态层、文件列收起）时留同尺寸空盒，避免原生窗口
    /// 盖住 GPUI 弹层（同 ADR-156）。
    pub(crate) fn code_web_tab_body(
        &self,
        theme: &Theme,
        tab: &CodeTab,
        web: &CodeWebTab,
    ) -> AnyElement {
        let lang = self.lang;
        let body_id = SharedString::from(format!("code-web-tab-{}", tab.key));
        if !self.code_web_tab_shown() {
            return v_flex()
                .id(body_id)
                .flex_1()
                .min_h(px(0.))
                .min_w(px(0.))
                .w_full()
                .into_any_element();
        }
        if let Some(view) = &web.view {
            return v_flex()
                .id(body_id)
                .flex_1()
                .min_h(px(0.))
                .min_w(px(0.))
                .w_full()
                // 停靠文件列左缘的分隔线手柄要收得到鼠标（ADR-155）。
                .when(!self.code.open, |el| {
                    el.pl(px(FILE_COLUMN_HANDLE_BAND_WIDTH))
                })
                .child(CodeHtmlPreviewElement::new(view.clone()))
                .into_any_element();
        }
        let (title, error) = match &web.error {
            Some(error) => (
                tr(lang, "codeFileOpenFailed").to_string(),
                Some(error.clone()),
            ),
            None => (tr(lang, "codeLoading").to_string(), None),
        };
        let mut placeholder = v_flex()
            .id(body_id)
            .flex_1()
            .min_h(px(0.))
            .min_w(px(0.))
            .w_full()
            .items_center()
            .justify_center()
            .gap_1()
            .px_3()
            .text_color(theme.muted_foreground)
            .child(div().text_sm().child(title))
            .child(
                div()
                    .min_w(px(0.))
                    .max_w(px(520.))
                    .text_xs()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(web.url.clone()),
            );
        if let Some(error) = error {
            placeholder = placeholder.child(
                div()
                    .text_xs()
                    .max_w(px(520.))
                    .text_color(theme.red)
                    .child(error),
            );
        }
        placeholder.into_any_element()
    }
}
