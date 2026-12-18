//! `ngylive` 单文件响应与 MIME 表：协议处理入口和实时预览测试共用。

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use super::LivePreviewResponse;
use crate::paths::relative_from_absolute;

pub(super) fn preview_file_response<F>(
    root: &Path,
    canonical: &Path,
    buffer: &F,
    html_suffixes: &BTreeSet<String>,
) -> LivePreviewResponse
where
    F: Fn(&str) -> Option<String>,
{
    if let Some(relative) = relative_from_absolute(root, canonical)
        && let Some(body) = buffer(&relative)
    {
        return LivePreviewResponse::ok(
            live_preview_mime_with_suffixes(canonical, html_suffixes),
            body.into_bytes(),
        );
    }
    file_response(canonical, html_suffixes)
}

fn file_response(path: &Path, html_suffixes: &BTreeSet<String>) -> LivePreviewResponse {
    match fs::read(path) {
        Ok(body) => LivePreviewResponse::ok(
            live_preview_mime_with_suffixes(path, html_suffixes),
            body,
        ),
        Err(_) => LivePreviewResponse::status(404),
    }
}

/// MIME type for the files a web preview normally loads.
pub fn live_preview_mime(path: &Path) -> &'static str {
    live_preview_mime_with_suffixes(path, &BTreeSet::new())
}

fn live_preview_mime_with_suffixes(
    path: &Path,
    html_suffixes: &BTreeSet<String>,
) -> &'static str {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if html_suffixes.contains(&extension) {
        return "text/html; charset=utf-8";
    }
    match extension.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" | "cjs" => "text/javascript; charset=utf-8",
        "json" | "map" => "application/json; charset=utf-8",
        "xml" => "application/xml; charset=utf-8",
        "txt" | "md" | "csv" | "log" => "text/plain; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "bmp" => "image/bmp",
        "avif" => "image/avif",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "eot" => "application/vnd.ms-fontobject",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "m4a" => "audio/mp4",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "wasm" => "application/wasm",
        "pdf" => "application/pdf",
        _ => "application/octet-stream",
    }
}
