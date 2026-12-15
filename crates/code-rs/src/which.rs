use std::env;
use std::path::{Path, PathBuf};

/// Python's `shutil.which`: the first executable on `PATH` that resolves.
pub fn which(program: &str) -> Option<PathBuf> {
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
        let candidate = dir.join(program);
        if let Some(found) = probe(&candidate) {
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
