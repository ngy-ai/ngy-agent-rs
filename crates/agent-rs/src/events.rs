//! Task event publication, from `agent/events.py` + `dao/tasks.py`.
//!
//! One emitter travels with a run: every event the loop, the tool registry and the
//! runner publish goes through it, so the window can read the same rows the source's
//! live stream would have pushed. Tests use the in-memory sink and read the events
//! back in order.

use std::sync::{Arc, Mutex};

use dao_rs::{NewEvent, Store};
use serde_json::Value;

use crate::jsonutil::dumps;

/// Where an emitter's events go: the database in the window, a vector in tests.
pub trait EventSink: Send + Sync {
    fn emit(&self, event: NewEvent);
}

/// Appends through a store connection owned by the run.
pub struct StoreSink {
    pub store: Arc<Mutex<Store>>,
}

impl EventSink for StoreSink {
    fn emit(&self, event: NewEvent) {
        let status_after = {
            let Ok(store) = self.store.lock() else {
                return;
            };
            if store.append_event(&event).is_err() {
                return;
            }
            // `record_task_event`: an event that parks the run on the user flips
            // an in-flight task to waiting, and the answer flips it back.
            let mut status_after = None;
            if let Some(target) = crate::live::status_for_event(&event.category)
                && matches!(
                    store.task_status(&event.task_id),
                    Ok(Some(current)) if crate::live::is_in_flight(&current)
                )
                && store.update_task_status(&event.task_id, target).is_ok()
            {
                status_after = store.task_status(&event.task_id).ok().flatten();
            }
            status_after
        };
        // The source publishes the event frame even when the task row was gone
        // (`append_event` silently dropped it); only a store error skips it.
        crate::live::publish_task_event(&event.task_id, &event.event_id);
        if let Some(status) = status_after {
            crate::live::publish_task_status(&event.task_id, &status);
        }
    }
}

/// Collects events in memory; tests read them back.
#[derive(Default)]
pub struct VecSink {
    events: Mutex<Vec<NewEvent>>,
}

impl VecSink {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn snapshot(&self) -> Vec<NewEvent> {
        self.events
            .lock()
            .map(|events| events.clone())
            .unwrap_or_default()
    }
}

impl EventSink for VecSink {
    fn emit(&self, event: NewEvent) {
        if let Ok(mut events) = self.events.lock() {
            events.push(event);
        }
    }
}

/// Publishes task events with the source's category/title/data shape.
#[derive(Clone)]
pub struct EventEmitter {
    task_id: Option<String>,
    sink: Option<Arc<dyn EventSink>>,
}

impl EventEmitter {
    pub fn new(task_id: Option<String>, sink: Option<Arc<dyn EventSink>>) -> Self {
        Self { task_id, sink }
    }

    /// An emitter that drops everything, for unit tests of tools and pure helpers.
    pub fn disabled() -> Self {
        Self {
            task_id: None,
            sink: None,
        }
    }

    pub fn task_id(&self) -> Option<&str> {
        self.task_id.as_deref()
    }

    /// Publish one event. `data` is serialized the way the source stored it
    /// (`json.dumps(data, default=str, ensure_ascii=False)`).
    pub fn publish(&self, category: &str, title: &str, data: Value, collapsed: bool) {
        let (Some(task_id), Some(sink)) = (self.task_id.as_deref(), self.sink.as_ref()) else {
            return;
        };
        let event = NewEvent::new(task_id, category, title, dumps(&data), collapsed);
        sink.emit(event);
    }

    /// Convenience for the diagnostic rows (`debug` / `error` categories); the
    /// source's emitter defaults every event it publishes to `collapsed=True`.
    pub fn debug(&self, title: &str, data: Value) {
        self.publish("debug", title, data, true);
    }

    pub fn error(&self, title: &str, data: Value) {
        self.publish("error", title, data, true);
    }
}
