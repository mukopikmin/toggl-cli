use std::io::{self, IsTerminal};
use std::process::ExitCode;

use jiff::ZonedDateTime;
use toggl_cli::{VERSION, command, config, toggl::HttpClient};

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let (stdin, stdout) = (io::stdin(), io::stdout());
    let mut app = command::App {
        client: &HttpClient::default(),
        input: &mut stdin.lock(),
        output: &mut stdout.lock(),
        home: config::home(),
        now: ZonedDateTime::now(),
        version: VERSION,
        interactive_input: stdin.is_terminal(),
        interactive_output: stdout.is_terminal(),
    };
    match app.run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            if let Some(error) = err.downcast_ref::<command::UsageError>() {
                let _ = error.print();
                return ExitCode::FAILURE;
            }
            eprintln!("Error: {err}");
            if err.is::<config::MissingFile>() {
                eprintln!(
                    "Please create ~/.config/toggl-cli/config.toml with the following format:\nworkspace = \"your_workspace_id\"\ntoken = \"your_api_token\""
                );
            }
            ExitCode::FAILURE
        }
    }
}
