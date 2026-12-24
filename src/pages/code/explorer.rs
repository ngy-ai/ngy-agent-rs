//! 资源管理面板：懒加载文件树、刷新、条目右键菜单（新建文件 / 文件夹、
//! 重命名、删除、复制路径、在系统文件管理器中打开；HTML 文件另有实时预览，
//! ADR-224；文件另有「打开方式…」命令面板，ADR-289）。

use std::time::Duration;

use gpui_kit::assets::IconName;

pub(crate) use super::explorer_menu::*;
use super::model::code_tree_row_index;
use crate::*;

/// 源 `CodeExplorer.jsx` 的 `HIGHLIGHT_MS`：定位后行高亮保留 2.6 秒。
const CODE_EXPLORER_HIGHLIGHT_MS: u64 = 2600;

/// 把一个相对目录与名字拼成新的相对路径（空目录 = 根）。
pub(crate) fn join_code_path(parent: &str, name: &str) -> String {
    if parent.is_empty() {
        name.to_string()
    } else {
        format!("{parent}/{name}")
    }
}

impl Shell {
    pub(crate) fn code_tree_rows_now(&self) -> Vec<(usize, code_rs::CodeEntry)> {
        let root = self
            .code
            .explorer
            .children
            .get("")
            .cloned()
            .unwrap_or_default();
        code_tree_rows(
            &root,
            &self.code.explorer.children,
            &self.code.explorer.expanded,
        )
    }

    pub(crate) fn code_explorer_panel(&self, cx: &mut Context<Self>, theme: &Theme) -> AnyElement {
        let lang = self.lang;
        let weak = cx.weak_entity();
        let panel_drop_target = weak.clone();
        let menu_weak = weak;
        let drop_highlight = theme.primary.opacity(0.08);
        let header = h_flex()
            .items_center()
            .justify_between()
            .px_2()
            .py_1()
            .flex_shrink_0()
            .child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr(lang, "codeViewExplorer")),
            )
            .child(
                Button::new("code-explorer-more")
                    .ghost()
                    .compact()
                    .icon(IconName::Ellipsis)
                    .tooltip(tr(lang, "codeExplorerMore"))
                    .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                        let mut menu = menu.min_w(px(180.));
                        let refresh_target = menu_weak.clone();
                        menu = menu.item(
                            PopupMenuItem::new(tr(lang, "codeRefresh").to_string())
                                .icon(Icon::new(IconName::RefreshCw))
                                .on_click(move |_, _, cx| {
                                    let target = refresh_target.clone();
                                    let _ = target.update(cx, |this, cx| {
                                        this.refresh_code_tree(cx);
                                    });
                                }),
                        );
                        let live_target = menu_weak.clone();
                        menu = menu.item(
                            PopupMenuItem::new(tr(lang, "codeLivePreview").to_string())
                                .icon(Icon::new(IconName::Globe))
                                .on_click(move |_, window, cx| {
                                    let target = live_target.clone();
                                    let _ = target.update(cx, |this, cx| {
                                        this.start_code_live_preview(window, cx);
                                    });
                                }),
                        );
                        menu
                    }),
            );
        let rows = self.code_tree_rows_now();
        // 行必须是滚动容器的直接子项，`ScrollHandle::scroll_to_item` 才能按
        // 行下标把定位目标滚进视野（源 `row.scrollIntoView`）。
        let mut scroll = v_flex()
            .id("code-explorer-scroll")
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .track_scroll(&self.code.explorer_scroll)
            .p_1()
            .gap(px(1.))
            .w_full();
        if rows.is_empty() {
            scroll = scroll.child(
                v_flex().p_1().child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(tr(lang, "codeExplorerEmpty")),
                ),
            );
        } else {
            for (depth, entry) in rows {
                scroll = scroll.child(self.code_explorer_row(cx, theme, depth, entry));
            }
        }
        let mut panel = v_flex().size_full().min_h(px(0.)).child(header);
        if let Some(error) = &self.code.explorer.error {
            panel = panel.child(
                div()
                    .px_2()
                    .pb_1()
                    .text_xs()
                    .text_color(theme.red)
                    .child(error.clone()),
            );
        }
        panel
            .child(scroll)
            // 拖到面板空白处 = 复制到工作区根目录（ADR-182）；文件夹行上的落点
            // 会先接管并停止冒泡。
            .on_drop::<ExternalPaths>(move |paths, _, cx| {
                let target = panel_drop_target.clone();
                let _ = target.update(cx, |this, cx| {
                    this.drop_code_files_into("", paths, cx);
                });
            })
            .drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(drop_highlight))
            .into_any_element()
    }

    fn code_explorer_row(
        &self,
        cx: &mut Context<Self>,
        theme: &Theme,
        depth: usize,
        entry: code_rs::CodeEntry,
    ) -> impl IntoElement {
        let weak = cx.weak_entity();
        let expanded = entry.is_dir && self.code.explorer.expanded.contains(&entry.path);
        // 源 `CodeExplorer` 的 `activePath` 就是当前页签路径：切页签、关闭页签
        // 后高亮跟着走，而不是停在最后一次打开 / 展开的那一项。
        let active = self
            .code
            .active_tab
            .as_deref()
            .and_then(|active| self.code.tabs.iter().find(|tab| tab.key == active))
            .is_some_and(|tab| {
                !code_tab_is_untitled(tab) && !code_tab_is_web(tab) && tab.path == entry.path
            });
        let revealed = self.code.explorer_highlight.as_deref() == Some(entry.path.as_str());
        // Material Icon Theme（ADR-132）：文件与文件夹各自按名字选 SVG，颜色写在
        // SVG 里，所以不挂 `text_color`；尺寸照原网页的 15px。
        let icon_id = if entry.is_dir {
            crate::assets::material_icons::folder_icon_id(&entry.name, expanded)
        } else {
            crate::assets::material_icons::file_icon_id(&entry.name)
        };
        let click_target = weak.clone();
        let click_path = entry.path.clone();
        let is_dir = entry.is_dir;
        let menu_weak = weak.clone();
        let menu_lang = self.lang;
        let menu_path = entry.path.clone();
        let menu_root = self.code.root_path.clone();
        let menu_is_dir = entry.is_dir;
        let menu_can_open_with = !entry.is_dir && code_explorer_can_open_with(&entry.path);
        let drop_target = weak.clone();
        let drop_path = entry.path.clone();
        let drop_highlight = theme.primary.opacity(0.08);
        h_flex()
            .id(SharedString::from(format!("code-explorer-{}", entry.path)))
            .items_center()
            .gap_1()
            .w_full()
            .pl(px(8. + depth as f32 * 12.))
            .pr_1()
            .py(px(3.))
            .rounded_md()
            .when(active, |el| el.bg(theme.accent))
            .when(revealed, |el| el.bg(theme.primary.opacity(0.14)))
            .child(
                // 源行首是 10px 的 ▾ / ▸ 折叠箭头（文件行留同宽空位对齐）。
                div()
                    .w(px(10.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(entry.is_dir, |el| {
                        el.child(
                            Icon::new(if expanded {
                                IconName::ChevronDown
                            } else {
                                IconName::ChevronRight
                            })
                            .size(px(10.))
                            .text_color(theme.muted_foreground),
                        )
                    }),
            )
            .child(
                // 走 `img` 而不是 `Icon`/`svg()`：GPUI 的 `svg()` 把整张图涂成单一字色，
                // Material 图标的多色填充（Python 蓝黄、Rust 橙、文件夹灰）会全黑。
                gpui_kit::img(crate::assets::material_icons::icon_path(icon_id))
                    .size(px(15.))
                    .into_any_element(),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .text_xs()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(entry.name.clone()),
            )
            .click(theme, move |event, window, app| {
                // 源 `activateRow`：双击是两次 click，目录只认第一次，否则会
                // 「展开又立刻折回」；文件行保持每次点击都打开当前页签。
                if is_dir
                    && matches!(
                        event,
                        ClickEvent::Mouse(mouse)
                            if mouse.down.click_count > 1 || mouse.up.click_count > 1
                    )
                {
                    return;
                }
                let target = click_target.clone();
                let path = click_path.clone();
                let _ = target.update(app, |this, cx| {
                    if is_dir {
                        this.toggle_code_folder(&path, cx);
                    } else {
                        this.open_code_file(&path, window, cx);
                        cx.notify();
                    }
                });
            })
            .when(is_dir, move |el| {
                let target = drop_target.clone();
                let path = drop_path.clone();
                el.on_drop::<ExternalPaths>(move |paths, _, cx| {
                    let target = target.clone();
                    let path = path.clone();
                    let _ = target.update(cx, |this, cx| {
                        this.drop_code_files_into(&path, paths, cx);
                        cx.stop_propagation();
                    });
                })
                .drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(drop_highlight))
            })
            .context_menu(move |menu, _, _| {
                fill_code_explorer_menu(
                    menu,
                    menu_weak.clone(),
                    menu_lang,
                    menu_is_dir,
                    menu_can_open_with,
                    &menu_path,
                    &menu_root,
                )
            })
    }

    /// 从系统资源管理器把文件拖到资源管理器的某个文件夹上（ADR-182）：复制
    /// 到该目录，目录行 / 根目录空白处都是落点。目录跳过（与编辑区拖入一致）；
    /// 同名已存在不覆盖，交给 `copy_files_into` 报 409 并把原因写到面板顶部。
    pub(crate) fn drop_code_files_into(
        &mut self,
        dir: &str,
        paths: &ExternalPaths,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.code.root.clone() else {
            return;
        };
        let files: Vec<PathBuf> = paths
            .paths()
            .iter()
            .filter(|dropped| !dropped.is_dir())
            .map(|dropped| dropped.to_path_buf())
            .collect();
        if files.is_empty() {
            return;
        }
        match code_rs::copy_files_into(&root, dir, &files) {
            Ok(result) => {
                eprintln!(
                    "[code] dropped {} file(s) into {}",
                    result.copied.len(),
                    if result.dir.is_empty() {
                        "."
                    } else {
                        result.dir.as_str()
                    }
                );
                self.code.explorer.error = None;
                if !dir.is_empty() {
                    self.code.explorer.expanded.insert(dir.to_string());
                }
                self.reload_code_folder(dir, cx);
            }
            Err(error) => {
                eprintln!("[code] drop copy into {dir} failed: {}", error.detail);
                self.code.explorer.error = Some(error.detail);
                cx.notify();
            }
        }
    }

    pub(crate) fn refresh_code_tree(&mut self, cx: &mut Context<Self>) {
        eprintln!("[code] refresh tree root={}", self.code.root_path);
        let Some(root) = self.code.root.clone() else {
            return;
        };
        match code_rs::read_tree(&root, "") {
            Ok(listing) => {
                self.code
                    .explorer
                    .children
                    .insert(String::new(), listing.entries);
                self.code.explorer.error = None;
            }
            Err(error) => {
                self.code.explorer.error = Some(error.detail);
            }
        }
        let dirs: Vec<String> = self.code.explorer.expanded.iter().cloned().collect();
        let mut stale = Vec::new();
        for dir in dirs {
            match code_rs::read_tree(&root, &dir) {
                Ok(listing) => {
                    self.code.explorer.children.insert(dir, listing.entries);
                }
                Err(_) => stale.push(dir),
            }
        }
        for dir in stale {
            self.code.explorer.expanded.remove(&dir);
            self.code.explorer.children.remove(&dir);
        }
        cx.notify();
    }

    pub(crate) fn toggle_code_folder(&mut self, path: &str, cx: &mut Context<Self>) {
        if self.code.explorer.expanded.contains(path) {
            self.code.explorer.expanded.remove(path);
        } else {
            self.code.explorer.expanded.insert(path.to_string());
            self.reload_code_folder(path, cx);
        }
        cx.notify();
    }

    pub(crate) fn reload_code_folder(&mut self, dir: &str, cx: &mut Context<Self>) {
        let Some(root) = self.code.root.clone() else {
            return;
        };
        match code_rs::read_tree(&root, dir) {
            Ok(listing) => {
                self.code
                    .explorer
                    .children
                    .insert(dir.to_string(), listing.entries);
                self.code.explorer.error = None;
            }
            Err(error) => {
                self.code.explorer.error = Some(error.detail);
            }
        }
        cx.notify();
    }

    fn reload_code_parent(&mut self, path: &str, cx: &mut Context<Self>) {
        let parent = path.rsplit_once('/').map(|(head, _)| head).unwrap_or("");
        self.reload_code_folder(parent, cx);
    }

    /// 打开搜索 / 版本控制里的文件时把它的祖先目录都展开并补齐列表，让资源
    /// 管理器能看到当前文件（源里 `CodeModePage` 的定位逻辑同一件事）。
    pub(crate) fn expand_code_ancestors(&mut self, path: &str, cx: &mut Context<Self>) {
        // 工作区外的绝对路径不在资源管理器这棵树里（ADR-181）：没有可展开的祖先。
        if code_path_is_outside(path) {
            return;
        }
        for folder in code_ancestor_folders(path) {
            self.code.explorer.expanded.insert(folder.clone());
            if !self.code.explorer.children.contains_key(&folder) {
                self.reload_code_folder(&folder, cx);
            }
        }
    }

    /// 「在资源管理器中定位」：展开祖先、把目标行滚进视野并短暂高亮
    /// （源 `revealRequest` + `HIGHLIGHT_MS`）。普通打开文件只展开祖先，不抢高亮。
    pub(crate) fn reveal_code_in_explorer(&mut self, path: &str, cx: &mut Context<Self>) {
        if code_path_is_outside(path) {
            return;
        }
        self.expand_code_ancestors(path, cx);
        self.code.explorer_highlight_gen = self.code.explorer_highlight_gen.wrapping_add(1);
        let generation = self.code.explorer_highlight_gen;
        self.code.explorer_highlight = Some(path.to_string());
        let rows = self.code_tree_rows_now();
        if let Some(index) = code_tree_row_index(&rows, path) {
            self.code.explorer_scroll.scroll_to_item(index);
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(CODE_EXPLORER_HIGHLIGHT_MS))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.code.explorer_highlight_gen == generation {
                    this.code.explorer_highlight = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn reveal_code_path(&mut self, path: &str) {
        let Some(root) = self.code.root.clone() else {
            return;
        };
        if let Err(error) = code_reveal(&root, path) {
            eprintln!("[code] reveal {path} failed: {}", error.detail);
            self.code.notice = Some(tr(self.lang, "codeRevealFailed").to_string());
        }
    }

    /// 资源管理器输入层的提交：按 `CodePrompt` 发出创建 / 重命名请求。
    pub(crate) fn submit_code_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(prompt) = self.code.prompt.clone() else {
            return;
        };
        let Some(input) = self.code.prompt_input.clone() else {
            return;
        };
        let name = input.read(cx).value().trim().to_string();
        if name.is_empty() || name.contains('/') || name.contains('\\') {
            self.code.prompt_error = Some(tr(self.lang, "codeCreateFailed").to_string());
            cx.notify();
            return;
        }
        let Some(root) = self.code.root.clone() else {
            return;
        };
        match prompt {
            CodePrompt::NewFile { parent } => {
                let path = join_code_path(&parent, &name);
                match code_rs::create_entry(&root, &path, false) {
                    Ok(created) => {
                        self.finish_code_prompt();
                        self.reload_code_parent(&created.path, cx);
                        // 源 `CodeEntryMenu`：新建文件就是用来写的，建完直接打开。
                        self.open_code_file(&created.path, window, cx);
                    }
                    Err(error) => {
                        self.code.prompt_error = Some(error.detail);
                    }
                }
            }
            CodePrompt::NewFolder { parent } => {
                let path = join_code_path(&parent, &name);
                match code_rs::create_entry(&root, &path, true) {
                    Ok(created) => {
                        self.finish_code_prompt();
                        self.reload_code_folder(&parent, cx);
                        self.code.explorer.expanded.insert(created.path.clone());
                        self.reload_code_folder(&created.path, cx);
                    }
                    Err(error) => {
                        self.code.prompt_error = Some(error.detail);
                    }
                }
            }
            CodePrompt::Rename { path } => match code_rs::rename_entry(&root, &path, &name) {
                Ok(renamed) => {
                    self.finish_code_prompt();
                    self.rename_code_tab(&path, &renamed.path);
                    let parent = renamed
                        .path
                        .rsplit_once('/')
                        .map(|(head, _)| head)
                        .unwrap_or("")
                        .to_string();
                    self.reload_code_folder(&parent, cx);
                }
                Err(error) => {
                    self.code.prompt_error = Some(error.detail);
                }
            },
        }
        cx.notify();
    }

    fn finish_code_prompt(&mut self) {
        self.code.prompt = None;
        self.code.prompt_error = None;
    }

    pub(crate) fn confirm_code_delete(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.code.delete_pending.take() else {
            return;
        };
        let Some(root) = self.code.root.clone() else {
            return;
        };
        match code_rs::delete_file(&root, &path) {
            Ok(()) => {
                self.close_code_tab_path(&path, cx);
                self.reload_code_parent(&path, cx);
                self.code.notice = None;
            }
            Err(error) => {
                self.code.notice = Some(error.detail);
            }
        }
        cx.notify();
    }
}
