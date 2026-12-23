use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use code_rs::{
    LIVE_PREVIEW_ORIGIN, LIVE_PREVIEW_PROTOCOL, LivePreviewState, LivePreviewWatch,
    live_preview_entry, live_preview_response, live_preview_url,
};

struct TempTree {
    base: PathBuf,
    root: PathBuf,
}

impl TempTree {
    fn new(name: &str) -> Self {
        let base = std::env::temp_dir().join(format!(
            "ngy-live-preview-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&base).unwrap();
        let base = dunce::canonicalize(&base).unwrap();
        let root = base.join("workspace");
        fs::create_dir_all(&root).unwrap();
        Self { base, root }
    }
}

impl Drop for TempTree {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}

fn write(root: &Path, relative: &str, content: &str) {
    let path = root.join(relative);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
}

#[test]
fn entry_prefers_active_then_root_index_then_first_html() {
    let tree = TempTree::new("entry");
    write(&tree.root, "index.html", "<h1>index</h1>");
    write(&tree.root, "about.html", "<h1>about</h1>");
    write(&tree.root, "docs/page.html", "<h1>page</h1>");
    write(&tree.root, "node_modules/ignored.html", "<h1>ignored</h1>");
    write(&tree.root, "assets/logo.svg", "<svg/>");

    assert_eq!(
        live_preview_entry(&tree.root, Some("docs/page.html")).as_deref(),
        Some("docs/page.html"),
        "an active HTML tab wins even when index.html exists"
    );
    assert_eq!(
        live_preview_entry(&tree.root, None).as_deref(),
        Some("index.html")
    );

    fs::remove_file(tree.root.join("index.html")).unwrap();
    assert_eq!(
        live_preview_entry(&tree.root, None).as_deref(),
        Some("about.html")
    );

    fs::remove_file(tree.root.join("about.html")).unwrap();
    assert_eq!(
        live_preview_entry(&tree.root, None).as_deref(),
        Some("docs/page.html"),
        "nested HTML is found while node_modules is skipped"
    );

    fs::remove_file(tree.root.join("docs/page.html")).unwrap();
    assert_eq!(live_preview_entry(&tree.root, None), None);
    assert_eq!(
        live_preview_entry(&tree.root, Some("main.rs")),
        None,
        "non-HTML active files are not preview entries"
    );
    assert_eq!(
        live_preview_entry(&tree.root, Some("../outside.html")),
        None,
        "an active path escaping the workspace is not an entry"
    );
}

#[test]
fn serves_files_with_mime_and_confines_to_root() {
    let tree = TempTree::new("serve");
    write(&tree.root, "index.html", "<h1>Home</h1>");
    write(&tree.root, "style.css", "body { color: red; }");
    write(&tree.root, "app.js", "console.log('hi')");
    write(&tree.root, "data.json", "{\"ok\":true}");
    write(
        &tree.root,
        "logo.svg",
        "<svg xmlns=\"http://www.w3.org/2000/svg\"/>",
    );
    write(&tree.root, "docs/index.html", "<h1>Docs</h1>");
    write(&tree.root, "docs/my page.html", "<h1>Spaced</h1>");
    write(&tree.base, "secret.txt", "outside");

    let home = live_preview_response(&tree.root, "/index.html");
    assert_eq!(home.status, 200);
    assert_eq!(home.content_type, "text/html; charset=utf-8");
    assert_eq!(home.body, b"<h1>Home</h1>");

    let css = live_preview_response(&tree.root, "/style.css");
    assert_eq!(css.status, 200);
    assert_eq!(css.content_type, "text/css; charset=utf-8");
    assert_eq!(css.body, b"body { color: red; }");

    assert_eq!(
        live_preview_response(&tree.root, "/app.js").content_type,
        "text/javascript; charset=utf-8"
    );
    assert_eq!(
        live_preview_response(&tree.root, "/data.json").content_type,
        "application/json; charset=utf-8"
    );
    assert_eq!(
        live_preview_response(&tree.root, "/logo.svg").content_type,
        "image/svg+xml"
    );

    let spaced = live_preview_response(&tree.root, "/docs/my%20page.html");
    assert_eq!(spaced.status, 200);
    assert_eq!(spaced.body, b"<h1>Spaced</h1>");

    assert_eq!(
        live_preview_response(&tree.root, "/missing.html").status,
        404
    );
    assert_eq!(
        live_preview_response(&tree.root, "/../secret.txt").status,
        403
    );
    assert_eq!(
        live_preview_response(&tree.root, "/docs/%2e%2e/secret.txt").status,
        403
    );
    assert_eq!(
        live_preview_response(&tree.root, "/docs%5csecret.txt").status,
        403
    );

    let redirect = live_preview_response(&tree.root, "/docs");
    assert_eq!(redirect.status, 302);
    assert_eq!(redirect.location.as_deref(), Some("/docs/"));

    let docs = live_preview_response(&tree.root, "/docs/");
    assert_eq!(docs.status, 200);
    assert_eq!(docs.body, b"<h1>Docs</h1>");
}

#[test]
fn directory_listing_links_and_escapes_names() {
    let tree = TempTree::new("listing");
    write(&tree.root, "listing/a&b.html", "<p>amp</p>");
    fs::create_dir_all(tree.root.join("listing/sub")).unwrap();

    let response = live_preview_response(&tree.root, "/listing/");
    assert_eq!(response.status, 200);
    assert_eq!(response.content_type, "text/html; charset=utf-8");
    let body = String::from_utf8(response.body).unwrap();
    assert!(body.contains("href=\"a%26b.html\""), "{body}");
    assert!(body.contains(">a&amp;b.html<"), "{body}");
    assert!(body.contains("href=\"sub/\""), "{body}");
    assert!(body.contains("Index of /listing/"), "{body}");
}

#[test]
fn url_encodes_segments_and_uses_custom_protocol_origin() {
    assert_eq!(LIVE_PREVIEW_PROTOCOL, "ngylive");
    assert_eq!(LIVE_PREVIEW_ORIGIN, "http://ngylive.localhost");
    assert_eq!(live_preview_url(""), "http://ngylive.localhost/");
    assert_eq!(
        live_preview_url("docs/my page.html"),
        "http://ngylive.localhost/docs/my%20page.html"
    );
    assert_eq!(
        live_preview_url("docs\\a#b?.html"),
        "http://ngylive.localhost/docs/a%23b%3F.html"
    );
}

#[test]
fn watch_bumps_revision_and_clears_root_on_drop() {
    let tree = TempTree::new("watch");
    write(&tree.root, "index.html", "<h1>v1</h1>");
    let state = LivePreviewState::new();
    let watch = LivePreviewWatch::start(state.clone(), &tree.root).unwrap();
    assert_eq!(state.root().as_deref(), Some(tree.root.as_path()));

    let before = state.revision();
    write(&tree.root, "index.html", "<h1>v2</h1>");
    let deadline = Instant::now() + Duration::from_secs(2);
    while state.revision() == before && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(
        state.revision() > before,
        "writing a workspace file must bump the preview revision"
    );

    drop(watch);
    assert_eq!(state.root(), None);
}

#[test]
fn editor_buffers_override_disk_and_clear_with_the_watch() {
    let tree = TempTree::new("buffers");
    write(&tree.root, "index.html", "<h1>disk index</h1>");
    write(&tree.root, "style.css", "body { color: red; }");
    write(&tree.root, "docs/index.html", "<h1>disk docs</h1>");

    let state = LivePreviewState::new();
    let watch = LivePreviewWatch::start(state.clone(), &tree.root).unwrap();

    let before = state.revision();
    state.set_buffer("index.html", "<h1>buffer index</h1>");
    assert!(state.revision() > before);
    let home = state.response("/index.html");
    assert_eq!(home.status, 200);
    assert_eq!(home.content_type, "text/html; charset=utf-8");
    assert_eq!(home.body, b"<h1>buffer index</h1>");
    assert_eq!(state.response("/").body, b"<h1>buffer index</h1>");
    assert_eq!(state.response("/style.css").body, b"body { color: red; }");

    let before = state.revision();
    state.set_buffer("style.css", "body { color: blue; }");
    assert!(state.revision() > before);
    let css = state.response("/style.css");
    assert_eq!(css.content_type, "text/css; charset=utf-8");
    assert_eq!(css.body, b"body { color: blue; }");
    let stable = state.revision();
    state.set_buffer("style.css", "body { color: blue; }");
    assert_eq!(state.revision(), stable);

    let before = state.revision();
    state.set_buffer("Docs/Index.HTML", "<h1>buffer docs</h1>");
    assert!(state.revision() > before);
    assert_eq!(state.response("/docs/").body, b"<h1>buffer docs</h1>");

    let before = state.revision();
    state.remove_buffer("index.html");
    assert!(state.revision() > before);
    assert_eq!(state.response("/index.html").body, b"<h1>disk index</h1>");

    state.rename_buffer("style.css", "theme.css");
    write(&tree.root, "theme.css", "body { color: green; }");
    assert_eq!(state.response("/theme.css").body, b"body { color: blue; }");
    assert_eq!(state.response("/style.css").body, b"body { color: red; }");

    let before = state.revision();
    state.clear_buffers();
    assert!(state.revision() > before);
    assert_eq!(state.response("/theme.css").body, b"body { color: green; }");

    state.set_buffer("index.html", "<h1>buffer again</h1>");
    let before = state.revision();
    drop(watch);
    assert!(state.revision() > before);
    assert_eq!(state.root(), None);
    assert_eq!(state.response("/index.html").status, 404);
}

#[test]
fn custom_html_suffixes_are_served_as_html() {
    let tree = TempTree::new("custom-html");
    write(&tree.root, "page.tpl", "<h1>tpl</h1>");
    write(&tree.root, "notes.mdx", "# notes");

    let state = LivePreviewState::new();
    let watch = LivePreviewWatch::start(state.clone(), &tree.root).unwrap();
    assert_eq!(
        state.response("/page.tpl").content_type,
        "application/octet-stream",
        "没有配置规则时扩展名按原样回落"
    );

    let before = state.revision();
    state.set_html_suffixes(["tpl".to_string()]);
    assert!(state.revision() > before);
    let tpl = state.response("/page.tpl");
    assert_eq!(tpl.status, 200);
    assert_eq!(tpl.content_type, "text/html; charset=utf-8");
    assert_eq!(tpl.body, b"<h1>tpl</h1>");
    assert_eq!(
        state.response("/notes.mdx").content_type,
        "application/octet-stream"
    );

    // 编辑器未保存的覆盖正文沿用同一个自定义后缀的 HTML 类型。
    state.set_buffer("page.tpl", "<h1>dirty</h1>");
    let dirty = state.response("/page.tpl");
    assert_eq!(dirty.content_type, "text/html; charset=utf-8");
    assert_eq!(dirty.body, b"<h1>dirty</h1>");

    let stable = state.revision();
    state.set_html_suffixes(["tpl".to_string()]);
    assert_eq!(state.revision(), stable);
    drop(watch);
}
