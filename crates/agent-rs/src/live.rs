//! In-process live-update bus, from `commons/live_updates.py`,
//! `commons/task_stream.py` and `commons/app_events.py` (ADR 0036 / ADR 0037).
//!
//! The Python web admin keeps the browser and the task thread in different
//! processes, so the bus hands frames to WebSocket endpoints. The desktop
//! window and its runner threads share one process; the same bus wakes the
//! window directly. The database stays the source of truth: a frame only says
//! "this changed now" and the window re-reads what it renders. Nothing is
//! buffered — a message published with no subscriber is dropped on purpose.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use flume::{Receiver, Sender};

/// App-level topic names (`commons/app_events.py`), the shell's vocabulary.
pub const TOPIC_TASKS: &str = "tasks";
pub const TOPIC_CONTEXT: &str = "context";
pub const TOPIC_SESSIONS: &str = "sessions";
pub const TOPIC_SCHEDULES: &str = "schedules";
pub const TOPIC_MEMORIES: &str = "memories";
pub const TOPIC_WORKSPACES: &str = "workspaces";
pub const TOPIC_AGENTS: &str = "agents";
pub const TOPIC_SKILLS: &str = "skills";
pub const TOPIC_TOOLS: &str = "tools";
pub const TOPIC_MODELS: &str = "models";
pub const TOPIC_PROVIDERS: &str = "providers";
pub const TOPIC_MCP: &str = "mcp";
pub const TOPIC_CONFIG: &str = "config";
pub const TOPIC_PERMISSIONS: &str = "permissions";
pub const TOPIC_DENYLIST: &str = "denylist";
/// The one topic `app_events.publish` fans out to (`app_events.TOPIC`).
pub const APP_TOPIC: &str = "app";

/// How often the window asks SQLite whether another connection committed.
pub const CROSS_PROCESS_POLL_INTERVAL: Duration = Duration::from_millis(250);
/// A local publish inside this window is assumed to explain the next
/// `data_version` bump; the external refresh waits until the process goes quiet.
pub const LOCAL_ECHO_QUIET: Duration = Duration::from_millis(500);

/// Statuses that still count as in flight (`state._IN_FLIGHT_STATUSES`).
pub const IN_FLIGHT_STATUSES: [&str; 2] = ["running", "waiting"];

/// One update on a task's topic (`task_stream.hub`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TaskUpdate {
    Event { event_id: String },
    Status { status: String },
}

/// One frame a window can receive: a task update on its task's topic, or the
/// resource groups an app-level write invalidated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LiveMessage {
    Task { task_id: String, update: TaskUpdate },
    Topics(Vec<String>),
}

/// `status_for_event`: the status an event moves its task to, if any.
pub fn status_for_event(category: &str) -> Option<&'static str> {
    match category {
        "permission_request" | "user_question" => Some("waiting"),
        "permission_decision" | "user_answer" => Some("running"),
        _ => None,
    }
}

pub fn is_in_flight(status: &str) -> bool {
    IN_FLIGHT_STATUSES.contains(&status)
}

struct Subscriber {
    /// `None` is the desktop window's wildcard subscription.
    topic: Option<String>,
    sender: Sender<LiveMessage>,
}

/// Topic fan-out (`commons/live_updates.UpdateHub`). The Python sockets are per
/// task and per app; the desktop shell takes one wildcard subscription and
/// filters by the selected task id itself.
#[derive(Default)]
pub struct LiveHub {
    subscribers: Mutex<Vec<Subscriber>>,
    /// Monotonic milliseconds of the last local publish; 0 means none yet.
    last_publish_ms: AtomicU64,
}

impl LiveHub {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<Subscriber>> {
        self.subscribers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn subscribe_filtered(&self, topic: Option<&str>) -> Receiver<LiveMessage> {
        let (sender, receiver) = flume::unbounded();
        self.lock().push(Subscriber {
            topic: topic.map(str::to_string),
            sender,
        });
        receiver
    }

    pub fn subscribe(&self, topic: &str) -> Receiver<LiveMessage> {
        self.subscribe_filtered(Some(topic))
    }

    pub fn subscribe_all(&self) -> Receiver<LiveMessage> {
        self.subscribe_filtered(None)
    }

    pub fn publish(&self, topic: &str, message: LiveMessage) {
        self.mark_publish();
        let mut subscribers = self.lock();
        subscribers.retain_mut(|subscriber| {
            let interested = subscriber
                .topic
                .as_deref()
                .is_none_or(|wanted| wanted == topic);
            !interested || subscriber.sender.send(message.clone()).is_ok()
        });
    }

    pub fn subscriber_count(&self, topic: &str) -> usize {
        let mut subscribers = self.lock();
        subscribers.retain(|subscriber| !subscriber.sender.is_disconnected());
        subscribers
            .iter()
            .filter(|subscriber| subscriber.topic.as_deref() == Some(topic))
            .count()
    }

    fn mark_publish(&self) {
        let now = monotonic_ms();
        self.last_publish_ms.store(now, Ordering::Relaxed);
    }

    /// How long ago this process last published a frame, or `None` if it has
    /// not published anything yet.
    pub fn local_publish_age(&self) -> Option<Duration> {
        let stored = self.last_publish_ms.load(Ordering::Relaxed);
        if stored == 0 {
            return None;
        }
        Some(Duration::from_millis(monotonic_ms().saturating_sub(stored)))
    }

    /// `publish_task_event`: the event row was written; tell the task's topic.
    pub fn publish_task_event(&self, task_id: &str, event_id: &str) {
        self.publish(
            task_id,
            LiveMessage::Task {
                task_id: task_id.to_string(),
                update: TaskUpdate::Event {
                    event_id: event_id.to_string(),
                },
            },
        );
    }

    /// `publish_task_status`: the status frame plus the "tasks" app topic, and
    /// "context" once the turn settled (only a settled turn moves the meter).
    pub fn publish_task_status(&self, task_id: &str, status: &str) {
        self.publish(
            task_id,
            LiveMessage::Task {
                task_id: task_id.to_string(),
                update: TaskUpdate::Status {
                    status: status.to_string(),
                },
            },
        );
        self.publish_topics(&[TOPIC_TASKS]);
        if !is_in_flight(status) {
            self.publish_topics(&[TOPIC_CONTEXT]);
        }
    }

    /// `app_events.publish`: drop empties, dedupe, send one `changed` frame.
    pub fn publish_topics(&self, topics: &[&str]) {
        let mut unique: Vec<String> = Vec::new();
        for topic in topics {
            if topic.is_empty() || unique.iter().any(|seen| seen == topic) {
                continue;
            }
            unique.push((*topic).to_string());
        }
        if unique.is_empty() {
            return;
        }
        self.publish(APP_TOPIC, LiveMessage::Topics(unique));
    }
}

fn monotonic_ms() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    let elapsed = START.get_or_init(Instant::now).elapsed();
    u64::try_from(elapsed.as_millis())
        .unwrap_or(u64::MAX)
        .max(1)
}

/// Cross-process change detector for the window's SQLite connection.
///
/// `PRAGMA data_version` also moves for this process's own runner threads,
/// because they use their own connections. A bump within [`LOCAL_ECHO_QUIET`]
/// of a local publish is therefore treated as our own echo and deferred; once
/// the process goes quiet the pending refresh is released. A bump with no
/// recent local publish (the normal second-window case) fires immediately.
#[derive(Debug, Default)]
pub struct CrossProcessWatch {
    last_version: Option<i64>,
    pending: bool,
}

impl CrossProcessWatch {
    pub fn new() -> Self {
        Self::default()
    }

    /// Seed the detector with the version read at startup so a commit made
    /// before the first timer tick is not mistaken for the baseline.
    pub fn starting_at(version: Option<i64>) -> Self {
        Self {
            last_version: version,
            pending: false,
        }
    }

    pub fn pending(&self) -> bool {
        self.pending
    }

    /// Feed the current `PRAGMA data_version` and the age of the last local
    /// publish. Returns `true` once when the window should refresh from disk.
    pub fn observe(&mut self, version: i64, local_publish_age: Option<Duration>) -> bool {
        if self
            .last_version
            .replace(version)
            .is_some_and(|previous| previous != version)
        {
            self.pending = true;
        }
        if !self.pending {
            return false;
        }
        if local_publish_age.is_some_and(|age| age < LOCAL_ECHO_QUIET) {
            return false;
        }
        self.pending = false;
        true
    }
}

/// The resource groups a change committed by another process can invalidate.
///
/// `PRAGMA data_version` only says "some other connection committed"; it does
/// not name a path the way the Python write middleware does, so one external
/// commit invalidates every group the window renders. The list mirrors
/// `commons/app_events.py`'s vocabulary.
pub fn cross_process_topics() -> Vec<String> {
    [
        TOPIC_TASKS,
        TOPIC_SESSIONS,
        TOPIC_SCHEDULES,
        TOPIC_MEMORIES,
        TOPIC_CONTEXT,
        TOPIC_WORKSPACES,
        TOPIC_AGENTS,
        TOPIC_SKILLS,
        TOPIC_TOOLS,
        TOPIC_MODELS,
        TOPIC_PROVIDERS,
        TOPIC_MCP,
        TOPIC_CONFIG,
        TOPIC_PERMISSIONS,
        TOPIC_DENYLIST,
    ]
    .into_iter()
    .map(str::to_string)
    .collect()
}

static HUB: OnceLock<LiveHub> = OnceLock::new();

/// The process-wide bus: the runner threads and the window must agree on it.
pub fn hub() -> &'static LiveHub {
    HUB.get_or_init(LiveHub::new)
}

pub fn subscribe(topic: &str) -> Receiver<LiveMessage> {
    hub().subscribe(topic)
}

pub fn subscribe_all() -> Receiver<LiveMessage> {
    hub().subscribe_all()
}

pub fn local_publish_age() -> Option<Duration> {
    hub().local_publish_age()
}

pub fn publish_task_event(task_id: &str, event_id: &str) {
    hub().publish_task_event(task_id, event_id);
}

pub fn publish_task_status(task_id: &str, status: &str) {
    hub().publish_task_status(task_id, status);
}

pub fn publish_topics(topics: &[&str]) {
    hub().publish_topics(topics);
}
