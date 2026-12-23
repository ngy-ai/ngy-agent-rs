//! Live browser tests: a real installed Chrome or Edge drives CDP against a
//! throwaway HTTP server on 127.0.0.1, mirroring the source's
//! `test/tools/web_browser/web_browser_test.py`. Skipped when no browser is
//! installed.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use agent_rs::tools::web_browser::browser::browser_available;
use agent_rs::tools::web_browser::{EMPTY_PAGE_TEXT, execute_with, render};
use agent_rs::tools::{PermissionMode, ToolEnv};
use serde_json::{Map, Value, json};
use tempfile::TempDir;

const PAGE_HTML: &str = r#"<!DOCTYPE html>
<html>
<head>
  <title>Example Domain</title>
  <style>body { color: red; } .gone { display: none; }</style>
</head>
<body>
  <nav>Site menu</nav>
  <h1>Example Domain</h1>
  <p>This domain is for <b>examples</b> and <a href="/docs">docs</a>.</p>
  <ul>
    <li>first</li>
    <li>second</li>
  </ul>
  <pre>def add(a, b):
    return a + b</pre>
  <div hidden>secret-token</div>
  <div class="gone">css-hidden</div>
  <div id="app">loading-placeholder</div>
  <footer>footer text</footer>
  <script>
    document.getElementById('app').textContent = 'built by javascript';
  </script>
</body>
</html>
"#;

const BINARY_BODY: &[u8] = b"\x00\x01\x02BINARY";
const PNG_MAGIC: &[u8] = b"\x89PNG\r\n\x1a\n";

/// These live tests each launch a headless Chrome/Edge. Running all four at
/// once on a small CI runner starves the browsers and makes a navigation time
/// out (seen on GitHub Actions), so they take turns.
static LIVE_BROWSER_LOCK: Mutex<()> = Mutex::new(());

fn lock_live_browser() -> std::sync::MutexGuard<'static, ()> {
    LIVE_BROWSER_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

struct TestServer {
    address: SocketAddr,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl TestServer {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind test server");
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let handle = thread::spawn(move || {
            while !flag.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        thread::spawn(move || serve(stream));
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            address,
            stop,
            handle: Some(handle),
        }
    }

    fn base(&self) -> String {
        format!("http://{}", self.address)
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn respond(stream: &mut TcpStream, status: &str, headers: &[(&str, &str)], body: &[u8]) {
    let mut head = format!("HTTP/1.1 {status}\r\nConnection: close\r\n");
    for (name, value) in headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str(&format!("Content-Length: {}\r\n\r\n", body.len()));
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}

fn serve(mut stream: TcpStream) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let mut request = Vec::new();
    let mut chunk = [0u8; 2048];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => return,
            Ok(count) => {
                request.extend_from_slice(&chunk[..count]);
                if request.windows(4).any(|window| window == b"\r\n\r\n") {
                    break;
                }
            }
        }
    }
    let text = String::from_utf8_lossy(&request);
    let path = text
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .unwrap_or("/")
        .split('?')
        .next()
        .unwrap_or("/")
        .to_string();

    let latin_html: Vec<u8> = {
        let mut bytes = b"<html><head><title>Kaffee</title></head><body><p>caf".to_vec();
        bytes.push(0xE9);
        bytes.extend_from_slice(b"</p></body></html>");
        bytes
    };
    let huge_text = ("0123456789".repeat(20) + "\n").repeat(400);

    match path.as_str() {
        "/page.html" => respond(
            &mut stream,
            "200 OK",
            &[("Content-Type", "text/html; charset=utf-8")],
            PAGE_HTML.as_bytes(),
        ),
        "/latin.html" => respond(
            &mut stream,
            "200 OK",
            &[("Content-Type", "text/html; charset=iso-8859-1")],
            &latin_html,
        ),
        "/plain.txt" => respond(
            &mut stream,
            "200 OK",
            &[("Content-Type", "text/plain; charset=utf-8")],
            b"line one\nline two\n",
        ),
        "/data.json" => respond(
            &mut stream,
            "200 OK",
            &[("Content-Type", "application/json")],
            b"{\"ok\": true}",
        ),
        "/binary.bin" => respond(
            &mut stream,
            "200 OK",
            &[
                ("Content-Type", "application/octet-stream"),
                ("Content-Disposition", "attachment; filename=body.bin"),
            ],
            BINARY_BODY,
        ),
        "/huge.txt" => respond(
            &mut stream,
            "200 OK",
            &[("Content-Type", "text/plain; charset=utf-8")],
            huge_text.as_bytes(),
        ),
        "/empty.html" => respond(
            &mut stream,
            "200 OK",
            &[("Content-Type", "text/html; charset=utf-8")],
            b"<html><body></body></html>",
        ),
        "/redirect-same" => respond(&mut stream, "302 Found", &[("Location", "/page.html")], b""),
        "/redirect-other" => respond(
            &mut stream,
            "302 Found",
            &[("Location", "http://example.invalid/page.html")],
            b"",
        ),
        "/redirect-loop" => respond(
            &mut stream,
            "302 Found",
            &[("Location", "/redirect-loop")],
            b"",
        ),
        _ => respond(
            &mut stream,
            "404 Not Found",
            &[("Content-Type", "text/plain; charset=utf-8")],
            b"not found",
        ),
    }
}

fn env_with(directory: &TempDir, max_tokens: i64) -> ToolEnv {
    let mut env = ToolEnv::new(directory.path().to_str(), PermissionMode::DenyAll);
    env.max_tokens = max_tokens;
    env.scratch_dir = Some(directory.path().to_path_buf());
    env
}

fn arguments(url: &str, action: Option<&str>) -> Map<String, Value> {
    let mut map = Map::new();
    map.insert("url".to_string(), json!(url));
    if let Some(action) = action {
        map.insert("action".to_string(), json!(action));
    }
    map
}

fn browse(env: &ToolEnv, url: &str, action: Option<&str>) -> (Value, agent_rs::tools::ToolOutcome) {
    let outcome = execute_with(env, &arguments(url, action), Some(30.0)).expect("tool outcome");
    let payload: Value = serde_json::from_str(&outcome.model_text)
        .unwrap_or_else(|_| panic!("model_text is not JSON: {}", outcome.model_text));
    (payload, outcome)
}

fn skip_without_browser() -> bool {
    if !browser_available() {
        eprintln!("skipping live web_browser test: no Chrome or Edge installed");
        true
    } else {
        false
    }
}

#[test]
fn rendered_page_matches_the_browser_contract() {
    if skip_without_browser() {
        return;
    }
    let _guard = lock_live_browser();
    let server = TestServer::start();
    let directory = TempDir::new().unwrap();
    let env = env_with(&directory, 25_000);

    let (page, outcome) = browse(&env, &format!("{}/page.html", server.base()), None);
    assert!(page.get("error").is_none(), "{page}");
    assert_eq!(page["title"], json!("Example Domain"));
    assert_eq!(page["url"], json!(format!("{}/page.html", server.base())));
    assert_eq!(page["action"], json!("navigate"));
    assert_eq!(page["truncated"], json!(false));
    let text = page["content"].as_str().expect("content");
    assert!(
        text.contains("This domain is for examples and docs."),
        "{text}"
    );
    assert!(text.contains("\nfirst\nsecond\n"), "{text:?}");
    assert!(!text.contains("- first"));
    assert!(text.contains("    return a + b"), "{text:?}");
    assert!(!text.contains("**"));
    assert!(!text.contains("]("));
    assert!(!text.contains("```"));
    assert!(text.contains("built by javascript"));
    assert!(!text.contains("loading-placeholder"));
    assert!(!text.contains("secret-token"));
    assert!(!text.contains("css-hidden"));
    assert!(!text.contains("color: red"));
    assert!(text.contains("Site menu"));
    assert!(text.contains("footer text"));
    assert!(outcome.images.is_empty());
    assert!(page.get("screenshot_path").is_none());

    let (plain, _) = browse(&env, &format!("{}/plain.txt", server.base()), None);
    assert_eq!(plain["content"], json!("line one\nline two\n"));
    assert_eq!(plain["title"], json!(""));

    let (data, _) = browse(&env, &format!("{}/data.json", server.base()), None);
    assert_eq!(data["content"], json!("{\"ok\": true}"));

    let (latin, _) = browse(&env, &format!("{}/latin.html", server.base()), None);
    assert_eq!(latin["title"], json!("Kaffee"));
    assert!(latin["content"].as_str().unwrap().contains("café"));

    let (empty, _) = browse(&env, &format!("{}/empty.html", server.base()), None);
    assert_eq!(empty["content"], json!(EMPTY_PAGE_TEXT));
}

#[test]
fn screenshot_action_saves_a_viewport_png() {
    if skip_without_browser() {
        return;
    }
    let _guard = lock_live_browser();
    let server = TestServer::start();
    let directory = TempDir::new().unwrap();
    let env = env_with(&directory, 25_000);
    let (page, outcome) = browse(
        &env,
        &format!("{}/page.html", server.base()),
        Some("screenshot"),
    );
    assert_eq!(page["action"], json!("screenshot"));
    assert!(
        page["content"]
            .as_str()
            .unwrap()
            .contains("This domain is for examples and docs.")
    );
    let path = page["screenshot_path"].as_str().expect("screenshot_path");
    let bytes = std::fs::read(path).expect("screenshot file");
    assert_eq!(&bytes[..8], PNG_MAGIC);
    assert!(bytes.len() > 1000, "png is {} bytes", bytes.len());
    let width = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
    let height = u32::from_be_bytes(bytes[20..24].try_into().unwrap());
    assert_eq!((width, height), (1280, 800), "viewport size");
    assert_eq!(outcome.images.len(), 1);
    assert_eq!(outcome.images[0].path, path);
    assert_eq!(outcome.images[0].mime_type, "image/png");
}

#[test]
fn redirects_and_http_failures_match_the_contract() {
    if skip_without_browser() {
        return;
    }
    let _guard = lock_live_browser();
    let server = TestServer::start();
    let directory = TempDir::new().unwrap();
    let env = env_with(&directory, 25_000);

    let (same, _) = browse(&env, &format!("{}/redirect-same", server.base()), None);
    assert!(same.get("error").is_none(), "{same}");
    assert_eq!(same["url"], json!(format!("{}/page.html", server.base())));
    assert_eq!(same["title"], json!("Example Domain"));

    let (other, _) = browse(&env, &format!("{}/redirect-other", server.base()), None);
    assert_eq!(other["reason"], json!("cross_host_redirect"));
    assert_eq!(
        other["redirect_to"],
        json!("http://example.invalid/page.html")
    );
    assert_eq!(other["code"], json!(302));
    assert_eq!(
        other["url"],
        json!(format!("{}/redirect-other", server.base()))
    );
    assert!(
        other["error"]
            .as_str()
            .unwrap()
            .contains("REDIRECT DETECTED")
    );

    let (looped, _) = browse(&env, &format!("{}/redirect-loop", server.base()), None);
    assert_eq!(looped["reason"], json!("too_many_redirects"));

    let (missing, _) = browse(&env, &format!("{}/missing", server.base()), None);
    assert_eq!(missing["reason"], json!("http_error"));
    assert_eq!(missing["code"], json!(404));
    assert_eq!(missing["title"], json!("HTTP 404"));
    assert_eq!(missing["url"], json!(format!("{}/missing", server.base())));

    let dead = TcpListener::bind("127.0.0.1:0").unwrap();
    let dead_address = dead.local_addr().unwrap();
    drop(dead);
    let (refused, _) = browse(&env, &format!("http://{dead_address}/"), None);
    assert_eq!(refused["reason"], json!("connection_failed"));
    assert_eq!(refused["title"], json!("Error"));

    let (binary, _) = browse(&env, &format!("{}/binary.bin", server.base()), None);
    assert_eq!(binary["reason"], json!("not_text"));
    assert_eq!(binary["media_type"], json!("application/octet-stream"));
    assert_eq!(binary["bytes"], json!(BINARY_BODY.len()));
}

#[test]
fn content_cap_and_token_budget_persist_match_the_contract() {
    if skip_without_browser() {
        return;
    }
    let _guard = lock_live_browser();
    let server = TestServer::start();
    let directory = TempDir::new().unwrap();
    let url = format!("{}/huge.txt", server.base());

    let wide = env_with(&directory, 25_000);
    let (capped, _) = browse(&wide, &url, None);
    assert_eq!(capped["truncated"], json!(true));
    assert_eq!(capped["content_truncated"], json!(false));
    let content = capped["content"].as_str().unwrap();
    assert!(content.ends_with("[truncated]"));
    assert!(content.chars().count() <= 50_000);

    let narrow = env_with(&directory, 200);
    let (persisted, _) = browse(&narrow, &url, None);
    assert_eq!(persisted["content_truncated"], json!(true));
    assert!(
        persisted["content"]
            .as_str()
            .unwrap()
            .contains("--- preview ---")
    );
    let saved_path = persisted["persisted_path"]
        .as_str()
        .expect("persisted_path");
    let saved = std::fs::read_to_string(saved_path).unwrap();
    assert!(saved.chars().count() > persisted["content"].as_str().unwrap().chars().count());
    assert_eq!(saved, render::clamp(&saved).0);
}
