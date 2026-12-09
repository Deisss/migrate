//! `down`: revert the most recently applied migrations.

use super::{apply, debug_configuration};
use crate::config::Configuration;
use crate::engines::{self, SqlEngine};
use crate::error::Result;
use crate::migration::{self, Direction, MigrationFile};
use std::cmp::Reverse;

pub fn run(configuration: &Configuration, logger: &slog::Logger) -> Result<()> {
    let mut files: Vec<MigrationFile> = migration::discover(&configuration.path, logger)
        .into_iter()
        .filter(|file| file.is_down)
        .filter(|file| {
            configuration
                .version
                .as_ref()
                .is_none_or(|version| file.version() == *version)
        })
        .collect();
    files.sort_by_key(|file| Reverse(file.number));

    if files.is_empty() {
        slog::info!(logger, "Nothing to revert");
        return Ok(());
    }

    let mut db = engines::connect(&configuration.connection, &configuration.table)?;
    revert(configuration, db.as_mut(), files, logger)
}

/// Revert, in the given order, the `files` among the last `--step` applied
/// migrations.
pub fn revert(
    configuration: &Configuration,
    db: &mut dyn SqlEngine,
    mut files: Vec<MigrationFile>,
    logger: &slog::Logger,
) -> Result<()> {
    db.create_migration_table()?;
    let mut applied = db.applied_versions()?;
    if configuration.step > 0 {
        applied.truncate(configuration.step as usize);
    }

    files.retain(|file| applied.contains(&file.version()));

    if configuration.debug {
        debug_configuration(
            configuration,
            "Files to be reverted:",
            "Nothing to revert",
            &files,
            logger,
        );
        return Ok(());
    }

    apply(configuration, db, &files, Direction::Down, logger)
}
