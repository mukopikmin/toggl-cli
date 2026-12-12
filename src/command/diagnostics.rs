//! Translate clap failures into the messages printed by existing toggl installations.
use clap::{
    CommandFactory,
    error::{ContextKind, ErrorKind},
};

use super::{
    options::{Cli, find_option, option_names},
    usage,
};

pub(super) const SHELL_USAGE: &str = "completion requires exactly one shell: bash, zsh, or fish";

pub(super) fn parse_error(args: &[String], error: clap::Error) -> anyhow::Error {
    let root = Cli::command();
    let name = &args[0];
    let Some(mut command) = root.find_subcommand(name) else {
        return usage(format!("unknown command: {name}"));
    };
    let mut path = name.clone();
    if command.has_subcommands() {
        let Some(verb) = args.get(1) else {
            let mut names = command
                .get_subcommands()
                .map(|sub| sub.get_name().to_owned())
                .collect::<Vec<_>>();
            if names.len() > 1
                && let Some(last) = names.last_mut()
            {
                last.insert_str(0, "or ");
            }
            return usage(format!(
                "{name} requires a subcommand: {}",
                names.join(", ")
            ));
        };
        let Some(sub) = command.find_subcommand(verb) else {
            return usage(format!("unknown {name} subcommand: {verb}"));
        };
        path = format!("{name} {verb}");
        command = sub;
    }
    if command.get_arguments().next().is_none() {
        return usage(format!("{path} does not accept arguments"));
    }
    if name == "completion" {
        return if let [_, shell] = args {
            usage(format!(
                "unsupported completion shell: {shell} (expected bash, zsh, or fish)"
            ))
        } else {
            usage(SHELL_USAGE)
        };
    }

    let invalid = error
        .get(ContextKind::InvalidArg)
        .map(ToString::to_string)
        .unwrap_or_default();
    let key = invalid.split_whitespace().next().unwrap_or_default();
    let month = args
        .iter()
        .any(|a| a == "--month" || a.starts_with("--month="));
    match error.kind() {
        ErrorKind::ArgumentConflict if month => {
            usage("summary accepts only one of start and end date, --days, or --month")
        }
        ErrorKind::ArgumentConflict => {
            usage("summary accepts either start and end date or --days, not both")
        }
        ErrorKind::TooManyValues => usage(format!("Option '{key}' does not take an argument")),
        ErrorKind::ValueValidation => usage("days must be a positive integer"),
        ErrorKind::InvalidValue | ErrorKind::UnknownArgument if key.starts_with('-') => {
            option_error(&root, command, args, key)
        }
        _ if name == "template" => usage(format!("{path} requires a name")),
        _ => usage(format!("{path} does not accept positional arguments")),
    }
}

// clap reports the canonical option name. Preserve the spelling the caller
// used and the hint for a value starting with a dash.
fn option_error(
    root: &clap::Command,
    command: &clap::Command,
    args: &[String],
    key: &str,
) -> anyhow::Error {
    let names = option_names(command);
    for (index, word) in args.iter().enumerate().take_while(|(_, w)| *w != "--") {
        if names
            .iter()
            .any(|(k, arg)| k == word && arg.get_action().takes_values())
        {
            match args.get(index + 1) {
                None => return usage(format!("option {word} requires a value")),
                Some(value) if value.starts_with('-') && value.len() > 1 => {
                    return usage(format!(
                        "option {word} requires a value; use a long option with = for values starting with a dash"
                    ));
                }
                _ => {}
            }
        }
    }
    // For a known option on the wrong subcommand, omit its attached value.
    if find_option(root, key).is_some() {
        return usage(format!("unknown option: {key}"));
    }
    let original = args
        .iter()
        .find(|arg| arg.starts_with(key))
        .map_or(key, String::as_str);
    usage(format!("unknown option: {original}"))
}
