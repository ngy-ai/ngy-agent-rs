//! 窗口偏好文件（`ui.json`）的读写：外观、语言、版本控制默认视图、上次打开的
//! 会话 / 任务、工作区外文件「记住」与启动检查更新（ADR-054 / ADR-170 / ADR-181 / ADR-329）。

use crate::*;

#[cfg(test)]
mod ui_state {
    use super::*;

    /// 三档外观 × 六种语言 × 两种版本控制默认视图，都要原样回来。少一个就是「这次选了
    /// 深色和俄语，明早启动是浅色和中文」——这种错不编译红、不测试红，只有第二天早上
    /// 看得见。
    #[test]
    fn every_preference_survives_the_file() {
        for git_view in [GitViewChoice::Tree, GitViewChoice::List] {
            for theme in [ThemeChoice::System, ThemeChoice::Light, ThemeChoice::Dark] {
                for lang in i18n::LOCALES {
                    for update_check in [true, false] {
                        let prefs = UiPrefs {
                            theme,
                            lang,
                            git_view,
                            open_with: Default::default(),
                            open_with_suffixes: Default::default(),
                            open_session: None,
                            open_task: None,
                            todo_panel_open: true,
                            open_outside: false,
                            update_check,
                        };
                        let text = ui_prefs_state(&prefs);
                        assert_eq!(
                            ui_prefs_from_state(&text),
                            prefs,
                            "写出去的是 {text:?}，读回来变了"
                        );
                    }
                }
            }
        }
    }

    /// 上次打开的会话（ADR-170）：写出去、读回来要是同一条；旧文件没有这个键、空串、
    /// 类型不对都当「没记住」，让启动回到最近更新的那条，而不是引到一条不存在的会话。
    #[test]
    fn the_open_session_survives_the_file_and_bad_ids_do_not() {
        let prefs = UiPrefs {
            open_session: Some("session-42".to_string()),
            open_task: Some("task-9".to_string()),
            ..UiPrefs::fallback()
        };
        let text = ui_prefs_state(&prefs);
        assert!(text.contains("\"openSession\":\"session-42\""), "{text:?}");
        assert!(text.contains("\"openTask\":\"task-9\""), "{text:?}");
        assert_eq!(ui_prefs_from_state(&text), prefs);

        let quoted = UiPrefs {
            open_session: Some("a\"b\\c".to_string()),
            ..UiPrefs::fallback()
        };
        assert_eq!(
            ui_prefs_from_state(&ui_prefs_state(&quoted)).open_session,
            quoted.open_session,
            "会话 id 里的引号和反斜杠不能把 JSON 拆坏"
        );

        for text in [
            r#"{"openSession":""}"#,
            r#"{"openSession":null}"#,
            r#"{"openSession":7}"#,
            r#"{"theme":"dark"}"#,
            "not json",
        ] {
            assert_eq!(
                ui_prefs_from_state(text).open_session,
                None,
                "{text:?} 不该被认成一条记住的会话"
            );
        }
        // 任务 id 同一规矩：没有、空串、类型不对都不算打开过。
        for text in [
            r#"{"openTask":""}"#,
            r#"{"openTask":null}"#,
            r#"{"openTask":7}"#,
            r#"{"theme":"dark"}"#,
        ] {
            assert_eq!(
                ui_prefs_from_state(text).open_task,
                None,
                "{text:?} 不该被认成一条记住的任务"
            );
        }
    }

    /// 版本控制默认视图（ADR-139）：默认是树形；旧文件没有 `gitView`、值认不出或类型
    /// 不对都落回树形，只有明确写 `list` 才是列表。
    #[test]
    fn git_view_defaults_to_tree_and_reads_both_choices() {
        assert!(GitViewChoice::Tree.tree());
        assert!(!GitViewChoice::List.tree());
        for text in [
            r#"{"theme":"dark"}"#,
            r#"{"gitView":"garbage"}"#,
            r#"{"gitView":7}"#,
            r#"{"gitView":null}"#,
            "not json",
        ] {
            assert_eq!(
                ui_prefs_from_state(text).git_view,
                GitViewChoice::Tree,
                "{text:?} 不该被认成列表视图"
            );
        }
        assert_eq!(
            ui_prefs_from_state(r#"{"gitView":"list"}"#).git_view,
            GitViewChoice::List
        );
        assert_eq!(UiPrefs::fallback().git_view, GitViewChoice::Tree);
    }

    /// 工作区外文件的确认层「记住」（ADR-181）：默认每次确认；写出去、读回来原样；
    /// 只有布尔 `true` 才算记住，字符串 / 数字 / 缺键都回到每次确认。
    #[test]
    fn open_outside_defaults_to_asking_and_round_trips() {
        assert!(!UiPrefs::fallback().open_outside);
        let remembered = UiPrefs {
            open_outside: true,
            ..UiPrefs::fallback()
        };
        let text = ui_prefs_state(&remembered);
        assert!(text.contains("\"openOutside\":true"), "{text:?}");
        assert!(ui_prefs_from_state(&text).open_outside);
        assert!(!ui_prefs_state(&UiPrefs::fallback()).contains("\"openOutside\":true"));
        for text in [
            r#"{"openOutside":false}"#,
            r#"{"openOutside":"true"}"#,
            r#"{"openOutside":1}"#,
            r#"{"openOutside":null}"#,
            r#"{"theme":"dark"}"#,
            "not json",
        ] {
            assert!(
                !ui_prefs_from_state(text).open_outside,
                "{text:?} 不该被认成已记住允许"
            );
        }
    }

    /// 别的版本写的、手改的、根本不是 JSON 的：外观落到「跟随系统」，语言落到系统语言。
    /// 猜一个比说不出来更糟——用户会以为程序记住了别的什么。
    #[test]
    fn a_value_this_build_does_not_know_falls_back() {
        for text in [
            r#"{"theme":"sepia"}"#,
            r#"{"theme":null}"#,
            r#"{"theme":7}"#,
            r#"{"vibe":"dark"}"#,
            r#"{}"#,
            "[]",
            "",
            "not json",
        ] {
            assert_eq!(
                ui_prefs_from_state(text).theme,
                ThemeChoice::System,
                "{text:?} 不该被认成某一档"
            );
        }
        // 语言那一半：认不出的值跟着系统走，而不是被认成英文或中文。
        for text in [
            r#"{"lang":"ja"}"#,
            r#"{"lang":"ko-KR"}"#,
            r#"{"lang":null}"#,
        ] {
            assert_eq!(
                ui_prefs_from_state(text).lang,
                i18n::from_os(),
                "{text:?} 不该被认成某一档"
            );
        }
        // 旧文件只有 theme：语言取系统，theme 照读，gitView 取默认树形。
        assert_eq!(
            ui_prefs_from_state(r#"{"theme":"dark"}"#),
            UiPrefs {
                theme: ThemeChoice::Dark,
                lang: i18n::from_os(),
                git_view: GitViewChoice::Tree,
                open_with: Default::default(),
                open_with_suffixes: Default::default(),
                open_session: None,
                open_task: None,
                todo_panel_open: true,
                open_outside: false,
                update_check: true,
            }
        );
    }

    /// 真的过一遍磁盘，包括「目录还不存在」这个第一次启动才有的情形。这条测的是
    /// 「下次启动还记得」，而不是两个纯函数互相点头。
    #[test]
    fn a_saved_choice_is_read_back_from_disk() {
        let dir = std::env::temp_dir().join(format!("ngy-ui-state-{}", std::process::id()));
        let path = dir.join("nested").join(UI_STATE_FILE);
        let _ = std::fs::remove_dir_all(&dir);
        let first = read_ui_prefs(&path);
        assert_eq!(
            first.theme,
            ThemeChoice::System,
            "第一次启动没有文件，就该是跟随系统"
        );
        assert_eq!(first.lang, i18n::from_os(), "第一次启动的语言就是系统语言");
        assert_eq!(
            first.git_view,
            GitViewChoice::Tree,
            "第一次启动的版本控制默认视图是树形"
        );

        let prefs = UiPrefs {
            theme: ThemeChoice::Dark,
            lang: Lang::Ru,
            git_view: GitViewChoice::List,
            open_with: Default::default(),
            open_with_suffixes: Default::default(),
            open_session: Some("s-42".to_string()),
            open_task: Some("t-9".to_string()),
            todo_panel_open: false,
            open_outside: true,
            update_check: false,
        };
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, ui_prefs_state(&prefs)).unwrap();
        assert_eq!(read_ui_prefs(&path), prefs);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// 第一次启动时库所在目录还不存在：`open_store` 先建目录再开库，空库由
    /// `init_schema` 自举出内置智能体与默认会话（ADR-285）。
    #[test]
    fn open_store_creates_the_database_directory_on_first_launch() {
        let base = std::env::temp_dir().join(format!("ngy-db-create-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let path = base
            .join("nested")
            .join("ngy-rust-agent")
            .join("monitor_tasks.db");
        let opened = open_store(&path, Lang::ZhCn).expect("first launch opens a new database");
        assert!(path.is_file(), "库文件应被创建");
        assert!(opened.backup.is_some(), "首次启动仍先做备份");
        let agents = opened.store.list_agents().unwrap();
        assert!(
            agents.iter().any(|agent| agent.agent_id == "build"),
            "空库自举应包含内置 build 智能体"
        );
        drop(opened);
        std::fs::remove_dir_all(&base).unwrap();
    }

    /// 极旧数据库（没有策略表）第一次用当前版本打开时，`open_store` 在
    /// `init_schema` 之前识别它，并把 `data/*.json` 一次性导入（ADR-308）；
    /// 第二次启动不再读旧文件。
    #[test]
    fn open_store_imports_legacy_policy_files_once_for_an_old_database() {
        let base = std::env::temp_dir().join(format!("ngy-legacy-policy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let path = base.join("monitor_tasks.db");
        {
            let connection = rusqlite::Connection::open(&path).unwrap();
            connection
                .execute_batch(
                    "CREATE TABLE tasks (
                        task_id TEXT PRIMARY KEY,
                        query TEXT NOT NULL,
                        provider TEXT NOT NULL,
                        status TEXT NOT NULL,
                        created_at TEXT NOT NULL,
                        updated_at TEXT NOT NULL
                    );
                    CREATE TABLE settings (
                        key TEXT PRIMARY KEY,
                        value TEXT NOT NULL,
                        updated_at TEXT NOT NULL
                    );",
                )
                .unwrap();
        }
        let data = base.join("data");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(
            data.join("permission_rules.json"),
            r#"{"rules":[{"tool":"exec_command","target":"ls -la","kind":"exec","created_at":"2026-01-01T00:00:00+00:00"}]}"#,
        )
        .unwrap();
        std::fs::write(
            data.join("tool_denylist.json"),
            r#"{"rules":[{"id":"no-rm-root","tool":"exec_command","args":[{"field":"command","match":"fixed","value":"rm -rf /"}],"reason":"Never."}]}"#,
        )
        .unwrap();
        std::fs::write(
            data.join("file_access.json"),
            r#"{"deny_dirs":["/blocked"],"deny_files":[],"allow_dirs":["/allowed"]}"#,
        )
        .unwrap();

        let opened = open_store(&path, Lang::ZhCn).expect("old database opens");
        let permissions = opened.store.list_permission_rules().unwrap();
        assert_eq!(permissions.len(), 1);
        assert_eq!(permissions[0].target, "ls -la");
        let (deny, problems) = opened.store.list_deny_rules().unwrap();
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(deny.len(), 1);
        assert_eq!(deny[0].id, "no-rm-root");
        let config = opened.store.file_access_config().unwrap();
        assert_eq!(config.deny_dirs, vec!["/blocked".to_string()]);
        assert_eq!(config.allow_dirs, vec!["/allowed".to_string()]);
        drop(opened);

        // 第二次启动：旧文件已经变了，但数据库已经导入过，不再读它。
        std::fs::write(
            data.join("permission_rules.json"),
            r#"[{"tool":"write_file","target":"later.txt","kind":"write","created_at":"2026-02-01T00:00:00+00:00"}]"#,
        )
        .unwrap();
        let reopened = open_store(&path, Lang::ZhCn).expect("second launch opens");
        let permissions = reopened.store.list_permission_rules().unwrap();
        assert_eq!(permissions.len(), 1);
        assert_eq!(permissions[0].target, "ls -la");
        drop(reopened);
        std::fs::remove_dir_all(&base).unwrap();
    }
}
