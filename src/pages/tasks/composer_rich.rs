//! 任务窗口输入区的富文本语义（ADR-194）：输入框里的原子 chip、`@` / `/`
//! 触发词、文件索引过滤，以及发送前把 chip 展开成模型读到的那段话。
//!
//! 文本本身仍归 `TextareaState`：它已经会编辑、撤销、输入法、并且自带
//! [`InlineToken`] 的原子范围。这里只做三件窗口会问的事——光标前是不是一个
//! 触发词、候选列表是什么、发送时每个 chip 该变成什么。所有函数都不碰窗口，
//! 测试直接读答案。
//!
//! 与源 `composerBlocks.js` 的偏离写进了 ADR-190：文件引用不再把整段正文塞进
//! 提示词，而是保留 `@路径:起-止` 并在末尾列一张「请用 read_file 读这些文件」
//! 的清单。任务消息上限是 8000 字符，塞正文会让一次普通引用直接超限；模型
//! 本来就有 read_file，路径＋行范围才是 Coding Agent 的常规做法。

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use super::composer::skill_label;
use crate::*;

/// 候选最多列这么多行：一屏能扫完，键盘也不会走到看不见的地方。
pub(crate) const MENTION_ITEM_LIMIT: usize = 10;
/// 触发词后面的查询最长这么多字符；再长就不是文件/技能名了。
pub(crate) const MENTION_QUERY_LIMIT: usize = 160;

/// `@` 找文件与图片，`/` 找技能。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ComposerMentionKind {
    File,
    Skill,
}

/// 光标前正在输入的一个触发词。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ComposerTrigger {
    pub(crate) kind: ComposerMentionKind,
    /// 触发字符（`@` 或 `/`）在文本里的字节偏移。
    pub(crate) start: usize,
    /// 触发字符之后、光标之前的查询。
    pub(crate) query: String,
}

/// 候选面板的一行。文件与技能共用一个类型，窗口只按 `kind` 选图标。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ComposerMentionItem {
    File {
        /// 工作区相对路径（正斜杠）；工作区外的附件是绝对路径。
        display: String,
        /// 绝对路径，插入图片 token 时用。
        path: PathBuf,
        /// 0 表示整个文件；否则是 1 起始的闭区间。
        from: u32,
        to: u32,
    },
    Skill(Skill),
}

impl ComposerMentionItem {
    /// 稳定 id：同一份文件同一个行范围只保留一个候选，重绘不换身份。
    pub(crate) fn key(&self) -> String {
        match self {
            Self::File {
                display, from, to, ..
            } => format!("file:{display}#{from}-{to}"),
            Self::Skill(skill) => format!("skill:{}", skill.path),
        }
    }

    /// 行首那枚粗体名字：文件名或技能的展示名。
    pub(crate) fn label(&self) -> String {
        match self {
            Self::File {
                display, from, to, ..
            } => file_token_label(display, *from, *to),
            Self::Skill(skill) => skill_label(skill),
        }
    }

    /// 名字右边的灰字：文件所在文件夹，或技能说明。
    pub(crate) fn detail(&self) -> String {
        match self {
            Self::File { display, .. } => display
                .rsplit_once('/')
                .map(|(folder, _)| folder.to_string())
                .unwrap_or_default(),
            Self::Skill(skill) => skill.description.clone(),
        }
    }

    /// chip 里那行原文：文件是 `@路径[:行]`，技能是 `/文件夹名`。
    pub(crate) fn token_text(&self) -> String {
        match self {
            Self::File {
                display,
                path,
                from,
                to,
            } if is_image_path(path) => {
                let name = display.rsplit('/').next().unwrap_or(display);
                format!("@{name}")
            }
            Self::File {
                display, from, to, ..
            } => file_token_text(display, *from, *to),
            Self::Skill(skill) => format!("/{}", skill.name),
        }
    }
}

/// 弹出的候选面板状态。`start` 是触发字符的位置，选中后替换 `start..cursor`。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ComposerMention {
    pub(crate) kind: ComposerMentionKind,
    pub(crate) start: usize,
    pub(crate) query: String,
    pub(crate) items: Vec<ComposerMentionItem>,
    pub(crate) selected: usize,
}

/// 一个 chip 的语义载荷。文本与范围在 `TextareaState`，这里存「它指什么」。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ComposerToken {
    File {
        display: String,
        /// 绝对路径；点击 chip 时据此在编辑区打开（工作区内转相对路径）。
        path: PathBuf,
        from: u32,
        to: u32,
    },
    Image {
        path: PathBuf,
        display: String,
    },
    Skill {
        label: String,
        description: String,
    },
}

/// 输入框里一个 token 的范围与 id。展开函数拿它和 `ComposerToken` 对上。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ComposerSpan {
    pub(crate) range: Range<usize>,
    pub(crate) id: String,
}

/// 光标前是不是一个还没被选掉的 `@` / `/` 触发词。
///
/// 只认当前行；`/` 还必须站在行首或空白之后，否则 `12/17` 这种普通文本也会
/// 弹技能面板。`@` 允许跟在句子里，但前一个字符必须是空白或开括号，避免把
/// 邮箱地址当成引用。
pub(crate) fn composer_trigger_at(text: &str, cursor: usize) -> Option<ComposerTrigger> {
    let cursor = cursor.min(text.len());
    if !text.is_char_boundary(cursor) {
        return None;
    }
    let line_start = text[..cursor]
        .rfind('\n')
        .map(|index| index + 1)
        .unwrap_or(0);
    let line = &text[line_start..cursor];
    if line.chars().count() > MENTION_QUERY_LIMIT + 2 {
        return None;
    }
    let at = line.rfind('@').filter(|index| {
        *index == 0
            || line[..*index]
                .chars()
                .next_back()
                .is_some_and(|ch| ch.is_whitespace() || "([{<\"'".contains(ch))
    });
    let slash = line.rfind('/').filter(|index| {
        *index == 0
            || line[..*index]
                .chars()
                .next_back()
                .is_some_and(char::is_whitespace)
    });
    let (kind, index) = match (at, slash) {
        (Some(at), Some(slash)) if slash > at => (ComposerMentionKind::Skill, slash),
        (Some(at), _) => (ComposerMentionKind::File, at),
        (None, Some(slash)) => (ComposerMentionKind::Skill, slash),
        (None, None) => return None,
    };
    let query = line[index + 1..].to_string();
    if query.chars().count() > MENTION_QUERY_LIMIT
        || (kind == ComposerMentionKind::Skill && query.chars().any(char::is_whitespace))
    {
        return None;
    }
    Some(ComposerTrigger {
        kind,
        start: line_start + index,
        query,
    })
}

/// 把 `路径:12` / `路径:12-20` 拆成路径与闭区间；不认识的尾段原样留在路径里。
///
/// Windows 盘符里的冒号不会误判：`C:\x` 的尾段不是纯数字，`rsplit_once` 退回
/// 到更早的冒号也仍然不是数字，于是整串都是路径。
pub(crate) fn split_file_range(query: &str) -> (String, Option<(u32, u32)>) {
    let Some((path, tail)) = query.rsplit_once(':') else {
        return (query.to_string(), None);
    };
    if path.is_empty() {
        return (query.to_string(), None);
    }
    let parse = |text: &str| {
        text.parse::<u32>()
            .ok()
            .map(|value| value.clamp(1, 1_000_000))
    };
    let range = match tail.split_once('-') {
        Some((from, to)) => match (parse(from), parse(to)) {
            (Some(from), Some(to)) => Some((from.min(to), from.max(to))),
            _ => None,
        },
        None => parse(tail).map(|line| (line, line)),
    };
    match range {
        Some(range) => (path.to_string(), Some(range)),
        None => (query.to_string(), None),
    }
}

/// 文件候选的排序：文件名完全相同 > 文件名前缀 > 文件名包含 > 路径前缀 > 路径包含。
///
/// 同档里短的、目录浅的排前面——输入 `main` 时 `src/main.rs` 比
/// `crates/a/b/main_helper.rs` 更可能是想找的那个。
pub(crate) fn filter_composer_files(files: &[String], query: &str, limit: usize) -> Vec<String> {
    let needle = query.trim().to_lowercase().replace('\\', "/");
    let mut ranked: Vec<(u8, usize, usize, String)> = Vec::new();
    for path in files {
        let lower = path.to_lowercase();
        let name = lower.rsplit('/').next().unwrap_or(&lower);
        let score = if needle.is_empty() || name == needle {
            0
        } else if name.starts_with(&needle) {
            1
        } else if name.contains(&needle) {
            2
        } else if lower.starts_with(&needle) {
            3
        } else if lower.contains(&needle) {
            4
        } else {
            continue;
        };
        ranked.push((score, lower.matches('/').count(), lower.len(), path.clone()));
    }
    ranked.sort_by(|left, right| {
        left.0
            .cmp(&right.0)
            .then(left.1.cmp(&right.1))
            .then(left.2.cmp(&right.2))
            .then(left.3.cmp(&right.3))
    });
    ranked
        .into_iter()
        .take(limit)
        .map(|(_, _, _, path)| path)
        .collect()
}

/// 技能候选：名称、展示名、说明任一命中即可；空查询列全部。
pub(crate) fn filter_composer_skills(skills: &[Skill], query: &str, limit: usize) -> Vec<Skill> {
    let needle = query.trim().to_lowercase();
    let mut matched: Vec<Skill> = skills
        .iter()
        .filter(|skill| {
            needle.is_empty()
                || skill.name.to_lowercase().contains(&needle)
                || skill.display_name.to_lowercase().contains(&needle)
                || skill.description.to_lowercase().contains(&needle)
        })
        .cloned()
        .collect();
    matched.sort_by(|left, right| {
        skill_label(left)
            .to_lowercase()
            .cmp(&skill_label(right).to_lowercase())
            .then(left.path.cmp(&right.path))
    });
    matched.truncate(limit);
    matched
}

/// chip 的名字：文件名 + 行范围；单行只写一个数字，与源 `formatReferenceLabel`
/// 的写法一致。
pub(crate) fn file_token_label(display: &str, from: u32, to: u32) -> String {
    let name = display.rsplit('/').next().unwrap_or(display);
    if from == 0 {
        return name.to_string();
    }
    if to > from {
        format!("{name}:{from}-{to}")
    } else {
        format!("{name}:{from}")
    }
}

/// 写回输入框的原文：整文件是 `@路径`，带行是 `@路径:12-20`。
pub(crate) fn file_token_text(display: &str, from: u32, to: u32) -> String {
    if from == 0 {
        format!("@{display}")
    } else if to > from {
        format!("@{display}:{from}-{to}")
    } else {
        format!("@{display}:{from}")
    }
}

/// 把一个绝对路径变成整文件候选：工作区内的写相对路径（与 `@` 候选同一形状），
/// 工作区外的写正斜杠绝对路径。回形针、粘贴与资源管理器右键共用它，所以三种
/// 入口得到的 chip 完全一样（ADR-196）。
pub(crate) fn composer_file_item(root: Option<&Path>, path: &Path) -> ComposerMentionItem {
    let display = root
        .and_then(|root| code_rs::relative_from_absolute(root, path))
        .unwrap_or_else(|| path.to_string_lossy().replace('\\', "/"));
    ComposerMentionItem::File {
        display,
        path: path.to_path_buf(),
        from: 0,
        to: 0,
    }
}

/// 输入框里的这个 chip 点击时是否会在编辑区打开文件。
///
/// 文件与图片 chip 可点，技能 chip 没有打开动作（ADR-196 / ADR-217）；
/// 悬停手型只给真正可点的 chip，免得技能 chip 也给出「点得动」的假承诺。
pub(crate) fn composer_token_opens_file(id: &str) -> bool {
    id.starts_with("file:") || id.starts_with("image:")
}

/// 发送前的展开：技能 chip 换成源实现那句「使用技能 …」，文件与图片的 chip
/// 保持 `@…` 原文，末尾追加一张清单。
///
/// 返回值第二项是图片的绝对路径，交给 `agent-rs` 变成 `image_url` 消息部分；
/// 不支持图片的模型只看到第一项里的路径文字。
pub(crate) fn compose_composer_prompt(
    text: &str,
    spans: &[ComposerSpan],
    tokens: &HashMap<String, ComposerToken>,
    lang: Lang,
) -> (String, Vec<String>) {
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0usize;
    let mut files: Vec<(String, u32, u32)> = Vec::new();
    let mut images: Vec<String> = Vec::new();
    for span in spans {
        if span.range.start < cursor
            || span.range.end > text.len()
            || !text.is_char_boundary(span.range.start)
            || !text.is_char_boundary(span.range.end)
        {
            continue;
        }
        out.push_str(&text[cursor..span.range.start]);
        match tokens.get(&span.id) {
            Some(ComposerToken::Skill { label, description }) => {
                out.push_str(&skill_line(lang, label, description));
            }
            Some(ComposerToken::File {
                display, from, to, ..
            }) => {
                out.push_str(&text[span.range.clone()]);
                files.push((display.clone(), *from, *to));
            }
            Some(ComposerToken::Image { path, .. }) => {
                out.push_str(&text[span.range.clone()]);
                images.push(path.to_string_lossy().to_string());
            }
            None => out.push_str(&text[span.range.clone()]),
        }
        cursor = span.range.end;
    }
    if cursor < text.len() {
        out.push_str(&text[cursor..]);
    }
    files.dedup();
    if !files.is_empty() {
        out.push_str(
            "\n\nReferenced files (read them with read_file; ranges are 1-based and inclusive):",
        );
        let mut seen: Vec<(String, u32, u32)> = Vec::new();
        for (display, from, to) in files {
            if seen.contains(&(display.clone(), from, to)) {
                continue;
            }
            seen.push((display.clone(), from, to));
            out.push_str("\n- ");
            out.push_str(&file_reference_line(&display, from, to));
        }
    }
    images.sort();
    images.dedup();
    if !images.is_empty() {
        out.push_str("\n\nAttached images:");
        for path in &images {
            out.push_str("\n- ");
            out.push_str(path);
        }
    }
    (out.trim().to_string(), images)
}

/// 清单里一条文件引用：整文件只写路径，带行写 `路径:起-止`。
pub(crate) fn file_reference_line(display: &str, from: u32, to: u32) -> String {
    if from == 0 {
        display.to_string()
    } else if to > from {
        format!("{display}:{from}-{to}")
    } else {
        format!("{display}:{from}")
    }
}

fn skill_line(lang: Lang, label: &str, description: &str) -> String {
    if description.is_empty() {
        trf(lang, "composerSkillLine", &[label])
    } else {
        trf(lang, "composerSkillLineDesc", &[label, description])
    }
}

/// 图片扩展名表；`@` 候选与附件按钮都按它分流。
pub(crate) fn is_image_path(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            matches!(
                extension.to_lowercase().as_str(),
                "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "tif" | "tiff" | "ico" | "svg"
            )
        })
}

/// 附件目录：与 `ui.json` 同一个应用数据目录，`NGY_UI` 与便携模式一并跟随
/// （ADR-292）。
pub(crate) fn attachments_dir_for(ui_state: &Path) -> Option<PathBuf> {
    ui_state.parent().map(|dir| dir.join("attachments"))
}

pub(crate) fn attachments_dir() -> Option<PathBuf> {
    let dir = attachments_dir_for(&ui_state_path()?)?;
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

static NEXT_SAVED_IMAGE: AtomicU64 = AtomicU64::new(0);

/// 把剪贴板图片写成文件，返回路径。文件名只含 ASCII，碰撞由时间戳 + 序号避免。
pub(crate) fn save_pasted_image_in(
    dir: &Path,
    bytes: &[u8],
    extension: &str,
) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0);
    let sequence = NEXT_SAVED_IMAGE.fetch_add(1, Ordering::Relaxed);
    let extension = extension.trim_start_matches('.').to_lowercase();
    let path = dir.join(format!("pasted-{stamp}-{sequence}.{extension}"));
    std::fs::write(&path, bytes)?;
    Ok(path)
}
