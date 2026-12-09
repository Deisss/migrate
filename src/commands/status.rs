//! `status`: show which migrations are installed.

use super::overview::{self, Entry};
use crate::config::Configuration;
use crate::error::Result;
use crate::format::fit_number_column;
use console::Style;

pub fn run(configuration: &Configuration, logger: &slog::Logger) -> Result<()> {
    let (_db, entries) = overview::load(configuration, logger)?;
    print_status(&configuration.path, &entries);
    Ok(())
}

fn print_status(root: &str, entries: &[Entry]) {
    let dim = Style::new().dim();

    println!();
    println!("Installed | migration number | name");
    println!("----------+------------------+----------------------------");

    for entry in entries {
        let installed = if !entry.is_installed() {
            format!("   {}     ", Style::new().red().apply_to("no"))
        } else if entry.is_unchanged() {
            format!("   {}    ", Style::new().green().apply_to("yes"))
        } else {
            format!(" {}  ", Style::new().yellow().apply_to("changed"))
        };

        let name = match (&entry.up_file, &entry.applied) {
            (Some(file), _) => format!(
                "{} {}{}{}",
                file.name,
                dim.apply_to("("),
                dim.apply_to(file.display_path(root)),
                dim.apply_to(")")
            ),
            (None, Some(applied)) => format!(
                "{} {}was: {}{}",
                Style::new().yellow().apply_to("missing file"),
                dim.apply_to("("),
                dim.apply_to(&applied.file_name),
                dim.apply_to(")")
            ),
            (None, None) => String::new(),
        };

        let line = format!(
            "{installed}| {} | {name}",
            fit_number_column(&entry.version)
        );
        println!("{}", line.replace('"', ""));
    }

    println!();
}
