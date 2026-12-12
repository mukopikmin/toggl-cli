use anyhow::Result;
use clap::{Args, CommandFactory, Parser, Subcommand, ValueEnum};

use super::usage;

#[derive(Parser)]
#[command(
    name = "toggl",
    no_binary_name = true,
    disable_help_flag = true,
    disable_help_subcommand = true,
    args_override_self = true
)]
pub(super) enum Cli {
    Init,
    Config(OutputArgs),
    #[command(subcommand)]
    Client(ClientCommand),
    #[command(subcommand)]
    Project(ProjectCommand),
    #[command(subcommand)]
    TimeEntry(TimeEntryCommand),
    #[command(subcommand)]
    Template(TemplateCommand),
    Summary(SummaryArgs),
    Update {
        #[arg(long)]
        channel: Option<String>,
    },
    Completion {
        shell: Shell,
    },
}

#[derive(Subcommand)]
pub(super) enum ClientCommand {
    List(ListArgs),
}

#[derive(Subcommand)]
pub(super) enum ProjectCommand {
    List {
        #[command(flatten)]
        list: ListArgs,
        #[arg(long)]
        include_hidden: bool,
    },
    Reorder,
    Sync,
}

#[derive(Subcommand)]
pub(super) enum TimeEntryCommand {
    List {
        days: Vec<String>,
        #[command(flatten)]
        list: ListArgs,
    },
}

#[derive(Subcommand)]
pub(super) enum TemplateCommand {
    Add {
        name: String,
        #[command(flatten)]
        settings: SummarySettings,
        #[arg(long)]
        force: bool,
    },
    List,
    Show {
        name: String,
    },
    Delete {
        name: String,
    },
}

#[derive(Args)]
pub(super) struct OutputArgs {
    // Validate format and channel after parsing so the last occurrence wins
    // even if an earlier value was invalid.
    #[arg(short, long, default_value = "table")]
    format: String,
    #[arg(long)]
    watch: bool,
}

impl OutputArgs {
    pub fn resolve(&self, app: &super::App<'_>) -> Result<(Format, bool)> {
        let format = Format::parse(&self.format)?;
        app.validate_watch(self.watch, format)?;
        Ok((format, self.watch))
    }
}

#[derive(Args)]
pub(super) struct ListArgs {
    #[command(flatten)]
    pub output: OutputArgs,
    #[arg(long)]
    pub fields: Option<String>,
}

#[derive(Args)]
pub(super) struct SummaryArgs {
    #[command(flatten)]
    pub settings: SummarySettings,
    #[arg(long)]
    pub template: Option<String>,
    #[arg(long, conflicts_with_all = ["days", "dates"])]
    pub month: Option<String>,
    #[arg(long)]
    pub daily_total: bool,
    #[arg(long)]
    pub watch: bool,
}

#[derive(Args)]
pub(super) struct SummarySettings {
    pub dates: Vec<String>,
    #[arg(short, long, conflicts_with = "dates", value_parser = parse_days)]
    pub days: Option<u64>,
    #[arg(short, long)]
    pub format: Option<String>,
    #[arg(long, overrides_with = "no_project")]
    pub project: bool,
    #[arg(long)]
    pub no_project: bool,
    #[arg(long, overrides_with = "no_date")]
    pub date: bool,
    #[arg(long)]
    pub no_date: bool,
    #[arg(long, overrides_with = "no_clipboard")]
    pub clipboard: bool,
    #[arg(long)]
    pub no_clipboard: bool,
}

#[derive(ValueEnum, Clone, Copy)]
pub(super) enum Shell {
    Bash,
    Zsh,
    Fish,
}

#[derive(ValueEnum, Clone, Copy, Default, PartialEq, Eq)]
pub enum Format {
    Csv,
    Tsv,
    Json,
    #[default]
    Table,
}

impl Format {
    pub fn parse(value: &str) -> Result<Self> {
        Self::from_str(value, false).map_err(|_| usage("format must be csv, tsv, json, or table"))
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

fn parse_days(value: &str) -> Result<u64, &'static str> {
    unsigned_integer(value)
        .filter(|n| *n > 0)
        .ok_or("days must be a positive integer")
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

pub(super) fn option_names(command: &clap::Command) -> Vec<(String, &clap::Arg)> {
    let mut options = Vec::new();
    for arg in command.get_arguments() {
        if let Some(short) = arg.get_short() {
            options.push((format!("-{short}"), arg));
        }
        if let Some(long) = arg.get_long() {
            options.push((format!("--{long}"), arg));
        }
    }
    options
}

pub(super) fn find_option<'a>(command: &'a clap::Command, key: &str) -> Option<&'a clap::Arg> {
    option_names(command)
        .into_iter()
        .find(|(name, _)| name == key)
        .map(|(_, arg)| arg)
        .or_else(|| {
            command
                .get_subcommands()
                .find_map(|sub| find_option(sub, key))
        })
}

impl Cli {
    pub fn parse_args(args: &[String]) -> Result<Self> {
        let command =
            Self::try_parse_from(args).map_err(|err| super::diagnostics::parse_error(args, err))?;
        // clap permits a separator after commands without arguments, and
        // accepts '=' on short options. Keep the existing CLI grammar.
        match command {
            Self::Init if args.len() > 1 => return Err(usage("init does not accept arguments")),
            Self::Project(ProjectCommand::Sync | ProjectCommand::Reorder)
            | Self::Template(TemplateCommand::List)
                if args.len() > 2 =>
            {
                return Err(usage(format!(
                    "{} {} does not accept arguments",
                    args[0], args[1]
                )));
            }
            Self::Completion { .. } if args.len() != 2 => {
                return Err(usage(super::diagnostics::SHELL_USAGE));
            }
            _ => {}
        }
        for (index, arg) in args.iter().enumerate().take_while(|(_, arg)| *arg != "--") {
            if arg == "-"
                && index > 0
                && !find_option(&Self::command(), &args[index - 1])
                    .is_some_and(|arg| arg.get_action().takes_values())
            {
                return Err(usage("unknown option: -"));
            }
            if arg.starts_with("-f=") {
                return Err(usage("format must be csv, tsv, json, or table"));
            }
            if arg.starts_with("-d=") {
                return Err(usage("days must be a positive integer"));
            }
        }
        Ok(command)
    }
}
