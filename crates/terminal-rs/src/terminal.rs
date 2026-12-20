//! One child process attached to a pseudo terminal.
//!
//! Windows drives ConPTY directly (`CreatePseudoConsole` + a pseudoconsole
//! pseudo-attribute on `CreateProcessW`). Output is read on a background thread
//! into a channel the GUI polls; input, resize and teardown stay on the caller.

use std::collections::HashMap;
use std::path::Path;
use std::sync::mpsc::Receiver;
use std::time::Duration;

/// One event from the terminal's background reader.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PtyEvent {
    Output(Vec<u8>),
    Closed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalError {
    pub message: String,
    pub reason: &'static str,
}

impl TerminalError {
    pub fn new(message: impl Into<String>, reason: &'static str) -> Self {
        Self {
            message: message.into(),
            reason,
        }
    }
}

impl std::fmt::Display for TerminalError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for TerminalError {}

pub struct Terminal {
    #[cfg(windows)]
    inner: windows_impl::Inner,
    #[cfg(not(windows))]
    _private: (),
    receiver: Receiver<PtyEvent>,
}

// The handles are kernel object handles with no thread affinity; moving the
// terminal to a background executor is safe as long as access is serialized.
unsafe impl Send for Terminal {}

impl Terminal {
    /// Start `argv` attached to a fresh pseudo terminal.
    pub fn spawn(
        argv: &[String],
        cwd: &Path,
        env: &HashMap<String, String>,
        rows: u16,
        cols: u16,
    ) -> Result<Self, TerminalError> {
        if argv.is_empty() {
            return Err(TerminalError::new(
                "The command could not be attached to a ConPTY: empty argv",
                "tty_spawn_failed",
            ));
        }
        #[cfg(windows)]
        {
            let (inner, receiver) = windows_impl::spawn(argv, cwd, env, rows, cols, false)?;
            Ok(Self { inner, receiver })
        }
        #[cfg(not(windows))]
        {
            let _ = (cwd, env, rows, cols);
            Err(TerminalError::new(
                "This platform has no pseudo terminal in this port.",
                "tty_unavailable",
            ))
        }
    }

    /// Start `argv` attached to a fresh pseudo terminal with its main thread
    /// suspended, so the caller can put the process in a Job Object before it
    /// runs and then call [`Terminal::resume`]. On non-Windows this is the same
    /// as [`Terminal::spawn`].
    pub fn spawn_suspended(
        argv: &[String],
        cwd: &Path,
        env: &HashMap<String, String>,
        rows: u16,
        cols: u16,
    ) -> Result<Self, TerminalError> {
        if argv.is_empty() {
            return Err(TerminalError::new(
                "The command could not be attached to a ConPTY: empty argv",
                "tty_spawn_failed",
            ));
        }
        #[cfg(windows)]
        {
            let (inner, receiver) = windows_impl::spawn(argv, cwd, env, rows, cols, true)?;
            Ok(Self { inner, receiver })
        }
        #[cfg(not(windows))]
        {
            let _ = (cwd, env, rows, cols);
            Err(TerminalError::new(
                "This platform has no pseudo terminal in this port.",
                "tty_unavailable",
            ))
        }
    }

    /// Resume a process created by [`Terminal::spawn_suspended`]. Calling this
    /// on a terminal that is already running is a no-op.
    pub fn resume(&mut self) -> Result<(), TerminalError> {
        #[cfg(windows)]
        {
            self.inner.resume()
        }
        #[cfg(not(windows))]
        {
            Ok(())
        }
    }

    /// Send keyboard bytes to the shell, translating line feeds on Windows.
    pub fn write(&mut self, data: &[u8]) -> Result<(), TerminalError> {
        #[cfg(windows)]
        {
            let payload = crate::normalize_windows_input(data);
            self.inner.write(&payload)
        }
        #[cfg(not(windows))]
        {
            let _ = data;
            Err(TerminalError::new(
                "The terminal is not available.",
                "tty_unavailable",
            ))
        }
    }

    /// Resize the terminal in character cells; failures are cosmetic and ignored.
    pub fn resize(&mut self, rows: u16, cols: u16) {
        #[cfg(windows)]
        {
            self.inner.resize(rows, cols);
        }
        #[cfg(not(windows))]
        {
            let _ = (rows, cols);
        }
    }

    pub fn alive(&self) -> bool {
        #[cfg(windows)]
        {
            self.inner.alive()
        }
        #[cfg(not(windows))]
        {
            false
        }
    }

    pub fn exit_code(&self) -> Option<i32> {
        #[cfg(windows)]
        {
            self.inner.exit_code()
        }
        #[cfg(not(windows))]
        {
            None
        }
    }

    pub fn pid(&self) -> Option<u32> {
        #[cfg(windows)]
        {
            Some(self.inner.pid)
        }
        #[cfg(not(windows))]
        {
            None
        }
    }

    pub fn terminate(&mut self) {
        #[cfg(windows)]
        {
            self.inner.terminate();
        }
    }

    pub fn close(&mut self) {
        #[cfg(windows)]
        {
            self.inner.close();
        }
    }

    /// Take the next queued event without blocking.
    pub fn poll(&mut self) -> Option<PtyEvent> {
        self.receiver.try_recv().ok()
    }

    /// Wait up to `timeout` for the next event.
    pub fn poll_timeout(&mut self, timeout: Duration) -> Option<PtyEvent> {
        self.receiver.recv_timeout(timeout).ok()
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        self.terminate();
        self.close();
    }
}

#[cfg(windows)]
mod windows_impl {
    use super::{PtyEvent, TerminalError};
    use std::collections::HashMap;
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use std::sync::mpsc::{self, Receiver};
    use std::thread;

    use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_TIMEOUT};
    use windows::Win32::Storage::FileSystem::{ReadFile, WriteFile};
    use windows::Win32::System::Console::{
        COORD, ClosePseudoConsole, CreatePseudoConsole, HPCON, ResizePseudoConsole,
    };
    use windows::Win32::System::Pipes::CreatePipe;
    use windows::Win32::System::Threading::{
        CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList,
        EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess, InitializeProcThreadAttributeList,
        LPPROC_THREAD_ATTRIBUTE_LIST, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, PROCESS_INFORMATION,
        ResumeThread, STARTUPINFOEXW, TerminateProcess, UpdateProcThreadAttribute,
        WaitForSingleObject,
    };
    use windows::core::{PCWSTR, PWSTR};

    struct SendHandle(HANDLE);
    unsafe impl Send for SendHandle {}

    impl SendHandle {
        fn raw(&self) -> HANDLE {
            self.0
        }
    }

    pub(super) struct Inner {
        input_write: HANDLE,
        hpc: HPCON,
        process: HANDLE,
        main_thread: Option<HANDLE>,
        pub(super) pid: u32,
        closed: bool,
    }

    impl Inner {
        pub(super) fn alive(&self) -> bool {
            if self.closed {
                return false;
            }
            unsafe { WaitForSingleObject(self.process, 0) == WAIT_TIMEOUT }
        }

        pub(super) fn exit_code(&self) -> Option<i32> {
            if self.closed || self.alive() {
                return None;
            }
            let mut code: u32 = 0;
            let result = unsafe { GetExitCodeProcess(self.process, &mut code) };
            if result.is_ok() {
                Some(code as i32)
            } else {
                None
            }
        }

        pub(super) fn write(&mut self, data: &[u8]) -> Result<(), TerminalError> {
            if self.closed || !self.alive() {
                return Err(TerminalError::new(
                    "The terminal is no longer writable.",
                    "tty_write_failed",
                ));
            }
            let mut offset = 0;
            while offset < data.len() {
                let mut written: u32 = 0;
                let result = unsafe {
                    WriteFile(
                        self.input_write,
                        Some(&data[offset..]),
                        Some(&mut written),
                        None,
                    )
                };
                if result.is_err() || written == 0 {
                    return Err(TerminalError::new(
                        "The terminal is no longer writable.",
                        "tty_write_failed",
                    ));
                }
                offset += written as usize;
            }
            Ok(())
        }

        pub(super) fn resize(&mut self, rows: u16, cols: u16) {
            if self.closed {
                return;
            }
            let size = COORD {
                X: cols.clamp(1, i16::MAX as u16) as i16,
                Y: rows.clamp(1, i16::MAX as u16) as i16,
            };
            let _ = unsafe { ResizePseudoConsole(self.hpc, size) };
        }

        pub(super) fn terminate(&mut self) {
            if self.closed {
                return;
            }
            if self.alive() {
                let _ = unsafe { TerminateProcess(self.process, 1) };
            }
        }

        pub(super) fn close(&mut self) {
            if self.closed {
                return;
            }
            self.closed = true;
            if let Some(thread) = self.main_thread.take() {
                unsafe {
                    let _ = CloseHandle(thread);
                }
            }
            unsafe {
                ClosePseudoConsole(self.hpc);
                let _ = CloseHandle(self.input_write);
                let _ = CloseHandle(self.process);
            }
        }

        pub(super) fn resume(&mut self) -> Result<(), TerminalError> {
            let Some(thread) = self.main_thread.take() else {
                return Ok(());
            };
            let resumed = unsafe { ResumeThread(thread) };
            unsafe {
                let _ = CloseHandle(thread);
            }
            if resumed == u32::MAX {
                return Err(TerminalError::new(
                    "The command could not be resumed after attaching it to a job object.",
                    "tty_spawn_failed",
                ));
            }
            Ok(())
        }
    }

    struct Prepared {
        info: STARTUPINFOEXW,
        cwd: Vec<u16>,
        _attribute_buffer: Vec<u8>,
        attribute_list: LPPROC_THREAD_ATTRIBUTE_LIST,
        attributes_initialized: bool,
    }

    impl Drop for Prepared {
        fn drop(&mut self) {
            if self.attributes_initialized {
                unsafe { DeleteProcThreadAttributeList(self.attribute_list) };
            }
        }
    }

    pub(super) fn spawn(
        argv: &[String],
        cwd: &Path,
        env: &HashMap<String, String>,
        rows: u16,
        cols: u16,
        suspended: bool,
    ) -> Result<(Inner, Receiver<PtyEvent>), TerminalError> {
        let mut input_read = HANDLE::default();
        let mut input_write = HANDLE::default();
        unsafe { CreatePipe(&mut input_read, &mut input_write, None, 0) }
            .map_err(|error| spawn_error(&error))?;
        let mut output_read = HANDLE::default();
        let mut output_write = HANDLE::default();
        if let Err(error) = unsafe { CreatePipe(&mut output_read, &mut output_write, None, 0) } {
            unsafe {
                let _ = CloseHandle(input_read);
                let _ = CloseHandle(input_write);
            }
            return Err(spawn_error(&error));
        }
        let size = COORD {
            X: cols.clamp(1, i16::MAX as u16) as i16,
            Y: rows.clamp(1, i16::MAX as u16) as i16,
        };
        let hpc = match unsafe { CreatePseudoConsole(size, input_read, output_write, 0) } {
            Ok(hpc) => hpc,
            Err(error) => {
                unsafe {
                    let _ = CloseHandle(input_read);
                    let _ = CloseHandle(input_write);
                    let _ = CloseHandle(output_read);
                    let _ = CloseHandle(output_write);
                }
                return Err(spawn_error(&error));
            }
        };
        let mut command_line = command_line(argv);
        let env_block = environment_block(env);
        unsafe {
            let _ = CloseHandle(input_read);
            let _ = CloseHandle(output_write);
        }
        let prepared = match prepare_process(cwd, hpc) {
            Ok(prepared) => prepared,
            Err(error) => {
                unsafe {
                    ClosePseudoConsole(hpc);
                    let _ = CloseHandle(input_write);
                    let _ = CloseHandle(output_read);
                }
                return Err(error);
            }
        };
        let mut process_info = PROCESS_INFORMATION::default();
        let mut flags = EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT;
        if suspended {
            flags |= CREATE_SUSPENDED;
        }
        let created = unsafe {
            CreateProcessW(
                PCWSTR::null(),
                Some(PWSTR::from_raw(command_line.as_mut_ptr())),
                None,
                None,
                false,
                flags,
                Some(env_block.as_ptr().cast::<c_void>()),
                PCWSTR::from_raw(prepared.cwd.as_ptr()),
                (&prepared.info as *const STARTUPINFOEXW).cast(),
                &mut process_info,
            )
        };
        drop(prepared);
        if let Err(error) = created {
            unsafe {
                ClosePseudoConsole(hpc);
                let _ = CloseHandle(input_write);
                let _ = CloseHandle(output_read);
            }
            return Err(spawn_error(&error));
        }

        let (sender, receiver) = mpsc::channel();
        let output_handle = SendHandle(output_read);
        let reader = thread::Builder::new()
            .name("terminal-reader".to_string())
            .spawn(move || {
                let handle = output_handle.raw();
                loop {
                    let mut buffer = [0u8; 4096];
                    let mut read: u32 = 0;
                    let result =
                        unsafe { ReadFile(handle, Some(&mut buffer), Some(&mut read), None) };
                    if result.is_err() || read == 0 {
                        break;
                    }
                    if sender
                        .send(PtyEvent::Output(buffer[..read as usize].to_vec()))
                        .is_err()
                    {
                        break;
                    }
                }
                unsafe {
                    let _ = CloseHandle(handle);
                }
                let _ = sender.send(PtyEvent::Closed);
            });
        if let Err(error) = reader {
            unsafe {
                let _ = TerminateProcess(process_info.hProcess, 1);
                let _ = CloseHandle(process_info.hThread);
                ClosePseudoConsole(hpc);
                let _ = CloseHandle(input_write);
                let _ = CloseHandle(process_info.hProcess);
                let _ = CloseHandle(output_read);
            }
            return Err(TerminalError::new(
                format!("The command could not be attached to a ConPTY: {error}"),
                "tty_spawn_failed",
            ));
        }

        let inner = Inner {
            input_write,
            hpc,
            process: process_info.hProcess,
            main_thread: Some(process_info.hThread),
            pid: process_info.dwProcessId,
            closed: false,
        };
        Ok((inner, receiver))
    }

    fn prepare_process(cwd: &Path, hpc: HPCON) -> Result<Prepared, TerminalError> {
        let mut attribute_size: usize = 0;
        unsafe {
            let _ = InitializeProcThreadAttributeList(None, 1, None, &mut attribute_size);
        }
        if attribute_size == 0 {
            return Err(TerminalError::new(
                "The command could not be attached to a ConPTY: attribute list size is zero",
                "tty_spawn_failed",
            ));
        }
        let mut attribute_buffer = vec![0u8; attribute_size];
        let attribute_list = LPPROC_THREAD_ATTRIBUTE_LIST(attribute_buffer.as_mut_ptr().cast());
        unsafe {
            InitializeProcThreadAttributeList(Some(attribute_list), 1, None, &mut attribute_size)
        }
        .map_err(|error| spawn_error(&error))?;
        let mut prepared = Prepared {
            info: unsafe { std::mem::zeroed::<STARTUPINFOEXW>() },
            cwd: cwd
                .as_os_str()
                .encode_wide()
                .chain(std::iter::once(0))
                .collect(),
            _attribute_buffer: attribute_buffer,
            attribute_list,
            attributes_initialized: true,
        };
        let hpc_value = hpc.0 as *const c_void;
        if let Err(error) = unsafe {
            UpdateProcThreadAttribute(
                attribute_list,
                0,
                PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
                Some(hpc_value),
                size_of::<HPCON>(),
                None,
                None,
            )
        } {
            return Err(spawn_error(&error));
        }
        prepared.info.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        prepared.info.StartupInfo.dwFlags = windows::Win32::System::Threading::STARTF_USESTDHANDLES;
        prepared.info.lpAttributeList = attribute_list;
        Ok(prepared)
    }

    fn spawn_error(error: &windows::core::Error) -> TerminalError {
        TerminalError::new(
            format!("The command could not be attached to a ConPTY: {error}"),
            "tty_spawn_failed",
        )
    }

    fn environment_block(env: &HashMap<String, String>) -> Vec<u16> {
        let mut pairs: Vec<(String, Vec<u16>)> = env
            .iter()
            .map(|(key, value)| {
                (
                    key.to_uppercase(),
                    format!("{key}={value}").encode_utf16().collect(),
                )
            })
            .collect();
        pairs.sort_by(|left, right| left.0.cmp(&right.0));
        let mut block = Vec::new();
        for (_, mut pair) in pairs {
            block.append(&mut pair);
            block.push(0);
        }
        block.push(0);
        block
    }

    fn quote_arg(arg: &str) -> String {
        if arg.is_empty() {
            return "\"\"".to_string();
        }
        if !arg.contains([' ', '\t', '"']) {
            return arg.to_string();
        }
        let mut out = String::from("\"");
        let mut backslashes = 0usize;
        for character in arg.chars() {
            if character == '\\' {
                backslashes += 1;
            } else if character == '"' {
                out.push_str(&"\\".repeat(backslashes * 2 + 1));
                out.push('"');
                backslashes = 0;
            } else {
                out.push_str(&"\\".repeat(backslashes));
                out.push(character);
                backslashes = 0;
            }
        }
        out.push_str(&"\\".repeat(backslashes * 2));
        out.push('"');
        out
    }

    fn command_line(argv: &[String]) -> Vec<u16> {
        let joined = argv
            .iter()
            .map(|arg| quote_arg(arg))
            .collect::<Vec<_>>()
            .join(" ");
        joined.encode_utf16().chain(std::iter::once(0)).collect()
    }
}
