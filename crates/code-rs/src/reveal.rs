//! "Show in the file manager": the one action that reaches outside the folder.
//!
//! Windows is a command *line*, not an argv: `explorer` only parses
//! `/select,"<path>"` while the quotes survive.

use std::path::Path;
use std::process::{Command, Stdio};

use crate::paths::resolve_in_workspace;
use crate::CodeError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RevealCommand {
    /// `explorer /select,"<path>"`, handed to `CreateProcess` untouched.
    WindowsLine(String),
    /// `open -R <path>` on macOS, `xdg-open <parent>` elsewhere.
    Argv(Vec<String>),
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
    if !target.exists() {
        return Err(CodeError::not_found("File not found."));
    }
    let command = reveal_command(&target);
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
