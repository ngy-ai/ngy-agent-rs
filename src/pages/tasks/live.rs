//! 任务台的实时更新订阅（ADR-261）。
//!
//! 源经 WebSocket 把任务事件、状态与资源组失效推给页面（`taskStream.js` /
//! `appStream.js`，ADR 0036/0037）。桌面窗口和后台线程在同一个进程里，由
//! `agent_rs::live` 的进程内总线直接把同样的失效帧送到窗口；窗口收到后按需
//! 重读 SQLite——库始终是唯一真相，总线只负责说「现在变了」。没有订阅者时消息
//! 直接丢弃，不缓存，也不会把一次错过的帧变成一份过期数据。

use agent_rs::live::{
    CROSS_PROCESS_POLL_INTERVAL, CrossProcessWatch, LiveMessage, TaskUpdate, cross_process_topics,
    local_publish_age,
};

use crate::*;

/// 一批 live 帧要重读哪些东西：源 app 资源组（ADR 0037）加上选中任务主题
/// （ADR 0036）。`tasks` 是任务台（会话 + 任务行），`events` 是选中任务的日志与
/// 详情；状态帧归入 `tasks` 并连带刷新 `events`，纯事件帧只刷 `events`。
/// 其余字段一一对应源 `App.jsx::refreshTopics` 的页面数据组（ADR-293）。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LiveRefresh {
    pub(crate) tasks: bool,
    pub(crate) events: bool,
    pub(crate) context: bool,
    pub(crate) schedules: bool,
    pub(crate) memories: bool,
    pub(crate) workspaces: bool,
    pub(crate) agents: bool,
    pub(crate) skills: bool,
    pub(crate) tools: bool,
    pub(crate) models: bool,
    pub(crate) providers: bool,
    pub(crate) mcp: bool,
    pub(crate) config: bool,
    pub(crate) permissions: bool,
    pub(crate) denylist: bool,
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
                        // 源 `/api/workspaces` 同时发布 workspaces / sessions / tasks；
                        // 工作区被删会解绑会话，任务行也要跟着重读。
                        "workspaces" => {
                            plan.workspaces = true;
                            plan.tasks = true;
                        }
                        "context" => plan.context = true,
                        "schedules" => plan.schedules = true,
                        "memories" => plan.memories = true,
                        "agents" => plan.agents = true,
                        "skills" => plan.skills = true,
                        "tools" => plan.tools = true,
                        "models" => plan.models = true,
                        "providers" => plan.providers = true,
                        "mcp" => plan.mcp = true,
                        "config" => plan.config = true,
                        "permissions" => plan.permissions = true,
                        "denylist" => plan.denylist = true,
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

    /// 第二个窗口写同一个库时，本进程的 LiveHub 收不到对方的发布。窗口自己的
    /// SQLite 连接每 250ms 读一次 `PRAGMA data_version`；别的连接提交后该值变化，
    /// 这里把它折成一次普通的 live 刷新计划。本进程 runner 用独立连接写库也会
    /// 推高该值，所以 `CrossProcessWatch` 在本地刚发布过的 500ms 内先压住，
    /// 等安静后再补一次刷新，避免与进程内帧重复刷屏。
    pub(crate) fn start_cross_process_updates(&self, cx: &mut Context<Self>) {
        if self.store.is_none() {
            return;
        }
        let baseline = self
            .store
            .as_ref()
            .and_then(|store| store.data_version().ok());
        cx.spawn(async move |this, cx| {
            let mut watch = CrossProcessWatch::starting_at(baseline);
            loop {
                cx.background_executor()
                    .timer(CROSS_PROCESS_POLL_INTERVAL)
                    .await;
                let Some(shell) = this.upgrade() else {
                    break;
                };
                let keep_going = shell.update(cx, |this, cx| {
                    let Some(store) = &this.store else {
                        return false;
                    };
                    let Ok(version) = store.data_version() else {
                        return true;
                    };
                    if watch.observe(version, local_publish_age()) {
                        this.apply_live_updates(&[LiveMessage::Topics(cross_process_topics())], cx);
                    }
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
        if plan.workspaces {
            let _ = self.reload_workspaces();
            changed = true;
        }
        if plan.agents {
            let _ = self.reload_agents();
            changed = true;
        }
        if plan.skills {
            let _ = self.reload_skills();
            changed = true;
        }
        if plan.tools {
            self.data.tools = dao_rs::tool_count();
            changed = true;
        }
        // Provider 改动会连带模型行的 provider_name / protocol，源也把两个
        // topic 一起发布；`reload_llm` 本来就是一次重读两张表。
        if plan.models || plan.providers {
            let _ = self.reload_llm();
            changed = true;
        }
        if plan.mcp {
            let _ = self.reload_mcp();
            changed = true;
        }
        if plan.config {
            let _ = self.reload_config();
            let _ = self.reload_network();
            // 源的 config 分支还会刷新模型：翻译面板的模型下拉来自这里。
            let _ = self.reload_llm();
            changed = true;
        }
        // 白名单与黑名单是同一页对，`reload_policies` 一次重读两张表。
        if plan.permissions || plan.denylist {
            let _ = self.reload_policies();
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
