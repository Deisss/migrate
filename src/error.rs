//! Application wide error type.
//!
//! Every fallible operation returns [`Result`], so failures travel up to
//! `main` where they are reported once, with as much context as possible.

use std::error::Error as StdError;
use std::io;
use std::path::PathBuf;

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("could not load the configuration file: {0}")]
    ConfigFile(#[source] config::ConfigError),

    #[error("invalid value for `{key}` in the configuration file: {source}")]
    ConfigValue {
        key: &'static str,
        #[source]
        source: config::ConfigError,
    },

    #[error("unknown engine \"{0}\" (expected one of: postgresql, mysql, sqlite)")]
    UnknownEngine(String),

    #[error("unknown folder type \"{0}\" (expected one of: folder, file, split)")]
    UnknownFolderType(String),

    #[error("could not read the password: {0}")]
    PasswordPrompt(#[source] io::Error),

    #[error("could not connect to {engine}{}: {reason}", target.as_ref().map(|t| format!(" at {t}")).unwrap_or_default())]
    Connection {
        engine: &'static str,
        /// Where the connection was attempted, when the reason does not say.
        target: Option<String>,
        reason: String,
    },

    /// A database operation that is not the migration script itself failed.
    #[error("{action}: {}", describe(source.as_ref()))]
    Database {
        action: String,
        #[source]
        source: Box<dyn StdError>,
    },

    /// The migration script was rejected by the database. The message is
    /// already formatted for humans and may span several lines.
    #[error("{0}")]
    Sql(String),

    #[error("could not read \"{}\": {source}", path.display())]
    ReadFile {
        path: PathBuf,
        #[source]
        source: io::Error,
    },

    #[error("could not write \"{}\": {source}", path.display())]
    WriteFile {
        path: PathBuf,
        #[source]
        source: io::Error,
    },

    #[error("could not create the folder \"{}\": {source}", path.display())]
    CreateFolder {
        path: PathBuf,
        #[source]
        source: io::Error,
    },

    #[error("terminal error: {0}")]
    Terminal(#[from] io::Error),

    #[error("stopped after \"{0}\" failed (use --continue-on-error to carry on regardless)")]
    Aborted(String),
}

/// An error followed by its causes, as some drivers only show the outermost
/// one (e.g. "error connecting to server: Connection refused").
pub fn describe(error: &dyn StdError) -> String {
    let mut description = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        let message = cause.to_string();
        if !description.contains(&message) {
            description.push_str(": ");
            description.push_str(&message);
        }
        source = cause.source();
    }
    description
}

/// Attach a human readable description of what was being attempted to a
/// database driver error.
pub trait DatabaseContext<T> {
    fn context(self, action: impl Into<String>) -> Result<T>;
}

impl<T, E: StdError + 'static> DatabaseContext<T> for std::result::Result<T, E> {
    fn context(self, action: impl Into<String>) -> Result<T> {
        self.map_err(|source| Error::Database {
            action: action.into(),
            source: Box::new(source),
        })
    }
}
