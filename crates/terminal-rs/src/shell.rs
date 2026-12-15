//! Which shell the terminal runs, and how it is started interactively.

use std::env;
use std::path::{Path, PathBuf};

pub const FAMILY_POWERSHELL: &str = "powershell";
pub const FAMILY_POSIX: &str = "posix";
pub const FAMILY_CMD: &str = "cmd";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shell {
    pub family: &'static str,
    pub executable: String,
    pub display: String,
}

impl Shell {
    /// The argv that starts this shell as a session a human types into: no
    /// one-shot command and no `-NonInteractive`, so the user's profile loads.
    pub fn interactive_argv(&self) -> Vec<String> {
        if self.family == FAMILY_POWERSHELL {
            vec![self.executable.clone(), "-NoLogo".to_string()]
        } else {
            vec![self.executable.clone()]
        }
    }

    pub fn is_posix(&self) -> bool {
        self.family == FAMILY_POSIX
    }
}

/// The shell available on this machine, or `None` when there is none.
pub fn detect_shell() -> Option<Shell> {
    #[cfg(windows)]
    {
        first_available(&windows_candidates())
    }
    #[cfg(target_os = "macos")]
    {
        first_available(&posix_candidates("Darwin"))
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        first_available(&posix_candidates("Linux"))
    }
}

type Candidate = (&'static str, String, &'static str);

fn first_available(candidates: &[Candidate]) -> Option<Shell> {
    for (family, candidate, display) in candidates {
        if let Some(resolved) = which(candidate) {
            return Some(Shell {
                family,
                executable: resolved.to_string_lossy().into_owned(),
                display: display.to_string(),
            });
        }
    }
    None
}

#[cfg(windows)]
fn system_root_shell(parts: &[&str]) -> Option<String> {
    let root = env::var("SystemRoot")
        .or_else(|_| env::var("windir"))
        .unwrap_or_else(|_| r"C:\Windows".to_string());
    let mut path = PathBuf::from(root);
    for part in parts {
        path.push(part);
    }
    if path.exists() {
        Some(path.to_string_lossy().into_owned())
    } else {
        None
    }
}

#[cfg(windows)]
fn windows_candidates() -> Vec<Candidate> {
    let legacy = system_root_shell(&[
        "System32",
        "WindowsPowerShell",
        "v1.0",
        "powershell.exe",
    ]);
    let comspec = env::var("COMSPEC").unwrap_or_else(|_| "cmd.exe".to_string());
    let mut candidates: Vec<Candidate> = vec![(
        FAMILY_POWERSHELL,
        "pwsh".to_string(),
        "pwsh (PowerShell 7+)",
    )];
    if let Some(legacy) = legacy {
        candidates.push((
            FAMILY_POWERSHELL,
            legacy,
            "Windows PowerShell (5.1)",
        ));
    }
    candidates.push((FAMILY_CMD, comspec, "cmd.exe"));
    candidates
}

#[cfg(not(windows))]
fn posix_candidates(system: &str) -> Vec<Candidate> {
    if system == "Darwin" {
        vec![
            (FAMILY_POSIX, "zsh".to_string(), "zsh"),
            (FAMILY_POSIX, "bash".to_string(), "bash"),
            (FAMILY_POSIX, "/bin/sh".to_string(), "sh"),
        ]
    } else {
        vec![
            (FAMILY_POSIX, "bash".to_string(), "bash"),
            (FAMILY_POSIX, "/bin/sh".to_string(), "sh"),
        ]
    }
}

/// Python's `shutil.which`.
fn which(program: &str) -> Option<PathBuf> {
    if program.is_empty() {
        return None;
    }
    let has_separator = program.contains('/') || (cfg!(windows) && program.contains('\\'));
    if has_separator {
        return probe(Path::new(program));
    }
    let path = env::var_os("PATH")?;
    for dir in env::split_paths(&path) {
        if dir.as_os_str().is_empty() {
            continue;
        }
        if let Some(found) = probe(&dir.join(program)) {
            return Some(found);
        }
    }
    None
}

fn probe(candidate: &Path) -> Option<PathBuf> {
    if is_executable(candidate) {
        return Some(candidate.to_path_buf());
    }
    #[cfg(windows)]
    {
        let extensions = env::var_os("PATHEXT").unwrap_or_else(|| ".COM;.EXE;.BAT;.CMD".into());
        let text = extensions.to_string_lossy();
        for ext in text.split(';').filter(|ext| !ext.is_empty()) {
            let mut name = candidate.as_os_str().to_os_string();
            name.push(ext);
            let with_ext = PathBuf::from(name);
            if is_executable(&with_ext) {
                return Some(with_ext);
            }
        }
    }
    None
}

fn is_executable(path: &Path) -> bool {
    let Ok(metadata) = path.metadata() else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        metadata.is_file()
    }
}
