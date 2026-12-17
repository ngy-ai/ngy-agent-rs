//! Images the user attached to a turn, from `agent/vision.py` (the tool-screenshot
//! half) but reading composer attachments instead of tool output.
//!
//! The OpenAI chat API accepts an image only as an `image_url` part of a `user`
//! message. The composer hands over file paths; this module turns each readable
//! one into a base64 data URL so the model never depends on the service being
//! able to reach a local path. A missing, oversized or unknown-format file stays
//! in the prompt as a text line instead of failing the whole request.
//!
//! Debug events contain the raw request. Base64 images are megabytes, so the
//! event copy is redacted; the conversation itself keeps the real data URL.

use std::fs;
use std::path::Path;

use base64::Engine as _;
use serde_json::{Value, json};

/// One attached image may not exceed this. The composer already refuses larger
/// pastes, but a file picked from disk can be any size.
pub const DEFAULT_IMAGE_MAX_BYTES: u64 = 8 * 1024 * 1024;

/// The image/jpeg-style MIME type for an extension, or `None` when the extension
/// is not one an OpenAI-compatible endpoint accepts.
pub fn mime_for_path(path: &Path) -> Option<&'static str> {
    let extension = path.extension()?.to_str()?.to_lowercase();
    Some(match extension.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        _ => return None,
    })
}

/// Read one image as a data URL. `None` means "leave it out": a missing file,
/// an unreadable one, an unknown extension or one over the ceiling.
pub fn image_data_url(path: &Path) -> Option<String> {
    let mime = mime_for_path(path)?;
    let metadata = fs::metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() > DEFAULT_IMAGE_MAX_BYTES {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
    Some(format!("data:{mime};base64,{encoded}"))
}

/// `user` message content for one turn: a plain string when images are not
/// usable, otherwise text plus one `image_url` part per readable image.
///
/// The text part is always first, so the model reads the question before the
/// pictures. An image that cannot be attached leaves a text line naming its path.
pub fn user_content(query: &str, images: &[String], supports_images: bool) -> Value {
    if images.is_empty() || !supports_images {
        return json!(query);
    }
    let mut parts = vec![json!({"type": "text", "text": query})];
    let mut attached = 0usize;
    for name in images {
        let path = Path::new(name);
        match image_data_url(path) {
            Some(url) => {
                parts.push(json!({"type": "text", "text": format!("Image: {name}")}));
                parts.push(json!({"type": "image_url", "image_url": {"url": url}}));
                attached += 1;
            }
            None => parts.push(json!({
                "type": "text",
                "text": format!("Image at {name} could not be attached."),
            })),
        }
    }
    if attached == 0 {
        json!(query)
    } else {
        Value::Array(parts)
    }
}

/// Copy a request/message tree with inline image data replaced by a placeholder.
pub fn redact_image_payload(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            if map.get("type").and_then(Value::as_str) == Some("image_url") {
                if let Some(Value::Object(image)) = map.get("image_url") {
                    if let Some(Value::String(url)) = image.get("url") {
                        if url.starts_with("data:") {
                            let header = url.split(',').next().unwrap_or("data:");
                            let mut copy = map.clone();
                            copy.insert(
                                "image_url".to_string(),
                                json!({"url": format!("{header},<image data omitted>")}),
                            );
                            return Value::Object(copy);
                        }
                    }
                }
            }
            Value::Object(
                map.iter()
                    .map(|(key, item)| (key.clone(), redact_image_payload(item)))
                    .collect(),
            )
        }
        Value::Array(items) => {
            Value::Array(items.iter().map(redact_image_payload).collect())
        }
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn scratch(name: &str, extension: &str, bytes: &[u8]) -> std::path::PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "ngy-vision-{name}-{}-{stamp}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("image.{extension}"));
        fs::write(&path, bytes).unwrap();
        path
    }

    #[test]
    fn an_image_becomes_a_data_url_and_a_text_part() {
        let path = scratch("ok", "png", b"\x89PNG\r\n\x1a\n");
        let content = user_content("look", &[path.to_string_lossy().to_string()], true);
        let parts = content.as_array().expect("multimodal parts");
        assert_eq!(parts[0]["type"], "text");
        assert_eq!(parts[0]["text"], "look");
        assert!(parts[1]["text"].as_str().unwrap().contains("image.png"));
        assert!(
            parts[2]["image_url"]["url"]
                .as_str()
                .unwrap()
                .starts_with("data:image/png;base64,")
        );
        fs::remove_dir_all(path.parent().unwrap()).ok();
    }

    #[test]
    fn a_model_without_image_input_keeps_the_plain_query() {
        let path = scratch("plain", "png", b"\x89PNG");
        let content = user_content("look", &[path.to_string_lossy().to_string()], false);
        assert_eq!(content, json!("look"));
        fs::remove_dir_all(path.parent().unwrap()).ok();
    }

    #[test]
    fn a_missing_or_unknown_image_stays_a_text_note() {
        let missing = "C:/definitely/not/here.png".to_string();
        assert_eq!(user_content("look", &[missing], true), json!("look"));
        let path = scratch("unknown", "txt", b"hello");
        assert_eq!(
            user_content("look", &[path.to_string_lossy().to_string()], true),
            json!("look")
        );
        fs::remove_dir_all(path.parent().unwrap()).ok();
    }

    #[test]
    fn redaction_keeps_the_header_and_drops_the_base64() {
        let payload = json!({
            "messages": [{
                "role": "user",
                "content": [
                    {"type": "text", "text": "hi"},
                    {"type": "image_url", "image_url": {"url": "data:image/png;base64,AAAA"}}
                ]
            }]
        });
        let redacted = redact_image_payload(&payload);
        let url = redacted["messages"][0]["content"][1]["image_url"]["url"]
            .as_str()
            .unwrap();
        assert_eq!(url, "data:image/png;base64,<image data omitted>");
        assert_eq!(payload["messages"][0]["content"][0]["text"], "hi");
    }
}
