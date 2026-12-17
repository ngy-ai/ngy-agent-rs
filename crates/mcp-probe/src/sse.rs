//! Server-sent events framing shared by both MCP HTTP transport shapes, from
//! `agent/mcp/sse.py`.

/// One dispatched block: the event name and its joined `data` lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SseEvent {
    pub event: String,
    pub data: String,
}

/// Incremental parser: feed decoded lines as they arrive and collect blocks as
/// blank-line-terminated events (or one final unterminated block at EOF).
#[derive(Debug, Default)]
pub struct SseParser {
    name: String,
    data: Vec<String>,
}

impl SseParser {
    pub fn feed_line(&mut self, raw: &str) -> Option<SseEvent> {
        let line = raw.trim_end_matches(['\r', '\n']);
        if line.is_empty() {
            return self.take();
        }
        if line.starts_with(':') {
            return None;
        }
        let Some((field, raw_value)) = line.split_once(':') else {
            return None;
        };
        let value = raw_value.strip_prefix(' ').unwrap_or(raw_value);
        if field == "event" {
            self.name = value.to_string();
        } else if field == "data" {
            self.data.push(value.to_string());
        }
        None
    }

    pub fn finish(&mut self) -> Option<SseEvent> {
        self.take()
    }

    fn take(&mut self) -> Option<SseEvent> {
        if self.data.is_empty() && self.name.is_empty() {
            return None;
        }
        let event = if self.name.is_empty() {
            "message".to_string()
        } else {
            std::mem::take(&mut self.name)
        };
        let data = self.data.join("\n");
        self.name.clear();
        self.data.clear();
        Some(SseEvent { event, data })
    }
}

/// Parse a complete SSE body into events, preserving the source's trailing-block
/// rule for a stream that dies mid-event.
pub fn parse_events<'a>(lines: impl IntoIterator<Item = &'a str>) -> Vec<SseEvent> {
    let mut parser = SseParser::default();
    let mut events = Vec::new();
    for line in lines {
        if let Some(event) = parser.feed_line(line) {
            events.push(event);
        }
    }
    if let Some(event) = parser.finish() {
        events.push(event);
    }
    events
}
