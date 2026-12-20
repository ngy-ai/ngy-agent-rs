//! 任务输入区的草稿与模型记忆（ADR-276），移植 `composerDraft.js` 与
//! `composerModelMemory.js`。
//!
//! 源实现把两件事放在 `localStorage`：每个会话一份草稿（文本 + 引用块），
//! 以及按会话 / 工作区两级记住的模型选择。桌面窗口没有浏览器存储，对应物是
//! `ui.json` 旁的 `composer.json`（`NGY_UI` 一并搬走）。草稿的内容模型跟随
//! 本窗口的输入区：自由文本加原子行内 token（ADR-194/196），所以存的是
//! `text` 与 token 的范围、标签和载荷，而不是源里的引用块。

use std::collections::BTreeMap;
use std::path::Path;

use gpui_kit::base::input::{InlineToken, InputContent};
use serde_json::{Map, Value, json};

use super::composer_rich::ComposerToken;
use crate::*;

/// 与 `ui.json` 同目录的草稿 / 模型记忆文件。
pub(crate) const COMPOSER_STATE_FILE: &str = "composer.json";

/// 草稿里的一个行内 token：范围是 `text` 的字节区间。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ComposerDraftToken {
    pub(crate) id: String,
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) text: String,
    pub(crate) label: String,
    pub(crate) token: ComposerToken,
}

/// 一个会话的草稿：输入框全文与其中的 chip。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ComposerDraft {
    pub(crate) text: String,
    pub(crate) tokens: Vec<ComposerDraftToken>,
}

/// 窗口的草稿与模型记忆：`drafts` 按会话 id，模型分会话 / 工作区两档。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ComposerStore {
    pub(crate) drafts: BTreeMap<String, ComposerDraft>,
    pub(crate) session_models: BTreeMap<String, String>,
    pub(crate) workspace_models: BTreeMap<String, String>,
}

/// `hasComposerContent`：空白文本不算内容，chip 本身算。
pub(crate) fn has_composer_content(draft: &ComposerDraft) -> bool {
    !draft.text.trim().is_empty() || !draft.tokens.is_empty()
}

/// `resolveModelId`：记住的模型还在列表里就用它，否则落到第一个模型；
/// 列表为空时没有可选模型。
pub(crate) fn resolve_remembered_model(
    models: &[Model],
    remembered: Option<&str>,
) -> Option<String> {
    if models.is_empty() {
        return None;
    }
    if let Some(remembered) = remembered.filter(|id| !id.is_empty())
        && models.iter().any(|model| model.model_id == remembered)
    {
        return Some(remembered.to_string());
    }
    Some(models[0].model_id.clone())
}

/// 一个 token 能否原样挂回文本：范围在界内且落在字符边界、切片与 token
/// 原文一致、id / 文本 / 标签非空且不含控制字符（`InlineToken::validate`
/// 的同一组约束），载荷至少带一个名字。
fn token_is_valid(text: &str, token: &ComposerDraftToken) -> bool {
    if token.start >= token.end
        || token.end > text.len()
        || !text.is_char_boundary(token.start)
        || !text.is_char_boundary(token.end)
        || text[token.start..token.end] != token.text
    {
        return false;
    }
    let clean = |value: &str| {
        !value.is_empty()
            && !value
                .chars()
                .any(|ch| ch.is_control() || matches!(ch, '\u{2028}' | '\u{2029}'))
    };
    if !clean(&token.id) || !clean(&token.text) || !clean(&token.label) {
        return false;
    }
    match &token.token {
        ComposerToken::File { display, .. } | ComposerToken::Image { display, .. } => {
            !display.is_empty()
        }
        ComposerToken::Skill { .. } => true,
    }
}

/// 读回来的草稿先清洗：坏 token 丢掉（保留文本），按起点排序，重叠的后者
/// 丢弃。源 `sanitizeBlocks` 丢坏块、重排行号的意图相同，只是这里清洗的是
/// 字节区间。
pub(crate) fn sanitize_draft(draft: ComposerDraft) -> ComposerDraft {
    let ComposerDraft { text, tokens } = draft;
    let mut kept: Vec<ComposerDraftToken> = tokens
        .into_iter()
        .filter(|token| token_is_valid(&text, token))
        .collect();
    kept.sort_by_key(|token| (token.start, token.end));
    let mut out: Vec<ComposerDraftToken> = Vec::with_capacity(kept.len());
    let mut cursor = 0usize;
    for token in kept {
        if token.start < cursor {
            continue;
        }
        cursor = token.end;
        out.push(token);
    }
    ComposerDraft { text, tokens: out }
}

fn token_to_json(token: &ComposerDraftToken) -> Value {
    let payload = match &token.token {
        ComposerToken::File {
            display,
            path,
            from,
            to,
        } => json!({
            "kind": "file",
            "display": display,
            "path": path.to_string_lossy(),
            "from": from,
            "to": to,
        }),
        ComposerToken::Image { path, display } => json!({
            "kind": "image",
            "path": path.to_string_lossy(),
            "display": display,
        }),
        ComposerToken::Skill { label, description } => json!({
            "kind": "skill",
            "label": label,
            "description": description,
        }),
    };
    json!({
        "id": token.id,
        "start": token.start,
        "end": token.end,
        "text": token.text,
        "label": token.label,
        "token": payload,
    })
}

fn token_from_json(value: &Value) -> Option<ComposerDraftToken> {
    let object = value.as_object()?;
    let string = |key: &str| object.get(key).and_then(Value::as_str);
    let number = |key: &str| {
        object
            .get(key)
            .and_then(Value::as_u64)
            .and_then(|value| usize::try_from(value).ok())
    };
    let payload = object.get("token")?.as_object()?;
    let kind = payload.get("kind").and_then(Value::as_str)?;
    let token = match kind {
        "file" => ComposerToken::File {
            display: payload.get("display")?.as_str()?.to_string(),
            path: PathBuf::from(payload.get("path")?.as_str()?),
            from: payload
                .get("from")
                .and_then(Value::as_u64)
                .and_then(|value| u32::try_from(value).ok())
                .unwrap_or(0),
            to: payload
                .get("to")
                .and_then(Value::as_u64)
                .and_then(|value| u32::try_from(value).ok())
                .unwrap_or(0),
        },
        "image" => ComposerToken::Image {
            path: PathBuf::from(payload.get("path")?.as_str()?),
            display: payload.get("display")?.as_str()?.to_string(),
        },
        "skill" => ComposerToken::Skill {
            label: payload.get("label")?.as_str()?.to_string(),
            description: payload
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
        },
        _ => return None,
    };
    Some(ComposerDraftToken {
        id: string("id")?.to_string(),
        start: number("start")?,
        end: number("end")?,
        text: string("text")?.to_string(),
        label: string("label")?.to_string(),
        token,
    })
}

fn draft_to_json(draft: &ComposerDraft) -> Value {
    json!({
        "text": draft.text,
        "tokens": draft.tokens.iter().map(token_to_json).collect::<Vec<_>>(),
    })
}

/// 草稿的 JSON 值：字符串是旧格式（整段当纯文本，源 `loadComposerDraft` 的
/// 旧草稿路径）；对象只认带 `text` 或 `tokens` 的本模块形状。
fn draft_from_json(value: &Value) -> Option<ComposerDraft> {
    if let Some(text) = value.as_str() {
        return Some(ComposerDraft {
            text: text.to_string(),
            tokens: Vec::new(),
        });
    }
    let object = value.as_object()?;
    if !object.contains_key("text") && !object.contains_key("tokens") {
        return None;
    }
    let text = object
        .get("text")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let tokens = object
        .get("tokens")
        .and_then(Value::as_array)
        .map(|entries| entries.iter().filter_map(token_from_json).collect())
        .unwrap_or_default();
    Some(sanitize_draft(ComposerDraft { text, tokens }))
}

fn string_map_to_json(map: &BTreeMap<String, String>) -> Value {
    let mut object = Map::new();
    for (key, value) in map {
        if !key.is_empty() && !value.is_empty() {
            object.insert(key.clone(), Value::String(value.clone()));
        }
    }
    Value::Object(object)
}

fn string_map_from_json(value: Option<&Value>) -> BTreeMap<String, String> {
    let Some(entries) = value.and_then(Value::as_object) else {
        return BTreeMap::new();
    };
    entries
        .iter()
        .filter_map(|(key, value)| {
            let value = value.as_str()?;
            (!key.is_empty() && !value.is_empty()).then(|| (key.clone(), value.to_string()))
        })
        .collect()
}

/// 落盘格式：`{"drafts":{...},"sessionModels":{...},"workspaceModels":{...}}`。
/// `BTreeMap` 让键顺序固定，同样的状态写两次得到同一串字节。
pub(crate) fn composer_store_to_json(store: &ComposerStore) -> String {
    let mut drafts = Map::new();
    for (session_id, draft) in &store.drafts {
        if !session_id.is_empty() && has_composer_content(draft) {
            drafts.insert(session_id.clone(), draft_to_json(draft));
        }
    }
    let value = json!({
        "drafts": Value::Object(drafts),
        "sessionModels": string_map_to_json(&store.session_models),
        "workspaceModels": string_map_to_json(&store.workspace_models),
    });
    serde_json::to_string(&value).unwrap_or_default()
}

/// 读回：坏 JSON 当空；草稿条目是字符串时按旧格式纯文本读，对象只认本模块
/// 形状，空内容不保留（与源「空草稿删键」一致）。
pub(crate) fn composer_store_from_json(text: &str) -> ComposerStore {
    let Ok(value) = serde_json::from_str::<Value>(text) else {
        return ComposerStore::default();
    };
    let Some(object) = value.as_object() else {
        return ComposerStore::default();
    };
    let mut store = ComposerStore {
        session_models: string_map_from_json(object.get("sessionModels")),
        workspace_models: string_map_from_json(object.get("workspaceModels")),
        ..ComposerStore::default()
    };
    if let Some(entries) = object.get("drafts").and_then(Value::as_object) {
        for (session_id, raw) in entries {
            if session_id.is_empty() {
                continue;
            }
            let Some(draft) = draft_from_json(raw) else {
                continue;
            };
            if has_composer_content(&draft) {
                store.drafts.insert(session_id.clone(), draft);
            }
        }
    }
    store
}

/// `composer.json` 的路径：与 `ui.json` 同目录，`NGY_UI` 一并覆盖。
pub(crate) fn composer_store_path_for(ui_state: &Path) -> PathBuf {
    ui_state.with_file_name(COMPOSER_STATE_FILE)
}

pub(crate) fn composer_store_path() -> Option<PathBuf> {
    let state = ui_state_path()?;
    Some(composer_store_path_for(&state))
}

impl ComposerStore {
    pub(crate) fn load() -> Self {
        composer_store_path()
            .map(|path| Self::load_from(&path))
            .unwrap_or_default()
    }

    pub(crate) fn load_from(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .map(|text| composer_store_from_json(&text))
            .unwrap_or_default()
    }

    /// 写盘尽力而为：写不进去（只读目录、路径被占）时窗口照常工作，只是下次
    /// 启动丢草稿，与 `save_ui_prefs` 同一个规矩（ADR-054）。
    pub(crate) fn save(&self) {
        if let Some(path) = composer_store_path() {
            self.save_to(&path);
        }
    }

    pub(crate) fn save_to(&self, path: &Path) {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(path, composer_store_to_json(self));
    }

    /// `loadRememberedModel`：会话自己的选择优先，其次工作区上次的选择；
    /// 空 id 与空值都不算记住。
    pub(crate) fn remembered_model(
        &self,
        session_id: Option<&str>,
        workspace_id: Option<&str>,
    ) -> Option<String> {
        session_id
            .filter(|id| !id.is_empty())
            .and_then(|id| self.session_models.get(id))
            .filter(|id| !id.is_empty())
            .cloned()
            .or_else(|| {
                workspace_id
                    .filter(|id| !id.is_empty())
                    .and_then(|id| self.workspace_models.get(id))
                    .filter(|id| !id.is_empty())
                    .cloned()
            })
    }

    /// 只改内存里的两档记忆（不写盘）：显式选择写会话与工作区两档；空值
    /// 删掉两档的键（源 `writeStoredModel` 的 removeItem）。
    pub(crate) fn set_remembered_model(
        &mut self,
        session_id: Option<&str>,
        workspace_id: Option<&str>,
        model_id: Option<&str>,
    ) {
        let value = model_id.filter(|id| !id.is_empty());
        let session_key = session_id.filter(|id| !id.is_empty());
        let workspace_key = workspace_id.filter(|id| !id.is_empty());
        for (map, key) in [
            (&mut self.session_models, session_key),
            (&mut self.workspace_models, workspace_key),
        ] {
            let Some(key) = key else { continue };
            match value {
                Some(id) => {
                    map.insert(key.to_string(), id.to_string());
                }
                None => {
                    map.remove(key);
                }
            }
        }
    }

    /// `saveRememberedModel`：改内存并落盘。
    pub(crate) fn remember_model(
        &mut self,
        session_id: Option<&str>,
        workspace_id: Option<&str>,
        model_id: Option<&str>,
    ) {
        self.set_remembered_model(session_id, workspace_id, model_id);
        self.save();
    }

    /// 只改内存里的草稿（不写盘）：有内容才存，空草稿删掉该会话的条目。
    pub(crate) fn put_draft(&mut self, session_id: &str, draft: ComposerDraft) {
        if session_id.is_empty() {
            return;
        }
        let draft = sanitize_draft(draft);
        if has_composer_content(&draft) {
            self.drafts.insert(session_id.to_string(), draft);
        } else {
            self.drafts.remove(session_id);
        }
    }

    /// `saveComposerDraft`：改内存并落盘。
    pub(crate) fn set_draft(&mut self, session_id: &str, draft: ComposerDraft) {
        self.put_draft(session_id, draft);
        self.save();
    }
}

impl Shell {
    /// 当前选中会话所属的工作区（源 `activeSessionWorkspaceId`）：会话自己的
    /// `workspace_id` 优先，其次工作区 scope / 分组高亮。
    pub(crate) fn composer_workspace_id(&self) -> Option<String> {
        self.selected_session
            .as_deref()
            .and_then(|id| {
                self.data
                    .sessions
                    .iter()
                    .find(|session| session.session_id == id)
            })
            .and_then(|session| session.workspace_id.clone())
            .or_else(|| self.workspace_scope.clone())
            .or_else(|| self.session_menu.active_workspace_id.clone())
    }

    /// 输入框当前内容（文本 + 仍在的 chip），供保存草稿。
    pub(crate) fn composer_draft(&self, cx: &App) -> ComposerDraft {
        let state = self.composer_query.read(cx);
        let text = state.value().to_string();
        let tokens = state
            .tokens()
            .iter()
            .filter_map(|span| {
                let id = span.token().id().to_string();
                let payload = self.composer_refs.get(&id)?.clone();
                let range = span.range();
                let slice = text.get(range.clone())?;
                Some(ComposerDraftToken {
                    id,
                    start: range.start,
                    end: range.end,
                    text: slice.to_string(),
                    label: span.token().label().to_string(),
                    token: payload,
                })
            })
            .collect();
        ComposerDraft { text, tokens }
    }

    /// 把草稿放回输入框（含 chip 与 `composer_refs`）。`set_value` 不发
    /// `InputEvent::Change`，所以恢复别的会话的草稿不会写回当前会话的键。
    pub(crate) fn apply_composer_draft(
        &mut self,
        draft: &ComposerDraft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let draft = sanitize_draft(draft.clone());
        let mut content = InputContent::new(draft.text.clone());
        let mut refs = HashMap::new();
        for token in &draft.tokens {
            let inline = InlineToken::new(token.id.clone(), token.text.clone())
                .with_label(token.label.clone());
            if let Ok(next) = content.clone().with_token(token.start..token.end, inline) {
                content = next;
                refs.insert(token.id.clone(), token.token.clone());
            }
        }
        self.composer_query
            .update(cx, |state, cx| state.set_value(content, window, cx));
        self.composer_refs = refs;
        self.composer_mention = None;
    }

    /// 把输入框当前内容写回选中会话的草稿（空内容删掉该会话的条目）。
    pub(crate) fn save_composer_draft(&mut self, cx: &App) {
        let Some(session_id) = self.selected_session.clone() else {
            return;
        };
        let draft = self.composer_draft(cx);
        self.composer_store.set_draft(&session_id, draft);
    }

    /// 会话 / 工作区切换时恢复草稿与模型（源 `TaskComposer` 的两个 effect）：
    /// 草稿按会话恢复并清掉编辑态与确认模式；模型按 `(session, workspace)`
    /// 恢复，会话自己的选择优先于工作区上次的选择。
    pub(crate) fn sync_composer_for_selection(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let session = self.selected_session.clone();
        let workspace = self.composer_workspace_id();
        if self.composer_draft_session.as_ref() != Some(&session) {
            self.composer_draft_session = Some(session.clone());
            self.composer_editing = None;
            self.composer_pre_edit_draft = None;
            self.composer_permission = None;
            self.composer_error = None;
            let draft = session
                .as_deref()
                .and_then(|id| self.composer_store.drafts.get(id))
                .cloned()
                .unwrap_or_default();
            self.apply_composer_draft(&draft, window, cx);
        }
        if self.composer_model_scope.as_ref() != Some(&(session.clone(), workspace.clone())) {
            self.composer_model_scope = Some((session.clone(), workspace.clone()));
            self.composer_model = self
                .composer_store
                .remembered_model(session.as_deref(), workspace.as_deref());
            self.refresh_context_usage();
        }
    }

    /// 模型下拉选中：写会话与工作区两档记忆，并刷新上下文读数。
    pub(crate) fn remember_composer_model(&mut self, model_id: &str) {
        let session = self.selected_session.clone();
        let workspace = self.composer_workspace_id();
        self.composer_store.remember_model(
            session.as_deref(),
            workspace.as_deref(),
            Some(model_id),
        );
        self.composer_model = Some(model_id.to_string());
        self.refresh_context_usage();
    }
}
