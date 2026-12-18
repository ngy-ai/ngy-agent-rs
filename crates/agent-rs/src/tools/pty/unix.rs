//! POSIX pseudo terminal: `libc::openpty` plus a `Command` whose three standard
//! streams are the slave end. The child gets its own process group but no
//! controlling terminal, matching the source's refusal to use `preexec_fn`.

use super::{DEFAULT_COLS, DEFAULT_ROWS, PtyError, PtyProcess, PtySink};
use crate::tools::process_group::ProcessTree;
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read};
use std::os::fd::{AsRawFd, FromRawFd, RawFd};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

pub(super) fn spawn(
    argv: &[String],
    cwd: &Path,
    env: &HashMap<String, String>,
    sink: PtySink,
) -> Result<PtyProcess, PtyError> {
    if argv.is_empty() {
        return Err(PtyError::new(
            "The command could not be attached to a pseudo terminal: empty argv",
            "tty_spawn_failed",
        ));
    }
    let mut master: RawFd = -1;
    let mut slave: RawFd = -1;
    let name: *mut libc::c_char = std::ptr::null_mut();
    let termios = std::ptr::null::<libc::termios>() as *mut libc::termios;
    let winsize = std::ptr::null::<libc::winsize>() as *mut libc::winsize;
    let opened = unsafe { libc::openpty(&mut master, &mut slave, name, termios, winsize) };
    if opened != 0 {
        return Err(PtyError::new(
            format!(
                "The command could not be attached to a pseudo terminal: {}",
                io::Error::last_os_error()
            ),
            "tty_spawn_failed",
        ));
    }
    let window = libc::winsize {
        ws_row: DEFAULT_ROWS,
        ws_col: DEFAULT_COLS,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    unsafe {
        let _ = libc::ioctl(master, libc::TIOCSWINSZ as _, &window);
    }
    let slave_file = unsafe { File::from_raw_fd(slave) };
    let stdin = match slave_file.try_clone() {
        Ok(stdin) => stdin,
        Err(error) => {
            unsafe {
                libc::close(master);
            }
            return Err(spawn_error(&error));
        }
    };
    let stdout = match slave_file.try_clone() {
        Ok(stdout) => stdout,
        Err(error) => {
            unsafe {
                libc::close(master);
            }
            return Err(spawn_error(&error));
        }
    };
    let mut command = Command::new(&argv[0]);
    command
        .args(&argv[1..])
        .current_dir(cwd)
        .env_clear()
        .envs(env)
        .stdin(Stdio::from(stdin))
        .stdout(Stdio::from(stdout))
        .stderr(Stdio::from(slave_file))
        .process_group(0);
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            unsafe {
                libc::close(master);
            }
            return Err(spawn_error(&error));
        }
    };
    let pid = child.id();
    let master = Arc::new(unsafe { File::from_raw_fd(master) });
    let output_size = Arc::new(AtomicUsize::new(0));
    let pump_done = Arc::new(AtomicBool::new(false));
    let closing = Arc::new(AtomicBool::new(false));
    let pump_handle = {
        let master = master.clone();
        let sink = sink.clone();
        let output_size = output_size.clone();
        let pump_done = pump_done.clone();
        let closing = closing.clone();
        thread::Builder::new()
            .name("exec-pty-reader".to_string())
            .spawn(move || {
                let fd = master.as_raw_fd();
                while !closing.load(Ordering::SeqCst) {
                    let mut poll_fd = libc::pollfd {
                        fd,
                        events: libc::POLLIN,
                        revents: 0,
                    };
                    let ready = unsafe { libc::poll(&mut poll_fd, 1, 50) };
                    if ready < 0 {
                        let error = io::Error::last_os_error();
                        if error.kind() == io::ErrorKind::Interrupted {
                            continue;
                        }
                        break;
                    }
                    if ready == 0 {
                        continue;
                    }
                    if poll_fd.revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR) == 0 {
                        continue;
                    }
                    let mut buffer = [0u8; 4096];
                    let mut file = &*master;
                    match file.read(&mut buffer) {
                        Ok(0) => break,
                        Ok(count) => {
                            sink.write(&buffer[..count]);
                            output_size.fetch_add(count, Ordering::SeqCst);
                        }
                        Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                        Err(error) if error.kind() == io::ErrorKind::WouldBlock => continue,
                        Err(_) => break,
                    }
                }
                pump_done.store(true, Ordering::SeqCst);
            })
    };
    let pump = match pump_handle {
        Ok(handle) => handle,
        Err(error) => {
            let _ = child.kill();
            return Err(spawn_error(&error));
        }
    };
    Ok(PtyProcess {
        pid,
        sink,
        output_size,
        pump_done,
        closing,
        released: AtomicBool::new(false),
        pump: Mutex::new(Some(pump)),
        exit_code: Mutex::new(None),
        tree: Mutex::new(ProcessTree::attach(pid)),
        master,
        child: Mutex::new(Some(child)),
    })
}

pub(super) fn poll(process: &PtyProcess) -> Option<i32> {
    let mut guard = process
        .child
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let Some(child) = guard.as_mut() else {
        return *process
            .exit_code
            .lock()
            .unwrap_or_else(|error| error.into_inner());
    };
    match child.try_wait() {
        Ok(Some(status)) => {
            let code = status
                .code()
                .or_else(|| status.signal().map(|signal| -signal))
                .unwrap_or(-1);
            *process
                .exit_code
                .lock()
                .unwrap_or_else(|error| error.into_inner()) = Some(code);
            Some(code)
        }
        Ok(None) => None,
        Err(_) => Some(-1),
    }
}

fn spawn_error(error: &io::Error) -> PtyError {
    PtyError::new(
        format!("The command could not be attached to a pseudo terminal: {error}"),
        "tty_spawn_failed",
    )
}
