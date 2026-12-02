use std::collections::BTreeMap;

use toml_edit::{Item, Table, value};

use crate::config;

pub fn convert(text: &str) -> String {
    let mut workspace = "";
    let mut token = "";
    let mut projects = BTreeMap::new();
    for line in text.lines().map(str::trim) {
        if line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim();
        match key.trim() {
            "WORKSPACE" => workspace = value,
            "TOKEN" => token = value,
            key => {
                if let Some(id) = key
                    .strip_prefix("PROJECT_NAME_")
                    .filter(|id| !id.is_empty())
                {
                    projects.insert(id, value);
                }
            }
        }
    }
    let mut document = config::initial(workspace, token, "");
    if !projects.is_empty() {
        let mut table = Table::new();
        table.set_implicit(true);
        for (id, name) in projects {
            let mut project = Table::new();
            project.insert("display_name", value(name));
            table.insert(id, Item::Table(project));
        }
        document.insert("projects", Item::Table(table));
    }
    document.to_string()
}
