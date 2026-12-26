//! Turns numbers from the server into text.

use minuspod_core::{DeleteReport, Listened};

pub fn size(bytes: u64) -> String {
    match bytes as f64 / 1e6 {
        mb if mb >= 1000.0 => format!("{:.1} GB", mb / 1000.0),
        mb if mb > 0.0 && mb < 0.1 => format!("{:.1} kB", mb * 1000.0),
        mb => format!("{mb:.1} MB"),
    }
}

/// 2811.0 becomes 46:51.
pub fn duration(seconds: f64) -> String {
    let s = seconds.max(0.0).round() as u64;
    match s / 3600 {
        0 => format!("{}:{:02}", s / 60, s % 60),
        h => format!("{h}:{:02}:{:02}", s / 60 % 60, s % 60),
    }
}

/// 4980.0 becomes 1 h 23 min.
pub fn long(seconds: f64) -> String {
    let minutes = (seconds.max(0.0) / 60.0).floor() as u64;
    match (minutes / 1440, minutes / 60 % 24, minutes % 60) {
        (0, 0, 0) => format!("{} s", seconds.max(0.0).round()),
        (0, 0, m) => format!("{m} min"),
        (0, h, m) => format!("{h} h {m} min"),
        (d, h, _) => format!("{} {h} h", count(d as usize, "day")),
    }
}

/// Days since 1970 of a date like 2026-12-25. (By Howard Hinnant's method.)
pub fn day_number(day: &str) -> Option<i64> {
    let mut parts = day.split('-').map(|p| p.parse::<i64>().ok());
    let (y, m, d) = (parts.next()??, parts.next()??, parts.next()??);
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let of_era = y.rem_euclid(400);
    let of_year = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    let day = of_era * 365 + of_era / 4 - of_era / 100 + of_year;
    Some(era * 146_097 + day - 719_468)
}

/// The other way round.
pub fn day_name(number: i64) -> String {
    let n = number + 719_468;
    let (era, day) = (n.div_euclid(146_097), n.rem_euclid(146_097));
    let of_era = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let of_year = day - (365 * of_era + of_era / 4 - of_era / 100);
    let month = (5 * of_year + 2) / 153;
    let d = of_year - (153 * month + 2) / 5 + 1;
    let m = if month < 10 { month + 3 } else { month - 9 };
    let y = of_era + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// What is left of an episode, or its length when it has not been started.
pub fn remaining(listened: Option<Listened>, length: Option<f64>) -> String {
    match listened {
        Some(l) if l.finished => "Played".into(),
        Some(l) if l.position >= 1.0 => format!("{} left", duration(l.duration - l.position)),
        _ => length.map(duration).unwrap_or_default(),
    }
}

/// 2026-12-24T03:00:00Z becomes 24 Dec 2026. Anything else is shown as nothing.
pub fn date(iso: &str) -> Option<String> {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let mut parts = iso.get(..10)?.split('-');
    let year = parts.next()?;
    let month: usize = parts.next()?.parse().ok()?;
    let day: u8 = parts.next()?.parse().ok()?;
    Some(format!(
        "{day} {} {year}",
        MONTHS.get(month.checked_sub(1)?)?
    ))
}

/// 1.0 becomes 1x and 1.25 becomes 1.25x.
pub fn speed(speed: f32) -> String {
    format!("{}x", (speed * 100.0).round() / 100.0)
}

pub fn count(n: usize, one: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {one}s")
    }
}

/// `pass1:transcribing` becomes Transcribing.
pub fn stage(raw: &str) -> String {
    let name = raw.rsplit(':').next().unwrap_or(raw).replace('_', " ");
    let mut chars = name.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => "Processing".into(),
    }
}

/// The same for a word that may be missing.
pub fn stage_or_empty(raw: &str) -> String {
    if raw.is_empty() {
        String::new()
    } else {
        stage(raw)
    }
}

/// One plain sentence per thing that happened, and whether any of it went wrong.
pub fn delete_report(r: &DeleteReport) -> (String, bool) {
    let mut parts = Vec::new();
    if r.device_deleted > 0 {
        let freed = size(r.device_freed_bytes);
        parts.push(format!(
            "Deleted {} from this PC, freeing {freed}.",
            count(r.device_deleted, "episode")
        ));
    }
    if r.server_deleted > 0 {
        let n = count(r.server_deleted, "episode");
        parts.push(format!(
            "Deleted {n} from the server, freeing {:.1} MB.",
            r.server_freed_mb
        ));
    }
    if r.server_skipped > 0 {
        let n = count(r.server_skipped, "episode");
        parts.push(format!(
            "The server left {n} alone: it is busy with them, or could not say why."
        ));
    }
    if r.already_gone > 0 {
        let n = count(r.already_gone, "episode");
        parts.push(format!("The server had no audio of {n} any more."));
    }
    parts.extend(r.errors.iter().cloned());
    if parts.is_empty() {
        parts.push("There was nothing to delete.".into());
    }
    (
        parts.join(" "),
        r.server_skipped > 0 || !r.errors.is_empty(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_read_naturally() {
        assert_eq!(size(44_900_000), "44.9 MB");
        assert_eq!(size(1_250_000_000), "1.2 GB");
        assert_eq!(
            (duration(2811.0), duration(4364.0)),
            ("46:51".into(), "1:12:44".into())
        );
        assert_eq!(date("2026-12-24T03:00:00Z").as_deref(), Some("24 Dec 2026"));
        assert_eq!((date("soon"), date("2026-13-01")), (None, None));
        assert_eq!(
            (stage("pass1:transcribing"), stage("")),
            ("Transcribing".into(), "Processing".into())
        );
    }

    #[test]
    fn a_skipped_delete_never_reads_as_success() {
        let (text, problem) = delete_report(&DeleteReport {
            server_skipped: 1,
            ..Default::default()
        });
        assert!(problem && !text.contains("Deleted"), "{text}");
    }

    #[test]
    fn days_are_counted_across_leap_years() {
        assert_eq!(day_number("1970-01-01"), Some(0));
        assert_eq!(day_number("2026-12-25"), Some(20_812));
        for day in ["2024-02-29", "2000-03-01", "2026-12-31", "2027-01-01"] {
            assert_eq!(day_name(day_number(day).unwrap()), day);
        }
        assert_eq!(day_number("soon"), None);
        assert_eq!(long(42.0), "42 s");
        assert_eq!(long(4980.0), "1 h 23 min");
        assert_eq!(long(90_000.0), "1 day 1 h");
    }
}
