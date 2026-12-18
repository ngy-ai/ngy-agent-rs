//! Launching the browser process, opening its DevTools target and tearing it
//! down, adapted from `agent/tools/web_browser/chromium.py`.
//!
//! The source launches Playwright's bundled Chromium (falling back to Chrome,
//! then Edge) on a dedicated thread. The Rust port has no bundled engine and no
//! Playwright, so it launches an installed Chrome or Edge with a temporary
//! profile and drives the same Chromium DevTools Protocol directly. Each call
//! still owns one process and one page, and `WEB_BROWSER_CHANNEL` still forces a
//! single channel without fallback.

use std::env;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::tools::process_group::ProcessTree;

use super::cdp::{CdpConnection, CdpError};
use super::errors::{WebBrowserError, browser_unavailable, overall_timeout};
use super::limits::{channel, viewport};
use super::ws::{WebSocket, WsError};

const LAUNCH_PORT_TIMEOUT_SECONDS: u64 = 30;
const STDERR_TAIL_BYTES: usize = 8 * 1024;

pub struct LaunchedBrowser {
    pub connection: CdpConnection,
    pub target_id: String,
    pub session_id: String,
    child: Child,
    tree: ProcessTree,
    profile: PathBuf,
    closed: bool,
}

fn which_in_path(name: &str) -> Option<PathBuf> {
    if name.contains('/') || (cfg!(windows) && name.contains('\\')) {
        let path = PathBuf::from(name);
        return path.is_file().then_some(path);
    }
    let path = env::var_os("PATH")?;
    for directory in env::split_paths(&path) {
        let candidate = directory.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
        #[cfg(windows)]
        if candidate.extension().is_none() {
            let executable = directory.join(format!("{name}.exe"));
            if executable.is_file() {
                return Some(executable);
            }
        }
    }
    None
}

fn channel_candidates(channel_name: &str) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    #[cfg(windows)]
    {
        let relative: &[&str] = match channel_name {
            "chrome" => &["Google", "Chrome", "Application", "chrome.exe"],
            "msedge" => &["Microsoft", "Edge", "Application", "msedge.exe"],
            _ => &[],
        };
        if !relative.is_empty() {
            for base in [
                env::var_os("ProgramFiles"),
                env::var_os("ProgramFiles(x86)"),
                env::var_os("LOCALAPPDATA"),
            ]
            .into_iter()
            .flatten()
            {
                let mut path = PathBuf::from(base);
                for part in relative {
                    path.push(part);
                }
                candidates.push(path);
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        match channel_name {
            "chrome" => {
                candidates.push(PathBuf::from(
                    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
                ));
                if let Some(home) = env::var_os("HOME") {
                    candidates.push(
                        PathBuf::from(home)
                            .join("Applications/Google Chrome.app/Contents/MacOS/Google Chrome"),
                    );
                }
            }
            "msedge" => {
                candidates.push(PathBuf::from(
                    "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
                ));
                if let Some(home) = env::var_os("HOME") {
                    candidates.push(
                        PathBuf::from(home)
                            .join("Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge"),
                    );
                }
            }
            _ => {}
        }
    }
    let path_names: &[&str] = match channel_name {
        "chrome" => &[
            "google-chrome",
            "google-chrome-stable",
            "chromium",
            "chromium-browser",
        ],
        "msedge" => &["microsoft-edge", "microsoft-edge-stable"],
        _ => &[],
    };
    for name in path_names {
        if let Some(found) = which_in_path(name) {
            candidates.push(found);
        }
    }
    candidates
}

/// Resolve the browser executable for an explicit channel or the default order.
///
/// The source tries Playwright's bundled Chromium, then `chrome`, then `msedge`.
/// Without a bundled engine the port tries installed Chrome, then Edge.
pub fn executable_for(selected: Option<&str>) -> Result<PathBuf, String> {
    if let Some(selected) = selected {
        if !matches!(selected, "chrome" | "msedge") {
            return Err(format!("unknown browser channel '{selected}'"));
        }
        return channel_candidates(selected)
            .into_iter()
            .find(|path| path.is_file())
            .ok_or_else(|| format!("channel '{selected}' was not found"));
    }
    for name in ["chrome", "msedge"] {
        if let Some(path) = channel_candidates(name)
            .into_iter()
            .find(|path| path.is_file())
        {
            return Ok(path);
        }
    }
    Err("no installed Chrome or Edge browser was found".to_string())
}

pub fn browser_available() -> bool {
    executable_for(None).is_ok()
}

fn stderr_tail(stderr: &Arc<Mutex<Vec<u8>>>) -> String {
    let guard = stderr.lock().unwrap_or_else(|error| error.into_inner());
    let text = String::from_utf8_lossy(&guard);
    text.lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("")
        .trim()
        .chars()
        .take(300)
        .collect()
}

fn remove_profile(profile: &Path) {
    for attempt in 0..20 {
        match fs::remove_dir_all(profile) {
            Ok(()) => return,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
            Err(_) if attempt < 19 => std::thread::sleep(Duration::from_millis(50)),
            Err(_) => return,
        }
    }
}

fn terminate(child: &mut Child, tree: &ProcessTree, profile: &Path) {
    let _ = tree.kill();
    let _ = child.kill();
    let _ = child.wait();
    remove_profile(profile);
}

fn setup_failure(error: CdpError, timeout: f64, selected: Option<&str>) -> WebBrowserError {
    match error {
        CdpError::Timeout => overall_timeout(timeout),
        other => browser_unavailable(
            &format!("the browser did not answer the DevTools handshake: {other}"),
            selected,
        ),
    }
}

pub fn launch(timeout: f64, overall_deadline: Instant) -> Result<LaunchedBrowser, WebBrowserError> {
    let selected = channel();
    let executable = executable_for(selected.as_deref())
        .map_err(|detail| browser_unavailable(&detail, selected.as_deref()))?;
    let profile =
        env::temp_dir().join(format!("ngy-web-browser-{}", uuid::Uuid::new_v4().simple()));
    if let Err(error) = fs::create_dir_all(&profile) {
        return Err(browser_unavailable(
            &format!("cannot create the temporary profile: {error}"),
            selected.as_deref(),
        ));
    }
    let (width, height) = viewport();
    let mut command = Command::new(&executable);
    command.args([
        "--headless=new",
        "--disable-gpu",
        "--hide-scrollbars",
        "--mute-audio",
        "--no-first-run",
        "--no-default-browser-check",
        "--no-proxy-server",
        "--disable-background-networking",
        "--disable-component-update",
        "--disable-sync",
        "--disable-extensions",
        "--disable-default-apps",
        "--disable-translate",
        "--metrics-recording-only",
        "--safebrowsing-disable-auto-update",
        // Edge relaunches itself through a compatibility layer without this
        // switch, exiting the process we spawned before it writes its port.
        "--edge-skip-compat-layer-relaunch",
        "--remote-debugging-port=0",
        "--lang=en-US",
    ]);
    command.arg(format!("--user-data-dir={}", profile.display()));
    command.arg(format!("--window-size={width},{height}"));
    command.arg("about:blank");
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            let _ = fs::remove_dir_all(&profile);
            return Err(browser_unavailable(
                &format!("{error}"),
                selected.as_deref(),
            ));
        }
    };
    let tree = ProcessTree::attach(child.id());
    let stderr = Arc::new(Mutex::new(Vec::new()));
    if let Some(mut pipe) = child.stderr.take() {
        let sink = stderr.clone();
        std::thread::spawn(move || {
            let mut chunk = [0u8; 4096];
            loop {
                match pipe.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(count) => {
                        let mut tail = sink.lock().unwrap_or_else(|error| error.into_inner());
                        tail.extend_from_slice(&chunk[..count]);
                        if tail.len() > STDERR_TAIL_BYTES {
                            let drop = tail.len() - STDERR_TAIL_BYTES;
                            tail.drain(..drop);
                        }
                    }
                }
            }
        });
    }

    let port_file = profile.join("DevToolsActivePort");
    let launch_deadline =
        overall_deadline.min(Instant::now() + Duration::from_secs(LAUNCH_PORT_TIMEOUT_SECONDS));
    let (port, ws_path) = loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let tail = stderr_tail(&stderr);
                terminate(&mut child, &tree, &profile);
                let detail = if tail.is_empty() {
                    format!("the browser exited before opening a debugging port ({status})")
                } else {
                    format!("the browser exited before opening a debugging port ({status}): {tail}")
                };
                return Err(browser_unavailable(&detail, selected.as_deref()));
            }
            Ok(None) => {}
            Err(error) => {
                terminate(&mut child, &tree, &profile);
                return Err(browser_unavailable(
                    &format!("cannot check the browser process: {error}"),
                    selected.as_deref(),
                ));
            }
        }
        if let Ok(text) = fs::read_to_string(&port_file) {
            let mut lines = text.lines();
            let port = lines
                .next()
                .and_then(|line| line.trim().parse::<u16>().ok())
                .filter(|port| *port > 0);
            let ws_path = lines
                .next()
                .map(|line| line.trim().to_string())
                .filter(|path| path.starts_with('/'));
            if let (Some(port), Some(ws_path)) = (port, ws_path) {
                break (port, ws_path);
            }
        }
        let now = Instant::now();
        if now >= overall_deadline {
            terminate(&mut child, &tree, &profile);
            return Err(overall_timeout(timeout));
        }
        if now >= launch_deadline {
            terminate(&mut child, &tree, &profile);
            return Err(browser_unavailable(
                "the browser did not open a DevTools port within 30 seconds",
                selected.as_deref(),
            ));
        }
        std::thread::sleep(Duration::from_millis(25));
    };

    let ws_url = format!("ws://127.0.0.1:{port}{ws_path}");
    let ws = match WebSocket::connect(&ws_url, overall_deadline) {
        Ok(ws) => ws,
        Err(error) => {
            let timed_out = matches!(error, WsError::Timeout);
            terminate(&mut child, &tree, &profile);
            return Err(if timed_out {
                overall_timeout(timeout)
            } else {
                browser_unavailable(
                    &format!("cannot connect to the browser DevTools port: {error}"),
                    selected.as_deref(),
                )
            });
        }
    };
    let mut connection = CdpConnection::new(ws);
    let target_id = match connection
        .request(
            "Target.createTarget",
            json!({"url": "about:blank"}),
            None,
            overall_deadline,
        )
        .and_then(|result| {
            result
                .get("targetId")
                .and_then(Value::as_str)
                .map(str::to_string)
                .ok_or_else(|| CdpError::Protocol("browser returned no target id".to_string()))
        }) {
        Ok(target_id) => target_id,
        Err(error) => {
            drop(connection);
            terminate(&mut child, &tree, &profile);
            return Err(setup_failure(error, timeout, selected.as_deref()));
        }
    };
    let session_id = match connection
        .request(
            "Target.attachToTarget",
            json!({"targetId": target_id, "flatten": true}),
            None,
            overall_deadline,
        )
        .and_then(|result| {
            result
                .get("sessionId")
                .and_then(Value::as_str)
                .map(str::to_string)
                .ok_or_else(|| CdpError::Protocol("browser returned no session id".to_string()))
        }) {
        Ok(session_id) => session_id,
        Err(error) => {
            drop(connection);
            terminate(&mut child, &tree, &profile);
            return Err(setup_failure(error, timeout, selected.as_deref()));
        }
    };
    Ok(LaunchedBrowser {
        connection,
        target_id,
        session_id,
        child,
        tree,
        profile,
        closed: false,
    })
}

impl LaunchedBrowser {
    fn shutdown(&mut self) {
        if self.closed {
            return;
        }
        self.closed = true;
        let _ = self.connection.send("Browser.close", json!({}), None);
        let deadline = Instant::now() + Duration::from_millis(1500);
        loop {
            match self.child.try_wait() {
                Ok(Some(_)) | Err(_) => break,
                Ok(None) => {
                    if Instant::now() >= deadline {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
        }
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.tree.kill();
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
        remove_profile(&self.profile);
    }
}

impl Drop for LaunchedBrowser {
    fn drop(&mut self) {
        self.shutdown();
    }
}
