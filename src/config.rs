use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use anyhow::{Result, anyhow, bail};
use toml_edit::{DocumentMut, Item, Table, TableLike, Value, value};

pub mod templates;

pub const DISPLAY_PATH: &str = "~/.config/toggl-cli/config.toml";

#[derive(Debug)]
pub struct MissingFile;

impl fmt::Display for MissingFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{DISPLAY_PATH} file not found")
    }
}

impl std::error::Error for MissingFile {}

#[derive(Default)]
pub struct Project {
    pub display_name: String,
    pub hidden: bool,
    pub display_order: Option<f64>,
}

#[derive(Default)]
pub struct Config {
    pub workspace: String,
    pub token: String,
    pub timezone: String,
    pub projects: BTreeMap<i64, Project>,
}

pub struct Document {
    path: PathBuf,
    text: String,
    document: DocumentMut,
    pub config: Config,
}

pub fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|home| !home.is_empty())
        .map(PathBuf::from)
}

pub fn path(home: Option<&Path>) -> Result<PathBuf> {
    let home = home.ok_or_else(|| anyhow!("HOME environment variable not set"))?;
    Ok(home.join(".config").join("toggl-cli").join("config.toml"))
}

pub fn load(home: Option<&Path>) -> Result<Document> {
    let path = path(home)?;
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Err(MissingFile.into()),
        Err(err) => bail!("Unable to read {DISPLAY_PATH}: {err}"),
    };
    let document = parse_document(&text)?;
    let config = read_config(&document)?;
    Ok(Document {
        path,
        text,
        document,
        config,
    })
}

fn parse_document(text: &str) -> Result<DocumentMut> {
    // Parser excerpts can contain credentials.
    text.parse()
        .map_err(|_: toml_edit::TomlError| anyhow!("Invalid configuration: invalid TOML syntax"))
}

pub fn parse(text: &str) -> Result<Config> {
    read_config(&parse_document(text)?)
}

fn read_config(document: &DocumentMut) -> Result<Config> {
    let string = |key| match document.get(key) {
        None => Ok(String::new()),
        Some(item) => item
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| anyhow!("Invalid configuration: {key} must be a string")),
    };
    let workspace = string("workspace")?;
    let token = string("token")?;
    let timezone = string("timezone")?;
    let missing = [("workspace", &workspace), ("token", &token)]
        .into_iter()
        .filter_map(|(key, value)| value.is_empty().then_some(key))
        .collect::<Vec<_>>();
    if !missing.is_empty() {
        bail!("Missing required configuration: {}", missing.join(", "));
    }

    let mut projects = BTreeMap::new();
    if let Some(item) = document.get("projects") {
        let table = item
            .as_table_like()
            .ok_or_else(|| anyhow!("Invalid project configuration: projects"))?;
        let mut invalid = Vec::new();
        for (key, entry) in table.iter() {
            if let Some((id, project)) = parse_project(key, entry) {
                projects.insert(id, project);
            } else {
                invalid.push(if key.bytes().all(|byte| byte.is_ascii_digit()) {
                    format!("projects.{key}")
                } else {
                    "projects".into()
                });
            }
        }
        if !invalid.is_empty() {
            bail!("Invalid project configuration: {}", invalid.join(", "));
        }
    }
    Ok(Config {
        workspace,
        token,
        timezone,
        projects,
    })
}

fn parse_project(key: &str, item: &Item) -> Option<(i64, Project)> {
    if !key.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let id = key.parse().ok()?;
    let table = item.as_table_like()?;
    let mut project = Project::default();
    if let Some(name) = table.get("display_name") {
        let name = name.as_str()?;
        if name.is_empty() {
            return None;
        }
        project.display_name = name.into();
    }
    if let Some(hidden) = table.get("hidden") {
        project.hidden = hidden.as_bool()?;
    }
    if let Some(order) = table.get("display_order") {
        let order = order
            .as_float()
            .or_else(|| order.as_integer().map(|n| n as f64))?;
        if !order.is_finite() {
            return None;
        }
        project.display_order = Some(order);
    }
    Some((id, project))
}

pub fn initial(workspace: &str, token: &str, timezone: &str) -> DocumentMut {
    let mut document = DocumentMut::new();
    document["workspace"] = value(workspace);
    document["token"] = value(token);
    if !timezone.is_empty() {
        document["timezone"] = value(timezone);
    }
    document
}

pub fn ensure_new(path: &Path, suffix: &str) -> Result<()> {
    match fs::symlink_metadata(path) {
        Ok(_) => bail!("{DISPLAY_PATH} already exists{suffix}"),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err.into()),
    }
}

pub fn create(path: &Path, text: &str) -> Result<()> {
    let parent = path.parent().expect("config path has a parent");
    let mut directories = fs::DirBuilder::new();
    directories.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        directories.mode(0o700);
    }
    directories.create(parent)?;
    let mut staged = tempfile::NamedTempFile::new_in(parent)?;
    staged.write_all(text.as_bytes())?;
    staged.as_file().sync_all()?;
    staged.persist_noclobber(path)?;
    Ok(())
}

fn project_table<'a>(
    projects: &'a mut dyn TableLike,
    key: &str,
    fresh: bool,
) -> &'a mut dyn TableLike {
    if fresh {
        projects.insert(key, Item::Table(Table::new()));
    }
    projects
        .get_mut(key)
        .and_then(Item::as_table_like_mut)
        .expect("validated project table")
}

impl Document {
    pub fn add_projects(&mut self, projects: &[(i64, &str)]) -> Result<()> {
        // Appending keeps the existing document intact when the TOML layout allows it.
        let newline = if self.text.contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        let mut text = self.text.clone();
        for (id, name) in projects {
            if !text.ends_with('\n') {
                text.push_str(newline);
            }
            let name = name
                .replace("\r\n", "\n")
                .replace('\r', "\n")
                .replace('\0', "");
            for line in name.split('\n') {
                text.push_str(&format!("{newline}# {line}"));
            }
            text.push_str(&format!(
                "{newline}[projects.\"{id}\"]{newline}hidden = false{newline}"
            ));
        }
        if parse(&text).is_ok() {
            return self.save(text);
        }

        // Inline and dotted-key configurations cannot always be extended with headers.
        let table = self.projects_table();
        for (id, _) in projects {
            project_table(table, &id.to_string(), true).insert("hidden", value(false));
        }
        self.save_edit()
    }

    pub fn set_orders(&mut self, ids: &[i64]) -> Result<()> {
        let table = self.projects_table();
        for (index, id) in ids.iter().enumerate() {
            let key = table
                .iter()
                .filter(|(key, _)| key.parse::<i64>().ok() == Some(*id))
                .last()
                .map(|(key, _)| key.to_owned());
            let fresh = key.is_none();
            let key = key.unwrap_or_else(|| id.to_string());
            let project = project_table(table, &key, fresh);
            let order = i64::try_from(index + 1)?;
            if let Some(Item::Value(existing)) = project.get_mut("display_order") {
                let decor = existing.decor().clone();
                *existing = Value::from(order);
                *existing.decor_mut() = decor;
            } else {
                project.insert("display_order", value(order));
            }
        }
        self.save_edit()
    }

    fn projects_table(&mut self) -> &mut dyn TableLike {
        if !self.document.contains_key("projects") {
            let mut table = Table::new();
            table.set_implicit(true);
            self.document.insert("projects", Item::Table(table));
        }
        self.document["projects"]
            .as_table_like_mut()
            .expect("validated projects table")
    }

    fn save_edit(&self) -> Result<()> {
        let mut text = self.document.to_string();
        if !self.text.ends_with('\n') && text.ends_with('\n') {
            text.pop();
        }
        if self.text.contains("\r\n") {
            text = text.replace("\r\n", "\n").replace('\n', "\r\n");
        }
        self.save(text)
    }

    fn save(&self, text: String) -> Result<()> {
        parse(&text)?;
        rewrite(&self.path, &self.text, &text)
    }
}

fn rewrite(path: &Path, original: &str, text: &str) -> Result<()> {
    // Follow existing symlinks and replace the destination atomically.
    let path = path.canonicalize()?;
    let mut staged = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
    staged.write_all(text.as_bytes())?;

    let mut previous = fs::OpenOptions::new().read(true).write(true).open(&path)?;
    previous.lock()?;
    let before = same_file::Handle::from_file(previous.try_clone()?)?;
    let current = same_file::Handle::from_path(&path)?;
    let mut previous_text = String::new();
    previous.read_to_string(&mut previous_text)?;
    if before != current || previous_text != original {
        bail!("Configuration changed while the command was running. Run the command again.");
    }
    #[cfg(unix)]
    staged
        .as_file()
        .set_permissions(previous.metadata()?.permissions())?;
    staged.as_file().sync_all()?;
    staged.persist(path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = "workspace = \"work#space\"\ntoken = \"tok#en\"\n";

    #[test]
    fn configuration_errors_do_not_echo_credentials() {
        let invalid =
            "workspace = \"1\"\ntoken = \"test-token\"\n[projects.\"test-token\"]\nhidden = true";
        let error = parse(invalid).err().unwrap().to_string();
        assert!(!error.contains("test-token"));
        let invalid = "workspace = \"1\"\ntoken = \"test-token";
        let error = parse(invalid).err().unwrap().to_string();
        assert!(!error.contains("test-token"));
    }

    #[test]
    fn validates_required_fields_types_and_project_tables() {
        for suffix in [
            "",
            "projects = {}\n",
            "[projects]\n",
            "[projects.1]\nhidden=false\n",
            "[projects.'02']\ndisplay_order=2.5\ndisplay_name='A # B'\n",
            "projects.1.hidden = true\n",
            "projects = { 1 = { hidden = true } }\n",
        ] {
            let config = parse(&format!("{BASE}{suffix}")).unwrap();
            assert_eq!(config.workspace, "work#space");
            assert_eq!(config.token, "tok#en");
        }
        for suffix in [
            "projects = []",
            "[[projects]]\nhidden=false",
            "projects = 'invalid'",
            "[projects]\n1 = 'invalid'",
            "[projects]\n1 = []",
            "[projects.bad]\nhidden=true",
            "[projects.'-2']\nhidden=false",
            "[projects.2]\ndisplay_name=''",
            "[projects.2]\ndisplay_order=inf",
            "[projects.2]\ndisplay_order=nan",
            "timezone = 21",
        ] {
            assert!(parse(&format!("{BASE}{suffix}")).is_err(), "{suffix}");
        }
        assert!(
            parse("workspace = '1'")
                .err()
                .unwrap()
                .to_string()
                .contains("token")
        );
    }

    #[test]
    fn updates_project_orders_and_preserves_comments_and_hidden_projects() {
        let text = format!("{BASE}\n[projects.\"1\"]\n# before\ndisplay_order = 9 # keep\n[projects.2]\nhidden = false\n[projects.8]\nhidden = true\ndisplay_order = 10\n").replace('\n', "\r\n");
        let home = tempfile::tempdir().unwrap();
        let path = path(Some(home.path())).unwrap();
        create(&path, &text).unwrap();
        load(Some(home.path()))
            .unwrap()
            .set_orders(&[2, 1, 3])
            .unwrap();
        let output = fs::read_to_string(path).unwrap();
        assert!(output.contains("# before\r\ndisplay_order = 2 # keep\r\n"));
        assert!(output.contains("[projects.8]\r\nhidden = true\r\ndisplay_order = 10"));
        assert!(!output.replace("\r\n", "").contains('\n'));
        let config = parse(&output).unwrap();
        assert_eq!(config.projects[&2].display_order, Some(1.0));
        assert_eq!(config.projects[&3].display_order, Some(3.0));
    }

    #[test]
    fn sync_and_reorder_existing_inline_or_dotted_configuration() {
        for suffix in [
            "projects = { '02' = { display_name = 'Before' } } # preserve\n",
            "projects.'02'.display_name = 'Before' # preserve\n",
        ] {
            let home = tempfile::tempdir().unwrap();
            let path = path(Some(home.path())).unwrap();
            create(&path, &format!("{BASE}{suffix}")).unwrap();
            load(Some(home.path()))
                .unwrap()
                .add_projects(&[(3, "New")])
                .unwrap();
            load(Some(home.path()))
                .unwrap()
                .set_orders(&[3, 2])
                .unwrap();
            let output = fs::read_to_string(path).unwrap();
            assert!(output.contains("# preserve"), "{output}");
            let config = parse(&output).unwrap();
            assert_eq!(config.projects[&2].display_name, "Before");
            assert_eq!(config.projects[&2].display_order, Some(2.0));
            assert_eq!(config.projects[&3].display_order, Some(1.0));
        }
    }

    #[test]
    fn a_stale_document_cannot_overwrite_a_newer_save() {
        let home = tempfile::tempdir().unwrap();
        let path = path(Some(home.path())).unwrap();
        create(&path, BASE).unwrap();
        let mut first = load(Some(home.path())).unwrap();
        let mut second = load(Some(home.path())).unwrap();
        let (first, second) = std::thread::scope(|scope| {
            let first = scope.spawn(|| first.add_projects(&[(1, "First")]));
            let second = second.add_projects(&[(2, "Second")]);
            (first.join().unwrap(), second)
        });
        assert_ne!(first.is_ok(), second.is_ok());
        let projects = parse(&fs::read_to_string(path).unwrap()).unwrap().projects;
        assert_eq!(projects.len(), 1);
        assert!(projects.contains_key(&if first.is_ok() { 1 } else { 2 }));
    }
}
