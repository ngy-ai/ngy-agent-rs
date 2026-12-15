//! What a keyword means: one predicate, and the two scopes the memory and
//! skill pages filter by.
//!
//! `keyword_matches` is the source's `matchesKeyword`: trim, lowercase,
//! substring, empty needle matches everything. Every page's search defaults to
//! it, so the odd cases (a `.` or `(` typed into the box) have one answer.

pub(crate) mod managers;
pub(crate) mod permissions;

pub(crate) use managers::*;
pub(crate) use permissions::*;

use crate::*;

/// Which fields the memory search box looks at, one entry per option in the source
/// panel's scope dropdown (`MemoryManager.jsx::SEARCH_SCOPE_FIELDS`).
///
/// `All` is the other four together, in the source's order. The order does not
/// change an answer — `some` stops at the first hit — but it is the order the
/// fixture records, so keeping it makes the comparison readable.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum MemoryScope {
    All,
    Name,
    Kind,
    Description,
    Body,
}

impl MemoryScope {
    /// The five options in dropdown order. Labels live beside this because the
    /// fixture pins the ids: renaming a label must not move a case.
    pub(crate) const OPTIONS: [(MemoryScope, &'static str); 5] = [
        (MemoryScope::All, "全部"),
        (MemoryScope::Name, "名称"),
        (MemoryScope::Kind, "类型"),
        (MemoryScope::Description, "描述"),
        (MemoryScope::Body, "正文"),
    ];

    /// 下拉里的那一行。`OPTIONS` 里的标签是源里的中文，测试按它对照 fixture；
    /// 画面要的是当前语言的，所以另开一个按 id 查表的入口。
    pub(crate) fn label(self, lang: Lang) -> &'static str {
        tr(
            lang,
            match self {
                MemoryScope::All => "memorySearchScopeAll",
                MemoryScope::Name => "memorySearchScopeName",
                MemoryScope::Kind => "memorySearchScopeType",
                MemoryScope::Description => "memorySearchScopeDescription",
                MemoryScope::Body => "memorySearchScopeBody",
            },
        )
    }

    /// Used by the fixture test, which keys cases by the source's scope id. The page
    /// never parses an id — it iterates `OPTIONS` and the dropdown names each row by
    /// `label` — so both this and `id` are test-only on purpose (ADR-081).
    #[cfg(test)]
    pub(crate) fn id(self) -> &'static str {
        match self {
            MemoryScope::All => "all",
            MemoryScope::Name => "name",
            MemoryScope::Kind => "type",
            MemoryScope::Description => "description",
            MemoryScope::Body => "body",
        }
    }

    #[cfg(test)]
    pub(crate) fn from_id(id: &str) -> Self {
        Self::OPTIONS
            .iter()
            .find(|(scope, _)| scope.id() == id)
            .map(|(scope, _)| *scope)
            .unwrap_or(MemoryScope::All)
    }

    /// The columns this scope reads, by the source's names. `fields` is defined in
    /// terms of this list, so the names cannot drift away from what is searched —
    /// and the fixture, which records the same names, is what compares them.
    pub(crate) fn field_names(self) -> &'static [&'static str] {
        match self {
            MemoryScope::All => &["name", "type", "description", "body"],
            MemoryScope::Name => &["name"],
            MemoryScope::Kind => &["type"],
            MemoryScope::Description => &["description"],
            MemoryScope::Body => &["body"],
        }
    }

    /// The fields this scope reads, borrowed so a match does not clone the library.
    pub(crate) fn fields<'a>(self, memory: &'a Memory) -> Vec<&'a str> {
        self.field_names()
            .iter()
            .map(|field| match *field {
                "name" => memory.name.as_str(),
                "type" => memory.kind.as_str(),
                "description" => memory.description.as_str(),
                _ => memory.body.as_str(),
            })
            .collect()
    }
}

/// `matchesKeyword` from `components/admin/shared.jsx`, which is what every source
/// panel filters with: trim, lower-case, substring, any field.
///
/// It is a filter over the list already in hand, not a query — no word boundaries,
/// no regular expressions, and an empty needle after trimming matches everything
/// (a space is not a search). Rust's `to_lowercase` and JavaScript's
/// `toLowerCase` agree on the full Unicode range these libraries hold; the fixtures
/// are what keeps that claim honest, one per page that searches.
pub(crate) fn keyword_matches(keyword: &str, fields: &[&str]) -> bool {
    let needle = keyword.trim().to_lowercase();
    if needle.is_empty() {
        return true;
    }
    fields
        .iter()
        .any(|value| value.to_lowercase().contains(&needle))
}

/// The memory page's five scopes, over the four columns they read.
pub(crate) fn memory_matches(keyword: &str, scope: MemoryScope, memory: &Memory) -> bool {
    keyword_matches(keyword, &scope.fields(memory))
}

/// The skills page's four scopes, from `SkillManager.jsx::SEARCH_SCOPE_FIELDS`.
///
/// `All` lists five fields and `Path` only `path`, which makes the `root` entry in
/// `All` unreachable: a scan always spells a skill's path as its root plus the
/// folder, so anything that matches the root already matched the path. It stays
/// recorded anyway — the fixture compares the field lists, and a scope that silently
/// dropped a field would be a different filter the day the scanner changes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum SkillScope {
    All,
    Name,
    Description,
    Path,
}

impl SkillScope {
    pub(crate) const OPTIONS: [(SkillScope, &'static str); 4] = [
        (SkillScope::All, "全部"),
        (SkillScope::Name, "名称"),
        (SkillScope::Description, "描述"),
        (SkillScope::Path, "路径"),
    ];

    /// 同 `MemoryScope::label`：`OPTIONS` 留给 fixture 对照，画面走这里。
    pub(crate) fn label(self, lang: Lang) -> &'static str {
        tr(
            lang,
            match self {
                SkillScope::All => "skillSearchScopeAll",
                SkillScope::Name => "skillSearchScopeName",
                SkillScope::Description => "skillSearchScopeDescription",
                SkillScope::Path => "skillSearchScopePath",
            },
        )
    }

    /// 画面上的范围改下拉后不再用 id 拼控件 id（ADR-104），只剩 fixture 对照按它定位。
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn id(self) -> &'static str {
        match self {
            SkillScope::All => "all",
            SkillScope::Name => "name",
            SkillScope::Description => "description",
            SkillScope::Path => "path",
        }
    }

    /// Used by the fixture test, which keys cases by the source's scope id. The page
    /// never parses an id — it iterates `OPTIONS` — so this is test-only on purpose.
    #[cfg(test)]
    pub(crate) fn from_id(id: &str) -> Self {
        Self::OPTIONS
            .iter()
            .find(|(scope, _)| scope.id() == id)
            .map(|(scope, _)| *scope)
            .unwrap_or(SkillScope::All)
    }

    /// The columns this scope reads, by the source's names, in the source's order.
    pub(crate) fn field_names(self) -> &'static [&'static str] {
        match self {
            SkillScope::All => &["display_name", "name", "description", "path", "root"],
            SkillScope::Name => &["display_name", "name"],
            SkillScope::Description => &["description"],
            SkillScope::Path => &["path"],
        }
    }

    pub(crate) fn fields<'a>(self, skill: &'a Skill) -> Vec<&'a str> {
        self.field_names()
            .iter()
            .map(|field| match *field {
                "display_name" => skill.display_name.as_str(),
                "name" => skill.name.as_str(),
                "description" => skill.description.as_str(),
                "path" => skill.path.as_str(),
                _ => skill.root.as_str(),
            })
            .collect()
    }
}

pub(crate) fn skill_matches(keyword: &str, scope: SkillScope, skill: &Skill) -> bool {
    keyword_matches(keyword, &scope.fields(skill))
}

/// `filteredTasks` from `App.jsx`: the five columns the task list searches are
/// joined with one space, lower-cased, and matched as a substring. `null` model
/// names contribute nothing, so a task without a model is still found by its id,
/// provider, status or query.
pub(crate) fn task_matches(keyword: &str, task: &Task) -> bool {
    let fields: Vec<String> = vec![
        task.task_id.clone(),
        task.provider.clone(),
        task.status.clone(),
        task.query.clone(),
        task.model_name.clone().unwrap_or_default(),
    ];
    let joined = fields.join(" ");
    keyword_matches(keyword, &[joined.as_str()])
}

pub(crate) fn memory_type_label(kind: &str, lang: Lang) -> &'static str {
    tr(
        lang,
        match kind {
            "feedback" => "memoryTypeFeedback",
            "project" => "memoryTypeProject",
            "reference" => "memoryTypeReference",
            _ => "memoryTypeUser",
        },
    )
}
