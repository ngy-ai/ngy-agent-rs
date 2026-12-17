//! Remote image blocks turned into content-addressed files under the system temp
//! directory, from `agent/mcp/images.py`.

use std::fs;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::Value;
use sha1::{Digest, Sha1};

use crate::jsonrpc::truthy;

pub const MAX_IMAGE_BYTES: usize = 8 * 1024 * 1024;

/// One image block decoded to a local file, ready for the vision layer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpImage {
    pub path: String,
    pub mime_type: String,
}

fn extension(mime_type: &str) -> Option<&'static str> {
    match mime_type {
        "image/png" => Some(".png"),
        "image/jpeg" | "image/jpg" => Some(".jpg"),
        "image/webp" => Some(".webp"),
        "image/gif" => Some(".gif"),
        _ => None,
    }
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// `tool_image_from_block`: a usable image block or `None` when undecodable,
/// oversized, or a format the vision layer does not send.
pub fn tool_image_from_block(block: &Value) -> Option<McpImage> {
    let data = block.get("data").and_then(Value::as_str)?;
    if !truthy(&Value::String(data.to_string())) || data.trim().is_empty() {
        return None;
    }
    let raw_mime = block
        .get("mimeType")
        .filter(|value| truthy(value))
        .map(pycompat::str_of)
        .unwrap_or_else(|| "image/png".to_string());
    let mime_type = raw_mime.trim().to_lowercase();
    let extension = extension(&mime_type)?;
    let raw = STANDARD.decode(data).ok()?;
    if raw.is_empty() || raw.len() > MAX_IMAGE_BYTES {
        return None;
    }
    let digest = hex(&Sha1::digest(&raw));
    let directory = std::env::temp_dir().join("ngy-mcp-images");
    fs::create_dir_all(&directory).ok()?;
    let filename = format!("{}{}", &digest[..16], extension);
    let path = directory.join(filename);
    let current_ok = fs::metadata(&path)
        .ok()
        .is_some_and(|metadata| metadata.is_file() && metadata.len() == raw.len() as u64);
    if !current_ok {
        let staging = directory.join(format!(
            "{}.{}.part",
            path.file_name()?.to_str()?,
            &digest[..6]
        ));
        fs::write(&staging, &raw).ok()?;
        if fs::rename(&staging, &path).is_err() {
            let _ = fs::remove_file(&path);
            fs::rename(&staging, &path).ok()?;
        }
    }
    Some(McpImage {
        path: path.to_string_lossy().to_string(),
        mime_type,
    })
}
