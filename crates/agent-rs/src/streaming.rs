//! Fold streamed deltas back into one assistant message (`agent/streaming.py`).

use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value, json};

use crate::jsonutil::truthy;

/// One increment of a streamed completion, in OpenAI's delta shape.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StreamDelta {
    pub content: String,
    pub reasoning: String,
    pub tool_calls: Vec<ToolCallFragment>,
    pub finish_reason: Option<String>,
    pub usage: Option<Map<String, Value>>,
}

/// One raw fragment of a streamed tool call; arguments arrive in pieces.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ToolCallFragment {
    pub index: i64,
    pub id: String,
    pub name: String,
    pub arguments: String,
}

/// One turn's worth of streamed output, already assembled.
#[derive(Debug, Clone, PartialEq)]
pub struct StreamedCompletion {
    pub message: Value,
    pub finish_reason: Option<String>,
    pub usage: Option<Value>,
    pub chunk_count: usize,
    pub first_token_ms: Option<i64>,
    pub duration_ms: i64,
}

impl StreamedCompletion {
    pub fn content(&self) -> String {
        self.message
            .get("content")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    }

    pub fn reasoning(&self) -> String {
        self.message
            .get("reasoning_content")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    }

    /// The OpenAI-shaped payload the event log's raw viewer and token tiles read.
    pub fn raw_response(&self, model: &str, provider: &str) -> Value {
        let mut payload = json!({
            "object": "chat.completion",
            "model": model,
            "choices": [{
                "index": 0,
                "message": self.message,
                "finish_reason": self.finish_reason,
            }],
            "stream": true,
            "chunk_count": self.chunk_count,
        });
        if let Value::Object(map) = &mut payload {
            if !provider.is_empty() {
                map.insert("provider".to_string(), Value::String(provider.to_string()));
            }
            if let Some(usage) = &self.usage {
                if truthy(usage) {
                    map.insert("usage".to_string(), usage.clone());
                }
            }
        }
        payload
    }
}

fn now_seconds() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs_f64())
        .unwrap_or(0.0)
}

#[derive(Debug, Clone)]
struct ToolSlot {
    id: String,
    name: String,
    arguments: String,
}

/// `StreamAccumulator`: collects deltas until the stream ends.
pub struct StreamAccumulator<F: FnMut() -> f64> {
    clock: F,
    content: Vec<String>,
    reasoning: Vec<String>,
    tool_calls: BTreeMap<i64, ToolSlot>,
    finish_reason: Option<String>,
    usage: Option<Map<String, Value>>,
    chunk_count: usize,
    started_at: f64,
    first_token_at: Option<f64>,
}

impl<F: FnMut() -> f64> StreamAccumulator<F> {
    pub fn new(mut clock: F) -> Self {
        let started_at = clock();
        Self {
            clock,
            content: Vec::new(),
            reasoning: Vec::new(),
            tool_calls: BTreeMap::new(),
            finish_reason: None,
            usage: None,
            chunk_count: 0,
            started_at,
            first_token_at: None,
        }
    }

    fn resolve_tool_index(&self, fragment: &ToolCallFragment) -> i64 {
        let index = fragment.index;
        if fragment.id.is_empty() {
            return index;
        }
        if let Some(existing) = self.tool_calls.get(&index) {
            if !existing.id.is_empty() && existing.id != fragment.id {
                // A server that restarts the index for the next call: keep the calls
                // apart instead of gluing two into one malformed entry.
                return self.tool_calls.keys().next_back().copied().unwrap_or(0) + 1;
            }
        }
        index
    }

    pub fn feed(&mut self, delta: StreamDelta) {
        self.chunk_count += 1;
        if !delta.content.is_empty() {
            self.content.push(delta.content);
            if self.first_token_at.is_none() {
                self.first_token_at = Some((self.clock)());
            }
        }
        if !delta.reasoning.is_empty() {
            self.reasoning.push(delta.reasoning);
            if self.first_token_at.is_none() {
                self.first_token_at = Some((self.clock)());
            }
        }
        for fragment in delta.tool_calls {
            let index = self.resolve_tool_index(&fragment);
            let slot = self.tool_calls.entry(index).or_insert_with(|| ToolSlot {
                id: String::new(),
                name: String::new(),
                arguments: String::new(),
            });
            if !fragment.id.is_empty() && slot.id.is_empty() {
                slot.id = fragment.id;
            }
            if !fragment.name.is_empty() && slot.name.is_empty() {
                slot.name = fragment.name;
            }
            if !fragment.arguments.is_empty() {
                slot.arguments.push_str(&fragment.arguments);
            }
        }
        if let Some(reason) = delta.finish_reason {
            if !reason.is_empty() {
                self.finish_reason = Some(reason);
            }
        }
        if let Some(usage) = delta.usage {
            if !usage.is_empty() {
                self.merge_usage(usage);
            }
        }
    }

    /// Merge a usage chunk instead of replacing the previous one.
    fn merge_usage(&mut self, usage: Map<String, Value>) {
        let mut merged = self.usage.take().unwrap_or_default();
        for (key, value) in usage {
            if truthy(&value) {
                merged.insert(key, value);
            }
        }
        let prompt = merged.get("prompt_tokens").and_then(Value::as_i64);
        let completion = merged.get("completion_tokens").and_then(Value::as_i64);
        if let (Some(prompt), Some(completion)) = (prompt, completion) {
            merged.insert("total_tokens".to_string(), json!(prompt + completion));
        }
        self.usage = Some(merged);
    }

    fn message(&self) -> Value {
        let mut message = Map::new();
        message.insert("role".to_string(), json!("assistant"));
        message.insert("content".to_string(), json!(self.content.concat()));
        if !self.tool_calls.is_empty() {
            let calls: Vec<Value> = self
                .tool_calls
                .values()
                .map(|slot| {
                    json!({
                        "id": slot.id,
                        "type": "function",
                        "function": {"name": slot.name, "arguments": slot.arguments},
                    })
                })
                .collect();
            message.insert("tool_calls".to_string(), Value::Array(calls));
        }
        let reasoning = self.reasoning.concat();
        if !reasoning.is_empty() {
            message.insert("reasoning_content".to_string(), json!(reasoning));
        }
        Value::Object(message)
    }

    pub fn result(mut self) -> StreamedCompletion {
        let finished_at = (self.clock)();
        let first_token_ms = self
            .first_token_at
            .map(|first| ((first - self.started_at) * 1000.0).round() as i64);
        let duration_ms = ((finished_at - self.started_at) * 1000.0).round() as i64;
        StreamedCompletion {
            message: self.message(),
            finish_reason: self.finish_reason.clone(),
            usage: self.usage.map(Value::Object),
            chunk_count: self.chunk_count,
            first_token_ms,
            duration_ms,
        }
    }
}

/// Drain a delta sequence into one completion with the real monotonic clock.
pub fn consume_stream(deltas: impl IntoIterator<Item = StreamDelta>) -> StreamedCompletion {
    let mut accumulator = StreamAccumulator::new(now_seconds);
    for delta in deltas {
        accumulator.feed(delta);
    }
    accumulator.result()
}
