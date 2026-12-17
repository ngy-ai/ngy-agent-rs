//! 内嵌音视频播放器（ADR-175）：WebView2 子窗口 + 自定义协议。
//!
//! 源 `MediaPlayer.jsx` 用 `<audio>` / `<video>` 加自绘控件播放；桌面端没有
//! HTML 引擎，但 HTML 预览已经把 WebView2 嵌进了 gpui 窗口（ADR-147），这里
//! 沿用同一套子窗口摆放方式。`ngymedia://localhost/index.html` 提供播放器
//! 页面，`ngymedia://localhost/current` 提供 ffmpeg 备好的文件——自定义协议
//! 自己处理 Range 请求，所以拖动进度条是真的定位，不是重头播。
//!
//! 播放前的探测 / 转码在 `code_rs::media` 里做，窗口只把结果交给这里。

use std::borrow::Cow;
use std::cell::Cell;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use gpui_kit::{
    App, ContentMask, Element, ElementId, GlobalElementId, Hitbox, HitboxBehavior,
    InspectorElementId, LayoutId, MouseDownEvent, Pixels, Size, Style, Window,
};
use wry::{
    Rect, WebView, WebViewBuilder,
    dpi::{self, LogicalPosition, LogicalSize},
    http::{
        Request, Response, StatusCode,
        header::{ACCEPT_RANGES, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, RANGE},
    },
};

use crate::*;

const PROTOCOL: &str = "ngymedia";
pub(crate) const PLAYER_URL: &str = "ngymedia://localhost/index.html";
/// wry 在 WebView2 上把自定义协议改写成 `http://<scheme>.localhost/...` 才能
/// 注册资源拦截器；页面里的媒体地址必须走同一写法，否则 Edge 会把
/// `ngymedia://` 当成未注册的协议直接拒掉（文档能开、音频却没发请求）。
#[cfg(windows)]
const MEDIA_URL: &str = "http://ngymedia.localhost/current";
#[cfg(not(windows))]
const MEDIA_URL: &str = "ngymedia://localhost/current";

/// 当前播放器装的是哪份文件。自定义协议回调在 WebView 的线程上跑，和窗口
/// 更新不在一处，所以用 `Arc<Mutex<_>>` 交接；一次只服务一个文件。
#[derive(Clone)]
pub(crate) struct SourceFile {
    pub(crate) path: std::path::PathBuf,
    pub(crate) mime: String,
}

#[derive(Default)]
pub(crate) struct ProtocolState {
    pub(crate) html: String,
    pub(crate) source: Option<SourceFile>,
}

fn text_response(status: StatusCode, mime: &str, body: String) -> Response<Cow<'static, [u8]>> {
    Response::builder()
        .status(status)
        .header(CONTENT_TYPE, mime)
        .body(Cow::Owned(body.into_bytes()))
        .unwrap_or_else(|_| Response::new(Cow::Owned(Vec::new())))
}

/// 媒体字节。Edge 会为 `<video>` / `<audio>` 发 Range 请求，缺失时返回 416
/// 比返回整段文件诚实：拖动进度条到末尾不该从头开始播。
fn media_response(request: &Request<Vec<u8>>, source: &SourceFile) -> Response<Cow<'static, [u8]>> {
    let Ok(mut file) = File::open(&source.path) else {
        return text_response(StatusCode::NOT_FOUND, "text/plain", "File not found.".into());
    };
    let total = file.metadata().map(|meta| meta.len()).unwrap_or(0);
    let range = request
        .headers()
        .get(RANGE)
        .and_then(|value| value.to_str().ok())
        .and_then(parse_range);
    let (start, end, status) = match range {
        Some((from, to)) if from < total => {
            let last = to.min(total - 1).max(from);
            (from, last, StatusCode::PARTIAL_CONTENT)
        }
        Some(_) => {
            return Response::builder()
                .status(StatusCode::RANGE_NOT_SATISFIABLE)
                .header(CONTENT_RANGE, format!("bytes */{total}"))
                .body(Cow::Owned(Vec::new()))
                .unwrap_or_else(|_| Response::new(Cow::Owned(Vec::new())));
        }
        None => (0, total.saturating_sub(1), StatusCode::OK),
    };
    let len = (end - start + 1) as usize;
    let mut bytes = vec![0_u8; len];
    if file.seek(SeekFrom::Start(start)).is_err()
        || file.read_exact(&mut bytes).is_err()
    {
        return text_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "text/plain",
            "Cannot read the media file.".into(),
        );
    }
    let mut response = Response::builder()
        .status(status)
        .header(CONTENT_TYPE, source.mime.as_str())
        .header(ACCEPT_RANGES, "bytes")
        .header(CONTENT_LENGTH, len);
    if status == StatusCode::PARTIAL_CONTENT {
        response = response.header(CONTENT_RANGE, format!("bytes {start}-{end}/{total}"));
    }
    response
        .body(Cow::Owned(bytes))
        .unwrap_or_else(|_| Response::new(Cow::Owned(Vec::new())))
}

/// `bytes=0-` / `bytes=0-1023` / `bytes=1024-`：只取第一段，多段 Range 在
/// 媒体元素里几乎不会出现，按不可解析处理即可。
fn parse_range(header: &str) -> Option<(u64, u64)> {
    let spec = header.trim().strip_prefix("bytes=")?;
    let mut parts = spec.splitn(2, '-');
    let from = parts.next()?.trim().parse::<u64>().ok()?;
    let to = parts
        .next()?
        .trim()
        .parse::<u64>()
        .ok()
        .unwrap_or(u64::MAX);
    (to >= from).then_some((from, to))
}

/// 播放器页面。控件照 `MediaPlayer.jsx`：播放 / 暂停、时钟、进度、静音、音量；
/// 转过码的资源角上写「ffmpeg 转码」，探测失败的原因写一行红字。
pub(crate) fn player_html(
    lang: Lang,
    name: &str,
    kind: &str,
    converted: bool,
    note: &str,
    dark: bool,
) -> String {
    let labels = serde_json::json!({
        "play": tr(lang, "codeMediaPlay"),
        "pause": tr(lang, "codeMediaPause"),
        "seek": tr(lang, "codeMediaSeek"),
        "volume": tr(lang, "codeMediaVolume"),
        "mute": tr(lang, "codeMediaMute"),
        "unmute": tr(lang, "codeMediaUnmute"),
        "converted": tr(lang, "codeMediaConverted"),
        "failed": tr(lang, "codeMediaPrepareFailed"),
    });
    let palette = if dark {
        "#1e1e1e|#d4d4d4|#858585|#2b2b2b|#0e639c"
    } else {
        "#ffffff|#1f1f1f|#616161|#e5e5e5|#0067b8"
    };
    let vars: Vec<&str> = palette.split('|').collect();
    TEMPLATE
        .replace("__VARS__", &format!(
            "--bg:{};--fg:{};--muted:{};--border:{};--accent:{}",
            vars[0], vars[1], vars[2], vars[3], vars[4]
        ))
        .replace("__LABELS__", &labels.to_string())
        .replace("__NAME__", &serde_json::to_string(name).unwrap_or_else(|_| "\"\"".into()))
        .replace("__KIND__", kind)
        .replace("__CONVERTED__", if converted { "1" } else { "0" })
        .replace("__CONVERTED_TEXT__", tr(lang, "codeMediaConverted"))
        .replace("__MEDIA_URL__", MEDIA_URL)
        .replace("__NOTE__", &serde_json::to_string(note).unwrap_or_else(|_| "\"\"".into()))
}

const TEMPLATE: &str = r##"<!doctype html>
<html lang="zh"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width">
<style>
:root { __VARS__; color-scheme: light dark; }
* { box-sizing: border-box; }
html, body { margin:0; height:100%; overflow:hidden; background:var(--bg); color:var(--fg);
  font:13px/1.4 -apple-system,BlinkMacSystemFont,"Segoe UI",sans-serif; }
#app { display:flex; flex-direction:column; height:100%; }
#stage { flex:1; min-height:0; display:flex; align-items:center; justify-content:center; position:relative; padding:8px; }
video { max-width:100%; max-height:100%; background:#000; }
.audio { display:flex; flex-direction:column; align-items:center; gap:10px; max-width:100%; }
.audio svg { width:64px; height:64px; color:var(--accent); }
.audio .name { max-width:100%; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; color:var(--muted); }
.badge, .note { position:absolute; top:10px; left:10px; padding:2px 8px; border-radius:10px;
  font-size:11px; background:var(--accent); color:#fff; }
.note { top:auto; bottom:10px; max-width:80%; background:transparent; color:#e06c75; }
.hidden { display:none !important; }
#controls { flex:none; display:flex; align-items:center; gap:8px; padding:8px 12px;
  border-top:1px solid var(--border); }
button { flex:none; border:0; background:transparent; color:var(--fg); cursor:pointer;
  width:28px; height:28px; display:flex; align-items:center; justify-content:center; border-radius:4px; }
button:hover { background:var(--border); }
button svg { width:18px; height:18px; fill:currentColor; }
.clock { flex:none; font-variant-numeric:tabular-nums; color:var(--muted); min-width:38px; text-align:center; }
input[type=range] { min-width:0; height:18px; accent-color:var(--accent); }
#seek { flex:1; }
#volume { flex:none; width:76px; }
</style></head><body>
<div id="app">
  <div id="stage">
    <div id="badge" class="badge hidden">__CONVERTED_TEXT__</div>
    <div id="note" class="note hidden"></div>
  </div>
  <div id="controls">
    <button id="play" title="" aria-label=""></button>
    <span id="current" class="clock">0:00</span>
    <input id="seek" type="range" min="0" max="0" step="0.1" value="0">
    <span id="duration" class="clock">0:00</span>
    <button id="mute" title="" aria-label=""></button>
    <input id="volume" type="range" min="0" max="1" step="0.01" value="1">
  </div>
</div>
<script>
var L = __LABELS__;
var name = __NAME__;
var kind = "__KIND__";
var note = __NOTE__;
var stage = document.getElementById("stage");
var play = document.getElementById("play");
var mute = document.getElementById("mute");
var seek = document.getElementById("seek");
var volume = document.getElementById("volume");
var current = document.getElementById("current");
var duration = document.getElementById("duration");
var ICON_PLAY = '<svg viewBox="0 0 24 24"><path d="M8 5l12 7-12 7z"/></svg>';
var ICON_PAUSE = '<svg viewBox="0 0 24 24"><path d="M8 5h3v14H8zM13 5h3v14h-3z"/></svg>';
var ICON_MUTE = '<svg viewBox="0 0 24 24"><path d="M4 9h4l5-4v14l-5-4H4z"/><path d="M16 9l5 6M21 9l-5 6" stroke="currentColor" stroke-width="1.8" fill="none"/></svg>';
var ICON_SOUND = '<svg viewBox="0 0 24 24"><path d="M4 9h4l5-4v14l-5-4H4z"/><path d="M16 8.5a5 5 0 0 1 0 7M18.5 6a8.5 8.5 0 0 1 0 12" stroke="currentColor" stroke-width="1.6" fill="none"/></svg>';

function clock(seconds) {
  if (!isFinite(seconds) || seconds < 0) seconds = 0;
  var s = Math.floor(seconds), h = Math.floor(s / 3600), m = Math.floor((s % 3600) / 60);
  return (h ? h + ":" + (m < 10 ? "0" : "") : "") + m + ":" + ("0" + (s % 60)).slice(-2);
}
var media = document.createElement(kind);
media.src = "__MEDIA_URL__";
media.preload = "metadata";
if (kind === "video") { media.controls = false; stage.insertBefore(media, stage.firstChild); }
else {
  var box = document.createElement("div");
  box.className = "audio";
  box.innerHTML = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6"><path d="M9 18V6l10-2v12M9 18a3 3 0 1 1-3-3 3 3 0 0 1 3 3zM19 16a3 3 0 1 1-3-3 3 3 0 0 1 3 3z"/></svg>';
  var label = document.createElement("span"); label.className = "name"; label.textContent = name;
  box.appendChild(label); stage.insertBefore(box, stage.firstChild); box.appendChild(media);
}
if ("__CONVERTED__" === "1") document.getElementById("badge").classList.remove("hidden");
if (note) { var n = document.getElementById("note"); n.textContent = note; n.classList.remove("hidden"); }

function syncPlay() { play.innerHTML = media.paused ? ICON_PLAY : ICON_PAUSE;
  play.title = media.paused ? L.play : L.pause; play.setAttribute("aria-label", play.title); }
function syncMute() { mute.innerHTML = media.muted || media.volume === 0 ? ICON_MUTE : ICON_SOUND;
  mute.title = media.muted ? L.unmute : L.mute; mute.setAttribute("aria-label", mute.title); }
play.addEventListener("click", function () {
  if (media.paused) { var p = media.play(); if (p && p.catch) p.catch(function () {}); } else media.pause();
});
mute.addEventListener("click", function () { media.muted = !media.muted; syncMute(); });
seek.addEventListener("input", function () { media.currentTime = Number(seek.value); current.textContent = clock(seek.value); });
volume.addEventListener("input", function () { media.volume = Number(volume.value); media.muted = media.volume === 0; syncMute(); });
media.addEventListener("loadedmetadata", function () {
  seek.max = isFinite(media.duration) ? media.duration : 0;
  duration.textContent = clock(media.duration);
  volume.value = media.volume; syncMute(); syncPlay();
  var p = media.play(); if (p && p.catch) p.catch(function () {});
});
media.addEventListener("timeupdate", function () { seek.value = media.currentTime; current.textContent = clock(media.currentTime); });
media.addEventListener("play", syncPlay);
media.addEventListener("pause", syncPlay);
media.addEventListener("ended", syncPlay);
media.addEventListener("error", function () { var n = document.getElementById("note");
  n.textContent = (media.error && media.error.message) || "Cannot play this file."; n.classList.remove("hidden"); });
syncPlay(); syncMute();
</script></body></html>"##;

/// 一只活着的 WebView2 播放器子窗口。
pub(crate) struct CodeMediaPlayer {
    pub(crate) webview: Rc<WebView>,
    visible: Cell<bool>,
    bounds: Cell<Option<Bounds<Pixels>>>,
}

impl CodeMediaPlayer {
    pub(crate) fn new(webview: WebView) -> Rc<Self> {
        let webview = Rc::new(webview);
        let _ = webview.set_visible(false);
        Rc::new(Self {
            webview,
            visible: Cell::new(false),
            bounds: Cell::new(None),
        })
    }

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

/// 只放行播放器自己的地址：别的导航请求拦掉，免得子窗口变成浏览器。
fn navigation_allowed(url: String) -> bool {
    if url.is_empty()
        || url.starts_with("about:")
        || url.starts_with("data:")
        || url.starts_with("blob:")
    {
        return true;
    }
    url.starts_with("ngymedia://") || url.contains("ngymedia.localhost")
}

fn protocol_response(request: Request<Vec<u8>>, state: &Arc<Mutex<ProtocolState>>) -> Response<Cow<'static, [u8]>> {
    let snapshot = state.lock().ok().map(|state| (state.html.clone(), state.source.clone()));
    let Some((html, source)) = snapshot else {
        return text_response(StatusCode::INTERNAL_SERVER_ERROR, "text/plain", "No player state.".into());
    };
    match request.uri().path() {
        "/index.html" | "/" => text_response(StatusCode::OK, "text/html; charset=utf-8", html),
        "/current" => match source {
            Some(source) => media_response(&request, &source),
            None => text_response(StatusCode::NOT_FOUND, "text/plain", "No media loaded.".into()),
        },
        _ => text_response(StatusCode::NOT_FOUND, "text/plain", "Not found.".into()),
    }
}

/// 从 gpui 窗口复制原生句柄，供异步创建 WebView2 的 future 使用。
pub(crate) struct PlayerParentWindow(raw_window_handle::Win32WindowHandle);

impl raw_window_handle::HasWindowHandle for PlayerParentWindow {
    fn window_handle(
        &self,
    ) -> Result<raw_window_handle::WindowHandle<'_>, raw_window_handle::HandleError> {
        Ok(unsafe {
            raw_window_handle::WindowHandle::borrow_raw(raw_window_handle::RawWindowHandle::Win32(
                self.0,
            ))
        })
    }
}

pub(crate) fn player_parent_window(window: &Window) -> Option<PlayerParentWindow> {
    let handle = raw_window_handle::HasWindowHandle::window_handle(window).ok()?;
    match handle.as_raw() {
        raw_window_handle::RawWindowHandle::Win32(win32) => Some(PlayerParentWindow(win32)),
        _ => None,
    }
}

pub(crate) async fn build_player(
    parent: &PlayerParentWindow,
    state: Arc<Mutex<ProtocolState>>,
) -> wry::Result<WebView> {
    WebViewBuilder::new()
        .with_visible(false)
        .with_background_color((30, 30, 30, 255))
        .with_url(PLAYER_URL)
        .with_navigation_handler(navigation_allowed)
        .with_custom_protocol(PROTOCOL.into(), move |_, request| {
            protocol_response(request, &state)
        })
        .build_as_child_async(parent)
        .await
}

/// 把 WebView2 子窗口摆到元素布局框里的 gpui 元素（与 HTML 预览同形）。
struct CodeMediaPlayerElement {
    view: Rc<CodeMediaPlayer>,
}

impl Element for CodeMediaPlayerElement {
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
                    let _ = webview.focus_parent();
                }
            });
        });
    }
}

/// 播放器主体：占满编辑区，停靠态让开左侧的拖动带。
pub(crate) fn media_player_body(view: &Rc<CodeMediaPlayer>, docked: bool) -> AnyElement {
    let mut body = v_flex()
        .id("code-media-player")
        .flex_1()
        .min_h(px(0.))
        .min_w(px(0.))
        .w_full();
    if docked {
        body = body.pl(px(FILE_COLUMN_HANDLE_BAND_WIDTH));
    }
    body.child(CodeMediaPlayerElement { view: view.clone() })
        .into_any_element()
}

/// 供纯逻辑测试：Range 头解析不依赖 WebView。
#[cfg(test)]
pub(crate) fn test_parse_range(header: &str) -> Option<(u64, u64)> {
    parse_range(header)
}

/// 供纯逻辑测试：生成的页面含控件与媒体地址。
#[cfg(test)]
pub(crate) fn test_player_html(lang: Lang) -> String {
    player_html(lang, "demo.mp3", "audio", false, "", true)
}

