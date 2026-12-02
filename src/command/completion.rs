use anyhow::Result;

use super::lists::{CLIENT_FIELDS, PROJECT_FIELDS};
use super::reports::entry_field_names;
use super::{App, usage};

impl App<'_> {
    pub(super) fn completion(&mut self, args: &[String]) -> Result<()> {
        let [shell] = args else {
            return Err(usage(
                "completion requires exactly one shell: bash, zsh, or fish",
            ));
        };
        let script = match shell.as_str() {
            "bash" => include_str!("completions/bash"),
            "zsh" => include_str!("completions/zsh"),
            "fish" => include_str!("completions/fish"),
            _ => {
                return Err(usage(format!(
                    "unsupported completion shell: {shell} (expected bash, zsh, or fish)"
                )));
            }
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
    let (current, words) = words
        .split_last()
        .map_or(("", &[][..]), |(current, words)| (current.as_str(), words));
    let filter = |values: &[&str], prefix: &str| {
        values
            .iter()
            .map(|value| format!("{prefix}{value}"))
            .filter(|candidate| candidate.starts_with(current))
            .collect::<Vec<_>>()
    };
    let Some((command, mut args)) = words.split_first() else {
        return filter(
            &[
                "summary",
                "time-entry",
                "client",
                "project",
                "config",
                "init",
                "update",
                "completion",
                "--help",
                "-h",
                "--version",
            ],
            "",
        );
    };
    let command = command.as_str();
    match command {
        "project" | "client" | "time-entry" => {
            let verbs: &[&str] = if command == "project" {
                &["list", "reorder", "sync"]
            } else {
                &["list"]
            };
            match args.split_first() {
                None => return filter(verbs, ""),
                Some((verb, rest)) if verb == "list" => args = rest,
                _ => return Vec::new(),
            }
        }
        "completion" if args.is_empty() => return filter(&["bash", "zsh", "fish"], ""),
        "summary" | "config" | "update" => {}
        _ => return Vec::new(),
    }

    let mut options = vec!["-f", "--format", "--watch"];
    if command == "summary" {
        options.extend([
            "-d",
            "--days",
            "--month",
            "--no-project",
            "--no-date",
            "--clipboard",
        ]);
    }
    let fields = match command {
        "client" => CLIENT_FIELDS
            .iter()
            .map(|field| field.0)
            .collect::<Vec<_>>(),
        "project" => {
            options.push("--include-hidden");
            PROJECT_FIELDS.iter().map(|field| field.0).collect()
        }
        "time-entry" => entry_field_names().collect(),
        _ => Vec::new(),
    };
    if !fields.is_empty() {
        options.push("--fields");
    }
    if command == "update" {
        options = vec!["--channel"];
    }
    let values = |option| -> &[&str] {
        match option {
            "-f" | "--format" => &["csv", "tsv", "json", "table"],
            "--channel" => &["stable", "nightly"],
            "--fields" => &fields,
            _ => &[],
        }
    };
    let complete_value = |option, prefix| {
        if option == "--fields"
            && let Some(index) = current.rfind(',')
        {
            let selected = current[..index]
                .strip_prefix(prefix)
                .unwrap_or(&current[..index]);
            let remaining = fields
                .iter()
                .copied()
                .filter(|field| !selected.split(',').any(|known| known.trim() == *field))
                .collect::<Vec<_>>();
            return filter(&remaining, &current[..=index]);
        }
        filter(values(option), prefix)
    };

    let mut pending = None;
    for arg in args.iter().map(String::as_str) {
        if pending.take().is_some() {
            continue;
        }
        if arg == "--" {
            return Vec::new();
        }
        if arg.starts_with('-') && !options.contains(&arg) {
            if arg
                .split_once('=')
                .is_some_and(|(key, _)| options.contains(&key))
                || ["-f", "-d"]
                    .iter()
                    .any(|key| arg.starts_with(key) && options.contains(key))
            {
                continue;
            }
            return Vec::new();
        }
        if options.contains(&arg)
            && (!values(arg).is_empty() || matches!(arg, "-d" | "--days" | "--month"))
        {
            pending = Some(arg);
        }
    }
    if let Some(option) = pending {
        return complete_value(option, "");
    }
    if let Some((key, _)) = current.split_once('=')
        && options.contains(&key)
    {
        return complete_value(key, &current[..=key.len()]);
    }
    if current.starts_with("-f") && current.len() > 2 && options.contains(&"-f") {
        return filter(values("-f"), "-f");
    }
    filter(&options, "")
}
