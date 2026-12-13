use std::collections::BTreeMap;

use anyhow::{Context, Result, bail};
use base64::{Engine, engine::general_purpose::STANDARD};
use jiff::{civil::Date, tz::TimeZone};
use percent_encoding::{AsciiSet, CONTROLS, utf8_percent_encode};
use serde::{Deserialize, de::DeserializeOwned};
use ureq::http::Uri;

use crate::config::Project as ProjectSettings;
use crate::model::{self, Client, Project, TimeEntry};

const ENDPOINT: &str = "https://api.track.toggl.com/api/v9";
const PATH_SEGMENT: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'%')
    .add(b'/')
    .add(b'<')
    .add(b'>')
    .add(b'?')
    .add(b'[')
    .add(b'\\')
    .add(b']')
    .add(b'^')
    .add(b'`')
    .add(b'{')
    .add(b'|')
    .add(b'}')
    .add(b',')
    .add(b';');

#[derive(Clone, Copy)]
pub struct Credentials<'a> {
    pub workspace: &'a str,
    pub token: &'a str,
}

pub trait ClientApi {
    fn clients(&self, credentials: Credentials<'_>) -> Result<Vec<Client>>;
    fn projects(
        &self,
        credentials: Credentials<'_>,
        project_settings: &BTreeMap<i64, ProjectSettings>,
    ) -> Result<Vec<Project>>;
    fn time_entries(
        &self,
        token: &str,
        location: &TimeZone,
        from: Date,
        to: Date,
    ) -> Result<Vec<TimeEntry>>;
}

pub struct HttpClient {
    agent: ureq::Agent,
    endpoint: String,
}

impl Default for HttpClient {
    fn default() -> Self {
        Self::new(ENDPOINT).expect("valid Toggl API URL")
    }
}

impl HttpClient {
    pub fn new(endpoint: &str) -> Result<Self> {
        let uri: Uri = endpoint.parse()?;
        if !matches!(uri.scheme_str(), Some("http" | "https"))
            || uri.authority().is_none()
            || uri.query().is_some()
        {
            bail!("Invalid Toggl API endpoint");
        }
        Ok(Self {
            agent: if matches!(uri.host(), Some("localhost" | "127.0.0.1" | "[::1]")) {
                ureq::Agent::config_builder().proxy(None).build().into()
            } else {
                crate::http_agent()
            },
            endpoint: endpoint.trim_end_matches('/').into(),
        })
    }

    fn workspace_url(&self, workspace: &str, collection: &str) -> String {
        let workspace = utf8_percent_encode(workspace, PATH_SEGMENT);
        format!("{}/workspaces/{workspace}/{collection}", self.endpoint)
    }

    fn get<T: DeserializeOwned>(
        &self,
        token: &str,
        url: String,
        operation: &str,
    ) -> Result<Vec<T>> {
        let response = self
            .agent
            .get(url.as_str())
            .header("Content-Type", "application/json")
            .header(
                "Authorization",
                format!("Basic {}", STANDARD.encode(format!("{token}:api_token"))),
            )
            .call();
        match response {
            Ok(mut response) => {
                let entries: Option<Vec<T>> =
                    serde_json::from_reader(response.body_mut().as_reader())?;
                Ok(entries.unwrap_or_default())
            }
            Err(ureq::Error::StatusCode(status)) => {
                let status = ureq::http::StatusCode::from_u16(status)?;
                bail!("Failed to {operation}: HTTP {status}");
            }
            Err(err) => Err(err.into()),
        }
    }
}

// The API can omit fields or send null for values Go decodes as zero values.
#[derive(Default, Deserialize)]
struct ClientDto {
    id: Option<i64>,
    name: Option<String>,
}

#[derive(Deserialize)]
struct ProjectDto {
    id: Option<i64>,
    name: Option<String>,
    project_name: Option<String>,
    active: Option<bool>,
    project_active: Option<bool>,
}

#[derive(Deserialize)]
struct EntryDto {
    id: Option<i64>,
    project_id: Option<i64>,
    pid: Option<i64>,
    start: Option<String>,
    stop: Option<String>,
    duration: Option<i64>,
    description: Option<String>,
}

impl ClientApi for HttpClient {
    fn clients(&self, credentials: Credentials<'_>) -> Result<Vec<Client>> {
        let url = self.workspace_url(credentials.workspace, "clients");
        Ok(self
            .get::<ClientDto>(credentials.token, url, "fetch clients")?
            .into_iter()
            .map(|dto| Client {
                id: dto.id.unwrap_or_default(),
                name: dto.name.unwrap_or_default(),
            })
            .collect())
    }

    fn projects(
        &self,
        credentials: Credentials<'_>,
        project_settings: &BTreeMap<i64, ProjectSettings>,
    ) -> Result<Vec<Project>> {
        let url = self.workspace_url(credentials.workspace, "projects");
        Ok(self
            .get::<ProjectDto>(credentials.token, url, "fetch projects")?
            .into_iter()
            .map(|dto| {
                let id = dto.id.unwrap_or_default();
                let name = dto
                    .name
                    .filter(|name| !name.is_empty())
                    .or(dto.project_name)
                    .unwrap_or_default();
                let settings = project_settings.get(&id);
                let alias = settings
                    .map(|project| &project.display_name)
                    .filter(|name| !name.is_empty())
                    .cloned();
                let display_name = alias.clone().unwrap_or_else(|| name.clone());
                Project {
                    id,
                    alias,
                    display_name,
                    name,
                    active: dto.active.or(dto.project_active).unwrap_or(false),
                    hidden: settings.is_some_and(|project| project.hidden),
                    display_order: settings.and_then(|project| project.display_order),
                }
            })
            .collect())
    }

    fn time_entries(
        &self,
        token: &str,
        location: &TimeZone,
        from: Date,
        to: Date,
    ) -> Result<Vec<TimeEntry>> {
        let start = model::utc_midnight(location, from)?.to_string();
        let end = model::utc_midnight(location, to.tomorrow()?)?.to_string();
        let query = form_urlencoded::Serializer::new(String::new())
            .append_pair("end_date", &end)
            .append_pair("meta", "true")
            .append_pair("start_date", &start)
            .finish();
        let url = format!("{}/me/time_entries?{query}", self.endpoint);
        self.get::<EntryDto>(token, url, "fetch time entries")?
            .into_iter()
            .map(|dto| {
                let id = dto.id.unwrap_or_default();
                let start = dto
                    .start
                    .unwrap_or_default()
                    .parse()
                    .with_context(|| format!("invalid start for time entry {id}"))?;
                let stop = dto
                    .stop
                    .map(|stop| stop.parse())
                    .transpose()
                    .with_context(|| format!("invalid stop for time entry {id}"))?;
                Ok(TimeEntry {
                    id,
                    project_id: dto.project_id.or(dto.pid),
                    start,
                    stop,
                    duration_seconds: dto.duration.unwrap_or_default(),
                    description: dto.description.unwrap_or_default(),
                })
            })
            .collect()
    }
}
