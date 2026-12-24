//! The window: one binary, one window, fourteen pages.
//!
//! Everything below `main` is a module with one job: `pages/` draws a page,
//! `forms/` edits a row, `ui/` holds what more than one page draws, `search/`
//! decides what a keyword means, `prefs.rs` keeps the window's own appearance,
//! and `shell/` is the frame they hang in. The rows come from `dao-rs` (the port
//! of the Python store); the skills page and the two policy pages read files.
//!
//! Each of those files starts with `use crate::*`, and the globs at the bottom of
//! this file are what it reaches: a name lives exactly where it is defined, and
//! the crate root is the one place they are all visible. That is why the imports
//! are a list of `mod`/`use` pairs rather than one `use super::*` per file.

mod assets;
mod i18n;
#[cfg(test)]
mod tests;

mod dialogs;
mod env_file;
mod event_window;
mod forms;
mod layout;
mod pages;
mod prefs;
mod prelude;
mod result_window;
mod scheduler;
mod search;
mod shell;
mod task_window;
mod tool_test;
mod tray;
mod types;
mod ui;
mod update;

/// The friendly task-log view, `friendlyEvent.js` ported.
pub(crate) mod events;

mod markdown;

use forms::*;
use layout::*;
use pages::*;
use prefs::*;
use prelude::*;
use search::*;
use shell::*;
use types::*;
use ui::*;
use update::*;

fn main() {
    // `load_env_file` in the Python server: read the `.env` beside the
    // database before anything asks for configuration (`PERMISSION_MODE`,
    // `WEB_SEARCH_*`, `AGENTS_MD_*`, `NGY_LANG`, ...).
    if let Some(directory) = database_path().parent() {
        env_file::load_env_file(&directory.join(".env"));
    }
    // 便携版自更新换下来的旧 exe（`ngy-rust-agent.exe.old`）留到新实例启动时删：
    // 退出前它还占着名字，删不掉（ADR-299）。
    if let Ok(exe) = std::env::current_exe() {
        agent_rs::update::cleanup_old_exe(&exe);
    }
    gpui_kit::application()
        .with_assets(assets::AppAssets)
        .run(|cx| {
            gpui_kit::init(cx);
            // 托盘在退出时统一摘掉；应用走 `cx.quit()`（自动更新）或托盘菜单的
            // 「退出」都会经过这里（ADR-345）。
            cx.on_app_quit(|_| {
                tray::cleanup();
                async {}
            })
            .detach();
            let bounds = Bounds::centered(None, size(px(WINDOW_SIZE.0), px(WINDOW_SIZE.1)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("ngy agent".into()),
                    ..Default::default()
                }),
                // 再窄就装不下 977 的表格了（ADR-055）。挡在这里，比让用户把窗口拖到
                // 800 再发现最右一列点不到要好——那种状态下没有任何一列是「被裁」的，
                // 看起来只是表格少了一列（ADR-059 重新试过，仍没有可见滚动条可用）。
                window_min_size: Some(size(px(NARROW_MIN_WIDTH), px(600.))),
                icon: Some(assets::app_icon()),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, |window, cx| {
                let shell = cx.new(|cx| Shell::new(window, cx));
                tray::install(window);
                // 关闭主窗口只隐藏到托盘，进程继续跑定时任务；托盘没装上时保留
                // 原来的关闭即退出，不能把窗口藏到用户找不回来的地方。
                window.on_window_should_close(cx, |window, _cx| {
                    if tray::should_hide_on_close() {
                        tray::hide_window(window);
                        false
                    } else {
                        true
                    }
                });
                shell
            })
            .detach_and_log_err(cx);
        });
}
