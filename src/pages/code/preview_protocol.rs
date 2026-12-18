//! 预览的协议与地址规则（ADR-198 / ADR-219 / ADR-231）：`ngypreview` 协议
//! 只返回编辑器缓冲区里的单份 HTML（受限模式，不加载工作区资源）；`ngylive`
//! 协议服务实时预览的工作区文件，并允许 `code-rs` 叠加未保存的编辑器文本。
//! 这里只放常量与纯函数，WebView2 窗口封装留在 `doc_preview.rs`。

use std::borrow::Cow;

use wry::http::{
    Response, StatusCode,
    header::{CACHE_CONTROL, CONTENT_TYPE},
};

use super::live_preview::is_live_preview_url;
use crate::*;

/// 预览里的链接桥：源 `CodeHtmlPreview.jsx` 的 `BRIDGE_SCRIPT` 改走 wry 的
/// `window.ipc.postMessage`。桌面端没有控制台的 URL 可做基址，点到的链接先
/// 拦下来交给窗口，由窗口按被预览文件所在目录解析成工作区路径。受限 HTML
/// 预览和实时预览共用同一段脚本，用消息类型区分：实时预览里的相对链接交给
/// 编辑器继续以实时预览打开目标文件。
pub(crate) const PREVIEW_NAVIGATE_TYPE: &str = "code-preview-navigate";
pub(crate) const LIVE_PREVIEW_NAVIGATE_TYPE: &str = "code-live-preview-navigate";

/// WebView2 的 `NavigateToString` 最多只能接收 2 MB 的 HTML，超过会在建窗时
/// 返回 `E_INVALIDARG (0x80070057)`——15 MB 的 `LICENSES.chromium.html` 就是
/// 这样失败的（ADR-198）。改用自定义协议把缓冲区里的整份 HTML 交给 WebView2；
/// 在 Windows 上 wry 用 `http://<scheme>.localhost/...` 注册资源拦截器，初始
/// 加载和后续重载都直接走这条固定地址。
pub(crate) const PREVIEW_PROTOCOL: &str = "ngypreview";
pub(crate) const PREVIEW_DOCUMENT_URL: &str = "http://ngypreview.localhost/index.html";

pub(crate) const PREVIEW_BRIDGE_SCRIPT: &str = r##"
document.addEventListener("click", function (event) {
  var origin = location.origin;
  if (origin !== "http://ngypreview.localhost" && origin !== "http://ngylive.localhost") return;
  var anchor = event.target && event.target.closest ? event.target.closest("a") : null;
  if (!anchor) return;
  var href = anchor.getAttribute("href") || "";
  if (!href || href.charAt(0) === "#") return;
  if (origin === "http://ngylive.localhost") {
    if (href.charAt(0) === "?") return;
    if (href.slice(0, 2) === "//" || /^[a-zA-Z][a-zA-Z0-9+.-]*:/.test(href)) return;
    event.preventDefault();
    window.ipc.postMessage(JSON.stringify({ type: "code-live-preview-navigate", href: href }));
    return;
  }
  event.preventDefault();
  window.ipc.postMessage(JSON.stringify({ type: "code-preview-navigate", href: href }));
}, true);
"##;

fn navigate_href(body: &str, kind: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(body).ok()?;
    if value.get("type")?.as_str()? != kind {
        return None;
    }
    let href = value.get("href")?.as_str()?.trim();
    if href.is_empty() {
        None
    } else {
        Some(href.to_string())
    }
}

/// 从 WebView2 的 IPC 正文里读出一次链接跳转请求；其它消息忽略。
pub(crate) fn preview_navigate_href(body: &str) -> Option<String> {
    navigate_href(body, PREVIEW_NAVIGATE_TYPE)
}

/// 实时预览的链接请求走单独的消息类型，交给编辑器切换目标文件。
pub(crate) fn live_preview_navigate_href(body: &str) -> Option<String> {
    navigate_href(body, LIVE_PREVIEW_NAVIGATE_TYPE)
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
        || is_live_preview_url(url)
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

/// 实时预览重载地址：WebView2 对自定义协议的 `Reload()` 会复用旧导航结果，
/// 所以像 `preview_document_url` 一样给当前地址换上新的 `live=<rev>` 查询参数
/// 重新导航；保留其余查询参数与用户已经点到的子页面。
pub(crate) fn live_preview_reload_url(current: &str, revision: u64) -> String {
    let (base, query) = match current.split_once('?') {
        Some((base, query)) => (base, Some(query)),
        None => (current, None),
    };
    let mut parts: Vec<String> = query
        .map(|query| {
            query
                .split('&')
                .filter(|part| !part.is_empty() && !part.starts_with("live="))
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    parts.push(format!("live={revision}"));
    format!("{base}?{}", parts.join("&"))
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
