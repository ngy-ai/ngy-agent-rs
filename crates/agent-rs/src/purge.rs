//! Retention: dropping task detail older than the configured window, from
//! `agent/runtime/purge.py`.

use dao_rs::Store;

/// The window is measured in days, so hourly is frequent enough.
pub const PURGE_INTERVAL_SECONDS: u64 = 60 * 60;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PurgeReport {
    pub retention_days: i64,
    pub removed: usize,
}

/// Drop expired task rows and events using the stored retention setting.
pub fn purge_expired_tasks(store: &Store) -> Result<PurgeReport, String> {
    let config = store
        .retention_config()
        .map_err(|error| error.to_string())?;
    let removed = store
        .purge_expired_tasks(config.retention_days)
        .map_err(|error| error.to_string())?;
    Ok(PurgeReport {
        retention_days: config.retention_days,
        removed,
    })
}

/// Same, with the source's only log line when rows were removed.
pub fn purge_expired_tasks_with_log(scope: &str, store: &Store) -> Result<PurgeReport, String> {
    let report = purge_expired_tasks(store)?;
    if report.removed > 0 {
        eprintln!(
            "[Task cleanup] {scope}: retention_days={}, removed={} expired tasks.",
            report.retention_days, report.removed
        );
    }
    Ok(report)
}
