//! A GitHub URL as a skill source: a raw `SKILL.md` or a repository subdirectory.
//!
//! Two shapes are accepted: a file link (`blob` or `raw.githubusercontent.com`)
//! whose one `SKILL.md` becomes the skill, and a tree link (bare repo or
//! `tree/<ref>/<subdir>`) whose text files become the skill. Fetching goes
//! through an injectable fetcher, so tests run offline.

use std::collections::BTreeSet;

use pycompat::string_repr;
use serde_json::Value;

use super::SKILL_FILE_NAMES;
use super::install::{MAX_FILES, SkillFile, SourceError};

const TIMEOUT_SECONDS: u64 = 20;
const RATE_LIMIT_STATUS: [u16; 2] = [403, 429];

pub type Fetcher<'a> = dyn Fn(&str) -> Result<(u16, Vec<u8>), String> + 'a;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GithubSkill {
    pub name: String,
    pub source_ref: String,
    pub files: Vec<SkillFile>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GithubKind {
    File,
    Tree,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedGithubUrl {
    pub kind: GithubKind,
    pub owner: String,
    pub repo: String,
    pub ref_: String,
    pub path: String,
}

/// Split a GitHub URL into its owner, repo, ref, path and kind.
pub fn parse_github_url(
    url: &str,
    ref_: &str,
    subdirectory: &str,
) -> Result<ParsedGithubUrl, SourceError> {
    let (scheme, netloc, path) = split_url(url);
    if !matches!(scheme.as_str(), "https" | "http") || netloc.is_empty() {
        return Err(not_github_url(url));
    }
    let segments: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    let host = netloc.to_lowercase();

    if host == "raw.githubusercontent.com" {
        if segments.len() < 4 {
            return Err(SourceError::Invalid(
                "A raw URL needs owner, repo, ref and file path segments.".to_string(),
            ));
        }
        return Ok(ParsedGithubUrl {
            kind: GithubKind::File,
            owner: segments[0].to_string(),
            repo: segments[1].to_string(),
            ref_: if ref_.is_empty() {
                segments[2].to_string()
            } else {
                ref_.to_string()
            },
            path: segments[3..].join("/"),
        });
    }

    if host == "github.com" || host == "www.github.com" {
        if segments.len() < 2 {
            return Err(SourceError::Invalid(
                "A GitHub URL needs at least owner and repo, for example \
                 'https://github.com/owner/repo'."
                    .to_string(),
            ));
        }
        let owner = segments[0];
        let repo = segments[1].strip_suffix(".git").unwrap_or(segments[1]);
        let trimmed_subdirectory = subdirectory.trim_matches('/').to_string();
        if segments.len() == 2 {
            return Ok(ParsedGithubUrl {
                kind: GithubKind::Tree,
                owner: owner.to_string(),
                repo: repo.to_string(),
                ref_: ref_.to_string(),
                path: trimmed_subdirectory,
            });
        }
        let kind = segments[2].to_lowercase();
        if kind == "blob" {
            if segments.len() < 4 {
                return Err(SourceError::Invalid(
                    "A blob URL needs a ref and a file path.".to_string(),
                ));
            }
            return Ok(ParsedGithubUrl {
                kind: GithubKind::File,
                owner: owner.to_string(),
                repo: repo.to_string(),
                ref_: if ref_.is_empty() {
                    segments[3].to_string()
                } else {
                    ref_.to_string()
                },
                path: segments[4..].join("/"),
            });
        }
        if kind == "tree" {
            if segments.len() < 4 {
                return Ok(ParsedGithubUrl {
                    kind: GithubKind::Tree,
                    owner: owner.to_string(),
                    repo: repo.to_string(),
                    ref_: ref_.to_string(),
                    path: trimmed_subdirectory,
                });
            }
            let from_url = segments[4..].join("/");
            return Ok(ParsedGithubUrl {
                kind: GithubKind::Tree,
                owner: owner.to_string(),
                repo: repo.to_string(),
                ref_: if ref_.is_empty() {
                    segments[3].to_string()
                } else {
                    ref_.to_string()
                },
                path: if trimmed_subdirectory.is_empty() {
                    from_url
                } else {
                    trimmed_subdirectory
                },
            });
        }
        return Err(SourceError::Invalid(format!(
            "Only 'blob' (one file) and 'tree' (one directory) GitHub URLs import; got .../{}.",
            string_repr(&segments[2..].join("/"))
        )));
    }

    Err(not_github_url(url))
}

fn not_github_url(url: &str) -> SourceError {
    SourceError::Invalid(format!("Not a GitHub URL: {}.", string_repr(url)))
}

/// Python `urlsplit`'s scheme/netloc/path split, narrowed to what this module reads.
fn split_url(input: &str) -> (String, String, String) {
    let trimmed = input.trim();
    let path_end = |text: &str| text.find(['?', '#']).unwrap_or(text.len());
    if let Some(colon) = trimmed.find(':') {
        let candidate = &trimmed[..colon];
        let valid_scheme = !candidate.is_empty()
            && candidate.starts_with(|ch: char| ch.is_ascii_alphabetic())
            && candidate
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '+' | '-' | '.'));
        if valid_scheme {
            let scheme = candidate.to_ascii_lowercase();
            let rest = &trimmed[colon + 1..];
            let Some(after_slashes) = rest.strip_prefix("//") else {
                return (scheme, String::new(), String::new());
            };
            let netloc_end = after_slashes
                .find(['/', '?', '#'])
                .unwrap_or(after_slashes.len());
            let netloc = after_slashes[..netloc_end].to_string();
            let tail = &after_slashes[netloc_end..];
            let path = tail[..path_end(tail)].to_string();
            return (scheme, netloc, path);
        }
    }
    (
        String::new(),
        String::new(),
        trimmed[..path_end(trimmed)].to_string(),
    )
}

/// Download every GitHub skill a URL names into `{name, source_ref, files}`;
/// nothing is written. A tree directory that holds several skill subdirectories
/// answers one entry per subdirectory, named after the folder (the explicit
/// `name` override only applies when there is exactly one skill).
pub fn github_url_to_skills(
    url: &str,
    name: &str,
    ref_: &str,
    subdirectory: &str,
) -> Result<Vec<GithubSkill>, SourceError> {
    github_url_to_skills_with(url, name, ref_, subdirectory, &default_fetch)
}

/// The multi-skill walk with an injectable fetcher (offline tests swap the
/// network).
pub fn github_url_to_skills_with(
    url: &str,
    name: &str,
    ref_: &str,
    subdirectory: &str,
    fetcher: &Fetcher<'_>,
) -> Result<Vec<GithubSkill>, SourceError> {
    let parsed = parse_github_url(url, ref_, subdirectory)?;
    match parsed.kind {
        GithubKind::File => files_from_blob(&parsed, name, fetcher).map(|skill| vec![skill]),
        GithubKind::Tree => skills_from_tree(&parsed, name, fetcher),
    }
}

/// Download one GitHub skill into `{name, source_ref, files}`; nothing is written.
pub fn github_url_to_files(
    url: &str,
    name: &str,
    ref_: &str,
    subdirectory: &str,
) -> Result<GithubSkill, SourceError> {
    github_url_to_files_with(url, name, ref_, subdirectory, &default_fetch)
}

/// The same walk with an injectable fetcher (offline tests swap the network).
pub fn github_url_to_files_with(
    url: &str,
    name: &str,
    ref_: &str,
    subdirectory: &str,
    fetcher: &Fetcher<'_>,
) -> Result<GithubSkill, SourceError> {
    let parsed = parse_github_url(url, ref_, subdirectory)?;
    match parsed.kind {
        GithubKind::File => files_from_blob(&parsed, name, fetcher),
        GithubKind::Tree => files_from_tree(&parsed, name, fetcher),
    }
}

fn default_fetch(url: &str) -> Result<(u16, Vec<u8>), String> {
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(TIMEOUT_SECONDS)))
        .http_status_as_error(false)
        .user_agent("ngy-py-agent")
        .build();
    let agent = ureq::Agent::new_with_config(config);
    let mut response = agent.get(url).call().map_err(|error| error.to_string())?;
    let status = response.status().as_u16();
    let body = response
        .body_mut()
        .read_to_vec()
        .map_err(|error| error.to_string())?;
    Ok((status, body))
}

fn raw_url(owner: &str, repo: &str, ref_: &str, path: &str) -> String {
    format!("https://raw.githubusercontent.com/{owner}/{repo}/{ref_}/{path}")
}

fn basename(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn dirname(path: &str) -> &str {
    match path.rsplit_once('/') {
        Some((head, _)) => head,
        None => "",
    }
}

fn files_from_blob(
    parsed: &ParsedGithubUrl,
    name: &str,
    fetcher: &Fetcher<'_>,
) -> Result<GithubSkill, SourceError> {
    let path = parsed.path.as_str();
    if !SKILL_FILE_NAMES.contains(&basename(path)) {
        return Err(SourceError::Invalid(
            "A single-file import must point at a SKILL.md; for a directory use a \
             tree link."
                .to_string(),
        ));
    }
    let url = raw_url(&parsed.owner, &parsed.repo, &parsed.ref_, path);
    let (status, body) = fetch(fetcher, &url)?;
    raise_for_status(status, path)?;
    let trimmed_name = name.trim();
    let skill_name = if !trimmed_name.is_empty() {
        trimmed_name.to_string()
    } else {
        let folder = basename(dirname(path));
        if !folder.is_empty() {
            folder.to_string()
        } else {
            parsed.repo.clone()
        }
    };
    Ok(GithubSkill {
        name: skill_name,
        source_ref: parsed.ref_.clone(),
        files: vec![SkillFile {
            path: basename(path).to_string(),
            content: decoded(&body, path)?,
        }],
    })
}

fn fetch(fetcher: &Fetcher<'_>, url: &str) -> Result<(u16, Vec<u8>), SourceError> {
    fetcher(url).map_err(SourceError::Store)
}

fn files_from_tree(
    parsed: &ParsedGithubUrl,
    name: &str,
    fetcher: &Fetcher<'_>,
) -> Result<GithubSkill, SourceError> {
    let tree_ref = resolved_tree_ref(parsed, fetcher)?;
    let blobs = tree_blobs(parsed, &tree_ref, fetcher)?;
    let root = skill_root_of(&blobs, parsed.path.as_str())?;
    let files = download_tree_files(parsed, &tree_ref, &root, &blobs, fetcher)?;
    Ok(GithubSkill {
        name: single_skill_name(parsed, name, &root),
        source_ref: tree_ref,
        files,
    })
}

/// Walk a tree URL that may point at a directory holding several skill
/// subdirectories: each top-level `SKILL.md` folder becomes one skill.
fn skills_from_tree(
    parsed: &ParsedGithubUrl,
    name: &str,
    fetcher: &Fetcher<'_>,
) -> Result<Vec<GithubSkill>, SourceError> {
    let tree_ref = resolved_tree_ref(parsed, fetcher)?;
    let blobs = tree_blobs(parsed, &tree_ref, fetcher)?;
    let candidates = skill_candidates(&blobs, parsed.path.as_str());
    if candidates.is_empty() {
        return Err(SourceError::Invalid(
            "The directory does not resolve to exactly one skill; open the specific \
             skill subdirectory (the one that contains its SKILL.md) and import that."
                .to_string(),
        ));
    }
    let roots = top_level_roots(&candidates);
    let multiple = roots.len() > 1;
    let mut skills = Vec::with_capacity(roots.len());
    for root in roots {
        let root = if root == "." { "" } else { root };
        let files = download_tree_files(parsed, &tree_ref, root, &blobs, fetcher)?;
        let skill_name = if multiple {
            basename(root).to_string()
        } else {
            single_skill_name(parsed, name, root)
        };
        let skill_name = if skill_name.is_empty() {
            parsed.repo.clone()
        } else {
            skill_name
        };
        skills.push(GithubSkill {
            name: skill_name,
            source_ref: tree_ref.clone(),
            files,
        });
    }
    Ok(skills)
}

fn resolved_tree_ref(
    parsed: &ParsedGithubUrl,
    fetcher: &Fetcher<'_>,
) -> Result<String, SourceError> {
    if parsed.ref_.is_empty() {
        default_branch(&parsed.owner, &parsed.repo, fetcher)
    } else {
        Ok(parsed.ref_.clone())
    }
}

/// The blob paths under the URL's directory, in the API tree's order.
fn tree_blobs(
    parsed: &ParsedGithubUrl,
    tree_ref: &str,
    fetcher: &Fetcher<'_>,
) -> Result<Vec<String>, SourceError> {
    let directory = parsed.path.as_str();
    let tree_url = format!(
        "https://api.github.com/repos/{}/{}/git/trees/{tree_ref}?recursive=1",
        parsed.owner, parsed.repo
    );
    let (status, body) = fetch(fetcher, &tree_url)?;
    raise_for_status(
        status,
        &format!("repository tree of {}/{}", parsed.owner, parsed.repo),
    )?;

    let entries = parse_entries(&body, "GitHub returned an unreadable tree response.")?;
    let blobs: Vec<String> = entries
        .into_iter()
        .filter(|entry| {
            entry.type_name == "blob"
                && (directory.is_empty() || entry.path.starts_with(&format!("{directory}/")))
        })
        .map(|entry| entry.path)
        .collect();
    if blobs.is_empty() {
        let shown = if directory.is_empty() {
            "(repository root)"
        } else {
            directory
        };
        return Err(SourceError::Invalid(format!(
            "The directory {shown} holds no files at ref {}.",
            string_repr(tree_ref)
        )));
    }
    Ok(blobs)
}

fn download_tree_files(
    parsed: &ParsedGithubUrl,
    tree_ref: &str,
    root: &str,
    blobs: &[String],
    fetcher: &Fetcher<'_>,
) -> Result<Vec<SkillFile>, SourceError> {
    let prefix = if root.is_empty() {
        String::new()
    } else {
        format!("{root}/")
    };
    let mut files: Vec<SkillFile> = Vec::new();
    for path in blobs {
        if !path.starts_with(&prefix) || path == root {
            continue;
        }
        let relative = if root.is_empty() {
            path.clone()
        } else {
            path[root.len() + 1..].to_string()
        };
        let url = raw_url(&parsed.owner, &parsed.repo, tree_ref, path);
        let (status, body) = fetch(fetcher, &url)?;
        raise_for_status(status, path)?;
        files.push(SkillFile {
            path: relative,
            content: decoded(&body, path)?,
        });
        if files.len() >= MAX_FILES {
            return Err(SourceError::Invalid(format!(
                "The directory holds more than the {MAX_FILES} file limit; pick the \
                 specific skill subdirectory."
            )));
        }
    }
    Ok(files)
}

fn single_skill_name(parsed: &ParsedGithubUrl, name: &str, root: &str) -> String {
    let trimmed_name = name.trim();
    let mut skill_name = if !root.is_empty() {
        if trimmed_name.is_empty() {
            basename(root).to_string()
        } else {
            trimmed_name.to_string()
        }
    } else {
        trimmed_name.to_string()
    };
    if skill_name.is_empty() {
        skill_name = parsed.repo.clone();
    }
    skill_name
}

struct TreeEntry {
    path: String,
    type_name: String,
}

fn parse_entries(body: &[u8], error_message: &str) -> Result<Vec<TreeEntry>, SourceError> {
    let unreadable = || SourceError::Invalid(error_message.to_string());
    let text = std::str::from_utf8(body).map_err(|_| unreadable())?;
    let value: Value = serde_json::from_str(text).map_err(|_| unreadable())?;
    let entries = value
        .get("tree")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    Ok(entries
        .into_iter()
        .map(|entry| TreeEntry {
            path: entry
                .get("path")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            type_name: entry
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
        })
        .collect())
}

/// Every directory (under `directory`) whose top level holds a SKILL.md.
fn skill_candidates<'a>(blobs: &'a [String], directory: &str) -> BTreeSet<&'a str> {
    let mut candidates: BTreeSet<&str> = BTreeSet::new();
    for path in blobs {
        if SKILL_FILE_NAMES.contains(&basename(path)) {
            let parent = dirname(path);
            candidates.insert(if parent.is_empty() { "." } else { parent });
        }
    }
    if !directory.is_empty() {
        let prefix = format!("{directory}/");
        candidates.retain(|path| path.starts_with(&prefix) || *path == directory);
    }
    candidates
}

/// The candidate folders that are not nested inside another candidate folder;
/// each becomes one skill of a multi-skill tree directory.
fn top_level_roots<'a>(candidates: &BTreeSet<&'a str>) -> Vec<&'a str> {
    candidates
        .iter()
        .copied()
        .filter(|candidate| !candidates.iter().any(|other| is_ancestor(other, candidate)))
        .collect()
}

fn is_ancestor(parent: &str, child: &str) -> bool {
    if parent == child {
        return false;
    }
    if parent == "." {
        return true;
    }
    child
        .strip_prefix(parent)
        .is_some_and(|rest| rest.starts_with('/'))
}

/// The one directory (under `directory`) whose top level holds a SKILL.md.
fn skill_root_of(blobs: &[String], directory: &str) -> Result<String, SourceError> {
    let candidates = skill_candidates(blobs, directory);
    if candidates.len() != 1 {
        return Err(SourceError::Invalid(
            "The directory does not resolve to exactly one skill; open the specific \
             skill subdirectory (the one that contains its SKILL.md) and import that."
                .to_string(),
        ));
    }
    let root = candidates.into_iter().next().unwrap_or(".");
    Ok(if root == "." {
        String::new()
    } else {
        root.to_string()
    })
}

fn default_branch(owner: &str, repo: &str, fetcher: &Fetcher<'_>) -> Result<String, SourceError> {
    let url = format!("https://api.github.com/repos/{owner}/{repo}");
    let (status, body) = fetch(fetcher, &url)?;
    raise_for_status(status, &format!("repository metadata of {owner}/{repo}"))?;
    let unreadable =
        || SourceError::Invalid("GitHub returned an unreadable repository response.".to_string());
    let text = std::str::from_utf8(&body).map_err(|_| unreadable())?;
    let value: Value = serde_json::from_str(text).map_err(|_| unreadable())?;
    let branch = match value.get("default_branch") {
        None | Some(Value::Null) => None,
        Some(Value::Bool(false)) => None,
        Some(Value::Number(number)) if number.as_f64() == Some(0.0) => None,
        Some(Value::String(text)) if text.is_empty() => None,
        Some(Value::String(text)) => Some(text.clone()),
        Some(other) => Some(pycompat::str_of(other)),
    };
    Ok(branch.unwrap_or_else(|| "main".to_string()))
}

fn raise_for_status(status: u16, target: &str) -> Result<(), SourceError> {
    if RATE_LIMIT_STATUS.contains(&status) {
        return Err(SourceError::Invalid(format!(
            "GitHub rate-limited the request for {target} (HTTP {status}). Wait and \
             retry later, or download the skill as a ZIP and upload it locally."
        )));
    }
    if status == 404 {
        return Err(SourceError::Invalid(format!(
            "GitHub returned 404 for {target}; check the URL and ref."
        )));
    }
    if status != 200 {
        return Err(SourceError::Invalid(format!(
            "GitHub returned HTTP {status} for {target}."
        )));
    }
    Ok(())
}

fn decoded(body: &[u8], target: &str) -> Result<String, SourceError> {
    String::from_utf8(body.to_vec()).map_err(|_| {
        SourceError::Invalid(format!(
            "File {} is not UTF-8 text; only text resources can be imported.",
            string_repr(target)
        ))
    })
}
