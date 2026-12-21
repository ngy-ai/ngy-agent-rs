//! The task window's background run, live subscription and safety tick
//! (ADR-100 / ADR-261): the pure decisions the loops rest on and the wiring that
//! replaced the one-second full re-read with the in-process live bus.

use agent_rs::live::{LiveMessage, TaskUpdate};

use crate::pages::tasks::live::{LiveRefresh, plan_live_refresh};
use crate::pages::tasks::runtime::{live_task_work, status_row_differs, task_running_status};

#[test]
fn running_statuses_follow_the_source_set() {
    for status in [
        "running",
        "waiting",
        "pending",
        "in_progress",
        "processing",
        "started",
        "  Running ",
        "In  Progress",
    ] {
        assert!(task_running_status(status), "{status:?} is still in flight");
    }
    for status in ["success", "failed", "stopped", "reverted", "", "completed"] {
        assert!(!task_running_status(status), "{status:?} is settled");
    }
}

#[test]
fn the_poll_lives_while_own_run_or_selected_turn_is_in_flight() {
    assert!(live_task_work(true, None));
    assert!(live_task_work(true, Some("failed")));
    assert!(live_task_work(false, Some("running")));
    assert!(live_task_work(false, Some("waiting")));
    // Its own run finished and the selected turn settled: the one-second timer
    // stops instead of waking an idle window forever.
    assert!(!live_task_work(false, None));
    assert!(!live_task_work(false, Some("success")));
    assert!(!live_task_work(false, Some("stopped")));
}

#[test]
fn the_safety_tick_only_refreshes_when_the_stored_status_moved() {
    assert!(!status_row_differs(Some("running"), Some("running")));
    assert!(status_row_differs(Some("running"), Some("success")));
    assert!(status_row_differs(Some("running"), None));
    assert!(!status_row_differs(None, None));
    assert!(status_row_differs(None, Some("running")));
}

fn topics(list: &[&str]) -> LiveMessage {
    LiveMessage::Topics(list.iter().map(|topic| topic.to_string()).collect())
}

fn task_event(task_id: &str) -> LiveMessage {
    LiveMessage::Task {
        task_id: task_id.to_string(),
        update: TaskUpdate::Event {
            event_id: "event-1".to_string(),
        },
    }
}

fn task_status(task_id: &str) -> LiveMessage {
    LiveMessage::Task {
        task_id: task_id.to_string(),
        update: TaskUpdate::Status {
            status: "success".to_string(),
        },
    }
}

#[test]
fn live_messages_plan_the_refresh_they_invalidate() {
    // An event for the selected task refreshes the log only: no task-list read.
    assert_eq!(
        plan_live_refresh(Some("t-1"), &[task_event("t-1")]),
        LiveRefresh {
            events: true,
            ..LiveRefresh::default()
        }
    );
    // A status frame reloads the console and the log; an event for another task
    // does not refresh the selected log.
    assert_eq!(
        plan_live_refresh(Some("t-1"), &[task_event("t-2")]),
        LiveRefresh::default()
    );
    assert_eq!(
        plan_live_refresh(Some("t-1"), &[task_status("t-1")]),
        LiveRefresh {
            tasks: true,
            events: true,
            ..LiveRefresh::default()
        }
    );
    // App topics fan out per group; "sessions" is part of the console read.
    assert_eq!(
        plan_live_refresh(
            None,
            &[topics(&["sessions", "context", "schedules", "memories"])]
        ),
        LiveRefresh {
            tasks: true,
            events: true,
            context: true,
            schedules: true,
            memories: true,
            ..LiveRefresh::default()
        }
    );
    // 其余资源组各自落到对应的刷新位（ADR-293）；`workspaces` 与源
    // `/api/workspaces` 一样连带 tasks（工作区被删会解绑会话）。
    assert_eq!(
        plan_live_refresh(
            None,
            &[topics(&[
                "workspaces",
                "agents",
                "skills",
                "tools",
                "models",
                "providers",
                "mcp",
                "config",
                "permissions",
                "denylist",
            ])]
        ),
        LiveRefresh {
            tasks: true,
            events: true,
            workspaces: true,
            agents: true,
            skills: true,
            tools: true,
            models: true,
            providers: true,
            mcp: true,
            config: true,
            permissions: true,
            denylist: true,
            ..LiveRefresh::default()
        }
    );
    assert_eq!(
        plan_live_refresh(None, &[topics(&["unknown"])]),
        LiveRefresh::default()
    );
}

#[test]
fn every_cross_process_topic_maps_to_a_refresh() {
    // `data_version` 不区分资源组，跨进程一次会带上全部主题；每个主题都必须
    // 落到一个刷新位，否则某个页面在另一个窗口改动后仍是旧数据（ADR-293）。
    let plan = plan_live_refresh(
        None,
        &[LiveMessage::Topics(agent_rs::live::cross_process_topics())],
    );
    assert_eq!(
        plan,
        LiveRefresh {
            tasks: true,
            events: true,
            context: true,
            schedules: true,
            memories: true,
            workspaces: true,
            agents: true,
            skills: true,
            tools: true,
            models: true,
            providers: true,
            mcp: true,
            config: true,
            permissions: true,
            denylist: true,
        }
    );
}

#[test]
fn the_window_subscribes_to_the_live_bus_instead_of_repolling_every_second() {
    let construct = include_str!("../shell/construct.rs");
    assert!(construct.contains("shell.start_live_updates(cx);"));
    assert!(construct.contains("shell.start_cross_process_updates(cx);"));

    let live = include_str!("../pages/tasks/live.rs");
    assert!(live.contains("agent_rs::live::subscribe_all()"));
    assert!(live.contains("apply_live_updates"));
    assert!(live.contains("store.data_version()"));
    assert!(live.contains("CrossProcessWatch::starting_at(baseline)"));
    assert!(live.contains("cross_process_topics()"));
    for reload in [
        "self.reload_workspaces()",
        "self.reload_agents()",
        "self.reload_skills()",
        "self.reload_llm()",
        "self.reload_mcp()",
        "self.reload_config()",
        "self.reload_network()",
        "self.reload_policies()",
    ] {
        assert!(live.contains(reload), "apply_live_updates missing {reload}");
    }

    let runtime = include_str!("../pages/tasks/runtime.rs");
    let poll = runtime
        .find("pub(crate) fn ensure_task_poll")
        .expect("ensure_task_poll");
    let tick = &runtime[poll..];
    let end = tick
        .find("/// 选中的任务在库里的状态")
        .expect("helper after the tick");
    let tick = &tick[..end];
    assert!(tick.contains("if this.selected_task_status_changed() {"));
    assert_eq!(
        tick.matches("reload_console()").count(),
        1,
        "the one-second tick must not reload the console unconditionally"
    );
    assert_eq!(tick.matches("refresh_selected_events()").count(), 1);
}

#[test]
fn the_window_stop_button_goes_through_the_shared_stop_task() {
    let runtime = include_str!("../pages/tasks/runtime.rs");
    let start = runtime
        .find("pub(crate) fn stop_composer_task")
        .expect("stop_composer_task");
    let rest = &runtime[start..];
    let end = rest
        .find("pub(crate) fn watch_selected_task")
        .expect("the next method");
    let body = &rest[..end];
    assert!(
        body.contains("agent_rs::task_stop::stop_task(store, &active.task_id)"),
        "the click settles through the shared stop_task (signal + settle + publish)"
    );
}
