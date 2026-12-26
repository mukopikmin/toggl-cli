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

pub fn unconfigured_projects(
    mut projects: Vec<Project>,
    is_configured: impl Fn(i64) -> bool,
) -> Vec<Project> {
    projects.retain(|project| project.active && !is_configured(project.id));
    projects.sort_by_key(|project| project.id);
    projects.dedup_by_key(|project| project.id);
    projects
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unconfigured_projects_keeps_the_first_active_project_for_each_missing_id() {
        let project = |id, name: &str, active, hidden| Project {
            id,
            name: name.into(),
            alias: None,
            display_name: name.into(),
            active,
            hidden,
            display_order: None,
        };
        let projects = vec![
            project(4, "Hidden but active", true, true),
            project(2, "Inactive duplicate", false, false),
            project(3, "Inactive", false, false),
            project(2, "First active duplicate", true, false),
            project(1, "Configured", true, false),
            project(2, "Later active duplicate", true, false),
        ];
        let missing = unconfigured_projects(projects, |id| id == 1);
        let names = missing
            .iter()
            .map(|project| (project.id, project.name.as_str()))
            .collect::<Vec<_>>();
        assert_eq!(
            names,
            [(2, "First active duplicate"), (4, "Hidden but active")],
        );
    }
}
