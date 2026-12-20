//! The five global switches behind `GET /api/admin/*`, resolved the way
//! `routes/admin_api.py` resolves them at startup.
//!
//! Two things make this more than "read a row":
//!
//! * **Every answer carries a `source`** — `database`, `default`, or (`permission_mode`
//!   only) `env`. The column is what the panel prints, and it is the only way to tell
//!   "an operator chose this" from "nobody has chosen yet". A row that exists but is
//!   unreadable reports `default`, while a row holding an empty string reports `env`;
//!   getting that backwards is invisible on screen until the wrong value runs a task.
//! * **The stored value is not the value in force.** The step cap is clamped to
//!   1–10000, the AGENTS.md byte cap to 1024–1048576, and a stored model id whose model
//!   was deleted counts as "not configured". A page that printed the row would show a
//!   budget nothing enforces.
//!
//! `memory_config` lives in `memories.rs` because its page shows a library beside it;
//! this module is the rest of the `settings` table.

use rusqlite::{OptionalExtension, params};
use serde::Serialize;
use serde_json::Value;

use crate::{Store, stamp_now, truthy};

/// `agent/agent_loop/config.py::DEFAULT_MAX_STEPS`, the value when no row exists.
pub const DEFAULT_MAX_STEPS: i64 = 9;
/// `commons/schemas/config.py::MAX_STEPS_LIMIT`: the cap exists to reject runaway
/// values, not to model a budget.
pub const MAX_STEPS_LIMIT: i64 = 10_000;
/// `agent/agents_md.py::DEFAULT_MAX_BYTES`.
pub const DEFAULT_AGENTS_MD_MAX_BYTES: i64 = 32 * 1024;
/// `agent/agents_md.py::MIN_MAX_BYTES`.
pub const MIN_AGENTS_MD_MAX_BYTES: i64 = 1024;
/// `agent/agents_md.py::MAX_BYTES_LIMIT`.
pub const MAX_AGENTS_MD_MAX_BYTES: i64 = 1024 * 1024;
/// `dao/base.py::TASK_RETENTION_DEFAULT_DAYS`. Ten decades is "keep everything" in
/// practice, which is why it is the default rather than a rounder number.
pub const DEFAULT_RETENTION_DAYS: i64 = 36_600;
/// `PermissionMode.ASK`, the mode nobody chose.
pub const DEFAULT_PERMISSION_MODE: &str = "ask";

/// The global ReAct step cap, and where it came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MaxStepsConfig {
    pub max_steps: i64,
    pub source: String,
}

/// Whether `AGENTS.md` enters the system prompt, and the per-file byte cap.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AgentsMdConfig {
    pub enabled: bool,
    pub max_bytes: i64,
    pub source: String,
}

/// How the permission broker answers before anyone is asked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PermissionModeConfig {
    pub mode: String,
    pub source: String,
}

/// The model that translates reasoning traces; empty turns the feature off.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TranslationConfig {
    pub model_id: String,
    pub model_name: String,
    pub source: String,
}

/// How long finished tasks keep their detail rows; 0 keeps them all.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RetentionConfig {
    pub retention_days: i64,
    /// Renamed because the response schema calls it `retention_source`, while the
    /// other four panels call theirs `source`.
    #[serde(rename = "retention_source")]
    pub source: String,
}

impl Store {
    /// `_get_setting`: the row's text, or `None` when the key is absent.
    ///
    /// `settings.value` is `TEXT NOT NULL` (`dao/schema.py`), so the `str()` in the
    /// source can never see a `None` here — a NULL column is not a state this schema
    /// allows, and the loader's `str(row["value"])` is a guard, not a branch.
    pub fn setting(&self, key: &str) -> rusqlite::Result<Option<String>> {
        self.conn
            .query_row("SELECT value FROM settings WHERE key = ?", [key], |row| {
                row.get(0)
            })
            .optional()
    }

    /// `_get_json_setting`: the parsed object, or `None` for an absent row, broken
    /// JSON, or a JSON value that is not an object.
    pub fn json_setting(
        &self,
        key: &str,
    ) -> rusqlite::Result<Option<serde_json::Map<String, Value>>> {
        let Some(text) = self.setting(key)? else {
            return Ok(None);
        };
        Ok(serde_json::from_str::<Value>(&text)
            .ok()
            .and_then(|value| match value {
                Value::Object(map) => Some(map),
                _ => None,
            }))
    }

    /// `_load_agent_max_steps_config`.
    pub fn max_steps_config(&self) -> rusqlite::Result<MaxStepsConfig> {
        Ok(
            match self.setting("agent_max_steps")?.as_deref().and_then(py_int) {
                None => MaxStepsConfig {
                    max_steps: DEFAULT_MAX_STEPS,
                    source: "default".to_string(),
                },
                Some(stored) => MaxStepsConfig {
                    max_steps: clamp_max_steps(stored),
                    source: "database".to_string(),
                },
            },
        )
    }

    /// `_load_agents_md_config`.
    ///
    /// One row holds both fields, so the source is one answer for a pair of values
    /// (ADR 0022 D9 in the source repo).
    pub fn agents_md_config(&self) -> rusqlite::Result<AgentsMdConfig> {
        let Some(payload) = self.json_setting("agents_md_config")? else {
            return Ok(AgentsMdConfig {
                enabled: true,
                max_bytes: DEFAULT_AGENTS_MD_MAX_BYTES,
                source: "default".to_string(),
            });
        };
        let enabled = payload.get("enabled").map_or(true, truthy);
        // `_as_int(payload.get("max_bytes")) or 0`, then `stored.max_bytes or
        // DEFAULT` in the loader: 0 means "the key was missing or unreadable", and it
        // becomes the code default rather than a zero-byte cap. Any other number is
        // clamped, which is how a negative value lands on the floor.
        let stored = payload.get("max_bytes").and_then(as_int).unwrap_or(0);
        let max_bytes = if stored == 0 {
            DEFAULT_AGENTS_MD_MAX_BYTES
        } else {
            clamp_agents_md_bytes(stored)
        };
        Ok(AgentsMdConfig {
            enabled,
            max_bytes,
            source: "database".to_string(),
        })
    }

    /// `_load_permission_mode_config`: the stored row wins, the environment is the
    /// fallback, and `ask` wins when neither says anything usable.
    ///
    /// The environment is passed in rather than read here, so a test can pin both
    /// sides without touching the process's own variables.
    pub fn permission_mode_config(
        &self,
        env: Option<&str>,
    ) -> rusqlite::Result<PermissionModeConfig> {
        let env_mode = normalize_mode(env.unwrap_or(DEFAULT_PERMISSION_MODE));
        let stored = self.setting("permission_mode")?;
        Ok(match stored {
            // `get_permission_mode` strips the row and answers `None` for a blank one,
            // which sends the loader to the environment.
            Some(text) if !text.trim().is_empty() => PermissionModeConfig {
                mode: normalize_mode(&text),
                source: "database".to_string(),
            },
            _ => PermissionModeConfig {
                mode: env_mode,
                source: "env".to_string(),
            },
        })
    }

    /// `_load_translation_config`: a stored id whose model is gone counts as
    /// "not configured", so the page never offers a model that cannot be used.
    pub fn translation_config(&self) -> rusqlite::Result<TranslationConfig> {
        let model_id = self
            .setting("translation_model_id")?
            .unwrap_or_default()
            .trim()
            .to_string();
        if model_id.is_empty() {
            return Ok(TranslationConfig {
                model_id: String::new(),
                model_name: String::new(),
                source: "default".to_string(),
            });
        }
        Ok(match self.model_name(&model_id)? {
            Some(name) => TranslationConfig {
                model_id,
                model_name: name,
                source: "database".to_string(),
            },
            None => TranslationConfig {
                model_id: String::new(),
                model_name: String::new(),
                source: "default".to_string(),
            },
        })
    }

    /// `_load_task_retention_config`: the stored row or the code default, with no
    /// environment fallback — retention only has one place to be set.
    ///
    /// The read is not clamped; the write path is (`max(0, days)`), so a negative
    /// number here can only come from a hand-edited database and is reported as it is.
    pub fn retention_config(&self) -> rusqlite::Result<RetentionConfig> {
        Ok(
            match self
                .setting("task_retention_days")?
                .as_deref()
                .and_then(py_int)
            {
                None => RetentionConfig {
                    retention_days: DEFAULT_RETENTION_DAYS,
                    source: "default".to_string(),
                },
                Some(days) => RetentionConfig {
                    retention_days: days,
                    source: "database".to_string(),
                },
            },
        )
    }

    /// `_load_web_search_config`: which backend `web_search` calls.
    pub fn web_search_config(&self, env: &WebEnv<'_>) -> rusqlite::Result<WebBackendConfig> {
        self.web_backend_config(
            WEB_SEARCH_CONFIG_KEY,
            &SEARCH_PROVIDERS,
            DEFAULT_SEARCH_PROVIDER,
            env,
        )
    }

    /// `_load_web_fetch_config`: which backend `web_fetch` calls.
    pub fn web_fetch_config(&self, env: &WebEnv<'_>) -> rusqlite::Result<WebBackendConfig> {
        self.web_backend_config(
            WEB_FETCH_CONFIG_KEY,
            &FETCH_PROVIDERS,
            DEFAULT_FETCH_PROVIDER,
            env,
        )
    }

    /// The two loaders are the same question with a different table.
    ///
    /// The one rule worth naming: a stored row owns **all three** fields. Falling
    /// back per field would let a key in `.env` quietly serve the provider the page
    /// chose, and the page would keep saying `database` while the traffic went
    /// somewhere else.
    fn web_backend_config(
        &self,
        key: &str,
        table: &[ProviderSpec],
        default_provider: &str,
        env: &WebEnv<'_>,
    ) -> rusqlite::Result<WebBackendConfig> {
        // `env_backend()` strips each variable and falls back to the keyless backend
        // *before* the id is canonicalised, so a blank variable is "not set".
        let raw = env.provider.unwrap_or("").trim();
        let raw = if raw.is_empty() {
            default_provider
        } else {
            raw
        };
        // The page only offers canonical ids, so an alias spelled in `.env` must not
        // leave the answer naming a value the form cannot display.
        let env_provider = canonical_provider(raw);
        let env_backend = WebBackendConfig {
            provider: if is_supported(table, &env_provider) {
                env_provider
            } else {
                default_provider.to_string()
            },
            api_key: env.api_key.unwrap_or("").trim().to_string(),
            base_url: env.base_url.unwrap_or("").trim().to_string(),
            source: "env".to_string(),
        };

        let Some(payload) = self.json_setting(key)? else {
            return Ok(env_backend);
        };
        // A row naming a backend this build cannot call degrades to the keyless
        // default instead of failing every call with an unknown-provider error.
        let stored = canonical_provider(&field_text(payload.get("provider")));
        Ok(WebBackendConfig {
            provider: if is_supported(table, &stored) {
                stored
            } else {
                default_provider.to_string()
            },
            api_key: field_text(payload.get("api_key")).trim().to_string(),
            base_url: field_text(payload.get("base_url")).trim().to_string(),
            source: "database".to_string(),
        })
    }

    /// `_set_setting`: one row, inserted or replaced, with the write's own clock.
    ///
    /// `updated_at` moves on every write, including one that stores the same value:
    /// the source's `ON CONFLICT ... DO UPDATE` does not compare, and "when did
    /// somebody last confirm this" is a fact about the operator, not the value.
    fn set_setting(&self, key: &str, value: &str) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT INTO settings (key, value, updated_at) VALUES (?, ?, ?)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
            params![key, value, stamp_now()],
        )?;
        Ok(())
    }

    /// `PUT /api/admin/retention`, minus the request decoding.
    ///
    /// The schema's `ge=0` is the whole rule: the route's `max(0, ...)` can only be
    /// reached by a value the schema would have rejected, so the port checks and then
    /// stores — adding a second clamp here would be a branch nothing can take.
    pub fn set_retention_days(&self, days: i64) -> Result<RetentionConfig, ConfigWriteError> {
        if days < 0 {
            return Err(ConfigWriteError::Invalid(
                "保留天数不能为负数。".to_string(),
            ));
        }
        self.set_setting("task_retention_days", &days.to_string())
            .map_err(|error| ConfigWriteError::Store(error.to_string()))?;
        self.retention_config()
            .map_err(|error| ConfigWriteError::Store(error.to_string()))
    }

    /// `PUT /api/admin/max-steps`, minus the request decoding.
    ///
    /// The bounds are `commons/schemas/config.py`'s 1–10000, reported as the schema
    /// would report them: a rejected request, not a silently clamped value. Clamping
    /// here would make a typo of 50000 look like it worked at 10000.
    pub fn set_max_steps(&self, steps: i64) -> Result<MaxStepsConfig, ConfigWriteError> {
        if !(1..=MAX_STEPS_LIMIT).contains(&steps) {
            return Err(ConfigWriteError::Invalid(format!(
                "最大步数必须在 1–{MAX_STEPS_LIMIT} 之间。"
            )));
        }
        self.set_setting("agent_max_steps", &steps.to_string())
            .map_err(|error| ConfigWriteError::Store(error.to_string()))?;
        self.max_steps_config()
            .map_err(|error| ConfigWriteError::Store(error.to_string()))
    }

    /// `PUT /api/admin/agents-md`: both fields in one row, written together.
    ///
    /// They are one row because the source made them one row (ADR 0022 D9 there): "is
    /// AGENTS.md read" and "how much of one file" then have one source, one timestamp
    /// and one save button. Splitting them here would let a page update the byte cap
    /// while the panel still says the feature is off, with nothing to say which of the
    /// two rows the next task obeys.
    pub fn set_agents_md(
        &self,
        enabled: bool,
        max_bytes: i64,
    ) -> Result<AgentsMdConfig, ConfigWriteError> {
        if !(MIN_AGENTS_MD_MAX_BYTES..=MAX_AGENTS_MD_MAX_BYTES).contains(&max_bytes) {
            return Err(ConfigWriteError::Invalid(format!(
                "单文件字节上限必须在 {MIN_AGENTS_MD_MAX_BYTES}–{MAX_AGENTS_MD_MAX_BYTES} 之间。"
            )));
        }
        // `json.dumps` with its default separators: the spaces after the colon and the
        // comma are part of what lands in the column, and a test comparing the row's
        // text would see the difference.
        let payload = format!(
            "{{\"enabled\": {enabled}, \"max_bytes\": {max_bytes}}}",
            enabled = if enabled { "true" } else { "false" }
        );
        self.set_setting("agents_md_config", &payload)
            .map_err(|error| ConfigWriteError::Store(error.to_string()))?;
        self.agents_md_config()
            .map_err(|error| ConfigWriteError::Store(error.to_string()))
    }

    /// `PUT /api/admin/permission-mode`.
    ///
    /// Matched exactly, the way `PermissionMode(payload.mode)` matches: no trimming,
    /// no case folding, no dash conversion. The read path normalises (`normalize_mode`)
    /// because it has to cope with a hand-edited row; the write path does not, because
    /// an admin API that quietly turns `"ASK"` into `ask` would also turn `yolo` into
    /// something, and the source chose to refuse instead (its comment says so).
    pub fn set_permission_mode(
        &self,
        mode: &str,
    ) -> Result<PermissionModeConfig, ConfigWriteError> {
        if !crate::PERMISSION_MODES.contains(&mode) {
            return Err(ConfigWriteError::Rejected(format!(
                "Unknown permission mode '{mode}'."
            )));
        }
        self.set_setting("permission_mode", mode)
            .map_err(|error| ConfigWriteError::Store(error.to_string()))?;
        // The environment is not consulted: the row was just written, and it wins.
        self.permission_mode_config(None)
            .map_err(|error| ConfigWriteError::Store(error.to_string()))
    }

    /// `PUT /api/admin/translation`.
    ///
    /// An id that names no model is refused rather than stored: the panel would
    /// otherwise say "configured" while every translation failed. An empty id is not
    /// refused — it is how the feature is turned off, and it is written as an empty
    /// value rather than deleted so "turned off" and "never set" stay one row each.
    pub fn set_translation_model(
        &self,
        model_id: &str,
    ) -> Result<TranslationConfig, ConfigWriteError> {
        let model_id = model_id.trim();
        if !model_id.is_empty() {
            match self.model_name(model_id) {
                Ok(Some(_)) => {}
                Ok(None) => {
                    return Err(ConfigWriteError::Rejected(format!(
                        "Model '{model_id}' not found."
                    )));
                }
                Err(error) => return Err(ConfigWriteError::Store(error.to_string())),
            }
        }
        self.set_setting("translation_model_id", model_id)
            .map_err(|error| ConfigWriteError::Store(error.to_string()))?;
        self.translation_config()
            .map_err(|error| ConfigWriteError::Store(error.to_string()))
    }
}

/// Which backend `web_search` calls, and who decided it.
///
/// `api_key` carries the key the loader produced, trimmed; the page masks it rather
/// than printing it (ADR-025).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WebBackendConfig {
    pub provider: String,
    pub api_key: String,
    pub base_url: String,
    pub source: String,
}

/// The three `settings` keys, named here because two loaders and the page share them.
pub const WEB_SEARCH_CONFIG_KEY: &str = "web_search_config";
pub const WEB_FETCH_CONFIG_KEY: &str = "web_fetch_config";

/// `agent/tools/web_search/limits.py::DEFAULT_PROVIDER`.
pub const DEFAULT_SEARCH_PROVIDER: &str = "duckduckgo";
/// `agent/tools/web_fetch/limits.py::DEFAULT_PROVIDER`.
pub const DEFAULT_FETCH_PROVIDER: &str = "builtin";
/// `web_search/providers.py::ALIASES` and `web_fetch/providers.py::ALIASES`: both
/// tables accept the same one alias, and neither stores it.
pub const PROVIDER_ALIASES: [(&str, &str); 1] = [("deepsearch", "deepseek")];

/// One row of a provider table: the id, the option text, the endpoint, and whether a
/// call needs a key.
///
/// This is a *configuration* table, not the tool: nothing here searches the web. It
/// lives beside the loaders because the loader's allow-list and the page's dropdown
/// have to be the same list — in the source they are one dict in
/// `agent/tools/web_*/providers.py`, and two copies of five strings would drift.
pub struct ProviderSpec {
    pub name: &'static str,
    /// The option text from `WebSearchManager.jsx` / `WebFetchManager.jsx`.
    pub label: &'static str,
    pub endpoint: &'static str,
    pub needs_key: bool,
}

/// `search_providers.PROVIDERS`, in the dropdown's order.
pub const SEARCH_PROVIDERS: [ProviderSpec; 5] = [
    ProviderSpec {
        name: "duckduckgo",
        label: "DuckDuckGo（无需密钥）",
        endpoint: "https://html.duckduckgo.com/html/",
        needs_key: false,
    },
    ProviderSpec {
        name: "deepseek",
        label: "DeepSeek Search",
        endpoint: "https://api.deepseek.com/v1/tools/search",
        needs_key: true,
    },
    ProviderSpec {
        name: "tavily",
        label: "Tavily",
        endpoint: "https://api.tavily.com/search",
        needs_key: true,
    },
    ProviderSpec {
        name: "serper",
        label: "Serper（Google）",
        endpoint: "https://google.serper.dev/search",
        needs_key: true,
    },
    ProviderSpec {
        name: "bing",
        label: "Bing Web Search",
        endpoint: "https://api.bing.microsoft.com/v7.0/search",
        needs_key: true,
    },
];

/// `fetch_providers.PROVIDERS`, in the dropdown's order. The local fetcher has no
/// endpoint of its own, which is why its row is empty rather than missing.
pub const FETCH_PROVIDERS: [ProviderSpec; 2] = [
    ProviderSpec {
        name: "builtin",
        label: "内置（本地 HTTP + Markdown）",
        endpoint: "",
        needs_key: false,
    },
    ProviderSpec {
        name: "deepseek",
        label: "DeepSeek Fetch",
        endpoint: "https://api.deepseek.com/v1/tools/fetch",
        needs_key: true,
    },
];

/// The six variables the two loaders read, handed in rather than read from the
/// process, so a test can pin both sides of the fallback.
#[derive(Debug, Clone, Copy, Default)]
pub struct WebEnv<'a> {
    pub provider: Option<&'a str>,
    pub api_key: Option<&'a str>,
    pub base_url: Option<&'a str>,
}

/// The provider row to show for `name`, or `None` when the id is not in the table.
pub fn provider_spec<'a>(table: &'a [ProviderSpec], name: &str) -> Option<&'a ProviderSpec> {
    table.iter().find(|spec| spec.name == name)
}

/// `canonical_name`: strip, lower-case, then map the one accepted alias.
pub fn canonical_provider(name: &str) -> String {
    let text = name.trim().to_lowercase();
    for (alias, canonical) in PROVIDER_ALIASES {
        if text == alias {
            return canonical.to_string();
        }
    }
    text
}

fn is_supported(table: &[ProviderSpec], name: &str) -> bool {
    provider_spec(table, name).is_some()
}

/// `str(value or "")` for one field of a stored backend row.
///
/// Python's `or` is truthiness, not `None`-ness: `false`, `0`, `""`, `[]` and `{}` all
/// become the empty string, while `123` becomes `"123"`. A port that only handled
/// null would print `0` as a key. The one shape not reproduced exactly is a non-empty
/// list or object, which Python renders as `[1, 2]` and serde as `[1,2]` — reachable
/// only in a hand-edited row, and it can never survive as a provider id anyway.
fn field_text(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::Bool(false)) => String::new(),
        Some(Value::Number(number)) if number.as_f64() == Some(0.0) => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(items)) if items.is_empty() => String::new(),
        Some(Value::Object(map)) if map.is_empty() => String::new(),
        Some(other) => other.to_string(),
    }
}

/// Why a global setting was not written, in the shape the source answered with.
///
/// The source can refuse a write in three places, and the page shows them differently:
/// the request schema (422) before the route runs, the route itself (400) with a
/// sentence written for a reader, and SQLite (500) with whatever it had to say. Only
/// the middle one is worth copying verbatim — the other two are the framework talking.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigWriteError {
    /// `commons/schemas/config.py`'s bounds: the route never sees the value.
    Invalid(String),
    /// `routes/admin_api.py` refusing a well-typed but meaningless value.
    Rejected(String),
    /// The database did not take the write.
    Store(String),
}

impl ConfigWriteError {
    /// The HTTP status the source's answer carries, so a test can compare statuses
    /// rather than guess which layer said no.
    pub fn status(&self) -> u16 {
        match self {
            ConfigWriteError::Invalid(_) => 422,
            ConfigWriteError::Rejected(_) => 400,
            ConfigWriteError::Store(_) => 500,
        }
    }

    /// The sentence to put on the page.
    pub fn detail(&self) -> &str {
        match self {
            ConfigWriteError::Invalid(text)
            | ConfigWriteError::Rejected(text)
            | ConfigWriteError::Store(text) => text,
        }
    }
}

impl std::fmt::Display for ConfigWriteError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.detail())
    }
}

impl std::error::Error for ConfigWriteError {}

/// Decode what an entry field holds into the integer the route expects.
///
/// The source has no such function: its page sends a JSON number, the browser's
/// `type="number"` input having already done the decoding, and pydantic does the rest.
/// A desktop entry field is a string, so the same job has to happen somewhere, and it
/// belongs next to the bounds it feeds rather than in the page — otherwise the page
/// could pass 0 to `set_retention_days` and get a floor error for a typo.
///
/// The rules are pydantic's for a string: surrounding whitespace is ignored, a leading
/// `+` or `-` is part of the number, and a decimal point or an underscore is not —
/// `"1_000"` is not a thousand here, because it is not one in the source either.
pub fn parse_int_input(text: &str) -> Result<i64, ConfigWriteError> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(ConfigWriteError::Invalid("请输入一个整数。".to_string()));
    }
    trimmed
        .parse::<i64>()
        .map_err(|_| ConfigWriteError::Invalid(format!("「{trimmed}」不是整数。")))
}

/// `_clamp_max_steps`.
pub fn clamp_max_steps(value: i64) -> i64 {
    value.max(1).min(MAX_STEPS_LIMIT)
}

/// `_clamp_agents_md_bytes`.
pub fn clamp_agents_md_bytes(value: i64) -> i64 {
    value
        .max(MIN_AGENTS_MD_MAX_BYTES)
        .min(MAX_AGENTS_MD_MAX_BYTES)
}

/// `normalize_mode`: trim, lower-case, turn dashes into underscores, then accept only
/// the three known modes. Anything else is `ask`, which is the safe answer.
pub fn normalize_mode(value: &str) -> String {
    let text = value.trim().to_lowercase().replace('-', "_");
    match text.as_str() {
        "ask" | "auto_approve" | "deny_all" => text,
        _ => DEFAULT_PERMISSION_MODE.to_string(),
    }
}

/// `int(text)` for the shapes a settings row can hold.///
/// Python's `int()` accepts surrounding whitespace, a leading `+`, and single
/// underscores between digits — so `" 1_000 "` is a thousand and `_1` is not a
/// number. A port that used `str::parse` would call the first one unreadable and fall
/// back to the default, which is a different page than the source shows.
fn py_int(text: &str) -> Option<i64> {
    let trimmed = text.trim_matches(char::is_whitespace);
    let chars: Vec<char> = trimmed.chars().collect();
    for (index, ch) in chars.iter().enumerate() {
        if *ch != '_' {
            continue;
        }
        let before = index > 0 && chars[index - 1].is_ascii_digit();
        let after = index + 1 < chars.len() && chars[index + 1].is_ascii_digit();
        if !(before && after) {
            return None;
        }
    }
    let cleaned: String = chars.iter().filter(|ch| **ch != '_').collect();
    cleaned.parse::<i64>().ok()
}

/// `_as_int(value)` for a parsed JSON value.
///
/// `int()` accepts booleans (`int(True)` is 1), truncates floats toward zero, and
/// parses strings — but raises on a list or an object, which is why those fall out as
/// `None` and become the default.
fn as_int(value: &Value) -> Option<i64> {
    match value {
        Value::Bool(flag) => Some(i64::from(*flag)),
        Value::Number(number) => number
            .as_i64()
            .or_else(|| number.as_f64().map(|float| float.trunc() as i64)),
        Value::String(text) => py_int(text),
        _ => None,
    }
}

/// `py_int` as the test module sees it: the parsing rules are pinned directly, so a
/// regression names the rule instead of the panel that happened to notice.
#[cfg(test)]
pub(crate) fn py_int_for_test(text: &str) -> Option<i64> {
    py_int(text)
}
