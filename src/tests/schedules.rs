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
        assert_eq!(next_run_label(&schedule("0 9 * * *", false), Lang::ZhCn), "已暂停");
        assert_eq!(next_run_label(&schedule("0 9 31 2 *", true), Lang::ZhCn), "从未");
        assert_eq!(next_run_label(&schedule("不是 cron", true), Lang::ZhCn), "表达式无效");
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
        assert_eq!(permission_mode_label("auto_approve", Lang::ZhCn), "自动批准");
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
    /// `enabled` is an error, `Null` on `model_id` unbinds the model, and `Value(None)`
    /// says "leave it unbound" — which is what the "跟随默认" chip means. Sending
    /// `Unset` for the widgets the form does show would make "unbind the model" a thing
    /// the page cannot express, and sending `null` for the pause switch would turn every
    /// save into a rejection.
    #[test]
    fn only_the_pause_switch_stays_out_of_the_form() {
        let bound = schedule_form_patch(
            "巡检".to_string(),
            "0 6 * * *".to_string(),
            "看看磁盘".to_string(),
            "build".to_string(),
            Some("model-a".to_string()),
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

    /// The "跟随默认" chip must reach the row as "unbind", not as "unchanged".
    ///
    /// This is the one case where `Value(None)` and `Unset` look alike in the UI and
    /// mean opposite things: the first clears a model the row had, the second leaves it
    /// alone. A form that could only say `Unset` would leave an operator unable to
    /// remove a model pin from the desktop, which is exactly what the chip offers.
    #[test]
    fn the_default_chip_clears_the_binding() {
        let patch = schedule_form_patch(
            String::new(),
            "0 6 * * *".to_string(),
            "看看磁盘".to_string(),
            "build".to_string(),
            None,
            None,
            String::new(),
            true,
        );
        assert_eq!(patch.model_id, dao_rs::Patch::Value(None));
        assert_eq!(patch.workspace_id, dao_rs::Patch::Value(None));
        // An empty permission mode is how the row spells "follow the global setting".
        assert_eq!(patch.permission_mode, dao_rs::Patch::Value(String::new()));
        assert_eq!(patch.recurring, dao_rs::Patch::Value(true));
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
