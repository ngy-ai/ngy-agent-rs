//! "Show in the file manager": the one action that reaches outside the folder.
//!
//! Windows is a command *line*, not an argv: `explorer` only parses
//! `/select,"<path>"` while the quotes survive.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::CodeError;
use crate::paths::resolve_in_workspace;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RevealCommand {
    /// `explorer /select,"<path>"`, handed to `CreateProcess` untouched.
    WindowsLine(String),
    /// `open -R <path>` on macOS, `xdg-open <parent>` elsewhere.
    Argv(Vec<String>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenCommand {
    /// `start "" "<path>"`, handed to `cmd /C` as one raw argument.
    WindowsStart(String),
    /// `open <path>` on macOS, `xdg-open <path>` elsewhere.
    Argv(Vec<String>),
}

/// The platform's "play / open with the default application" command.
pub fn open_command(target: &Path) -> OpenCommand {
    if cfg!(windows) {
        OpenCommand::WindowsStart(format!("\"\" \"{}\"", target.display()))
    } else if cfg!(target_os = "macos") {
        OpenCommand::Argv(vec![
            "open".to_string(),
            target.to_string_lossy().into_owned(),
        ])
    } else {
        OpenCommand::Argv(vec![
            "xdg-open".to_string(),
            target.to_string_lossy().into_owned(),
        ])
    }
}

/// Open one file with the association registered in the OS. The window has no
/// media decoder of its own, so audio / video play in the user's player.
pub fn open_in_default_app(root: &Path, path: &str) -> Result<(), CodeError> {
    let target = resolve_in_workspace(root, path)?;
    open_resolved_in_default_app(&target)
}

/// 工作区外文件的系统默认程序打开（ADR-181）：只在用户确认打开后调用，
/// 路径必须是窗口记下的绝对写法。
pub fn open_absolute_in_default_app(path: &str) -> Result<(), CodeError> {
    let target = crate::paths::resolve_absolute_path(path)?;
    open_resolved_in_default_app(&target)
}

fn open_resolved_in_default_app(target: &Path) -> Result<(), CodeError> {
    if !target.is_file() {
        return Err(CodeError::not_found("File not found."));
    }
    launch_default_app(target)
}

/// Hand `target` to `cmd /C start` (Windows) / `open` / `xdg-open`.
fn launch_default_app(target: &Path) -> Result<(), CodeError> {
    match open_command(target) {
        OpenCommand::WindowsStart(argument) => {
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                let spawned = Command::new("cmd")
                    .arg("/C")
                    .arg("start")
                    .raw_arg(argument)
                    .creation_flags(0x0800_0000)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn();
                if let Err(error) = spawned {
                    return Err(CodeError::internal(format!(
                        "Cannot open the file: {error}"
                    )));
                }
            }
            #[cfg(not(windows))]
            {
                let _ = argument;
            }
        }
        OpenCommand::Argv(argv) => {
            if let Some((program, args)) = argv.split_first() {
                let mut command = Command::new(program);
                command
                    .args(args)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null());
                #[cfg(unix)]
                {
                    use std::os::unix::process::CommandExt;
                    command.process_group(0);
                }
                if let Err(error) = command.spawn() {
                    return Err(CodeError::internal(format!(
                        "Cannot open the file: {error}"
                    )));
                }
            }
        }
    }
    Ok(())
}

/// Open an `http://`, `https://` or `mailto:` link in whatever the OS associates
/// with that scheme. A previewed document's absolute links went to a new browser
/// tab in the web console; the window hands them to the system default program.
///
/// Anything else is refused before spawning: the HTML comes from a workspace file
/// and must not reach `cmd /C start` with `javascript:` or quotes.
pub fn open_url_in_default_app(href: &str) -> Result<(), CodeError> {
    let url = href.trim();
    let lower = url.to_ascii_lowercase();
    let scheme_ok = lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("mailto:");
    if !scheme_ok
        || url
            .chars()
            .any(|ch| ch.is_whitespace() || ch.is_control() || ch == '"')
    {
        return Err(CodeError::bad_request("Unsupported link."));
    }
    launch_default_app(Path::new(url))
}

/// Write the previewed HTML to a fresh temp file and open it with the browser
/// registered for `.html`: 源 `openHtmlPreviewTab` 的桌面等价——同一份缓冲区内容
/// 交给浏览器自己的标签页去读。每次点击换一个文件名，免得浏览器按 URL 缓存到
/// 上一份；临时文件留在系统临时目录里由系统清理。
pub fn open_html_preview_in_default_app(html: &str) -> Result<(), CodeError> {
    let target = write_html_preview_file(html)?;
    launch_default_app(&target)
}

/// The temp `.html` file the browser-preview action opens. Split out so tests can
/// check the bytes without launching a browser.
pub fn write_html_preview_file(html: &str) -> Result<PathBuf, CodeError> {
    static NEXT_ID: AtomicU64 = AtomicU64::new(1);
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let path =
        std::env::temp_dir().join(format!("ngy-code-preview-{}-{id}.html", std::process::id()));
    std::fs::write(&path, html)
        .map_err(|error| CodeError::internal(format!("Cannot write the preview: {error}")))?;
    Ok(path)
}

/// The platform's "show me this file" command.
pub fn reveal_command(target: &Path) -> RevealCommand {
    if cfg!(windows) {
        RevealCommand::WindowsLine(format!("explorer /select,\"{}\"", target.display()))
    } else if cfg!(target_os = "macos") {
        RevealCommand::Argv(vec![
            "open".to_string(),
            "-R".to_string(),
            target.to_string_lossy().into_owned(),
        ])
    } else {
        RevealCommand::Argv(vec![
            "xdg-open".to_string(),
            target
                .parent()
                .unwrap_or(target)
                .to_string_lossy()
                .into_owned(),
        ])
    }
}

/// Open the OS file manager on one file.
pub fn reveal_in_file_manager(root: &Path, path: &str) -> Result<(), CodeError> {
    let target = resolve_in_workspace(root, path)?;
    reveal_resolved_in_file_manager(&target)
}

/// 工作区外文件的「在文件管理器中显示」（ADR-181）。
pub fn reveal_absolute_in_file_manager(path: &str) -> Result<(), CodeError> {
    let target = crate::paths::resolve_absolute_path(path)?;
    reveal_resolved_in_file_manager(&target)
}

fn reveal_resolved_in_file_manager(target: &Path) -> Result<(), CodeError> {
    if !target.exists() {
        return Err(CodeError::not_found("File not found."));
    }
    let command = reveal_command(target);
    match command {
        RevealCommand::WindowsLine(line) => {
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                let argument = line
                    .strip_prefix("explorer")
                    .unwrap_or(&line)
                    .trim_start()
                    .to_string();
                let spawned = Command::new("explorer")
                    .raw_arg(argument)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn();
                if let Err(error) = spawned {
                    return Err(CodeError::internal(format!(
                        "Cannot open the file manager: {error}"
                    )));
                }
            }
            #[cfg(not(windows))]
            {
                let _ = line;
            }
        }
        RevealCommand::Argv(argv) => {
            if let Some((program, args)) = argv.split_first() {
                let mut command = Command::new(program);
                command
                    .args(args)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null());
                #[cfg(unix)]
                {
                    use std::os::unix::process::CommandExt;
                    command.process_group(0);
                }
                if let Err(error) = command.spawn() {
                    return Err(CodeError::internal(format!(
                        "Cannot open the file manager: {error}"
                    )));
                }
            }
        }
    }
    Ok(())
}
