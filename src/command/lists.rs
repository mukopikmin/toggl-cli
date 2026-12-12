use std::collections::{BTreeMap, BTreeSet};

use anyhow::Result;
use serde_json::Value;

use crate::model::{Client, Project};

use super::output::{delimited, spreadsheet_text, terminal_text};
use super::{App, Format, json, usage};

pub struct Field<T>(
    pub &'static str,
    pub &'static str,
    pub &'static str,
    pub fn(&T) -> Value,
);

pub const CLIENT_FIELDS: &[Field<Client>] = &[
    Field("id", "ID", "ID", |client| client.id.into()),
    Field("name", "Client", "Clnt", |client| {
        client.name.clone().into()
    }),
];

pub const PROJECT_FIELDS: &[Field<Project>] = &[
    Field("name", "Toggl name", "Name", |p| p.name.clone().into()),
    Field("id", "ID", "ID", |p| p.id.into()),
    Field("alias", "Alias", "Alias", |p| p.alias.clone().into()),
    Field("displayName", "Display name", "Display", |p| {
        p.display_name.clone().into()
    }),
    Field("hidden", "Hidden", "Hidden", |p| p.hidden.into()),
    Field("active", "Active", "Active", |p| p.active.into()),
    Field("displayOrder", "Display order", "Order", |p| {
        p.display_order.into()
    }),
];

pub fn select<'a, T>(
    resource: &str,
    fields: &'a [Field<T>],
    requested: Option<&str>,
) -> Result<Vec<&'a Field<T>>> {
    let Some(requested) = requested else {
        return Ok(fields.iter().collect());
    };
    let mut seen = BTreeSet::new();
    requested
        .split(',')
        .map(str::trim)
        .map(|name| {
            if name.is_empty() {
                return Err(usage(
                    "--fields requires a comma-separated list of field names",
                ));
            }
            let field = fields.iter().find(|field| field.0 == name).ok_or_else(|| {
                let names = fields
                    .iter()
                    .map(|field| field.0)
                    .collect::<Vec<_>>()
                    .join(", ");
                usage(format!(
                    "unknown {resource} field {name:?} (expected one of {names})"
                ))
            })?;
            if !seen.insert(name) {
                return Err(usage(format!("duplicate {resource} field {name:?}")));
            }
            Ok(field)
        })
        .collect()
}

impl App<'_> {
    pub fn write_list<T>(
        &mut self,
        records: &[T],
        fields: &[&Field<T>],
        format: Format,
        watch: bool,
        truncate: bool,
    ) -> Result<()> {
        if format == Format::Json {
            let objects = records
                .iter()
                .map(|record| {
                    fields
                        .iter()
                        .map(|field| (field.0, (field.3)(record)))
                        .collect::<BTreeMap<_, _>>()
                })
                .collect::<Vec<_>>();
            return self.emit(&json(&objects)?);
        }
        let rows = records
            .iter()
            .map(|record| {
                fields
                    .iter()
                    .map(|field| match (field.3)(record) {
                        Value::Null => String::new(),
                        Value::String(text) => {
                            let text = spreadsheet_text(format, &text);
                            if format != Format::Table && self.interactive_output {
                                terminal_text(&text)
                            } else {
                                text
                            }
                        }
                        Value::Number(number) if number.is_f64() => {
                            number.as_f64().unwrap().to_string()
                        }
                        value => value.to_string(),
                    })
                    .collect()
            })
            .collect::<Vec<_>>();
        if format == Format::Table {
            let headers = fields.iter().map(|field| field.1).collect::<Vec<_>>();
            let compact = fields.iter().map(|field| field.2).collect::<Vec<_>>();
            self.write_table(&headers, &rows, &[compact], watch, truncate, false)
        } else {
            let headers = fields.iter().map(|field| field.0).collect::<Vec<_>>();
            self.emit(&delimited(Some(&headers), &rows, format, true))
        }
    }
}
