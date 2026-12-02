use std::num::NonZeroU64;

use anyhow::{Result, anyhow, bail};
use jiff::civil::Date;

use crate::config::templates::{SavedSummary, Templates, validate_name};

use super::options::{Options, SUMMARY_OPTIONS};
use super::{App, Format, parse, require_empty, usage};

pub fn settings(
    mut saved: SavedSummary,
    options: &Options<'_>,
    dates: &[&str],
) -> Result<SavedSummary> {
    if options.days.is_some() && !dates.is_empty() {
        return Err(usage(
            "summary accepts either start and end date or --days, not both",
        ));
    }
    if let Some(days) = options.days {
        saved.days = Some(days);
        saved.start_date.clear();
        saved.end_date.clear();
    } else if let [start, end] = dates {
        parse_date(start)?;
        parse_date(end)?;
        saved.days = None;
        saved.start_date = (*start).into();
        saved.end_date = (*end).into();
    } else if !dates.is_empty() {
        return Err(usage("summary requires start and end date or --days"));
    }
    if let Some(format) = options.format {
        saved.format = format.name().into();
    }
    if saved.format.is_empty() {
        saved.format = "table".into();
    }
    saved.no_project = options.no_project.unwrap_or(saved.no_project);
    saved.no_date = options.no_date.unwrap_or(saved.no_date);
    saved.clipboard = options.clipboard.unwrap_or(saved.clipboard);
    Ok(saved)
}

pub(super) enum Period {
    Dates { from: Date, to: Date },
    Days(NonZeroU64),
}

impl Period {
    pub(super) fn from_saved(saved: &SavedSummary) -> Result<Option<Self>> {
        let has_dates = !saved.start_date.is_empty() || !saved.end_date.is_empty();
        if let Some(days) = saved.days {
            let days = NonZeroU64::new(days)
                .filter(|days| days.get() <= 9_007_199_254_740_991)
                .ok_or_else(|| usage("days must be a positive safe integer"))?;
            if has_dates {
                return Err(usage(
                    "summary accepts either start and end date or --days, not both",
                ));
            }
            return Ok(Some(Self::Days(days)));
        }
        if !has_dates {
            return Ok(None);
        }
        if saved.start_date.is_empty() || saved.end_date.is_empty() {
            return Err(usage("summary requires start and end date or --days"));
        }
        let from = parse_date(&saved.start_date)?;
        let to = parse_date(&saved.end_date)?;
        if from > to {
            return Err(usage("start date must not be after end date"));
        }
        Ok(Some(Self::Dates { from, to }))
    }
}

pub fn validate_output(saved: &SavedSummary) -> Result<Format> {
    let format = if saved.format.is_empty() {
        Format::default()
    } else {
        Format::parse(&saved.format)?
    };
    if saved.format == "table" && (saved.no_project || saved.no_date) {
        return Err(usage(
            "--no-project and --no-date cannot be used with table format",
        ));
    }
    Ok(format)
}

fn parse_date(text: &str) -> Result<Date> {
    if text.len() != 10
        || !text.bytes().enumerate().all(|(index, byte)| {
            if matches!(index, 4 | 7) {
                byte == b'-'
            } else {
                byte.is_ascii_digit()
            }
        })
    {
        return Err(usage("start and end date must use YYYY-MM-DD"));
    }
    text.parse()
        .map_err(|_| usage("start and end date must be valid dates"))
}

impl App<'_> {
    pub fn load_templates(&self) -> Result<Templates> {
        let templates = Templates::load(self.home.as_deref())?;
        for (name, saved) in &templates.entries {
            validate_output(saved)
                .and_then(|_| Period::from_saved(saved))
                .map_err(|error| anyhow!("invalid template {name:?}: {error}"))?;
        }
        Ok(templates)
    }

    pub(super) fn template(&mut self, args: &[String]) -> Result<()> {
        let Some((verb, args)) = args.split_first() else {
            return Err(usage(
                "template requires a subcommand: add, list, show, or delete",
            ));
        };
        match verb.as_str() {
            "list" => {
                require_empty(args, "template list does not accept arguments")?;
                for name in self.load_templates()?.entries.keys() {
                    self.emit(name)?;
                }
            }
            "add" => {
                let options = parse(args, &[SUMMARY_OPTIONS, &["force"]].concat())?;
                let Some((name, dates)) = options.positional.split_first() else {
                    return Err(usage("template add requires a name"));
                };
                let saved = settings(SavedSummary::default(), &options, dates)?;
                validate_output(&saved)?;
                Period::from_saved(&saved)?;
                validate_name(name).map_err(|error| usage(error.to_string()))?;
                let mut templates = self.load_templates()?;
                if templates.entries.contains_key(*name) && !options.force {
                    bail!(
                        "template {name:?} already exists; use template add --force to replace it"
                    );
                }
                templates.entries.insert((*name).into(), saved);
                templates.save()?;
                self.emit(&format!("Added template {name:?}"))?;
            }
            "show" | "delete" => {
                let options = parse(args, &[])?;
                let [name] = options.positional.as_slice() else {
                    return Err(usage(format!("template {verb} requires a name")));
                };
                validate_name(name).map_err(|error| usage(error.to_string()))?;
                let mut templates = self.load_templates()?;
                if verb == "show" {
                    let entry = templates
                        .entries
                        .get_key_value(*name)
                        .ok_or_else(|| anyhow!("unknown template: {name}"))?;
                    self.output
                        .write_all(Templates::encode([entry]).as_bytes())?;
                } else {
                    if templates.entries.remove(*name).is_none() {
                        bail!("unknown template: {name}");
                    }
                    templates.save()?;
                    self.emit(&format!("Deleted template {name:?}"))?;
                }
            }
            _ => return Err(usage(format!("unknown template subcommand: {verb}"))),
        }
        Ok(())
    }
}
