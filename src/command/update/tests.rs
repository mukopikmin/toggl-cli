use super::*;

#[path = "../../../tests/common/mod.rs"]
mod common;

#[test]
fn versions_and_archive_names_are_compatible() {
    assert_eq!(release_target("macos", "aarch64").unwrap(), "darwin-arm64");
    assert_eq!(release_target("linux", "x86_64").unwrap(), "linux-x64");
    assert_eq!(release_target("linux", "aarch64").unwrap(), "linux-arm64");
    assert_eq!(release_target("windows", "x86_64").unwrap(), "windows-x64");
    assert!(release_target("linux", "arm").is_err());
    assert_eq!(
        Channel::Nightly.archive("nightly-20260824-c1648a3", "windows-x64"),
        "toggl-cli-nightly-windows-x64.zip"
    );
    assert_eq!(
        Channel::Stable.archive("1.2.3", "darwin-arm64"),
        "toggl-cli-v1.2.3-darwin-arm64.tar.gz"
    );
    for (channel, current, target, newer) in [
        (Channel::Stable, "1.2.3", "1.2.4", true),
        (Channel::Stable, "2.0.0", "1.9.9", false),
        (Channel::Stable, "1.2.3", "1.2.3", false),
        (Channel::Stable, "1.2.3-pre", "1.2.3", true),
        (
            Channel::Nightly,
            "nightly-20260823-aaaaaaa",
            "nightly-20260824-bbbbbbb",
            true,
        ),
        (
            Channel::Nightly,
            "nightly-20260825-aaaaaaa",
            "nightly-20260824-bbbbbbb",
            false,
        ),
    ] {
        assert_eq!(
            channel.is_newer(current, target),
            newer,
            "{current} {target}"
        );
    }
}

#[test]
fn desired_version_reads_stable_and_nightly_metadata() {
    let (endpoint, task) = common::serve(3, |request, socket| {
        assert!(
            request
                .to_lowercase()
                .contains("user-agent: toggl-cli-update")
        );
        let response = match request.lines().next().unwrap() {
            "GET /releases/latest HTTP/1.1" => r#"{"tag_name":"v1.2.3"}"#,
            "GET /git/ref/tags/nightly HTTP/1.1" => {
                r#"{"object":{"sha":"c1648a3b01234567890123456789012345678901"}}"#
            }
            "GET /commits/c1648a3b01234567890123456789012345678901 HTTP/1.1" => {
                r#"{"commit":{"committer":{"date":"2026-08-25T08:54:00+09:00"}}}"#
            }
            target => panic!("unexpected URL: {target}"),
        };
        common::respond(socket, "200 OK", response.as_bytes());
    });
    let source = ReleaseSource {
        api: &endpoint,
        agent: ureq::Agent::config_builder().proxy(None).build().into(),
    };
    assert_eq!(
        Channel::Stable.desired_version(&source).unwrap(),
        ("1.2.3".into(), "v1.2.3".into())
    );
    assert_eq!(
        Channel::Nightly.desired_version(&source).unwrap(),
        ("nightly-20260824-c1648a3".into(), "nightly".into())
    );
    task.join().unwrap();
}

fn tar_archive(binary: &[u8], path: &str) -> Vec<u8> {
    let gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    let mut tar = tar::Builder::new(gzip);
    let mut header = tar::Header::new_gnu();
    header.set_size(binary.len() as u64);
    header.set_mode(0o755);
    tar.append_data(&mut header, path, binary).unwrap();
    tar.into_inner().unwrap().finish().unwrap()
}

#[test]
fn checksum_and_archive_format_validation() {
    let checksum = b"BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD\n";
    verify_checksum(b"abc", checksum).unwrap();
    assert!(verify_checksum(b"abc", b"bad").is_err());
    assert!(verify_checksum(b"other", checksum).is_err());

    let name = Channel::Stable.archive("1.0.0", "linux-x64");
    let data = tar_archive(b"binary", "toggl-cli-v1.0.0-linux-x64/toggl");
    assert_eq!(
        extract_binary(&data, &name, "linux-x64").unwrap(),
        b"binary"
    );
    assert!(extract_binary(&data, "wrong.tar.gz", "linux-x64").is_err());
    let name = Channel::Nightly.archive("nightly", "windows-x64");
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    zip.start_file("toggl-cli-nightly-windows-x64/toggl.exe", options)
        .unwrap();
    zip.write_all(b"binary").unwrap();
    let data = zip.finish().unwrap().into_inner();
    assert_eq!(
        extract_binary(&data, &name, "windows-x64").unwrap(),
        b"binary"
    );
}

#[cfg(unix)]
#[test]
fn install_replaces_existing_binary_only_after_checksum_and_version_verification() {
    let directory = tempfile::tempdir().unwrap();
    let executable = directory.path().join("toggl");
    let source_binary = b"#!/bin/sh\necho 1.0.0\n";
    let name = Channel::Stable.archive("1.0.0", "linux-x64");
    let data = tar_archive(source_binary, "toggl-cli-v1.0.0-linux-x64/toggl");
    let checksum = format!("{}\n", sha256_hex(&data));
    let (endpoint, task) = common::serve(4, move |request, socket| {
        let body = if request.lines().next().unwrap().contains(".sha256") {
            checksum.as_bytes()
        } else {
            &data
        };
        common::respond(socket, "200 OK", body);
    });
    let source = ReleaseSource {
        api: &endpoint,
        agent: ureq::Agent::config_builder().proxy(None).build().into(),
    };
    let url = format!("{endpoint}/{name}");
    std::fs::write(&executable, b"previous").unwrap();
    assert!(install(&source, &url, &name, "linux-x64", "2.0.0", &executable).is_err());
    assert_eq!(std::fs::read(&executable).unwrap(), b"previous");
    install(&source, &url, &name, "linux-x64", "1.0.0", &executable).unwrap();
    assert_eq!(std::fs::read(&executable).unwrap(), source_binary);
    assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 1);
    task.join().unwrap();
}

#[test]
fn windows_handoff_quotes_paths_and_cleans_up_after_exit() {
    let script = windows_update_script(
        10,
        Path::new(r"C:\foo's\待機.exe"),
        Path::new(r"C:\toggl's\toggl.exe"),
    );
    assert!(script.contains(r"Wait-Process -Id 10"));
    assert!(script.contains(
        r"Move-Item -LiteralPath 'C:\foo''s\待機.exe' -Destination 'C:\toggl''s\toggl.exe' -Force"
    ));
    assert!(script.contains(r"Remove-Item -LiteralPath 'C:\foo''s\待機.exe'"));
    assert!(script.contains("Remove-Item -LiteralPath $PSCommandPath"));
}
