use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use anyhow::{Result, anyhow, bail};
use toml_edit::{DocumentMut, Item, Table, value};

use super::{create, path, rewrite};

#[derive(Clone, Default)]
pub struct SavedSummary {
    pub start_date: String,
    pub end_date: String,
    pub days: Option<u64>,
    pub format: String,
    pub separator: Option<String>,
    pub no_project: bool,
    pub no_date: bool,
    pub clipboard: bool,
}

pub struct Templates {
    pub entries: BTreeMap<String, SavedSummary>,
    path: PathBuf,
    original: Option<String>,
}

pub fn validate_name(name: &str) -> Result<()> {
    if !name
        .bytes()
        .next()
        .is_some_and(|byte| byte.is_ascii_alphanumeric())
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
    {
        bail!(
            "template name must start with a letter or digit and contain only letters, digits, underscores, or hyphens"
        );
    }
    Ok(())
}

impl Templates {
    pub fn load(home: Option<&Path>) -> Result<Self> {
        let path = path(home)?.with_file_name("templates.toml");
        let original = match fs::read_to_string(&path) {
            Ok(text) => Some(text),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => bail!("unable to read ~/.config/toggl-cli/templates.toml: {error}"),
        };
        let table: DocumentMut = original
            .as_deref()
            .unwrap_or("")
            .parse()
            .map_err(|_| anyhow!("invalid templates: invalid TOML syntax"))?;
        let mut entries = BTreeMap::new();
        for (key, item) in table.iter() {
            if key != "templates" {
                bail!("unknown template setting: {key}");
            }
            let templates = item
                .as_table_like()
                .ok_or_else(|| anyhow!("templates must be a TOML table"))?;
            for (name, item) in templates.iter() {
                validate_name(name)?;
                let fields = item
                    .as_table_like()
                    .ok_or_else(|| anyhow!("template {name:?} must be a TOML table"))?;
                let mut saved = SavedSummary::default();
                for (key, value) in fields.iter() {
                    let wrong = || anyhow!("invalid template setting: templates.{name}.{key}");
                    match key {
                        "start_date" => saved.start_date = value.as_str().ok_or_else(wrong)?.into(),
                        "end_date" => saved.end_date = value.as_str().ok_or_else(wrong)?.into(),
                        "days" => {
                            let days = value
                                .as_integer()
                                .and_then(|v| u64::try_from(v).ok())
                                .ok_or_else(wrong)?;
                            saved.days = Some(days);
                        }
                        "format" => saved.format = value.as_str().ok_or_else(wrong)?.into(),
                        "separator" => {
                            saved.separator = Some(value.as_str().ok_or_else(wrong)?.into())
                        }
                        "no_project" => saved.no_project = value.as_bool().ok_or_else(wrong)?,
                        "no_date" => saved.no_date = value.as_bool().ok_or_else(wrong)?,
                        "clipboard" => saved.clipboard = value.as_bool().ok_or_else(wrong)?,
                        _ => bail!("unknown template setting: templates.{name}.{key}"),
                    }
                }
                entries.insert(name.into(), saved);
            }
        }
        Ok(Self {
            entries,
            path,
            original,
        })
    }

    pub fn encode<'a>(entries: impl IntoIterator<Item = (&'a String, &'a SavedSummary)>) -> String {
        let mut parent = Table::new();
        for (name, summary) in entries {
            let mut table = Table::new();
            if !summary.start_date.is_empty() {
                table.insert("start_date", value(&summary.start_date));
            }
            if !summary.end_date.is_empty() {
                table.insert("end_date", value(&summary.end_date));
            }
            if let Some(days) = summary.days {
                table.insert("days", value(days as i64));
            }
            if !summary.format.is_empty() {
                table.insert("format", value(&summary.format));
            }
            if let Some(separator) = &summary.separator {
                table.insert("separator", value(separator));
            }
            table.insert("no_project", value(summary.no_project));
            table.insert("no_date", value(summary.no_date));
            table.insert("clipboard", value(summary.clipboard));
            parent.insert(name, Item::Table(table));
        }
        let mut doc = DocumentMut::new();
        doc.insert("templates", Item::Table(parent));
        doc.to_string()
    }

    pub fn save(&self) -> Result<()> {
        let text = Self::encode(&self.entries);
        match &self.original {
            Some(original) => rewrite(&self.path, original, &text),
            None => create(&self.path, &text),
        }
    }
}
