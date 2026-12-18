//! In-process live-update bus, from `commons/live_updates.py`,
//! `commons/task_stream.py` and `commons/app_events.py` (ADR 0036 / ADR 0037).
//!
//! The Python web admin keeps the browser and the task thread in different
//! processes, so the bus hands frames to WebSocket endpoints. The desktop
//! window and its runner threads share one process; the same bus wakes the
//! window directly. The database stays the source of truth: a frame only says
//! "this changed now" and the window re-reads what it renders. Nothing is
//! buffered — a message published with no subscriber is dropped on purpose.

use std::sync::{Mutex, OnceLock};

use flume::{Receiver, Sender};

/// App-level topic names (`commons/app_events.py`), the shell's vocabulary.
pub const TOPIC_TASKS: &str = "tasks";
pub const TOPIC_CONTEXT: &str = "context";
pub const TOPIC_SESSIONS: &str = "sessions";
pub const TOPIC_SCHEDULES: &str = "schedules";
pub const TOPIC_MEMORIES: &str = "memories";
/// The one topic `app_events.publish` fans out to (`app_events.TOPIC`).
pub const APP_TOPIC: &str = "app";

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
    Task {
        task_id: String,
        update: TaskUpdate,
    },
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

pub fn publish_task_event(task_id: &str, event_id: &str) {
    hub().publish_task_event(task_id, event_id);
}

pub fn publish_task_status(task_id: &str, status: &str) {
    hub().publish_task_status(task_id, status);
}

pub fn publish_topics(topics: &[&str]) {
    hub().publish_topics(topics);
}
