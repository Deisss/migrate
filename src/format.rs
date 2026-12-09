//! Small formatting helpers shared by the commands.

use chrono::{Duration, Utc};
use std::time::Duration as StdDuration;

/// Width of the "migration number" column in tables.
const NUMBER_COLUMN_WIDTH: usize = 16;
const ELLIPSIS: &str = "...";

/// Format a duration like `1h 2min 3sec 4ms`, omitting the leading zero units.
pub fn readable_time(duration: StdDuration) -> String {
    let total_ms = duration.as_millis();
    let hours = total_ms / 3_600_000;
    let minutes = total_ms / 60_000 % 60;
    let seconds = total_ms / 1_000 % 60;
    let milliseconds = total_ms % 1_000;

    // Leading units are only shown once one of them is not zero.
    let units = [(hours, "h"), (minutes, "min"), (seconds, "sec")];
    let mut parts: Vec<String> = units
        .iter()
        .skip_while(|(value, _)| *value == 0)
        .map(|(value, unit)| format!("{value}{unit}"))
        .collect();
    parts.push(format!("{milliseconds}ms"));
    parts.join(" ")
}

/// Whether a timestamp based migration number (`YYYYMMDDhhmmss`) is more
/// recent than `days` days ago.
pub fn is_within_days(migration_number: &str, days: u32) -> bool {
    let limit = (Utc::now() - Duration::days(i64::from(days)))
        .format("%Y%m%d%H%M%S")
        .to_string()
        .parse::<u64>()
        .unwrap_or(0);
    migration_number.parse::<u64>().unwrap_or(0) > limit
}

/// Fit a migration number in its column: centered when shorter, keeping the
/// end when longer.
pub fn fit_number_column(number: &str) -> String {
    let length = number.len();
    if length > NUMBER_COLUMN_WIDTH {
        let kept = &number[length - (NUMBER_COLUMN_WIDTH - ELLIPSIS.len())..];
        return format!("{ELLIPSIS}{kept}");
    }

    let padding = NUMBER_COLUMN_WIDTH - length;
    // When the padding is odd, the extra space goes on the side matching the
    // parity of the number's length.
    let (left, right) = if length.is_multiple_of(2) {
        (padding / 2, padding - padding / 2)
    } else {
        (padding - padding / 2, padding / 2)
    };
    format!("{}{number}{}", " ".repeat(left), " ".repeat(right))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_durations() {
        assert_eq!(readable_time(StdDuration::from_millis(12)), "12ms");
        assert_eq!(readable_time(StdDuration::from_millis(1_012)), "1sec 12ms");
        assert_eq!(
            readable_time(StdDuration::from_millis(60_000)),
            "1min 0sec 0ms"
        );
        assert_eq!(
            readable_time(StdDuration::from_millis(3_723_004)),
            "1h 2min 3sec 4ms"
        );
    }

    /// The original implementation, kept to check the new one against it.
    fn reference_fit(number: &str) -> String {
        if number.len() > 16 {
            return format!("...{}", &number[number.len() - 13..]);
        }
        let mut s = String::from(number);
        while s.len() < 16 {
            if s.len() % 2 == 0 {
                s.push(' ');
            } else {
                s.insert(0, ' ');
            }
        }
        s
    }

    #[test]
    fn fits_numbers_like_before() {
        for length in 0..=20 {
            let number = "1234567890123456789012"[..length].to_owned();
            assert_eq!(
                fit_number_column(&number),
                reference_fit(&number),
                "length {length}"
            );
        }
    }

    #[test]
    fn filters_by_date() {
        assert!(is_within_days("99990101000000", 1));
        assert!(!is_within_days("20000101000000", 1));
    }
}
