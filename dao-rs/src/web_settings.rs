//! Web search / fetch backend settings, from `routes/admin_api.py` and
//! `agent/tools/web_*/providers.py`: the two loaders and the provider tables
//! their dropdowns read.

use serde::Serialize;
use serde_json::Value;

use crate::{ConfigWriteError, Store};

impl Store {
    /// `PUT /api/admin/web-search`, minus the request decoding: canonicalise the
    /// provider, trim the key, accept an empty or http(s) endpoint, then store all
    /// three fields as one row.
    pub fn set_web_search_config(
        &self,
        provider: &str,
        api_key: &str,
        base_url: &str,
    ) -> Result<WebBackendConfig, ConfigWriteError> {
        self.set_web_backend_config(
            WEB_SEARCH_CONFIG_KEY,
            &SEARCH_PROVIDERS,
            "search",
            "Search endpoint",
            provider,
            api_key,
            base_url,
        )
    }

    /// `PUT /api/admin/web-fetch`, the same rules against the fetch table.
    pub fn set_web_fetch_config(
        &self,
        provider: &str,
        api_key: &str,
        base_url: &str,
    ) -> Result<WebBackendConfig, ConfigWriteError> {
        self.set_web_backend_config(
            WEB_FETCH_CONFIG_KEY,
            &FETCH_PROVIDERS,
            "fetch",
            "Fetch endpoint",
            provider,
            api_key,
            base_url,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn set_web_backend_config(
        &self,
        key: &str,
        table: &[ProviderSpec],
        kind: &str,
        endpoint_label: &str,
        provider: &str,
        api_key: &str,
        base_url: &str,
    ) -> Result<WebBackendConfig, ConfigWriteError> {
        let canonical = canonical_provider(provider);
        if !is_supported(table, &canonical) {
            let offered = table
                .iter()
                .map(|spec| spec.name)
                .collect::<Vec<_>>()
                .join(", ");
            return Err(ConfigWriteError::Rejected(format!(
                "Unknown {kind} provider '{provider}'; use one of: {offered}."
            )));
        }
        let api_key = api_key.trim();
        let base_url = checked_http_endpoint(base_url, endpoint_label)?;
        let payload = serde_json::json!({
            "provider": canonical,
            "api_key": api_key,
            "base_url": base_url,
        });
        self.set_setting(key, &payload.to_string())
            .map_err(|error| ConfigWriteError::Store(error.to_string()))?;
        Ok(WebBackendConfig {
            provider: canonical,
            api_key: api_key.to_string(),
            base_url,
            source: "database".to_string(),
        })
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
}

/// `_checked_http_endpoint`: empty stays empty; anything else must be an http(s)
/// URL with a host. The Pydantic schema's 1024-character bound is checked here
/// too, with `ConfigWriteError::Invalid` (the source answers 422 before the route).
fn checked_http_endpoint(raw: &str, what: &str) -> Result<String, ConfigWriteError> {
    let url = raw.trim();
    if url.is_empty() {
        return Ok(String::new());
    }
    if url.chars().count() > 1024 {
        return Err(ConfigWriteError::Invalid(format!(
            "{what} is longer than 1024 characters."
        )));
    }
    let parsed = url.split_once("://").is_some_and(|(scheme, rest)| {
        let scheme_ok = matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https");
        let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
        // Python's urlsplit rejects an unterminated IPv6 literal outright.
        let brackets_ok = match authority.starts_with('[') {
            true => authority.contains(']'),
            false => true,
        };
        scheme_ok && !authority.is_empty() && brackets_ok
    });
    if !parsed {
        return Err(ConfigWriteError::Rejected(format!(
            "{what} '{url}' is not an http(s) URL."
        )));
    }
    Ok(url.to_string())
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
        label: "DuckDuckGo (keyless)",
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
        label: "Serper (Google)",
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
        label: "Built-in (local HTTP + Markdown)",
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
