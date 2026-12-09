mod cli;
mod commands;
mod config;
mod engines;
mod error;
mod format;
mod logger;
mod migration;

use config::{CommandName, Configuration};
use std::process::ExitCode;
use std::time::Instant;

fn main() -> ExitCode {
    let started = Instant::now();
    let logger = logger::build();

    let matches = cli::command().get_matches();
    // Without a sub-command, start the interactive mode with its defaults.
    let matches = match matches.subcommand() {
        Some(_) => matches,
        None => cli::command().get_matches_from(["migrate", "interactive"]),
    };
    let (name, args) = matches
        .subcommand()
        .expect("a sub-command is always selected");
    let command = CommandName::from_subcommand(name).expect("every sub-command is handled");

    let outcome = Configuration::load(command, args)
        .and_then(|configuration| commands::run(&configuration, &logger));
    let elapsed = format::readable_time(started.elapsed());

    let code = match outcome {
        Ok(()) => {
            slog::debug!(logger, "done, took {}", elapsed);
            ExitCode::SUCCESS
        }
        Err(error) => {
            commands::log_error(&logger, &error);
            slog::crit!(logger, "failed, took {}", elapsed);
            ExitCode::FAILURE
        }
    };

    // Flush the asynchronous logger before leaving.
    drop(logger);
    code
}
