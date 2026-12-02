use anyhow::Result;

use super::usage;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Format {
    Csv,
    Tsv,
    Json,
    #[default]
    Table,
}

impl Format {
    pub fn parse(value: &str) -> Result<Self> {
        match value {
            "csv" => Ok(Self::Csv),
            "tsv" => Ok(Self::Tsv),
            "json" => Ok(Self::Json),
            "table" => Ok(Self::Table),
            _ => Err(usage("format must be csv, tsv, json, or table")),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Csv => "csv",
            Self::Tsv => "tsv",
            Self::Json => "json",
            Self::Table => "table",
        }
    }
}

pub const SUMMARY_OPTIONS: &[&str] = &[
    "format",
    "days",
    "no-project",
    "project",
    "no-date",
    "date",
    "clipboard",
    "no-clipboard",
];

#[derive(Default)]
pub struct Options<'a> {
    pub format: Option<Format>,
    pub channel: Option<&'a str>,
    pub days: Option<u64>,
    pub month: Option<&'a str>,
    pub template: Option<&'a str>,
    pub fields: Option<&'a str>,
    pub no_project: Option<bool>,
    pub no_date: Option<bool>,
    pub clipboard: Option<bool>,
    pub daily_total: bool,
    pub include_hidden: bool,
    pub watch: bool,
    pub force: bool,
    pub positional: Vec<&'a str>,
}

pub fn parse<'a>(args: &'a [String], allowed: &[&str]) -> Result<Options<'a>> {
    let mut options = Options::default();
    let mut format = None;
    let mut args = args.iter().map(String::as_str);
    while let Some(arg) = args.next() {
        if arg == "--" {
            options.positional.extend(args);
            break;
        }
        if !arg.starts_with('-') {
            options.positional.push(arg);
            continue;
        }
        let (key, inline) = if arg.starts_with("--") {
            arg.split_once('=')
                .map_or((arg, None), |(key, value)| (key, Some(value)))
        } else if matches!(arg.as_bytes().get(1), Some(b'f' | b'd')) && arg.len() > 2 {
            (&arg[..2], Some(&arg[2..]))
        } else {
            (arg, None)
        };
        let name = match key {
            "-f" => "format",
            "-d" => "days",
            _ => key.strip_prefix("--").unwrap_or(key),
        };
        let known = matches!(
            name,
            "format"
                | "channel"
                | "days"
                | "month"
                | "template"
                | "fields"
                | "no-project"
                | "project"
                | "no-date"
                | "date"
                | "clipboard"
                | "no-clipboard"
                | "daily-total"
                | "include-hidden"
                | "watch"
                | "force"
        );
        if !allowed.contains(&name) {
            return Err(usage(format!(
                "unknown option: {}",
                if known { key } else { arg }
            )));
        }
        let mut take = || {
            if let Some(value) = inline {
                return Ok(value);
            }
            match args.next() {
                Some(value) if value.len() > 1 && value.starts_with('-') => Err(usage(format!(
                    "option {key} requires a value; use a long option with = for values starting with a dash"
                ))),
                Some(value) => Ok(value),
                None => Err(usage(format!("option {key} requires a value"))),
            }
        };
        match name {
            "format" => format = Some(take()?),
            "channel" => options.channel = Some(take()?),
            "month" => options.month = Some(take()?),
            "template" => options.template = Some(take()?),
            "fields" => options.fields = Some(take()?),
            "days" => {
                options.days = Some(
                    unsigned_integer(take()?)
                        .filter(|value| *value > 0)
                        .ok_or_else(|| usage("days must be a positive integer"))?,
                );
            }
            _ if inline.is_some() => {
                return Err(usage(format!("Option '{key}' does not take an argument")));
            }
            "no-project" | "project" => options.no_project = Some(name == "no-project"),
            "no-date" | "date" => options.no_date = Some(name == "no-date"),
            "clipboard" | "no-clipboard" => options.clipboard = Some(name == "clipboard"),
            "daily-total" => options.daily_total = true,
            "include-hidden" => options.include_hidden = true,
            "watch" => options.watch = true,
            "force" => options.force = true,
            _ => unreachable!("unknown option has been rejected"),
        }
    }
    options.format = format.map(Format::parse).transpose()?;
    Ok(options)
}

pub fn unsigned_integer(value: &str) -> Option<u64> {
    if !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    value
        .parse()
        .ok()
        .filter(|value| *value <= 9_007_199_254_740_991)
}
