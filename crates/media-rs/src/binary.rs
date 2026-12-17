//! Locate ffmpeg / ffprobe and run them without a console window.
//!
//! Lookup order: `FFMPEG_PATH` / `FFPROBE_PATH`, the executable's own folder
//! (and `ffmpeg/` beneath it), the sibling of the other binary when one was
//! overridden, `PATH`, then the usual Windows install folders.

use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn ffmpeg_path() -> Option<PathBuf> {
    binary("ffmpeg")
}

pub fn ffprobe_path() -> Option<PathBuf> {
    binary("ffprobe")
}

pub(crate) fn no_window(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Same flag the terminal and reveal code use: never flash a console
        // window while probing or decoding.
        command.creation_flags(0x0800_0000);
    }
    #[cfg(not(windows))]
    let _ = command;
}

fn exe_name(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    }
}

fn binary(name: &str) -> Option<PathBuf> {
    let override_key = format!("{}_PATH", name.to_ascii_uppercase());
    if let Ok(value) = env::var(&override_key) {
        let value = value.trim();
        if !value.is_empty() {
            let candidate = PathBuf::from(value);
            return candidate.is_file().then_some(candidate);
        }
    }

    // A bundled pair is kept together: if one half was pointed at explicitly,
    // look for the other half beside it before searching PATH.
    let sibling_key = if name == "ffprobe" {
        "FFMPEG_PATH"
    } else {
        "FFPROBE_PATH"
    };
    if let Ok(value) = env::var(sibling_key) {
        let value = value.trim();
        if !value.is_empty() {
            let other = PathBuf::from(value);
            if let Some(dir) = other.parent()
                && let Some(found) = probe(dir.join(exe_name(name)))
            {
                return Some(found);
            }
        }
    }

    if let Ok(exe) = env::current_exe()
        && let Some(dir) = exe.parent()
    {
        for candidate in [
            dir.join(exe_name(name)),
            dir.join("ffmpeg").join(exe_name(name)),
        ] {
            if let Some(found) = probe(candidate) {
                return Some(found);
            }
        }
    }

    if let Some(found) = which(name) {
        return Some(found);
    }

    #[cfg(windows)]
    {
        for base in [
            "C:/ffmpeg/bin",
            "C:/Program Files/ffmpeg/bin",
            "D:/ffmpeg/bin",
        ] {
            if let Some(found) = probe(Path::new(base).join(exe_name(name))) {
                return Some(found);
            }
        }
    }

    None
}

fn which(program: &str) -> Option<PathBuf> {
    let path = env::var_os("PATH")?;
    for dir in env::split_paths(&path) {
        if dir.as_os_str().is_empty() {
            continue;
        }
        if let Some(found) = probe(dir.join(program)) {
            return Some(found);
        }
    }
    None
}

fn probe(candidate: PathBuf) -> Option<PathBuf> {
    if candidate.is_file() {
        return Some(candidate);
    }
    #[cfg(windows)]
    {
        let extensions = env::var_os("PATHEXT").unwrap_or_else(|| ".COM;.EXE;.BAT;.CMD".into());
        let text = extensions.to_string_lossy();
        let has_extension = candidate.extension().and_then(|ext| ext.to_str()).is_some();
        if !has_extension {
            for ext in text.split(';').filter(|ext| !ext.is_empty()) {
                let mut name = candidate.as_os_str().to_os_string();
                name.push(ext);
                let with_ext = PathBuf::from(name);
                if with_ext.is_file() {
                    return Some(with_ext);
                }
            }
        }
    }
    None
}
