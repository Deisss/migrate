//! `up`: apply the migrations that are not in the database yet.

use super::{apply, debug_configuration};
use crate::config::Configuration;
use crate::engines::{self, SqlEngine};
use crate::error::Result;
use crate::migration::{self, Direction, MigrationFile};

pub fn run(configuration: &Configuration, logger: &slog::Logger) -> Result<()> {
    let mut files: Vec<MigrationFile> = migration::discover(&configuration.path, logger)
        .into_iter()
        .filter(|file| file.is_up)
        .filter(|file| {
            configuration
                .version
                .as_ref()
                .is_none_or(|version| file.version() == *version)
        })
        .collect();
    files.sort_by_key(|file| file.number);

    if files.is_empty() {
        slog::info!(logger, "Nothing to migrate");
        return Ok(());
    }

    let mut db = engines::connect(&configuration.connection, &configuration.table)?;
    migrate(configuration, db.as_mut(), files, logger)
}

/// Apply, oldest first, the `files` that are not in the database yet.
pub fn migrate(
    configuration: &Configuration,
    db: &mut dyn SqlEngine,
    mut files: Vec<MigrationFile>,
    logger: &slog::Logger,
) -> Result<()> {
    db.create_migration_table()?;
    let applied = db.applied_versions()?;

    files.retain(|file| !applied.contains(&file.version()));
    if configuration.step > 0 {
        files.truncate(configuration.step as usize);
    }

    if configuration.debug {
        debug_configuration(
            configuration,
            "Files to be migrated:",
            "Nothing to migrate",
            &files,
            logger,
        );
        return Ok(());
    }

    apply(configuration, db, &files, Direction::Up, logger)
}
