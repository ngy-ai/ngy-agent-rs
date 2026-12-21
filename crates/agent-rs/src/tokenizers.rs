//! Tokenizer backends used to bound tool output, from `agent/tools/tokenizers.py`.
//!
//! Backend selection matches the source: DeepSeek models use the HuggingFace
//! tokenizer cached under `data/ds-tokenizer` (or `DEEPSEEK_TOKENIZER_PATH`);
//! other models use `tiktoken` (model mapping, `o200k_base` fallback) with the
//! foreign-model penalty; when no tokenizer can be loaded the count degrades to
//! the documented byte estimate. A broken tokenizer costs accuracy, never a
//! failed turn.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use tiktoken_rs::CoreBPE;
use tiktoken_rs::tokenizer::{Tokenizer as TiktokenTokenizer, get_tokenizer};

/// A single token covers at most this many bytes in practice.
pub const MAX_BYTES_PER_TOKEN: i64 = 4;
/// A single byte expands into at most this many tokens in practice.
pub const MAX_TOKENS_PER_BYTE: i64 = 4;
/// Foreign models tokenize more aggressively than the OpenAI encodings.
pub const FOREIGN_MODEL_PENALTY: f64 = 1.15;
/// Average bytes covered by one token when no tokenizer is available.
pub const HEURISTIC_BYTES_PER_TOKEN: i64 = 3;

pub const DEEPSEEK_TOKENIZER_ENV: &str = "DEEPSEEK_TOKENIZER_PATH";
pub const DEEPSEEK_OFFLINE_ENV: &str = "DEEPSEEK_TOKENIZER_OFFLINE";
pub const DEEPSEEK_TOKENIZER_REPO: &str = "deepseek-ai/DeepSeek-V3";
pub const DEFAULT_TOKENIZER_DIR: &str = "data/ds-tokenizer";

/// The tokenizer file at the root of the HuggingFace repository.
const DEEPSEEK_TOKENIZER_FILE: &str = "tokenizer.json";
/// Cap for the downloaded tokenizer file (the real one is a few megabytes).
const MAX_TOKENIZER_DOWNLOAD_BYTES: usize = 64 * 1024 * 1024;

/// Byte based estimate used when no real tokenizer is available.
pub fn estimate_tokens(text: &str) -> i64 {
    if text.is_empty() {
        return 0;
    }
    text.len().div_ceil(HEURISTIC_BYTES_PER_TOKEN as usize) as i64
}

pub fn is_deepseek(provider: &str, model: &str) -> bool {
    format!("{provider} {model}")
        .to_lowercase()
        .contains("deepseek")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenBackend {
    Tiktoken,
    Transformers,
    Heuristic,
}

impl TokenBackend {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Tiktoken => "tiktoken",
            Self::Transformers => "transformers",
            Self::Heuristic => "heuristic",
        }
    }
}

enum Backend {
    Tiktoken(&'static CoreBPE),
    Transformers(Arc<tokenizers::Tokenizer>),
    Heuristic,
}

/// Counts tokens offline, degrading to the byte estimate when needed.
pub struct TokenCounter {
    provider: String,
    model: String,
    deepseek: bool,
    backend: TokenBackend,
    counter: Backend,
}

impl TokenCounter {
    pub fn new(provider: &str, model: &str) -> Self {
        let deepseek = is_deepseek(provider, model);
        if deepseek {
            let directory = deepseek_tokenizer_dir();
            let offline_only = std::env::var(DEEPSEEK_OFFLINE_ENV)
                .map(|value| value.trim() == "1")
                .unwrap_or(false);
            if let Some(tokenizer) = load_deepseek_tokenizer(&directory, offline_only) {
                return Self {
                    provider: provider.to_string(),
                    model: model.to_string(),
                    deepseek,
                    backend: TokenBackend::Transformers,
                    counter: Backend::Transformers(tokenizer),
                };
            }
            return Self::heuristic(provider, model, true);
        }
        if let Some(bpe) = load_tiktoken_bpe(model) {
            return Self {
                provider: provider.to_string(),
                model: model.to_string(),
                deepseek,
                backend: TokenBackend::Tiktoken,
                counter: Backend::Tiktoken(bpe),
            };
        }
        Self::heuristic(provider, model, false)
    }

    fn heuristic(provider: &str, model: &str, deepseek: bool) -> Self {
        Self {
            provider: provider.to_string(),
            model: model.to_string(),
            deepseek,
            backend: TokenBackend::Heuristic,
            counter: Backend::Heuristic,
        }
    }

    pub fn provider(&self) -> &str {
        &self.provider
    }

    pub fn model(&self) -> &str {
        &self.model
    }

    pub fn backend(&self) -> &'static str {
        self.backend.as_str()
    }

    /// Foreign models are counted with a safety margin.
    pub fn applies_penalty(&self) -> bool {
        !self.deepseek && self.backend == TokenBackend::Tiktoken
    }

    pub fn count(&self, text: &str) -> i64 {
        if text.is_empty() {
            return 0;
        }
        let tokens = match &self.counter {
            Backend::Tiktoken(bpe) => bpe.encode_ordinary(text).len() as i64,
            Backend::Transformers(tokenizer) => {
                encode_with_hf(tokenizer, text).unwrap_or_else(|| estimate_tokens(text))
            }
            Backend::Heuristic => estimate_tokens(text),
        };
        if self.applies_penalty() {
            ((tokens as f64) * FOREIGN_MODEL_PENALTY).ceil() as i64
        } else {
            tokens
        }
    }
}

fn encode_with_hf(tokenizer: &tokenizers::Tokenizer, text: &str) -> Option<i64> {
    let encodings = tokenizer
        .encode(text, &tokenizers::EncodeOptions::no_specials())
        .wait()
        .ok()?;
    Some(
        encodings
            .first()
            .map(|encoding| encoding.ids().len() as i64)
            .unwrap_or(0),
    )
}

/// `tiktoken.encoding_for_model(model)`, falling back to `o200k_base`.
fn load_tiktoken_bpe(model: &str) -> Option<&'static CoreBPE> {
    let tokenizer = get_tokenizer(model).unwrap_or(TiktokenTokenizer::O200kBase);
    tiktoken_rs::bpe_for_tokenizer(tokenizer).ok()
}

/// Directory holding the DeepSeek tokenizer files.
pub fn deepseek_tokenizer_dir() -> PathBuf {
    if let Ok(raw) = std::env::var(DEEPSEEK_TOKENIZER_ENV) {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            return expand_home(trimmed);
        }
    }
    let sibling = default_deepseek_dir(Path::new(env!("CARGO_MANIFEST_DIR")));
    choose_deepseek_dir(
        crate::app_dirs::portable_dir().as_deref(),
        &sibling,
        crate::app_dirs::user_data_dir().as_deref(),
    )
}

/// The source's default is `<python repo>/data/ds-tokenizer`; `manifest` is
/// `crates/agent-rs`, so two parents up is the Rust repo, whose parent holds
/// the sibling `ngy-py-agent`.
pub fn default_deepseek_dir(manifest: &Path) -> PathBuf {
    let resolved = std::fs::canonicalize(manifest).unwrap_or_else(|_| manifest.to_path_buf());
    let repo = resolved
        .parent()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .unwrap_or(resolved);
    repo.parent()
        .unwrap_or(&repo)
        .join("ngy-py-agent")
        .join(DEFAULT_TOKENIZER_DIR)
}

/// Pick the cache directory: portable mode keeps `<exe>/data/ds-tokenizer`
/// beside the executable (ADR-292); otherwise an existing sibling Python repo
/// keeps sharing its `data/ds-tokenizer` (source behavior, no second copy); a
/// release build on a clean machine falls back to the user data directory; with
/// no user directory to derive, the source path is kept so an error names the
/// real location (ADR-287).
pub fn choose_deepseek_dir(
    portable: Option<&Path>,
    sibling: &Path,
    user_dir: Option<&Path>,
) -> PathBuf {
    if let Some(dir) = portable {
        return dir.join(DEFAULT_TOKENIZER_DIR);
    }
    // `sibling` is `<parent>/ngy-py-agent/data/ds-tokenizer`; the Python repo
    // is its grandparent.
    let python_repo = sibling.parent().and_then(Path::parent);
    if python_repo.is_some_and(Path::is_dir) {
        return sibling.to_path_buf();
    }
    match user_dir {
        Some(dir) => dir.join(DEFAULT_TOKENIZER_DIR),
        None => sibling.to_path_buf(),
    }
}

fn expand_home(raw: &str) -> PathBuf {
    let rest = raw.strip_prefix("~/").or_else(|| raw.strip_prefix("~\\"));
    if let Some(rest) = rest
        && let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))
    {
        return PathBuf::from(home).join(rest);
    }
    PathBuf::from(raw)
}

fn find_tokenizer_json(directory: &Path) -> Option<PathBuf> {
    let direct = directory.join(DEEPSEEK_TOKENIZER_FILE);
    if direct.is_file() {
        return Some(direct);
    }
    if !directory.is_dir() {
        return None;
    }
    walkdir::WalkDir::new(directory)
        .max_depth(6)
        .into_iter()
        .filter_map(Result::ok)
        .find(|entry| entry.file_type().is_file() && entry.file_name() == DEEPSEEK_TOKENIZER_FILE)
        .map(|entry| entry.into_path())
}

/// Load the DeepSeek tokenizer from `directory`, downloading `tokenizer.json`
/// from HuggingFace on first use unless `offline_only` forbids it. The
/// tokenizer is self-tested once here, like the source: "loaded but cannot
/// count" must fall back to the heuristic now, not mid tool call.
pub fn load_deepseek_tokenizer(
    directory: &Path,
    offline_only: bool,
) -> Option<Arc<tokenizers::Tokenizer>> {
    let downloaded = directory.is_dir()
        && std::fs::read_dir(directory)
            .ok()
            .is_some_and(|mut entries| entries.next().is_some());
    if offline_only && !downloaded {
        return None;
    }
    let mut path = find_tokenizer_json(directory);
    if path.is_none() {
        if offline_only {
            return None;
        }
        download_deepseek_tokenizer(directory).ok()?;
        path = Some(directory.join(DEEPSEEK_TOKENIZER_FILE));
    }
    let tokenizer = tokenizers::from_file(path?).ok()?;
    encode_with_hf(&tokenizer, "self-test")?;
    Some(Arc::new(tokenizer))
}

fn download_deepseek_tokenizer(directory: &Path) -> Result<(), String> {
    let url = format!(
        "https://huggingface.co/{DEEPSEEK_TOKENIZER_REPO}/resolve/main/{DEEPSEEK_TOKENIZER_FILE}"
    );
    let config = ureq::Agent::config_builder()
        .max_redirects(5)
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_global(Some(Duration::from_secs(120)))
        .build();
    let agent: ureq::Agent = config.into();
    let mut response = agent
        .get(&url)
        .header("User-Agent", "ngy-rust-agent")
        .call()
        .map_err(|error| error.to_string())?;
    let status = response.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(format!("tokenizer download answered HTTP {status}"));
    }
    let (body, truncated) =
        crate::web_http::read_body_capped(response.body_mut(), MAX_TOKENIZER_DOWNLOAD_BYTES)
            .map_err(|error| error.to_string())?;
    if truncated {
        return Err("tokenizer download exceeded the size cap".to_string());
    }
    std::fs::create_dir_all(directory).map_err(|error| error.to_string())?;
    let target = directory.join(DEEPSEEK_TOKENIZER_FILE);
    let temporary = directory.join(format!("{DEEPSEEK_TOKENIZER_FILE}.tmp"));
    std::fs::write(&temporary, &body).map_err(|error| error.to_string())?;
    std::fs::rename(&temporary, &target).map_err(|error| error.to_string())?;
    Ok(())
}

type CounterCache = Mutex<HashMap<(String, String), Arc<TokenCounter>>>;

static COUNTERS: OnceLock<CounterCache> = OnceLock::new();

/// Return a cached counter so each tokenizer is loaded at most once.
pub fn get_token_counter(provider: &str, model: &str) -> Arc<TokenCounter> {
    let key = (provider.to_string(), model.to_string());
    let mut guard = COUNTERS
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if let Some(counter) = guard.get(&key) {
        return counter.clone();
    }
    let counter = Arc::new(TokenCounter::new(provider, model));
    guard.insert(key, counter.clone());
    counter
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A canonical 2.0 tokenizer.json (from the `tokenizers` crate's own
    /// fixture): h/e/l/o merge into `hello`.
    const TOKENIZER_JSON: &str = r#"{
      "version": "2.0",
      "truncation": null,
      "padding": null,
      "added_tokens": [],
      "normalizer": null,
      "pre_tokenizer": null,
      "post_processor": null,
      "decoder": null,
      "model": {
        "type": "BPE",
        "dropout": null,
        "unk_token": null,
        "continuing_subword_prefix": null,
        "end_of_word_suffix": null,
        "fuse_unk": false,
        "byte_fallback": false,
        "byte_level": false,
        "ignore_merges": false,
        "vocab": {"h": 0, "e": 1, "l": 2, "o": 3, "he": 4, "hel": 5, "hell": 6, "hello": 7},
        "merges": [["h", "e"], ["he", "l"], ["hel", "l"], ["hell", "o"]]
      }
    }"#;

    #[test]
    fn deepseek_tokenizer_loads_from_a_local_directory_and_honors_offline() {
        let directory =
            std::env::temp_dir().join(format!("ngy-deepseek-tokenizer-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        assert!(
            load_deepseek_tokenizer(&directory, true).is_none(),
            "an empty directory with offline mode must fall back to the heuristic"
        );
        std::fs::write(directory.join(DEEPSEEK_TOKENIZER_FILE), TOKENIZER_JSON).unwrap();
        let tokenizer = load_deepseek_tokenizer(&directory, true)
            .expect("a local tokenizer.json loads offline");
        assert_eq!(encode_with_hf(&tokenizer, "hello"), Some(1));
        assert_eq!(encode_with_hf(&tokenizer, "he"), Some(1));
        assert_eq!(encode_with_hf(&tokenizer, "hehello"), Some(2));
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn default_deepseek_directory_is_the_python_repos_data_folder() {
        let manifest = PathBuf::from("root")
            .join("ngy-rust-agent")
            .join("crates")
            .join("agent-rs");
        let expected = PathBuf::from("root")
            .join("ngy-py-agent")
            .join("data")
            .join("ds-tokenizer");
        assert_eq!(default_deepseek_dir(&manifest), expected);
    }

    #[test]
    fn deepseek_tokenizer_dir_prefers_the_python_repo_then_user_data() {
        let base = std::env::temp_dir().join(format!("ngy-deepseek-dir-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let manifest = base.join("ngy-rust-agent").join("crates").join("agent-rs");
        std::fs::create_dir_all(&manifest).unwrap();
        let sibling = default_deepseek_dir(&manifest);
        let user = base.join("user-data");
        assert_eq!(
            choose_deepseek_dir(None, &sibling, Some(&user)),
            user.join(DEFAULT_TOKENIZER_DIR),
            "without the Python repo the cache belongs under user data"
        );
        assert_eq!(
            choose_deepseek_dir(None, &sibling, None),
            sibling,
            "no user directory to derive keeps the source path"
        );
        std::fs::create_dir_all(base.join("ngy-py-agent")).unwrap();
        assert_eq!(
            choose_deepseek_dir(None, &sibling, Some(&user)),
            sibling,
            "an existing Python repo keeps sharing its cache"
        );
        let exe_dir = base.join("portable");
        assert_eq!(
            choose_deepseek_dir(Some(&exe_dir), &sibling, Some(&user)),
            exe_dir.join(DEFAULT_TOKENIZER_DIR),
            "portable mode keeps the cache beside the exe even when a Python repo exists"
        );
        let _ = std::fs::remove_dir_all(&base);
    }
}
