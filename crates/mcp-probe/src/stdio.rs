//! One MCP server process, spoken to over stdio, from `agent/mcp/stdio.py`.
//! The process is kept out of the user's face, its stderr tail explains startup
//! failures, and closing ends the whole process tree.

use std::collections::VecDeque;
use std::env;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::jsonrpc::{decode_message, encode_message};
use crate::polling::{self, PollingTransport};
use crate::{McpError, McpSession};

const STDERR_LINES: usize = 40;
const TERMINATE_GRACE_SECONDS: u64 = 1;
const STDERR_DRAIN_MILLIS: u64 = 50;

pub struct StdioSession {
    command: String,
    process: Option<Child>,
    stdin: Option<ChildStdin>,
    inbox: Option<Receiver<Option<String>>>,
    stderr_tail: Arc<Mutex<VecDeque<String>>>,
    next_id: u64,
}

impl StdioSession {
    pub fn new(command: String) -> Self {
        Self {
            command,
            process: None,
            stdin: None,
            inbox: None,
            stderr_tail: Arc::new(Mutex::new(VecDeque::with_capacity(STDERR_LINES))),
            next_id: 0,
        }
    }

    fn stderr_text(&self) -> String {
        let tail = self
            .stderr_tail
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let text = tail
            .iter()
            .filter(|line| !line.trim().is_empty())
            .cloned()
            .collect::<Vec<_>>()
            .join("\n");
        if text.is_empty() {
            String::new()
        } else {
            format!("\nstderr:\n{text}")
        }
    }

    fn send_line(&mut self, line: &str) -> Result<(), McpError> {
        let outcome = {
            let Some(stdin) = self.stdin.as_mut() else {
                return Err(McpError::session("The MCP server is not running."));
            };
            stdin
                .write_all(line.as_bytes())
                .and_then(|()| stdin.write_all(b"\n"))
                .and_then(|()| stdin.flush())
        };
        if let Err(error) = outcome {
            return Err(McpError::session(format!(
                "The MCP server stopped accepting input: {error}{}",
                self.stderr_text()
            )));
        }
        Ok(())
    }
}

impl McpSession for StdioSession {
    fn start(&mut self) -> Result<(), McpError> {
        if self.process.is_some() {
            return Ok(());
        }
        let command_line = self.command.trim().to_string();
        if command_line.is_empty() {
            return Err(McpError::session(
                "The MCP target is empty, so there is no command to run.",
            ));
        }
        let mut command = build_command(&command_line);
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        prepend_command_dir(&mut command, &command_line);
        let mut child = command.spawn().map_err(|error| {
            McpError::session(format!("The MCP command could not be started: {error}"))
        })?;
        let Some(stdin) = child.stdin.take() else {
            let _ = child.kill();
            return Err(McpError::session(
                "The MCP server's pipes could not be opened.",
            ));
        };
        let Some(stdout) = child.stdout.take() else {
            let _ = child.kill();
            return Err(McpError::session(
                "The MCP server's pipes could not be opened.",
            ));
        };
        let stderr = child.stderr.take();
        self.process = Some(child);
        self.stdin = Some(stdin);

        let (sender, receiver) = mpsc::channel::<Option<String>>();
        self.inbox = Some(receiver);
        thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            let mut buffer = Vec::new();
            loop {
                buffer.clear();
                match reader.read_until(b'\n', &mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        let line = String::from_utf8_lossy(&buffer).to_string();
                        if sender.send(Some(line)).is_err() {
                            return;
                        }
                    }
                }
            }
            let _ = sender.send(None);
        });
        if let Some(stderr) = stderr {
            let tail = Arc::clone(&self.stderr_tail);
            thread::spawn(move || {
                let mut reader = BufReader::new(stderr);
                let mut buffer = Vec::new();
                loop {
                    buffer.clear();
                    match reader.read_until(b'\n', &mut buffer) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {
                            let line = String::from_utf8_lossy(&buffer).trim_end().to_string();
                            let mut kept =
                                tail.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                            if kept.len() == STDERR_LINES {
                                kept.pop_front();
                            }
                            kept.push_back(line);
                        }
                    }
                }
            });
        }
        Ok(())
    }

    fn request(
        &mut self,
        method: &str,
        params: Option<Value>,
        timeout: Duration,
    ) -> Result<Value, McpError> {
        polling::request(self, method, params, timeout)
    }

    fn notify(&mut self, method: &str, params: Option<Value>) -> Result<(), McpError> {
        polling::notify(self, method, params)
    }

    fn close(&mut self) {
        self.stdin.take();
        let Some(mut child) = self.process.take() else {
            return;
        };
        terminate_tree(&mut child);
    }
}

impl Drop for StdioSession {
    fn drop(&mut self) {
        self.close();
    }
}

impl PollingTransport for StdioSession {
    fn next_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    fn deliver(&mut self, message: &Value, _timeout: Option<Duration>) -> Result<(), McpError> {
        self.send_line(&encode_message(message))
    }

    fn next_message(&mut self, deadline: Instant, method: &str) -> Result<Value, McpError> {
        let remaining = crate::remaining(deadline);
        if remaining.is_zero() {
            return Err(McpError::session(format!(
                "The MCP server did not answer '{method}' in time.{}",
                self.stderr_text()
            )));
        }
        let Some(inbox) = self.inbox.as_ref() else {
            return Err(McpError::session("The MCP server is not running."));
        };
        match inbox.recv_timeout(remaining) {
            Ok(Some(line)) => decode_message(&line),
            Ok(None) | Err(RecvTimeoutError::Disconnected) => {
                thread::sleep(Duration::from_millis(STDERR_DRAIN_MILLIS));
                Err(McpError::session(format!(
                    "The MCP server exited before answering '{method}'.{}",
                    self.stderr_text()
                )))
            }
            Err(RecvTimeoutError::Timeout) => Err(McpError::session(format!(
                "The MCP server did not answer '{method}' in time.{}",
                self.stderr_text()
            ))),
        }
    }
}

fn first_word(command: &str) -> String {
    let text = command.trim_start();
    if text.is_empty() {
        return String::new();
    }
    if let Some(rest) = text.strip_prefix('"') {
        return match rest.find('"') {
            Some(end) => rest[..end].to_string(),
            None => rest.to_string(),
        };
    }
    text.split_whitespace()
        .next()
        .unwrap_or_default()
        .to_string()
}

fn prepend_command_dir(command: &mut Command, target: &str) {
    let first = first_word(target);
    let Some(directory) = std::path::Path::new(&first)
        .parent()
        .filter(|directory| !directory.as_os_str().is_empty())
    else {
        return;
    };
    let mut parts: Vec<PathBuf> = vec![directory.to_path_buf()];
    parts.extend(env::split_paths(&env::var_os("PATH").unwrap_or_default()));
    if let Ok(joined) = env::join_paths(parts) {
        command.env("PATH", joined);
    }
}

#[cfg(windows)]
fn build_command(target: &str) -> Command {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0200;
    let mut command = Command::new("cmd.exe");
    command.arg("/c").raw_arg(target);
    command.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
    command
}

#[cfg(not(windows))]
fn build_command(target: &str) -> Command {
    let mut parts = split_command(target).into_iter();
    let program = parts.next().unwrap_or_default();
    let mut command = Command::new(program);
    command.args(parts);
    command
}

#[cfg(windows)]
fn terminate_tree(child: &mut Child) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    if child.try_wait().ok().flatten().is_none() {
        let mut killer = Command::new("taskkill");
        killer
            .args(["/F", "/T", "/PID", &child.id().to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW);
        let _ = killer.status();
    }
    let deadline = Instant::now() + Duration::from_secs(TERMINATE_GRACE_SECONDS);
    while Instant::now() < deadline {
        if child.try_wait().ok().flatten().is_some() {
            return;
        }
        thread::sleep(Duration::from_millis(20));
    }
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(not(windows))]
fn terminate_tree(child: &mut Child) {
    if child.try_wait().ok().flatten().is_none() {
        let _ = child.kill();
    }
    let _ = child.wait();
}

/// A POSIX-style split: quotes group, backslash escapes the next character.
#[cfg_attr(windows, allow(dead_code))]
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
                                if matches!(escaped, '"' | '\\' | '$' | '`') {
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
