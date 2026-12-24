//! Windows system tray icon (ADR-345).
//!
//! The icon stays on the taskbar while the app runs. Left click brings the main
//! window back; right click opens a small menu (show / hide / quit). Closing the
//! main window hides it instead of ending the process, so scheduled tasks keep
//! running; only the tray menu's 退出 or an explicit `cx.quit()` ends the app.
//!
//! The Python source is a web admin with no desktop tray; this is a desktop-only
//! affordance and does not change any ported backend behavior.

use crate::*;

/// What a tray interaction asks the app to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TrayCommand {
    Show,
    Hide,
    Quit,
}

impl TrayCommand {
    /// Menu order, top to bottom.
    pub(crate) const MENU: [Self; 3] = [Self::Show, Self::Hide, Self::Quit];

    /// Win32 command id used by the popup menu.
    pub(crate) fn menu_id(self) -> usize {
        match self {
            Self::Show => 1001,
            Self::Hide => 1002,
            Self::Quit => 1003,
        }
    }

    /// Reverse of [`Self::menu_id`]; `None` for anything else (including 0).
    pub(crate) fn from_menu_id(id: usize) -> Option<Self> {
        Self::MENU
            .into_iter()
            .find(|command| command.menu_id() == id)
    }

    /// Localized label from the six-language bundles.
    pub(crate) fn label(self, lang: Lang) -> &'static str {
        match self {
            Self::Show => tr(lang, "guiTrayShow"),
            Self::Hide => tr(lang, "guiTrayHide"),
            Self::Quit => tr(lang, "guiTrayQuit"),
        }
    }
}

/// What a click on the tray icon means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TrayPointer {
    Show,
    Menu,
    Ignore,
}

/// Classic `Shell_NotifyIconW` callback payload (`lParam`): the mouse message.
pub(crate) fn pointer_action(message: u32) -> TrayPointer {
    match message {
        WM_LBUTTONUP | WM_LBUTTONDBLCLK => TrayPointer::Show,
        WM_RBUTTONUP => TrayPointer::Menu,
        _ => TrayPointer::Ignore,
    }
}

/// Closing the main window hides it only when the tray icon is actually on the
/// taskbar. If installing the tray failed, the window must keep its normal
/// close-to-quit behavior instead of becoming unreachable.
pub(crate) fn close_hides_to_tray(tray_installed: bool) -> bool {
    tray_installed
}

#[cfg(windows)]
use windows::Win32::UI::WindowsAndMessaging::{WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_RBUTTONUP};

#[cfg(not(windows))]
mod win_messages {
    pub(super) const WM_LBUTTONUP: u32 = 0x0202;
    pub(super) const WM_LBUTTONDBLCLK: u32 = 0x0203;
    pub(super) const WM_RBUTTONUP: u32 = 0x0205;
}

#[cfg(not(windows))]
use win_messages::{WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_RBUTTONUP};

#[cfg(windows)]
mod platform {
    use super::*;
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};

    use windows::Win32::Foundation::{
        ERROR_CLASS_ALREADY_EXISTS, GetLastError, HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Shell::{
        NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CS_HREDRAW, CS_VREDRAW, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
        DestroyMenu, DestroyWindow, GetCursorPos, HICON, IDI_APPLICATION, IsIconic, IsWindow,
        LoadIconW, MF_DEFAULT, MF_SEPARATOR, MF_STRING, PostMessageW, PostQuitMessage,
        RegisterClassExW, RegisterWindowMessageW, SW_HIDE, SW_RESTORE, SW_SHOW,
        SetForegroundWindow, ShowWindow, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenuEx, WM_APP,
        WM_COMMAND, WM_DESTROY, WM_NULL, WNDCLASSEXW, WS_EX_TOOLWINDOW, WS_OVERLAPPED,
    };
    use windows::core::{HSTRING, PCWSTR, w};

    const TRAY_ICON_ID: u32 = 1;
    const TRAY_CALLBACK_MESSAGE: u32 = WM_APP + 1;
    const TRAY_CLASS: PCWSTR = w!("ngy_agent_tray_window");
    // `build.rs` embeds assets/icon.ico as icon resource 1; MAKEINTRESOURCE(1)
    // is the integer 1 cast to a pointer, without provenance.
    const ICON_RESOURCE: PCWSTR = PCWSTR::from_raw(std::ptr::without_provenance(1));

    static MAIN_HWND: AtomicIsize = AtomicIsize::new(0);
    static TRAY_HWND: AtomicIsize = AtomicIsize::new(0);
    static TRAY_ICON: AtomicIsize = AtomicIsize::new(0);
    static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);
    static INSTALLED: AtomicBool = AtomicBool::new(false);
    static CLASS_REGISTERED: AtomicBool = AtomicBool::new(false);

    fn hwnd(raw: isize) -> HWND {
        HWND(raw as *mut c_void)
    }

    fn hwnd_of(window: &Window) -> Option<HWND> {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let handle = HasWindowHandle::window_handle(window).ok()?;
        match handle.as_raw() {
            RawWindowHandle::Win32(win32) => {
                let raw = win32.hwnd.get();
                (raw != 0).then_some(HWND(raw as *mut c_void))
            }
            _ => None,
        }
    }

    pub(crate) fn is_installed() -> bool {
        INSTALLED.load(Ordering::SeqCst)
    }

    pub(crate) fn install(window: &Window) -> bool {
        let Some(main) = hwnd_of(window) else {
            eprintln!("[tray] main window has no Win32 handle");
            return false;
        };
        if is_installed() {
            MAIN_HWND.store(main.0 as isize, Ordering::SeqCst);
            return true;
        }
        unsafe {
            let instance: HINSTANCE = match GetModuleHandleW(None) {
                Ok(module) => module.into(),
                Err(error) => {
                    eprintln!("[tray] GetModuleHandleW failed: {error}");
                    return false;
                }
            };
            let icon = load_icon(instance);
            if icon.0.is_null() {
                eprintln!("[tray] no icon resource available");
                return false;
            }
            if !CLASS_REGISTERED.load(Ordering::SeqCst) {
                let class = WNDCLASSEXW {
                    cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                    style: CS_HREDRAW | CS_VREDRAW,
                    lpfnWndProc: Some(tray_wnd_proc),
                    hInstance: instance,
                    hIcon: icon,
                    hIconSm: icon,
                    lpszClassName: TRAY_CLASS,
                    ..Default::default()
                };
                if RegisterClassExW(&class) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
                    eprintln!("[tray] RegisterClassExW failed");
                    return false;
                }
                CLASS_REGISTERED.store(true, Ordering::SeqCst);
            }
            let tray = match CreateWindowExW(
                WS_EX_TOOLWINDOW,
                TRAY_CLASS,
                w!("ngy agent tray"),
                WS_OVERLAPPED,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance),
                None,
            ) {
                Ok(hwnd) => hwnd,
                Err(error) => {
                    eprintln!("[tray] CreateWindowExW failed: {error}");
                    return false;
                }
            };
            let taskbar_created = RegisterWindowMessageW(w!("TaskbarCreated"));
            MAIN_HWND.store(main.0 as isize, Ordering::SeqCst);
            TRAY_HWND.store(tray.0 as isize, Ordering::SeqCst);
            TRAY_ICON.store(icon.0 as isize, Ordering::SeqCst);
            TASKBAR_CREATED.store(taskbar_created, Ordering::SeqCst);
            if !add_icon(tray, icon) {
                eprintln!("[tray] Shell_NotifyIconW(NIM_ADD) failed");
                let _ = DestroyWindow(tray);
                TRAY_HWND.store(0, Ordering::SeqCst);
                TRAY_ICON.store(0, Ordering::SeqCst);
                return false;
            }
            INSTALLED.store(true, Ordering::SeqCst);
            true
        }
    }

    pub(crate) fn hide_window(window: &Window) {
        if let Some(main) = hwnd_of(window) {
            unsafe {
                let _ = ShowWindow(main, SW_HIDE);
            }
        }
    }

    pub(crate) fn cleanup() {
        if !INSTALLED.swap(false, Ordering::SeqCst) {
            return;
        }
        let raw = TRAY_HWND.swap(0, Ordering::SeqCst);
        if raw != 0 {
            unsafe {
                remove_icon(hwnd(raw));
                let _ = DestroyWindow(hwnd(raw));
            }
        }
        MAIN_HWND.store(0, Ordering::SeqCst);
        TRAY_ICON.store(0, Ordering::SeqCst);
    }

    fn load_icon(instance: HINSTANCE) -> HICON {
        unsafe {
            LoadIconW(Some(instance), ICON_RESOURCE)
                .or_else(|_| LoadIconW(None, IDI_APPLICATION))
                .unwrap_or_default()
        }
    }

    fn add_icon(tray: HWND, icon: HICON) -> bool {
        unsafe {
            let mut data = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: tray,
                uID: TRAY_ICON_ID,
                uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
                uCallbackMessage: TRAY_CALLBACK_MESSAGE,
                hIcon: icon,
                ..Default::default()
            };
            write_wide(&mut data.szTip, "ngy agent");
            Shell_NotifyIconW(NIM_ADD, &data).as_bool()
        }
    }

    fn remove_icon(tray: HWND) {
        unsafe {
            let data = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: tray,
                uID: TRAY_ICON_ID,
                ..Default::default()
            };
            let _ = Shell_NotifyIconW(NIM_DELETE, &data);
        }
    }

    fn write_wide(buffer: &mut [u16], text: &str) {
        let mut units = text.encode_utf16();
        for slot in buffer.iter_mut() {
            *slot = units.next().unwrap_or(0);
        }
    }

    unsafe extern "system" fn tray_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        unsafe {
            if msg == TRAY_CALLBACK_MESSAGE {
                match pointer_action((lparam.0 as u32) & 0xFFFF) {
                    TrayPointer::Show => show_main_window(),
                    TrayPointer::Menu => show_menu(hwnd),
                    TrayPointer::Ignore => {}
                }
                return LRESULT(0);
            }
            if msg == WM_COMMAND {
                if let Some(command) = TrayCommand::from_menu_id(wparam.0) {
                    run_command(command);
                }
                return LRESULT(0);
            }
            let taskbar_created = TASKBAR_CREATED.load(Ordering::SeqCst);
            if taskbar_created != 0 && msg == taskbar_created {
                if INSTALLED.load(Ordering::SeqCst) {
                    let icon = current_icon();
                    if !icon.0.is_null() {
                        let _ = add_icon(hwnd, icon);
                    }
                }
                return LRESULT(0);
            }
            if msg == WM_DESTROY {
                remove_icon(hwnd);
                return LRESULT(0);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
    }

    fn current_icon() -> HICON {
        HICON(TRAY_ICON.load(Ordering::SeqCst) as *mut c_void)
    }

    fn main_hwnd() -> Option<HWND> {
        let raw = MAIN_HWND.load(Ordering::SeqCst);
        if raw == 0 {
            return None;
        }
        let main = hwnd(raw);
        unsafe { IsWindow(Some(main)).as_bool().then_some(main) }
    }

    fn show_main_window() {
        let Some(main) = main_hwnd() else {
            return;
        };
        unsafe {
            if IsIconic(main).as_bool() {
                let _ = ShowWindow(main, SW_RESTORE);
            } else {
                let _ = ShowWindow(main, SW_SHOW);
            }
            let _ = SetForegroundWindow(main);
        }
    }

    fn hide_main_window() {
        if let Some(main) = main_hwnd() {
            unsafe {
                let _ = ShowWindow(main, SW_HIDE);
            }
        }
    }

    fn run_command(command: TrayCommand) {
        match command {
            TrayCommand::Show => show_main_window(),
            TrayCommand::Hide => hide_main_window(),
            TrayCommand::Quit => quit_app(),
        }
    }

    fn quit_app() {
        let raw = TRAY_HWND.load(Ordering::SeqCst);
        if raw != 0 {
            remove_icon(hwnd(raw));
        }
        unsafe { PostQuitMessage(0) };
    }

    fn show_menu(tray: HWND) {
        unsafe {
            let Ok(menu) = CreatePopupMenu() else {
                return;
            };
            let lang = UiPrefs::load().lang;
            let show = HSTRING::from(TrayCommand::Show.label(lang));
            let hide = HSTRING::from(TrayCommand::Hide.label(lang));
            let quit = HSTRING::from(TrayCommand::Quit.label(lang));
            let _ = AppendMenuW(
                menu,
                MF_STRING | MF_DEFAULT,
                TrayCommand::Show.menu_id(),
                &show,
            );
            let _ = AppendMenuW(menu, MF_STRING, TrayCommand::Hide.menu_id(), &hide);
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(menu, MF_STRING, TrayCommand::Quit.menu_id(), &quit);

            let mut point = POINT::default();
            let _ = GetCursorPos(&mut point);
            // Required by TrackPopupMenuEx so clicking elsewhere dismisses the menu.
            let _ = SetForegroundWindow(tray);
            let picked = TrackPopupMenuEx(
                menu,
                (TPM_RETURNCMD | TPM_RIGHTBUTTON).0,
                point.x,
                point.y,
                tray,
                None,
            )
            .0 as usize;
            let _ = DestroyMenu(menu);
            if let Some(command) = TrayCommand::from_menu_id(picked) {
                run_command(command);
            }
            let _ = PostMessageW(Some(tray), WM_NULL, WPARAM(0), LPARAM(0));
        }
    }
}

#[cfg(windows)]
pub(crate) use platform::{cleanup, hide_window, install, is_installed};

#[cfg(not(windows))]
pub(crate) fn install(_window: &Window) -> bool {
    false
}

#[cfg(not(windows))]
pub(crate) fn is_installed() -> bool {
    false
}

#[cfg(not(windows))]
pub(crate) fn hide_window(_window: &Window) {}

#[cfg(not(windows))]
pub(crate) fn cleanup() {}

/// Whether the main window's close button should hide it to the tray.
pub(crate) fn should_hide_on_close() -> bool {
    close_hides_to_tray(is_installed())
}
