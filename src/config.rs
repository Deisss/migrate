//! Resolution of the runtime configuration.
//!
//! Values come from the configuration file (`migration.{toml,json,yaml,...}`
//! by default), and command line arguments take precedence over them. A
//! `--url` overrides every connection setting.

use crate::error::{Error, Result};
use clap::ArgMatches;
use config::{Config, ConfigError};
use console::Term;
use serde::de::DeserializeOwned;
use std::io::Write;

const DEFAULT_CONFIG_FILE: &str = "migration";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandName {
    Create,
    Up,
    Down,
    Interactive,
    Status,
}

impl CommandName {
    pub fn from_subcommand(name: &str) -> Option<Self> {
        match name {
            "create" => Some(Self::Create),
            "up" => Some(Self::Up),
            "down" => Some(Self::Down),
            "interactive" => Some(Self::Interactive),
            "status" => Some(Self::Status),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Engine {
    PostgreSql,
    MySql,
    Sqlite,
}

impl Engine {
    fn from_name(name: &str) -> Result<Self> {
        match name {
            "postgres" | "postgresql" => Ok(Self::PostgreSql),
            "mysql" => Ok(Self::MySql),
            "sqlite" => Ok(Self::Sqlite),
            other => Err(Error::UnknownEngine(other.to_owned())),
        }
    }

    /// Guess the engine from a connection url.
    fn from_url(url: &str) -> Self {
        if url.starts_with("mysql") {
            Self::MySql
        } else if url.starts_with("postgres") || url.contains("host=") {
            Self::PostgreSql
        } else {
            Self::Sqlite
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::PostgreSql => "PostgreSQL",
            Self::MySql => "MySQL",
            Self::Sqlite => "SQLite",
        }
    }
}

/// How `create` lays out a new migration on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CreateLayout {
    /// `<timestamp>_<name>/up.sql` and `<timestamp>_<name>/down.sql`.
    Folder,
    /// A single `<timestamp>_<name>.sql` holding both sections.
    File,
    /// `<timestamp>_<name>.up.sql` and `<timestamp>_<name>.down.sql`.
    SplitFiles,
}

impl CreateLayout {
    fn from_name(name: &str) -> Result<Self> {
        match name {
            "folder" => Ok(Self::Folder),
            "file" | "files" => Ok(Self::File),
            "split" | "split-file" | "split-files" => Ok(Self::SplitFiles),
            other => Err(Error::UnknownFolderType(other.to_owned())),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Connection {
    /// When set, it overrides every other connection setting.
    pub url: Option<String>,
    pub engine: Engine,
    pub host: String,
    pub port: u32,
    pub database: String,
    pub username: String,
    pub password: String,
}

#[derive(Debug, Clone)]
pub struct Configuration {
    pub command: CommandName,
    pub connection: Connection,
    /// Name of the table keeping track of applied migrations.
    pub table: String,
    /// Folder holding the migration scripts.
    pub path: String,
    pub migration_type: String,
    /// Restrict `up`/`down` to this single migration.
    pub version: Option<String>,
    /// Maximum number of migrations to handle, `0` meaning all of them.
    pub step: u32,
    /// Only display what would be done.
    pub debug: bool,
    pub continue_on_error: bool,
    pub skip_transactions: bool,
    /// Hide migrations older than this many days (`interactive` and
    /// `status`), `0` meaning no limit.
    pub days: u32,
    pub create_name: String,
    pub create_layout: CreateLayout,
}

impl Configuration {
    /// Build the configuration for `command` from the configuration file and
    /// the sub-command arguments.
    pub fn load(command: CommandName, args: &ArgMatches) -> Result<Self> {
        let file = FileSettings::load(string_arg(args, "config").unwrap_or(DEFAULT_CONFIG_FILE))?;

        let url = string_arg(args, "url").map(str::to_owned);
        let engine = match (&url, string_arg(args, "engine")) {
            (Some(url), _) => Engine::from_url(url),
            (None, Some(name)) => Engine::from_name(name)?,
            (None, None) => file.engine,
        };

        let password = if args.get_flag("password") {
            prompt_password()?
        } else {
            file.password
        };

        let connection = Connection {
            url,
            engine,
            host: string_arg(args, "host").map_or(file.host, str::to_owned),
            port: args.get_one::<u32>("port").copied().unwrap_or(file.port),
            database: string_arg(args, "database").map_or(file.database, str::to_owned),
            username: string_arg(args, "username").map_or(file.username, str::to_owned),
            password,
        };

        let step = match command {
            CommandName::Up => number_arg(args, "step").unwrap_or(0),
            // Rolling back defaults to a single migration, `--all` means every one.
            CommandName::Down if flag(args, "all") => 0,
            CommandName::Down => number_arg(args, "step").unwrap_or(1),
            _ => 0,
        };

        let days = match number_arg(args, "days") {
            Some(days) => days,
            None if flag(args, "last-month") => 31,
            None => 0,
        };

        let create_layout = match string_arg(args, "folder_type") {
            Some(name) => CreateLayout::from_name(name)?,
            None => CreateLayout::Folder,
        };

        Ok(Self {
            command,
            connection,
            table: string_arg(args, "migration_table").map_or(file.table, str::to_owned),
            path: string_arg(args, "path").map_or(file.path, str::to_owned),
            migration_type: file.migration_type,
            version: string_arg(args, "version").map(str::to_owned),
            step,
            debug: flag(args, "debug"),
            continue_on_error: flag(args, "continue-on-error"),
            skip_transactions: flag(args, "skip-transactions"),
            days,
            create_name: string_arg(args, "name").unwrap_or_default().to_owned(),
            create_layout,
        })
    }
}

/// Settings read from the configuration file, with their defaults applied.
struct FileSettings {
    engine: Engine,
    host: String,
    port: u32,
    database: String,
    username: String,
    password: String,
    table: String,
    path: String,
    migration_type: String,
}

impl FileSettings {
    fn load(name: &str) -> Result<Self> {
        let settings = Config::builder()
            .add_source(config::File::with_name(name))
            .build()
            .map_err(Error::ConfigFile)?;
        let get = |key: &'static str| optional::<String>(&settings, key);

        let engine = match get("engine")? {
            Some(name) => Engine::from_name(&name)?,
            None => Engine::PostgreSql,
        };

        // The defaults depend on the engine set in the file, not on the one
        // given on the command line.
        let (default_port, default_database, default_username) = match engine {
            Engine::PostgreSql => (5432, "postgres", "postgres"),
            Engine::MySql | Engine::Sqlite => (3306, "mysql", "root"),
        };

        Ok(Self {
            engine,
            host: get("host")?.unwrap_or_else(|| "127.0.0.1".into()),
            port: optional::<u32>(&settings, "port")?.unwrap_or(default_port),
            database: get("database")?.unwrap_or_else(|| default_database.into()),
            username: get("username")?.unwrap_or_else(|| default_username.into()),
            password: get("password")?.unwrap_or_default(),
            table: get("migration_table")?.unwrap_or_else(|| "_schema_migration".into()),
            path: get("path")?.unwrap_or_else(|| "./migrations".into()),
            migration_type: get("migration_type")?.unwrap_or_else(|| "migration".into()),
        })
    }
}

/// Read an optional key: missing is fine, an unusable value is an error.
fn optional<T: DeserializeOwned>(settings: &Config, key: &'static str) -> Result<Option<T>> {
    match settings.get::<T>(key) {
        Ok(value) => Ok(Some(value)),
        Err(ConfigError::NotFound(_)) => Ok(None),
        Err(source) => Err(Error::ConfigValue { key, source }),
    }
}

fn prompt_password() -> Result<String> {
    let term = Term::stdout();
    write!(&term, "Password:").map_err(Error::PasswordPrompt)?;
    term.read_secure_line().map_err(Error::PasswordPrompt)
}

// Every sub-command shares most arguments but not all of them, these helpers
// treat an argument the sub-command does not define as absent.

fn string_arg<'a>(args: &'a ArgMatches, id: &str) -> Option<&'a str> {
    args.try_get_one::<String>(id)
        .ok()
        .flatten()
        .map(String::as_str)
}

fn number_arg(args: &ArgMatches, id: &str) -> Option<u32> {
    args.try_get_one::<u32>(id).ok().flatten().copied()
}

fn flag(args: &ArgMatches, id: &str) -> bool {
    args.try_get_one::<bool>(id)
        .ok()
        .flatten()
        .copied()
        .unwrap_or(false)
}
