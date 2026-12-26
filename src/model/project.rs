pub struct Project {
    pub id: i64,
    pub name: String,
    pub alias: Option<String>,
    pub display_name: String,
    pub active: bool,
    pub hidden: bool,
    pub display_order: Option<f64>,
}

#[derive(Default)]
pub struct ProjectSettings {
    pub display_name: String,
    pub hidden: bool,
    pub display_order: Option<f64>,
}

impl Project {
    pub fn new(id: i64, name: String, active: bool, settings: Option<&ProjectSettings>) -> Self {
        let alias = settings
            .map(|project| &project.display_name)
            .filter(|name| !name.is_empty())
            .cloned();
        let display_name = alias.clone().unwrap_or_else(|| name.clone());
        Self {
            id,
            name,
            alias,
            display_name,
            active,
            hidden: settings.is_some_and(|project| project.hidden),
            display_order: settings.and_then(|project| project.display_order),
        }
    }
}

pub fn sorted_projects(mut projects: Vec<Project>, include_hidden: bool) -> Vec<Project> {
    projects.retain(|project| project.active && (include_hidden || !project.hidden));
    projects.sort_by(|a, b| {
        a.display_order
            .unwrap_or(f64::INFINITY)
            .partial_cmp(&b.display_order.unwrap_or(f64::INFINITY))
            .expect("project order is finite")
    });
    projects
}
