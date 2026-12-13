use std::fmt::Write as _;
use std::io::{Cursor, Read, Write};
use std::path::Path;
use std::process::Command;
use std::sync::LazyLock;

use anyhow::{Result, anyhow, bail};
use flate2::read::GzDecoder;
use jiff::Timestamp;
use regex::Regex;
use serde::{Deserialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};

use super::{App, parse, require_empty, usage};

const REPOSITORY: &str = "https://github.com/mukopikmin/toggl-cli";
const API: &str = "https://api.github.com/repos/mukopikmin/toggl-cli";
static STABLE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^([0-9]+)\.([0-9]+)\.([0-9]+)(?:[-+][0-9A-Za-z.-]+)?$").unwrap());
static NIGHTLY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^nightly-([0-9]{8})-[0-9a-fA-F]{7,40}$").unwrap());
static COMMIT_SHA: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[0-9a-fA-F]{7,40}$").unwrap());

#[derive(Clone, Copy, PartialEq, Eq)]
enum Channel {
    Stable,
    Nightly,
}

impl Channel {
    fn name(self) -> &'static str {
        match self {
            Self::Stable => "stable",
            Self::Nightly => "nightly",
        }
    }

    fn archive(self, version: &str, target: &str) -> String {
        let extension = if target == "windows-x64" {
            "zip"
        } else {
            "tar.gz"
        };
        match self {
            Self::Stable => format!("toggl-cli-v{version}-{target}.{extension}"),
            Self::Nightly => format!("toggl-cli-nightly-{target}.{extension}"),
        }
    }

    fn is_newer(self, current: &str, target: &str) -> bool {
        if current == target {
            return false;
        }
        if self == Self::Nightly {
            if let (Some(current), Some(target)) =
                (NIGHTLY.captures(current), NIGHTLY.captures(target))
                && current[1] != target[1]
            {
                return target[1] > current[1];
            }
            return true;
        }
        let (Some(current_parts), Some(target_parts)) =
            (STABLE.captures(current), STABLE.captures(target))
        else {
            return true;
        };
        for index in 1..=3 {
            let a = current_parts[index].trim_start_matches('0');
            let b = target_parts[index].trim_start_matches('0');
            match (a.len(), a).cmp(&(b.len(), b)) {
                std::cmp::Ordering::Less => return true,
                std::cmp::Ordering::Greater => return false,
                std::cmp::Ordering::Equal => {}
            }
        }
        current.contains('-') && !target.contains('-')
    }

    fn desired_version(self, source: &ReleaseSource) -> Result<(String, String)> {
        match self {
            Self::Stable => {
                #[derive(Deserialize)]
                struct Release {
                    tag_name: String,
                }
                let Release { tag_name } = source.github("/releases/latest")?;
                let version = tag_name
                    .strip_prefix('v')
                    .filter(|version| STABLE.is_match(version))
                    .ok_or_else(|| anyhow!("GitHub returned an invalid latest release tag"))?;
                Ok((version.to_owned(), tag_name))
            }
            Self::Nightly => {
                #[derive(Deserialize)]
                struct Reference {
                    object: TaggedObject,
                }
                #[derive(Deserialize)]
                struct TaggedObject {
                    sha: String,
                }
                #[derive(Deserialize)]
                struct Revision {
                    commit: Commit,
                }
                #[derive(Deserialize)]
                struct Commit {
                    committer: Committer,
                }
                #[derive(Deserialize)]
                struct Committer {
                    date: Timestamp,
                }

                let Reference {
                    object: TaggedObject { sha },
                } = source.github("/git/ref/tags/nightly")?;
                if !COMMIT_SHA.is_match(&sha) {
                    bail!("Invalid commit SHA.");
                }
                let revision: Revision = source.github(&format!("/commits/{sha}"))?;
                let date = revision.commit.committer.date.strftime("%Y%m%d");
                Ok((format!("nightly-{date}-{}", &sha[..7]), "nightly".into()))
            }
        }
    }
}

fn release_target(os: &str, arch: &str) -> Result<&'static str> {
    match (os, arch) {
        ("linux", "x86_64") => Ok("linux-x64"),
        ("macos", "aarch64") => Ok("darwin-arm64"),
        ("windows", "x86_64") => Ok("windows-x64"),
        _ => bail!("Self-update is not supported on {os}/{arch}."),
    }
}

struct ReleaseSource<'a> {
    api: &'a str,
    agent: ureq::Agent,
}

impl ReleaseSource<'_> {
    fn github<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        match self
            .agent
            .get(format!("{}{path}", self.api))
            .header("User-Agent", "toggl-cli-update")
            .call()
        {
            Ok(mut response) => response
                .body_mut()
                .read_json()
                .map_err(|_| anyhow!("GitHub returned invalid JSON")),
            Err(ureq::Error::StatusCode(code)) => bail!("GitHub request failed ({code})"),
            Err(error) => Err(error.into()),
        }
    }

    fn download(&self, url: &str) -> Result<Vec<u8>> {
        let mut response = self.agent.get(url).call()?;
        // Read through the streaming reader to preserve support for large release binaries.
        let mut bytes = Vec::new();
        response.body_mut().as_reader().read_to_end(&mut bytes)?;
        Ok(bytes)
    }
}

impl App<'_> {
    pub(super) fn update(&mut self, args: &[String]) -> Result<()> {
        let options = parse(args, &["channel"])?;
        require_empty(
            &options.positional,
            "update does not accept positional arguments",
        )?;
        let channel = match options.channel {
            Some("stable") => Channel::Stable,
            Some("nightly") => Channel::Nightly,
            Some(_) => return Err(usage("channel must be stable or nightly")),
            None if self.version == "nightly" || NIGHTLY.is_match(self.version) => Channel::Nightly,
            None => Channel::Stable,
        };
        let target = release_target(std::env::consts::OS, std::env::consts::ARCH)?;
        if self.version == "0.0.0-dev" {
            bail!(
                "Self-update is unavailable when running from source. Install a compiled toggl binary first."
            );
        }
        if !(STABLE.is_match(self.version)
            || self.version == "nightly"
            || NIGHTLY.is_match(self.version))
        {
            bail!("The running executable does not report a valid Toggl CLI version.");
        }
        let executable = std::env::current_exe()?;
        if !matches_version(&executable, self.version) {
            bail!(
                "The running executable is not the expected compiled Toggl CLI binary: {}",
                executable.display()
            );
        }
        let source = ReleaseSource {
            api: API,
            agent: crate::http_agent(),
        };
        let (version, tag) = channel.desired_version(&source)?;
        self.emit(&format!(
            "Current version: {}\nUpdate channel: {}\nAvailable version: {version}",
            self.version,
            channel.name()
        ))?;
        if !channel.is_newer(self.version, &version) {
            return self.emit("Already up to date; no update was installed.");
        }
        write!(self.output, "Download and install this update? [y/N] ")?;
        self.output.flush()?;
        let mut line = String::new();
        self.input.read_line(&mut line)?;
        if !line.trim().eq_ignore_ascii_case("y") {
            return self.emit("Update cancelled.");
        }

        let name = channel.archive(&version, target);
        let url = format!("{REPOSITORY}/releases/download/{tag}/{name}");
        install(&source, &url, &name, target, &version, &executable)?;
        self.emit(&format!("Installed version {version}."))
    }
}

fn sha256_hex(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        write!(hex, "{byte:02x}").expect("writing to a String cannot fail");
    }
    hex
}

fn verify_checksum(data: &[u8], checksum: &[u8]) -> Result<()> {
    let want = std::str::from_utf8(checksum).unwrap_or_default().trim();
    if want.len() != 64 || !want.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        bail!("Release checksum is not exactly one 64-digit hexadecimal SHA-256 value.");
    }
    if !sha256_hex(data).eq_ignore_ascii_case(want) {
        bail!("Update checksum mismatch; the existing binary was not changed.");
    }
    Ok(())
}

fn extract_binary(archive: &[u8], name: &str, target: &str) -> Result<Vec<u8>> {
    let mut binary = Vec::new();
    if target == "windows-x64" {
        let root = name.strip_suffix(".zip").unwrap_or(name);
        let expected = format!("{root}/toggl.exe");
        let mut zip = zip::ZipArchive::new(Cursor::new(archive))?;
        for index in 0..zip.len() {
            let mut entry = zip.by_index(index)?;
            if entry.is_file() && entry.name()?.replace('\\', "/") == expected {
                entry.read_to_end(&mut binary)?;
                return Ok(binary);
            }
        }
    } else {
        let root = name.strip_suffix(".tar.gz").unwrap_or(name);
        let expected = format!("{root}/toggl");
        let mut tar = tar::Archive::new(GzDecoder::new(archive));
        for entry in tar.entries()? {
            let mut entry = entry?;
            if entry.header().entry_type().is_file() && entry.path()? == Path::new(&expected) {
                entry.read_to_end(&mut binary)?;
                return Ok(binary);
            }
        }
    }
    bail!("Release archive does not contain the expected Toggl CLI binary.")
}

fn install(
    source: &ReleaseSource,
    url: &str,
    name: &str,
    target: &str,
    version: &str,
    executable: &Path,
) -> Result<()> {
    let (archive, checksum) = std::thread::scope(|scope| {
        let checksum = scope.spawn(|| source.download(&format!("{url}.sha256")));
        (
            source.download(url),
            checksum.join().expect("download thread panicked"),
        )
    });
    let (Ok(archive), Ok(checksum)) = (archive, checksum) else {
        bail!("Failed to download the update archive or checksum.");
    };
    verify_checksum(&archive, &checksum)?;
    let binary = extract_binary(&archive, name, target)?;
    replace_binary(&binary, version, executable)?;
    if target != "windows-x64"
        && let Err(error) = install_completions(&archive, name)
    {
        eprintln!(
            "Warning: completion installation failed; the Toggl binary was updated successfully: {error}"
        );
    }
    Ok(())
}

fn install_completions(archive: &[u8], name: &str) -> Result<()> {
    use std::collections::BTreeMap;

    let root = name.strip_suffix(".tar.gz").unwrap_or(name);
    let mut archive = tar::Archive::new(GzDecoder::new(archive));
    let mut files = BTreeMap::new();
    for entry in archive.entries()? {
        let mut entry = entry?;
        let path = entry.path()?;
        let Ok(relative) = path.strip_prefix(root) else {
            continue;
        };
        let Some(relative) = relative.to_str() else {
            continue;
        };
        if !matches!(
            relative,
            "install-completions.sh" | "completions/bash" | "completions/zsh" | "completions/fish"
        ) {
            continue;
        }
        let relative = relative.to_owned();
        if !entry.header().entry_type().is_file()
            || entry.size() > 1024 * 1024
            || files.contains_key(&relative)
        {
            bail!("invalid completion archive entry: {relative}");
        }
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes)?;
        files.insert(relative, bytes);
    }
    if !files.contains_key("install-completions.sh") {
        return Ok(()); // Older releases only shipped the binary.
    }
    if files.len() != 4 {
        bail!("release archive has incomplete completion files");
    }
    let directory = tempfile::tempdir()?;
    std::fs::create_dir(directory.path().join("completions"))?;
    for (name, content) in files {
        std::fs::write(directory.path().join(name), content)?;
    }
    let status = Command::new("sh")
        .arg(directory.path().join("install-completions.sh"))
        .status()?;
    if !status.success() {
        bail!("completion installer exited with {status}");
    }
    Ok(())
}

fn matches_version(path: &Path, version: &str) -> bool {
    Command::new(path)
        .arg("--version")
        .output()
        .is_ok_and(|output| {
            output.status.success() && String::from_utf8_lossy(&output.stdout).trim() == version
        })
}

fn replace_binary(binary: &[u8], version: &str, executable: &Path) -> Result<()> {
    let directory = executable
        .parent()
        .ok_or_else(|| anyhow!("Executable has no parent directory"))?;
    let mut temp = tempfile::Builder::new();
    temp.prefix(".toggl-update-");
    #[cfg(windows)]
    temp.suffix(".exe");
    let mut staged = temp.tempfile_in(directory)?;
    staged.write_all(binary)?;
    staged.as_file().sync_all()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        staged
            .as_file()
            .set_permissions(std::fs::Permissions::from_mode(0o755))?;
    }
    // Close the writable handle before executing the staged binary.
    let staged = staged.into_temp_path();
    if !matches_version(&staged, version) {
        bail!(
            "Downloaded binary version mismatch (expected {version}); the existing binary was not changed."
        );
    }
    #[cfg(windows)]
    hand_off(staged, executable)?;
    #[cfg(not(windows))]
    staged.persist(executable)?;
    Ok(())
}

#[cfg(any(windows, test))]
fn windows_update_script(pid: u32, staged: &Path, executable: &Path) -> String {
    let staged = staged.to_string_lossy().replace('\'', "''");
    let executable = executable.to_string_lossy().replace('\'', "''");
    format!(
        r#"$ErrorActionPreference = "Stop"
$updated = $false
try {{
  Wait-Process -Id {pid} -ErrorAction SilentlyContinue
  Move-Item -LiteralPath '{staged}' -Destination '{executable}' -Force
  $updated = $true
}} finally {{
  if (-not $updated) {{ Remove-Item -LiteralPath '{staged}' -Force -ErrorAction SilentlyContinue }}
  Remove-Item -LiteralPath $PSCommandPath -Force -ErrorAction SilentlyContinue
}}
"#
    )
}

#[cfg(windows)]
fn hand_off(staged: tempfile::TempPath, executable: &Path) -> Result<()> {
    let mut helper = tempfile::Builder::new()
        .prefix(".toggl-update-")
        .suffix(".ps1")
        .tempfile_in(executable.parent().unwrap())?;
    // Windows PowerShell uses the active code page for scripts without a BOM.
    helper.write_all(b"\xef\xbb\xbf")?;
    helper.write_all(windows_update_script(std::process::id(), &staged, executable).as_bytes())?;
    helper.as_file().sync_all()?;

    let helper = helper.into_temp_path().keep()?;
    let staged = match staged.keep() {
        Ok(path) => path,
        Err(err) => {
            let _ = std::fs::remove_file(&helper);
            return Err(err.into());
        }
    };
    let result = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
        ])
        .arg(&helper)
        .spawn();
    if let Err(err) = result {
        let _ = std::fs::remove_file(&helper);
        let _ = std::fs::remove_file(&staged);
        return Err(err.into());
    }
    Ok(())
}

#[cfg(test)]
#[path = "update/tests.rs"]
mod tests;
