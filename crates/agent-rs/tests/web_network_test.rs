//! Live mock-server replay of `web_search` and `web_fetch`, generated from the
//! real Python tools in `fixtures/web_tools.json`.

use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use agent_rs::events::EventEmitter;
use agent_rs::tools::ToolRegistry;
use agent_rs::tools::{PermissionMode, ToolEnv};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use dao_rs::Store;
use dao_rs::WebBackendConfig;
use serde_json::{Map, Value, json};

fn fixture() -> Value {
    serde_json::from_str(include_str!("../fixtures/web_backends.json")).expect("web fixture")
}

fn object(value: &Value) -> Map<String, Value> {
    value.as_object().cloned().expect("arguments object")
}

#[derive(Debug, Clone)]
struct MockCall {
    method: String,
    path: String,
    query: String,
    body: Option<Value>,
    authorization: Option<String>,
    x_api_key: Option<String>,
    ocp_key: Option<String>,
}

struct MockServer {
    base: String,
    calls: Arc<Mutex<Vec<MockCall>>>,
}

fn many_html() -> String {
    let mut out = String::from("<html><body>");
    for index in 0..25 {
        out.push_str(&format!(
            "<div class=\"result\"><h2 class=\"result__title\"><a class=\"result__a\" href=\"https://example.com/item/{index}\">Item {index}</a></h2><a class=\"result__snippet\" href=\"#\">Snippet number {index} with enough words to fill some space in the rendered list.</a></div>"
        ));
    }
    out.push_str("</body></html>");
    out
}

fn page_html() -> &'static [u8] {
    b"<!DOCTYPE html>\n<html>\n<head>\n  <title>Example Domain</title>\n  <style>body { color: red; }</style>\n  <script>alert('not content')</script>\n</head>\n<body>\n  <h1>Example Domain</h1>\n  <p>This domain is for <b>examples</b> and <a href=\"/docs\">docs</a>.</p>\n  <ul>\n    <li>first</li>\n    <li>second\n      <ul><li>nested</li></ul>\n    </li>\n  </ul>\n  <pre>def add(a, b):\n    return a + b</pre>\n  <table>\n    <tr><th>Name</th><th>Value</th></tr>\n    <tr><td>a</td><td>1</td></tr>\n  </table>\n  <div hidden>secret-token</div>\n</body>\n</html>\n"
}

fn large_text() -> String {
    ("0123456789".repeat(20) + "\n").repeat(300)
}

fn start_mock(fixture: &Value) -> MockServer {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock server");
    let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let calls = Arc::new(Mutex::new(Vec::new()));
    let thread_calls = calls.clone();
    let markup = &fixture["ddg_markup"];
    let ddg_results = markup["results"]
        .as_str()
        .expect("ddg results markup")
        .to_string();
    let ddg_empty = markup["empty"]
        .as_str()
        .expect("ddg empty markup")
        .to_string();
    let ddg_challenge = markup["challenge"]
        .as_str()
        .expect("ddg challenge markup")
        .to_string();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
            handle_connection(
                &mut stream,
                &thread_calls,
                &ddg_results,
                &ddg_empty,
                &ddg_challenge,
            );
        }
    });
    MockServer { base, calls }
}

fn handle_connection(
    stream: &mut TcpStream,
    calls: &Arc<Mutex<Vec<MockCall>>>,
    ddg_results: &str,
    ddg_empty: &str,
    ddg_challenge: &str,
) {
    let mut raw = Vec::new();
    let mut buffer = [0_u8; 4096];
    let header_end;
    loop {
        let Ok(count) = stream.read(&mut buffer) else {
            return;
        };
        if count == 0 {
            return;
        }
        raw.extend_from_slice(&buffer[..count]);
        if let Some(index) = raw.windows(4).position(|window| window == b"\r\n\r\n") {
            header_end = index + 4;
            break;
        }
    }
    let head = String::from_utf8_lossy(&raw[..header_end]).to_string();
    let mut lines = head.split("\r\n");
    let request_line = lines.next().unwrap_or("");
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("GET").to_string();
    let target = parts.next().unwrap_or("/").to_string();
    let mut headers = HashMap::new();
    for line in lines {
        if let Some((key, value)) = line.split_once(':') {
            headers.insert(key.trim().to_ascii_lowercase(), value.trim().to_string());
        }
    }
    let content_length: usize = headers
        .get("content-length")
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    while raw.len() < header_end + content_length {
        let Ok(count) = stream.read(&mut buffer) else {
            return;
        };
        if count == 0 {
            break;
        }
        raw.extend_from_slice(&buffer[..count]);
    }
    let body_bytes = &raw[header_end..raw.len().min(header_end + content_length)];
    let body_json = if body_bytes.is_empty() {
        None
    } else {
        serde_json::from_slice::<Value>(body_bytes).ok()
    };
    let (path, query) = target
        .split_once('?')
        .map(|(path, query)| (path.to_string(), query.to_string()))
        .unwrap_or((target.clone(), String::new()));
    calls.lock().unwrap().push(MockCall {
        method: method.clone(),
        path: path.clone(),
        query,
        body: body_json.clone(),
        authorization: headers.get("authorization").cloned(),
        x_api_key: headers.get("x-api-key").cloned(),
        ocp_key: headers.get("ocp-apim-subscription-key").cloned(),
    });

    let large = large_text();
    let page = page_html();
    let response: (u16, &str, Option<&str>, Vec<u8>, Option<&str>) = match (
        method.as_str(),
        path.as_str(),
    ) {
        ("GET", "/ddg/") => (
            200,
            "OK",
            Some("text/html; charset=utf-8"),
            ddg_results.as_bytes().to_vec(),
            None,
        ),
        ("GET", "/ddg/empty") => (
            200,
            "OK",
            Some("text/html; charset=utf-8"),
            ddg_empty.as_bytes().to_vec(),
            None,
        ),
        ("GET", "/ddg/many") => (
            200,
            "OK",
            Some("text/html; charset=utf-8"),
            many_html().into_bytes(),
            None,
        ),
        ("GET", "/ddg/challenge") => (
            200,
            "OK",
            Some("text/html; charset=utf-8"),
            ddg_challenge.as_bytes().to_vec(),
            None,
        ),
        ("GET", "/ddg/broken") => (
            500,
            "Internal Server Error",
            Some("text/plain; charset=utf-8"),
            b"upstream failed".to_vec(),
            None,
        ),
        ("GET", "/bing/v7.0/search") => {
            if headers.get("ocp-apim-subscription-key").map(String::as_str) != Some("bing-key") {
                (
                    401,
                    "Unauthorized",
                    Some("application/json"),
                    b"{\"error\": \"bad key\"}".to_vec(),
                    None,
                )
            } else {
                (200, "OK", Some("application/json; charset=utf-8"), json!({"webPages": {"value": [{"name": "Bing One", "url": "https://bing.example/one", "snippet": "Bing"}]}}).to_string().into_bytes(), None)
            }
        }
        ("GET", "/page.html") => (
            200,
            "OK",
            Some("text/html; charset=utf-8"),
            page.to_vec(),
            None,
        ),
        ("GET", "/latin.html") => (
            200,
            "OK",
            Some("text/html; charset=iso-8859-1"),
            b"<html><head><title>Kaffee</title></head><body><p>caf\xe9</p></body></html>".to_vec(),
            None,
        ),
        ("GET", "/plain.txt") => (
            200,
            "OK",
            Some("text/plain; charset=utf-8"),
            b"line one\nline two\n".to_vec(),
            None,
        ),
        ("GET", "/data.json") => (
            200,
            "OK",
            Some("application/json"),
            b"{\"ok\": true}".to_vec(),
            None,
        ),
        ("GET", "/binary.bin") => (
            200,
            "OK",
            Some("application/octet-stream"),
            b"\x00\x01\x02BINARY".to_vec(),
            None,
        ),
        ("GET", "/large.txt") => (
            200,
            "OK",
            Some("text/plain; charset=utf-8"),
            large.clone().into_bytes(),
            None,
        ),
        ("GET", "/empty.html") => (
            200,
            "OK",
            Some("text/html; charset=utf-8"),
            b"<html><body></body></html>".to_vec(),
            None,
        ),
        ("GET", "/redirect-same") => (302, "Found", None, Vec::new(), Some("/page.html")),
        ("GET", "/redirect-other") => (
            302,
            "Found",
            None,
            Vec::new(),
            Some("http://example.invalid/page.html"),
        ),
        ("GET", "/redirect-loop") => (302, "Found", None, Vec::new(), Some("/redirect-loop")),
        ("POST", "/tavily/search") => {
            if body_json
                .as_ref()
                .and_then(|value| value.get("api_key"))
                .and_then(Value::as_str)
                != Some("tavily-key")
            {
                (
                    401,
                    "Unauthorized",
                    Some("application/json"),
                    b"{\"error\": \"bad key\"}".to_vec(),
                    None,
                )
            } else {
                (200, "OK", Some("application/json; charset=utf-8"), json!({"results": [{"title": "Tavily One", "url": "https://tavily.example/one", "content": "First"}, {"title": "Second", "url": "https://second.example/two", "content": "Second"}]}).to_string().into_bytes(), None)
            }
        }
        ("POST", "/tavily/badjson") => (
            200,
            "OK",
            Some("text/html; charset=utf-8"),
            b"<html>not json</html>".to_vec(),
            None,
        ),
        ("POST", "/serper/search") => {
            if headers.get("x-api-key").map(String::as_str) != Some("serper-key") {
                (
                    401,
                    "Unauthorized",
                    Some("application/json"),
                    b"{\"error\": \"bad key\"}".to_vec(),
                    None,
                )
            } else {
                (200, "OK", Some("application/json; charset=utf-8"), json!({"organic": [{"title": "Serper One", "link": "https://serper.example/one", "snippet": "Serper"}]}).to_string().into_bytes(), None)
            }
        }
        ("POST", "/deepseek/search") => {
            if headers.get("authorization").map(String::as_str) != Some("Bearer deepseek-key") {
                (
                    401,
                    "Unauthorized",
                    Some("application/json"),
                    b"{\"error\": \"bad key\"}".to_vec(),
                    None,
                )
            } else {
                (200, "OK", Some("application/json; charset=utf-8"), json!({"results": [{"title": "DeepSeek One", "url": "https://deepseek.example/one", "snippet": "Short snippet", "summary": "Long summary written for the model"}, {"title": "DeepSeek Two", "url": "https://deepseek.example/two", "snippet": "Only a snippet here", "summary": ""}]}).to_string().into_bytes(), None)
            }
        }
        ("POST", "/deepseek/fetch") => {
            if headers.get("authorization").map(String::as_str) != Some("Bearer fetch-key") {
                (
                    401,
                    "Unauthorized",
                    Some("application/json"),
                    b"{\"error\": {\"message\": \"Authentication Fails\"}}".to_vec(),
                    None,
                )
            } else {
                (200, "OK", Some("application/json; charset=utf-8"), json!({"title": "DeepSeek Rendered", "content": "# Heading\n\nRendered by DeepSeek."}).to_string().into_bytes(), None)
            }
        }
        ("POST", "/deepseek/large") => (
            200,
            "OK",
            Some("application/json; charset=utf-8"),
            json!({"title": "Large", "content": large})
                .to_string()
                .into_bytes(),
            None,
        ),
        ("POST", "/deepseek/error") => (
            402,
            "Payment Required",
            Some("application/json; charset=utf-8"),
            b"{\"error\": {\"message\": \"Insufficient Balance\"}}".to_vec(),
            None,
        ),
        _ => (
            404,
            "Not Found",
            Some("text/plain; charset=utf-8"),
            b"not found".to_vec(),
            None,
        ),
    };
    let (status, reason, content_type, body, location) = response;
    let mut head = format!("HTTP/1.1 {status} {reason}\r\n");
    if let Some(content_type) = content_type {
        head.push_str(&format!("Content-Type: {content_type}\r\n"));
    }
    if let Some(location) = location {
        head.push_str(&format!("Location: {location}\r\n"));
    }
    head.push_str(&format!(
        "Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    ));
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(&body);
    let _ = stream.flush();
}

fn normalize_result(value: &mut Value, base: &str, persisted: Option<(&str, &str)>) {
    match value {
        Value::Object(map) => {
            for (key, item) in map.iter_mut() {
                if key == "duration_ms" {
                    *item = json!(0);
                } else {
                    normalize_result(item, base, persisted);
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                normalize_result(item, base, persisted);
            }
        }
        Value::String(text) => {
            *text = text.replace(base, "<base>");
            if let Some((path, suffix)) = persisted {
                *text = text.replace(path, &format!("<out>/<file>{suffix}"));
            }
        }
        _ => {}
    }
}

fn suffix_of(path: &str) -> String {
    Path::new(path)
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| format!(".{ext}"))
        .unwrap_or_default()
}

fn normalized_calls(server: &MockServer) -> Value {
    let calls = server.calls.lock().unwrap().clone();
    let mut value = Value::Array(
        calls
            .into_iter()
            .map(|call| {
                let mut map = Map::new();
                map.insert("method".to_string(), json!(call.method));
                map.insert("path".to_string(), json!(call.path));
                map.insert("query".to_string(), json!(call.query));
                map.insert("body".to_string(), call.body.unwrap_or(Value::Null));
                map.insert(
                    "authorization".to_string(),
                    call.authorization.map(Value::String).unwrap_or(Value::Null),
                );
                map.insert(
                    "x_api_key".to_string(),
                    call.x_api_key.map(Value::String).unwrap_or(Value::Null),
                );
                map.insert(
                    "ocp_key".to_string(),
                    call.ocp_key.map(Value::String).unwrap_or(Value::Null),
                );
                Value::Object(map)
            })
            .collect(),
    );
    normalize_result(&mut value, &server.base, None);
    value
}

#[test]
fn search_backend_cases_match_the_source() {
    let fixture = fixture();
    let server = start_mock(&fixture);
    for case in fixture["search_backend_cases"]
        .as_array()
        .expect("search cases")
    {
        let label = case["label"].as_str().expect("label");
        server.calls.lock().unwrap().clear();
        let tmp = tempfile::tempdir().expect("tempdir");
        let mut env = ToolEnv::new(None, PermissionMode::AutoApprove);
        env.scratch_dir = Some(tmp.path().to_path_buf());
        env.max_tokens = case["max_tokens"].as_i64().unwrap_or(0);
        let backend = WebBackendConfig {
            provider: case["provider"].as_str().unwrap_or("").to_string(),
            api_key: case["api_key"].as_str().unwrap_or("").to_string(),
            base_url: format!("{}{}", server.base, case["route"].as_str().unwrap_or("")),
            source: "test".to_string(),
        };
        let args = object(&case["args"]);
        let outcome = agent_rs::tools::web_search::execute_with(&env, &args, &backend, Some(5.0));
        let mut got: Value = serde_json::from_str(&outcome.model_text).expect("receipt JSON");
        let persisted = got
            .get("persisted_path")
            .and_then(Value::as_str)
            .map(str::to_string);
        if let Some(path) = &persisted {
            let suffix = suffix_of(path);
            assert_eq!(
                suffix,
                case["persisted_suffix"].as_str().unwrap_or(""),
                "{label}: persisted suffix"
            );
            let text = fs::read_to_string(path).expect("persisted search file");
            assert_eq!(
                text,
                case["persisted_text"].as_str().unwrap_or(""),
                "{label}: persisted text"
            );
        }
        let persisted_ref = persisted
            .as_deref()
            .map(|path| (path, suffix_of(path)))
            .map(|(path, suffix)| (path, suffix))
            .map(|(path, suffix)| (path.to_string(), suffix));
        normalize_result(
            &mut got,
            &server.base,
            persisted_ref
                .as_ref()
                .map(|(path, suffix)| (path.as_str(), suffix.as_str())),
        );
        assert_eq!(got, case["expected"], "{label}");
        assert_eq!(normalized_calls(&server), case["calls"], "{label}: calls");
    }
}

#[test]
fn fetch_backend_cases_match_the_source() {
    let fixture = fixture();
    let server = start_mock(&fixture);
    for case in fixture["fetch_backend_cases"]
        .as_array()
        .expect("fetch cases")
    {
        let label = case["label"].as_str().expect("label");
        server.calls.lock().unwrap().clear();
        let tmp = tempfile::tempdir().expect("tempdir");
        let mut env = ToolEnv::new(None, PermissionMode::AutoApprove);
        env.scratch_dir = Some(tmp.path().to_path_buf());
        env.max_tokens = case["max_tokens"].as_i64().unwrap_or(0);
        let provider = case["provider"].as_str().unwrap_or("builtin");
        let backend = WebBackendConfig {
            provider: provider.to_string(),
            api_key: case["api_key"].as_str().unwrap_or("").to_string(),
            base_url: if matches!(provider, "deepseek" | "deepsearch") {
                format!(
                    "{}{}",
                    server.base,
                    case["base_route"].as_str().unwrap_or("")
                )
            } else {
                String::new()
            },
            source: "test".to_string(),
        };
        let args = object(&json!({
            "url": format!("{}{}", server.base, case["route"].as_str().unwrap_or(""))
        }));
        let outcome = agent_rs::tools::web_fetch::execute_with(&env, &args, &backend, Some(5.0));
        let mut got: Value = serde_json::from_str(&outcome.model_text).expect("receipt JSON");
        let persisted = got
            .get("persisted_path")
            .and_then(Value::as_str)
            .map(str::to_string);
        if let Some(path) = &persisted {
            let suffix = suffix_of(path);
            assert_eq!(
                suffix,
                case["persisted_suffix"].as_str().unwrap_or(""),
                "{label}: persisted suffix"
            );
            let bytes = fs::read(path).expect("persisted fetch file");
            if let Some(text) = case["persisted_text"].as_str() {
                assert_eq!(String::from_utf8(bytes).unwrap(), text, "{label}: text");
            } else if let Some(encoded) = case["persisted_b64"].as_str() {
                let expected = STANDARD.decode(encoded).expect("base64 expected");
                assert_eq!(bytes, expected, "{label}: bytes");
            }
        }
        let persisted_ref = persisted
            .as_deref()
            .map(|path| (path.to_string(), suffix_of(path)));
        normalize_result(
            &mut got,
            &server.base,
            persisted_ref
                .as_ref()
                .map(|(path, suffix)| (path.as_str(), suffix.as_str())),
        );
        assert_eq!(got, case["expected"], "{label}");
        assert_eq!(normalized_calls(&server), case["calls"], "{label}: calls");
    }
}

fn settings_store(search: &Value, fetch: &Value) -> Arc<Mutex<Store>> {
    let escape = |text: String| text.replace('\'', "''");
    let dump = format!(
        "CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL, updated_at TEXT NOT NULL);\
         INSERT INTO settings (key, value, updated_at) VALUES ('web_search_config', '{}', '2026-12-17T00:00:00+00:00');\
         INSERT INTO settings (key, value, updated_at) VALUES ('web_fetch_config', '{}', '2026-12-17T00:00:00+00:00');",
        escape(search.to_string()),
        escape(fetch.to_string())
    );
    let store = Store::from_dump(&dump).expect("settings store");
    store.ensure_policy_tables().expect("policy tables");
    Arc::new(Mutex::new(store))
}

#[test]
fn runtime_dispatch_uses_the_stored_backends_and_reads_persisted_output() {
    let fixture = fixture();
    let server = start_mock(&fixture);
    server.calls.lock().unwrap().clear();
    let search = json!({
        "provider": "duckduckgo",
        "api_key": "",
        "base_url": format!("{}/ddg/many", server.base),
    });
    let fetch = json!({"provider": "builtin", "api_key": "", "base_url": ""});
    let tmp = tempfile::tempdir().expect("tempdir");
    let store = settings_store(&search, &fetch);
    let mut env = ToolEnv::new(None, PermissionMode::AutoApprove);
    env.store = Some(store.clone());
    env.scratch_dir = Some(tmp.path().to_path_buf());
    env.access.extra_read_roots.push(tmp.path().to_path_buf());
    // A tight budget forces web_search to persist its output; read_file shares
    // that budget in the source too, so reading the large persisted file back
    // uses a second registry with the default budget.
    env.max_tokens = 200;
    env.session_id = "runtime-web".to_string();
    let registry = ToolRegistry::new(
        Arc::new(env),
        vec![
            "web_search".to_string(),
            "web_fetch".to_string(),
            "read_file".to_string(),
        ],
    );
    let search_outcome = registry
        .execute_tool(
            "web_search",
            &object(&json!({"query": "items", "num_results": 20})),
            &EventEmitter::disabled(),
        )
        .expect("search call");
    let search_json: Value = serde_json::from_str(&search_outcome.model_text)
        .unwrap_or_else(|error| panic!("search receipt: {error}: {}", search_outcome.model_text));
    assert_eq!(search_json["result_count"], 20);
    assert_eq!(search_json["content_truncated"], true);
    let persisted = search_json["persisted_path"]
        .as_str()
        .expect("persisted search path");
    assert!(persisted.starts_with(&tmp.path().to_string_lossy().replace('\\', "/")));

    let mut read_env = ToolEnv::new(None, PermissionMode::AutoApprove);
    read_env.store = Some(store);
    read_env.scratch_dir = Some(tmp.path().to_path_buf());
    read_env
        .access
        .extra_read_roots
        .push(tmp.path().to_path_buf());
    read_env.session_id = "runtime-web".to_string();
    let read_registry = ToolRegistry::new(Arc::new(read_env), vec!["read_file".to_string()]);
    let read = read_registry
        .execute_tool(
            "read_file",
            &object(&json!({"file_path": persisted})),
            &EventEmitter::disabled(),
        )
        .expect("read persisted output");
    let read_json: Value = serde_json::from_str(&read.model_text).expect("read payload");
    assert!(
        read_json["content"]
            .as_str()
            .unwrap_or("")
            .contains("Search results for \"items\" via duckduckgo")
    );

    let fetch_outcome = registry
        .execute_tool(
            "web_fetch",
            &object(&json!({"url": format!("{}/plain.txt", server.base)})),
            &EventEmitter::disabled(),
        )
        .expect("fetch call");
    let fetch_json: Value = serde_json::from_str(&fetch_outcome.model_text).expect("fetch receipt");
    assert_eq!(fetch_json["content"], "line one\nline two\n");
    assert_eq!(fetch_json["provider"], "builtin");
    assert_eq!(server.calls.lock().unwrap().len(), 2);
}

#[test]
fn invalid_arguments_are_returned_as_tool_results_without_network() {
    let env = ToolEnv::new(None, PermissionMode::AutoApprove);
    let backend = WebBackendConfig {
        provider: "duckduckgo".to_string(),
        api_key: String::new(),
        base_url: "http://127.0.0.1:1/never".to_string(),
        source: "test".to_string(),
    };
    let search = agent_rs::tools::web_search::execute_with(
        &env,
        &object(&json!({"query": "a"})),
        &backend,
        Some(1.0),
    );
    let search: Value = serde_json::from_str(&search.model_text).expect("search error");
    assert_eq!(search["reason"], "invalid_query");

    let fetch = agent_rs::tools::web_fetch::execute_with(
        &env,
        &object(&json!({"url": "ftp://example.com/x"})),
        &backend,
        Some(1.0),
    );
    let fetch: Value = serde_json::from_str(&fetch.model_text).expect("fetch error");
    assert_eq!(fetch["reason"], "unsupported_scheme");
    assert_eq!(fetch["scheme"], "ftp");
}
