//! Shell candidate selection and the pipe command spawner.

use std::io::Read;
use std::path::PathBuf;
use std::process::{Child, ChildStderr, ChildStdout, Command, Stdio};

pub(super) fn shell_candidates(command: &str) -> Vec<(&'static str, &'static str, Vec<String>)> {
    let mut candidates: Vec<(&'static str, &'static str, Vec<String>)> = Vec::new();
    #[cfg(windows)]
    {
        candidates.push((
            "powershell",
            "pwsh",
            vec![
                "-NoLogo".to_string(),
                "-NoProfile".to_string(),
                "-NonInteractive".to_string(),
                "-Command".to_string(),
                command.to_string(),
            ],
        ));
        candidates.push((
            "powershell",
            "powershell",
            vec![
                "-NoLogo".to_string(),
                "-NoProfile".to_string(),
                "-NonInteractive".to_string(),
                "-Command".to_string(),
                command.to_string(),
            ],
        ));
        candidates.push(("cmd", "cmd", vec!["/C".to_string(), command.to_string()]));
    }
    #[cfg(not(windows))]
    {
        candidates.push(("posix", "sh", vec!["-c".to_string(), command.to_string()]));
    }
    candidates
}

pub(super) fn spawn_shell(
    command: &str,
    cwd: &PathBuf,
) -> std::io::Result<(Child, ChildStdout, ChildStderr, &'static str, String)> {
    let mut last_error = None;
    for (family, program, args) in shell_candidates(command) {
        let mut builder = Command::new(program);
        builder.args(&args);
        builder
            .current_dir(cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        match builder.spawn() {
            Ok(mut child) => {
                let stdout = child
                    .stdout
                    .take()
                    .ok_or_else(|| std::io::Error::other("stdout pipe was not created"))?;
                let stderr = child
                    .stderr
                    .take()
                    .ok_or_else(|| std::io::Error::other("stderr pipe was not created"))?;
                let description = format!("{program} ({family})");
                return Ok((child, stdout, stderr, family, description));
            }
            Err(error) => last_error = Some(error),
        }
    }
    Err(last_error.unwrap_or_else(|| std::io::Error::other("no shell available")))
}

pub(super) fn read_stream<R: Read>(mut stream: R) -> Vec<u8> {
    let mut buffer = Vec::new();
    let _ = stream.read_to_end(&mut buffer);
    buffer
}
