//! File-type questions the coding page asks without touching the disk: the
//! Content-Type a binary / media card prints, the compact byte size, and
//! whether a suffix is one of the two archive containers worth probing.

/// The extension of the last path segment, lowercased; directories never
/// participate. `model.rs` re-exports this for media and preview decisions.
pub(crate) fn code_extension(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or("").to_lowercase();
    match name.rsplit_once('.') {
        Some((_, extension)) => extension.to_string(),
        None => String::new(),
    }
}

/// The Content-Type a binary / media card prints. The web console got this
/// from the service's `mimetypes.guess_type`; the window has no HTTP layer, so
/// the common extensions are mapped here and everything else falls back to the
/// same `application/octet-stream` the service uses.
pub(crate) fn code_mime_for_path(path: &str) -> &'static str {
    match code_extension(path).as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "avif" => "image/avif",
        "svg" => "image/svg+xml",
        "mp3" => "audio/mpeg",
        "wav" | "wave" | "w64" | "rf64" => "audio/wav",
        "ogg" | "oga" | "opus" | "spx" => "audio/ogg",
        "m4a" | "m4b" | "m4r" | "m4p" | "alac" => "audio/mp4",
        "flac" => "audio/flac",
        "aac" => "audio/aac",
        "ape" => "audio/x-ape",
        "wma" => "audio/x-ms-wma",
        "aiff" | "aif" | "aifc" => "audio/aiff",
        "amr" | "awb" => "audio/amr",
        "mid" | "midi" => "audio/midi",
        "mka" => "audio/x-matroska",
        "ac3" | "eac3" | "ec3" => "audio/ac3",
        "dts" | "dtshd" => "audio/vnd.dts",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "mkv" => "video/x-matroska",
        "avi" => "video/x-msvideo",
        "mov" => "video/quicktime",
        "wmv" => "video/x-ms-wmv",
        "flv" => "video/x-flv",
        "mpg" | "mpeg" => "video/mpeg",
        "txt" => "text/plain",
        "md" | "markdown" => "text/markdown",
        "json" => "application/json",
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "js" | "mjs" => "text/javascript",
        "xml" => "application/xml",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        "gz" => "application/gzip",
        "7z" => "application/x-7z-compressed",
        "rar" => "application/vnd.rar",
        "tar" => "application/x-tar",
        "exe" | "dll" => "application/x-msdownload",
        "wasm" => "application/wasm",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "db" | "sqlite" => "application/vnd.sqlite3",
        _ => "application/octet-stream",
    }
}

/// `formatBytes` from `web-admin/src/utils/format.js`, used by the media and
/// binary information cards.
pub(crate) fn code_format_bytes(value: u64) -> String {
    let size = value as f64;
    if size < 1024.0 {
        format!("{} B", size.round() as u64)
    } else if size < 1024.0 * 1024.0 {
        format!("{:.1} KB", size / 1024.0)
    } else if size < 1024.0 * 1024.0 * 1024.0 {
        format!("{:.1} MB", size / (1024.0 * 1024.0))
    } else {
        format!("{:.1} GB", size / (1024.0 * 1024.0 * 1024.0))
    }
}

/// The two archive containers the editor can list. The suffix only decides
/// whether to try; `archive-rs::open` still has to confirm the bytes before a
/// tab is built (ADR-190).
pub(crate) fn code_is_archive_path(path: &str) -> bool {
    matches!(code_extension(path).as_str(), "pak" | "asar")
}

/// SVG is the one image format the editor also edits as text. It opens in the
/// text editor by default, and the open-with menu can switch the same tab to
/// the image viewer without throwing away the editor buffer.
pub(crate) fn code_is_svg_path(path: &str) -> bool {
    code_extension(path) == "svg"
}

/// 二进制 / 非 UTF-8 信息卡的事实行（ADR-201）：大小、类型、路径。顺序就是
/// 卡片里的行序，信息卡与测试读同一份列表。
pub(crate) fn code_binary_facts(path: &str, size: u64) -> Vec<(&'static str, String)> {
    vec![
        ("codeMediaInfoBytes", code_format_bytes(size)),
        ("codeBlockedType", code_mime_for_path(path).to_string()),
        ("codeMediaInfoPath", path.to_string()),
    ]
}
