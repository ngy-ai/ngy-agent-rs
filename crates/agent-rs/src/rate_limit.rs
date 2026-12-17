//! Per-endpoint request rate limiting in requests per minute, from
//! `agent/rate_limit.py`.
//!
//! The budget belongs to an **endpoint** — the canonical provider plus the URL the
//! adapter actually posts to — not to a model or a provider row. It is a sliding
//! window: the N-th request of a minute waits until the oldest of the previous N is
//! 60 seconds old. A wait longer than the cap is an error rather than a task that
//! silently hangs.

use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::sync::{Mutex, OnceLock};
use std::thread::ThreadId;
use std::time::{Duration, Instant};

use dao_rs::{Provider, bucket_key, canonical_protocol, normalize_base_url};
use serde_json::{Value, json};

use crate::events::EventEmitter;
use crate::provider::ProviderConfig;

pub const WINDOW_SECONDS: f64 = 60.0;
pub const DEFAULT_WAIT_CAP_SECONDS: f64 = 60.0;

/// The wait needed to respect the limit is longer than the caller allows.
#[derive(Debug, Clone, PartialEq)]
pub struct RpmLimitError {
    pub provider: String,
    pub base_url: String,
    pub limit: i64,
    pub wait_seconds: f64,
    pub cap_seconds: f64,
}

impl RpmLimitError {
    pub fn message(&self) -> String {
        let endpoint = if self.base_url.is_empty() {
            "the adapter default endpoint".to_string()
        } else {
            self.base_url.clone()
        };
        format!(
            "Provider '{}' at {} allows {} requests per minute; the next slot is {:.0}s away, \
             beyond the {:.0}s wait limit. Raise the RPM limit (Web Admin -> Providers) or \
             retry later.",
            self.provider, endpoint, self.limit, self.wait_seconds, self.cap_seconds
        )
    }
}

impl fmt::Display for RpmLimitError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message())
    }
}

impl std::error::Error for RpmLimitError {}

type ClockFn = Box<dyn Fn() -> f64 + Send + Sync>;
type SleepFn = Box<dyn Fn(f64) + Send + Sync>;

struct ThrottleState {
    limits: HashMap<String, i64>,
    hits: HashMap<String, VecDeque<f64>>,
}

/// Sliding-window request budget, one bucket per provider endpoint.
pub struct ProviderThrottle {
    clock: ClockFn,
    sleep: SleepFn,
    wait_cap: f64,
    state: Mutex<ThrottleState>,
    last_wait: Mutex<HashMap<ThreadId, f64>>,
}

fn sanitize(value: i64) -> i64 {
    if value > 0 { value } else { 0 }
}

impl ProviderThrottle {
    pub fn new(clock: ClockFn, sleep: SleepFn, wait_cap_seconds: f64) -> Self {
        Self {
            clock,
            sleep,
            wait_cap: wait_cap_seconds,
            state: Mutex::new(ThrottleState {
                limits: HashMap::new(),
                hits: HashMap::new(),
            }),
            last_wait: Mutex::new(HashMap::new()),
        }
    }

    /// The process-wide limiter: monotonic clock, real sleep, 60-second cap.
    pub fn real() -> Self {
        let origin = Instant::now();
        Self::new(
            Box::new(move || origin.elapsed().as_secs_f64()),
            Box::new(|seconds| {
                if seconds > 0.0 {
                    std::thread::sleep(Duration::from_secs_f64(seconds));
                }
            }),
            DEFAULT_WAIT_CAP_SECONDS,
        )
    }

    fn set_last_wait(&self, waited: f64) {
        let thread = std::thread::current().id();
        let mut waits = self
            .last_wait
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        waits.insert(thread, waited);
    }

    /// Replace the policy, keyed by [`dao_rs::bucket_key`]. Recorded hits keep
    /// counting: a limit is a statement about the endpoint, not a fresh minute.
    pub fn configure(&self, limits: HashMap<String, i64>) {
        let mut normalized = HashMap::new();
        for (key, value) in limits {
            let name = key.trim();
            if name.is_empty() {
                continue;
            }
            normalized.insert(name.to_string(), sanitize(value));
        }
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        state.limits = normalized;
    }

    /// Configure one bucket per stored endpoint record.
    pub fn configure_endpoints(&self, providers: &[Provider]) {
        let limits = providers
            .iter()
            .map(|provider| {
                (
                    bucket_key(&provider.protocol, &provider.base_url),
                    sanitize(provider.rpm_limit),
                )
            })
            .collect();
        self.configure(limits);
    }

    pub fn limits(&self) -> HashMap<String, i64> {
        let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        state.limits.clone()
    }

    pub fn limit_for(&self, provider: &str, base_url: &str) -> i64 {
        let key = bucket_key(provider, base_url);
        let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        state.limits.get(&key).copied().unwrap_or(0)
    }

    /// How many requests still fit this endpoint's window right now; `None` means
    /// no limit is configured. Reading it does not spend a slot.
    pub fn available_requests(&self, provider: &str, base_url: &str) -> Option<i64> {
        let name = canonical_protocol(provider);
        let url = normalize_base_url(&name, base_url);
        let key = format!("{name}|{url}");
        let now = (self.clock)();
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        let limit = state.limits.get(&key).copied().unwrap_or(0);
        if limit <= 0 {
            return None;
        }
        let hits = prune(&mut state, &key, now);
        Some((limit - hits.len() as i64).max(0))
    }

    /// Block until this endpoint has room; returns the seconds waited.
    pub fn acquire(&self, provider: &str, base_url: &str) -> Result<f64, RpmLimitError> {
        let name = canonical_protocol(provider);
        let url = normalize_base_url(&name, base_url);
        let key = format!("{name}|{url}");
        let limit = {
            let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            state.limits.get(&key).copied().unwrap_or(0)
        };
        if limit <= 0 {
            self.set_last_wait(0.0);
            return Ok(0.0);
        }

        let mut waited = 0.0;
        loop {
            let wait = {
                let now = (self.clock)();
                let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
                let hits = prune(&mut state, &key, now);
                if (hits.len() as i64) < limit {
                    hits.push_back(now);
                    self.set_last_wait(waited);
                    return Ok(waited);
                }
                let oldest = hits.front().copied().unwrap_or(now);
                (oldest + WINDOW_SECONDS - now).max(0.001)
            };
            if waited + wait > self.wait_cap {
                self.set_last_wait(waited);
                return Err(RpmLimitError {
                    provider: name,
                    base_url: url,
                    limit,
                    wait_seconds: waited + wait,
                    cap_seconds: self.wait_cap,
                });
            }
            (self.sleep)(wait);
            waited += wait;
        }
    }

    /// Seconds this thread waited for its last request, read once.
    pub fn take_last_wait(&self) -> f64 {
        let thread = std::thread::current().id();
        let mut waits = self
            .last_wait
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        waits.remove(&thread).unwrap_or(0.0)
    }
}

fn prune<'a>(state: &'a mut ThrottleState, key: &str, now: f64) -> &'a mut VecDeque<f64> {
    let hits = state.hits.entry(key.to_string()).or_default();
    let cutoff = now - WINDOW_SECONDS;
    while hits.front().is_some_and(|hit| *hit <= cutoff) {
        hits.pop_front();
    }
    hits
}

static GLOBAL: OnceLock<ProviderThrottle> = OnceLock::new();

/// One budget for the whole process: a task may build its own provider, but the
/// endpoint's minute is shared by every caller.
pub fn provider_throttle() -> &'static ProviderThrottle {
    GLOBAL.get_or_init(ProviderThrottle::real)
}

/// The debug event a throttled request reports once the wait is over.
///
/// Returns `None` when nothing was waited; a positive sub-millisecond wait still
/// reports, with `waited_ms` rounded to 0, matching `int(round(waited * 1000))`.
pub fn throttle_wait_payload(
    step: usize,
    provider_protocol: &str,
    base_url: &str,
    model: &str,
    rpm_limit: i64,
    waited_seconds: f64,
) -> Option<(String, Value)> {
    if waited_seconds <= 0.0 {
        return None;
    }
    let waited_ms = (waited_seconds * 1000.0).round() as i64;
    Some((
        format!("LLM rate limit wait Step {step}"),
        json!({
            "step": step,
            "provider": provider_protocol,
            "base_url": base_url,
            "model": model,
            "rpm_limit": rpm_limit,
            "waited_ms": waited_ms,
        }),
    ))
}

/// Emit the debug event for one request's wait, if it waited at all.
pub fn emit_throttle_wait(
    emitter: &EventEmitter,
    config: &ProviderConfig,
    step: usize,
    waited: f64,
    rpm_limit: i64,
) -> bool {
    let base_url = config.base_url.clone().unwrap_or_default();
    if let Some((title, data)) = throttle_wait_payload(
        step,
        &config.provider_protocol,
        &base_url,
        &config.model,
        rpm_limit,
        waited,
    ) {
        emitter.debug(&title, data);
        true
    } else {
        false
    }
}

/// `_report_throttle_wait`: surface the part of the request spent waiting for the
/// provider's RPM budget, once per request.
pub fn report_last_throttle_wait(emitter: &EventEmitter, config: &ProviderConfig, step: usize) {
    let waited = provider_throttle().take_last_wait();
    if waited <= 0.0 {
        return;
    }
    let base_url = config.base_url.clone().unwrap_or_default();
    let limit = provider_throttle().limit_for(&config.provider_protocol, &base_url);
    emit_throttle_wait(emitter, config, step, waited, limit);
}
