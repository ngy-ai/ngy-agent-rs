//! 系统托盘（ADR-345）：关闭主窗口隐藏到托盘，左键显示、右键菜单三项。

use crate::i18n::{self, Lang};
use crate::tray::{self, TrayCommand, TrayPointer};

#[test]
fn close_hides_to_tray_only_when_the_icon_is_installed() {
    assert!(tray::close_hides_to_tray(true));
    assert!(!tray::close_hides_to_tray(false));
}

#[test]
fn tray_menu_order_ids_and_labels_are_stable() {
    assert_eq!(
        TrayCommand::MENU,
        [TrayCommand::Show, TrayCommand::Hide, TrayCommand::Quit]
    );
    for command in TrayCommand::MENU {
        assert_eq!(TrayCommand::from_menu_id(command.menu_id()), Some(command));
    }
    assert_eq!(TrayCommand::from_menu_id(0), None);
    assert_eq!(TrayCommand::from_menu_id(9999), None);

    let labels = [
        ("guiTrayShow", "显示主窗口", "Show main window"),
        ("guiTrayHide", "隐藏到托盘", "Hide to tray"),
        ("guiTrayQuit", "退出", "Quit"),
    ];
    for (key, zh, en) in labels {
        for lang in i18n::LOCALES {
            assert!(
                i18n::has_key(lang, key),
                "{} 缺托盘菜单键 {key}",
                lang.code()
            );
            assert!(!i18n::tr(lang, key).trim().is_empty());
        }
        assert_eq!(i18n::tr(Lang::ZhCn, key), zh);
        assert_eq!(i18n::tr(Lang::En, key), en);
    }
    assert_eq!(TrayCommand::Show.label(Lang::ZhCn), "显示主窗口");
    assert_eq!(TrayCommand::Hide.label(Lang::ZhCn), "隐藏到托盘");
    assert_eq!(TrayCommand::Quit.label(Lang::ZhCn), "退出");
}

#[test]
fn tray_pointer_events_show_or_open_the_menu() {
    assert_eq!(tray::pointer_action(0x0202), TrayPointer::Show);
    assert_eq!(tray::pointer_action(0x0203), TrayPointer::Show);
    assert_eq!(tray::pointer_action(0x0205), TrayPointer::Menu);
    assert_eq!(tray::pointer_action(0x0201), TrayPointer::Ignore);
    assert_eq!(tray::pointer_action(0), TrayPointer::Ignore);
}

#[test]
fn main_window_close_and_quit_are_wired_to_the_tray() {
    let main = include_str!("../main.rs");
    let tray = include_str!("../tray.rs");
    for needle in [
        "mod tray;",
        "cx.on_app_quit(|_|",
        "tray::cleanup();",
        "tray::install(window);",
        "window.on_window_should_close(cx,",
        "tray::should_hide_on_close()",
        "tray::hide_window(window);",
    ] {
        assert!(main.contains(needle), "main.rs 缺少托盘接线：{needle}");
    }
    for needle in [
        "Shell_NotifyIconW",
        "NIM_ADD",
        "NIM_DELETE",
        "RegisterWindowMessageW",
        "TaskbarCreated",
        "TrackPopupMenuEx",
        "PostQuitMessage(0)",
        "guiTrayShow",
        "guiTrayHide",
        "guiTrayQuit",
    ] {
        assert!(tray.contains(needle), "tray.rs 缺少 {needle}");
    }
}
