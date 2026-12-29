//! Discovery and parsing of migration scripts on disk.
//!
//! A migration is identified by the number its name starts with, and can be
//! laid out in three ways:
//!
//! - `20201403211247_name.sql`: one file with `-- ==== UP ====` and
//!   `-- ==== DOWN ====` sections,
//! - `20201403211247_name.up.sql` + `20201403211247_name.down.sql`,
//! - `20201403211247_name/up.sql` + `20201403211247_name/down.sql`.

use crate::error::{Error, Result};
use regex::{Regex, RegexBuilder};
use std::ffi::OsStr;
use std::path::PathBuf;
use std::sync::LazyLock;

static NUMBERED_NAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?P<number>\d+)(?P<rest>.*)").expect("valid regex"));
static UP_MARKER: LazyLock<Regex> = LazyLock::new(|| section_marker("up"));
static DOWN_MARKER: LazyLock<Regex> = LazyLock::new(|| section_marker("down"));
static NO_TRANSACTION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^--\s*migrate\s*:\s*no-transaction$").expect("valid regex"));

fn section_marker(name: &str) -> Regex {
    RegexBuilder::new(&format!(r" *-- *=+ *{name} *=+"))
        .case_insensitive(true)
        .build()
        .expect("valid regex")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Up,
    Down,
}

#[derive(Debug, Clone)]
pub struct MigrationFile {
    pub number: u64,
    /// Human readable name, derived from the file name.
    pub name: String,
    pub path: PathBuf,
    pub is_up: bool,
    pub is_down: bool,
}

impl MigrationFile {
    /// Parse a migration path, `None` when it does not look like one.
    fn parse(path: PathBuf) -> Option<Self> {
        if !path.is_file() || path.extension() != Some(OsStr::new("sql")) {
            return None;
        }

        let file_stem = path.file_stem()?.to_str()?;
        let is_up = !file_stem.ends_with("down");
        let is_down = !file_stem.ends_with("up");

        // `<number>_<name>/up.sql`: the folder holds the number and name.
        let stem = if file_stem == "up" || file_stem == "down" {
            path.parent()?.file_name()?.to_str()?
        } else {
            file_stem
        };
        let stem = stem
            .strip_suffix("up")
            .or_else(|| stem.strip_suffix("down"))
            .unwrap_or(stem);

        let captures = NUMBERED_NAME.captures(stem)?;
        let name = captures["rest"]
            .replace(['_', '-', '.'], " ")
            .trim()
            .to_owned();

        Some(Self {
            number: captures["number"].parse().unwrap_or(0),
            name,
            path,
            is_up,
            is_down,
        })
    }

    /// The migration number, as stored in the migration table.
    pub fn version(&self) -> String {
        self.number.to_string()
    }

    /// The path of the file relative to the migrations folder.
    pub fn display_path(&self, root: &str) -> String {
        relative_path(root, &self.path.display().to_string())
    }

    /// Read the SQL to run for the given direction.
    ///
    /// A file holding both directions is split on its section markers; when
    /// the markers cannot be found, the whole file is returned.
    pub fn read_sql(&self, direction: Direction) -> Result<String> {
        let content = std::fs::read_to_string(&self.path).map_err(|source| Error::ReadFile {
            path: self.path.clone(),
            source,
        })?;

        if !(self.is_up && self.is_down) {
            return Ok(content);
        }

        let section = match direction {
            Direction::Down => DOWN_MARKER
                .find(&content)
                .map(|down| &content[down.end()..]),
            Direction::Up => UP_MARKER.find(&content).and_then(|up| {
                DOWN_MARKER
                    .find_at(&content, up.end())
                    .map(|down| &content[up.end()..down.start()])
            }),
        };

        Ok(section.map_or(content.clone(), |sql| sql.trim().to_owned()))
    }
}

/// Find every migration file under `root`, in no particular order.
pub fn discover(root: &str, logger: &slog::Logger) -> Vec<MigrationFile> {
    if root.is_empty() {
        return Vec::new();
    }

    let separator = if root.ends_with('/') || root.ends_with('\\') {
        ""
    } else {
        "/"
    };
    let pattern = format!("{root}{separator}**/*.sql");

    let entries = match glob::glob(&pattern) {
        Ok(entries) => entries,
        Err(e) => {
            slog::warn!(
                logger,
                "Error while reading migration folder \"{}\": {}",
                root,
                e
            );
            return Vec::new();
        }
    };

    entries
        .filter_map(|entry| match entry {
            Ok(path) => {
                let display = path.display().to_string();
                let file = MigrationFile::parse(path);
                if file.is_none() {
                    slog::warn!(
                        logger,
                        "Failed to get file: {} (the name must start with a number)",
                        display
                    );
                }
                file
            }
            Err(e) => {
                slog::warn!(logger, "Could not access the file: {}", e);
                None
            }
        })
        .collect()
}

/// Whether the script must run outside of a transaction, either because it
/// was requested for every file or because the script contains a
/// `-- migrate: no-transaction` line.
pub fn skips_transaction(skip_all: bool, sql: &str) -> bool {
    skip_all || sql.lines().any(|line| NO_TRANSACTION.is_match(line))
}

/// Strip the migrations folder from a file path, for display purposes.
fn relative_path(root: &str, file: &str) -> String {
    let root = normalize(root);
    let file = normalize(file);
    let relative = file.strip_prefix(&root).unwrap_or(&file);
    relative.strip_prefix('/').unwrap_or(relative).to_owned()
}

/// Use forward slashes and drop any leading `./`.
fn normalize(path: &str) -> String {
    let path = path.replace('\\', "/");
    match path.strip_prefix("./") {
        Some(stripped) => stripped.to_owned(),
        None => path,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn parse(relative: &str) -> Option<MigrationFile> {
        let dir = std::env::temp_dir().join(format!("migrate-test-{}", std::process::id()));
        let path = dir.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "").unwrap();
        MigrationFile::parse(path)
    }

    #[test]
    fn parses_every_layout() {
        let single = parse("20200101000000_create_table-users.sql").unwrap();
        assert_eq!(
            (single.number, single.name.as_str()),
            (20200101000000, "create table users")
        );
        assert!(single.is_up && single.is_down);

        let up = parse("20200101000001_add.up.sql").unwrap();
        assert_eq!(
            (up.number, up.name.as_str(), up.is_up, up.is_down),
            (20200101000001, "add", true, false)
        );

        let down = parse("20200101000002_folder/down.sql").unwrap();
        assert_eq!(
            (down.number, down.name.as_str(), down.is_up, down.is_down),
            (20200101000002, "folder", false, true)
        );

        assert!(parse("no_number.sql").is_none());
    }

    #[test]
    fn strips_the_migrations_folder() {
        assert_eq!(
            relative_path("./migrations", "migrations/1_a/up.sql"),
            "1_a/up.sql"
        );
        assert_eq!(
            relative_path("migrations/", "./migrations/1_a.sql"),
            "1_a.sql"
        );
        assert_eq!(relative_path(".\\m", "m\\1_a.sql"), "1_a.sql");
        assert_eq!(relative_path("", "m/1_a.sql"), "m/1_a.sql");
    }

    #[test]
    fn detects_no_transaction_comment() {
        assert!(skips_transaction(
            false,
            "SELECT 1;\n-- migrate: no-transaction\n"
        ));
        assert!(skips_transaction(true, "SELECT 1;"));
        assert!(!skips_transaction(
            false,
            "SELECT 1; -- migrate: no-transaction"
        ));
    }
}
