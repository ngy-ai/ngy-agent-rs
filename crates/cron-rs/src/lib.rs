//! Five-field cron expressions: parsing, matching and the next fire time.
//!
//! A port of `agent/runtime/scheduling/cron.py`. The fields are minute, hour, day
//! of month, month and day of week — the shape everybody writes by hand. Each field
//! accepts `*`, `*/N`, `N`, `N-M`, `N-M/S` and lists of those (`1,15,30`). Day of
//! week is 0-7 with both 0 and 7 meaning Sunday.
//!
//! Times are **naive local** on purpose: the scheduler fires against the host's
//! clock, and a timezone conversion here would only add a way for "09:00" to mean
//! something else than what the person who wrote it reads on their watch.
//!
//! Error text is reproduced verbatim, because it is what the create form shows and
//! the Python strings are the contract for that form.

#![forbid(unsafe_code)]

use chrono::{Datelike, NaiveDate, NaiveDateTime, NaiveTime, Timelike};
use std::collections::BTreeSet;

/// Inclusive bounds of the five fields, in expression order.
pub const FIELD_BOUNDS: [(i64, i64); 5] = [(0, 59), (0, 23), (1, 31), (1, 12), (0, 7)];
/// Field names as the source spells them in errors.
pub const FIELD_NAMES: [&str; 5] = ["minute", "hour", "day of month", "month", "day of week"];

/// How far ahead "next fire" looks before answering "never". A schedule whose month
/// never matches (`0 9 31 2 *`) is valid syntax but has no next run.
const NEXT_FIRE_HORIZON_DAYS: u64 = 366;

/// An expression that cannot be parsed, with the field that was wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CronError {
    /// Not five fields at all, which is checked before any field is looked at.
    FieldCount { got: usize, text: String },
    /// One field, named, with the sentence the source prints after the colon.
    Field { field: &'static str, detail: String },
}

impl std::fmt::Display for CronError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CronError::FieldCount { got, text } => write!(
                formatter,
                "Expected 5 fields (minute hour day month weekday), got {got} in '{text}'."
            ),
            CronError::Field { field, detail } => write!(formatter, "{field}: {detail}"),
        }
    }
}

impl std::error::Error for CronError {}

/// The parsed expression: per field, the allowed values or `None` for "every value".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spec {
    fields: [Option<BTreeSet<i64>>; 5],
}

/// The allowed values of one field; `None` means "every value" (`*`).
fn parse_field(
    text: &str,
    bounds: (i64, i64),
    field: &'static str,
) -> Result<Option<BTreeSet<i64>>, CronError> {
    let (low, high) = bounds;
    if text == "*" {
        return Ok(None);
    }

    let error = |detail: String| CronError::Field { field, detail };
    let mut values: BTreeSet<i64> = BTreeSet::new();
    for part in text.split(',') {
        let item = part.trim();
        if item.is_empty() {
            return Err(error(format!("empty entry in '{text}'.")));
        }

        // `item, _, raw_step` — the step is everything after the first slash, so a
        // second slash is part of the step and fails the digit check, like Python.
        let (item, raw_step) = match item.split_once('/') {
            None => (item, None),
            Some((head, tail)) => (head, Some(tail)),
        };
        let step = match raw_step {
            None => 1,
            Some(raw_step) => {
                if !is_digits(raw_step) || raw_step.parse::<i64>().is_ok_and(|step| step <= 0) {
                    return Err(error(format!(
                        "step '{raw_step}' must be a positive number."
                    )));
                }
                raw_step.parse::<i64>().unwrap_or(1)
            }
        };

        let (start, end) = if item == "*" {
            (low, high)
        } else if let Some((raw_start, raw_end)) = item.split_once('-') {
            if !is_digits(raw_start) || !is_digits(raw_end) {
                return Err(error(format!("range '{part}' is not numeric.")));
            }
            let start: i64 = raw_start.parse().unwrap_or(i64::MAX);
            let end: i64 = raw_end.parse().unwrap_or(i64::MAX);
            (start, end)
        } else {
            if !is_digits(item) {
                return Err(error(format!("'{part}' is not a number.")));
            }
            // A number too large for `i64` is out of range rather than unparsable;
            // Python has no such ceiling, so it would reach the bounds check below.
            let value: i64 = item.parse().unwrap_or(i64::MAX);
            (value, value)
        };

        if start < low || end > high || start > end {
            return Err(error(format!("'{part}' is outside {low}-{high}.")));
        }
        let mut value = start;
        while value <= end {
            values.insert(value);
            value += step;
        }
    }

    if values.is_empty() {
        return Err(error(format!("'{text}' matches no value.")));
    }
    Ok(Some(values))
}

/// `str.isdigit()`: at least one character, every one of them a decimal digit.
///
/// ASCII-only, where Python also accepts other Unicode digits — but for those its
/// own `int()` raises an uncaught `ValueError`, so an expression that reaches here
/// is ASCII in every case the source survives.
fn is_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

/// Parse an expression, collapsing whitespace first like `" ".join(str(expr).split())`.
pub fn parse(expression: &str) -> Result<Spec, CronError> {
    let text = expression.split_whitespace().collect::<Vec<_>>().join(" ");
    let fields: Vec<&str> = text.split(' ').collect();
    if fields.len() != 5 {
        return Err(CronError::FieldCount {
            got: fields.len(),
            text,
        });
    }
    let parsed = fields
        .iter()
        .enumerate()
        .map(|(index, field)| parse_field(field, FIELD_BOUNDS[index], FIELD_NAMES[index]))
        .collect::<Result<Vec<_>, _>>()?;
    let parsed: [Option<BTreeSet<i64>>; 5] =
        parsed.try_into().expect("exactly five fields were parsed");
    Ok(Spec { fields: parsed })
}

/// The problem with this expression, or `None` when it can be scheduled.
pub fn validate(expression: &str) -> Option<String> {
    parse(expression).err().map(|error| error.to_string())
}

/// `_weekday_of`: cron weekday, 0 is Sunday (chrono counts from Sunday too).
fn weekday_of(moment: &NaiveDateTime) -> i64 {
    i64::from(moment.weekday().num_days_from_sunday())
}

fn allowed(values: &Option<BTreeSet<i64>>, low: i64, high: i64) -> Vec<i64> {
    match values {
        None => (low..=high).collect(),
        Some(values) => values.iter().copied().collect(),
    }
}

/// Day of month, month and weekday — everything except hour and minute.
///
/// Day of month and day of week follow Vixie cron: when both are restricted, either
/// one matching is enough (`0 0 1 * 1` means "the 1st, and every Monday").
fn month_day_matches(spec: &Spec, moment: &NaiveDateTime) -> bool {
    let months = &spec.fields[3];
    let days = &spec.fields[2];
    let weekdays = &spec.fields[4];

    if let Some(months) = months
        && !months.contains(&i64::from(moment.month()))
    {
        return false;
    }

    let day_hit = days
        .as_ref()
        .is_none_or(|days| days.contains(&i64::from(moment.day())));
    let Some(weekdays) = weekdays else {
        return day_hit;
    };

    let weekday = weekday_of(moment);
    let weekday_hit = weekdays.contains(&weekday) || (weekday == 0 && weekdays.contains(&7));
    match days {
        None => weekday_hit,
        Some(_) => day_hit || weekday_hit,
    }
}

/// Whether the expression names this minute.
pub fn matches(expression: &str, moment: &NaiveDateTime) -> Result<bool, CronError> {
    let spec = parse(expression)?;
    let minutes = allowed(&spec.fields[0], 0, 59);
    let hours = allowed(&spec.fields[1], 0, 23);

    if !minutes.contains(&i64::from(moment.minute())) {
        return Ok(false);
    }
    if !hours.contains(&i64::from(moment.hour())) {
        return Ok(false);
    }
    Ok(month_day_matches(&spec, moment))
}

/// The first minute strictly after `after` that the expression matches.
///
/// `None` when nothing matches within a year (`0 9 31 2 *`). The search walks days,
/// not minutes: a daily schedule answers on the first day it looks at.
pub fn next_fire_after(
    expression: &str,
    after: &NaiveDateTime,
) -> Result<Option<NaiveDateTime>, CronError> {
    let spec = parse(expression)?;
    let minutes = allowed(&spec.fields[0], 0, 59);
    let hours = allowed(&spec.fields[1], 0, 23);

    let day = after.date();
    for offset in 0..=NEXT_FIRE_HORIZON_DAYS {
        let Some(candidate_day) = day.checked_add_signed(chrono::Duration::days(offset as i64))
        else {
            break;
        };
        // Day level only: probing the whole expression would reject every day whose
        // 00:00 is not itself a fire time, and a daily 09:30 schedule would never
        // find its next run.
        let probe = NaiveDateTime::new(candidate_day, NaiveTime::MIN);
        if !month_day_matches(&spec, &probe) {
            continue;
        }
        for hour in &hours {
            for minute in &minutes {
                let candidate = NaiveDateTime::new(
                    candidate_day,
                    NaiveTime::from_hms_opt(*hour as u32, *minute as u32, 0)
                        .expect("hours and minutes are bounded by the parser"),
                );
                if candidate > *after {
                    return Ok(Some(candidate));
                }
            }
        }
    }
    Ok(None)
}

/// A `NaiveDate`-only entry point, for callers that hold today's date.
pub fn next_fire_after_date(
    expression: &str,
    after: NaiveDate,
) -> Result<Option<NaiveDateTime>, CronError> {
    next_fire_after(expression, &NaiveDateTime::new(after, NaiveTime::MIN))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moment(text: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M").expect("a naive timestamp")
    }

    /// 2026-12-11 is a Friday; the weekday field is the one that is easy to get
    /// backwards, so both "every Friday" (5) and "every Sunday" (0/7) are pinned.
    #[test]
    fn weekday_numbers_start_on_sunday() {
        assert_eq!(weekday_of(&moment("2026-12-11 09:00")), 5);
        assert_eq!(weekday_of(&moment("2026-12-13 09:00")), 0);
        assert!(matches("0 9 * * 5", &moment("2026-12-11 09:00")).expect("parses"));
        assert!(!matches("0 9 * * 5", &moment("2026-12-12 09:00")).expect("parses"));
        // 7 is the other spelling of Sunday.
        assert!(matches("0 9 * * 7", &moment("2026-12-13 09:00")).expect("parses"));
    }

    /// Vixie's OR: two restricted day fields mean "either", not "both".
    #[test]
    fn day_of_month_or_weekday() {
        assert!(matches("0 0 1 * 1", &moment("2026-12-01 00:00")).expect("parses"));
        assert!(matches("0 0 1 * 1", &moment("2026-12-07 00:00")).expect("parses"));
        assert!(!matches("0 0 1 * 1", &moment("2026-12-08 00:00")).expect("parses"));
    }

    #[test]
    fn next_fire_is_strictly_after() {
        let after = moment("2026-12-11 09:00");
        assert_eq!(
            next_fire_after("0 9 * * *", &after).expect("parses"),
            Some(moment("2026-12-12 09:00"))
        );
        assert_eq!(
            next_fire_after("*/15 * * * *", &after).expect("parses"),
            Some(moment("2026-12-11 09:15"))
        );
    }

    /// A day whose midnight is not a fire time still has to be found: the search
    /// checks the day fields against 00:00 and then the clock against the rest.
    #[test]
    fn next_fire_walks_days_not_minutes() {
        assert_eq!(
            next_fire_after("30 9 * * *", &moment("2026-12-11 10:00")).expect("parses"),
            Some(moment("2026-12-12 09:30"))
        );
        assert_eq!(
            next_fire_after("0 9 31 2 *", &moment("2026-12-11 10:00")).expect("parses"),
            None
        );
    }

    /// The messages are what the form shows, so they are pinned verbatim.
    #[test]
    fn validation_errors_read_like_the_source() {
        assert_eq!(
            validate("0 9 * *").as_deref(),
            Some("Expected 5 fields (minute hour day month weekday), got 4 in '0 9 * *'.")
        );
        assert_eq!(
            validate("60 9 * * *").as_deref(),
            Some("minute: '60' is outside 0-59.")
        );
        assert_eq!(
            validate("0 9 1-5/x * *").as_deref(),
            Some("day of month: step 'x' must be a positive number.")
        );
        assert_eq!(
            validate("0 9 x * *").as_deref(),
            Some("day of month: 'x' is not a number.")
        );
        assert_eq!(
            validate("0 9 * * 8").as_deref(),
            Some("day of week: '8' is outside 0-7.")
        );
        assert_eq!(
            validate("*/0 * * * *").as_deref(),
            Some("minute: step '0' must be a positive number.")
        );
        assert_eq!(validate("0 9 1,2 * *"), None);
        assert_eq!(validate("  0   9 * * *  "), None);
    }
}
