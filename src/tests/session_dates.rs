//! 工作台会话列的日期格式（ADR-195）：当年省略年份，跨年保留完整日期。

use crate::*;
use chrono::Datelike as _;

#[test]
fn current_year_drops_the_year_in_session_rows() {
    assert_eq!(
        date_of_in_year("2026-12-08T09:37:14+00:00", 2026),
        "12-08"
    );
    assert_eq!(date_of_in_year("2026-01-01 00:00:00", 2026), "01-01");
}

#[test]
fn other_years_keep_the_full_date() {
    assert_eq!(
        date_of_in_year("2025-12-08T09:37:14+00:00", 2026),
        "2025-12-08"
    );
    assert_eq!(
        date_of_in_year("2027-12-08T09:37:14+00:00", 2026),
        "2027-12-08"
    );
}

#[test]
fn short_or_malformed_timestamps_are_left_alone() {
    assert_eq!(date_of_in_year("", 2026), "");
    assert_eq!(date_of_in_year("2026", 2026), "2026");
    assert_eq!(date_of_in_year("2026-12", 2026), "2026-12");
    assert_eq!(date_of_in_year("2026-12-08", 2026), "12-08");
}

#[test]
fn session_rows_use_the_current_local_year() {
    let this_year = Local::now().year();
    let stamp = format!("{this_year}-12-08T09:37:14+00:00");
    assert_eq!(date_of_current_year(&stamp), "12-08");
    let last_year = this_year - 1;
    let stamp = format!("{last_year}-12-08T09:37:14+00:00");
    assert_eq!(
        date_of_current_year(&stamp),
        format!("{last_year}-12-08")
    );
}

#[test]
fn the_session_column_uses_the_yearless_date_helper() {
    let tasks = include_str!("../pages/tasks/mod.rs");
    assert!(
        tasks.contains(".child(date_of_current_year(&session.updated_at))"),
        "会话列日期要按当年省略年份（ADR-195）"
    );
}
