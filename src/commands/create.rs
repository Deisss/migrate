//! `create`: scaffold a new migration, named after the current time.

mod templates;

use crate::config::{Configuration, CreateLayout};
use crate::error::{Error, Result};
use crate::migration::Direction;
use std::io::{stdin, stdout, Write};
use std::path::{Path, PathBuf};

pub fn run(configuration: &Configuration, logger: &slog::Logger) -> Result<()> {
    let folder = Path::new(&configuration.path);

    if !folder.exists() {
        if !configuration.debug && !ask_to_create(folder)? {
            return Ok(());
        }
        create_folder(configuration, folder)?;
    }

    create_migration(configuration, folder, logger)
}

fn ask_to_create(folder: &Path) -> Result<bool> {
    println!("The folder {} doesn't exists", folder.display());
    print!("Should it be created? [Y/n]:");
    stdout().flush()?;
    let mut answer = String::new();
    stdin().read_line(&mut answer)?;
    Ok(matches!(answer.trim(), "" | "y" | "Y"))
}

fn create_folder(configuration: &Configuration, path: &Path) -> Result<()> {
    if configuration.debug {
        return Ok(());
    }
    std::fs::create_dir_all(path).map_err(|source| Error::CreateFolder {
        path: path.to_owned(),
        source,
    })
}

fn create_migration(
    configuration: &Configuration,
    folder: &Path,
    logger: &slog::Logger,
) -> Result<()> {
    let base_name = format!(
        "{}_{}",
        chrono::Local::now().format("%Y%m%d%H%M%S"),
        configuration.create_name
    );

    let files: Vec<(PathBuf, String)> = match configuration.create_layout {
        CreateLayout::File => vec![(
            folder.join(format!("{base_name}.sql")),
            single_file_content(configuration),
        )],
        CreateLayout::SplitFiles => vec![
            (
                folder.join(format!("{base_name}.up.sql")),
                section_content(configuration, Direction::Up),
            ),
            (
                folder.join(format!("{base_name}.down.sql")),
                section_content(configuration, Direction::Down),
            ),
        ],
        CreateLayout::Folder => {
            let migration_folder = folder.join(&base_name);
            create_folder(configuration, &migration_folder)?;
            vec![
                (
                    migration_folder.join("up.sql"),
                    section_content(configuration, Direction::Up),
                ),
                (
                    migration_folder.join("down.sql"),
                    section_content(configuration, Direction::Down),
                ),
            ]
        }
    };

    if configuration.debug {
        slog::debug!(
            logger,
            "Engine: {}",
            configuration.connection.engine.display_name()
        );
        slog::debug!(
            logger,
            "{}",
            if files.len() == 1 {
                "File to be created:"
            } else {
                "Files to be created:"
            }
        );
        for (path, _) in &files {
            slog::debug!(logger, "{}", path.display());
        }
        return Ok(());
    }

    for (path, content) in files {
        std::fs::write(&path, content).map_err(|source| Error::WriteFile { path, source })?;
    }
    Ok(())
}

fn sample(configuration: &Configuration, direction: Direction) -> String {
    templates::sample(
        configuration.connection.engine,
        &configuration.create_name,
        direction,
    )
}

/// Content of an `up.sql` or `down.sql` file.
fn section_content(configuration: &Configuration, direction: Direction) -> String {
    format!("\n{}\n", sample(configuration, direction))
}

/// Content of a migration holding both directions.
fn single_file_content(configuration: &Configuration) -> String {
    format!(
        "-- ====  UP  ====\n\n{}\n\n-- ==== DOWN ====\n\n{}\n",
        sample(configuration, Direction::Up),
        sample(configuration, Direction::Down)
    )
}
