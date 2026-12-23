//! The two things about a schedule that are derived rather than stored: its
//! labels (next run, status) and the patch an edit form sends.

use crate::*;

/// The labels the scheduled-task page derives. They are the half of that page no
/// fixture can hold: `next_run_at` is computed from the clock, and a status is a
/// mapping, not a value in a row.
#[cfg(test)]
mod schedule_labels {
    use super::*;

    fn schedule(cron: &str, enabled: bool) -> Schedule {
        Schedule {
            schedule_id: "s".to_string(),
            name: String::new(),
            cron: cron.to_string(),
            prompt: String::new(),
            agent_id: "build".to_string(),
            model_id: None,
            workspace_id: None,
            permission_mode: String::new(),
            enabled,
            recurring: true,
            last_fired: String::new(),
            last_run_at: None,
            created_at: String::new(),
            updated_at: String::new(),
        }
    }

    /// The three states the source distinguishes, and they must not collapse into
    /// one: paused is a decision, "never" is an expression that cannot fire, and a
    /// timestamp is the live answer.
    #[test]
    fn next_run_tells_paused_from_never() {
        assert_eq!(
            next_run_label(&schedule("0 9 * * *", false), Lang::ZhCn),
            "已暂停"
        );
        assert_eq!(
            next_run_label(&schedule("0 9 31 2 *", true), Lang::ZhCn),
            "从未"
        );
        assert_eq!(
            next_run_label(&schedule("不是 cron", true), Lang::ZhCn),
            "表达式无效"
        );
        let next = next_run_label(&schedule("0 9 * * *", true), Lang::ZhCn);
        assert_eq!(next.len(), "2026-12-11 09:00:00".len(), "{next}");
        assert!(next.starts_with("20"), "{next}");
    }

    /// `getTaskStatusText` + `normalizeTaskStatus`: a stored status with odd casing
    /// has to read like the canonical one rather than as "未知".
    #[test]
    fn statuses_read_like_the_source() {
        assert_eq!(task_status_label("waiting", Lang::ZhCn), "等待你的输入");
        assert_eq!(task_status_label(" In_Progress ", Lang::ZhCn), "处理中");
        assert_eq!(task_status_label("nonsense", Lang::ZhCn), "未知");
        assert_eq!(trigger_label("manual", Lang::ZhCn), "手动触发");
        assert_eq!(trigger_label("something", Lang::ZhCn), "定时触发");
        assert_eq!(
            permission_mode_label("auto_approve", Lang::ZhCn),
            "自动批准"
        );
        // Unknown values are shown as themselves, not blanked.
        assert_eq!(permission_mode_label("custom", Lang::ZhCn), "custom");
    }
}

/// The layout budget, checked instead of eyeballed.
///
/// A screenshot shows one window at one size; it cannot say whether the table still
/// fits when someone renames a column or adds one. These numbers can: every page's
/// fixed columns plus both row paddings plus a floor for the elastic column must fit
/// the default window, or the elastic column collapses to nothing and the page
/// silently clips at the right edge — which is exactly the failure a screenshot
/// taken on the wrong machine would also miss.
#[cfg(test)]
mod schedule_form {
    use super::*;

    /// The edit form covers every field except the pause switch.
    ///
    /// The `Unset` / `Null` / `Value` split is instruction, not spelling: `Null` on
    /// `enabled` is an error, while `Value(None)` on `workspace_id` says "no workspace".
    /// The model is required (ADR-331), so the form always sends `Value(Some(id))`.
    /// Sending `Unset` for the widgets the form does show would make clearing a workspace
    /// impossible, and sending `null` for the pause switch would turn every save into a
    /// rejection.
    #[test]
    fn only_the_pause_switch_stays_out_of_the_form() {
        let bound = schedule_form_patch(
            "巡检".to_string(),
            "0 6 * * *".to_string(),
            "看看磁盘".to_string(),
            "build".to_string(),
            "model-a".to_string(),
            Some("ws-1".to_string()),
            "deny_all".to_string(),
            false,
        );
        assert_eq!(bound.name, dao_rs::Patch::Value("巡检".to_string()));
        assert_eq!(bound.cron, dao_rs::Patch::Value("0 6 * * *".to_string()));
        assert_eq!(bound.prompt, dao_rs::Patch::Value("看看磁盘".to_string()));
        assert_eq!(bound.agent_id, dao_rs::Patch::Value("build".to_string()));
        assert_eq!(
            bound.model_id,
            dao_rs::Patch::Value(Some("model-a".to_string()))
        );
        assert_eq!(
            bound.workspace_id,
            dao_rs::Patch::Value(Some("ws-1".to_string()))
        );
        assert_eq!(
            bound.permission_mode,
            dao_rs::Patch::Value("deny_all".to_string())
        );
        assert_eq!(bound.recurring, dao_rs::Patch::Value(false));
        assert_eq!(bound.enabled, dao_rs::Patch::Unset);
    }

    /// 工作区仍可「不指定」，权限仍可用空串表示跟随全局；模型已改成必填，
    /// 表单 patch 总是带一个具体模型（ADR-331）。
    #[test]
    fn workspace_can_clear_while_model_is_always_bound() {
        let patch = schedule_form_patch(
            String::new(),
            "0 6 * * *".to_string(),
            "看看磁盘".to_string(),
            "build".to_string(),
            "model-a".to_string(),
            None,
            String::new(),
            true,
        );
        assert_eq!(
            patch.model_id,
            dao_rs::Patch::Value(Some("model-a".to_string()))
        );
        assert_eq!(patch.workspace_id, dao_rs::Patch::Value(None));
        // An empty permission mode is how the row spells "follow the global setting".
        assert_eq!(patch.permission_mode, dao_rs::Patch::Value(String::new()));
        assert_eq!(patch.recurring, dao_rs::Patch::Value(true));
    }

    fn model(model_id: &str, name: &str) -> Model {
        Model {
            model_id: model_id.to_string(),
            name: name.to_string(),
            provider_id: "provider-1".to_string(),
            provider_name: "Local".to_string(),
            protocol: "openai".to_string(),
            base_url: "http://127.0.0.1:11434/v1".to_string(),
            supports_tool_calls: true,
            supports_image_input: false,
            thinking_mode: true,
            max_input_tokens: 0,
            max_output_tokens: 0,
            created_at: String::new(),
            updated_at: String::new(),
        }
    }

    fn agent(agent_id: &str, name: &str, is_builtin: bool) -> Agent {
        Agent {
            agent_id: agent_id.to_string(),
            name: name.to_string(),
            icon: String::new(),
            description: String::new(),
            system_prompt: String::new(),
            tool_names: None,
            skill_names: Vec::new(),
            mcp_servers: Vec::new(),
            is_builtin,
            created_at: String::new(),
            updated_at: String::new(),
        }
    }

    /// 智能体下拉按源 `agentDisplayName` 的规则写选项：内置走翻译，自定义用名字，
    /// 没名字的退化到 id；新建没有显式选择时默认取列表第一个（源 `effectiveAgentId`）。
    #[test]
    fn agent_dropdown_lists_stored_agents_and_defaults_to_the_first() {
        let agents = vec![
            agent("build", "Build", true),
            agent("custom", "巡检助手", false),
            agent("nameless", "", false),
        ];
        assert_eq!(
            schedule_agent_options(&agents, Lang::ZhCn),
            vec![
                (Some("build".to_string()), "构建".to_string()),
                (Some("custom".to_string()), "巡检助手".to_string()),
                (Some("nameless".to_string()), "nameless".to_string()),
            ]
        );
        assert_eq!(
            effective_schedule_agent(None, &agents),
            Some("build".to_string())
        );
        assert_eq!(
            effective_schedule_agent(Some("custom"), &agents),
            Some("custom".to_string())
        );
        assert_eq!(effective_schedule_agent(None, &[]), None);
    }

    /// 模型下拉只列已配置的模型，没有「跟随 provider 默认」这一项；空 id 不生成
    /// 选项，没名字的模型退回 id。
    #[test]
    fn model_dropdown_lists_only_configured_models() {
        let models = vec![
            model("model-a", "Model A"),
            model("model-b", ""),
            model("  ", "blank"),
        ];
        assert_eq!(
            schedule_model_options(&models),
            vec![
                (Some("model-a".to_string()), "Model A".to_string()),
                (Some("model-b".to_string()), "model-b".to_string()),
            ]
        );
        assert!(
            schedule_model_options(&models)
                .iter()
                .all(|(id, _)| id.is_some())
        );
        assert!(schedule_model_options(&[]).is_empty());
    }

    /// 模型是必填项：空选、空串和纯空白都不能提交，显式选择会去掉首尾空白。
    #[test]
    fn required_model_rejects_empty_choices() {
        assert_eq!(required_schedule_model(None), None);
        assert_eq!(required_schedule_model(Some("")), None);
        assert_eq!(required_schedule_model(Some("   ")), None);
        assert_eq!(
            required_schedule_model(Some(" model-a ")),
            Some("model-a".to_string())
        );
    }

    /// 表单里模型标签改为必填、去掉默认项，提交前拦住空选择；相关文案六语齐全。
    #[test]
    fn the_model_field_is_required_in_the_form() {
        let form = include_str!("../forms/schedule.rs");
        let submit = include_str!("../forms/schedule_submit.rs");
        assert!(form.contains("guiModelRequired"));
        assert!(form.contains("guiPickModel"));
        assert!(submit.contains("guiScheduleModelRequired"));
        assert!(!form.contains("scheduleFormModelDefault"));
        assert!(!form.contains("guiModelOptional"));
        for lang in i18n::LOCALES {
            for key in [
                "guiModelRequired",
                "guiPickModel",
                "guiScheduleModelRequired",
                "guiScheduleNoModels",
            ] {
                assert!(i18n::has_key(lang, key), "{:?} missing {key}", lang);
            }
        }
    }

    /// 表单排布：名称独占一行且在提示词上方；智能体与模型同一行、工作区与权限
    /// 同一行；重复独占一行。智能体不再是文本框。
    #[test]
    fn the_form_rows_follow_the_requested_layout() {
        let source = include_str!("../forms/schedule.rs");
        let name = source.find("guiNameOptional").expect("name field");
        let prompt = source
            .find("guiSchedulePromptPlaceholderRequired")
            .expect("prompt field");
        let agent = source.find("\"schedule-agent\"").expect("agent row");
        let model = source.find("\"schedule-model\"").expect("model row");
        let workspace = source
            .find("\"schedule-workspace\"")
            .expect("workspace row");
        let permission = source
            .find("\"schedule-permission\"")
            .expect("permission row");
        let recurring = source
            .find("\"schedule-recurring\"")
            .expect("recurring row");
        assert!(
            name < prompt && prompt < agent && agent < model && model < workspace,
            "名称 → 提示词 → 智能体 / 模型 → 工作区 / 权限"
        );
        assert!(
            workspace < permission && permission < recurring,
            "工作区 / 权限 → 重复"
        );
        // 同一行：两枚下拉之间没有新的 h_flex 行。
        let agent_row = source[..agent].rfind("h_flex()").expect("agent row start");
        assert!(agent_row < agent);
        assert!(!source[agent..model].contains("h_flex()"));
        let pair_row = source[..workspace]
            .rfind("h_flex()")
            .expect("pair row start");
        assert!(pair_row < workspace);
        assert!(!source[workspace..permission].contains("h_flex()"));
        assert!(source.contains("ScheduleChoice::Agent"));
        assert!(!source.contains("schedule_agent_input"));
    }

    /// The three tabs of the scheduled-task page, translated with the same keys the
    /// source's `TABS` array uses (`scheduleRunningTitle` / `schedulesTitle` /
    /// `scheduleRunsTitle`), and the same default: the definitions tab is where a
    /// schedule is created, so landing on a report first would be a dead end.
    /// 顺序按用户要求固定为 定时任务 → 运行中的任务 → 运行记录。
    #[test]
    fn the_page_has_three_tabs_and_definitions_is_the_default() {
        assert_eq!(ScheduleTab::default(), ScheduleTab::Definitions);
        assert_eq!(
            ScheduleTab::ALL,
            [
                ScheduleTab::Definitions,
                ScheduleTab::Running,
                ScheduleTab::Runs
            ]
        );
        assert_eq!(ScheduleTab::Running.label(Lang::ZhCn), "运行中的任务");
        assert_eq!(ScheduleTab::Definitions.label(Lang::ZhCn), "定时任务");
        assert_eq!(ScheduleTab::Runs.label(Lang::ZhCn), "运行记录");
        assert_eq!(ScheduleTab::Running.label(Lang::En), "Running now");
        assert_eq!(ScheduleTab::Definitions.label(Lang::En), "Scheduled tasks");
        assert_eq!(ScheduleTab::Runs.label(Lang::En), "Run history");
    }
}

/// 周期任务才出现的 crontab 编辑器，以及仅一次时的本地时间换算。
#[cfg(test)]
mod schedule_cron_editor {
    use super::*;
    use chrono::NaiveDateTime;

    fn moment(text: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M").expect("naive timestamp")
    }

    #[test]
    fn presets_are_valid_and_translated_everywhere() {
        for (key, expression) in CRON_PRESETS {
            assert_eq!(cron_rs::validate(expression), None, "{expression}");
            for lang in i18n::LOCALES {
                assert!(i18n::has_key(lang, key), "{:?} missing {key}", lang);
            }
        }
        assert_eq!(normalize_cron("  0   9 * * *  "), DEFAULT_CRON);
        assert_eq!(normalize_cron("*/5\t* * * *"), "*/5 * * * *");
    }

    #[test]
    fn cron_feedback_shows_three_next_runs() {
        let now = moment("2026-12-23 10:00");
        match cron_feedback("0 9 * * *", now) {
            CronFeedback::Next(fires) => {
                assert_eq!(
                    fires,
                    vec![
                        moment("2026-12-24 09:00"),
                        moment("2026-12-25 09:00"),
                        moment("2026-12-26 09:00")
                    ]
                );
            }
            other => panic!("expected next runs, got {other:?}"),
        }
    }

    #[test]
    fn cron_feedback_distinguishes_empty_invalid_and_never() {
        let now = moment("2026-12-23 10:00");
        assert_eq!(cron_feedback("   ", now), CronFeedback::Empty);
        assert!(matches!(
            cron_feedback("60 9 * * *", now),
            CronFeedback::Invalid(message) if message.contains("minute")
        ));
        assert_eq!(cron_feedback("0 9 31 2 *", now), CronFeedback::Never);
    }

    #[test]
    fn once_time_converts_to_a_one_shot_cron_and_back() {
        let now = moment("2026-12-23 10:00");
        let (parsed, cron) = check_once_at("2026-12-24 09:30", now).expect("future time");
        assert_eq!(parsed, moment("2026-12-24 09:30"));
        assert_eq!(cron, "30 9 24 12 *");
        assert_eq!(
            once_at_from_cron(&cron, now).as_deref(),
            Some("2026-12-24 09:30")
        );
    }

    #[test]
    fn once_time_rejects_bad_format_past_and_far_dates() {
        let now = moment("2026-12-23 10:00");
        assert_eq!(
            check_once_at("明天九点", now).unwrap_err(),
            OnceAtError::Format
        );
        assert_eq!(
            check_once_at("2026-12-23 10:00", now).unwrap_err(),
            OnceAtError::Past
        );
        assert_eq!(
            check_once_at("2028-01-01 09:00", now).unwrap_err(),
            OnceAtError::OutOfRange
        );
    }

    #[test]
    fn submitted_cron_uses_crontab_only_when_recurring() {
        let now = moment("2026-12-23 10:00");
        assert_eq!(
            submitted_cron(true, "  0   9 * * * ", "2026-12-24 09:30", now).unwrap(),
            "0 9 * * *"
        );
        assert_eq!(
            submitted_cron(false, "0 9 * * *", "2026-12-24 09:30", now).unwrap(),
            "30 9 24 12 *"
        );
    }

    /// 表单源码里 crontab 只能在 `if self.schedule_recurring` 分支出现，且它紧跟在
    /// 「重复」一行之后；仅一次走另一支，不会把 crontab 留在屏幕上。
    #[test]
    fn crontab_editor_is_only_built_for_recurring() {
        let source = include_str!("../forms/schedule.rs");
        let repeat_row = source.find("schedule-recurring").expect("repeat row");
        let group = source
            .find("let mut repeat_group = v_flex()")
            .expect("repeat group");
        let branch = repeat_row
            + source[repeat_row..]
                .find("if self.schedule_recurring")
                .expect("recurring branch");
        let cron = source.find("cron_editor(").expect("cron editor");
        let once = source.find("once_editor(").expect("once editor");
        assert!(
            group < repeat_row && repeat_row < branch,
            "repeat row precedes timing"
        );
        assert!(branch < cron && cron < once, "cron is the recurring branch");
        assert!(
            source[group..branch].contains(".gap_2()"),
            "repeat row and timing editor must share one close vertical group"
        );
    }
}

/// 定时任务页对照源 `ScheduledTasksPage.jsx` / `ScheduleList.jsx` /
/// `ScheduleRunsPanel.jsx` 后补齐的细节（ADR-342）。
#[cfg(test)]
mod schedule_page_audit {
    use super::*;

    #[test]
    fn run_task_fallback_is_the_first_eight_characters_without_an_ellipsis() {
        assert_eq!(task_id_prefix("1234567890"), "12345678");
        assert_eq!(task_id_prefix("short"), "short");
        assert_eq!(task_id_prefix("任务标识一二三四五六"), "任务标识一二三四");
    }

    #[test]
    fn prompt_length_uses_the_trimmed_character_count_and_source_limit() {
        assert_eq!(schedule_prompt_chars("  你好  "), 2);
        let at_limit = "字".repeat(dao_rs::MAX_SCHEDULE_PROMPT_CHARS);
        let over_limit = "字".repeat(dao_rs::MAX_SCHEDULE_PROMPT_CHARS + 1);
        assert!(!schedule_prompt_too_long(&at_limit));
        assert!(schedule_prompt_too_long(&over_limit));
        assert!(schedule_prompt_too_long(&format!("  {over_limit}  ")));
    }

    #[test]
    fn running_and_run_rows_have_explicit_open_buttons() {
        let page = include_str!("../pages/schedules.rs");
        assert!(page.matches("scheduleRunsOpen").count() >= 2);
        assert!(page.contains("running-open-"));
        assert!(page.contains("run-open-"));
        assert!(page.contains("app.stop_propagation()"));
        assert!(page.contains("task_id_prefix(&run.task_id)"));
        let selection = include_str!("../shell/selection.rs");
        assert!(selection.contains("if task_id.is_empty()"));
        assert!(selection.contains("select_console_session(session_id, window, cx)"));
    }

    #[test]
    fn run_history_header_and_badge_words_match_the_source() {
        let cards = include_str!("../ui/cards.rs");
        assert!(cards.contains("tr(lang, \"scheduleRunsTask\")"));
        assert!(cards.contains("SCHEDULE_ACTION_WIDTH"));
        assert!(cards.contains("tr(lang, \"scheduleEnabledOff\")"));
        let page = include_str!("../pages/schedules.rs");
        assert!(page.contains("tr(self.lang, \"scheduleDelete\")"));
        assert!(page.contains("format!(\"{} - {}\""));
    }

    #[test]
    fn form_checks_prompt_and_cron_before_submitting() {
        let form = include_str!("../forms/schedule.rs");
        let submit = include_str!("../forms/schedule_submit.rs");
        assert!(form.contains("scheduleFormPromptTooLong"));
        assert!(form.contains(".disabled(prompt_too_long)"));
        assert!(form.contains("Button::new(\"submit-schedule\")"));
        assert!(submit.contains("scheduleFormCronRequired"));
        assert!(submit.contains("scheduleFormPromptRequired"));
        assert!(submit.contains("schedule_prompt_too_long(&prompt)"));
    }
}
