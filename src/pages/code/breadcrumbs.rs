//! 页签条下面的面包屑行（VS Code 的 Breadcrumbs）：从工作区根到当前文件的
//! 路径分段，右端是语言模式或页签类型（媒体 / 归档 / 二进制）。
//!
//! 路径段用 `/` 拼、点了在资源管理器里定位；工作区外的页签（ADR-181）按绝对
//! 路径展示，没有资源管理器目标，分段只读。符号面包屑（函数 / 标题层级）需要
//! 文档符号源，这里没有，所以不画——画一行永远空着的占位比没有更糟。

use gpui_kit::assets::IconName;

use super::model::code_language_for_path;
use super::{CodeTab, CodeTabContent};
use crate::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CodeBreadcrumbKind {
    Folder,
    File,
    Web,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CodeBreadcrumb {
    pub(crate) label: String,
    /// 资源管理器里的相对路径；工作区外或无法定位的一段是 `None`。
    pub(crate) target: Option<String>,
    pub(crate) kind: CodeBreadcrumbKind,
}

/// 把页签路径拆成面包屑。工作区内是「工作区名 / 目录 / 文件」，工作区外是
/// 「盘符 / 目录 / 文件」；两边的路径分隔符都按 `/` 处理。
pub(crate) fn code_breadcrumbs(workspace: &str, path: &str) -> Vec<CodeBreadcrumb> {
    let normalized = path.replace('\\', "/");
    if normalized.starts_with("//") || normalized.starts_with('/') || has_drive_prefix(&normalized)
    {
        return absolute_code_breadcrumbs(&normalized);
    }
    let mut crumbs = vec![CodeBreadcrumb {
        label: if workspace.is_empty() {
            ".".to_string()
        } else {
            workspace.to_string()
        },
        target: Some(String::new()),
        kind: CodeBreadcrumbKind::Folder,
    }];
    let parts: Vec<&str> = normalized
        .trim_start_matches("./")
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    let mut prefix = String::new();
    for (index, part) in parts.iter().enumerate() {
        if !prefix.is_empty() {
            prefix.push('/');
        }
        prefix.push_str(part);
        let file = index + 1 == parts.len();
        crumbs.push(CodeBreadcrumb {
            label: (*part).to_string(),
            target: Some(prefix.clone()),
            kind: if file {
                CodeBreadcrumbKind::File
            } else {
                CodeBreadcrumbKind::Folder
            },
        });
    }
    crumbs
}

fn has_drive_prefix(path: &str) -> bool {
    path.len() >= 2 && path.as_bytes()[0].is_ascii_alphabetic() && path.as_bytes()[1] == b':'
}

fn absolute_code_breadcrumbs(path: &str) -> Vec<CodeBreadcrumb> {
    let (root, rest) = if let Some(rest) = path.strip_prefix("//") {
        // UNC 路径把服务器名放在根一段，共享名随目录段一起走。
        match rest.split_once('/') {
            Some((server, tail)) => (format!("//{server}"), tail),
            None => (path.to_string(), ""),
        }
    } else if let Some(rest) = path.strip_prefix('/') {
        ("/".to_string(), rest)
    } else if has_drive_prefix(path) {
        (path[..2].to_string(), path[2..].trim_start_matches('/'))
    } else {
        (String::new(), path)
    };
    let mut crumbs = vec![CodeBreadcrumb {
        label: root,
        target: None,
        kind: CodeBreadcrumbKind::Folder,
    }];
    let parts: Vec<&str> = rest
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    for (index, part) in parts.iter().enumerate() {
        let file = index + 1 == parts.len();
        crumbs.push(CodeBreadcrumb {
            label: (*part).to_string(),
            target: None,
            kind: if file {
                CodeBreadcrumbKind::File
            } else {
                CodeBreadcrumbKind::Folder
            },
        });
    }
    crumbs
}

/// 编辑器词汇（`code_language_for_path` 的返回值）在面包屑右端的写法。
/// `plaintext` 没有语言名，交给 `codeEditorPlainText` 按界面语言显示。
pub(crate) fn code_language_display(language: &str) -> Option<&'static str> {
    Some(match language {
        "astro" => "Astro",
        "c" => "C",
        "cpp" => "C++",
        "csharp" => "C#",
        "css" => "CSS",
        "dart" => "Dart",
        "diff" => "Diff",
        "dockerfile" => "Dockerfile",
        "ejs" => "EJS",
        "elixir" => "Elixir",
        "erb" => "ERB",
        "go" => "Go",
        "graphql" => "GraphQL",
        "html" => "HTML",
        "ini" => "INI / TOML",
        "java" => "Java",
        "javascript" => "JavaScript",
        "json" => "JSON",
        "kotlin" => "Kotlin",
        "less" => "Less",
        "lua" => "Lua",
        "makefile" => "Makefile",
        "markdown" => "Markdown",
        "php" => "PHP",
        "powershell" => "PowerShell",
        "proto" => "Protocol Buffers",
        "python" => "Python",
        "ruby" => "Ruby",
        "rust" => "Rust",
        "scala" => "Scala",
        "scss" => "SCSS",
        "shell" => "Shell Script",
        "sql" => "SQL",
        "svelte" => "Svelte",
        "swift" => "Swift",
        "typescript" => "TypeScript",
        "xml" => "XML",
        "yaml" => "YAML",
        "zig" => "Zig",
        _ => return None,
    })
}

impl Shell {
    pub(crate) fn code_breadcrumbs_bar(
        &self,
        cx: &mut Context<Self>,
        theme: &Theme,
        tab: &CodeTab,
    ) -> AnyElement {
        let lang = self.lang;
        let crumbs = if code_tab_is_untitled(tab) {
            vec![CodeBreadcrumb {
                label: code_tab_file_name(tab, lang),
                target: None,
                kind: CodeBreadcrumbKind::File,
            }]
        } else if let CodeTabContent::Web(web) = &tab.content {
            vec![CodeBreadcrumb {
                label: web.url.clone(),
                target: None,
                kind: CodeBreadcrumbKind::Web,
            }]
        } else {
            code_breadcrumbs(&self.code.workspace_name, &tab.path)
        };
        let mode = match &tab.content {
            CodeTabContent::Text { .. } => {
                let language = code_language_display(code_language_for_path(&tab.path))
                    .map(str::to_string)
                    .unwrap_or_else(|| tr(lang, "codeEditorPlainText").to_string());
                if tab.read_only {
                    format!("{language} \u{00b7} {}", tr(lang, "codeFileReadOnly"))
                } else {
                    language
                }
            }
            CodeTabContent::Media(_) => tr(lang, "codeFileMedia").to_string(),
            CodeTabContent::Binary => tr(lang, "codeFileBinary").to_string(),
            CodeTabContent::Diff { .. } => tr(lang, "revertPreview").to_string(),
            CodeTabContent::Web(_) => tr(lang, "guiWebPage").to_string(),
            // 压缩包页签由 archive 分支提供；这里按后缀辨认，避免面包屑模块
            // 依赖那一支的枚举变体（那是另一个单元的改动）。
            _ if code_breadcrumb_archive_path(&tab.path) => tr(lang, "codeFileArchive").to_string(),
            _ => tr(lang, "codeFileMedia").to_string(),
        };
        // HTML / Markdown / SVG 右端改成当前「打开方式」下拉（ADR-199）；
        // 只有一种读法的文件继续显示语言模式，避免多一个没有选择空间的按钮。
        let open_with = self.code_open_with_control(cx);
        // 0 是根、每段前还有一枚分隔图标：最后一个子元素的下标是 2n-2。
        // 页签路径变长或编辑区变窄时，把文件名这一段滚进视野；已经看得见时
        // `scroll_to_item` 只走最小的距离。
        self.code
            .breadcrumbs_scroll
            .scroll_to_item(crumbs.len().saturating_mul(2).saturating_sub(2));
        let mut trail = h_flex()
            .id("code-breadcrumbs-trail")
            .flex_1()
            .min_w(px(0.))
            .items_center()
            .gap(px(2.))
            .overflow_x_scroll()
            .track_scroll(&self.code.breadcrumbs_scroll);
        for (index, crumb) in crumbs.into_iter().enumerate() {
            if index > 0 {
                trail = trail.child(
                    Icon::new(IconName::ChevronRight)
                        .size(px(10.))
                        .flex_shrink_0()
                        .text_color(theme.muted_foreground),
                );
            }
            let icon = match crumb.kind {
                CodeBreadcrumbKind::Folder => IconName::Folder,
                CodeBreadcrumbKind::File => IconName::FileText,
                CodeBreadcrumbKind::Web => IconName::Globe,
            };
            let label = crumb.label;
            let is_web = crumb.kind == CodeBreadcrumbKind::Web;
            let max_w = if is_web { px(520.) } else { px(220.) };
            match crumb.target {
                Some(target) => {
                    let weak = cx.weak_entity();
                    let is_file = crumb.kind == CodeBreadcrumbKind::File;
                    trail = trail.child(
                        h_flex()
                            .id(SharedString::from(format!("code-breadcrumb-{index}")))
                            .items_center()
                            .gap(px(4.))
                            .px(px(3.))
                            .py(px(1.))
                            .min_w(px(0.))
                            .flex_shrink_0()
                            .rounded(px(3.))
                            .child(
                                Icon::new(icon)
                                    .size(px(11.))
                                    .text_color(theme.muted_foreground),
                            )
                            .child(
                                div()
                                    .min_w(px(0.))
                                    .max_w(max_w)
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(label),
                            )
                            .click(theme, move |_, _, cx| {
                                let weak = weak.clone();
                                let target = target.clone();
                                let _ = weak.update(cx, |this, cx| {
                                    this.reveal_code_breadcrumb(&target, is_file, cx);
                                });
                            }),
                    );
                }
                None => {
                    trail = trail.child(
                        h_flex()
                            .items_center()
                            .gap(px(4.))
                            .px(px(3.))
                            .py(px(1.))
                            .min_w(px(0.))
                            .flex_shrink_0()
                            .child(
                                Icon::new(icon)
                                    .size(px(11.))
                                    .text_color(theme.muted_foreground),
                            )
                            .child(
                                div()
                                    .min_w(px(0.))
                                    .max_w(max_w)
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(label),
                            ),
                    );
                }
            }
        }
        let mut bar = h_flex()
            .id("code-breadcrumbs")
            .items_center()
            .gap_1()
            .px_2()
            .h(px(22.))
            .w_full()
            .flex_shrink_0()
            .overflow_hidden()
            // 选中页签是 folder 形状，底部曲线要与紧贴着的面包屑、正文
            // 连成同一种底色（tab_active），不能在这里退回 tab_bar。
            .bg(theme.tab_active)
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(trail);
        if let Some(control) = open_with {
            bar = bar.child(control);
        } else {
            bar = bar.child(
                div()
                    .flex_shrink_0()
                    .px(px(4.))
                    .whitespace_nowrap()
                    .child(mode),
            );
        }
        bar.into_any_element()
    }

    /// 点面包屑：把资源管理器切到前台并定位到这一段。文件段走既有的
    /// `reveal_code_in_explorer`（逐级展开祖先）；目录段连自己一起展开。
    pub(crate) fn reveal_code_breadcrumb(
        &mut self,
        path: &str,
        is_file: bool,
        cx: &mut Context<Self>,
    ) {
        if code_path_is_outside(path) {
            return;
        }
        self.code.side_open = true;
        self.code.view = CodeView::Explorer;
        if is_file {
            self.reveal_code_in_explorer(path, cx);
        } else if !path.is_empty() {
            for folder in code_ancestor_folders(path) {
                self.code.explorer.expanded.insert(folder.clone());
                if !self.code.explorer.children.contains_key(&folder) {
                    self.reload_code_folder(&folder, cx);
                }
            }
            self.code.explorer.expanded.insert(path.to_string());
            if !self.code.explorer.children.contains_key(path) {
                self.reload_code_folder(path, cx);
            }
        }
        self.code.explorer.active = Some(path.to_string());
        cx.notify();
    }
}

fn code_breadcrumb_archive_path(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    name.ends_with(".pak") || name.ends_with(".asar")
}
