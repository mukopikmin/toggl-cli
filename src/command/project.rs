use std::io::Write;

use anyhow::{Result, bail};
use crossterm::{
    cursor,
    event::{self, Event, KeyCode, KeyEventKind, KeyModifiers},
    execute, terminal,
};

use crate::model::{Project, sorted_projects};

use super::lists::{PROJECT_FIELDS, select};
use super::{App, credentials, parse, require_empty, terminal_text, usage};

impl App<'_> {
    pub(super) fn project(&mut self, args: &[String]) -> Result<()> {
        let Some((verb, args)) = args.split_first() else {
            return Err(usage(
                "project requires a subcommand: list, reorder, or sync",
            ));
        };
        let list = match verb.as_str() {
            "list" => {
                let options = parse(args, &["format", "watch", "fields", "include-hidden"])?;
                require_empty(
                    &options.positional,
                    "project list does not accept positional arguments",
                )?;
                let format = options.format.unwrap_or_default();
                self.validate_watch(options.watch, format)?;
                let fields = select("project", PROJECT_FIELDS, options.fields)?;
                Some((format, fields, options.watch, options.include_hidden))
            }
            "sync" => {
                require_empty(args, "project sync does not accept arguments")?;
                None
            }
            "reorder" => {
                require_empty(args, "project reorder does not accept arguments")?;
                None
            }
            _ => return Err(usage(format!("unknown project subcommand: {verb}"))),
        };
        let mut document = self.load_config()?;
        let mut projects = self
            .client
            .projects(credentials(&document.config), &document.config.projects)?;
        if let Some((format, fields, watch, include_hidden)) = list {
            let projects = sorted_projects(projects, include_hidden);
            let truncate = matches!(fields[0].0, "name" | "alias" | "displayName");
            return self.write_list(&projects, &fields, format, watch, truncate);
        }
        if verb == "sync" {
            projects.sort_by_key(|project| project.id);
            let mut missing = Vec::new();
            for project in &projects {
                if project.active
                    && !document.config.projects.contains_key(&project.id)
                    && !missing.last().is_some_and(|(id, _)| *id == project.id)
                {
                    missing.push((project.id, project.name.as_str()));
                }
            }
            if missing.is_empty() {
                return self.emit("All active projects are already configured");
            }
            document.add_projects(&missing)?;
            return self.emit(&format!(
                "Added {} project(s) to the config file",
                missing.len()
            ));
        }
        let projects = sorted_projects(projects, false);
        if projects.is_empty() {
            return self.emit("No visible projects to reorder");
        }
        if !self.interactive_input || !self.interactive_output {
            bail!("project reorder requires an interactive terminal");
        }
        if let Some(ids) = select_order(self.output, projects)? {
            document.set_orders(&ids)?;
            self.emit(&format!("Saved the order of {} project(s)", ids.len()))
        } else {
            self.emit("Project order was not changed")
        }
    }
}

struct Reorder {
    projects: Vec<Project>,
    selected: usize,
    picked: bool,
}

impl Reorder {
    fn move_cursor(&mut self, offset: isize, force_move: bool) {
        if let Some(next) = self
            .selected
            .checked_add_signed(offset)
            .filter(|next| *next < self.projects.len())
        {
            if self.picked || force_move {
                self.projects.swap(self.selected, next);
            }
            self.selected = next;
        }
    }

    fn render(&self, output: &mut dyn Write) -> Result<()> {
        execute!(
            &mut &mut *output,
            terminal::Clear(terminal::ClearType::All),
            cursor::MoveTo(0, 0)
        )?;
        write!(
            output,
            "Reorder projects\r\nj/k: select down/up  Shift+j/Shift+k: move down/up  Space: pick/drop\r\nWhile picked, j/k or Up/Down: move  Enter: save  q/Esc: cancel\r\n"
        )?;
        for (index, project) in self.projects.iter().enumerate() {
            let marker = if index != self.selected {
                ' '
            } else if self.picked {
                '*'
            } else {
                '>'
            };
            write!(
                output,
                "\r\n{marker} {}",
                terminal_text(&project.display_name)
            )?;
        }
        output.flush()?;
        Ok(())
    }
}

fn select_order(output: &mut dyn Write, projects: Vec<Project>) -> Result<Option<Vec<i64>>> {
    terminal::enable_raw_mode()?;
    let result: Result<Option<Vec<i64>>> = (|| {
        execute!(&mut &mut *output, cursor::Hide)?;
        let mut state = Reorder {
            projects,
            selected: 0,
            picked: false,
        };
        loop {
            state.render(output)?;
            let Event::Key(key) = event::read()? else {
                continue;
            };
            if key.kind == KeyEventKind::Release {
                continue;
            }
            let modified = key
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::SHIFT);
            match key.code {
                KeyCode::Enter => {
                    return Ok(Some(
                        state
                            .projects
                            .into_iter()
                            .map(|project| project.id)
                            .collect(),
                    ));
                }
                KeyCode::Esc | KeyCode::Char('q') => return Ok(None),
                KeyCode::Char('c' | 'd') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    return Ok(None);
                }
                KeyCode::Char(' ') => state.picked = !state.picked,
                KeyCode::Char('j') | KeyCode::Down => state.move_cursor(1, modified),
                KeyCode::Char('k') | KeyCode::Up => state.move_cursor(-1, modified),
                KeyCode::Char('J') => state.move_cursor(1, true),
                KeyCode::Char('K') => state.move_cursor(-1, true),
                _ => {}
            }
        }
    })();
    let restored = terminal::disable_raw_mode();
    let cursor = execute!(
        &mut &mut *output,
        terminal::Clear(terminal::ClearType::All),
        cursor::MoveTo(0, 0),
        cursor::Show
    );
    let ordered = result?;
    restored?;
    cursor?;
    Ok(ordered)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reorder_moves_the_picked_project_and_stops_at_boundaries() {
        let projects = ["First", "Second", "Third"]
            .into_iter()
            .enumerate()
            .map(|(index, name)| Project {
                id: i64::try_from(index + 1).unwrap(),
                name: name.into(),
                display_name: name.into(),
                alias: None,
                active: true,
                hidden: false,
                display_order: None,
            })
            .collect();
        let mut reorder = Reorder {
            projects,
            selected: 0,
            picked: false,
        };
        reorder.move_cursor(-1, true);
        reorder.move_cursor(1, false);
        assert_eq!(reorder.selected, 1);
        assert_eq!(reorder.projects[0].id, 1);
        reorder.picked = true;
        reorder.move_cursor(-1, false);
        let mut output = Vec::new();
        reorder.render(&mut output).unwrap();
        let text = String::from_utf8(output).unwrap();
        assert!(
            text.ends_with("\r\n\r\n* Second\r\n  First\r\n  Third"),
            "{text:?}"
        );
    }
}
