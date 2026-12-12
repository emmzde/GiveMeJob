//! Minimal UTC time helpers (no timezone database needed): RFC 3339 formatting and
//! ISO 8601 parsing for timestamps returned by job APIs.

use std::time::{SystemTime, UNIX_EPOCH};

pub(crate) const DAY_SECONDS: i64 = 86_400;

pub(crate) fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

pub(crate) fn now_rfc3339() -> String {
    unix_to_rfc3339(now_unix())
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let month_index = (month + 9) % 12;
    let day_of_year = (153 * month_index + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let days = days + 719_468;
    let era = if days >= 0 { days } else { days - 146_096 } / 146_097;
    let day_of_era = days - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    (if month <= 2 { year + 1 } else { year }, month, day)
}

pub(crate) fn unix_to_rfc3339(seconds: i64) -> String {
    let days = seconds.div_euclid(DAY_SECONDS);
    let remainder = seconds.rem_euclid(DAY_SECONDS);
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        remainder / 3600,
        (remainder % 3600) / 60,
        remainder % 60
    )
}

fn digits(value: &str) -> Option<i64> {
    if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    value.parse().ok()
}

/// Parses `YYYY-MM-DD`, `YYYY-MM-DDTHH:MM[:SS[.fff]]` with `Z`, `±HH:MM`, `±HHMM` or no
/// offset (treated as UTC). Returns Unix seconds.
pub(crate) fn parse_iso8601(value: &str) -> Option<i64> {
    let value = value.trim();
    if value.len() < 10 {
        return None;
    }
    let year = digits(value.get(0..4)?)?;
    if value.get(4..5)? != "-" || value.get(7..8)? != "-" {
        return None;
    }
    let month = digits(value.get(5..7)?)?;
    let day = digits(value.get(8..10)?)?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || !(1970..=2200).contains(&year) {
        return None;
    }
    let mut seconds = days_from_civil(year, month, day) * DAY_SECONDS;
    let rest = &value[10..];
    if rest.is_empty() {
        return Some(seconds);
    }
    let rest = rest.strip_prefix('T').or_else(|| rest.strip_prefix(' '))?;
    let hour = digits(rest.get(0..2)?)?;
    let minute = digits(rest.get(3..5)?)?;
    if rest.get(2..3)? != ":" || hour > 23 || minute > 59 {
        return None;
    }
    seconds += hour * 3600 + minute * 60;
    let mut tail = &rest[5..];
    if let Some(after_colon) = tail.strip_prefix(':') {
        let second = digits(after_colon.get(0..2)?)?;
        if second > 60 {
            return None;
        }
        seconds += second;
        tail = &after_colon[2..];
        if let Some(fraction) = tail.strip_prefix('.') {
            let length = fraction.bytes().take_while(u8::is_ascii_digit).count();
            tail = &fraction[length..];
        }
    }
    match tail {
        "" | "Z" | "z" => Some(seconds),
        offset => {
            let sign = match offset.get(0..1)? {
                "+" => 1,
                "-" => -1,
                _ => return None,
            };
            let body = offset[1..].replace(':', "");
            if body.len() != 4 {
                return None;
            }
            let offset_hours = digits(&body[0..2])?;
            let offset_minutes = digits(&body[2..4])?;
            Some(seconds - sign * (offset_hours * 3600 + offset_minutes * 60))
        }
    }
}

/// Normalises any parseable ISO timestamp to canonical `YYYY-MM-DDTHH:MM:SSZ`.
pub(crate) fn normalize_iso(value: &str) -> Option<String> {
    parse_iso8601(value).map(unix_to_rfc3339)
}

/// Accepts Unix seconds or milliseconds (Lever uses milliseconds).
pub(crate) fn unix_any_to_rfc3339(value: i64) -> Option<String> {
    let seconds = if value > 100_000_000_000 {
        value / 1000
    } else {
        value
    };
    (seconds > 0).then(|| unix_to_rfc3339(seconds))
}

#[cfg(test)]
mod tests {
    use super::{normalize_iso, parse_iso8601, unix_any_to_rfc3339, unix_to_rfc3339};

    #[test]
    fn round_trips_known_instants() {
        assert_eq!(unix_to_rfc3339(0), "1970-01-01T00:00:00Z");
        assert_eq!(unix_to_rfc3339(1_797_010_219), "2026-12-11T17:30:19Z");
        assert_eq!(parse_iso8601("2026-12-11T17:30:19Z"), Some(1_797_010_219));
    }

    #[test]
    fn parses_offsets_fractions_and_dates() {
        assert_eq!(
            normalize_iso("2026-10-19T11:17:24-04:00").as_deref(),
            Some("2026-10-19T15:17:24Z")
        );
        assert_eq!(
            normalize_iso("2026-11-05T02:20:02.702+00:00").as_deref(),
            Some("2026-11-05T02:20:02Z")
        );
        assert_eq!(
            normalize_iso("2026-12-08T21:48:02").as_deref(),
            Some("2026-12-08T21:48:02Z")
        );
        assert_eq!(
            normalize_iso("2024-02-29").as_deref(),
            Some("2024-02-29T00:00:00Z")
        );
        assert_eq!(normalize_iso("not a date"), None);
        assert_eq!(
            unix_any_to_rfc3339(1_785_824_225_174).as_deref(),
            Some("2026-08-04T06:17:05Z")
        );
    }
}
