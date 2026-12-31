use std::cell::Cell;
use std::collections::BTreeMap;
use std::fs;
use std::io::{Cursor, Write};
use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::Result;
use jiff::{civil::Date, fmt::strtime, tz::TimeZone};
use toggl_cli::command::{App, UsageError};
use toggl_cli::config;
use toggl_cli::model::{Client, Project, TimeEntry};
use toggl_cli::toggl::{ClientApi, Credentials};

const NOW: &str = "2026-05-02T12:00:00Z";
const SETTINGS: &str = "workspace = \"1\"\ntoken = \"hidden-token\"\ntimezone = \"UTC\"\n";

#[derive(Default)]
struct Api {
    requested: Cell<Option<(Date, Date)>>,
    projects_requested: Cell<bool>,
    empty: bool,
}

impl ClientApi for Api {
    fn clients(&self, _: Credentials<'_>) -> Result<Vec<Client>> {
        Ok(if self.empty {
            Vec::new()
        } else {
            vec![
                Client {
                    id: 2,
                    name: "日本, \"Client\"\nSecond".into(),
                },
                Client {
                    id: 1,
                    name: "First".into(),
                },
            ]
        })
    }

    fn projects(
        &self,
        _: Credentials<'_>,
        _: &BTreeMap<i64, config::Project>,
    ) -> Result<Vec<Project>> {
        self.projects_requested.set(true);
        Ok(if self.empty {
            Vec::new()
        } else {
            vec![
                Project {
                    id: 10,
                    name: "Original".into(),
                    alias: Some("Renamed".into()),
                    display_name: "Renamed".into(),
                    active: true,
                    hidden: false,
                    display_order: Some(1.0),
                },
                Project {
                    id: 2,
                    name: "Hidden\nProject".into(),
                    alias: None,
                    display_name: "Hidden".into(),
                    active: true,
                    hidden: true,
                    display_order: None,
                },
            ]
        })
    }

    fn time_entries(&self, _: &str, _: &TimeZone, from: Date, to: Date) -> Result<Vec<TimeEntry>> {
        self.requested.set(Some((from, to)));
        Ok(if self.empty {
            Vec::new()
        } else {
            vec![
                TimeEntry {
                    id: 2,
                    project_id: Some(10),
                    start: "2026-05-01T23:30:00Z".parse().unwrap(),
                    stop: Some("2026-05-01T23:31:30Z".parse().unwrap()),
                    description: "Work, yes".into(),
                    duration_seconds: 90,
                },
                TimeEntry {
                    id: 3,
                    project_id: Some(2),
                    start: "2026-05-01T03:30:00.1000+04:00".parse().unwrap(),
                    stop: None,
                    description: "Hidden work".into(),
                    duration_seconds: 600,
                },
                TimeEntry {
                    id: 1,
                    project_id: None,
                    start: "2026-05-01T23:30:00Z".parse().unwrap(),
                    stop: None,
                    description: "Unassigned".into(),
                    duration_seconds: 60,
                },
            ]
        })
    }
}

fn invoke(home: &Path, api: &Api, now: &str, input: &str, args: &[&str]) -> (Result<()>, String) {
    let mut output = Vec::new();
    let result = App {
        client: api,
        input: &mut Cursor::new(input),
        output: &mut output,
        home: Some(home.to_owned()),
        now: if now.ends_with('Z') {
            now.parse::<jiff::Timestamp>()
                .unwrap()
                .to_zoned_datetime(jiff::tz::TimeZone::UTC)
        } else {
            strtime::parse("%Y-%m-%dT%H:%M:%S%:z", now)
                .unwrap()
                .to_zoned_datetime()
                .unwrap()
        },
        version: "1.2.3",
        interactive_input: false,
        interactive_output: false,
    }
    .run(&args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>());
    (result, String::from_utf8(output).unwrap())
}

fn setup(text: &str) -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    config::create(&config::path(Some(home.path())).unwrap(), text).unwrap();
    home
}

#[test]
fn help_errors_and_streams() {
    let home = tempfile::tempdir().unwrap();
    let command = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_toggl"))
            .env("HOME", home.path())
            .args(args)
            .output()
            .unwrap()
    };
    let help = command(&["--help"]);
    for args in [&[][..], &["--help"], &["-h"]] {
        let output = command(args);
        assert!(output.status.success());
        assert_eq!(output.stdout, help.stdout);
        assert!(output.stderr.is_empty());
    }
    let help = String::from_utf8(help.stdout).unwrap();
    assert!(help.contains("Usage: toggl <COMMAND>") && help.contains("summary"));
    assert!(!help.contains("__complete"));
    for (args, usage, included, excluded) in [
        (
            &["summary", "--help"][..],
            "toggl summary",
            "--month",
            "--force",
        ),
        (
            &["template", "add", "-h"],
            "toggl template add",
            "--force",
            "--month",
        ),
        (
            &["project", "list", "--help"],
            "toggl project list",
            "--include-hidden",
            "--days",
        ),
        (
            &["client", "list", "--help"],
            "toggl client list",
            "--fields",
            "--include-hidden",
        ),
    ] {
        let output = command(args);
        assert!(
            output.status.success() && output.stderr.is_empty(),
            "{args:?}"
        );
        let help = String::from_utf8(output.stdout).unwrap();
        assert!(help.contains(&format!("Usage: {usage} ")));
        assert!(help.contains(included) && !help.contains(excluded));
        assert!(help.contains("csv, tsv, json, table"));
    }
    let output = command(&["project", "list", "--unknown"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let message = String::from_utf8(output.stderr).unwrap();
    assert!(message.starts_with("error:") && message.contains("--unknown"));
    assert!(message.contains("Usage: toggl project list"));
    assert_eq!(message.matches("Usage:").count(), 1);
    let output = command(&["--version"]);
    assert!(output.status.success());
    assert_eq!(
        output.stdout,
        format!("{}\n", toggl_cli::VERSION).as_bytes()
    );
    let output = command(&["config"]);
    assert_eq!(output.status.code(), Some(1));
    let err = String::from_utf8(output.stderr).unwrap();
    assert!(
        err.contains("file not found") && err.contains("Please create") && !err.contains("Usage:")
    );
    let output = command(&["project"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8(output.stderr).unwrap().contains("Usage:"));
    let output = Command::new(env!("CARGO_BIN_EXE_toggl"))
        .env_remove("HOME")
        .arg("config")
        .output()
        .unwrap();
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("HOME environment variable not set")
    );
}

#[test]
fn usage_errors_precede_configuration_and_requests() {
    let home = tempfile::tempdir().unwrap();
    let api = Api::default();
    for args in [
        &["summary"][..],
        &["summary", "-d0"],
        &["summary", "--days", "+7"],
        &["summary", "--days", "9007199254740992"],
        &["summary", "--no-date=true", "-d7"],
        &["summary", "2026-02-30", "2026-03-01"],
        &["summary", "2026-5-01", "2026-05-02"],
        &["summary", "2026-05-02", "2026-05-01"],
        &["summary", "2026-05-01", "2026-05-02", "-d1"],
        &["summary", "-d1", "-ftable", "--no-project"],
        &["config", "--clipboard"],
        &["config", "-fxml"],
        &["config", "--format", "--"],
        &["client"],
        &["client", "bad"],
        &["client", "list", "extra"],
        &["client", "list", "--separator="],
        &["client", "list", "-ftable", "-s,"],
        &["time-entry"],
        &["time-entry", "list", "1", "0"],
        &["time-entry", "list", "32", "32"],
        &["time-entry", "list", "2", "1"],
        &["time-entry", "list", "+1", "2"],
        &["time-entry", "list", "1", "2", "--separator="],
        &["project", "sync", "--"],
        &["project", "reorder", "extra"],
        &["update", "--channel="],
        &["update", "--channel", "invalid"],
        &["update", "extra"],
    ] {
        let (result, output) = invoke(home.path(), &api, NOW, "", args);
        assert!(result.unwrap_err().is::<UsageError>(), "{args:?}");
        assert!(output.is_empty(), "{args:?}");
    }
    assert!(api.requested.get().is_none());
    assert!(!api.projects_requested.get());
}

#[test]
fn clients_formats_order_and_empty_results() {
    let home = setup(SETTINGS);
    let api = Api::default();
    let list = |args: &[&str], api: &Api| {
        let args = [&["client", "list"], args].concat();
        let (result, output) = invoke(home.path(), api, NOW, "", &args);
        result.unwrap();
        output
    };
    assert_eq!(
        list(&["-fcsv"], &api),
        "id,name\n2,\"日本, \"\"Client\"\"\nSecond\"\n1,First\n"
    );
    assert!(list(&["-ftsv", "--"], &api).starts_with("id\tname\n"));
    assert!(list(&["--format=table"], &api).contains("│ Second"));
    let clients: serde_json::Value = serde_json::from_str(&list(&["-fjson"], &api)).unwrap();
    assert_eq!(clients[0]["id"], 2);
    assert_eq!(clients[1]["name"], "First");
    let empty = Api {
        empty: true,
        ..Api::default()
    };
    assert_eq!(list(&["-ftsv"], &empty), "id\tname\n");
    assert_eq!(list(&["-fjson"], &empty), "[]\n");
    assert_eq!(
        fs::read_to_string(config::path(Some(home.path())).unwrap()).unwrap(),
        SETTINGS
    );
}

#[test]
fn project_list_sync_and_config_protect_existing_data() {
    let home = setup(SETTINGS);
    let api = Api::default();
    let run = |args: &[&str]| {
        let (result, output) = invoke(home.path(), &api, NOW, "", args);
        result.unwrap();
        output
    };
    assert!(run(&["project", "list"]).contains("Renamed"));
    assert!(run(&["project", "list", "-ftable"]).contains("Renamed"));
    let listed = run(&["project", "list", "-fjson"]);
    assert!(listed.contains("\"displayOrder\": 1") && !listed.contains("Hidden"));
    let empty = Api {
        empty: true,
        ..Api::default()
    };
    for (args, expected) in [
        (
            &["project", "list", "-fcsv", "--fields", "displayName"][..],
            "displayName\n",
        ),
        (&["project", "list", "-fjson"][..], "[]\n"),
        (
            &["project", "reorder"][..],
            "No visible projects to reorder\n",
        ),
    ] {
        let (result, output) = invoke(home.path(), &empty, NOW, "", args);
        result.unwrap();
        assert_eq!(output, expected);
    }
    assert!(
        invoke(home.path(), &api, NOW, "", &["project", "reorder"])
            .0
            .unwrap_err()
            .to_string()
            .contains("interactive terminal")
    );
    assert_eq!(
        run(&["project", "sync"]),
        "Added 2 project(s) to the config file\n"
    );
    let path = config::path(Some(home.path())).unwrap();
    let after = fs::read_to_string(&path).unwrap();
    assert!(after.starts_with(SETTINGS));
    assert!(after.contains("# Hidden\n# Project\n[projects.\"2\"]"));
    assert!(after.contains("[projects.\"10\"]"));
    assert_eq!(
        run(&["project", "sync"]),
        "All active projects are already configured\n"
    );
    assert_eq!(fs::read_to_string(path).unwrap(), after);
    for option in ["-fcsv", "-fjson", "-ftable"] {
        let text = run(&["config", option]);
        assert!(
            text.contains("WORKSPACE")
                && text.contains("TIMEZONE")
                && !text.contains("hidden-token")
        );
    }
}

#[test]
fn summary_formats_range_and_rounding() {
    let home = setup(&format!("{SETTINGS}[projects.2]\nhidden = true\n"));
    let api = Api::default();
    let run = |args: &[&str]| {
        let (result, output) = invoke(home.path(), &api, NOW, "", args);
        result.unwrap();
        output
    };
    assert_eq!(
        run(&["summary", "-d2", "-fjson"]),
        "{\n  \"2026-05-01\": {\n    \"10\": 1.5\n  }\n}\n"
    );
    assert!(!api.projects_requested.get());
    assert_eq!(
        run(&["summary", "2026-05-01", "2026-05-02", "-ftsv"]),
        "Project\t2026-05-01\t2026-05-02\nRenamed\t1.5\t\n"
    );
    assert_eq!(
        run(&["summary", "-d2", "--no-date", "--no-project", "-fcsv"]),
        "1.5,\n"
    );
    assert!(run(&["summary", "-d2", "-ftable"]).contains("│ Renamed"));
    assert!(run(&["summary", "-d2", "-fcsv", "--daily-total"]).contains("Total,1.5,0"));
}

#[test]
fn summary_days_cross_month_year_and_timezone_boundaries() {
    for (now, zone, days, start, end) in [
        (
            "2026-05-02T12:00:00Z",
            "UTC",
            "1",
            "2026-05-02",
            "2026-05-02",
        ),
        (
            "2026-05-10T12:00:00Z",
            "UTC",
            "7",
            "2026-05-04",
            "2026-05-10",
        ),
        (
            "2026-05-01T12:00:00Z",
            "UTC",
            "2",
            "2026-04-30",
            "2026-05-01",
        ),
        (
            "2026-05-31T23:59:59Z",
            "UTC",
            "31",
            "2026-05-01",
            "2026-05-31",
        ),
        (
            "2024-03-01T12:00:00Z",
            "UTC",
            "2",
            "2024-02-29",
            "2024-03-01",
        ),
        (
            "2026-01-01T12:00:00Z",
            "UTC",
            "2",
            "2025-12-31",
            "2026-01-01",
        ),
        (
            "2026-04-30T15:30:00Z",
            "Asia/Tokyo",
            "1",
            "2026-05-01",
            "2026-05-01",
        ),
        (
            "2026-06-01T01:00:00Z",
            "America/Los_Angeles",
            "1",
            "2026-05-31",
            "2026-05-31",
        ),
        (
            "2026-03-09T12:00:00Z",
            "America/New_York",
            "3",
            "2026-03-07",
            "2026-03-09",
        ),
    ] {
        let home = setup(&SETTINGS.replace("UTC", zone));
        let api = Api {
            empty: true,
            ..Api::default()
        };
        let (result, output) = invoke(
            home.path(),
            &api,
            now,
            "",
            &["summary", "--days", days, "-ftsv"],
        );
        result.unwrap();
        assert_eq!(
            api.requested.get(),
            Some((start.parse().unwrap(), end.parse().unwrap()))
        );
        let headers: Vec<_> = output.trim_end().split('\t').collect();
        assert_eq!(headers.len(), days.parse::<usize>().unwrap() + 1);
        assert_eq!(headers[1], start);
        assert_eq!(headers.last(), Some(&end));
    }
}

#[test]
fn time_entry_ranges_and_output() {
    let home = setup(SETTINGS);
    let api = Api::default();
    for (now, from, to, start, end) in [
        (
            "2026-05-01T12:00:00+09:00",
            "1",
            "1",
            "2026-05-01",
            "2026-05-01",
        ),
        (
            "2026-05-31T15:00:00-08:00",
            "1",
            "31",
            "2026-05-01",
            "2026-05-31",
        ),
        (
            "2024-02-01T12:00:00+09:00",
            "28",
            "29",
            "2024-02-28",
            "2024-02-29",
        ),
        (
            "2026-02-28T15:00:00-08:00",
            "1",
            "28",
            "2026-02-01",
            "2026-02-28",
        ),
    ] {
        let (result, _) = invoke(
            home.path(),
            &api,
            now,
            "",
            &["time-entry", "list", from, to],
        );
        result.unwrap();
        assert_eq!(
            api.requested.get(),
            Some((start.parse().unwrap(), end.parse().unwrap()))
        );
    }
    let run = |format| {
        let (result, output) = invoke(
            home.path(),
            &api,
            NOW,
            "",
            &["time-entry", "list", "1", "2", format],
        );
        result.unwrap();
        output
    };
    assert!(run("-fcsv").contains("1,Unassigned,,2026-05-01T23:30:00Z,,1\n2,\"Work, yes\",10,"));
    assert!(run("-ftable").contains("duration_minutes"));
    assert!(run("-fjson").contains("\"project_id\": null"));
    assert!(run("-fjson").contains("\"duration_minutes\": 1.5"));
    assert!(
        invoke(
            home.path(),
            &api,
            "2026-02-28T15:00:00-08:00",
            "",
            &["time-entry", "list", "28", "29"]
        )
        .0
        .unwrap_err()
        .is::<UsageError>()
    );
}

#[test]
fn init_rejects_eof_and_accepts_explicit_blank_timezone() {
    for (input, zone) in [
        ("workspace\n", None),
        ("workspace\ntoken\n", None),
        ("workspace\ntoken", None),
        ("\n", None),
        ("workspace\n\n", None),
        ("work#space\ntok\\en\n\n", Some("Asia/Tokyo")),
        ("workspace\ntoken\nUTC", Some("UTC")),
        ("workspace\ntoken\n  ", Some("Asia/Tokyo")),
    ] {
        let home = tempfile::tempdir().unwrap();
        let (result, output) = invoke(home.path(), &Api::default(), NOW, input, &["init"]);
        let path = config::path(Some(home.path())).unwrap();
        match zone {
            None => {
                assert!(result.is_err());
                assert!(!path.exists());
            }
            Some(zone) => {
                result.unwrap();
                assert!(output.contains("Wrote ~/.config/toggl-cli/config.toml"));
                assert_eq!(
                    config::load(Some(home.path())).unwrap().config.timezone,
                    zone
                );
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    assert_eq!(
                        fs::metadata(path).unwrap().permissions().mode() & 0o777,
                        0o600
                    );
                }
            }
        }
    }
}

#[test]
fn binaries_accept_piped_init_and_migrate_configuration() {
    let home = tempfile::tempdir().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_toggl"))
        .env("HOME", home.path())
        .arg("init")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"1\ntoken\nAsia/Tokyo\n")
        .unwrap();
    assert!(child.wait_with_output().unwrap().status.success());

    let home = tempfile::tempdir().unwrap();
    let migrate = || {
        Command::new(env!("CARGO_BIN_EXE_migrate-config"))
            .env("HOME", home.path())
            .output()
            .unwrap()
    };
    let missing = migrate();
    assert_eq!(missing.status.code(), Some(1));
    assert!(
        String::from_utf8(missing.stderr)
            .unwrap()
            .contains("~/.toggl_config file not found")
    );
    fs::write(
        home.path().join(".toggl_config"),
        "# test\nWORKSPACE = 1\nTOKEN = test=#note\nPROJECT_NAME_123=Named\n",
    )
    .unwrap();
    assert!(migrate().status.success());
    let doc = config::load(Some(home.path())).unwrap();
    assert_eq!(doc.config.token, "test=#note");
    assert_eq!(doc.config.projects[&123].display_name, "Named");
    assert_eq!(migrate().status.code(), Some(1));
}

#[test]
fn templates_and_month_selection_reuse_saved_output() {
    let home = setup(SETTINGS);
    let api = Api::default();
    let run = |args: &[&str]| invoke(home.path(), &api, NOW, "", args);
    assert!(
        run(&[
            "template",
            "add",
            "focus",
            "--days",
            "2",
            "-ftsv",
            "--no-date"
        ])
        .0
        .is_ok()
    );
    assert_eq!(run(&["template", "list"]).1, "focus\n");
    assert!(run(&["template", "show", "focus"]).1.contains("days = 2"));
    assert!(run(&["template", "add", "focus", "--days", "1"]).0.is_err());
    let (result, output) = run(&[
        "summary",
        "--template",
        "focus",
        "--month=2024/02",
        "--date",
    ]);
    result.unwrap();
    assert!(output.lines().next().unwrap().ends_with("2024-02-29"));
    assert_eq!(
        api.requested.get(),
        Some(("2024-02-01".parse().unwrap(), "2024-02-29".parse().unwrap()))
    );
    let (result, output) = run(&["summary", "--template", "focus", "--month=this"]);
    result.unwrap();
    assert!(output.starts_with("Renamed\t"));
    assert_eq!(
        api.requested.get(),
        Some(("2026-05-01".parse().unwrap(), "2026-05-31".parse().unwrap()))
    );
    assert!(run(&["template", "delete", "focus"]).0.is_ok());
    assert!(run(&["summary", "--template", "focus"]).0.is_err());
}

#[test]
fn summary_this_month_uses_the_configured_calendar_month() {
    for (zone, now, start, end, days) in [
        ("UTC", NOW, "2026-05-01", "2026-05-31", 31),
        (
            "Asia/Tokyo",
            "2026-12-31T15:00:00Z",
            "2027-01-01",
            "2027-01-31",
            31,
        ),
        (
            "America/Los_Angeles",
            "2024-03-01T01:00:00Z",
            "2024-02-01",
            "2024-02-29",
            29,
        ),
    ] {
        let home = setup(&SETTINGS.replace("UTC", zone));
        let api = Api {
            empty: true,
            ..Api::default()
        };
        let (result, output) = invoke(
            home.path(),
            &api,
            now,
            "",
            &["summary", "--month", "this", "--format", "tsv"],
        );
        result.unwrap();
        assert_eq!(
            api.requested.get(),
            Some((start.parse().unwrap(), end.parse().unwrap())),
            "{zone}"
        );
        let headers = output
            .lines()
            .next()
            .unwrap()
            .split('\t')
            .collect::<Vec<_>>();
        assert_eq!(headers.len(), days + 1, "{zone}");
        assert_eq!(headers[1], start, "{zone}");
        assert_eq!(headers[days], end, "{zone}");
    }
}

#[test]
fn field_selection_escaping_and_completion() {
    let home = setup(SETTINGS);
    let api = Api::default();
    let run = |args: &[&str]| invoke(home.path(), &api, NOW, "", args);
    let (result, output) = run(&[
        "project",
        "list",
        "--include-hidden",
        "-fcsv",
        "--fields",
        "displayName,id",
    ]);
    result.unwrap();
    assert!(output.contains("Hidden,2") && output.starts_with("displayName,id\n"));
    assert!(
        run(&["client", "list", "--fields", "id,id"])
            .0
            .unwrap_err()
            .is::<UsageError>()
    );
    assert!(
        run(&["config", "--watch"])
            .0
            .unwrap_err()
            .is::<UsageError>()
    );
    assert!(run(&["completion", "bash"]).1.contains("__complete"));
    assert_eq!(
        run(&["__complete", "client", "list", "--fields=id,"]).1,
        "--fields=id,name\n"
    );
    assert!(
        run(&["time-entry", "list", "1", "2", "-fjson"])
            .1
            .contains("2026-05-01T03:30:00.1+04:00")
    );
}

#[test]
fn completion_follows_the_command_tree() {
    let home = tempfile::tempdir().unwrap();
    let api = Api::default();
    let complete = |words: &[&str]| {
        let args = [&["__complete"][..], words].concat();
        let (result, output) = invoke(home.path(), &api, NOW, "", &args);
        result.unwrap();
        output
    };
    assert_eq!(complete(&["tem"]), "template\n");
    assert_eq!(
        complete(&["template", ""]),
        "add\nlist\nshow\ndelete\n-h\n--help\n"
    );
    assert_eq!(
        complete(&["template", "add", "focus", "--f"]),
        "--format\n--force\n"
    );
    assert_eq!(complete(&["template", "list", ""]), "-h\n--help\n");
    let summary = complete(&["summary", "--"]);
    for flag in [
        "--template",
        "--daily-total",
        "--date",
        "--project",
        "--no-clipboard",
    ] {
        assert!(summary.lines().any(|candidate| candidate == flag), "{flag}");
    }
    assert!(!summary.contains("--force"));
    assert_eq!(
        complete(&["summary", "--template", "my-report", "--dai"]),
        "--daily-total\n"
    );
    assert_eq!(complete(&["summary", "-fj"]), "-fjson\n");
    assert_eq!(complete(&["summary", "-f=j"]), "-f=json\n");
    assert_eq!(complete(&["update", "--channel=n"]), "--channel=nightly\n");
    assert_eq!(complete(&["completion", "z"]), "zsh\n");
    assert_eq!(
        complete(&["client", "list", "--fields", "name,"]),
        "name,id\n"
    );
    assert_eq!(
        complete(&["project", "list", "--fields=id,dis"]),
        "--fields=id,displayName\n--fields=id,displayOrder\n"
    );
    assert_eq!(complete(&["summary", "--", ""]), "");
}

#[test]
fn repeated_options_and_template_overrides_use_the_last_value() {
    let home = setup(SETTINGS);
    let api = Api::default();
    let run = |args: &[&str]| {
        let (result, output) = invoke(home.path(), &api, NOW, "", args);
        result.unwrap();
        output
    };
    run(&[
        "template",
        "add",
        "focus",
        "-d2",
        "--no-date",
        "--no-project",
        "-fcsv",
        "--clipboard",
    ]);
    let actual = run(&[
        "summary",
        "--template=focus",
        "--date",
        "--no-date",
        "--date",
        "--project",
        "--no-clipboard",
        "-fjson",
        "--format",
        "tsv",
        "-d2",
        "-d1",
    ]);
    assert_eq!(actual, run(&["summary", "-d1", "-ftsv"]));
}

#[test]
fn clap_reports_the_invalid_argument_and_accepts_short_assignments() {
    let home = setup(SETTINGS);
    let api = Api::default();
    let run = |args: &[&str]| invoke(home.path(), &api, NOW, "", args);
    for (args, detail) in [
        (&["project"][..], "toggl project"),
        (&["template", "missing"], "missing"),
        (&["config", "-f"], "--format"),
        (&["config", "-fxml", "--format=json"], "xml"),
        (&["summary", "--days", "-1"], "-1"),
        (&["summary", "--days", "1", "--month=202605"], "--month"),
        (&["summary", "--days", "1", "--month=this"], "--month"),
        (
            &["summary", "2026-05-01", "2026-05-02", "--month=this"],
            "--month",
        ),
        (&["summary", "--month=This"], "this"),
        (&["summary", "2026-05-01"], "END_DATE"),
        (&["summary", "--date", "-"], "END_DATE"),
        (&["time-entry", "list", "1"], "END_DAY"),
        (&["config", "--fields=id"], "--fields"),
        (&["client", "list", "--separator=:"], "--separator"),
        (&["config", "--watch=true"], "--watch"),
        (&["update", "--channel=beta"], "stable, nightly"),
    ] {
        let (result, output) = run(args);
        let error = result.unwrap_err();
        assert!(error.is::<UsageError>() && output.is_empty(), "{args:?}");
        assert!(error.to_string().contains(detail), "{args:?}: {error}");
    }
    for (short, long) in [
        (&["config", "-f=json"][..], &["config", "--format=json"][..]),
        (&["summary", "-d=7"], &["summary", "--days=7"]),
        (&["completion", "--", "bash"], &["completion", "bash"]),
    ] {
        let (result, output) = run(short);
        result.unwrap();
        let (result, expected) = run(long);
        result.unwrap();
        assert_eq!(output, expected);
    }
}
