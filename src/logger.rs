//! Terminal logger: errors go to stderr, everything else to stdout.

use slog::{o, Drain, Level, Logger, Record};
use std::io::Write;

/// Build the application logger.
///
/// Records are written asynchronously: drop the logger to flush them.
pub fn build() -> Logger {
    let is_error = |record: &Record| record.level().is_at_least(Level::Error);
    let stdout = terminal(slog_term::TermDecorator::new().stdout().build())
        .filter(move |record| !is_error(record))
        .fuse();
    let stderr = terminal(slog_term::TermDecorator::new().stderr().build())
        .filter(is_error)
        .fuse();

    Logger::root(
        slog::Duplicate(asynchronous(stdout), asynchronous(stderr)).fuse(),
        o!(),
    )
}

fn terminal(
    decorator: slog_term::TermDecorator,
) -> slog::Fuse<slog_term::CompactFormat<slog_term::TermDecorator>> {
    slog_term::CompactFormat::new(decorator)
        .use_custom_timestamp(utc_timestamp)
        .build()
        .fuse()
}

fn asynchronous<D>(drain: D) -> slog::Fuse<slog_async::Async>
where
    D: Drain<Ok = (), Err = slog::Never> + Send + 'static,
{
    slog_async::Async::new(drain).build().fuse()
}

fn utc_timestamp(io: &mut dyn Write) -> std::io::Result<()> {
    write!(
        io,
        "{}",
        chrono::Utc::now().format("%Y-%m-%dT%H:%M:%S%.3fZ")
    )
}
