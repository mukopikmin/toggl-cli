//! Validate a tagged stable release and generate its notes.

use std::cmp::Ordering;
use std::fs;
use std::io::{self, Write};
use std::process::{Command, ExitCode};
use std::sync::LazyLock;

use anyhow::{Context, Result, anyhow, bail};
use regex::Regex;
use serde::{Deserialize, Serialize};

const BASELINE_TAG: &str = "release-notes-baseline";
const BASELINE_FORMAT: &str =
    "--format=%(objecttype)%0a%(contents:trailers:key=Previous-Stable-Tag,valueonly)";
static STABLE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$").unwrap());

type Runner<'a> = dyn Fn(&str, &[&str]) -> Result<String> + 'a;

fn run(program: &str, args: &[&str]) -> Result<String> {
    let output = Command::new(program)
        .args(args)
        .output()
        .with_context(|| format!("{program} {args:?}"))?;
    if !output.status.success() {
        bail!(
            "{program} {args:?}: {}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
struct Release {
    tag_name: String,
    is_draft: bool,
    is_prerelease: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ReleaseContext {
    head_sha: String,
    previous_stable_tag: String,
    approved_previous_stable_tag: String,
    baseline_selection: &'static str,
    releases: Vec<Release>,
    stable_tags: Vec<String>,
    #[serde(skip)]
    repository: String,
}

fn stable_tag(tag: &str) -> bool {
    tag.strip_prefix('v')
        .is_some_and(|version| STABLE.is_match(version))
}

fn approved_baseline(tag_info: &str) -> Result<&str> {
    if let ["tag", tag] = tag_info.trim().split('\n').collect::<Vec<_>>().as_slice()
        && (*tag == BASELINE_TAG || stable_tag(tag))
    {
        return Ok(tag);
    }
    bail!(
        "release requires an annotated tag with exactly one Previous-Stable-Tag trailer containing a stable tag or release-notes-baseline"
    );
}

fn newer_version(version: &str, previous_tag: &str) -> bool {
    if previous_tag == BASELINE_TAG {
        return true;
    }
    let parts = version
        .split('.')
        .zip(previous_tag.trim_start_matches('v').split('.'));
    for (next, previous) in parts {
        match (next.len(), next).cmp(&(previous.len(), previous)) {
            Ordering::Greater => return true,
            Ordering::Less => return false,
            Ordering::Equal => {}
        }
    }
    false
}

fn remote_refs(output: &str) -> impl Iterator<Item = (&str, &str)> {
    output.lines().filter_map(|line| {
        let mut fields = line.split_whitespace();
        let (sha, reference) = (fields.next()?, fields.next()?);
        fields.next().is_none().then_some((sha, reference))
    })
}

fn release_context(version: &str, execute: &Runner<'_>) -> Result<ReleaseContext> {
    let tag = format!("v{version}");
    let head_sha = execute("git", &["rev-parse", "HEAD"])?;
    let repository = execute(
        "gh",
        &[
            "repo",
            "view",
            "--json",
            "nameWithOwner",
            "--jq",
            ".nameWithOwner",
        ],
    )?;
    let tag_info = execute(
        "git",
        &["for-each-ref", BASELINE_FORMAT, &format!("refs/tags/{tag}")],
    )?;
    let approved_previous_stable_tag = approved_baseline(&tag_info)?.to_owned();

    // A failed API lookup must never be mistaken for the first stable release.
    let output = execute(
        "gh",
        &[
            "api",
            "--paginate",
            &format!("repos/{repository}/releases?per_page=100"),
            "--jq",
            ".[] | {tagName: .tag_name, isDraft: .draft, isPrerelease: .prerelease}",
        ],
    )?;
    let releases: Vec<Release> = serde_json::Deserializer::from_str(&output)
        .into_iter()
        .collect::<serde_json::Result<_>>()
        .context("decode releases")?;
    let previous_stable_tag = releases
        .iter()
        .find(|release| {
            !release.is_draft && !release.is_prerelease && stable_tag(&release.tag_name)
        })
        .map_or(BASELINE_TAG, |release| release.tag_name.as_str())
        .to_owned();

    let remote_tags = execute("git", &["ls-remote", "--tags", "origin", "refs/tags/v*"])?;
    let stable_tags = remote_refs(&remote_tags)
        .filter_map(|(_, reference)| reference.strip_prefix("refs/tags/"))
        .filter(|name| *name != tag && stable_tag(name))
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let first_release = previous_stable_tag == BASELINE_TAG;
    let context = ReleaseContext {
        head_sha,
        previous_stable_tag,
        approved_previous_stable_tag,
        baseline_selection: if first_release {
            "no stable release returned by GitHub"
        } else {
            "first stable release in GitHub API order"
        },
        releases,
        stable_tags,
        repository,
    };
    if first_release && !context.stable_tags.is_empty() {
        bail!(
            "cannot infer a first release: stable tags exist but no stable releases were returned: {}",
            serde_json::to_string(&context)?
        );
    }
    if context.approved_previous_stable_tag != context.previous_stable_tag {
        bail!(
            "notes baseline differs from the approved tag trailer: {}",
            serde_json::to_string(&context)?
        );
    }
    Ok(context)
}

#[derive(Serialize)]
struct Check {
    name: &'static str,
    ok: bool,
    actual: String,
    expected: String,
}

impl Check {
    fn new(
        name: &'static str,
        ok: bool,
        actual: impl Into<String>,
        expected: impl Into<String>,
    ) -> Self {
        Self {
            name,
            ok,
            actual: actual.into(),
            expected: expected.into(),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Inspection {
    #[serde(flatten)]
    context: ReleaseContext,
    ok: bool,
    version: String,
    tag: String,
    tag_object: String,
    checks: Vec<Check>,
    ci_runs: Vec<CiRun>,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
struct CiRun {
    database_id: i64,
    workflow_name: String,
    head_branch: String,
    event: String,
    status: String,
    conclusion: String,
    head_sha: String,
    url: String,
}

impl CiRun {
    fn matches(&self, sha: &str) -> bool {
        self.database_id > 0
            && self.workflow_name == "Test"
            && self.head_branch == "main"
            && self.event == "push"
            && self.status == "completed"
            && self.conclusion == "success"
            && self.head_sha == sha
    }
}

fn inspect_release(version: &str, execute: &Runner<'_>) -> Result<Inspection> {
    let context = release_context(version, execute)?;
    execute("git", &["fetch", "--no-tags", "origin", "main"])?;
    let tag = format!("v{version}");
    let tag_ref = format!("refs/tags/{tag}");
    let sha = &context.head_sha;
    let previous_tag = &context.previous_stable_tag;
    let resolve = |reference: &str| execute("git", &["rev-parse", "--verify", reference]);
    let main_sha = resolve("origin/main")?;
    let tag_object = resolve(&tag_ref)?;
    let tag_commit = resolve(&format!("{tag_ref}^{{commit}}"))?;
    let previous_commit = resolve(&format!("refs/tags/{previous_tag}^{{commit}}"))?;
    let remote_tag = execute(
        "git",
        &["ls-remote", "--exit-code", "--tags", "origin", &tag_ref],
    )?;
    let remote_object = remote_refs(&remote_tag)
        .find_map(|(object, reference)| (reference == tag_ref).then_some(object))
        .unwrap_or("");
    let is_ancestor = execute(
        "git",
        &["merge-base", "--is-ancestor", &previous_commit, sha],
    )
    .is_ok();
    let mut baseline_ok = is_ancestor && previous_commit != *sha;
    if previous_tag == BASELINE_TAG {
        let root = execute("git", &["rev-list", "--max-parents=0", "HEAD"])?;
        baseline_ok &= root == previous_commit;
    }
    let ci_output = execute(
        "gh",
        &[
            "run",
            "list",
            "--repo",
            &context.repository,
            "--workflow",
            "test.yml",
            "--branch",
            "main",
            "--event",
            "push",
            "--commit",
            sha,
            "--limit",
            "1",
            "--json",
            "databaseId,workflowName,headBranch,event,status,conclusion,headSha,url",
        ],
    )?;
    let ci_runs: Vec<CiRun> = serde_json::from_str(&ci_output).context("decode Test runs")?;
    let ci_url = ci_runs
        .iter()
        .rfind(|run| run.matches(sha))
        .map_or("", |run| run.url.as_str());
    let absent = context
        .releases
        .iter()
        .all(|release| release.tag_name != tag);
    let checks = vec![
        Check::new("remoteMain", *sha == main_sha, sha, main_sha),
        Check::new(
            "releaseTag",
            tag_commit == *sha && remote_object == tag_object,
            format!("{tag_commit} / {tag_object} locally / {remote_object} on origin"),
            format!("unchanged {tag} at {sha}"),
        ),
        Check::new(
            "releaseAbsent",
            absent,
            format!("absent: {absent}"),
            "absent, including drafts",
        ),
        Check::new(
            "notesBaseline",
            baseline_ok,
            format!("{previous_tag} at {previous_commit}"),
            "an earlier ancestor; the root commit for the first release",
        ),
        Check::new(
            "newerVersion",
            newer_version(version, previous_tag),
            version,
            format!("newer than {previous_tag}"),
        ),
        Check::new(
            "ci",
            !ci_url.is_empty(),
            format!("selected URL: {ci_url}; returned runs: {ci_output}"),
            format!("successful completed Test push run on main for {sha}"),
        ),
    ];
    let ok = checks.iter().all(|check| check.ok);
    Ok(Inspection {
        context,
        ok,
        version: version.into(),
        tag,
        tag_object,
        checks,
        ci_runs,
    })
}

#[derive(Serialize)]
struct Notes {
    #[serde(flatten)]
    context: ReleaseContext,
    version: String,
    tag: String,
    title: String,
    body: String,
}

fn generate_notes(version: &str, execute: &Runner<'_>) -> Result<Notes> {
    let context = release_context(version, execute)?;
    let previous_tag = &context.previous_stable_tag;
    execute(
        "git",
        &[
            "rev-parse",
            "--verify",
            &format!("refs/tags/{previous_tag}^{{commit}}"),
        ],
    )?;
    let tag = format!("v{version}");
    let generated = execute(
        "gh",
        &[
            "api",
            "--method",
            "POST",
            &format!("repos/{}/releases/generate-notes", context.repository),
            "-f",
            &format!("tag_name={tag}"),
            "-f",
            &format!("target_commitish={}", context.head_sha),
            "-f",
            &format!("previous_tag_name={previous_tag}"),
        ],
    )?;
    #[derive(Deserialize)]
    struct Generated {
        #[serde(default)]
        name: String,
        #[serde(default)]
        body: String,
    }
    let Generated { name, body } =
        serde_json::from_str(&generated).context("decode release notes")?;
    if body.trim().is_empty() {
        bail!("generated release notes are empty");
    }
    let title = if name.is_empty() { tag.clone() } else { name };
    Ok(Notes {
        context,
        version: version.into(),
        tag,
        title,
        body,
    })
}

fn execute_cli(args: &[String], execute: &Runner<'_>, mut stdout: impl Write) -> Result<()> {
    let (command, args) = args
        .split_first()
        .filter(|(command, _)| matches!(command.as_str(), "check" | "notes"))
        .ok_or_else(|| anyhow!("expected command 'check' or 'notes'"))?;
    let mut version = "";
    let mut output = "";
    let mut args = args.iter().map(String::as_str);
    while let Some(arg) = args.next() {
        if arg == "--" && args.len() == 0 {
            break;
        }
        let (key, inline) = arg
            .split_once('=')
            .map_or((arg, None), |(key, value)| (key, Some(value)));
        let target = match key {
            "--version" | "-version" => &mut version,
            "--output" | "-output" => &mut output,
            _ => bail!("unexpected argument: {arg}"),
        };
        *target = inline
            .or_else(|| args.next())
            .ok_or_else(|| anyhow!("option {key} requires a value"))?;
    }
    if !STABLE.is_match(version) {
        bail!(
            "expected --version MAJOR.MINOR.PATCH without leading zeroes and no positional arguments"
        );
    }
    match command.as_str() {
        "check" => {
            let result = inspect_release(version, execute)?;
            serde_json::to_writer_pretty(&mut stdout, &result)?;
            writeln!(stdout)?;
            if !result.ok {
                bail!("release validation failed");
            }
        }
        "notes" => {
            if output.is_empty() {
                bail!("notes requires --output <path>");
            }
            let result = generate_notes(version, execute)?;
            let data = serde_json::to_string_pretty(&result)? + "\n";
            fs::write(output, &data)?;
            stdout.write_all(data.as_bytes())?;
        }
        _ => unreachable!("validated release command"),
    }
    Ok(())
}

fn main() -> ExitCode {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    match execute_cli(&args, &run, io::stdout().lock()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("{err:#}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
#[path = "release/tests.rs"]
mod tests;
