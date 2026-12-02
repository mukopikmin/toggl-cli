use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use anyhow::{Result, anyhow};
use jiff::{
    Timestamp,
    civil::Date,
    fmt::temporal::{DateTimeParser, DateTimePrinter},
    tz::{AmbiguousOffset, Offset, TimeZone},
};

pub struct Client {
    pub id: i64,
    pub name: String,
}

pub struct Project {
    pub id: i64,
    pub name: String,
    pub alias: Option<String>,
    pub display_name: String,
    pub active: bool,
    pub hidden: bool,
    pub display_order: Option<f64>,
}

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

pub type Summary = BTreeMap<String, BTreeMap<String, f64>>;

pub fn sorted_projects(mut projects: Vec<Project>, include_hidden: bool) -> Vec<Project> {
    projects.retain(|project| project.active && (include_hidden || !project.hidden));
    projects.sort_by(|a, b| {
        a.display_order
            .unwrap_or(f64::INFINITY)
            .partial_cmp(&b.display_order.unwrap_or(f64::INFINITY))
            .expect("project order is finite")
    });
    projects
}

pub fn location(timezone: &str) -> Result<TimeZone> {
    match timezone {
        "" | "Local" => Ok(TimeZone::system()),
        zone => TimeZone::get(zone).map_err(|_| anyhow!("unknown time zone {zone}")),
    }
}

pub fn utc_midnight(location: &TimeZone, date: Date) -> Result<Timestamp> {
    let midnight = location.to_ambiguous_timestamp(date.at(0, 0, 0, 0));
    if matches!(midnight.offset(), AmbiguousOffset::Gap { .. }) {
        // A clock change can skip midnight or the entire date. Use the
        // first instant after the gap to keep consecutive API ranges adjacent.
        let earlier = midnight.earlier()?;
        let later = midnight.later()?;
        return Ok(location
            .following(earlier)
            .next()
            .filter(|transition| transition.timestamp() <= later)
            .map_or(later, |transition| transition.timestamp()));
    }
    Ok(midnight.earlier()?)
}

pub fn summarize(entries: &[TimeEntry], location: &TimeZone, now: Timestamp) -> Summary {
    let mut summary = Summary::new();
    for entry in entries {
        if let Some(id) = entry.project_id {
            let date = location.to_datetime(entry.start.instant).date().to_string();
            *summary
                .entry(date)
                .or_default()
                .entry(id.to_string())
                .or_default() += entry.minutes(now);
        }
    }
    summary
}

pub fn date_range(start: Date, end: Date) -> impl Iterator<Item = Date> {
    std::iter::successors(Some(start), |date| date.tomorrow().ok())
        .take_while(move |date| *date <= end)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_groups_by_local_start_date_and_counts_running_entries() {
        let entry = |project_id, start: &str, duration_seconds| TimeEntry {
            id: 1,
            project_id,
            start: start.parse().unwrap(),
            stop: None,
            duration_seconds,
            description: String::new(),
        };
        let entries = [
            entry(Some(9), "2026-04-30T15:30:00Z", 90),
            entry(Some(9), "2026-05-01T00:00:00Z", 30),
            entry(Some(3), "2026-05-02T11:59:00Z", -1),
            entry(Some(3), "2026-05-02T12:01:00Z", -1),
            entry(None, "2026-05-02T12:00:00Z", 600),
        ];
        let summary = summarize(
            &entries,
            &location("Asia/Tokyo").unwrap(),
            "2026-05-02T12:00:00Z".parse().unwrap(),
        );
        assert_eq!(summary["2026-05-01"]["9"], 2.0);
        assert_eq!(summary["2026-05-02"]["3"], 1.0);
        assert_eq!(summary.len(), 2);
    }

    #[test]
    fn day_boundaries_handle_midnight_gaps_and_skipped_dates() {
        for (zone, date, expected) in [
            ("America/Sao_Paulo", "2015-10-18", "2015-10-18T03:00:00Z"),
            ("Pacific/Apia", "2011-12-30", "2011-12-30T10:00:00Z"),
            ("Pacific/Apia", "2011-12-31", "2011-12-30T10:00:00Z"),
        ] {
            assert_eq!(
                utc_midnight(&location(zone).unwrap(), date.parse().unwrap())
                    .unwrap()
                    .to_string(),
                expected
            );
        }
    }
}
