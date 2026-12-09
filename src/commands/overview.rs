//! A combined view of the migrations found on disk and in the database, used
//! by `status` and `interactive`.

use crate::config::Configuration;
use crate::engines::{self, AppliedMigration, SqlEngine};
use crate::error::Result;
use crate::format::is_within_days;
use crate::migration::{self, Direction, MigrationFile};

/// What the user asked to do with a migration in interactive mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    None,
    Install,
    Uninstall,
    Reinstall,
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub version: String,
    /// Set when the migration is recorded in the database.
    pub applied: Option<AppliedMigration>,
    pub up_file: Option<MigrationFile>,
    pub down_file: Option<MigrationFile>,
    /// MD5 of the SQL the up file would run today.
    pub up_file_hash: Option<String>,
    pub action: Action,
}

impl Entry {
    fn new(version: String, applied: Option<AppliedMigration>) -> Self {
        Self {
            version,
            applied,
            up_file: None,
            down_file: None,
            up_file_hash: None,
            action: Action::None,
        }
    }

    pub fn is_installed(&self) -> bool {
        self.applied.is_some()
    }

    /// Installed, and the up file still matches what was run.
    pub fn is_unchanged(&self) -> bool {
        match (&self.applied, &self.up_file_hash) {
            (Some(applied), Some(hash)) => applied.hash == *hash,
            _ => false,
        }
    }

    /// The file to run for the given direction, if there is one.
    pub fn file(&self, direction: Direction) -> Option<&MigrationFile> {
        match direction {
            Direction::Up => self.up_file.as_ref(),
            Direction::Down => self.down_file.as_ref(),
        }
    }
}

/// Connect to the database and build the overview of every migration,
/// limited to the last `--days` if set.
pub fn load(
    configuration: &Configuration,
    logger: &slog::Logger,
) -> Result<(Box<dyn SqlEngine>, Vec<Entry>)> {
    let mut files = migration::discover(&configuration.path, logger);
    files.sort_by_key(|file| file.number);

    let mut db = engines::connect(&configuration.connection, &configuration.table)?;
    db.create_migration_table()?;
    let mut applied = db.applied_migrations(&configuration.migration_type)?;

    if configuration.days > 0 {
        applied.retain(|migration| is_within_days(&migration.version, configuration.days));
        files.retain(|file| is_within_days(&file.version(), configuration.days));
    }

    let entries = merge(applied, &files, logger);
    Ok((db, entries))
}

/// One entry per applied migration plus one per migration only found on
/// disk, sorted by version.
fn merge(
    applied: Vec<AppliedMigration>,
    files: &[MigrationFile],
    logger: &slog::Logger,
) -> Vec<Entry> {
    let mut entries: Vec<Entry> = applied
        .into_iter()
        .map(|migration| Entry::new(migration.version.clone(), Some(migration)))
        .collect();

    for file in files.iter().filter(|file| file.is_up) {
        let version = file.version();
        if !entries.iter().any(|entry| entry.version == version) {
            entries.push(Entry::new(version, None));
        }
    }

    for file in files {
        let version = file.version();
        for entry in entries.iter_mut().filter(|entry| entry.version == version) {
            // A single file can be both the up and the down one.
            if file.is_down {
                entry.down_file = Some(file.clone());
            }
            if file.is_up {
                entry.up_file = Some(file.clone());
                entry.up_file_hash = match file.read_sql(Direction::Up) {
                    Ok(sql) => Some(format!("{:x}", md5::compute(sql))),
                    Err(e) => {
                        slog::warn!(logger, "{}", e);
                        None
                    }
                };
            }
        }
    }

    entries.sort_by(|a, b| a.version.cmp(&b.version));
    entries
}
