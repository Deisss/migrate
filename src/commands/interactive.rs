//! `interactive`: pick migrations to install, uninstall or reinstall from a
//! terminal menu.

use super::overview::{self, Action, Entry};
use super::{debug_configuration, down, up};
use crate::config::Configuration;
use crate::error::Result;
use crate::format::fit_number_column;
use crate::migration::{Direction, MigrationFile};
use console::{measure_text_width, Key, Style, Term};
use std::cmp::Reverse;
use std::io::{stdin, stdout, Write};

pub fn run(configuration: &Configuration, logger: &slog::Logger) -> Result<()> {
    if configuration.debug {
        debug_configuration(configuration, "", "", &[], logger);
        return Ok(());
    }

    let (mut db, entries) = overview::load(configuration, logger)?;

    let mut menu = Menu::new(&configuration.path, entries);
    if !menu.select()? {
        return Ok(());
    }
    let entries = menu.entries;
    if entries.iter().all(|entry| entry.action == Action::None)
        || !confirm(&configuration.path, &entries)?
    {
        return Ok(());
    }

    // Reverting first, newest first, so a reinstall starts from a clean state.
    let mut to_revert = files_for(
        &entries,
        Direction::Down,
        &[Action::Uninstall, Action::Reinstall],
    );
    to_revert.sort_by_key(|file| Reverse(file.number));
    if !to_revert.is_empty() {
        slog::debug!(logger, "REVERTING");
        slog::debug!(logger, "");
        down::revert(configuration, db.as_mut(), to_revert, logger)?;
    }

    let mut to_migrate = files_for(
        &entries,
        Direction::Up,
        &[Action::Install, Action::Reinstall],
    );
    to_migrate.sort_by_key(|file| file.number);
    if !to_migrate.is_empty() {
        slog::debug!(logger, "MIGRATING");
        slog::debug!(logger, "");
        up::migrate(configuration, db.as_mut(), to_migrate, logger)?;
    }

    Ok(())
}

/// The files to run in `direction` for the entries marked with one of `actions`.
fn files_for(entries: &[Entry], direction: Direction, actions: &[Action]) -> Vec<MigrationFile> {
    entries
        .iter()
        .filter(|entry| actions.contains(&entry.action))
        .filter_map(|entry| entry.file(direction).cloned())
        .collect()
}

/// Show what is about to happen and ask for confirmation.
fn confirm(root: &str, entries: &[Entry]) -> Result<bool> {
    print_recap("DOWN", root, entries, Direction::Down, Action::Uninstall);
    print_recap("UP", root, entries, Direction::Up, Action::Install);

    print!("Sounds good [Y/n]:");
    stdout().flush()?;
    let mut answer = String::new();
    stdin().read_line(&mut answer)?;
    Ok(matches!(answer.trim(), "" | "y" | "Y"))
}

fn print_recap(title: &str, root: &str, entries: &[Entry], direction: Direction, action: Action) {
    let files: Vec<&MigrationFile> = entries
        .iter()
        .filter(|entry| entry.action == action || entry.action == Action::Reinstall)
        .filter_map(|entry| entry.file(direction))
        .collect();

    if !files.is_empty() {
        println!("{title}");
        println!("--------------------");
        for file in files {
            println!("{}", file.display_path(root).replace('"', ""));
        }
    }
    println!();
}

/// The interactive selection menu.
struct Menu<'a> {
    term: Term,
    root: &'a str,
    entries: Vec<Entry>,
    /// Selected row: an entry, then "Apply", then "Exit".
    cursor: usize,
    /// Visible width of each line currently on screen.
    rendered: Vec<usize>,
}

impl<'a> Menu<'a> {
    fn new(root: &'a str, entries: Vec<Entry>) -> Self {
        Self {
            term: Term::stdout(),
            root,
            entries,
            cursor: 0,
            rendered: Vec::new(),
        }
    }

    fn apply_row(&self) -> usize {
        self.entries.len()
    }

    fn exit_row(&self) -> usize {
        self.entries.len() + 1
    }

    /// Let the user mark migrations, returns whether they chose to apply.
    fn select(&mut self) -> Result<bool> {
        self.render()?;
        loop {
            match self.term.read_key()? {
                Key::Enter | Key::Char(' ') if self.cursor < self.apply_row() => self.toggle(),
                Key::Enter | Key::Char(' ') => {
                    self.clear()?;
                    return Ok(self.cursor == self.apply_row());
                }
                Key::ArrowUp if self.cursor > 0 => self.cursor -= 1,
                Key::ArrowDown if self.cursor < self.exit_row() => self.cursor += 1,
                _ => continue,
            }
            self.clear()?;
            self.render()?;
        }
    }

    /// Cycle through the actions available for the selected migration.
    fn toggle(&mut self) {
        let entry = &mut self.entries[self.cursor];
        entry.action = match (entry.is_installed(), entry.action) {
            (true, Action::None) => Action::Uninstall,
            (true, Action::Uninstall) => Action::Reinstall,
            (true, _) => Action::None,
            (false, Action::Install) => Action::None,
            (false, _) => Action::Install,
        };
    }

    fn render(&mut self) -> Result<()> {
        let mut lines = vec![
            String::new(),
            "   Installed |   To Do   | migration number | name".to_owned(),
            "  -----------+-----------+------------------+-----------------".to_owned(),
        ];
        lines.extend(
            self.entries
                .iter()
                .enumerate()
                .map(|(index, entry)| self.entry_line(entry, index == self.cursor)),
        );
        lines.push(self.choice_line("Apply", self.cursor == self.apply_row()));
        lines.push(self.choice_line("Exit", self.cursor == self.exit_row()));

        for line in &lines {
            self.term.write_line(line)?;
        }
        self.rendered = lines.iter().map(|line| measure_text_width(line)).collect();
        Ok(())
    }

    /// Erase the menu, including lines the terminal wrapped.
    fn clear(&self) -> Result<()> {
        let width = usize::from(self.term.size().1).max(1);
        let lines = self
            .rendered
            .iter()
            .map(|&size| size.div_ceil(width).max(1))
            .sum();
        self.term.clear_last_lines(lines)?;
        Ok(())
    }

    fn entry_line(&self, entry: &Entry, selected: bool) -> String {
        let cyan = Style::new().cyan();
        let yellow = Style::new().yellow();
        let red = Style::new().red();
        let dim = Style::new().dim();

        let cursor = if selected {
            format!("{} ", cyan.apply_to(">"))
        } else {
            "  ".to_owned()
        };

        let installed = if !entry.is_installed() {
            format!("    {}     ", red.apply_to("no"))
        } else if entry.is_unchanged() {
            format!("    {}    ", Style::new().green().apply_to("yes"))
        } else if entry.up_file_hash.is_some() {
            format!("  {}  ", yellow.apply_to("changed"))
        } else {
            format!("  {}  ", red.apply_to("missing"))
        };

        let action = match entry.action {
            Action::None => "|           |".to_owned(),
            Action::Install => format!("|  {}  |", cyan.apply_to("install")),
            Action::Uninstall => format!("| {} |", cyan.apply_to("uninstall")),
            Action::Reinstall => format!("| {} |", cyan.apply_to("reinstall")),
        };

        let number = fit_number_column(&entry.version);
        let number = if selected {
            number
        } else {
            dim.apply_to(number).to_string()
        };

        let name = match (&entry.up_file, &entry.applied) {
            (Some(file), _) => {
                let path = file.display_path(self.root);
                if selected {
                    format!("{} ({})", file.name, path)
                } else {
                    format!(
                        "{} {}{}{}",
                        dim.apply_to(&file.name),
                        dim.apply_to("("),
                        dim.apply_to(path),
                        dim.apply_to(")")
                    )
                }
            }
            (None, Some(applied)) => {
                if selected {
                    format!(
                        "{} (was: {})",
                        yellow.apply_to("missing file"),
                        applied.file_name
                    )
                } else {
                    format!(
                        "{} {}{} {}{}",
                        yellow.apply_to("missing file"),
                        dim.apply_to("("),
                        dim.apply_to("was:"),
                        dim.apply_to(&applied.file_name),
                        dim.apply_to(")")
                    )
                }
            }
            (None, None) => String::new(),
        };

        format!("{cursor}{installed}{action} {number} | {name}")
    }

    fn choice_line(&self, label: &str, selected: bool) -> String {
        if selected {
            format!("{} {label}", Style::new().cyan().apply_to(">"))
        } else {
            format!("  {}", Style::new().dim().apply_to(label))
        }
    }
}
