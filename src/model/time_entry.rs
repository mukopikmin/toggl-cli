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
