//! The window itself: the network panels, the appearance file, the language
//! choice, and the memory selection that has to survive a search.

use crate::*;

/// The tools page's two backend panels: the parts no fixture can hold. The values
/// come from `web_backends.json`; what is left is how a secret is described and which
/// backends claim to need no key.
#[cfg(test)]
mod network_panels {
    use super::*;

    #[test]
    fn keys_are_described_not_printed() {
        assert_eq!(masked_key("", Lang::ZhCn), "未配置");
        assert_eq!(masked_key("sk-1", Lang::ZhCn), "已配置（4 字符）");
        // Code points, not bytes: a key is ASCII, but the count is shown to a person
        // and a byte count would say 6 for two characters.
        assert_eq!(masked_key("密钥", Lang::ZhCn), "已配置（2 字符）");
    }

    /// The tables are also the loader's allow-list, and the panel prints labels from
    /// them — a missing label would show a bare id where the dropdown shows a name.
    /// Exactly one backend per table is keyless: that is the one the loader can fall
    /// back to when a stored row names something unknown.
    #[test]
    fn every_offered_backend_has_a_label_and_one_is_keyless() {
        for table in [&dao_rs::SEARCH_PROVIDERS[..], &dao_rs::FETCH_PROVIDERS[..]] {
            for spec in table {
                assert!(!spec.label.is_empty(), "{}", spec.name);
            }
            let keyless: Vec<&str> = table
                .iter()
                .filter(|spec| !spec.needs_key)
                .map(|spec| spec.name)
                .collect();
            assert_eq!(keyless.len(), 1, "{keyless:?}");
        }
        assert_eq!(
            dao_rs::provider_spec(&dao_rs::SEARCH_PROVIDERS, "duckduckgo")
                .map(|spec| spec.needs_key),
            Some(false)
        );
        assert_eq!(
            dao_rs::provider_spec(&dao_rs::FETCH_PROVIDERS, "builtin").map(|spec| spec.needs_key),
            Some(false)
        );
    }
}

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

#[cfg(test)]
mod localized_shell {
    use super::*;

    /// 十六页的标题与副标题，在六种语言里都得有、都得不一样。
    ///
    /// 这条钉的是「加了新页面、只写了一处中文」那种半成品：`label`/`summary` 拿的是
    /// 语言包的键，键缺席时 `tr` 会把键名原样画到标题上——编译过、测试过、屏幕上却是
    /// `guiSummaryFoo`。
    #[test]
    fn every_page_speaks_every_language() {
        const PAGES: [Page; 16] = [
            Page::Overview,
            Page::Tasks,
            Page::Schedules,
            Page::Workspaces,
            Page::Agents,
            Page::Tools,
            Page::Skills,
            Page::Memories,
            Page::Mcp,
            Page::Models,
            Page::Providers,
            Page::Config,
            Page::Permissions,
            Page::Denylist,
            Page::Appearance,
            Page::FileEditors,
        ];
        for page in PAGES {
            for key in [page.label_key(), page.summary_key()] {
                for lang in i18n::LOCALES {
                    assert!(
                        i18n::has_key(lang, key),
                        "{} 的 {key} 没有译文",
                        lang.code()
                    );
                }
            }
            // 副标题是整句话，六档不能有一半是同一句：那说明有语言直接抄了英文。
            // 标题不这么查——`menuMcp` 在五份包里都是「MCP」，那是源项目的写法。
            let summaries: std::collections::HashSet<&str> = i18n::LOCALES
                .iter()
                .map(|lang| page.summary(*lang))
                .collect();
            assert!(
                summaries.len() >= 4,
                "{} 的副标题只有 {} 种写法",
                page.summary_key(),
                summaries.len()
            );
        }
    }

    /// 壳层里每一个写死的键都得在英文包里存在。
    ///
    /// `tr` 查不到时退回键名（那是给人看的缺翻译信号），而壳层的键是字面量——拼错一个，
    /// 那一行就变成 `guiSummaryOverveiw`。这类错编译得过、界面照画，只有人肉扫页面才
    /// 发现得了，所以在这里扫源码。
    ///
    /// 不按 `tr(lang, "` 这种整串去找：实参一旦换行或被写成 `self.lang`／`Lang::ZhCn`／
    /// `descriptions_follow_chinese(..)` 之外的表达式，整串就不匹配，漏掉的键悄悄退回键名。
    /// 这里先剥注释，再按括号读「第二个实参是字符串字面量」——换行、空格、哪种 lang
    /// 表达式都不影响（2026-12-14：`trf(\n self.lang,\n "guiByteCount"` 就是这么漏的）。
    #[test]
    fn every_key_the_shell_asks_for_exists() {
        let mut keys = Vec::new();
        for (_, text) in crate::tests::source::FILES {
            keys.extend(keys_asked_of(printable(text)));
        }
        assert!(
            keys.len() >= 200,
            "只扫到 {} 个键，扫描器写错了",
            keys.len()
        );
        for key in &keys {
            assert!(
                i18n::has_key(Lang::En, key),
                "{key} 不在英文包里——壳层那一行会显示成键名"
            );
        }
        // 侧栏分组标题走的是 `NAV_GROUPS` 里的键（不是字面量，上面那条扫不到）。
        for (group, _) in NAV_GROUPS {
            assert!(i18n::has_key(Lang::En, group), "{group} 不在英文包里");
        }
    }

    /// 注释掉的部分不算「壳层要的键」：说明文字里写 `tr(..)` 的例子不该让测试变红。
    ///
    /// `#[cfg(test)]` 之后的一整段也跳过：那是文件里的内嵌测试，`i18n.rs` 的
    /// 「查不到就退回键名」用的假键（`noSuchKeyAnywhere`）住在那里，它不是壳层要的键。
    fn printable(source: &str) -> String {
        let source = match source.find("#[cfg(test)]") {
            Some(at) => &source[..at],
            None => source,
        };
        let chars: Vec<char> = source.chars().collect();
        let mut out = String::with_capacity(source.len());
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            if c == '/' && chars.get(i + 1) == Some(&'/') {
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
                continue;
            }
            if c == '/' && chars.get(i + 1) == Some(&'*') {
                i += 2;
                while i < chars.len() && !(chars[i] == '*' && chars.get(i + 1) == Some(&'/')) {
                    if chars[i] == '\n' {
                        out.push('\n');
                    }
                    i += 1;
                }
                i += 2;
                continue;
            }
            if c == '"' {
                // 字符串原样抄进去，里面的 `//` 与 `/*` 不是注释。
                out.push(c);
                i += 1;
                while i < chars.len() {
                    out.push(chars[i]);
                    if chars[i] == '\\'
                        && let Some(next) = chars.get(i + 1)
                    {
                        out.push(*next);
                        i += 2;
                        continue;
                    }
                    if chars[i] == '"' {
                        i += 1;
                        break;
                    }
                    i += 1;
                }
                continue;
            }
            out.push(c);
            i += 1;
        }
        out
    }

    /// 每一处 `tr(..)` / `trf(..)` 的第二个实参。
    fn keys_asked_of(source: String) -> Vec<String> {
        let chars: Vec<char> = source.chars().collect();
        let mut keys = Vec::new();
        let mut i = 0;
        while i + 3 <= chars.len() {
            // 前面不能接着标识符字符，`attr(` 里的 `tr(` 才有这种前缀。
            let starts_call = chars[i] == 't'
                && chars[i + 1] == 'r'
                && (chars[i + 2] == '(' || (chars[i + 2] == 'f' && chars.get(i + 3) == Some(&'(')))
                && (i == 0 || !(chars[i - 1].is_alphanumeric() || chars[i - 1] == '_'));
            if !starts_call {
                i += 1;
                continue;
            }
            let open = if chars[i + 2] == '(' { i + 2 } else { i + 3 };
            let Some((comma, _)) = skip_argument(&chars, open + 1) else {
                i = open + 1;
                continue;
            };
            let mut at = comma + 1;
            while chars.get(at).is_some_and(|c| c.is_whitespace()) {
                at += 1;
            }
            if chars.get(at) != Some(&'"') {
                i = comma + 1;
                continue;
            }
            let mut end = at + 1;
            while end < chars.len() && chars[end] != '"' {
                end += if chars[end] == '\\' { 2 } else { 1 };
            }
            keys.push(chars[at + 1..end].iter().collect());
            i = end + 1;
        }
        keys
    }

    /// 从 `from` 起找到当前这一层的逗号（跳过括号与字符串）。
    fn skip_argument(chars: &[char], from: usize) -> Option<(usize, usize)> {
        let mut depth = 0;
        let mut i = from;
        while i < chars.len() {
            match chars[i] {
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => {
                    if depth == 0 {
                        return None;
                    }
                    depth -= 1;
                }
                ',' if depth == 0 => return Some((i, i)),
                '"' => {
                    i += 1;
                    while i < chars.len() && chars[i] != '"' {
                        i += if chars[i] == '\\' { 2 } else { 1 };
                    }
                }
                _ => {}
            }
            i += 1;
        }
        None
    }
}

#[cfg(test)]
mod theme_choice {
    use super::*;

    /// 跟随系统就是跟着走，四种外观一个都不漏。`VibrantLight` / `VibrantDark` 是
    /// macOS 的两档，Windows 不给；这条测的不是 Windows 的行为，而是那个 `match`
    /// 有没有把两个平台都算进来（漏一档编译不过，映射反了只有这里会红）。
    #[test]
    fn following_the_system_reads_both_answers() {
        assert_eq!(
            ThemeChoice::System.mode(WindowAppearance::Light),
            ThemeMode::Light
        );
        assert_eq!(
            ThemeChoice::System.mode(WindowAppearance::VibrantLight),
            ThemeMode::Light
        );
        assert_eq!(
            ThemeChoice::System.mode(WindowAppearance::Dark),
            ThemeMode::Dark
        );
        assert_eq!(
            ThemeChoice::System.mode(WindowAppearance::VibrantDark),
            ThemeMode::Dark
        );
    }

    /// 手选过就不再问系统。这条钉的是那个 bug 的形状：把 `mode` 写成「先看系统、再
    /// 看选择」，用户亲手点的深色会在桌面换主题的那一刻消失，而且只在那一刻。
    #[test]
    fn a_manual_choice_ignores_the_system() {
        for system in [WindowAppearance::Light, WindowAppearance::Dark] {
            assert_eq!(ThemeChoice::Light.mode(system), ThemeMode::Light);
            assert_eq!(ThemeChoice::Dark.mode(system), ThemeMode::Dark);
        }
    }

    /// 三档在下拉里各说各的，而且六种语言里都翻得出来（ADR-063）。
    ///
    /// 这条替代了原来的「三档循环」（`ThemeChoice::next`）：换成下拉之后没有「下一档」
    /// 了，但「每一档都有一句自己的话」仍然是那个真正的要求——两档共用一句话、或者
    /// 某档在某门语言里落回键名 `themeDark`，下拉里就分不出点的是哪一项。
    #[test]
    fn the_three_stops_are_each_named() {
        const STOPS: [ThemeChoice; 3] =
            [ThemeChoice::System, ThemeChoice::Light, ThemeChoice::Dark];
        assert_eq!(
            STOPS.map(|choice| choice.label(Lang::ZhCn)),
            [
                tr(Lang::ZhCn, "guiFollowSystem"),
                tr(Lang::ZhCn, "themeLight"),
                tr(Lang::ZhCn, "themeDark")
            ]
        );
        assert_eq!(
            STOPS.map(|choice| choice.label(Lang::ZhCn)),
            ["跟随系统", "浅色", "深色"]
        );

        for lang in i18n::LOCALES {
            let labels = STOPS.map(|choice| choice.label(lang));
            assert!(
                labels.iter().all(|label| !label.trim().is_empty()),
                "{} 有空标签",
                lang.code()
            );
            let distinct: std::collections::HashSet<&&str> = labels.iter().collect();
            assert_eq!(
                distinct.len(),
                3,
                "{} 下三档有重名：{labels:?}",
                lang.code()
            );
        }
    }
}

#[cfg(test)]
mod memory_selection {
    use super::*;

    /// The header box is the one control that can act on rows the operator cannot see,
    /// so its two directions are pinned: it adds only visible rows and removes only
    /// visible rows, leaving a hidden tick exactly as it was.
    #[test]
    fn the_header_box_touches_only_the_visible_rows() {
        let mut selection: Vec<String> = Vec::new();
        select_every_visible(&mut selection, &["a".to_string(), "b".to_string()]);
        assert_eq!(selection, ["a", "b"]);

        // Now everything visible is ticked, so the second click unticks those two and
        // leaves the row the filter hides.
        selection.push("hidden".to_string());
        select_every_visible(&mut selection, &["a".to_string(), "b".to_string()]);
        assert_eq!(selection, ["hidden"]);

        // A partial selection fills the gap and keeps the order things were ticked in:
        // the toolbar prints a count, but the list is also what the delete receives.
        let mut selection = vec!["b".to_string(), "hidden".to_string()];
        select_every_visible(
            &mut selection,
            &["a".to_string(), "b".to_string(), "c".to_string()],
        );
        assert_eq!(selection, ["b", "hidden", "a", "c"]);

        // No rows in view is not "everything ticked": nothing is added, nothing goes.
        let mut selection = vec!["a".to_string()];
        select_every_visible(&mut selection, &[]);
        assert_eq!(selection, ["a"]);
    }

    /// One box is one id — but an id stored twice still loses both copies at once,
    /// which is the rule the agent editor's MCP chips already follow.
    #[test]
    fn one_tick_is_one_id() {
        let mut selection = vec!["a".to_string(), "a".to_string()];
        toggle_selection_id(&mut selection, "a".to_string());
        assert!(selection.is_empty(), "every copy goes at once");

        toggle_selection_id(&mut selection, "b".to_string());
        assert_eq!(selection, ["b"]);
    }

    /// The store ignores ids that are already gone, so the two numbers can differ. The
    /// sentence has to say both, or "3" reads as if the batch did less than asked.
    #[test]
    fn the_count_says_what_was_actually_removed() {
        assert_eq!(batch_delete_notice(3, 3, Lang::ZhCn), "已删除 3 条。");
        assert_eq!(
            batch_delete_notice(1, 3, Lang::ZhCn),
            "已删除 1 条；其余 2 条已不存在。"
        );
        assert_eq!(
            batch_delete_notice(0, 2, Lang::ZhCn),
            "已删除 0 条；其余 2 条已不存在。"
        );
        // 另一档也过一遍：占位符是按顺序换的，换错顺序这句话就会把两个数字对调。
        assert_eq!(
            batch_delete_notice(1, 3, Lang::En),
            "Deleted 1; the other 2 no longer exist."
        );
    }
}
