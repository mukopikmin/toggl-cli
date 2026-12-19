use std::fmt;
use std::io::{self, BufRead, Write};
use std::path::PathBuf;

use anyhow::{Result, anyhow, bail};
use jiff::ZonedDateTime;
use serde::Serialize;

use crate::{
    config,
    toggl::{ClientApi, Credentials},
};

mod completion;
mod lists;
mod options;
mod output;
mod project;
mod reports;
mod templates;
mod update;

use options::{Format, parse};
use output::{delimited, json, spreadsheet_text, terminal_text};

pub const HELP: &str = r#"Usage:
  toggl summary <start-date> <end-date> [options]
  toggl summary --days <days> [options]
  toggl summary --month <month> [options]
  toggl summary --template <name> [options]
  toggl template add <name> [<start-date> <end-date> | --days <days>] [options] [--force]
  toggl template list
  toggl template show <name>
  toggl template delete <name>
  toggl time-entry list <start-day> <end-day> [options]
  toggl client list [options]
  toggl project list [options]
  toggl project reorder
  toggl project sync
  toggl config [options]
  toggl init
  toggl update [--channel stable|nightly]
  toggl completion <bash|zsh|fish>

Commands:
  init        Create the configuration file
  client      List workspace clients as CSV, JSON, or a table
  project     List, reorder, and sync projects
  time-entry  List individual time entries for a range of days
  config      Show configuration values
  summary     Summarize time entries for a range of days
  template    Add, list, show, and delete summary templates
  update      Update the installed Toggl CLI binary
  completion  Print a shell completion script

Options:
  -f, --format <format>  Set the output format: csv, tsv, json, or table (default: table)
      --watch            Redraw table output on terminal resize until Ctrl+C
      --fields <list>    Select comma-separated fields in list output (default: all where supported)
      --include-hidden   Include projects hidden in the configuration (project list)
  -d, --days <days>      Aggregate this many calendar days, including today (>= 1)
      --month <month>    Aggregate an entire month (YYYY-MM, YYYYMM, or YYYY/MM)
      --clipboard        Copy the output to the clipboard as well as stdout
      --no-clipboard     Disable clipboard copying (summary/template add)
      --template <name>  Use a saved summary template
      --force            Replace an existing template (template add only)
  -h, --help             Show this help
      --no-project       Omit the project column (summary CSV/TSV only)
      --no-date          Omit the date header row (summary CSV/TSV only)
      --daily-total      Append daily totals in minutes (summary CSV/TSV/table only)
      --project          Include the project column (summary/template add)
      --date             Include the date header (summary/template add)
      --version          Show the version"#;

#[derive(Debug)]
pub struct UsageError(String);

impl fmt::Display for UsageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for UsageError {}

fn usage(message: impl Into<String>) -> anyhow::Error {
    UsageError(message.into()).into()
}

pub struct App<'a> {
    pub client: &'a dyn ClientApi,
    pub input: &'a mut dyn BufRead,
    pub output: &'a mut dyn Write,
    pub home: Option<PathBuf>,
    pub now: ZonedDateTime,
    pub version: &'a str,
    pub interactive_input: bool,
    pub interactive_output: bool,
}

impl App<'_> {
    pub fn run(&mut self, args: &[String]) -> Result<()> {
        let Some((command, args)) = args.split_first() else {
            writeln!(self.output, "{HELP}")?;
            return Ok(());
        };
        match command.as_str() {
            "completion" => self.completion(args),
            "__complete" => self.complete(args),
            "template" => self.template(args),
            "-h" | "--help" => {
                require_empty(args, "--help does not accept arguments")?;
                writeln!(self.output, "{HELP}")?;
                Ok(())
            }
            "--version" => {
                require_empty(args, "--version does not accept arguments")?;
                writeln!(self.output, "{}", self.version)?;
                Ok(())
            }
            "init" => self.init(args),
            "config" => self.show_config(args),
            "project" => self.project(args),
            "client" => self.client_list(subcommand("client", args, "list")?),
            "time-entry" => self.time_entries(subcommand("time-entry", args, "list")?),
            "summary" => self.summary(args),
            "update" => self.update(args),
            _ => Err(usage(format!("unknown command: {command}"))),
        }
    }

    fn load_config(&self) -> Result<config::Document> {
        config::load(self.home.as_deref())
    }

    fn emit(&mut self, text: &str) -> Result<()> {
        writeln!(self.output, "{text}")?;
        Ok(())
    }

    fn show_config(&mut self, args: &[String]) -> Result<()> {
        let options = parse(args, &["format", "watch"])?;
        require_empty(
            &options.positional,
            "config does not accept positional arguments",
        )?;
        let format = options.format.unwrap_or_default();
        self.validate_watch(options.watch, format)?;
        let config = self.load_config()?.config;
        if format == Format::Json {
            #[derive(Serialize)]
            #[serde(rename_all = "UPPERCASE")]
            struct Visible<'a> {
                workspace: &'a str,
                #[serde(skip_serializing_if = "str::is_empty")]
                timezone: &'a str,
            }
            return self.emit(&json(&Visible {
                workspace: &config.workspace,
                timezone: &config.timezone,
            })?);
        }

        let mut rows = vec![vec!["WORKSPACE".into(), config.workspace]];
        if !config.timezone.is_empty() {
            rows.push(vec!["TIMEZONE".into(), config.timezone]);
        }
        if format == Format::Table {
            self.write_table(
                &["Setting", "Value"],
                &rows,
                &[vec!["Key", "Val"]],
                options.watch,
                false,
                false,
            )
        } else {
            for row in &mut rows {
                row[1] = spreadsheet_text(format, &row[1]);
                if self.interactive_output {
                    row[1] = terminal_text(&row[1]);
                }
            }
            self.emit(&delimited(
                Some(&["Setting", "Value"]),
                &rows,
                format,
                false,
            ))
        }
    }

    fn init(&mut self, args: &[String]) -> Result<()> {
        require_empty(args, "init does not accept arguments")?;
        let path = config::path(self.home.as_deref())?;
        config::ensure_new(&path, "")?;
        let workspace = self.prompt("Workspace", "", false)?;
        let token = self.prompt("API token", "", true)?;
        let timezone = self.prompt("Timezone", "Asia/Tokyo", false)?;
        config::create(
            &path,
            &config::initial(&workspace, &token, &timezone).to_string(),
        )?;
        self.emit(&format!("Wrote {}", config::DISPLAY_PATH))
    }

    fn prompt(&mut self, label: &str, default: &str, secret: bool) -> Result<String> {
        loop {
            if default.is_empty() {
                write!(self.output, "{label}: ")?;
            } else {
                write!(self.output, "{label} [{default}]: ")?;
            }
            self.output.flush()?;
            let read = if secret && self.interactive_input {
                let result = rpassword::read_password();
                writeln!(self.output)?;
                result
            } else {
                let mut line = String::new();
                self.input.read_line(&mut line).and_then(|bytes| {
                    if bytes == 0 {
                        Err(io::ErrorKind::UnexpectedEof.into())
                    } else {
                        Ok(line)
                    }
                })
            };
            let line = read.map_err(|err| {
                if err.kind() == io::ErrorKind::UnexpectedEof {
                    anyhow!("Input ended before {label} was provided")
                } else {
                    anyhow!("Unable to read {label}: {err}")
                }
            })?;
            let value = line.trim();
            if !value.is_empty() {
                return Ok(value.into());
            }
            if !default.is_empty() {
                return Ok(default.into());
            }
            if !self.interactive_input {
                bail!("{label} is required");
            }
            writeln!(self.output, "{label} is required. Please enter a value.")?;
        }
    }

    fn client_list(&mut self, args: &[String]) -> Result<()> {
        let options = parse(args, &["format", "watch", "fields"])?;
        require_empty(
            &options.positional,
            "client list does not accept positional arguments",
        )?;
        let format = options.format.unwrap_or_default();
        self.validate_watch(options.watch, format)?;
        let fields = lists::select("client", lists::CLIENT_FIELDS, options.fields)?;
        let config = self.load_config()?.config;
        let clients = self.client.clients(credentials(&config))?;
        self.write_list(&clients, &fields, format, options.watch, false)
    }
}

fn credentials(config: &config::Config) -> Credentials<'_> {
    Credentials {
        workspace: &config.workspace,
        token: &config.token,
    }
}

fn require_empty<T>(args: &[T], message: &str) -> Result<()> {
    if args.is_empty() {
        Ok(())
    } else {
        Err(usage(message))
    }
}

fn subcommand<'a>(command: &str, args: &'a [String], expected: &str) -> Result<&'a [String]> {
    match args.split_first() {
        None => Err(usage(format!(
            "{command} requires a subcommand: {expected}"
        ))),
        Some((verb, rest)) if verb == expected => Ok(rest),
        Some((verb, _)) => Err(usage(format!("unknown {command} subcommand: {verb}"))),
    }
}
