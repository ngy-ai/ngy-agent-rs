//! 打开方式的纯模型（ADR-199 / ADR-218 / ADR-233）：可用读法、内置类别、
//! 默认值、自定义后缀规则与校验。界面与写盘动作在 `open_with.rs`。

use std::collections::BTreeMap;

use super::super::file_kind::{code_extension, code_is_svg_path};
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

    pub(crate) fn preview_kind(self) -> Option<CodePreviewKind> {
        match self {
            Self::Html => Some(CodePreviewKind::Html),
            Self::Markdown => Some(CodePreviewKind::Markdown),
            Self::Svg => None,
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

/// 自定义后缀规则的文件类型（ADR-233）：决定该后缀可用的编辑器与预览方式。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CodeOpenKind {
    Text,
    Html,
    Markdown,
    Svg,
}

impl CodeOpenKind {
    /// 添加弹窗里文件类型 chip 的顺序。
    pub(crate) const ALL: [Self; 4] = [Self::Text, Self::Html, Self::Markdown, Self::Svg];

    pub(crate) fn family(self) -> Option<CodeOpenFamily> {
        match self {
            Self::Text => None,
            Self::Html => Some(CodeOpenFamily::Html),
            Self::Markdown => Some(CodeOpenFamily::Markdown),
            Self::Svg => Some(CodeOpenFamily::Svg),
        }
    }

    pub(crate) fn modes(self) -> &'static [CodeOpenMode] {
        self.family()
            .map(CodeOpenFamily::modes)
            .unwrap_or(&TEXT_ONLY)
    }

    pub(crate) fn preview_kind(self) -> Option<CodePreviewKind> {
        self.family().and_then(CodeOpenFamily::preview_kind)
    }

    pub(crate) fn label_key(self) -> &'static str {
        self.family()
            .map(CodeOpenFamily::label_key)
            .unwrap_or("guiFileEditorKindText")
    }

    pub(crate) fn saved(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Html => "html",
            Self::Markdown => "markdown",
            Self::Svg => "svg",
        }
    }

    pub(crate) fn from_saved(text: &str) -> Option<Self> {
        match text {
            "text" => Some(Self::Text),
            "html" => Some(Self::Html),
            "markdown" => Some(Self::Markdown),
            "svg" => Some(Self::Svg),
            _ => None,
        }
    }
}

/// 用户添加的一条后缀规则：例如 `tpl` 按 HTML 文件处理，默认用 HTML 预览打开。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CodeOpenRule {
    pub(crate) kind: CodeOpenKind,
    pub(crate) mode: CodeOpenMode,
}

impl CodeOpenRule {
    pub(crate) fn new(kind: CodeOpenKind, mode: CodeOpenMode) -> Option<Self> {
        kind.modes().contains(&mode).then_some(Self { kind, mode })
    }
}

/// 添加后缀规则时可能被拒绝的四种原因；文案键由配置页翻译。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CodeOpenSuffixError {
    Empty,
    Invalid,
    Builtin,
    Duplicate,
}

impl CodeOpenSuffixError {
    pub(crate) fn message_key(self) -> &'static str {
        match self {
            Self::Empty => "guiFileEditorSuffixErrorEmpty",
            Self::Invalid => "guiFileEditorSuffixErrorInvalid",
            Self::Builtin => "guiFileEditorSuffixErrorBuiltin",
            Self::Duplicate => "guiFileEditorSuffixErrorDuplicate",
        }
    }
}

/// 整理用户输入的后缀：接受 `tpl`、`.tpl` 与 `*.tpl`，统一成小写、不带
/// 点与星号的形态；不是合法后缀时返回 `None`。
pub(crate) fn normalize_code_open_suffix(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let body = trimmed
        .strip_prefix("*.")
        .or_else(|| trimmed.strip_prefix('*'))
        .or_else(|| trimmed.strip_prefix('.'))
        .unwrap_or(trimmed);
    if body.is_empty()
        || !body
            .chars()
            .all(|ch| ch.is_alphanumeric() || matches!(ch, '_' | '-' | '+'))
    {
        return None;
    }
    Some(body.to_lowercase())
}

/// 内置三类已经覆盖的后缀不能再作为自定义规则添加，否则同一后缀会有两份默认值。
pub(crate) fn code_open_suffix_is_builtin(suffix: &str) -> bool {
    matches!(suffix, "html" | "htm" | "md" | "markdown" | "svg")
}

/// 校验并归一化待添加的后缀；错误原因交给配置页翻成对应语言的提示。
pub(crate) fn validate_code_open_suffix(
    raw: &str,
    suffixes: &BTreeMap<String, CodeOpenRule>,
) -> Result<String, CodeOpenSuffixError> {
    if raw.trim().is_empty() {
        return Err(CodeOpenSuffixError::Empty);
    }
    let Some(suffix) = normalize_code_open_suffix(raw) else {
        return Err(CodeOpenSuffixError::Invalid);
    };
    if code_open_suffix_is_builtin(&suffix) {
        return Err(CodeOpenSuffixError::Builtin);
    }
    if suffixes.contains_key(&suffix) {
        return Err(CodeOpenSuffixError::Duplicate);
    }
    Ok(suffix)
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

pub(crate) fn code_open_extension(path: &str) -> String {
    // 工作区外文件可能是 Windows 绝对路径；`code_extension` 只按 `/` 切最后
    // 一段，先统一分隔符，`.` 后面才不会混进目录名。
    code_extension(&path.replace('\\', "/"))
}

pub(crate) fn code_open_rule_for_path(
    path: &str,
    suffixes: &BTreeMap<String, CodeOpenRule>,
) -> Option<CodeOpenRule> {
    suffixes.get(&code_open_extension(path)).copied()
}

/// 按路径与自定义规则解析的可用读法；自定义后缀优先于内置类别。
pub(crate) fn code_open_modes_for_path_with(
    path: &str,
    suffixes: &BTreeMap<String, CodeOpenRule>,
) -> &'static [CodeOpenMode] {
    match code_open_rule_for_path(path, suffixes) {
        Some(rule) => rule.kind.modes(),
        None => code_open_modes_for_path(path),
    }
}

/// 打开方式命令面板里被勾选的编辑器：文件已经以文本页签打开时用页签当前读法，
/// 否则用该类别的默认编辑器；两者都不在可用列表里时退回第一个可用方式。
pub(crate) fn code_open_with_checked_mode(
    open_tab_mode: Option<CodeOpenMode>,
    default_mode: CodeOpenMode,
    available: &[CodeOpenMode],
) -> Option<CodeOpenMode> {
    open_tab_mode
        .filter(|mode| available.contains(mode))
        .or_else(|| available.contains(&default_mode).then_some(default_mode))
        .or_else(|| available.first().copied())
}

#[cfg(test)]
pub(crate) fn code_open_mode_available(path: &str, mode: CodeOpenMode) -> bool {
    code_open_modes_for_path(path).contains(&mode)
}

pub(crate) fn code_preview_kind_for_path_with(
    path: &str,
    suffixes: &BTreeMap<String, CodeOpenRule>,
) -> Option<CodePreviewKind> {
    match code_open_rule_for_path(path, suffixes) {
        Some(rule) => rule.kind.preview_kind(),
        None => code_preview_kind_for_path(path),
    }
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

pub(crate) fn code_default_open_mode_for_path_with(
    path: &str,
    defaults: &BTreeMap<CodeOpenFamily, CodeOpenMode>,
    suffixes: &BTreeMap<String, CodeOpenRule>,
) -> CodeOpenMode {
    if let Some(rule) = code_open_rule_for_path(path, suffixes) {
        return if rule.kind.modes().contains(&rule.mode) {
            rule.mode
        } else {
            CodeOpenMode::Text
        };
    }
    code_default_open_mode_for(path, defaults)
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

/// 写入一条路径的默认编辑器：自定义后缀改对应规则，否则走内置类别的默认值。
pub(crate) fn code_set_default_open_mode_with(
    defaults: &mut BTreeMap<CodeOpenFamily, CodeOpenMode>,
    suffixes: &mut BTreeMap<String, CodeOpenRule>,
    path: &str,
    mode: CodeOpenMode,
) -> bool {
    let suffix = code_open_extension(path);
    if let Some(rule) = suffixes.get_mut(&suffix) {
        if !rule.kind.modes().contains(&mode) {
            return false;
        }
        rule.mode = mode;
        return true;
    }
    code_set_default_open_mode(defaults, path, mode)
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
