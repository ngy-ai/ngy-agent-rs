//! Startup `.env` loading, from `routes/admin_api.py::load_env_file`.
//!
//! The Python server calls `load_dotenv(root_env)` before reading any
//! configuration, so values in `.env` (`PERMISSION_MODE`, `WEB_SEARCH_*`,
//! `AGENTS_MD_*`, ...) are visible to every `os.getenv` call. The desktop app
//! reads the same environment variables through `std::env::var`, so it loads
//! the `.env` beside the database before opening the window.
//!
//! The parser follows the subset of python-dotenv the project uses: `KEY=VALUE`
//! lines, an optional `export ` prefix, single/double quotes, `#` comments,
//! backslash escapes in double quotes and `${NAME}` / `$NAME` interpolation.
//! Existing process variables are never overwritten (`override=False`).

use std::path::Path;

fn lookup(name: &str, parsed: &[(String, String)]) -> Option<String> {
    if let Ok(value) = std::env::var(name) {
        return Some(value);
    }
    parsed
        .iter()
        .rev()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.clone())
}

/// Expand `${NAME}` and `$NAME` against the process environment and the pairs
/// parsed so far. Unknown names stay as written, matching python-dotenv.
fn expand(value: &str, parsed: &[(String, String)]) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars().peekable();
    while let Some(character) = chars.next() {
        if character != '$' {
            out.push(character);
            continue;
        }
        let (name, braced) = match chars.peek().copied() {
            Some('{') => {
                chars.next();
                let mut name = String::new();
                let mut closed = false;
                for next in chars.by_ref() {
                    if next == '}' {
                        closed = true;
                        break;
                    }
                    name.push(next);
                }
                if !closed {
                    out.push('$');
                    out.push('{');
                    out.push_str(&name);
                    continue;
                }
                (name, true)
            }
            Some(next) if next.is_ascii_alphabetic() || next == '_' => {
                let mut name = String::new();
                while let Some(next) = chars.peek().copied() {
                    if next.is_ascii_alphanumeric() || next == '_' {
                        name.push(next);
                        chars.next();
                    } else {
                        break;
                    }
                }
                (name, false)
            }
            _ => {
                out.push('$');
                continue;
            }
        };
        match lookup(&name, parsed) {
            Some(found) => out.push_str(&found),
            None => {
                out.push('$');
                if braced {
                    out.push('{');
                }
                out.push_str(&name);
                if braced {
                    out.push('}');
                }
            }
        }
    }
    out
}

fn unescape_double(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(character) = chars.next() {
        if character != '\\' {
            out.push(character);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some('a') => out.push('\u{07}'),
            Some('b') => out.push('\u{08}'),
            Some('f') => out.push('\u{0c}'),
            Some('v') => out.push('\u{0b}'),
            Some('\\') => out.push('\\'),
            Some('"') => out.push('"'),
            Some('\'') => out.push('\''),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

/// Parse a `.env` document into key/value pairs in file order.
pub(crate) fn parse_env(text: &str) -> Vec<(String, String)> {
    let mut parsed: Vec<(String, String)> = Vec::new();
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = match line.strip_prefix("export") {
            Some(rest) if rest.chars().next().is_some_and(char::is_whitespace) => rest.trim_start(),
            _ => line,
        };
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        if key.is_empty() || key.contains(char::is_whitespace) {
            continue;
        }
        let value = value.trim();
        let value = if let Some(rest) = value.strip_prefix('\'') {
            match rest.find('\'') {
                Some(end) => rest[..end].to_string(),
                None => rest.to_string(),
            }
        } else if let Some(rest) = value.strip_prefix('"') {
            let mut unescaped = String::new();
            let mut escaped = false;
            let mut closed = false;
            for character in rest.chars() {
                if escaped {
                    unescaped.push('\\');
                    unescaped.push(character);
                    escaped = false;
                } else if character == '\\' {
                    escaped = true;
                } else if character == '"' {
                    closed = true;
                    break;
                } else {
                    unescaped.push(character);
                }
            }
            if !closed && escaped {
                unescaped.push('\\');
            }
            expand(&unescape_double(&unescaped), &parsed)
        } else {
            let mut body = value;
            let bytes = body.as_bytes();
            for index in 0..bytes.len() {
                if bytes[index] == b'#'
                    && (index == 0 || bytes[index - 1].is_ascii_whitespace())
                {
                    body = &body[..index];
                    break;
                }
            }
            expand(body.trim_end(), &parsed)
        };
        parsed.push((key.to_string(), value));
    }
    parsed
}

/// Load `path` into the process environment without overriding variables that
/// are already set. Returns how many variables were added.
pub(crate) fn load_env_file(path: &Path) -> usize {
    let Ok(text) = std::fs::read_to_string(path) else {
        return 0;
    };
    let mut added = 0;
    for (key, value) in parse_env(&text) {
        if std::env::var_os(&key).is_some() {
            continue;
        }
        // Safety: called once at startup, before the window or any worker
        // thread exists, so no other thread can read the environment
        // concurrently.
        unsafe {
            std::env::set_var(&key, &value);
        }
        added += 1;
    }
    added
}
