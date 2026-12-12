use anyhow::Result;
use clap::{Arg, CommandFactory};

use super::App;
use super::lists::{CLIENT_FIELDS, PROJECT_FIELDS};
use super::options::{Cli, Shell};
use super::reports::entry_field_names;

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
            return command
                .get_subcommands()
                .map(|c| c.get_name().to_owned())
                .chain(option_names(command).into_iter().map(|(key, _)| key))
                .filter(|name| name.starts_with(current))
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
            let has_equals = current[key.len()..].starts_with('=');
            let prefix = &current[..key.len() + usize::from(has_equals)];
            return values(resource, arg, prefix, current);
        }
    }
    if !current.starts_with('-')
        && rest.is_empty()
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

fn option_names(command: &clap::Command) -> Vec<(String, &Arg)> {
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

fn matches_option(word: &str, key: &str) -> bool {
    word.strip_prefix(key).is_some_and(|suffix| {
        suffix.is_empty() || !key.starts_with("--") || suffix.starts_with('=')
    })
}

fn values(resource: &str, arg: &Arg, prefix: &str, current: &str) -> Vec<String> {
    let possible = arg.get_possible_values();
    let fields = arg.get_id() == "fields";
    let values: Vec<_> = if fields {
        match resource {
            "client" => CLIENT_FIELDS.iter().map(|f| f.0).collect(),
            "project" => PROJECT_FIELDS.iter().map(|f| f.0).collect(),
            "time-entry" => entry_field_names().collect(),
            _ => vec![],
        }
    } else {
        possible.iter().map(|value| value.get_name()).collect()
    };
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
