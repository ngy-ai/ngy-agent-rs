//! Translating a task's reasoning traces into the console's language, from
//! `agent/runtime/reasoning_translate.py`.
//!
//! The translation model is one global setting. While it is unset nothing is
//! translated; a trace is translated once per language and then stored, so the
//! automatic pass after a task finishes and the log's manual action cost one call
//! per trace in total. The endpoint's RPM budget is shared with the task loop: a
//! pass stops before queueing minutes of waits and reports the rest as deferred.

use std::collections::HashMap;
use std::fmt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use dao_rs::{Model, Provider, Store};
use serde_json::{Map, Value, json};

use crate::jsonutil::truthy;
use crate::provider::{
    ChatProvider, LlmFailure, ProviderConfig, RequestOptions, build_provider_config,
    build_provider_for, resolve_provider_protocol,
};

/// The languages the console ships; mirrors `LOCALES` in `web-admin/src/i18n.js`.
pub const LOCALE_LANGUAGES: [(&str, &str); 6] = [
    ("en", "English"),
    ("zh-CN", "Simplified Chinese"),
    ("zh-TW", "Traditional Chinese"),
    ("fr", "French"),
    ("de", "German"),
    ("ru", "Russian"),
];

/// One request per chunk; chunks are joined back in order.
pub const MAX_CHUNK_CHARS: usize = 3000;

pub const TRANSLATE_PROMPT: &str = "You translate the private reasoning trace of an AI agent. Translate the user's text into {language}. Keep code, file paths, tool names, Markdown and line breaks exactly as they are. Reply with the translation only - no preamble, no notes.";

/// How long a finished record stays readable, in seconds.
pub const JOB_TTL_SECONDS: f64 = 3600.0;

pub const NOT_CONFIGURED_MESSAGE: &str =
    "No translation model is configured; choose one in the global settings.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TranslationErrorKind {
    NotConfigured,
    UnsupportedLocale,
    Store,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranslationError {
    pub kind: TranslationErrorKind,
    pub message: String,
}

impl TranslationError {
    pub fn not_configured() -> Self {
        Self {
            kind: TranslationErrorKind::NotConfigured,
            message: NOT_CONFIGURED_MESSAGE.to_string(),
        }
    }

    pub fn unsupported_locale(locale: &str) -> Self {
        Self {
            kind: TranslationErrorKind::UnsupportedLocale,
            message: format!("Unsupported locale '{locale}'."),
        }
    }

    fn store(error: impl fmt::Display) -> Self {
        Self {
            kind: TranslationErrorKind::Store,
            message: error.to_string(),
        }
    }
}

impl fmt::Display for TranslationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for TranslationError {}

pub fn is_supported_locale(locale: &str) -> bool {
    language_for(locale).is_some()
}

pub fn language_for(locale: &str) -> Option<&'static str> {
    LOCALE_LANGUAGES
        .iter()
        .find(|(code, _)| *code == locale)
        .map(|(_, language)| *language)
}

/// The configured translation model with its endpoint, or `None` when unusable.
/// Usable covers both "nothing configured" and "the model was deleted".
#[derive(Clone)]
pub struct TranslationModel {
    pub model_id: String,
    pub model: Model,
    pub provider: Option<Provider>,
    pub provider_protocol: String,
    pub provider_config: ProviderConfig,
}

pub fn translation_model(store: &Store) -> Option<TranslationModel> {
    let config = store.translation_config().ok()?;
    let model_id = config.model_id.trim().to_string();
    if model_id.is_empty() {
        return None;
    }
    let model = store.get_model(&model_id).ok().flatten()?;
    let provider_id = model.provider_id.trim().to_string();
    let provider = if provider_id.is_empty() {
        None
    } else {
        store.get_provider(&provider_id).ok().flatten()
    };
    let api_key = if provider.is_some() {
        store
            .provider_api_key(&provider_id)
            .ok()
            .flatten()
            .unwrap_or_default()
    } else {
        String::new()
    };
    let provider_protocol = resolve_provider_protocol(Some(&model), provider.as_ref());
    let provider_config = build_provider_config(&model, provider.as_ref(), &api_key);
    Some(TranslationModel {
        model_id,
        model,
        provider,
        provider_protocol,
        provider_config,
    })
}

fn reasoning_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        other if truthy(other) => pycompat::str_of(other),
        _ => String::new(),
    }
}

/// `(event_id, text)` for every response event of the task that has a trace.
pub fn reasoning_traces(store: &Store, task_id: &str) -> Vec<(String, String)> {
    let mut traces = Vec::new();
    let Ok(events) = store.list_event_payloads(task_id) else {
        return traces;
    };
    for event in events {
        if event.category != "llm_response" {
            continue;
        }
        let Ok(data) = serde_json::from_str::<Value>(&event.data) else {
            continue;
        };
        let Some(raw) = data.as_object().and_then(|object| object.get("reasoning")) else {
            continue;
        };
        let collapsed = reasoning_text(raw).trim().to_string();
        if !collapsed.is_empty() {
            traces.push((event.event_id, collapsed));
        }
    }
    traces
}

/// Split one trace into request-sized pieces, preferring paragraph boundaries.
pub fn split_reasoning(text: &str, max_chars: usize) -> Vec<String> {
    let limit = max_chars.max(1);
    let mut chunks = Vec::new();
    let mut current = String::new();
    for paragraph in text.split("\n\n") {
        let candidate = if current.is_empty() {
            paragraph.to_string()
        } else {
            format!("{current}\n\n{paragraph}")
        };
        if candidate.chars().count() <= limit {
            current = candidate;
            continue;
        }
        if !current.is_empty() {
            chunks.push(std::mem::take(&mut current));
        }
        let mut rest = paragraph;
        while rest.chars().count() > limit {
            let cut: String = rest.chars().take(limit).collect();
            let cut_bytes = cut.len();
            chunks.push(cut);
            rest = &rest[cut_bytes..];
        }
        current = rest.to_string();
    }
    if !current.is_empty() {
        chunks.push(current);
    }
    chunks
}

fn message_content(message: &Value) -> String {
    match message.get("content") {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(other) if truthy(other) => pycompat::str_of(other),
        Some(_) => String::new(),
    }
}

/// Translate prepared chunks through `provider`, one request per chunk.
pub fn translate_chunks(
    chunks: &[String],
    language: &str,
    provider: &dyn ChatProvider,
) -> Result<String, LlmFailure> {
    let system = TRANSLATE_PROMPT.replace("{language}", language);
    let options = RequestOptions {
        tool_choice: String::new(),
        max_tokens: None,
        thinking_mode: false,
    };
    let mut parts = Vec::new();
    for chunk in chunks {
        let messages = vec![
            json!({"role": "system", "content": system}),
            json!({"role": "user", "content": chunk}),
        ];
        let payload = provider.build_request_payload(&messages, None, &options);
        let turn = provider.chat_completion(&payload)?;
        let translated = message_content(&turn.message).trim().to_string();
        if !translated.is_empty() {
            parts.push(translated);
        }
    }
    Ok(parts.join("\n\n"))
}

/// Translate one trace through `provider`, one request per chunk.
pub fn translate_reasoning_text(
    text: &str,
    language: &str,
    provider: &dyn ChatProvider,
) -> Result<String, LlmFailure> {
    translate_chunks(&split_reasoning(text, MAX_CHUNK_CHARS), language, provider)
}

fn spend(budget: Option<i64>, requests: usize) -> Option<i64> {
    budget.map(|value| (value - requests.max(1) as i64).max(0))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranslateResult {
    pub locale: String,
    pub model_id: String,
    pub items: Map<String, Value>,
    pub translated: usize,
    pub skipped: usize,
    pub failed: usize,
    pub deferred: usize,
    pub errors: Vec<String>,
}

/// Translate the task's traces that have no stored copy for `locale` yet.
pub fn translate_missing_reasoning(
    store: &Store,
    task_id: &str,
    locale: &str,
    force: bool,
) -> Result<TranslateResult, TranslationError> {
    let entry = translation_model(store).ok_or_else(TranslationError::not_configured)?;
    let language = match language_for(locale) {
        Some(language) => language,
        None => return Err(TranslationError::unsupported_locale(locale)),
    };
    let base_url = entry.provider_config.base_url.clone().unwrap_or_default();
    let budget = crate::rate_limit::provider_throttle()
        .available_requests(&entry.provider_protocol, &base_url);
    let mut build = |protocol: &str, config: ProviderConfig| build_provider_for(protocol, config);
    translate_with_model(
        store, task_id, locale, force, &entry, language, budget, &mut build,
    )
}

/// Same pass with the endpoint budget and provider construction supplied by the
/// caller; the tests replay the source's scripted-provider cases through it.
pub fn translate_missing_reasoning_with(
    store: &Store,
    task_id: &str,
    locale: &str,
    force: bool,
    budget: Option<i64>,
    build: &mut dyn FnMut(&str, ProviderConfig) -> Result<Arc<dyn ChatProvider>, LlmFailure>,
) -> Result<TranslateResult, TranslationError> {
    let entry = translation_model(store).ok_or_else(TranslationError::not_configured)?;
    let language = match language_for(locale) {
        Some(language) => language,
        None => return Err(TranslationError::unsupported_locale(locale)),
    };
    translate_with_model(
        store, task_id, locale, force, &entry, language, budget, build,
    )
}

#[allow(clippy::too_many_arguments)]
fn translate_with_model(
    store: &Store,
    task_id: &str,
    locale: &str,
    force: bool,
    entry: &TranslationModel,
    language: &str,
    mut budget: Option<i64>,
    build: &mut dyn FnMut(&str, ProviderConfig) -> Result<Arc<dyn ChatProvider>, LlmFailure>,
) -> Result<TranslateResult, TranslationError> {
    let stored: HashMap<String, String> = store
        .list_reasoning_translations(task_id, locale)
        .map_err(TranslationError::store)?
        .into_iter()
        .map(|item| (item.event_id, item.text))
        .collect();
    let provider_protocol = entry.provider_protocol.clone();
    let provider_config = entry.provider_config.clone();
    let mut provider: Option<Arc<dyn ChatProvider>> = None;
    let mut items = Map::new();
    let mut errors = Vec::new();
    let mut translated = 0;
    let mut skipped = 0;
    let mut failed = 0;
    let mut deferred = 0;

    let traces = reasoning_traces(store, task_id);
    for (index, (event_id, text)) in traces.iter().enumerate() {
        if !force && let Some(existing) = stored.get(event_id) {
            items.insert(event_id.clone(), json!(existing));
            skipped += 1;
            continue;
        }
        if budget.is_some_and(|available| available <= 0) {
            deferred = traces.len() - index;
            break;
        }
        let chunks = split_reasoning(text, MAX_CHUNK_CHARS);
        let attempt = match provider.clone() {
            Some(ready) => translate_chunks(&chunks, language, ready.as_ref()),
            None => match build(&provider_protocol, provider_config.clone()) {
                Ok(built) => {
                    let outcome = translate_chunks(&chunks, language, built.as_ref());
                    provider = Some(built);
                    outcome
                }
                Err(failure) => Err(failure),
            },
        };
        let translation = match attempt {
            Ok(text) => text,
            Err(failure) if failure.error_type == "RpmLimitError" => {
                deferred = traces.len() - index;
                errors.push(failure.message);
                break;
            }
            Err(failure) => {
                budget = spend(budget, chunks.len());
                failed += 1;
                errors.push(format!(
                    "{event_id}: {}: {}",
                    failure.error_type, failure.message
                ));
                continue;
            }
        };
        budget = spend(budget, chunks.len());
        if translation.is_empty() {
            failed += 1;
            errors.push(format!("{event_id}: empty translation"));
            continue;
        }
        store
            .save_reasoning_translation(event_id, locale, &translation, &entry.model_id)
            .map_err(TranslationError::store)?;
        items.insert(event_id.clone(), json!(translation));
        translated += 1;
    }

    Ok(TranslateResult {
        locale: locale.to_string(),
        model_id: entry.model_id.clone(),
        items,
        translated,
        skipped,
        failed,
        deferred,
        errors,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranslationStatus {
    pub running: bool,
    pub translated: usize,
    pub skipped: usize,
    pub failed: usize,
    pub deferred: usize,
}

impl Default for TranslationStatus {
    fn default() -> Self {
        Self {
            running: false,
            translated: 0,
            skipped: 0,
            failed: 0,
            deferred: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranslationStart {
    pub model_id: String,
    pub started: bool,
    pub running: bool,
    pub translated: usize,
    pub skipped: usize,
    pub failed: usize,
    pub deferred: usize,
}

#[derive(Debug, Clone)]
struct Job {
    running: bool,
    finished_at: Option<Instant>,
    translated: usize,
    skipped: usize,
    failed: usize,
    deferred: usize,
}

impl Job {
    fn snapshot(&self, running: bool) -> TranslationStatus {
        TranslationStatus {
            running,
            translated: self.translated,
            skipped: self.skipped,
            failed: self.failed,
            deferred: self.deferred,
        }
    }
}

/// At most one pass per `(task, locale)`, and how the last one went.
pub struct TranslationJobs {
    ttl_seconds: f64,
    jobs: Arc<Mutex<HashMap<(String, String), Job>>>,
}

impl TranslationJobs {
    pub fn new(ttl_seconds: f64) -> Self {
        Self {
            ttl_seconds,
            jobs: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn status(&self, task_id: &str, locale: &str) -> TranslationStatus {
        let jobs = self.jobs.lock().unwrap_or_else(|error| error.into_inner());
        match jobs.get(&(task_id.to_string(), locale.to_string())) {
            Some(job) => job.snapshot(job.running),
            None => TranslationStatus::default(),
        }
    }

    /// Claim the pass and run `worker` on its own thread; `started` is false when
    /// it joined a pass already in flight.
    pub fn start<F>(
        &self,
        task_id: &str,
        locale: &str,
        model_id: &str,
        force: bool,
        worker: F,
    ) -> TranslationStart
    where
        F: FnOnce(bool) -> Result<TranslateResult, TranslationError> + Send + 'static,
    {
        let key = (task_id.to_string(), locale.to_string());
        {
            let mut jobs = self.jobs.lock().unwrap_or_else(|error| error.into_inner());
            self.prune(&mut jobs, Instant::now());
            if let Some(job) = jobs.get(&key)
                && job.running
            {
                let snapshot = job.snapshot(true);
                return TranslationStart {
                    model_id: model_id.to_string(),
                    started: false,
                    running: snapshot.running,
                    translated: snapshot.translated,
                    skipped: snapshot.skipped,
                    failed: snapshot.failed,
                    deferred: snapshot.deferred,
                };
            }
            jobs.insert(
                key.clone(),
                Job {
                    running: true,
                    finished_at: None,
                    translated: 0,
                    skipped: 0,
                    failed: 0,
                    deferred: 0,
                },
            );
        }

        let thread_key = key.clone();
        let shared = self.jobs.clone();
        let thread_task = task_id.to_string();
        let thread_locale = locale.to_string();
        std::thread::Builder::new()
            .name(format!("reasoning-translate-{thread_task}"))
            .spawn(move || {
                let counts = match worker(force) {
                    Ok(result) => (
                        result.translated,
                        result.skipped,
                        result.failed,
                        result.deferred,
                    ),
                    Err(error) => {
                        eprintln!(
                            "[Reasoning translation] {thread_task}/{thread_locale} failed: {}",
                            error.message,
                        );
                        (0, 0, 0, 0)
                    }
                };
                let mut jobs = shared.lock().unwrap_or_else(|error| error.into_inner());
                if let Some(job) = jobs.get_mut(&thread_key) {
                    job.translated = counts.0;
                    job.skipped = counts.1;
                    job.failed = counts.2;
                    job.deferred = counts.3;
                    job.running = false;
                    job.finished_at = Some(Instant::now());
                }
            })
            .ok();

        TranslationStart {
            model_id: model_id.to_string(),
            started: true,
            running: true,
            translated: 0,
            skipped: 0,
            failed: 0,
            deferred: 0,
        }
    }

    fn prune(&self, jobs: &mut HashMap<(String, String), Job>, now: Instant) {
        let ttl = self.ttl_seconds;
        jobs.retain(|_, job| {
            if job.running {
                return true;
            }
            match job.finished_at {
                Some(finished) => now.duration_since(finished).as_secs_f64() <= ttl,
                None => true,
            }
        });
    }
}

static GLOBAL_JOBS: OnceLock<TranslationJobs> = OnceLock::new();

pub fn translation_jobs() -> &'static TranslationJobs {
    GLOBAL_JOBS.get_or_init(|| TranslationJobs::new(JOB_TTL_SECONDS))
}

pub fn translation_status(task_id: &str, locale: &str) -> TranslationStatus {
    translation_jobs().status(task_id, locale)
}

/// Start a pass on a worker thread; opens its own connection to `database`.
pub fn start_reasoning_translation(
    store: &Store,
    database: PathBuf,
    task_id: &str,
    locale: &str,
    force: bool,
) -> Result<TranslationStart, TranslationError> {
    let entry = translation_model(store).ok_or_else(TranslationError::not_configured)?;
    if !is_supported_locale(locale) {
        return Err(TranslationError::unsupported_locale(locale));
    }
    let model_id = entry.model_id.clone();
    let key_task = task_id.to_string();
    let key_locale = locale.to_string();
    let started = translation_jobs().start(task_id, locale, &model_id, force, move |force| {
        let store = Store::open(&database).map_err(TranslationError::store)?;
        translate_missing_reasoning(&store, &key_task, &key_locale, force)
    });
    Ok(started)
}

/// A snapshot of the stored translations keyed by event id (insertion order of
/// the result map is the trace order, matching the source dict).
pub fn stored_items(store: &Store, task_id: &str, locale: &str) -> Map<String, Value> {
    let mut items = Map::new();
    let Ok(rows) = store.list_reasoning_translations(task_id, locale) else {
        return items;
    };
    for row in rows {
        items.insert(row.event_id, json!(row.text));
    }
    items
}

/// Convert a result to the JSON-shaped response payload.
pub fn result_payload(result: &TranslateResult) -> Value {
    let mut object = Map::new();
    object.insert("locale".to_string(), json!(result.locale));
    object.insert("model_id".to_string(), json!(result.model_id));
    object.insert("items".to_string(), Value::Object(result.items.clone()));
    object.insert("translated".to_string(), json!(result.translated));
    object.insert("skipped".to_string(), json!(result.skipped));
    object.insert("failed".to_string(), json!(result.failed));
    object.insert("deferred".to_string(), json!(result.deferred));
    object.insert("errors".to_string(), json!(result.errors));
    Value::Object(object)
}
