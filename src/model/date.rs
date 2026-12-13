use anyhow::{Result, anyhow};
use jiff::{
    Timestamp,
    civil::Date,
    tz::{AmbiguousOffset, TimeZone},
};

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

pub fn date_range(start: Date, end: Date) -> impl Iterator<Item = Date> {
    std::iter::successors(Some(start), |date| date.tomorrow().ok())
        .take_while(move |date| *date <= end)
}

#[cfg(test)]
mod tests {
    use super::*;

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
