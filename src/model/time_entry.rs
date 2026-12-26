use std::fmt;
use std::str::FromStr;

use jiff::{
    Timestamp,
    fmt::temporal::{DateTimeParser, DateTimePrinter},
    tz::Offset,
};

#[derive(Clone, Copy)]
pub struct EntryTime {
    pub instant: Timestamp,
    pub offset: Offset,
}

impl FromStr for EntryTime {
    type Err = jiff::Error;

    fn from_str(value: &str) -> std::result::Result<Self, Self::Err> {
        let instant = value.parse()?;
        let offset = DateTimeParser::new()
            .parse_pieces(value)?
            .to_numeric_offset()
            .unwrap_or(Offset::UTC);
        Ok(Self { instant, offset })
    }
}

impl fmt::Display for EntryTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.offset == Offset::UTC {
            self.instant.fmt(f)
        } else {
            f.write_str(
                &DateTimePrinter::new().timestamp_with_offset_to_string(&self.instant, self.offset),
            )
        }
    }
}

pub struct TimeEntry {
    pub id: i64,
    pub project_id: Option<i64>,
    pub start: EntryTime,
    pub stop: Option<EntryTime>,
    pub duration_seconds: i64,
    pub description: String,
}

pub fn sort_time_entries(entries: &mut [TimeEntry]) {
    entries.sort_by_key(|entry| (entry.start.instant, entry.id));
}

impl TimeEntry {
    pub fn minutes(&self, now: Timestamp) -> f64 {
        let seconds = if self.duration_seconds < 0 {
            (now.as_second() - self.start.instant.as_second()).max(0)
        } else {
            self.duration_seconds
        };
        seconds as f64 / 60.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orders_by_start_instant_then_id() {
        let entry = |id, start: &str| TimeEntry {
            id,
            project_id: None,
            start: start.parse().unwrap(),
            stop: None,
            duration_seconds: 60,
            description: String::new(),
        };
        let mut entries = [
            entry(1, "2026-05-01T01:00:00Z"),
            entry(3, "2026-05-01T00:00:00Z"),
            entry(2, "2026-05-01T09:00:00+09:00"),
        ];
        sort_time_entries(&mut entries);
        assert_eq!(entries.map(|entry| entry.id), [2, 3, 1]);
    }
}
