use std::collections::HashMap;

use super::*;

const RELEASES: &str = "gh api --paginate repos/owner/repo/releases?per_page=100 --jq .[] | {tagName: .tag_name, isDraft: .draft, isPrerelease: .prerelease}";
const TAGS: &str = "git ls-remote --tags origin refs/tags/v*";
const CI: &str = "gh run list --repo owner/repo --workflow test.yml --branch main --event push --commit head --limit 1 --json databaseId,workflowName,headBranch,event,status,conclusion,headSha,url";
const SUCCESS: &str = r#"[{"databaseId":1,"workflowName":"Test","headBranch":"main","event":"push","status":"completed","conclusion":"success","headSha":"head","url":"https://github.com/owner/repo/actions/runs/1"}]"#;

fn fixture() -> HashMap<String, String> {
    let mut commands = [
        ("git rev-parse HEAD", "head"),
        (TAGS, "previous\trefs/tags/v1.0.0\ntag-object\trefs/tags/v1.1.0"),
        ("gh repo view --json nameWithOwner --jq .nameWithOwner", "owner/repo"),
        (RELEASES, "{\"tagName\":\"nightly\",\"isPrerelease\":true}\n{\"tagName\":\"v1.0.0\"}"),
        ("git fetch --no-tags origin main", ""),
        ("git rev-parse --verify origin/main", "head"),
        ("git rev-parse --verify refs/tags/v1.1.0", "tag-object"),
        ("git rev-parse --verify refs/tags/v1.1.0^{commit}", "head"),
        ("git rev-parse --verify refs/tags/v1.0.0^{commit}", "previous"),
        ("git ls-remote --exit-code --tags origin refs/tags/v1.1.0", "tag-object\trefs/tags/v1.1.0"),
        ("git merge-base --is-ancestor previous head", ""),
        (CI, SUCCESS),
        ("gh api --method POST repos/owner/repo/releases/generate-notes -f tag_name=v1.1.0 -f target_commitish=head -f previous_tag_name=v1.0.0", r#"{"name":"Release 1.1.0","body":"Changes since v1.0.0"}"#),
    ].into_iter().map(|(command, output)| (command.into(), output.into())).collect::<HashMap<_, _>>();
    commands.insert(
        format!("git for-each-ref {BASELINE_FORMAT} refs/tags/v1.1.0"),
        "tag\nv1.0.0".into(),
    );
    commands
}

fn fake(commands: &HashMap<String, String>) -> impl Fn(&str, &[&str]) -> Result<String> + '_ {
    |program, args| {
        let key = format!("{program} {}", args.join(" "));
        commands
            .get(&key)
            .cloned()
            .ok_or_else(|| anyhow!("unavailable command: {key}"))
    }
}

#[test]
fn annotated_tag_and_version_validation() {
    for invalid in [
        "",
        "commit\nv1.0.0",
        "tag",
        "tag\nv1.0.0\nv1.0.0",
        "tag\nv1.0.0\nv2.0.0",
        "tag\nv01.0.0",
        "tag\nnightly",
        "tag\nv1.0.0-nightly",
    ] {
        assert!(approved_baseline(invalid).is_err(), "{invalid}");
    }
    assert_eq!(
        approved_baseline("tag\nrelease-notes-baseline\n").unwrap(),
        BASELINE_TAG
    );
    assert!(newer_version("10.0.0", "v2.7.9"));
    assert!(!newer_version("2.19.0", "v2.100.0"));
    assert!(!newer_version("1.1.0", "v1.1.0"));
    let repository = tempfile::tempdir().unwrap();
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .args(args)
            .current_dir(repository.path())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", repository.path().join("no-config"))
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    };
    git(&["init"]);
    git(&[
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.test",
        "commit",
        "--allow-empty",
        "-m",
        "Initial",
    ]);
    git(&[
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.test",
        "tag",
        "-a",
        "v1.1.0",
        "-m",
        "Release",
        "-m",
        "Previous-Stable-Tag: v1.0.0",
    ]);
    assert_eq!(
        approved_baseline(&git(&["for-each-ref", BASELINE_FORMAT, "refs/tags/v1.1.0"])).unwrap(),
        "v1.0.0"
    );
}

#[test]
fn inspect_reports_checks_and_requires_exact_test_run() {
    let mut commands = fixture();
    let result = inspect_release("1.1.0", &fake(&commands)).unwrap();
    assert!(result.ok);
    assert_eq!(result.tag_object, "tag-object");
    assert_eq!(result.context.previous_stable_tag, "v1.0.0");
    assert_eq!(result.checks.len(), 6);
    let successful: serde_json::Value = serde_json::from_str(SUCCESS).unwrap();
    for field in [
        "databaseId",
        "workflowName",
        "headBranch",
        "event",
        "status",
        "conclusion",
        "headSha",
        "url",
    ] {
        let mut response = successful.clone();
        response[0][field] = if field == "databaseId" {
            0.into()
        } else {
            "".into()
        };
        commands.insert(CI.into(), response.to_string());
        let result = inspect_release("1.1.0", &fake(&commands)).unwrap();
        assert!(
            !result.ok
                && !result
                    .checks
                    .iter()
                    .find(|check| check.name == "ci")
                    .unwrap()
                    .ok,
            "{field}"
        );
    }
    commands.insert(CI.into(), SUCCESS.into());
    commands.insert(
        "git ls-remote --exit-code --tags origin refs/tags/v1.1.0".into(),
        "moved\trefs/tags/v1.1.0".into(),
    );
    assert!(!inspect_release("1.1.0", &fake(&commands)).unwrap().ok);
    commands.remove("git rev-parse --verify origin/main");
    assert!(inspect_release("1.1.0", &fake(&commands)).is_err());
}

#[test]
fn missing_releases_or_changed_baseline_fail_closed() {
    for (releases, tags, approved, message) in [
        (
            "",
            "previous\trefs/tags/v1.0.0",
            BASELINE_TAG,
            "stable tags exist",
        ),
        ("", "", "v1.0.0", "differs from the approved"),
        (
            r#"{"tagName":"v0.9.0"}"#,
            "",
            "v1.0.0",
            "differs from the approved",
        ),
    ] {
        let mut commands = fixture();
        commands.insert(RELEASES.into(), releases.into());
        commands.insert(TAGS.into(), tags.into());
        commands.insert(
            format!("git for-each-ref {BASELINE_FORMAT} refs/tags/v1.1.0"),
            format!("tag\n{approved}"),
        );
        for command in ["check", "notes"] {
            let args = [command, "--version", "1.1.0"].map(str::to_owned);
            let error = if command == "notes" {
                generate_notes("1.1.0", &fake(&commands)).err().unwrap()
            } else {
                execute_cli(&args, &fake(&commands), Vec::new()).unwrap_err()
            }
            .to_string();
            assert!(
                error.contains(message)
                    && error.contains("\"releases\"")
                    && error.contains("\"approvedPreviousStableTag\""),
                "{error}"
            );
        }
    }
}

#[test]
fn first_release_requires_root_commit_and_absent_release() {
    let mut commands = fixture();
    commands.insert(RELEASES.into(), String::new());
    commands.insert(TAGS.into(), String::new());
    commands.insert(
        format!("git for-each-ref {BASELINE_FORMAT} refs/tags/v1.1.0"),
        format!("tag\n{BASELINE_TAG}"),
    );
    commands.insert(
        format!("git rev-parse --verify refs/tags/{BASELINE_TAG}^{{commit}}"),
        "previous".into(),
    );
    commands.insert(
        "git rev-list --max-parents=0 HEAD".into(),
        "previous".into(),
    );
    assert!(inspect_release("1.1.0", &fake(&commands)).unwrap().ok);
    commands.insert(
        "git rev-list --max-parents=0 HEAD".into(),
        "different".into(),
    );
    assert!(!inspect_release("1.1.0", &fake(&commands)).unwrap().ok);
    commands.insert(
        "git rev-list --max-parents=0 HEAD".into(),
        "previous".into(),
    );
    commands.insert(
        RELEASES.into(),
        r#"{"tagName":"v1.1.0","isDraft":true}"#.into(),
    );
    let result = inspect_release("1.1.0", &fake(&commands)).unwrap();
    assert!(
        !result.ok
            && !result
                .checks
                .iter()
                .find(|check| check.name == "releaseAbsent")
                .unwrap()
                .ok
    );
}

#[test]
fn notes_use_approved_baseline_and_write_identical_json() {
    let commands = fixture();
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("notes.json");
    let args = [
        "notes",
        "--version=1.1.0",
        "--output",
        path.to_str().unwrap(),
    ]
    .map(str::to_owned);
    let mut output = Vec::new();
    execute_cli(&args, &fake(&commands), &mut output).unwrap();
    assert_eq!(output, fs::read(path).unwrap());
    let output: serde_json::Value = serde_json::from_slice(&output).unwrap();
    assert_eq!(output["headSha"], "head");
    assert_eq!(output["previousStableTag"], "v1.0.0");
    assert_eq!(output["title"], "Release 1.1.0");
    assert_eq!(output["body"], "Changes since v1.0.0");
}
