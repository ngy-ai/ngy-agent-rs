//! 未命名空白编辑器页签（ADR-232）：文件编辑区没有打开文件时，点状态栏
//! 「文件编辑区」按钮就给出一个没有磁盘路径的空白文本页签，类似 VS Code 的
//! Untitled 文档。
//!
//! 页签的 `path` 为空、`key` 是 `untitled:<序号>`；保存走原生「另存为」对话框，
//! 选好路径后写盘并把页签换成普通文件页签（工作区内存相对路径，工作区外存绝对
//! 路径，与 ADR-181 同约定）。

use std::path::{Path, PathBuf};

use super::{CodeOpenMode, CodeTab, CodeTabContent};
use crate::*;

pub(crate) const CODE_UNTITLED_KEY_PREFIX: &str = "untitled:";

pub(crate) fn code_untitled_key(serial: u64) -> String {
    format!("{CODE_UNTITLED_KEY_PREFIX}{serial}")
}

/// 页签是不是未命名空白文档：路径为空，并且键来自 `code_untitled_key`。
pub(crate) fn code_tab_is_untitled(tab: &CodeTab) -> bool {
    tab.path.is_empty() && tab.key.starts_with(CODE_UNTITLED_KEY_PREFIX)
}

fn code_untitled_serial(tab: &CodeTab) -> &str {
    tab.key
        .strip_prefix(CODE_UNTITLED_KEY_PREFIX)
        .unwrap_or("1")
}

/// 页签在界面上显示的文件名：未命名页签按界面语言显示「未命名-N」，
/// 普通页签就是路径最后一段。
pub(crate) fn code_tab_file_name(tab: &CodeTab, lang: Lang) -> String {
    if code_tab_is_untitled(tab) {
        return trf(lang, "guiUntitledFile", &[code_untitled_serial(tab)]);
    }
    if let CodeTabContent::Web(web) = &tab.content {
        return code_web_tab_title(web, lang);
    }
    tab.path.rsplit('/').next().unwrap_or(&tab.path).to_string()
}

/// 另存为选中的路径 → 页签路径：在工作区里换算成相对路径，工作区外保持绝对路径。
pub(crate) fn code_save_as_tab_path(root: Option<&Path>, picked: &str) -> Option<String> {
    let target = Path::new(picked);
    if let Some(root) = root
        && let Some(relative) = code_rs::relative_from_absolute(root, target)
    {
        return Some(relative);
    }
    code_rs::absolute_code_path(target)
}

fn code_tab_conflicts_with_path(tab: &CodeTab, new_path: &str, root: Option<&Path>) -> bool {
    if tab.checkpoint_view || code_tab_is_untitled(tab) {
        return false;
    }
    if tab.key == new_path || tab.path == new_path {
        return true;
    }
    root.is_some_and(|root| code_tab_matches_path(root, &tab.path, new_path))
}

impl Shell {
    /// 打开一个未命名空白文本页签并设为当前页签；返回它的键。
    pub(crate) fn open_untitled_code_tab(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> String {
        self.code.untitled_serial = self.code.untitled_serial.wrapping_add(1).max(1);
        let key = code_untitled_key(self.code.untitled_serial);
        let editor = cx.new(|cx| EditorState::new(window, cx));
        let editor_subscription = cx.subscribe(&editor, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        self.code.tabs.push(CodeTab {
            key: key.clone(),
            path: String::new(),
            saved: String::new(),
            content: CodeTabContent::Text { editor },
            size: 0,
            pinned: false,
            open_mode: CodeOpenMode::Text,
            editor_subscription: Some(editor_subscription),
            read_only: false,
            checkpoint_view: false,
        });
        self.code.active_tab = Some(key.clone());
        self.code.file_error = None;
        self.code.notice = None;
        self.reveal_active_code_tab();
        self.sync_code_media_for_active_tab(cx);
        eprintln!("[code] open untitled tab {key}");
        key
    }

    /// 文件编辑区一定要有内容可画：没有当前页签时，有页签就激活最后一个，
    /// 一个页签都没有就开一个未命名空白编辑器。
    pub(crate) fn ensure_file_editor_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_tab_ref().is_some() {
            return;
        }
        if let Some(key) = self.code.tabs.last().map(|tab| tab.key.clone()) {
            self.code.active_tab = Some(key);
            self.reveal_active_code_tab();
            self.sync_code_media_for_active_tab(cx);
            return;
        }
        self.open_untitled_code_tab(window, cx);
    }

    /// 未命名页签的保存：先释放 GPUI 更新借用，再异步弹出原生另存为对话框
    /// （与 `pick_folder` 同形，避免模态消息泵重入时 `App` 仍被借用，ADR-167）。
    pub(crate) fn begin_save_untitled_code_tab(
        &mut self,
        key: &str,
        value: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.code.untitled_save_pending {
            return;
        }
        let Some(tab) = self
            .code
            .tabs
            .iter()
            .find(|tab| tab.key == key && code_tab_is_untitled(tab))
        else {
            return;
        };
        let default_name = code_tab_file_name(tab, self.lang);
        let root = self.code.root.clone();
        let default_dir = root
            .as_deref()
            .and_then(|path| path.to_str())
            .map(str::to_string);
        let owner = crate::dialogs::owner_hwnd(window);
        let window_handle = window.window_handle();
        let target = cx.weak_entity();
        let key = key.to_string();
        let value = value.to_string();
        self.code.untitled_save_pending = true;
        cx.spawn(async move |_, cx| {
            let picked = crate::dialogs::save_file(owner, &default_name, default_dir.as_deref());
            let _ = window_handle.update(cx, |_, _, app| {
                let _ = target.update(app, |this, cx| {
                    this.finish_save_untitled_code_tab(&key, &value, picked.as_deref(), cx);
                });
            });
        })
        .detach();
    }

    /// 另存为对话框返回后的落盘与页签改名；取消对话框只解除进行中标记。
    fn finish_save_untitled_code_tab(
        &mut self,
        key: &str,
        value: &str,
        picked: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        self.code.untitled_save_pending = false;
        let Some(picked) = picked else {
            cx.notify();
            return;
        };
        let root = self.code.root.clone();
        let Some(tab_path) = code_save_as_tab_path(root.as_deref(), picked) else {
            return;
        };
        let write_root = root.clone().unwrap_or_else(|| PathBuf::from(""));
        match code_write(&write_root, &tab_path, value) {
            Ok(written) => {
                let new_path = written.path;
                self.code.tabs.retain(|tab| {
                    tab.key == key || !code_tab_conflicts_with_path(tab, &new_path, root.as_deref())
                });
                let Some(tab) = self.code.tabs.iter_mut().find(|tab| tab.key == key) else {
                    cx.notify();
                    return;
                };
                tab.key = new_path.clone();
                tab.path = new_path.clone();
                tab.saved = value.to_string();
                tab.size = written.size;
                tab.open_mode = CodeOpenMode::Text;
                if self.code.active_tab.as_deref() == Some(key) {
                    self.code.active_tab = Some(new_path.clone());
                }
                self.code.file_error = None;
                if !code_path_is_outside(&new_path) {
                    self.reveal_code_in_explorer(&new_path, cx);
                    let parent = new_path
                        .rsplit_once('/')
                        .map(|(head, _)| head)
                        .unwrap_or("");
                    self.reload_code_folder(parent, cx);
                    self.code.explorer.active = Some(new_path.clone());
                }
                eprintln!(
                    "[code] saved untitled as {new_path} ({} bytes)",
                    written.size
                );
                self.reveal_active_code_tab();
            }
            Err(error) => {
                eprintln!("[code] save untitled as {picked} failed: {}", error.detail);
                self.code.file_error = Some(format!(
                    "{} {}",
                    tr(self.lang, "codeFileSaveFailed"),
                    error.detail
                ));
            }
        }
        cx.notify();
    }
}
