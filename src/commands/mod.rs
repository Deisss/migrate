//! Sub-commands.

pub mod create;
pub mod down;
pub mod interactive;
pub mod overview;
pub mod status;
pub mod up;

use crate::config::{CommandName, Configuration};
use crate::engines::SqlEngine;
use crate::error::{Error, Result};
use crate::format::readable_time;
use crate::migration::{skips_transaction, Direction, MigrationFile};
use std::time::Instant;

/// Run the command selected in the configuration.
pub fn run(configuration: &Configuration, logger: &slog::Logger) -> Result<()> {
    match configuration.command {
        CommandName::Create => create::run(configuration, logger),
        CommandName::Up => up::run(configuration, logger),
        CommandName::Down => down::run(configuration, logger),
        CommandName::Interactive => interactive::run(configuration, logger),
        CommandName::Status => status::run(configuration, logger),
    }
}

/// Log an error, one record per line so multi-line errors stay readable.
pub fn log_error(logger: &slog::Logger, error: &Error) {
    for line in error.to_string().lines() {
        slog::crit!(logger, "{}", line);
    }
}

/// Print the configuration and the files that would be handled (`--debug`).
///
/// `title` introduces the list of files, `nothing` is printed instead when
/// there is none.
fn debug_configuration(
    configuration: &Configuration,
    title: &str,
    nothing: &str,
    files: &[MigrationFile],
    logger: &slog::Logger,
) {
    let connection = &configuration.connection;
    slog::debug!(logger, "Engine: {}", connection.engine.display_name());
    match &connection.url {
        Some(url) => slog::debug!(logger, "url: {}", url),
        None => {
            slog::debug!(logger, "host: {}", connection.host);
            slog::debug!(logger, "port: {}", connection.port);
            slog::debug!(logger, "database: {}", connection.database);
            slog::debug!(logger, "username: {}", connection.username);
            slog::debug!(logger, "password: {}", connection.password);
        }
    }
    slog::debug!(logger, "table: {}", configuration.table);
    slog::debug!(
        logger,
        "continue on error: {}",
        configuration.continue_on_error
    );

    if files.is_empty() {
        if !nothing.is_empty() {
            slog::debug!(logger, "{}", nothing);
        }
    } else {
        slog::debug!(logger, "{}", title);
        for file in files {
            slog::debug!(logger, "{}", file.path.display());
        }
    }
}

/// Migrate or revert `files`, in the given order.
///
/// A failing file is reported and, unless `--continue-on-error` is set,
/// stops everything.
fn apply(
    configuration: &Configuration,
    db: &mut dyn SqlEngine,
    files: &[MigrationFile],
    direction: Direction,
    logger: &slog::Logger,
) -> Result<()> {
    for file in files {
        let started = Instant::now();
        let name = file.display_path(&configuration.path);
        let action = match direction {
            Direction::Up => "migrating",
            Direction::Down => "reverting",
        };
        slog::info!(logger, "{} -> {}", name, action);

        let outcome = file.read_sql(direction).and_then(|sql| {
            let use_transaction = !skips_transaction(configuration.skip_transactions, &sql);
            match direction {
                Direction::Up => db.migrate(
                    &file.version(),
                    &configuration.migration_type,
                    &file.path.display().to_string(),
                    &sql,
                    use_transaction,
                ),
                Direction::Down => db.rollback(&file.version(), &sql, use_transaction),
            }
        });

        let elapsed = readable_time(started.elapsed());
        match outcome {
            Ok(()) => slog::info!(logger, "{} -> migrated in {}", name, elapsed),
            Err(error) => {
                log_error(logger, &error);
                slog::crit!(logger, "{} -> error after {}", name, elapsed);
                if !configuration.continue_on_error {
                    return Err(Error::Aborted(name));
                }
            }
        }
        slog::debug!(logger, "");
    }

    Ok(())
}
