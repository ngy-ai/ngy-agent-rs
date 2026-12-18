//! One page on the DevTools connection: navigate, guard the host, read the
//! painted text and shoot the viewport, from `agent/tools/web_browser/rendered.py`.
//!
//! The host guard uses CDP `Fetch` at the Request stage, exactly like the source:
//! only main-frame `Document` requests are paused, so a redirect to another host
//! is blocked before the request leaves while the approved page's own assets
//! (fonts, images, scripts) still load. A cross-host redirect is reported as a
//! `RenderedPage.redirect_to` value rather than followed.

use std::collections::{BTreeMap, HashSet};
use std::time::{Duration, Instant};

use base64::Engine as _;
use serde_json::{Value, json};

use crate::web_urls::{FetchUrl, loose_host};

use super::browser::LaunchedBrowser;
use super::cdp::{CdpError, error_text};
use super::errors::{
    WebBrowserError, not_text_error, overall_timeout, timeout_error, translate_error,
};
use super::limits::{
    LAUNCH_ALLOWANCE_SECONDS, LOCALE, NETWORK_IDLE_MILLIS, TIMEZONE, timeout_millis, viewport,
};

pub const READ_TITLE: &str = "document.title";
pub const READ_TEXT: &str = "document.body ? document.body.innerText : ''";

#[derive(Debug, Clone)]
pub struct RenderedPage {
    pub requested_url: String,
    pub url: String,
    pub status: u16,
    pub title: String,
    pub text: String,
    pub content_type: String,
    pub screenshot: Option<Vec<u8>>,
    pub redirect_to: Option<String>,
}

#[derive(Debug, Clone)]
struct DocResponse {
    status: u16,
    status_text: String,
    headers: BTreeMap<String, String>,
}

#[derive(Default)]
struct PageState {
    host: String,
    main_frame: String,
    navigating: bool,
    blocked: Vec<String>,
    documents: Vec<DocResponse>,
    redirect_status: Vec<u16>,
    load_loaders: HashSet<String>,
    idle_loaders: HashSet<String>,
    main_url: Option<String>,
    navigation_error: Option<String>,
    download_begun: bool,
}

pub struct PageSession {
    browser: LaunchedBrowser,
    state: PageState,
    session_id: String,
}

fn lowercase_headers(headers: Option<&Value>) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    if let Some(Value::Object(map)) = headers {
        for (key, value) in map {
            if let Some(text) = value.as_str() {
                out.insert(key.to_lowercase(), text.to_string());
            }
        }
    }
    out
}

fn setup_error(error: CdpError, timeout: f64) -> WebBrowserError {
    match error {
        CdpError::Timeout => overall_timeout(timeout),
        CdpError::Closed(detail) | CdpError::Io(detail) => WebBrowserError::new(
            format!("Chromium closed before the page finished loading: {detail}"),
            "browser_failed",
        ),
        other => translate_error(&other.to_string(), timeout),
    }
}

fn navigation_error(error: CdpError, timeout: f64) -> WebBrowserError {
    match error {
        CdpError::Timeout => timeout_error(timeout),
        CdpError::Closed(detail) | CdpError::Io(detail) => WebBrowserError::new(
            format!("Chromium closed before the page finished loading: {detail}"),
            "browser_failed",
        ),
        other => translate_error(&other.to_string(), timeout),
    }
}

fn open_call(
    connection: &mut super::cdp::CdpConnection,
    session: Option<&str>,
    deadline: Instant,
    timeout: f64,
    method: &str,
    params: Value,
) -> Result<Value, WebBrowserError> {
    connection
        .request(method, params, session, deadline)
        .map_err(|error| setup_error(error, timeout))
}

impl PageSession {
    pub fn open(
        mut browser: LaunchedBrowser,
        timeout: f64,
        deadline: Instant,
    ) -> Result<Self, WebBrowserError> {
        let session_id = browser.session_id.clone();
        let session = Some(session_id.as_str());
        let connection = &mut browser.connection;
        open_call(
            connection,
            session,
            deadline,
            timeout,
            "Page.enable",
            json!({}),
        )?;
        open_call(
            connection,
            session,
            deadline,
            timeout,
            "Page.setLifecycleEventsEnabled",
            json!({"enabled": true}),
        )?;
        open_call(
            connection,
            session,
            deadline,
            timeout,
            "Network.enable",
            json!({}),
        )?;
        let (width, height) = viewport();
        let _ = connection.request(
            "Emulation.setDeviceMetricsOverride",
            json!({
                "width": width,
                "height": height,
                "deviceScaleFactor": 1,
                "mobile": false,
            }),
            session,
            deadline,
        );
        let _ = connection.request(
            "Emulation.setTimezoneOverride",
            json!({"timezoneId": TIMEZONE}),
            session,
            deadline,
        );
        let _ = connection.request(
            "Emulation.setLocaleOverride",
            json!({"locale": LOCALE}),
            session,
            deadline,
        );
        let frame_tree = open_call(
            connection,
            session,
            deadline,
            timeout,
            "Page.getFrameTree",
            json!({}),
        )?;
        let main_frame = frame_tree
            .get("frameTree")
            .and_then(|tree| tree.get("frame"))
            .and_then(|frame| frame.get("id"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if main_frame.is_empty() {
            return Err(translate_error("the page has no main frame", timeout));
        }
        open_call(
            connection,
            session,
            deadline,
            timeout,
            "Fetch.enable",
            json!({
                "patterns": [{
                    "urlPattern": "*",
                    "resourceType": "Document",
                    "requestStage": "Request",
                }]
            }),
        )?;
        Ok(Self {
            browser,
            state: PageState {
                main_frame,
                ..Default::default()
            },
            session_id,
        })
    }

    fn send_quiet(&mut self, method: &str, params: Value) {
        let _ = self
            .browser
            .connection
            .send(method, params, Some(&self.session_id));
    }

    fn handle_event(&mut self, message: &Value) {
        if message.get("sessionId").and_then(Value::as_str) != Some(self.session_id.as_str()) {
            return;
        }
        let method = message.get("method").and_then(Value::as_str).unwrap_or("");
        let params = message.get("params").cloned().unwrap_or(Value::Null);
        match method {
            "Page.lifecycleEvent" => {
                let name = params.get("name").and_then(Value::as_str).unwrap_or("");
                let loader = params.get("loaderId").and_then(Value::as_str).unwrap_or("");
                if !loader.is_empty() {
                    if name == "load" {
                        self.state.load_loaders.insert(loader.to_string());
                    } else if name == "networkIdle" {
                        self.state.idle_loaders.insert(loader.to_string());
                    }
                }
            }
            "Page.frameNavigated" => {
                if let Some(frame) = params.get("frame")
                    && frame.get("parentId").is_none()
                    && let Some(url) = frame.get("url").and_then(Value::as_str)
                {
                    self.state.main_url = Some(url.to_string());
                }
            }
            "Fetch.requestPaused" => {
                let request_id = params
                    .get("requestId")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let url = params
                    .get("request")
                    .and_then(|request| request.get("url"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let frame_id = params.get("frameId").and_then(Value::as_str).unwrap_or("");
                let host = loose_host(&url)
                    .map(|host| host.trim_end_matches('.').to_string())
                    .unwrap_or_default();
                let cross_host = frame_id == self.state.main_frame
                    && !host.is_empty()
                    && host != self.state.host;
                if cross_host {
                    if self.state.navigating {
                        self.state.blocked.push(url);
                    }
                    self.send_quiet(
                        "Fetch.failRequest",
                        json!({"requestId": request_id, "errorReason": "Aborted"}),
                    );
                } else {
                    self.send_quiet("Fetch.continueRequest", json!({"requestId": request_id}));
                }
            }
            "Network.requestWillBeSent" => {
                let kind = params.get("type").and_then(Value::as_str).unwrap_or("");
                let frame_id = params.get("frameId").and_then(Value::as_str).unwrap_or("");
                if kind == "Document"
                    && frame_id == self.state.main_frame
                    && let Some(redirect) = params.get("redirectResponse")
                    && let Some(status) = redirect.get("status").and_then(Value::as_u64)
                    && (300..400).contains(&status)
                {
                    self.state.redirect_status.push(status as u16);
                }
            }
            "Network.responseReceived" => {
                let kind = params.get("type").and_then(Value::as_str).unwrap_or("");
                let frame_id = params.get("frameId").and_then(Value::as_str).unwrap_or("");
                if kind == "Document"
                    && frame_id == self.state.main_frame
                    && let Some(response) = params.get("response")
                {
                    let status = response.get("status").and_then(Value::as_u64).unwrap_or(0) as u16;
                    if (300..400).contains(&status) {
                        self.state.redirect_status.push(status);
                    } else {
                        let status_text = response
                            .get("statusText")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        let headers = lowercase_headers(response.get("headers"));
                        self.state.documents.push(DocResponse {
                            status,
                            status_text,
                            headers,
                        });
                    }
                }
            }
            "Network.loadingFailed" => {
                let kind = params.get("type").and_then(Value::as_str).unwrap_or("");
                let frame_id = params.get("frameId").and_then(Value::as_str).unwrap_or("");
                if kind == "Document"
                    && frame_id == self.state.main_frame
                    && let Some(error) = params.get("errorText").and_then(Value::as_str)
                    && !error.is_empty()
                {
                    self.state
                        .navigation_error
                        .get_or_insert_with(|| error.to_string());
                }
            }
            "Page.downloadWillBegin" => {
                self.state.download_begun = true;
            }
            _ => {}
        }
    }

    fn request(
        &mut self,
        method: &str,
        params: Value,
        deadline: Instant,
    ) -> Result<Value, CdpError> {
        let id = self
            .browser
            .connection
            .send(method, params, Some(&self.session_id))?;
        loop {
            let Some(message) = self.browser.connection.recv(deadline)? else {
                return Err(CdpError::Timeout);
            };
            if let Some(message_id) = message.get("id").and_then(Value::as_u64) {
                if message_id == id {
                    if let Some(error) = message.get("error") {
                        return Err(CdpError::Remote(error_text(error)));
                    }
                    return Ok(message.get("result").cloned().unwrap_or(Value::Null));
                }
                continue;
            }
            if message.get("method").is_some() {
                self.handle_event(&message);
            }
        }
    }

    fn wait_until(
        &mut self,
        deadline: Instant,
        mut predicate: impl FnMut(&PageState) -> bool,
    ) -> Result<bool, CdpError> {
        loop {
            if predicate(&self.state) {
                return Ok(true);
            }
            let Some(message) = self.browser.connection.recv(deadline)? else {
                return Ok(predicate(&self.state));
            };
            if message.get("method").is_some() {
                self.handle_event(&message);
            }
        }
    }

    fn evaluate(&mut self, expression: &str, deadline: Instant) -> String {
        let Ok(result) = self.request(
            "Runtime.evaluate",
            json!({"expression": expression, "returnByValue": true}),
            deadline,
        ) else {
            return String::new();
        };
        if result.get("exceptionDetails").is_some() {
            return String::new();
        }
        match result.get("result").and_then(|value| value.get("value")) {
            Some(Value::String(text)) => text.clone(),
            _ => String::new(),
        }
    }

    fn page_url(&mut self, deadline: Instant, fallback: &str) -> String {
        let evaluated = self.evaluate("location.href", deadline);
        if !evaluated.is_empty() {
            return evaluated;
        }
        if let Some(url) = &self.state.main_url
            && !url.is_empty()
        {
            return url.clone();
        }
        fallback.to_string()
    }

    fn download_not_text(&self, target: &FetchUrl) -> WebBrowserError {
        let document = self.state.documents.last();
        let media = document
            .and_then(|doc| doc.headers.get("content-type"))
            .map(|header| super::limits::media_type_of(header))
            .unwrap_or_default();
        let media = (!media.is_empty()).then_some(media.as_str());
        let size = document
            .and_then(|doc| doc.headers.get("content-length"))
            .and_then(|value| value.trim().parse::<i64>().ok())
            .unwrap_or(0);
        not_text_error(media, size, &target.url)
    }

    fn redirect_result(&mut self, target: &FetchUrl, deadline: Instant) -> RenderedPage {
        let current = self.page_url(deadline, &target.url);
        let url = if current.starts_with("http://") || current.starts_with("https://") {
            current
        } else {
            target.url.clone()
        };
        let status = self.state.redirect_status.last().copied().unwrap_or(0);
        let redirect_to = self.state.blocked.last().cloned().unwrap_or_default();
        RenderedPage {
            requested_url: target.url.clone(),
            url,
            status,
            title: String::new(),
            text: String::new(),
            content_type: String::new(),
            screenshot: None,
            redirect_to: Some(redirect_to),
        }
    }

    fn capture_screenshot(&mut self, deadline: Instant) -> Option<Vec<u8>> {
        let result = self
            .request(
                "Page.captureScreenshot",
                json!({
                    "format": "png",
                    "fromSurface": true,
                    "captureBeyondViewport": false,
                }),
                deadline,
            )
            .ok()?;
        let data = result.get("data").and_then(Value::as_str)?;
        base64::engine::general_purpose::STANDARD.decode(data).ok()
    }

    pub fn render(
        &mut self,
        target: &FetchUrl,
        screenshot: bool,
        timeout: f64,
        overall_deadline: Instant,
    ) -> Result<RenderedPage, WebBrowserError> {
        let timeout_ms = timeout_millis(timeout);
        let nav_deadline = Instant::now() + Duration::from_millis(timeout_ms);
        self.state.host = target.host.clone();
        self.state.navigating = true;
        self.state.blocked.clear();
        self.state.documents.clear();
        self.state.redirect_status.clear();
        self.state.load_loaders.clear();
        self.state.idle_loaders.clear();
        self.state.navigation_error = None;
        self.state.download_begun = false;

        let navigate = self.request("Page.navigate", json!({"url": target.url}), nav_deadline);
        let (loader_id, navigate_error, is_download) = match navigate {
            Err(CdpError::Timeout) => {
                self.state.navigating = false;
                if !self.state.blocked.is_empty() {
                    return Ok(self.redirect_result(target, overall_deadline));
                }
                if self.state.download_begun {
                    return Err(self.download_not_text(target));
                }
                return Err(timeout_error(timeout).with("url", json!(target.url)));
            }
            Err(error) => {
                self.state.navigating = false;
                if !self.state.blocked.is_empty() {
                    return Ok(self.redirect_result(target, overall_deadline));
                }
                if self.state.download_begun {
                    return Err(self.download_not_text(target));
                }
                let mut failure = navigation_error(error, timeout);
                failure
                    .details
                    .entry("url".to_string())
                    .or_insert_with(|| json!(target.url));
                return Err(failure);
            }
            Ok(result) => {
                let error_text = result
                    .get("errorText")
                    .and_then(Value::as_str)
                    .filter(|text| !text.is_empty())
                    .map(str::to_string);
                let loader = result
                    .get("loaderId")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let download = result
                    .get("isDownload")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                (loader, error_text, download)
            }
        };

        if let Some(error_text) = navigate_error {
            self.state.navigating = false;
            if !self.state.blocked.is_empty() {
                return Ok(self.redirect_result(target, overall_deadline));
            }
            if is_download
                || self.state.download_begun
                || error_text.to_lowercase().contains("download is starting")
            {
                return Err(self.download_not_text(target));
            }
            let mut failure = translate_error(&error_text, timeout);
            failure
                .details
                .entry("url".to_string())
                .or_insert_with(|| json!(target.url));
            return Err(failure);
        }
        if is_download {
            self.state.navigating = false;
            if !self.state.blocked.is_empty() {
                return Ok(self.redirect_result(target, overall_deadline));
            }
            return Err(self.download_not_text(target));
        }

        let already_loaded = loader_id.is_empty() || self.state.load_loaders.contains(&loader_id);
        let mut wait_failure = None;
        if !already_loaded {
            match self.wait_until(nav_deadline, |state| {
                state.load_loaders.contains(&loader_id) || state.navigation_error.is_some()
            }) {
                Ok(_) => {}
                Err(error) => wait_failure = Some(error),
            }
        }
        let loaded = loader_id.is_empty() || self.state.load_loaders.contains(&loader_id);
        self.state.navigating = false;
        if !self.state.blocked.is_empty() {
            return Ok(self.redirect_result(target, overall_deadline));
        }
        if !loaded {
            if let Some(error) = wait_failure {
                if self.state.download_begun {
                    return Err(self.download_not_text(target));
                }
                let mut failure = navigation_error(error, timeout);
                failure
                    .details
                    .entry("url".to_string())
                    .or_insert_with(|| json!(target.url));
                return Err(failure);
            }
            if let Some(error_text) = self.state.navigation_error.clone() {
                if self.state.download_begun {
                    return Err(self.download_not_text(target));
                }
                let mut failure = translate_error(&error_text, timeout);
                failure
                    .details
                    .entry("url".to_string())
                    .or_insert_with(|| json!(target.url));
                return Err(failure);
            }
            if self.state.download_begun {
                return Err(self.download_not_text(target));
            }
            return Err(timeout_error(timeout).with("url", json!(target.url)));
        }

        let document = self.state.documents.last().cloned();
        let status = document.as_ref().map(|doc| doc.status).unwrap_or(0);
        let status_text = document
            .as_ref()
            .map(|doc| doc.status_text.clone())
            .unwrap_or_default();
        let headers = document
            .as_ref()
            .map(|doc| doc.headers.clone())
            .unwrap_or_default();
        let content_type = headers.get("content-type").cloned().unwrap_or_default();
        let media_type = {
            let media_type = super::limits::media_type_of(&content_type);
            if media_type.is_empty() {
                "text/html".to_string()
            } else {
                media_type
            }
        };
        let page_url = self.page_url(overall_deadline, &target.url);

        if status >= 400 {
            let message = format!(
                "The server answered {} {}",
                status,
                if status_text.is_empty() {
                    ""
                } else {
                    status_text.as_str()
                }
            )
            .trim()
            .to_string()
                + ".";
            return Err(WebBrowserError::new(message, "http_error")
                .with("url", json!(page_url))
                .with("code", json!(status))
                .with("code_text", json!(status_text))
                .with("content_type", json!(content_type)));
        }
        if !super::limits::is_textual(&media_type) {
            let size = headers
                .get("content-length")
                .and_then(|value| value.trim().parse::<i64>().ok())
                .unwrap_or(0);
            return Err(not_text_error(Some(&media_type), size, &page_url));
        }

        let idle_wait = timeout_ms.min(NETWORK_IDLE_MILLIS);
        let idle_deadline = Instant::now() + Duration::from_millis(idle_wait);
        let already_idle = loader_id.is_empty() || self.state.idle_loaders.contains(&loader_id);
        if !already_idle {
            let _ = self.wait_until(idle_deadline, |state| {
                state.idle_loaders.contains(&loader_id)
            });
        }
        let title = self.evaluate(READ_TITLE, overall_deadline);
        let text = self.evaluate(READ_TEXT, overall_deadline);
        let png = if screenshot {
            self.capture_screenshot(overall_deadline)
        } else {
            None
        };
        let final_url = self.page_url(overall_deadline, &target.url);
        Ok(RenderedPage {
            requested_url: target.url.clone(),
            url: final_url,
            status,
            title,
            text,
            content_type,
            screenshot: png,
            redirect_to: None,
        })
    }
}

/// One browse call: launch, render, and always tear the browser down.
pub fn browse_page(
    target: &FetchUrl,
    screenshot: bool,
    timeout: f64,
) -> Result<RenderedPage, WebBrowserError> {
    let overall_seconds = (timeout + LAUNCH_ALLOWANCE_SECONDS).max(0.001);
    let overall_deadline =
        Instant::now() + Duration::from_millis((overall_seconds * 1000.0) as u64);
    let browser = super::browser::launch(timeout, overall_deadline)?;
    let mut session = PageSession::open(browser, timeout, overall_deadline)?;
    session.render(target, screenshot, timeout, overall_deadline)
}
