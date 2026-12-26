use std::io::{self, BufRead, Write};
use std::path::PathBuf;

use anyhow::{Result, anyhow, bail};
use clap::{Parser, error::ErrorKind};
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

use options::{Cli, ClientCommand, Format, ListArgs, OutputArgs, TimeEntryCommand};
use output::{delimited, json, spreadsheet_text, terminal_text};

pub use clap::Error as UsageError;

fn usage(message: impl std::fmt::Display) -> anyhow::Error {
    UsageError::raw(ErrorKind::ValueValidation, format!("{message}\n")).into()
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
        if let [command, words @ ..] = args
            && command == "__complete"
        {
            return self.complete(words);
        }
        let command = match Cli::try_parse_from(args) {
            Ok(command) => command,
            // The updater and release scripts expect the bare version number.
            Err(err) if err.kind() == ErrorKind::DisplayVersion => return self.emit(self.version),
            Err(err) if args.is_empty() || err.kind() == ErrorKind::DisplayHelp => {
                write!(self.output, "{err}")?;
                return Ok(());
            }
            Err(err) => return Err(err.into()),
        };
        match command {
            // Reject stray separators before running commands that can write configuration.
            Cli::Init
            | Cli::Project(options::ProjectCommand::Sync | options::ProjectCommand::Reorder)
                if args.last().is_some_and(|word| word == "--") =>
            {
                Err(usage("unexpected argument '--'"))
            }
            Cli::Completion { shell } => self.completion(shell),
            Cli::Template(command) => self.template(command),
            Cli::Init => self.init(),
            Cli::Config(options) => self.show_config(options),
            Cli::Project(command) => self.project(command),
            Cli::Client(ClientCommand::List(list)) => self.client_list(list),
            Cli::TimeEntry(TimeEntryCommand::List {
                start_day,
                end_day,
                list,
            }) => self.time_entries(start_day, end_day, list),
            Cli::Summary(options) => self.summary(options),
            Cli::Update { channel } => self.update(channel),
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
        let OutputArgs { format, watch } = options;
        self.validate_watch(watch, format)?;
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
        let OutputArgs { format, watch } = list.output;
        self.validate_watch(watch, format)?;
        let fields = lists::select("client", lists::CLIENT_FIELDS, list.fields.as_deref())?;
        let config = self.load_config()?.config;
        let clients = self.client.clients(credentials(&config))?;
        self.write_list(&clients, &fields, format, watch, false)
    }
}

fn credentials(config: &config::Config) -> Credentials<'_> {
    Credentials {
        workspace: &config.workspace,
        token: &config.token,
    }
}
