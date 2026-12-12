use std::fmt;
use std::io::{self, BufRead, Write};
use std::path::PathBuf;

use anyhow::{Result, anyhow, bail};
use jiff::Zoned;
use serde::Serialize;

use crate::{config, toggl::ClientApi};

mod completion;
mod diagnostics;
mod lists;
mod options;
mod output;
mod project;
mod reports;
mod templates;
mod update;

use options::{Cli, ClientCommand, Format, ListArgs, OutputArgs, TimeEntryCommand};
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
    pub now: Zoned,
    pub version: &'a str,
    pub interactive_input: bool,
    pub interactive_output: bool,
}

impl App<'_> {
    pub fn run(&mut self, args: &[String]) -> Result<()> {
        match args.split_first() {
            None => return self.emit(HELP),
            Some((flag, rest)) if matches!(flag.as_str(), "-h" | "--help" | "--version") => {
                let version = flag == "--version";
                if !rest.is_empty() {
                    return Err(usage(if version {
                        "--version does not accept arguments"
                    } else {
                        "--help does not accept arguments"
                    }));
                }
                return self.emit(if version { self.version } else { HELP });
            }
            Some((command, words)) if command == "__complete" => return self.complete(words),
            _ => {}
        }
        match Cli::parse_args(args)? {
            Cli::Completion { shell } => self.completion(shell),
            Cli::Template(command) => self.template(command),
            Cli::Init => self.init(),
            Cli::Config(options) => self.show_config(options),
            Cli::Project(command) => self.project(command),
            Cli::Client(ClientCommand::List(list)) => self.client_list(list),
            Cli::TimeEntry(TimeEntryCommand::List { days, list }) => self.time_entries(&days, list),
            Cli::Summary(options) => self.summary(options),
            Cli::Update { channel } => self.update(channel.as_deref()),
        }
    }

    fn load_config(&self) -> Result<config::Document> {
        config::load(self.home.as_deref())
    }

    fn emit(&mut self, text: &str) -> Result<()> {
        writeln!(self.output, "{text}")?;
        Ok(())
    }

    fn show_config(&mut self, options: OutputArgs) -> Result<()> {
        let (format, watch) = options.resolve(self)?;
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
                watch,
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

    fn init(&mut self) -> Result<()> {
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

    fn client_list(&mut self, list: ListArgs) -> Result<()> {
        let (format, watch) = list.output.resolve(self)?;
        let fields = lists::select("client", lists::CLIENT_FIELDS, list.fields.as_deref())?;
        let clients = self.client.clients(&self.load_config()?.config)?;
        self.write_list(&clients, &fields, format, watch, false)
    }
}
