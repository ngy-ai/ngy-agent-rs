//! 任务台的实时更新订阅（ADR-261）。
//!
//! 源经 WebSocket 把任务事件、状态与资源组失效推给页面（`taskStream.js` /
//! `appStream.js`，ADR 0036/0037）。桌面窗口和后台线程在同一个进程里，由
//! `agent_rs::live` 的进程内总线直接把同样的失效帧送到窗口；窗口收到后按需
//! 重读 SQLite——库始终是唯一真相，总线只负责说「现在变了」。没有订阅者时消息
//! 直接丢弃，不缓存，也不会把一次错过的帧变成一份过期数据。

use agent_rs::live::{LiveMessage, TaskUpdate};

use crate::*;

/// 一批 live 帧要重读哪些东西：源 app 资源组（ADR 0037）加上选中任务主题
/// （ADR 0036）。`tasks` 是任务台（会话 + 任务行），`events` 是选中任务的日志与
/// 详情；状态帧归入 `tasks` 并连带刷新 `events`，纯事件帧只刷 `events`。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LiveRefresh {
    pub(crate) tasks: bool,
    pub(crate) events: bool,
    pub(crate) context: bool,
    pub(crate) schedules: bool,
    pub(crate) memories: bool,
}

/// 把一批消息折成一次刷新计划：只有选中任务的帧才刷新日志，其余任务的帧靠
/// `publish_task_status` 顺带发布的 `tasks` 资源组让任务列表跟着更新。
pub(crate) fn plan_live_refresh(selected: Option<&str>, messages: &[LiveMessage]) -> LiveRefresh {
    let mut plan = LiveRefresh::default();
    for message in messages {
        match message {
            LiveMessage::Topics(list) => {
                for topic in list {
                    match topic.as_str() {
                        "tasks" | "sessions" => plan.tasks = true,
                        "context" => plan.context = true,
                        "schedules" => plan.schedules = true,
                        "memories" => plan.memories = true,
                        _ => {}
                    }
                }
            }
            LiveMessage::Task { task_id, update } => {
                if selected != Some(task_id.as_str()) {
                    continue;
                }
                match update {
                    TaskUpdate::Event { .. } => plan.events = true,
                    TaskUpdate::Status { .. } => plan.tasks = true,
                }
            }
        }
    }
    if plan.tasks {
        plan.events = true;
    }
    plan
}

impl Shell {
    /// 窗口级的 live 订阅：一个通配订阅同时覆盖 app 资源组与所有任务主题，收到
    /// 后按选中的任务过滤。循环活到窗口销毁（接收端随 future 一起释放）。
    pub(crate) fn start_live_updates(&self, cx: &mut Context<Self>) {
        let rx = agent_rs::live::subscribe_all();
        cx.spawn(async move |this, cx| {
            while let Ok(first) = rx.recv_async().await {
                // 一批紧挨着的帧（一次工具调用的多条事件、状态帧 + 资源组）合成
                // 一次重读，避免每个事件都重读一遍整份日志。
                let mut batch = vec![first];
                while let Ok(next) = rx.try_recv() {
                    batch.push(next);
                }
                let Some(shell) = this.upgrade() else {
                    break;
                };
                let keep_going = shell.update(cx, |this, cx| {
                    this.apply_live_updates(&batch, cx);
                    true
                });
                if !keep_going {
                    break;
                }
            }
        })
        .detach();
    }

    /// 把一批失效帧落到界面上：`tasks` / 选中任务的状态帧重读任务台，选中任务的
    /// 事件帧只重读日志与详情，其余资源组各刷各的页；最后统一重绘。
    pub(crate) fn apply_live_updates(&mut self, messages: &[LiveMessage], cx: &mut Context<Self>) {
        let plan = plan_live_refresh(self.selected_task.as_deref(), messages);
        let mut changed = false;
        if plan.tasks {
            let _ = self.reload_console();
            changed = true;
        }
        if plan.events {
            self.refresh_selected_events();
            changed = true;
        }
        if plan.context {
            self.refresh_context_usage();
            changed = true;
        }
        if plan.schedules {
            let _ = self.reload_schedules();
            changed = true;
        }
        if plan.memories {
            let _ = self.reload_memories();
            changed = true;
        }
        if plan.tasks && self.has_live_task_work() {
            self.ensure_task_poll(cx);
        }
        if changed {
            self.maybe_auto_translate_reasoning(cx);
            cx.notify();
        }
    }
}
