use std::num::NonZeroU64;

use anyhow::{Result, anyhow, bail};
use clap::ValueEnum;
use jiff::civil::Date;

use crate::config::templates::{SavedSummary, Templates, validate_name};

use super::options::{SummarySettings, TemplateCommand};
use super::{App, Format, usage};

pub fn settings(mut saved: SavedSummary, options: SummarySettings) -> Result<SavedSummary> {
    if let Some(days) = options.days {
        saved.days = Some(days);
        saved.start_date.clear();
        saved.end_date.clear();
    } else if let (Some(start), Some(end)) = (options.start_date, options.end_date) {
        parse_date(&start)?;
        parse_date(&end)?;
        saved.days = None;
        saved.start_date = start;
        saved.end_date = end;
    }
    if let Some(format) = options.format {
        saved.format = format
            .to_possible_value()
            .expect("all formats are visible")
            .get_name()
            .into();
    }
    if saved.format.is_empty() {
        saved.format = "table".into();
    }
    if options.no_project || options.project {
        saved.no_project = options.no_project;
    }
    if options.no_date || options.date {
        saved.no_date = options.no_date;
    }
    if options.clipboard || options.no_clipboard {
        saved.clipboard = options.clipboard;
    }
    Ok(saved)
}

pub(super) enum Period {
    Dates { from: Date, to: Date },
    Days(NonZeroU64),
    CurrentMonth,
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
        Format::from_str(&saved.format, false).map_err(usage)?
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

    pub(super) fn template(&mut self, command: TemplateCommand) -> Result<()> {
        match command {
            TemplateCommand::List => {
                for name in self.load_templates()?.entries.keys() {
                    self.emit(name)?;
                }
            }
            TemplateCommand::Add {
                name,
                settings: options,
                force,
            } => {
                let saved = settings(SavedSummary::default(), options)?;
                validate_output(&saved)?;
                Period::from_saved(&saved)?;
                validate_name(&name).map_err(|error| usage(error.to_string()))?;
                let mut templates = self.load_templates()?;
                if templates.entries.contains_key(&name) && !force {
                    bail!(
                        "template {name:?} already exists; use template add --force to replace it"
                    );
                }
                templates.entries.insert(name.clone(), saved);
                templates.save()?;
                self.emit(&format!("Added template {name:?}"))?;
            }
            TemplateCommand::Show { ref name } | TemplateCommand::Delete { ref name } => {
                validate_name(name).map_err(|error| usage(error.to_string()))?;
                let mut templates = self.load_templates()?;
                if matches!(command, TemplateCommand::Show { .. }) {
                    let entry = templates
                        .entries
                        .get_key_value(name)
                        .ok_or_else(|| anyhow!("unknown template: {name}"))?;
                    self.output
                        .write_all(Templates::encode([entry]).as_bytes())?;
                } else {
                    if templates.entries.remove(name).is_none() {
                        bail!("unknown template: {name}");
                    }
                    templates.save()?;
                    self.emit(&format!("Deleted template {name:?}"))?;
                }
            }
        }
        Ok(())
    }
}
