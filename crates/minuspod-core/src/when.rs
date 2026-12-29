//! The server speaks in UTC, people in the time of their own clock.

use rusqlite::Connection;

thread_local! {
    // SQLite knows the clock and its summer time on every system.
    static CLOCK: Option<Connection> = Connection::open_in_memory().ok();
}

fn ask(sql: &str, value: &str) -> Option<String> {
    CLOCK.with(|c| {
        let mut ask = c.as_ref()?.prepare_cached(sql).ok()?;
        ask.query_row([value], |r| r.get(0)).ok()?
    })
}

/// `2026-12-26T13:30:23Z` as `2026-12-26 05:30` on the clock of this computer.
/// A time without a zone is meant as UTC, as MinusPod does.
pub fn local_time(utc: &str) -> Option<String> {
    ask("SELECT strftime('%Y-%m-%d %H:%M', ?1, 'localtime')", utc)
}

/// The same for seconds since 1970.
pub(crate) fn local_time_of(at: f64) -> Option<String> {
    let sql = "SELECT strftime('%Y-%m-%d %H:%M', CAST(?1 AS REAL), 'unixepoch', 'localtime')";
    ask(sql, &at.to_string())
}

/// Seconds since 1970.
pub fn seconds(utc: &str) -> Option<f64> {
    ask("SELECT strftime('%s', ?1)", utc)?.parse().ok()
}

/// The present distance to UTC as a zone that MinusPod knows. There are none for half hours.
pub fn local_zone() -> Option<String> {
    let sql = "SELECT CAST(strftime('%s', ?1, 'localtime') - strftime('%s', ?1) AS TEXT)";
    zone(ask(sql, "now")?.parse().ok()?)
}

fn zone(seconds: i64) -> Option<String> {
    let hours = seconds / 3600;
    // These names count the other way round.
    (seconds % 3600 == 0 && (-12..=14).contains(&hours)).then(|| match hours {
        0 => "UTC".into(),
        h => format!("Etc/GMT{:+}", -h),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_follow_the_clock_of_this_computer() {
        for utc in ["2026-12-26 13:30", "2026-07-01 23:59"] {
            let local = local_time(&utc.replace(' ', "T")).unwrap();
            let back = "SELECT strftime('%Y-%m-%d %H:%M', ?1, 'utc')";
            assert_eq!(ask(back, &local).as_deref(), Some(utc));
            let long = format!("{}:23.395724+00:00", utc.replace(' ', "T"));
            assert_eq!(local_time(&long), Some(local));
        }
        assert_eq!(local_time("soon"), None);
    }

    #[test]
    fn zones_have_the_names_that_the_server_knows() {
        assert_eq!(zone(-8 * 3600).as_deref(), Some("Etc/GMT+8"));
        assert_eq!(zone(2 * 3600).as_deref(), Some("Etc/GMT-2"));
        assert_eq!(zone(0).as_deref(), Some("UTC"));
        assert_eq!(zone(5 * 3600 + 1800), None);
    }
}
