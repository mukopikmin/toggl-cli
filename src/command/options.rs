use clap::{Args, Parser, Subcommand, ValueEnum};

use super::update::Channel;

/// Summarize Toggl Track time by project and date.
#[derive(Parser)]
#[command(name = "toggl", bin_name = "toggl", version = crate::VERSION, no_binary_name = true,
          disable_help_subcommand = true, args_override_self = true)]
pub(super) enum Cli {
    /// Create the configuration file
    Init,
    /// Show configuration values
    Config(OutputArgs),
    /// View workspace clients
    #[command(subcommand)]
    Client(ClientCommand),
    /// List, reorder, and sync projects
    #[command(subcommand)]
    Project(ProjectCommand),
    /// View individual time entries
    #[command(subcommand)]
    TimeEntry(TimeEntryCommand),
    /// Manage saved summary templates
    #[command(subcommand)]
    Template(TemplateCommand),
    /// Summarize time by project and date
    Summary(SummaryArgs),
    /// Update the installed Toggl CLI binary
    Update {
        /// Select the release channel (defaults to the current channel)
        #[arg(long)]
        channel: Option<Channel>,
    },
    /// Print a shell completion script
    Completion { shell: Shell },
}

#[derive(Subcommand)]
pub(super) enum ClientCommand {
    /// List workspace clients
    List(ListArgs),
}

#[derive(Subcommand)]
pub(super) enum ProjectCommand {
    /// List workspace projects
    List {
        #[command(flatten)]
        list: ListArgs,
        /// Include projects hidden in the configuration
        #[arg(long)]
        include_hidden: bool,
    },
    /// Reorder visible projects interactively
    Reorder,
    /// Add missing active projects to the configuration
    Sync,
}

#[derive(Subcommand)]
pub(super) enum TimeEntryCommand {
    /// List entries for an inclusive range of days in the current month
    List {
        /// First day of the month to include (1-31)
        #[arg(value_parser = parse_day)]
        start_day: i8,
        /// Last day of the month to include (1-31)
        #[arg(value_parser = parse_day)]
        end_day: i8,
        #[command(flatten)]
        list: ListArgs,
    },
}

#[derive(Subcommand)]
pub(super) enum TemplateCommand {
    /// Save a summary template
    Add {
        name: String,
        #[command(flatten)]
        settings: SummarySettings,
        /// Replace an existing template
        #[arg(long)]
        force: bool,
    },
    /// List saved template names
    List,
    /// Show a saved template
    Show { name: String },
    /// Delete a saved template
    Delete { name: String },
}

#[derive(Args)]
pub(super) struct OutputArgs {
    /// Set the output format
    #[arg(short, long, default_value = "table")]
    pub format: Format,
    /// Redraw the table on terminal resize until Ctrl+C
    #[arg(long)]
    pub watch: bool,
}

#[derive(Args)]
pub(super) struct ListArgs {
    #[command(flatten)]
    pub output: OutputArgs,
    /// Select a comma-separated list of fields (defaults to all)
    #[arg(long)]
    pub fields: Option<String>,
}

#[derive(Args)]
#[command(group(clap::ArgGroup::new("period").required(true).multiple(true)
    .args(["start_date", "days", "month", "template"])))]
pub(super) struct SummaryArgs {
    #[command(flatten)]
    pub settings: SummarySettings,
    /// Use a saved template and override its settings with explicit options
    #[arg(long)]
    pub template: Option<String>,
    /// Summarize a full month (YYYY-MM, YYYYMM, YYYY/MM, or this for the current month)
    #[arg(long, conflicts_with_all = ["days", "start_date"])]
    pub month: Option<String>,
    /// Append daily totals in minutes (CSV, TSV, or table)
    #[arg(long)]
    pub daily_total: bool,
    /// Redraw the table on terminal resize until Ctrl+C
    #[arg(long)]
    pub watch: bool,
}

#[derive(Args)]
pub(super) struct SummarySettings {
    /// First date to include (YYYY-MM-DD)
    #[arg(requires = "end_date")]
    pub start_date: Option<String>,
    /// Last date to include (YYYY-MM-DD)
    pub end_date: Option<String>,
    /// Number of calendar days to include, ending today
    #[arg(short, long, conflicts_with = "start_date", value_parser = parse_days)]
    pub days: Option<u64>,
    /// Set the output format
    #[arg(short, long)]
    pub format: Option<Format>,
    /// Include the project column
    #[arg(long, overrides_with = "no_project")]
    pub project: bool,
    /// Omit the project column (CSV or TSV)
    #[arg(long)]
    pub no_project: bool,
    /// Include the date header row
    #[arg(long, overrides_with = "no_date")]
    pub date: bool,
    /// Omit the date header row (CSV or TSV)
    #[arg(long)]
    pub no_date: bool,
    /// Also copy the output to the clipboard
    #[arg(long, overrides_with = "no_clipboard")]
    pub clipboard: bool,
    /// Disable clipboard copying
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

fn parse_days(value: &str) -> Result<u64, &'static str> {
    value
        .parse::<u64>()
        .ok()
        .filter(|n| !value.starts_with('+') && (1..=9_007_199_254_740_991).contains(n))
        .ok_or("days must be a positive safe integer")
}

fn parse_day(value: &str) -> Result<i8, &'static str> {
    value
        .parse::<i8>()
        .ok()
        .filter(|n| !value.starts_with('+') && (1..=31).contains(n))
        .ok_or("day must be an integer from 1 to 31")
}
