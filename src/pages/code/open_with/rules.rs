//! 打开方式的纯模型（ADR-199 / ADR-218）：可用读法、内置类别与默认值校验。
//! 界面与写盘动作在 `open_with.rs`。

use std::collections::BTreeMap;

use super::super::file_kind::code_is_svg_path;
use super::super::{CodePreviewKind, code_preview_kind_for_path};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum CodeOpenMode {
    #[default]
    Text,
    HtmlPreview,
    LivePreview,
    MarkdownPreview,
    MarkdownSplit,
    ImageViewer,
}

impl CodeOpenMode {
    pub(crate) fn label_key(self) -> &'static str {
        match self {
            CodeOpenMode::Text => "codeTabOpenWithText",
            CodeOpenMode::HtmlPreview => "codeOpenWithHtmlPreview",
            CodeOpenMode::LivePreview => "codeLivePreview",
            CodeOpenMode::MarkdownPreview => "codeOpenWithMarkdownPreview",
            CodeOpenMode::MarkdownSplit => "codeOpenWithMarkdownSplit",
            CodeOpenMode::ImageViewer => "codeTabOpenWithImage",
        }
    }

    /// 整块预览的文档种类；MD 混合与图片查看器不算整块文档预览。
    pub(crate) fn preview_kind(self) -> Option<CodePreviewKind> {
        match self {
            CodeOpenMode::HtmlPreview | CodeOpenMode::LivePreview => Some(CodePreviewKind::Html),
            CodeOpenMode::MarkdownPreview => Some(CodePreviewKind::Markdown),
            _ => None,
        }
    }

    /// 写进 `ui.json` 的英文词；改变体名不应该读不回用户上次保存的默认值。
    pub(crate) fn saved(self) -> &'static str {
        match self {
            CodeOpenMode::Text => "text",
            CodeOpenMode::HtmlPreview => "html-preview",
            CodeOpenMode::LivePreview => "live-preview",
            CodeOpenMode::MarkdownPreview => "markdown-preview",
            CodeOpenMode::MarkdownSplit => "markdown-split",
            CodeOpenMode::ImageViewer => "image-viewer",
        }
    }

    pub(crate) fn from_saved(text: &str) -> Option<Self> {
        match text {
            "text" => Some(CodeOpenMode::Text),
            "html-preview" => Some(CodeOpenMode::HtmlPreview),
            "live-preview" => Some(CodeOpenMode::LivePreview),
            "markdown-preview" => Some(CodeOpenMode::MarkdownPreview),
            "markdown-split" => Some(CodeOpenMode::MarkdownSplit),
            "image-viewer" => Some(CodeOpenMode::ImageViewer),
            _ => None,
        }
    }
}

/// 可设置默认编辑器的文件类别。同一类别的后缀共用一份默认值，与 VS Code
/// 图 2 的 `*.{...}` 分组相同（ADR-218）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum CodeOpenFamily {
    Html,
    Markdown,
    Svg,
}

impl CodeOpenFamily {
    /// 配置页按这一顺序列出所有可设置默认编辑器的文件类别。
    pub(crate) const ALL: [Self; 3] = [Self::Html, Self::Markdown, Self::Svg];

    pub(crate) fn for_path(path: &str) -> Option<Self> {
        match code_preview_kind_for_path(path) {
            Some(CodePreviewKind::Html) => Some(Self::Html),
            Some(CodePreviewKind::Markdown) => Some(Self::Markdown),
            None if code_is_svg_path(path) => Some(Self::Svg),
            None => None,
        }
    }

    pub(crate) fn modes(self) -> &'static [CodeOpenMode] {
        match self {
            Self::Html => &HTML_MODES,
            Self::Markdown => &MARKDOWN_MODES,
            Self::Svg => &SVG_MODES,
        }
    }

    /// 菜单里显示的后缀范围，也就是这条默认值实际覆盖的文件。
    pub(crate) fn pattern(self) -> &'static str {
        match self {
            Self::Html => "*.{html,htm}",
            Self::Markdown => "*.{md,markdown}",
            Self::Svg => "*.svg",
        }
    }

    /// 配置页「文件类型」一列的文字。
    pub(crate) fn label_key(self) -> &'static str {
        match self {
            Self::Html => "guiFileEditorKindHtml",
            Self::Markdown => "guiFileEditorKindMarkdown",
            Self::Svg => "guiFileEditorKindSvg",
        }
    }

    pub(crate) fn saved(self) -> &'static str {
        match self {
            Self::Html => "html",
            Self::Markdown => "markdown",
            Self::Svg => "svg",
        }
    }

    pub(crate) fn from_saved(text: &str) -> Option<Self> {
        match text {
            "html" => Some(Self::Html),
            "markdown" => Some(Self::Markdown),
            "svg" => Some(Self::Svg),
            _ => None,
        }
    }
}

const TEXT_ONLY: [CodeOpenMode; 1] = [CodeOpenMode::Text];
const HTML_MODES: [CodeOpenMode; 3] = [
    CodeOpenMode::Text,
    CodeOpenMode::HtmlPreview,
    CodeOpenMode::LivePreview,
];
const MARKDOWN_MODES: [CodeOpenMode; 3] = [
    CodeOpenMode::Text,
    CodeOpenMode::MarkdownPreview,
    CodeOpenMode::MarkdownSplit,
];
const SVG_MODES: [CodeOpenMode; 2] = [CodeOpenMode::Text, CodeOpenMode::ImageViewer];

/// 一个文件在「打开方式」里真实可用的方式；顺序就是菜单顺序。
pub(crate) fn code_open_modes_for_path(path: &str) -> &'static [CodeOpenMode] {
    CodeOpenFamily::for_path(path)
        .map(CodeOpenFamily::modes)
        .unwrap_or(&TEXT_ONLY)
}

pub(crate) fn code_open_mode_available(path: &str, mode: CodeOpenMode) -> bool {
    code_open_modes_for_path(path).contains(&mode)
}

/// 这个文件按当前偏好应该用哪种方式打开：没有设置、或者保存的方式对这个
/// 类别不可用（手改 / 过期的 `ui.json`）都回退到文本编辑器。
pub(crate) fn code_default_open_mode_for_family(
    family: CodeOpenFamily,
    defaults: &BTreeMap<CodeOpenFamily, CodeOpenMode>,
) -> CodeOpenMode {
    defaults
        .get(&family)
        .copied()
        .filter(|mode| family.modes().contains(mode))
        .unwrap_or(CodeOpenMode::Text)
}

pub(crate) fn code_default_open_mode_for(
    path: &str,
    defaults: &BTreeMap<CodeOpenFamily, CodeOpenMode>,
) -> CodeOpenMode {
    CodeOpenFamily::for_path(path)
        .map(|family| code_default_open_mode_for_family(family, defaults))
        .unwrap_or(CodeOpenMode::Text)
}

/// 写入一个类别的默认编辑器；方式对该类别不可用时拒绝。配置页直接用它，
/// 打开方式子菜单经 `code_set_default_open_mode` 复用同一校验。
pub(crate) fn code_set_default_open_mode_for_family(
    defaults: &mut BTreeMap<CodeOpenFamily, CodeOpenMode>,
    family: CodeOpenFamily,
    mode: CodeOpenMode,
) -> bool {
    if !family.modes().contains(&mode) {
        return false;
    }
    defaults.insert(family, mode);
    true
}

/// 写入一个类别的默认编辑器；文件没有可选类别、或方式对该类别不可用时拒绝。
pub(crate) fn code_set_default_open_mode(
    defaults: &mut BTreeMap<CodeOpenFamily, CodeOpenMode>,
    path: &str,
    mode: CodeOpenMode,
) -> bool {
    let Some(family) = CodeOpenFamily::for_path(path) else {
        return false;
    };
    code_set_default_open_mode_for_family(defaults, family, mode)
}

/// 从预览里点相对链接跳到另一份文档时，沿用源 `navigatePreview`：目标能预览
/// 就继续用预览读，否则按默认文本方式打开。
pub(crate) fn code_default_preview_mode(path: &str) -> Option<CodeOpenMode> {
    match code_preview_kind_for_path(path) {
        Some(CodePreviewKind::Html) => Some(CodeOpenMode::HtmlPreview),
        Some(CodePreviewKind::Markdown) => Some(CodeOpenMode::MarkdownPreview),
        None => None,
    }
}
