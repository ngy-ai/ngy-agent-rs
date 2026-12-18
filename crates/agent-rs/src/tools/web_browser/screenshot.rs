//! Where a page screenshot goes, from `agent/tools/web_browser/screenshot.py`.

use std::path::Path;

use crate::output_store::{new_stem, path_text, persist_bytes};

use super::limits::{SCREENSHOT_PREFIX, SCREENSHOT_SUFFIX};

/// Write `png` under `directory`; returns `(path, error)`.
pub fn save_png(png: Option<&[u8]>, directory: Option<&Path>) -> (Option<String>, Option<String>) {
    let Some(bytes) = png.filter(|bytes| !bytes.is_empty()) else {
        return (None, None);
    };
    let Some(directory) = directory else {
        return (None, Some("this run has no scratch directory".to_string()));
    };
    let name = format!("{}{}", new_stem(SCREENSHOT_PREFIX), SCREENSHOT_SUFFIX);
    match persist_bytes(directory, &name, bytes) {
        Ok(path) => (Some(path_text(&path)), None),
        Err(error) => (None, Some(error.to_string())),
    }
}
