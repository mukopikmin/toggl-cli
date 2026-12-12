pub struct Project {
    pub id: i64,
    pub name: String,
    pub alias: Option<String>,
    pub display_name: String,
    pub active: bool,
    pub hidden: bool,
    pub display_order: Option<f64>,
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
