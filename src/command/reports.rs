use std::collections::BTreeMap;

use anyhow::{Result, anyhow};
use jiff::{Span, civil::Date};

use crate::config::templates::{SavedSummary, validate_name};
use crate::model;

use super::lists::{Field, select};
use super::options::{SUMMARY_OPTIONS, unsigned_integer};
use super::output::{clipboard, delimited, spreadsheet_text, terminal_text};
use super::templates::{Period, settings, validate_output};
use super::{App, Format, credentials, json, parse, usage};

const ENTRY_FIELDS: &[Field<OutputEntry>] = &[
    Field("id", "id", "id", |e| e.id.into()),
    Field("description", "description", "desc", |e| {
        e.description.clone().into()
    }),
    Field("project_id", "project_id", "proj_id", |e| {
        e.project_id.into()
    }),
    Field("start", "start", "start", |e| e.start.clone().into()),
    Field("stop", "stop", "stop", |e| e.stop.clone().into()),
    Field("duration_minutes", "duration_minutes", "mins", |e| {
        e.duration_minutes.into()
    }),
];

pub fn entry_field_names() -> impl Iterator<Item = &'static str> {
    ENTRY_FIELDS.iter().map(|field| field.0)
}

impl App<'_> {
    pub(super) fn summary(&mut self, args: &[String]) -> Result<()> {
        let allowed = [
            SUMMARY_OPTIONS,
            &["template", "month", "watch", "daily-total"],
        ]
        .concat();
        let options = parse(args, &allowed)?;
        if options.month.is_some() && (options.days.is_some() || !options.positional.is_empty()) {
            return Err(usage(
                "summary accepts only one of start and end date, --days, or --month",
            ));
        }
        let saved = if let Some(name) = options.template {
            validate_name(name).map_err(|error| usage(error.to_string()))?;
            self.load_templates()?
                .entries
                .remove(name)
                .ok_or_else(|| anyhow!("unknown template: {name}"))?
        } else {
            SavedSummary::default()
        };
        let saved = settings(saved, &options, &options.positional)?;
        let month = options.month.map(parse_month).transpose()?;
        let format = validate_output(&saved)?;
        if format == Format::Json && options.daily_total {
            return Err(usage("--daily-total cannot be used with json format"));
        }
        let period = if let Some(from) = month {
            Period::Dates {
                from,
                to: from.last_of_month(),
            }
        } else {
            Period::from_saved(&saved)?
                .ok_or_else(|| usage("summary requires start and end date or --days"))?
        };
        self.validate_watch(options.watch, format)?;
        let config = self.load_config()?.config;
        let location = model::location(&config.timezone)?;
        let now = self.now.timestamp();
        let (from, to) = match period {
            Period::Dates { from, to } => (from, to),
            Period::Days(days) => {
                let today = location.to_datetime(now).date();
                let previous = i64::try_from(days.get() - 1)?;
                let from = Span::new()
                    .try_days(previous)
                    .and_then(|span| today.checked_sub(span))
                    .map_err(|_| usage("days is outside the supported date range"))?;
                (from, today)
            }
        };
        let mut entries = self
            .client
            .time_entries(&config.token, &location, from, to)?;
        entries.retain(|entry| {
            !entry
                .project_id
                .and_then(|id| config.projects.get(&id))
                .is_some_and(|p| p.hidden)
        });
        let summary = model::summarize(&entries, &location, now);
        if format == Format::Json {
            return self.write_summary_text(&summary_json(&summary)?, saved.clipboard);
        }
        let projects = model::sorted_projects(
            self.client
                .projects(credentials(&config), &config.projects)?,
            false,
        );
        let days = model::date_range(from, to).collect::<Vec<_>>();
        let mut totals = vec![0.0; days.len()];
        let mut rows = Vec::new();
        for project in &projects {
            let mut row = vec![spreadsheet_text(format, &project.display_name)];
            for (day, total) in days.iter().zip(&mut totals) {
                let minutes = summary
                    .get(day)
                    .and_then(|values| values.get(&project.id))
                    .copied()
                    .unwrap_or(0.0);
                *total += minutes;
                row.push(if minutes == 0.0 {
                    String::new()
                } else {
                    rounded(minutes).to_string()
                });
            }
            rows.push(row);
        }
        if options.daily_total {
            let mut row = vec!["Total".into()];
            row.extend(
                totals
                    .into_iter()
                    .map(|minutes| rounded(minutes).to_string()),
            );
            rows.push(row);
        }

        let labels = days.iter().map(ToString::to_string).collect::<Vec<_>>();
        let mut headers = vec!["Project"];
        headers.extend(labels.iter().map(String::as_str));
        if format == Format::Table {
            let (mut compact, mut minimal) =
                (vec![String::from("Proj.")], vec![String::from("Proj.")]);
            let same_year = from.year() == to.year();
            let same_month = same_year && from.month() == to.month();
            let mut previous_month = None;
            for (day, label) in days.iter().zip(&labels) {
                let month = (day.year(), day.month());
                let short = if same_year {
                    format!("{:02}-{:02}", day.month(), day.day())
                } else {
                    label.clone()
                };
                let minimal_label = if same_month || previous_month == Some(month) {
                    day.day().to_string()
                } else {
                    short.clone()
                };
                compact.push(short);
                minimal.push(minimal_label);
                previous_month = Some(month);
            }
            let alternatives = [
                compact.iter().map(String::as_str).collect(),
                minimal.iter().map(String::as_str).collect(),
            ];
            return self.write_table(
                &headers,
                &rows,
                &alternatives,
                options.watch,
                true,
                saved.clipboard,
            );
        }
        if saved.no_project {
            headers.remove(0);
            for row in &mut rows {
                row.remove(0);
            }
        } else if self.interactive_output {
            for row in &mut rows {
                row[0] = terminal_text(&row[0]);
            }
        }
        let text = delimited(
            (!saved.no_date).then_some(&headers[..]),
            &rows,
            format,
            false,
        );
        self.write_summary_text(&text, saved.clipboard)
    }

    fn write_summary_text(&mut self, text: &str, copy: bool) -> Result<()> {
        self.emit(text)?;
        if copy {
            self.output.flush()?;
            clipboard(text)?;
        }
        Ok(())
    }

    pub(super) fn time_entries(&mut self, args: &[String]) -> Result<()> {
        let options = parse(args, &["format", "watch", "fields"])?;
        let [start, end] = options.positional.as_slice() else {
            return Err(usage("time-entry list requires start and end day"));
        };
        let format = options.format.unwrap_or_default();
        self.validate_watch(options.watch, format)?;
        let fields = select("time-entry", ENTRY_FIELDS, options.fields)?;
        let parse_day = |value| {
            unsigned_integer(value).ok_or_else(|| usage("start and end day must be valid integers"))
        };
        let (start, end) = (parse_day(start)?, parse_day(end)?);
        if !(1..=31).contains(&start) || !(1..=31).contains(&end) {
            return Err(usage("start and end day must be valid dates"));
        }
        if start > end {
            return Err(usage("start day must not be after end day"));
        }
        let config = self.load_config()?.config;
        let timezone = model::location(&config.timezone)?;
        let now = self.now.timestamp();
        let today = timezone.to_datetime(now).date();
        let date = |day| {
            Date::new(today.year(), today.month(), day as i8)
                .map_err(|_| usage("start and end day must be valid dates"))
        };
        let mut entries =
            self.client
                .time_entries(&config.token, &timezone, date(start)?, date(end)?)?;
        entries.sort_by_key(|entry| (entry.start.instant, entry.id));
        let entries = entries
            .into_iter()
            .map(|entry| {
                let minutes = rounded(entry.minutes(now));
                OutputEntry {
                    id: entry.id,
                    description: entry.description,
                    project_id: entry.project_id,
                    start: entry.start.to_string(),
                    stop: entry.stop.map(|stop| stop.to_string()),
                    duration_minutes: minutes,
                }
            })
            .collect::<Vec<_>>();
        self.write_list(&entries, &fields, format, options.watch, false)
    }
}

fn summary_json(summary: &model::Summary) -> Result<String> {
    // Keep the established JSON order, which sorts the rendered keys as text.
    let output: BTreeMap<_, BTreeMap<_, _>> = summary
        .iter()
        .map(|(date, minutes)| {
            let projects = minutes
                .iter()
                .map(|(id, minutes)| (id.to_string(), minutes))
                .collect();
            (date.to_string(), projects)
        })
        .collect();
    json(&output)
}

struct OutputEntry {
    id: i64,
    description: String,
    project_id: Option<i64>,
    start: String,
    stop: Option<String>,
    duration_minutes: f64,
}

fn rounded(value: f64) -> f64 {
    ((value * 100.0 + 0.5) as i64) as f64 / 100.0
}

fn parse_month(value: &str) -> Result<Date> {
    let invalid = || usage("month must use YYYY-MM, YYYYMM, or YYYY/MM");
    let (year, month) = match value.as_bytes() {
        [year @ .., b'-' | b'/', a, b] if year.len() == 4 => (year, &[*a, *b][..]),
        [year @ .., a, b] if year.len() == 4 => (year, &[*a, *b][..]),
        _ => return Err(invalid()),
    };
    if !year.iter().chain(month).all(u8::is_ascii_digit) {
        return Err(invalid());
    }
    let year = std::str::from_utf8(year)?.parse::<i16>()?;
    let month = std::str::from_utf8(month)?.parse::<i8>()?;
    Date::new(year, month, 1).map_err(|_| usage("month must be a valid month"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_json_orders_project_keys_as_text() {
        let date = jiff::civil::date(2026, 5, 1);
        let summary = model::Summary::from([(date, BTreeMap::from([(2, 0.5), (10, 1.0)]))]);
        assert_eq!(
            summary_json(&summary).unwrap(),
            "{\n  \"2026-05-01\": {\n    \"10\": 1,\n    \"2\": 0.5\n  }\n}"
        );
    }
}
