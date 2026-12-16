//! 资源管理的 Material 文件图标选择（ADR-132）：对照 `dao-rs/fixtures/material_icons.json`。
//!
//! 夹具由 `dao-rs/fixtures/gen_material_icons.mjs` 在 node 里求值原网页
//! `web-admin/src/utils/fileIcons.js` 得到，覆盖映射表的每个键与一组边界名；
//! 这里还要确认映射能返回的每个图标都真的嵌进了窗口、能被 `AppAssets` 读到。

use std::path::PathBuf;

use crate::assets::material_icons::{
    self, ICONS, file_icon_id, folder_icon_id, icon_path,
};
use crate::assets::AppAssets;
use gpui_kit::AssetSource as _;

fn fixture() -> serde_json::Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("dao-rs")
        .join("fixtures")
        .join("material_icons.json");
    let text = std::fs::read_to_string(&path).expect("material_icons.json is readable");
    serde_json::from_str(&text).expect("material_icons.json is valid JSON")
}

#[test]
fn file_icons_follow_the_original_javascript() {
    let fixture = fixture();
    let cases = fixture["files"].as_array().expect("files array");
    assert!(
        cases.len() >= 180,
        "the corpus should cover the mapping tables, got {}",
        cases.len()
    );
    for case in cases {
        let name = case["name"].as_str().expect("file name");
        let icon = case["icon"].as_str().expect("file icon");
        let url = case["url"].as_str().expect("file url");
        assert_eq!(file_icon_id(name), icon, "file {name:?}");
        let expected_path = url.strip_prefix('/').expect("url starts with /");
        assert_eq!(icon_path(icon), expected_path, "path for {name:?}");
    }
    assert_eq!(file_icon_id("no-extension"), "file");
    assert_eq!(file_icon_id(""), "file");
}

#[test]
fn folder_icons_follow_the_original_javascript() {
    let fixture = fixture();
    let cases = fixture["folders"].as_array().expect("folders array");
    assert!(
        cases.len() >= 40,
        "the corpus should cover the folder tables, got {}",
        cases.len()
    );
    for case in cases {
        let name = case["name"].as_str().expect("folder name");
        let collapsed = case["collapsed"].as_str().expect("collapsed icon");
        let expanded = case["expanded"].as_str().expect("expanded icon");
        assert_eq!(folder_icon_id(name, false), collapsed, "folder {name:?}");
        assert_eq!(folder_icon_id(name, true), expanded, "folder {name:?} open");
        let collapsed_path = case["collapsed_url"]
            .as_str()
            .expect("collapsed url")
            .strip_prefix('/')
            .expect("url starts with /");
        let expanded_path = case["expanded_url"]
            .as_str()
            .expect("expanded url")
            .strip_prefix('/')
            .expect("url starts with /");
        assert_eq!(icon_path(collapsed), collapsed_path, "path for {name:?}");
        assert_eq!(icon_path(expanded), expanded_path, "path for {name:?} open");
    }
    assert_eq!(folder_icon_id("unknown", false), "folder");
    assert_eq!(folder_icon_id("unknown", true), "folder-open");
}

#[test]
fn every_mapped_icon_is_embedded_and_served_by_app_assets() {
    let fixture = fixture();
    let expected: Vec<&str> = fixture["icons"]
        .as_array()
        .expect("icons array")
        .iter()
        .map(|id| id.as_str().expect("icon id"))
        .collect();
    let embedded: Vec<&str> = ICONS.iter().map(|(id, _)| *id).collect();
    assert_eq!(embedded, expected, "embedded icon set follows the mapping");

    let assets = AppAssets;
    for id in &expected {
        let bytes = material_icons::load(&format!("material-icons/{id}.svg"))
            .unwrap_or_else(|| panic!("{id} is missing from the embedded table"));
        assert!(!bytes.is_empty(), "{id} is empty");
        let text = String::from_utf8_lossy(bytes);
        assert!(text.contains("<svg"), "{id} does not look like an SVG");
        let path = icon_path(id);
        let loaded = assets
            .load(&path)
            .unwrap_or_else(|error| panic!("{path} is not served by AppAssets: {error}"))
            .unwrap_or_else(|| panic!("{path} loaded empty"));
        assert!(!loaded.is_empty(), "{path} is empty");
    }

    assert!(material_icons::load("icons/search.svg").is_none());
    assert!(material_icons::load("material-icons/no-such-icon.svg").is_none());
    assert!(
        matches!(assets.load("material-icons/no-such-icon.svg"), Ok(None)),
        "unknown material icon path falls through as absent"
    );
}
