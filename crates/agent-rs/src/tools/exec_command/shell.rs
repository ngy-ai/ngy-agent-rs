//! Shell candidate selection and the pipe command spawner.

use std::collections::HashMap;
use std::io::Read;
use std::path::PathBuf;
use std::process::{Child, ChildStderr, ChildStdout, Command, Stdio};

use crate::tools::process_group::{ProcessTree, spawn_with_tree};

pub(super) fn shell_candidates(command: &str) -> Vec<(&'static str, &'static str, Vec<String>)> {
    let mut candidates: Vec<(&'static str, &'static str, Vec<String>)> = Vec::new();
    #[cfg(windows)]
    {
        candidates.push((
            "powershell",
            "pwsh",
            vec![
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
                "-NoProfile".to_string(),
                "-NonInteractive".to_string(),
                "-Command".to_string(),
                command.to_string(),
            ],
        ));
        candidates.push((
            "cmd",
            "cmd",
            vec![
                "/d".to_string(),
                "/s".to_string(),
                "/c".to_string(),
                command.to_string(),
            ],
        ));
    }
    #[cfg(not(windows))]
    {
        candidates.push(("posix", "sh", vec!["-c".to_string(), command.to_string()]));
    }
    candidates
}

pub(super) fn full_argv(program: &str, args: &[String]) -> Vec<String> {
    let mut argv = Vec::with_capacity(args.len() + 1);
    argv.push(program.to_string());
    argv.extend(args.iter().cloned());
    argv
}

pub(super) fn spawn_shell(
    command: &str,
    cwd: &PathBuf,
    env: &HashMap<String, String>,
) -> std::io::Result<(
    Child,
    ChildStdout,
    ChildStderr,
    &'static str,
    String,
    ProcessTree,
)> {
    let mut last_error = None;
    for (family, program, args) in shell_candidates(command) {
        let mut builder = Command::new(program);
        builder.args(&args);
        builder
            .current_dir(cwd)
            .env_clear()
            .envs(env)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        match spawn_with_tree(&mut builder) {
            Ok((mut child, tree)) => {
                let stdout = child
                    .stdout
                    .take()
                    .ok_or_else(|| std::io::Error::other("stdout pipe was not created"))?;
                let stderr = child
                    .stderr
                    .take()
                    .ok_or_else(|| std::io::Error::other("stderr pipe was not created"))?;
                let description = format!("{program} ({family})");
                return Ok((child, stdout, stderr, family, description, tree));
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
