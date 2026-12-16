//! 资源管理面板的 Material 文件图标（ADR-132）：VS Code 里 `material-icon-theme`
//! 那一套，照原网页 `web-admin/src/utils/fileIcons.js` 的选择顺序移植。
//!
//! 先按完整文件名查（`.gitignore`、`package.json`），再按最长扩展名查
//! （`app.test.tsx` 先试 `test.tsx` 再试 `tsx`），都不中就退回通用文件图标；
//! 文件夹按名字查，展开态用另一张表、回退 `folder-open`。名字一律小写，
//! 与源实现一致。
//!
//! `mapping.rs` 与 `icons.rs` 由 `dao-rs/fixtures/gen_material_icons.mjs` 生成，
//! 表与 180 个 SVG 都来自原仓的 `materialIcons.json` 与 `public/material-icons`，
//! 不手改生成物。

mod icons;
mod mapping;

use gpui_kit::SharedString;

/// 按 id 排好序的嵌入图标字节表，测试用它核对夹具里的图标集。
#[cfg(test)]
pub(crate) use icons::ICONS;

/// 一个文件名解析出的图标 id，例如 `main.rs` -> `rust`、`README.md` -> `readme`。
pub(crate) fn file_icon_id(name: &str) -> &'static str {
    let lower = name.to_lowercase();
    if !lower.is_empty() {
        if let Ok(index) =
            mapping::FILE_NAME_ICONS.binary_search_by(|(key, _)| (*key).cmp(lower.as_str()))
        {
            return mapping::FILE_NAME_ICONS[index].1;
        }
        let parts: Vec<&str> = lower.split('.').collect();
        for start in 1..parts.len() {
            let candidate = parts[start..].join(".");
            if let Ok(index) = mapping::FILE_EXTENSION_ICONS
                .binary_search_by(|(key, _)| (*key).cmp(candidate.as_str()))
            {
                return mapping::FILE_EXTENSION_ICONS[index].1;
            }
        }
    }
    mapping::FALLBACK_FILE
}

/// 一个文件夹名解析出的图标 id：折叠与展开各查各的表，展开态回退
/// `folder-open`（源 `folderIconId` 的默认分支）。
pub(crate) fn folder_icon_id(name: &str, expanded: bool) -> &'static str {
    let lower = name.to_lowercase();
    let table = if expanded {
        mapping::FOLDER_ICONS_EXPANDED
    } else {
        mapping::FOLDER_ICONS
    };
    if !lower.is_empty()
        && let Ok(index) = table.binary_search_by(|(key, _)| (*key).cmp(lower.as_str()))
    {
        return table[index].1;
    }
    if expanded {
        mapping::FALLBACK_FOLDER_OPEN
    } else {
        mapping::FALLBACK_FOLDER
    }
}

/// 图标在窗口资源源里的路径：`material-icons/<id>.svg`。原网页的 `iconUrl` 是
/// 浏览器请求的 `/material-icons/<id>.svg`，只差前导斜杠。
pub(crate) fn icon_path(id: &str) -> SharedString {
    format!("material-icons/{id}.svg").into()
}

/// 按窗口资源路径取嵌入的 SVG 字节；只认 `material-icons/<id>.svg`。
pub(crate) fn load(path: &str) -> Option<&'static [u8]> {
    let id = path.strip_prefix("material-icons/")?.strip_suffix(".svg")?;
    icons::ICONS
        .binary_search_by(|(key, _)| (*key).cmp(id))
        .ok()
        .map(|index| icons::ICONS[index].1)
}
