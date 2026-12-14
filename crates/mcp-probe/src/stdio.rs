//! The stdio transport: spawn the command, speak newline-delimited JSON-RPC over
//! its pipes, then kill it. Mirrors `agent/mcp/stdio.py`.
//!
//! The source's one Windows shortcut matters here too: on `nt` the whole command
//! line goes through `cmd.exe` instead of being split, because Windows paths
//! (`E:\ai\...`) read as escape sequences to a POSIX splitter and a quoted
//! program path needs the shell's own quoting rules. `.cmd` shims (`npx.cmd`)
//! also refuse to run any other way. Elsewhere the line is split and run
//! directly, which keeps the server a child this process can signal.
//!
//! A spawned server must not flash a console window, so the child gets the same
//! creation flags the source sets (`CREATE_NO_WINDOW` plus a new process group),
//! and the command's own folder goes first on `PATH`: a full-path `npx.cmd` shim
//! calls `node` by name and fails like a broken preset when that folder is not
//! on the search path.

use crate::{
    McpProbeTool,
    jsonrpc_notification, jsonrpc_request, initialize_params, remaining, rpc_result, server_info,
    tools_from,
};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use std::env;
use std::sync::mpsc;

/// End of the stderr tail kept for diagnostics: an `npx` shim that cannot find
/// its package says so on stderr, and that text is the whole answer to "why did
/// it fail". Same bound as the source.
const STDERR_LINES: usize = 40;

pub(crate) fn probe(target: &str, timeout: Duration) -> Result<(crate::ServerInfo, Vec<McpProbeTool>), String> {
    let deadline = Instant::now() + timeout;
    let mut command = build_command(target.trim());
    configure_pipes(&mut command);
    prepend_command_dir(&mut command, target.trim());
    let mut child = command
        .spawn()
        .map_err(|error| format!("Cannot run '{}': {error}", first_word(target)))?;

    let outcome = run_session(&mut child, deadline);
    let _ = child.kill();
    let _ = child.wait();
    outcome
}

/// `cmd.exe /c <line>` on Windows (the line verbatim, quoting and all);
/// the split argv everywhere else.
#[cfg(windows)]
fn build_command(target: &str) -> Command {
    use std::os::windows::process::CommandExt;
    // Same flags the source sets: keep the server out of the user's face and
    // killable as a group.
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0200;
    let mut command = Command::new("cmd.exe");
    command.arg("/c").raw_arg(target);
    command.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
    command
}

#[cfg(not(windows))]
fn build_command(target: &str) -> Command {
    // An empty target is refused before this runs; anything that still splits
    // into nothing fails at spawn with the usual "cannot run" wording.
    let mut parts = split_command(target).into_iter();
    let program = parts.next().unwrap_or_default();
    let mut command = Command::new(program);
    command.args(parts);
    command
}

fn configure_pipes(command: &mut Command) {
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
}

/// The command's own folder first on `PATH`, so a full-path shim finds its
/// runtime. `join_paths` picks the separator per platform.
fn prepend_command_dir(command: &mut Command, target: &str) {
    let first = first_word(target);
    let Some(directory) = Path::new(&first).parent().filter(|dir| !dir.as_os_str().is_empty())
    else {
        return;
    };
    let mut parts: Vec<PathBuf> = vec![directory.to_path_buf()];
    parts.extend(env::split_paths(&env::var_os("PATH").unwrap_or_default()));
    if let Ok(joined) = env::join_paths(&parts) {
        command.env("PATH", joined);
    }
}

/// The first whitespace-delimited word, with its quotes stripped — good enough
/// to name the program in an error and to find the folder for `PATH`.
fn first_word(target: &str) -> String {
    target
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .trim_matches('"')
        .to_string()
}

/// A POSIX-style split: double and single quotes group, a backslash outside
/// quotes escapes the next character. Only the non-Windows build command calls
/// it, but the tests run everywhere, so it is not cfg-gated itself.
#[cfg_attr(windows, allow(dead_code))] // the Windows build hands the whole line to cmd.exe
fn split_command(target: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut chars = target.chars().peekable();
    let mut started = false;
    while let Some(character) = chars.next() {
        match character {
            ' ' | '\t' => {
                if started {
                    parts.push(std::mem::take(&mut current));
                    started = false;
                }
            }
            '\'' => {
                started = true;
                for inner in chars.by_ref() {
                    if inner == '\'' {
                        break;
                    }
                    current.push(inner);
                }
            }
            '"' => {
                started = true;
                while let Some(inner) = chars.next() {
                    match inner {
                        '"' => break,
                        '\\' => {
                            if let Some(escaped) = chars.next() {
                                // Inside double quotes only `\"` and `\\` escape.
                                if escaped == '"' || escaped == '\\' || escaped == '$' || escaped == '`' {
                                    current.push(escaped);
                                } else {
                                    current.push('\\');
                                    current.push(escaped);
                                }
                            }
                        }
                        other => current.push(other),
                    }
                }
            }
            '\\' => {
                started = true;
                if let Some(escaped) = chars.next() {
                    current.push(escaped);
                }
            }
            other => {
                started = true;
                current.push(other);
            }
        }
    }
    if started {
        parts.push(current);
    }
    parts
}

/// One conversation over the pipes: id-carrying requests out, replies in from
/// the reader thread, everything else skipped.
struct Rpc<'a> {
    stdin: ChildStdin,
    inbox: &'a mpsc::Receiver<String>,
    next_id: u64,
}

impl Rpc<'_> {
    fn send(&mut self, message: &Value) -> Result<(), String> {
        let mut line = serde_json::to_string(message)
            .map_err(|error| format!("Cannot encode the MCP request: {error}"))?;
        line.push('\n');
        self.stdin
            .write_all(line.as_bytes())
            .and_then(|()| self.stdin.flush())
            .map_err(|error| format!("The MCP server closed before the request was sent: {error}"))
    }

    fn notify(&mut self, method: &str) -> Result<(), String> {
        self.send(&jsonrpc_notification(method, None))
    }

    /// Send one request and wait for the reply with its id. Lines that are not
    /// JSON (server logs on stdout) and replies to nobody are skipped; only the
    /// budget cuts the wait short.
    fn call(&mut self, method: &str, params: Value, deadline: Instant) -> Result<Value, String> {
        self.next_id += 1;
        let id = self.next_id;
        let params = if params.is_null() { None } else { Some(params) };
        self.send(&jsonrpc_request(id, method, params))?;
        loop {
            let wait = remaining(deadline);
            if wait.is_zero() {
                return Err(format!(
                    "The MCP server did not answer '{method}' within the budget."
                ));
            }
            let line = self
                .inbox
                .recv_timeout(wait)
                .map_err(|_| format!("The MCP server did not answer '{method}' within the budget."))?;
            let Ok(message) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if message.get("id").and_then(Value::as_u64) != Some(id) {
                continue;
            }
            return rpc_result(&message, id);
        }
    }
}

/// Spawn the readers, run the handshake, ask for the tools, tear the process
/// down either way. The child is killed after `run_session` returns, success or
/// not — a probe leaves nothing running.
fn run_session(child: &mut Child, deadline: Instant) -> Result<(crate::ServerInfo, Vec<McpProbeTool>), String> {
    let stdin = child
        .stdin
        .take()
        .ok_or_else(|| "The MCP server's stdin could not be captured.".to_string())?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "The MCP server's stdout could not be captured.".to_string())?;
    let stderr = child.stderr.take();

    let (sender, inbox) = mpsc::channel::<String>();
    thread::spawn(move || {
        let reader = BufReader::new(stdout);
        for line in reader.lines().map_while(Result::ok) {
            if sender.send(line).is_err() {
                break;
            }
        }
    });

    let tail: Arc<Mutex<VecDeque<String>>> = Arc::new(Mutex::new(VecDeque::with_capacity(STDERR_LINES)));
    if let Some(stderr) = stderr {
        let tail = Arc::clone(&tail);
        thread::spawn(move || {
            let reader = BufReader::new(stderr);
            for line in reader.lines().map_while(Result::ok) {
                let mut kept = tail.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                if kept.len() == STDERR_LINES {
                    kept.pop_front();
                }
                kept.push_back(line);
                // The guard drops at the end of the iteration; the tail is only
                // read once, when the probe is already over.
            }
        });
    }

    let mut rpc = Rpc {
        stdin,
        inbox: &inbox,
        next_id: 0,
    };
    handshake_and_list_tools(&mut rpc, deadline, &tail)
}

fn handshake_and_list_tools(
    rpc: &mut Rpc,
    deadline: Instant,
    stderr_tail: &Arc<Mutex<VecDeque<String>>>,
) -> Result<(crate::ServerInfo, Vec<McpProbeTool>), String> {
    let result = rpc
        .call("initialize", initialize_params(), deadline)
        .map_err(|error| with_stderr_tail(error, stderr_tail))?;
    let server = server_info(&result)?;
    // The server only speaks fully after this notification (the spec's own
    // sequencing); nothing replies to it, so nothing is awaited.
    rpc.notify("notifications/initialized")?;
    let result = rpc
        .call("tools/list", json!({}), deadline)
        .map_err(|error| with_stderr_tail(error, stderr_tail))?;
    Ok((server, tools_from(&result)))
}

/// A failed handshake quotes the server's stderr tail when there is one: an
/// `npx` shim that cannot find its package says so there, and that line is the
/// actual answer to "why".
fn with_stderr_tail(error: String, tail: &Arc<Mutex<VecDeque<String>>>) -> String {
    let kept = tail.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if kept.is_empty() {
        return error;
    }
    format!("{error}\n{}", kept.iter().cloned().collect::<Vec<_>>().join("\n"))
}

#[cfg(test)]
mod split_tests {
    use super::split_command;

    #[test]
    fn quoted_program_and_arguments() {
        assert_eq!(
            split_command(r#""a b/c d" -y pkg"#),
            vec!["a b/c d", "-y", "pkg"]
        );
    }

    #[test]
    fn backslash_escapes_outside_quotes() {
        assert_eq!(split_command(r"echo a\\b"), vec!["echo", r"a\b"]);
    }

    #[test]
    fn single_quotes_group_without_escapes() {
        assert_eq!(split_command("sh -c 'echo one two'"), vec!["sh", "-c", "echo one two"]);
    }

    #[test]
    fn plain_words_split_on_any_whitespace() {
        assert_eq!(
            split_command("  npx\t-y  @modelcontextprotocol/server-everything "),
            vec!["npx", "-y", "@modelcontextprotocol/server-everything"]
        );
    }
}
