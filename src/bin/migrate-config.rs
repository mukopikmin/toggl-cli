use std::{fs, io, process::ExitCode};

use anyhow::{Result, bail};
use toggl_cli::{config, migrate};

fn run() -> Result<()> {
    let home = config::home();
    let target = config::path(home.as_deref())?;
    config::ensure_new(&target, "; remove it first if you want to overwrite it")?;
    let text = match fs::read_to_string(home.unwrap().join(".toggl_config")) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            bail!("~/.toggl_config file not found")
        }
        result => result?,
    };
    config::create(&target, &migrate::convert(&text))?;
    println!("Wrote {}", target.display());
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("Error: {err}");
            ExitCode::FAILURE
        }
    }
}
