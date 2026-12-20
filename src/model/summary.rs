use std::collections::BTreeMap;

use jiff::{Timestamp, civil::Date, tz::TimeZone};

use super::TimeEntry;

pub type Summary = BTreeMap<Date, BTreeMap<i64, f64>>;

pub fn summarize(entries: &[TimeEntry], location: &TimeZone, now: Timestamp) -> Summary {
    let mut summary = Summary::new();
    for entry in entries {
        if let Some(id) = entry.project_id {
            let date = location.to_datetime(entry.start.instant).date();
            *summary.entry(date).or_default().entry(id).or_default() += entry.minutes(now);
        }
    }
    summary
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::location;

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
        assert_eq!(summary[&jiff::civil::date(2026, 5, 1)][&9], 2.0);
        assert_eq!(summary[&jiff::civil::date(2026, 5, 2)][&3], 1.0);
        assert_eq!(summary.len(), 2);
    }
}
