//! URL rules shared by `web_fetch`, `web_search` and the permission gate, from
//! `agent/tools/web_urls.py`.
//!
//! Two callers must agree on "which site is this": the tool refuses what it cannot
//! fetch, while the gate asks about the host before any request leaves the machine.
//! The fragment is dropped, a host is lowercased and loses trailing dots, default
//! ports disappear and custom ports stay in the authority so `example.com:8443`
//! never inherits an approval for `example.com`.

use pycompat::repr;
use serde_json::{Map, Value, json};

pub const ALLOWED_SCHEMES: [&str; 2] = ["http", "https"];
pub const MAX_URL_CHARS: usize = 4096;
const FORBIDDEN_CHARS: [char; 4] = ['\r', '\n', '\t', '\0'];

#[derive(Debug, Clone, PartialEq)]
pub struct UrlError {
    pub message: String,
    pub reason: String,
    pub details: Map<String, Value>,
}

impl UrlError {
    fn new(message: impl Into<String>, reason: &str) -> Self {
        Self {
            message: message.into(),
            reason: reason.to_string(),
            details: Map::new(),
        }
    }

    fn with(mut self, key: &str, value: Value) -> Self {
        self.details.insert(key.to_string(), value);
        self
    }

    pub fn to_dict(&self) -> Value {
        let mut map = Map::new();
        map.insert("error".to_string(), json!(self.message));
        map.insert("reason".to_string(), json!(self.reason));
        for (key, value) in &self.details {
            map.insert(key.clone(), value.clone());
        }
        Value::Object(map)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchUrl {
    pub url: String,
    pub scheme: String,
    pub host: String,
    pub authority: String,
}

impl FetchUrl {
    pub fn origin(&self) -> String {
        format!("{}://{}", self.scheme, self.host)
    }
}

/// `parse_url`: validate a model-supplied value, or return the refusal payload.
pub fn parse_url(raw: &Value) -> Result<FetchUrl, UrlError> {
    let Some(text) = raw.as_str() else {
        return Err(UrlError::new("'url' must be a string.", "invalid_argument")
            .with("argument", json!("url")));
    };
    parse_url_text(text)
}

fn parse_url_text(raw: &str) -> Result<FetchUrl, UrlError> {
    let text = raw.trim();
    if text.is_empty() {
        return Err(
            UrlError::new("'url' must not be empty.", "invalid_argument")
                .with("argument", json!("url")),
        );
    }
    let length = text.chars().count();
    if length > MAX_URL_CHARS {
        return Err(UrlError::new(
            format!("'url' is longer than {MAX_URL_CHARS} characters."),
            "invalid_url",
        )
        .with("url_length", json!(length)));
    }
    if text
        .chars()
        .any(|character| FORBIDDEN_CHARS.contains(&character))
    {
        return Err(UrlError::new(
            "'url' must not contain control characters or line breaks.",
            "invalid_url",
        ));
    }
    let text = text.replace(' ', "%20");

    let Some((scheme, after_scheme)) = split_scheme(&text) else {
        return Err(UrlError::new(
            "The URL has no scheme; start it with http:// or https://.",
            "invalid_url",
        ));
    };
    let scheme = scheme.to_lowercase();
    if !ALLOWED_SCHEMES.contains(&scheme.as_str()) {
        return Err(UrlError::new(
            format!(
                "Scheme {} is not supported; only http and https URLs can be fetched.",
                repr(&Value::String(scheme.clone()))
            ),
            "unsupported_scheme",
        )
        .with("scheme", json!(scheme)));
    }
    let Some(rest) = after_scheme.strip_prefix("//") else {
        return Err(UrlError::new("The URL has no host.", "invalid_url"));
    };

    let authority_end = rest
        .find(|character| matches!(character, '/' | '?' | '#'))
        .unwrap_or(rest.len());
    let raw_authority = &rest[..authority_end];
    let tail = &rest[authority_end..];

    let (userinfo, host_port) = match raw_authority.rsplit_once('@') {
        Some((userinfo, host_port)) => (userinfo, host_port),
        None => ("", raw_authority),
    };
    if !userinfo.is_empty() {
        return Err(UrlError::new(
            "URLs with embedded credentials are refused; a password in the URL would be echoed back in the result.",
            "credentials_in_url",
        ));
    }

    validate_bracketed_host(host_port)?;
    let (host_raw, port_raw) = split_host_port(host_port);
    let host = host_raw
        .trim()
        .to_lowercase()
        .trim_end_matches('.')
        .to_string();
    if host.is_empty() {
        return Err(UrlError::new("The URL has no host.", "invalid_url"));
    }
    let port = match port_raw {
        None => None,
        Some("") => None,
        Some(text) => match text.parse::<i64>() {
            Ok(value) if (0..=65_535).contains(&value) => Some(value as u16),
            Ok(_) => {
                return Err(UrlError::new(
                    "Cannot parse the URL port: Port out of range 0-65535",
                    "invalid_url",
                ));
            }
            Err(_) => {
                return Err(UrlError::new(
                    format!(
                        "Cannot parse the URL port: Port could not be cast to integer value as {}",
                        repr(&Value::String(text.to_string()))
                    ),
                    "invalid_url",
                ));
            }
        },
    };

    let without_fragment = tail.split('#').next().unwrap_or("");
    let (path, query) = match without_fragment.split_once('?') {
        Some((path, query)) => (path, Some(query)),
        None => (without_fragment, None),
    };
    let path = if path.is_empty() { "/" } else { path };
    let authority = format_authority(&host, port, &scheme);
    let mut url = format!("{scheme}://{authority}{path}");
    if let Some(query) = query
        && !query.is_empty()
    {
        url.push('?');
        url.push_str(query);
    }
    Ok(FetchUrl {
        url,
        scheme: scheme.clone(),
        host,
        authority,
    })
}

fn split_scheme(text: &str) -> Option<(&str, &str)> {
    let colon = text.find(':')?;
    let prefix = &text[..colon];
    if prefix.is_empty()
        || !prefix.starts_with(|character: char| character.is_ascii_alphabetic())
        || !prefix.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '+' | '-' | '.')
        })
    {
        return None;
    }
    Some((prefix, &text[colon + 1..]))
}

fn split_host_port(host_port: &str) -> (&str, Option<&str>) {
    if let Some(inner) = host_port.strip_prefix('[') {
        if let Some(close) = inner.find(']') {
            let host = &inner[..close];
            let rest = &inner[close + 1..];
            let port = rest.strip_prefix(':');
            return (host, port);
        }
        return ("", None);
    }
    match host_port.rsplit_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (host_port, None),
    }
}

/// `urlsplit`'s bracket rules: a mismatched bracket is an invalid IPv6 URL, and a
/// bracketed host must itself be a valid IP address. Python reports the latter
/// with `ipaddress`'s sentence.
fn validate_bracketed_host(host_port: &str) -> Result<(), UrlError> {
    if let Some(rest) = host_port.strip_prefix('[') {
        let Some(close) = rest.find(']') else {
            return Err(UrlError::new(
                "Cannot parse the URL: Invalid IPv6 URL",
                "invalid_url",
            ));
        };
        let inner = &rest[..close];
        let after = &rest[close + 1..];
        if !after.is_empty() && !after.starts_with(':') {
            return Err(UrlError::new(
                "Cannot parse the URL: Invalid IPv6 URL",
                "invalid_url",
            ));
        }
        let address = inner.split('%').next().unwrap_or(inner);
        if address.parse::<std::net::Ipv6Addr>().is_err()
            && inner.parse::<std::net::Ipv4Addr>().is_err()
        {
            return Err(UrlError::new(
                format!(
                    "Cannot parse the URL: {} does not appear to be an IPv4 or IPv6 address",
                    repr(&Value::String(inner.to_string()))
                ),
                "invalid_url",
            ));
        }
        return Ok(());
    }
    if host_port.contains('[') || host_port.contains(']') {
        return Err(UrlError::new(
            "Cannot parse the URL: Invalid IPv6 URL",
            "invalid_url",
        ));
    }
    Ok(())
}

fn format_authority(host: &str, port: Option<u16>, scheme: &str) -> String {
    let written = if host.contains(':') {
        format!("[{host}]")
    } else {
        host.to_string()
    };
    let default_port = if scheme == "http" { 80 } else { 443 };
    match port {
        Some(port) if port != default_port => format!("{written}:{port}"),
        _ => written,
    }
}

/// The permission target for `raw`, or `None` when it is not a fetch target.
pub fn host_of(raw: &Value) -> Option<String> {
    parse_url(raw).ok().map(|target| target.host)
}

/// `host[:port]` for an https URL, else `None` (the `vault_http` target later).
pub fn https_authority_of(raw: &Value) -> Option<String> {
    let target = parse_url(raw).ok()?;
    (target.scheme == "https").then_some(target.authority)
}

pub fn same_host(left: &FetchUrl, right: &FetchUrl) -> bool {
    left.host == right.host
}

/// `urljoin`: resolve a relative link or redirect against a base URL.
pub fn join_url(base: &str, reference: &str) -> Option<String> {
    let base = url::Url::parse(base).ok()?;
    let joined = base.join(reference).ok()?;
    Some(joined.to_string())
}

/// `_resolve` from the HTML converter: only http/https links become Markdown links.
pub fn resolve_http_url(base: &str, reference: &str) -> Option<String> {
    let value = reference.trim();
    if value.is_empty() || value.starts_with('#') {
        return None;
    }
    let joined = if base.trim().is_empty() {
        url::Url::parse(value).ok()?
    } else {
        url::Url::parse(base).ok()?.join(value).ok()?
    };
    if matches!(joined.scheme(), "http" | "https") {
        Some(joined.to_string())
    } else {
        None
    }
}

/// `urlsplit(text).hostname` for domain filters, without the http(s) restriction.
pub fn loose_host(text: &str) -> Option<String> {
    let (_, after) = split_scheme(text)?;
    let rest = after.strip_prefix("//")?;
    let end = rest
        .find(|character| matches!(character, '/' | '?' | '#'))
        .unwrap_or(rest.len());
    let authority = &rest[..end];
    let host_port = authority
        .rsplit_once('@')
        .map(|(_, right)| right)
        .unwrap_or(authority);
    let (host, _) = split_host_port(host_port);
    let host = host.trim().trim_matches(['[', ']']).to_lowercase();
    (!host.is_empty()).then_some(host)
}
