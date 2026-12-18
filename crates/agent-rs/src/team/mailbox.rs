//! Per-agent inboxes, kept outside every model's context, from
//! `agent/agent_loop/team/mailbox.py`.
//!
//! Reads are destructive: a message is delivered once, to the one consumer
//! that takes it. A condition variable wakes an idle teammate the moment a
//! message lands.

use std::collections::HashMap;
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::jsonutil::truthy;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

fn recipient_of(message: &Value) -> String {
    match message.get("to") {
        Some(value) if truthy(value) => match value {
            Value::String(text) => text.clone(),
            other => pycompat::str_of(other),
        },
        _ => String::new(),
    }
}

pub struct Mailbox {
    boxes: Mutex<HashMap<String, Vec<Value>>>,
    arrived: Condvar,
}

impl Default for Mailbox {
    fn default() -> Self {
        Self::new()
    }
}

impl Mailbox {
    pub fn new() -> Self {
        Self {
            boxes: Mutex::new(HashMap::new()),
            arrived: Condvar::new(),
        }
    }

    /// Append one message to its recipient's inbox and wake any waiter.
    pub fn send(&self, message: Value) {
        let recipient = recipient_of(&message);
        {
            let mut boxes = lock(&self.boxes);
            boxes.entry(recipient).or_default().push(message);
        }
        self.arrived.notify_all();
    }

    /// Enqueue a batch under one lock and wake waiters once. A teammate's
    /// result and idle notice are one work transition; a waiter should see
    /// both rather than racing the gap between two notifications.
    pub fn send_many(&self, messages: Vec<Value>) {
        if messages.is_empty() {
            return;
        }
        {
            let mut boxes = lock(&self.boxes);
            for message in messages {
                let recipient = recipient_of(&message);
                boxes.entry(recipient).or_default().push(message);
            }
        }
        self.arrived.notify_all();
    }

    /// Take everything waiting for `agent`; empty when nothing is.
    pub fn read(&self, agent: &str) -> Vec<Value> {
        let mut boxes = lock(&self.boxes);
        boxes.remove(agent).unwrap_or_default()
    }

    /// How many messages are waiting, without consuming them.
    pub fn pending(&self, agent: &str) -> usize {
        let boxes = lock(&self.boxes);
        boxes.get(agent).map(Vec::len).unwrap_or(0)
    }

    /// Block until `agent` has mail, then take all of it.
    pub fn wait(&self, agent: &str, timeout: Option<f64>) -> Vec<Value> {
        let deadline = timeout.and_then(|seconds| {
            if seconds.is_finite() {
                Some(Instant::now() + Duration::from_secs_f64(seconds.max(0.0)))
            } else {
                None
            }
        });
        let mut boxes = lock(&self.boxes);
        loop {
            if boxes.get(agent).is_some_and(|items| !items.is_empty()) {
                return boxes.remove(agent).unwrap_or_default();
            }
            match deadline {
                None => {
                    boxes = self
                        .arrived
                        .wait(boxes)
                        .unwrap_or_else(|error| error.into_inner());
                }
                Some(deadline) => {
                    let now = Instant::now();
                    if now >= deadline {
                        return Vec::new();
                    }
                    let (guard, _) = self
                        .arrived
                        .wait_timeout(boxes, deadline - now)
                        .unwrap_or_else(|error| error.into_inner());
                    boxes = guard;
                }
            }
        }
    }
}
