use anyhow::Result;
use clap::{Arg, CommandFactory, ValueEnum};

use super::lists::{CLIENT_FIELDS, PROJECT_FIELDS};
use super::options::{Cli, Shell, option_names};
use super::reports::entry_field_names;
use super::{App, Format, update::Channel};

impl App<'_> {
    pub(super) fn completion(&mut self, shell: Shell) -> Result<()> {
        let script = match shell {
            Shell::Bash => include_str!("completions/bash"),
            Shell::Zsh => include_str!("completions/zsh"),
            Shell::Fish => include_str!("completions/fish"),
        };
        self.output.write_all(script.as_bytes())?;
        Ok(())
    }

    pub(super) fn complete(&mut self, args: &[String]) -> Result<()> {
        for candidate in candidates(args) {
            self.emit(&candidate)?;
        }
        Ok(())
    }
}

fn candidates(words: &[String]) -> Vec<String> {
    let (current, mut rest) = words
        .split_last()
        .map_or(("", &[][..]), |(word, rest)| (word.as_str(), rest));
    let mut root = Cli::command();
    root.build();
    let mut command = &root;
    while command.has_subcommands() {
        let Some((name, tail)) = rest.split_first() else {
            let mut names: Vec<_> = command.get_subcommands().map(|c| c.get_name()).collect();
            if command.get_name() == root.get_name() {
                names.extend(["--help", "-h", "--version"]);
            }
            return names
                .into_iter()
                .filter(|n| n.starts_with(current))
                .map(String::from)
                .collect();
        };
        let Some(next) = command.find_subcommand(name) else {
            return vec![];
        };
        command = next;
        rest = tail;
    }

    let options = option_names(command);
    let resource = words[0].as_str();
    let mut pending = None;
    for word in rest {
        if pending.take().is_some() || !word.starts_with('-') {
            continue;
        }
        let Some((key, arg)) = options.iter().find(|(key, _)| matches_option(word, key)) else {
            return vec![];
        };
        if word == key && arg.get_action().takes_values() {
            pending = Some(*arg);
        }
    }
    if let Some(arg) = pending {
        return values(resource, arg, "", current);
    }
    for (key, arg) in &options {
        if current != key && matches_option(current, key) && arg.get_action().takes_values() {
            let prefix = &current[..key.len() + usize::from(key.starts_with("--"))];
            return values(resource, arg, prefix, current);
        }
    }
    if rest.is_empty()
        && let Some(arg) = command.get_positionals().next()
        && !arg.get_possible_values().is_empty()
    {
        return values(resource, arg, "", current);
    }
    options
        .into_iter()
        .map(|(key, _)| key)
        .filter(|key| key.starts_with(current))
        .collect()
}

fn matches_option(word: &str, key: &str) -> bool {
    word.strip_prefix(key).is_some_and(|suffix| {
        suffix.is_empty() || !key.starts_with("--") || suffix.starts_with('=')
    })
}

fn values(resource: &str, arg: &Arg, prefix: &str, current: &str) -> Vec<String> {
    let possible = arg.get_possible_values();
    let values: Vec<_> = match arg.get_id().as_str() {
        "format" => Format::value_variants().iter().map(|f| f.name()).collect(),
        "channel" => Channel::value_variants().iter().map(|c| c.name()).collect(),
        "fields" => match resource {
            "client" => CLIENT_FIELDS.iter().map(|f| f.0).collect(),
            "project" => PROJECT_FIELDS.iter().map(|f| f.0).collect(),
            "time-entry" => entry_field_names().collect(),
            _ => vec![],
        },
        _ => possible.iter().map(|value| value.get_name()).collect(),
    };
    let fields = arg.get_id() == "fields";
    let prefix = if fields {
        current
            .rfind(',')
            .map_or(prefix, |index| &current[..=index])
    } else {
        prefix
    };
    let selected = prefix.trim_start_matches("--fields=");
    values
        .into_iter()
        .filter(|field| !fields || !selected.split(',').any(|known| known.trim() == *field))
        .map(|field| format!("{prefix}{field}"))
        .filter(|candidate| candidate.starts_with(current))
        .collect()
}
