//! Self-update (ADR-299): manifest parsing, version ordering, a SHA-256
//! verified download, and the two replacement strategies — run the Inno Setup
//! installer for an installed copy, swap the exe and README for a portable copy.
//!
//! The manifest is a small JSON document published beside the release files:
//!
//! ```json
//! {
//!   "version": "0.2.0",
//!   "notes": "…",
//!   "signer": "0123456789ABCDEF0123456789ABCDEF01234567",
//!   "installer": { "url": "ngy-agent-0.2.0-windows-x64-setup.exe", "sha256": "…", "size": 123 },
//!   "portable":  { "url": "ngy-agent-0.2.0-windows-x64.zip", "sha256": "…", "size": 456 }
//! }
//! ```
//!
//! `url` is resolved against the manifest's own location, so a release folder
//! can be served from any static host or simply opened as a local directory.
//! A manifest with neither `installer` nor `portable` is rejected: there would
//! be nothing to install. The optional `signer` pins the Authenticode
//! certificate (SHA-1 thumbprint) the downloaded exe or setup must carry
//! before it is applied (ADR-312); `NGY_UPDATE_SIGNER` pins the expected
//! thumbprint app-side so a tampered manifest cannot drop or swap `signer`
//! (ADR-313).

use std::cmp::Ordering;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use sha2::{Digest, Sha256};

mod apply;
mod cleanup;
mod sign;
mod verify;

pub use apply::apply;
pub use cleanup::{cleanup_old_exe, old_exe_path};
pub use sign::*;
pub use verify::*;

/// Environment variable (also read from the `.env` beside the database) that
/// points at the manifest: an `http(s)://` URL or a local path.
pub const MANIFEST_ENV: &str = "NGY_UPDATE_URL";

/// The executable's name beside the portable exe and at the root of the zip.
pub const EXE_NAME: &str = "ngy-rust-agent.exe";
/// The portable README, refreshed on update; `portable.txt` and user data stay put.
const README_NAME: &str = "README.md";

const READ_CHUNK: usize = 64 * 1024;
/// A manifest is a few hundred bytes; a megabyte is already a mistake.
const MANIFEST_CAP: usize = 1024 * 1024;
const MANIFEST_TIMEOUT: Duration = Duration::from_secs(30);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(600);

/// One downloadable file from the manifest. `url` is already resolved: either
/// an `http(s)://` URL or an absolute local path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateArtifact {
    pub url: String,
    pub sha256: String,
    pub size: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateManifest {
    pub version: String,
    pub notes: Option<String>,
    pub signer: Option<String>,
    pub installer: Option<UpdateArtifact>,
    pub portable: Option<UpdateArtifact>,
}

/// What `check` found: a newer manifest, or nothing to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckOutcome {
    UpToDate { latest: String },
    Available(UpdateManifest),
}

/// `MAJOR.MINOR.PATCH` with an optional `-prerelease` (and ignored `+build`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub prerelease: Option<String>,
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| {
                compare_prerelease(self.prerelease.as_deref(), other.prerelease.as_deref())
            })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn compare_prerelease(left: Option<&str>, right: Option<&str>) -> Ordering {
    match (left, right) {
        (None, None) => Ordering::Equal,
        // A release is newer than any prerelease of the same numbers.
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(left), Some(right)) => {
            let mut left = left.split('.');
            let mut right = right.split('.');
            loop {
                match (left.next(), right.next()) {
                    (None, None) => return Ordering::Equal,
                    (None, Some(_)) => return Ordering::Less,
                    (Some(_), None) => return Ordering::Greater,
                    (Some(left), Some(right)) => {
                        let ordering = match (left.parse::<u64>(), right.parse::<u64>()) {
                            (Ok(left), Ok(right)) => left.cmp(&right),
                            (Ok(_), Err(_)) => Ordering::Less,
                            (Err(_), Ok(_)) => Ordering::Greater,
                            (Err(_), Err(_)) => left.cmp(right),
                        };
                        if ordering != Ordering::Equal {
                            return ordering;
                        }
                    }
                }
            }
        }
    }
}

pub fn parse_version(text: &str) -> Option<Version> {
    let text = text.trim();
    let text = text.strip_prefix(['v', 'V']).unwrap_or(text);
    let core = text.split('+').next().unwrap_or("");
    let (numbers, prerelease) = match core.split_once('-') {
        Some((numbers, prerelease)) if !prerelease.is_empty() => (numbers, Some(prerelease)),
        Some(_) => return None,
        None => (core, None),
    };
    let mut parts = numbers.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some(Version {
        major,
        minor,
        patch,
        prerelease: prerelease.map(str::to_string),
    })
}

/// `Ordering::Greater` means `candidate` is newer than `current`.
pub fn compare_versions(candidate: &str, current: &str) -> Result<Ordering, String> {
    let candidate = parse_version(candidate)
        .ok_or_else(|| format!("invalid version {candidate:?} (expected MAJOR.MINOR.PATCH)"))?;
    let current =
        parse_version(current).ok_or_else(|| format!("invalid current version {current:?}"))?;
    Ok(candidate.cmp(&current))
}

fn is_http(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

fn file_url_to_path(text: &str) -> Option<PathBuf> {
    if !text.to_ascii_lowercase().starts_with("file://") {
        return None;
    }
    url::Url::parse(text).ok()?.to_file_path().ok()
}

fn manifest_path(source: &str) -> PathBuf {
    file_url_to_path(source).unwrap_or_else(|| PathBuf::from(source))
}

/// Resolve an artifact `url` against the manifest location. The result is an
/// `http(s)://` URL or an absolute local path.
fn resolve_artifact_url(manifest_url: &str, raw: &str) -> Result<String, String> {
    let raw = raw.trim();
    if is_http(raw) {
        return Ok(raw.to_string());
    }
    if let Some(path) = file_url_to_path(raw) {
        return Ok(path.to_string_lossy().into_owned());
    }
    if is_http(manifest_url) {
        let base =
            url::Url::parse(manifest_url).map_err(|error| format!("bad manifest URL: {error}"))?;
        let joined = base
            .join(raw)
            .map_err(|error| format!("bad artifact URL {raw:?}: {error}"))?;
        if joined.scheme() == "file" {
            return joined
                .to_file_path()
                .map(|path| path.to_string_lossy().into_owned())
                .map_err(|_| format!("bad artifact URL {raw:?}"));
        }
        return Ok(joined.to_string());
    }
    let candidate = Path::new(raw);
    if candidate.is_absolute() {
        return Ok(candidate.to_string_lossy().into_owned());
    }
    let base = manifest_path(manifest_url);
    let parent = base.parent().unwrap_or_else(|| Path::new("."));
    Ok(parent.join(candidate).to_string_lossy().into_owned())
}

fn parse_artifact(
    value: Option<&serde_json::Value>,
    field: &str,
    manifest_url: &str,
) -> Result<Option<UpdateArtifact>, String> {
    let Some(value) = value else {
        return Ok(None);
    };
    if value.is_null() {
        return Ok(None);
    }
    let object = value
        .as_object()
        .ok_or_else(|| format!("manifest \"{field}\" must be an object"))?;
    let raw_url = object
        .get("url")
        .and_then(|value| value.as_str())
        .map(str::trim)
        .filter(|url| !url.is_empty())
        .ok_or_else(|| format!("manifest \"{field}\" is missing \"url\""))?;
    let sha256 = object
        .get("sha256")
        .and_then(|value| value.as_str())
        .map(str::trim)
        .ok_or_else(|| format!("manifest \"{field}\" is missing \"sha256\""))?;
    if sha256.len() != 64 || !sha256.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(format!("manifest \"{field}.sha256\" must be 64 hex digits"));
    }
    let size = match object.get("size") {
        None | Some(serde_json::Value::Null) => None,
        Some(value) => Some(
            value
                .as_u64()
                .filter(|size| *size > 0)
                .ok_or_else(|| format!("manifest \"{field}.size\" must be a positive integer"))?,
        ),
    };
    Ok(Some(UpdateArtifact {
        url: resolve_artifact_url(manifest_url, raw_url)?,
        sha256: sha256.to_ascii_lowercase(),
        size,
    }))
}

pub fn parse_manifest(text: &str, manifest_url: &str) -> Result<UpdateManifest, String> {
    let value: serde_json::Value = serde_json::from_str(text.trim_start_matches('\u{FEFF}'))
        .map_err(|error| format!("manifest is not valid JSON: {error}"))?;
    let object = value.as_object().ok_or("manifest must be a JSON object")?;
    let version = object
        .get("version")
        .and_then(|value| value.as_str())
        .map(str::trim)
        .filter(|version| !version.is_empty())
        .ok_or("manifest is missing \"version\"")?
        .to_string();
    if parse_version(&version).is_none() {
        return Err(format!(
            "manifest version {version:?} is not MAJOR.MINOR.PATCH"
        ));
    }
    let notes = match object.get("notes") {
        None | Some(serde_json::Value::Null) => None,
        Some(serde_json::Value::String(text)) if !text.trim().is_empty() => {
            Some(text.trim().to_string())
        }
        Some(serde_json::Value::String(_)) => None,
        Some(_) => return Err("manifest \"notes\" must be a string".to_string()),
    };
    let signer = match object.get("signer") {
        None | Some(serde_json::Value::Null) => None,
        Some(serde_json::Value::String(text)) if text.trim().is_empty() => None,
        Some(serde_json::Value::String(text)) => Some(normalize_signer(text).ok_or_else(|| {
            "manifest \"signer\" must be a 40-character certificate thumbprint".to_string()
        })?),
        Some(_) => return Err("manifest \"signer\" must be a string".to_string()),
    };
    let installer = parse_artifact(object.get("installer"), "installer", manifest_url)?;
    let portable = parse_artifact(object.get("portable"), "portable", manifest_url)?;
    if installer.is_none() && portable.is_none() {
        return Err("manifest has neither \"installer\" nor \"portable\"".to_string());
    }
    Ok(UpdateManifest {
        version,
        notes,
        signer,
        installer,
        portable,
    })
}

fn read_http_body(source: &str, cap: usize, timeout: Duration) -> Result<Vec<u8>, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .build()
        .into();
    let mut response = agent
        .get(source)
        .call()
        .map_err(|error| format!("fetch {source}: {error}"))?;
    let mut reader = response.body_mut().as_reader();
    let mut bytes = Vec::new();
    let mut buffer = [0_u8; READ_CHUNK];
    loop {
        let count = reader
            .read(&mut buffer)
            .map_err(|error| format!("read {source}: {error}"))?;
        if count == 0 {
            return Ok(bytes);
        }
        if bytes.len() + count > cap {
            return Err(format!("{source} is larger than {cap} bytes"));
        }
        bytes.extend_from_slice(&buffer[..count]);
    }
}

/// Where the manifest was read from: an `http(s)://` URL or an absolute local
/// path. Relative artifact URLs resolve against it.
fn manifest_location(source: &str) -> String {
    let source = source.trim();
    if is_http(source) {
        source.to_string()
    } else {
        manifest_path(source).to_string_lossy().into_owned()
    }
}

/// Read the raw manifest text without parsing it; the signature covers the
/// text's parsed JSON, not the URL resolution done by `parse_manifest`.
pub fn fetch_manifest_text(source: &str) -> Result<String, String> {
    let source = source.trim();
    if is_http(source) {
        let bytes = read_http_body(source, MANIFEST_CAP, MANIFEST_TIMEOUT)?;
        String::from_utf8(bytes).map_err(|_| format!("manifest {source} is not UTF-8"))
    } else {
        let path = manifest_path(source);
        fs::read_to_string(&path)
            .map_err(|error| format!("read manifest {}: {error}", path.display()))
    }
}

pub fn fetch_manifest(source: &str) -> Result<UpdateManifest, String> {
    let text = fetch_manifest_text(source)?;
    parse_manifest(&text, &manifest_location(source))
}

/// Compare the manifest against `current_version`; a newer one is `Available`.
pub fn check(source: &str, current_version: &str) -> Result<CheckOutcome, String> {
    check_pinned(source, current_version, None)
}

/// `check` with an app-side signer pin (ADR-313): when `pinned` is set, the
/// manifest must carry the same `signer` before its version is even compared.
pub fn check_pinned(
    source: &str,
    current_version: &str,
    pinned: Option<&str>,
) -> Result<CheckOutcome, String> {
    check_verified(source, current_version, pinned, None)
}

/// `check` with both app-side pins (ADR-313 / ADR-335): `pinned` requires the
/// manifest's `signer` certificate thumbprint, and `public_key` requires the
/// manifest's Ed25519 `signature` to verify against that key. Both are
/// checked before the version is compared or anything is downloaded.
pub fn check_verified(
    source: &str,
    current_version: &str,
    pinned: Option<&str>,
    public_key: Option<&str>,
) -> Result<CheckOutcome, String> {
    let pinned = parse_signer_pin(pinned)?;
    let public_key = parse_public_key_pin(public_key)?;
    let text = fetch_manifest_text(source)?;
    if let Some(public_key) = public_key.as_deref() {
        verify_manifest_signature(&text, public_key)?;
    }
    let manifest = parse_manifest(&text, &manifest_location(source))?;
    resolve_update_signer(&manifest, pinned.as_deref())?;
    match compare_versions(&manifest.version, current_version)? {
        Ordering::Greater => Ok(CheckOutcome::Available(manifest)),
        _ => Ok(CheckOutcome::UpToDate {
            latest: manifest.version,
        }),
    }
}

/// The artifact that fits how this copy runs: `portable` picks the zip,
/// otherwise the installer.
pub fn artifact_for(manifest: &UpdateManifest, portable: bool) -> Option<&UpdateArtifact> {
    if portable {
        manifest.portable.as_ref()
    } else {
        manifest.installer.as_ref()
    }
}

fn is_safe_file_name(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\', ':', '\0'])
}

/// The file name to save an artifact under: the URL's last segment when it is
/// a plain file name, else the caller's fallback.
pub fn artifact_file_name(artifact: &UpdateArtifact, fallback: &str) -> String {
    if is_http(&artifact.url) {
        if let Ok(parsed) = url::Url::parse(&artifact.url)
            && let Some(segment) = parsed
                .path_segments()
                .and_then(|mut parts| parts.next_back())
            && is_safe_file_name(segment)
        {
            return segment.to_string();
        }
    } else if let Some(name) = Path::new(&artifact.url)
        .file_name()
        .and_then(|name| name.to_str())
        && is_safe_file_name(name)
    {
        return name.to_string();
    }
    fallback.to_string()
}

/// Where downloaded artifacts wait: beside the exe in portable mode (same
/// volume as the exe, so the swap is a rename), else under the user data dir.
pub fn staging_dir(portable: Option<&Path>) -> Option<PathBuf> {
    match portable {
        Some(directory) => Some(directory.join("updates")),
        None => crate::app_dirs::user_data_dir().map(|directory| directory.join("updates")),
    }
}

fn hex_digest(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// SHA-256 of a file as lowercase hex, or `None` when it cannot be read.
pub fn sha256_file(path: &Path) -> Option<String> {
    let mut file = File::open(path).ok()?;
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; READ_CHUNK];
    loop {
        let count = file.read(&mut buffer).ok()?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
    }
    Some(hex_digest(&hasher.finalize()))
}

fn stream_into(artifact: &UpdateArtifact, part: &Path) -> Result<(u64, String), String> {
    let mut sink =
        File::create(part).map_err(|error| format!("create {}: {error}", part.display()))?;
    let mut hasher = Sha256::new();
    let mut written: u64 = 0;
    {
        let mut pump = |reader: &mut dyn Read| -> Result<(), String> {
            let mut buffer = [0_u8; READ_CHUNK];
            loop {
                let count = reader
                    .read(&mut buffer)
                    .map_err(|error| format!("download {}: {error}", artifact.url))?;
                if count == 0 {
                    return Ok(());
                }
                written += count as u64;
                if let Some(size) = artifact.size
                    && written > size
                {
                    return Err(format!(
                        "download is larger than the manifest size ({size} bytes)"
                    ));
                }
                hasher.update(&buffer[..count]);
                sink.write_all(&buffer[..count])
                    .map_err(|error| format!("write {}: {error}", part.display()))?;
            }
        };
        if is_http(&artifact.url) {
            let agent: ureq::Agent = ureq::Agent::config_builder()
                .timeout_global(Some(DOWNLOAD_TIMEOUT))
                .build()
                .into();
            let mut response = agent
                .get(&artifact.url)
                .call()
                .map_err(|error| format!("download {}: {error}", artifact.url))?;
            let mut reader = response.body_mut().as_reader();
            pump(&mut reader)?;
        } else {
            let mut file = File::open(&artifact.url)
                .map_err(|error| format!("open {}: {error}", artifact.url))?;
            pump(&mut file)?;
        }
    }
    sink.flush()
        .map_err(|error| format!("write {}: {error}", part.display()))?;
    Ok((written, hex_digest(&hasher.finalize())))
}

/// Download (or reuse a cached copy) and check size + SHA-256 before the file
/// is moved to its final name. A `.part` file never survives a failure.
pub fn download_and_verify(
    artifact: &UpdateArtifact,
    dest_dir: &Path,
    file_name: &str,
) -> Result<PathBuf, String> {
    if !is_safe_file_name(file_name) {
        return Err(format!("invalid update file name {file_name:?}"));
    }
    fs::create_dir_all(dest_dir)
        .map_err(|error| format!("create {}: {error}", dest_dir.display()))?;
    let target = dest_dir.join(file_name);
    if target.is_file() && sha256_file(&target).as_deref() == Some(artifact.sha256.as_str()) {
        return Ok(target);
    }
    let part = dest_dir.join(format!("{file_name}.part"));
    let _ = fs::remove_file(&part);
    let (size, digest) = match stream_into(artifact, &part) {
        Ok(result) => result,
        Err(error) => {
            let _ = fs::remove_file(&part);
            return Err(error);
        }
    };
    if let Some(expected) = artifact.size
        && size != expected
    {
        let _ = fs::remove_file(&part);
        return Err(format!(
            "size mismatch: manifest says {expected} bytes, got {size}"
        ));
    }
    if digest != artifact.sha256 {
        let _ = fs::remove_file(&part);
        return Err(format!(
            "sha256 mismatch: manifest says {}, got {digest}",
            artifact.sha256
        ));
    }
    if target.exists() {
        let _ = fs::remove_file(&target);
    }
    fs::rename(&part, &target)
        .map_err(|error| format!("move {} into place: {error}", part.display()))?;
    Ok(target)
}

fn extract_portable_entry(zip_path: &Path, entry_name: &str, dest: &Path) -> Result<(), String> {
    let file =
        File::open(zip_path).map_err(|error| format!("open {}: {error}", zip_path.display()))?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|error| format!("read {}: {error}", zip_path.display()))?;
    let mut entry = archive
        .by_name(entry_name)
        .map_err(|_| format!("{} does not contain {entry_name}", zip_path.display()))?;
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("create {}: {error}", parent.display()))?;
    }
    let mut out =
        File::create(dest).map_err(|error| format!("create {}: {error}", dest.display()))?;
    std::io::copy(&mut entry, &mut out)
        .map_err(|error| format!("extract {entry_name}: {error}"))?;
    out.flush()
        .map_err(|error| format!("write {}: {error}", dest.display()))?;
    Ok(())
}

/// Copy `ngy-rust-agent.exe` out of the portable zip to `dest`.
pub fn extract_portable_exe(zip_path: &Path, dest: &Path) -> Result<(), String> {
    extract_portable_entry(zip_path, EXE_NAME, dest)
}

/// Copy `README.md` out of the portable zip to `dest`.
pub fn extract_portable_readme(zip_path: &Path, dest: &Path) -> Result<(), String> {
    extract_portable_entry(zip_path, README_NAME, dest)
}

/// Portable replacement: rename the running exe out of the way, move the
/// staged exe in, and give the old path back. Windows lets a running exe be
/// renamed (only deleted/overwritten is refused), which is what makes this
/// work without a helper process for the swap itself.
pub fn swap_portable_exe(current_exe: &Path, staged: &Path) -> Result<PathBuf, String> {
    let old = old_exe_path(current_exe);
    if old.exists() {
        fs::remove_file(&old).map_err(|error| format!("remove {}: {error}", old.display()))?;
    }
    fs::rename(current_exe, &old)
        .map_err(|error| format!("rename {}: {error}", current_exe.display()))?;
    if let Err(error) = fs::rename(staged, current_exe) {
        let _ = fs::rename(&old, current_exe);
        return Err(format!("replace {}: {error}", current_exe.display()));
    }
    Ok(old)
}

/// Put the updated README in place (same directory, so rename replaces it).
pub fn replace_portable_readme(current: &Path, staged: &Path) -> Result<(), String> {
    fs::rename(staged, current).map_err(|error| format!("replace {}: {error}", current.display()))
}

fn restore_portable_exe(current_exe: &Path, old_exe: &Path) -> Result<(), String> {
    fs::remove_file(current_exe)
        .map_err(|error| format!("remove {}: {error}", current_exe.display()))?;
    fs::rename(old_exe, current_exe)
        .map_err(|error| format!("restore {}: {error}", current_exe.display()))
}

fn ps_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

/// PowerShell that waits for `pid` to exit and then starts `exe` again.
pub fn relaunch_helper_script(pid: u32, exe: &Path) -> String {
    format!(
        "$ErrorActionPreference = 'SilentlyContinue'\n\
         Wait-Process -Id {pid} -ErrorAction SilentlyContinue\n\
         if (Test-Path -LiteralPath {exe}) {{ Start-Process -FilePath {exe} }}",
        exe = ps_quote(&exe.to_string_lossy())
    )
}

/// PowerShell that waits for this process to exit, runs the Inno Setup
/// installer silently (`UsePreviousPrivileges` / `UsePreviousAppDir` are on by
/// default, so it upgrades the same directory in the same mode), waits for an
/// elevated relaunch to finish too, then starts `exe` again.
pub fn installer_helper_script(pid: u32, setup: &Path, exe: &Path) -> String {
    let setup_name = setup
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or("setup");
    format!(
        "$ErrorActionPreference = 'SilentlyContinue'\n\
         Wait-Process -Id {pid} -ErrorAction SilentlyContinue\n\
         Start-Process -FilePath {setup} -ArgumentList '/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART' -Wait\n\
         while (Get-Process -Name {name} -ErrorAction SilentlyContinue) {{ Start-Sleep -Milliseconds 300 }}\n\
         if (Test-Path -LiteralPath {exe}) {{ Start-Process -FilePath {exe} }}",
        setup = ps_quote(&setup.to_string_lossy()),
        name = ps_quote(setup_name),
        exe = ps_quote(&exe.to_string_lossy())
    )
}

/// Start the detached PowerShell helper (hidden console, no inherited pipes).
#[cfg(windows)]
pub fn spawn_helper(script: &str) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-WindowStyle",
            "Hidden",
            "-Command",
            script,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("start update helper: {error}"))
}

#[cfg(not(windows))]
pub fn spawn_helper(_script: &str) -> Result<(), String> {
    Err("automatic update is only supported on Windows".to_string())
}
