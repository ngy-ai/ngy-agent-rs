//! Web search / fetch backend settings, from `routes/admin_api.py` and
//! `agent/tools/web_*/providers.py`: the two loaders and the provider tables
//! their dropdowns read.

use serde::Serialize;
use serde_json::Value;

use crate::Store;

impl Store {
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
