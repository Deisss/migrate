use super::{AppliedMigration, SqlEngine};
use crate::error::{describe, DatabaseContext, Error, Result};
use native_tls::TlsConnector;
use postgres::error::{DbError, ErrorPosition};
use postgres::types::ToSql;
use postgres::{Client, Config, GenericClient, NoTls};
use postgres_native_tls::MakeTlsConnector;
use std::str::FromStr;

const ENGINE: &str = "PostgreSQL";

pub struct Postgresql {
    client: Client,
    table: String,
}

impl Postgresql {
    /// Connect without TLS first, then fall back to TLS.
    pub fn connect(url: &str, table: String) -> Result<Self> {
        let config = Config::from_str(url)
            .map_err(|e| connection_error(None, format!("invalid connection settings: {e}")))?;

        let plain_error = match config.connect(NoTls) {
            Ok(client) => return Ok(Self { client, table }),
            Err(e) => e,
        };

        let connector = TlsConnector::new()
            .map_err(|e| connection_error(None, format!("could not set up TLS: {e}")))?;
        match config.connect(MakeTlsConnector::new(connector)) {
            Ok(client) => Ok(Self { client, table }),
            Err(tls_error) => {
                let (plain, tls) = (describe(&plain_error), describe(&tls_error));
                let mut reason = if plain == tls {
                    tls
                } else {
                    format!("{plain} (and with TLS: {tls})")
                };
                if reason.contains("error parsing response from server") {
                    reason.push_str(", check credentials");
                }
                Err(connection_error(Some(target(&config)), reason))
            }
        }
    }

    fn execute(
        client: &mut impl GenericClient,
        script: &str,
        bookkeeping: &str,
        params: &[&str],
    ) -> Result<()> {
        client
            .batch_execute(script)
            .map_err(|e| sql_error(script, &e))?;
        let params: Vec<&(dyn ToSql + Sync)> =
            params.iter().map(|p| p as &(dyn ToSql + Sync)).collect();
        client
            .execute(bookkeeping, &params)
            .context("could not update the migration table")?;
        Ok(())
    }
}

impl SqlEngine for Postgresql {
    fn create_migration_table(&mut self) -> Result<()> {
        let statement = format!(
            "CREATE TABLE IF NOT EXISTS \"{}\" (\"migration\" TEXT PRIMARY KEY, \"hash\" TEXT, \"type\" TEXT, \"file_name\" TEXT, \"created_at\" TIMESTAMP)",
            self.table
        );
        self.client.execute(&statement, &[]).context(format!(
            "could not create the migration table \"{}\"",
            self.table
        ))?;
        Ok(())
    }

    fn applied_versions(&mut self) -> Result<Vec<String>> {
        let query = format!(
            "SELECT \"migration\" FROM \"{}\" ORDER BY \"migration\" DESC",
            self.table
        );
        let rows = self
            .client
            .query(&query, &[])
            .context("could not read the applied migrations")?;
        rows.iter()
            .map(|row| row.try_get(0))
            .collect::<Result<_, _>>()
            .context("could not read the applied migrations")
    }

    fn applied_migrations(&mut self, migration_type: &str) -> Result<Vec<AppliedMigration>> {
        let query = format!(
            "SELECT \"migration\", \"hash\", \"file_name\" FROM \"{}\" WHERE \"type\" = $1 ORDER BY \"migration\" DESC",
            self.table
        );
        let rows = self
            .client
            .query(&query, &[&migration_type])
            .context("could not read the applied migrations")?;
        rows.iter()
            .map(|row| {
                Ok(AppliedMigration {
                    version: row.try_get(0)?,
                    hash: row.try_get(1)?,
                    file_name: row.try_get(2)?,
                })
            })
            .collect::<Result<_, postgres::Error>>()
            .context("could not read the applied migrations")
    }

    fn run_script(
        &mut self,
        script: &str,
        bookkeeping: &str,
        params: &[&str],
        use_transaction: bool,
    ) -> Result<()> {
        if !use_transaction {
            return Self::execute(&mut self.client, script, bookkeeping, params);
        }
        let mut transaction = self
            .client
            .transaction()
            .context("could not start a transaction")?;
        Self::execute(&mut transaction, script, bookkeeping, params)?;
        transaction
            .commit()
            .context("could not commit the transaction")
    }

    fn insert_statement(&self) -> String {
        format!(
            "INSERT INTO \"{}\" (\"migration\", \"hash\", \"type\", \"file_name\", \"created_at\") VALUES ($1, $2, $3, $4, NOW());",
            self.table
        )
    }

    fn delete_statement(&self) -> String {
        format!("DELETE FROM \"{}\" WHERE \"migration\" = $1;", self.table)
    }
}

/// Where the connection was attempted, e.g. `127.0.0.1:5432`.
fn target(config: &Config) -> String {
    use postgres::config::Host;

    let hosts: Vec<String> = config
        .get_hosts()
        .iter()
        .map(|host| match host {
            Host::Tcp(name) => name.clone(),
            #[cfg(unix)]
            Host::Unix(path) => path.display().to_string(),
        })
        .collect();
    let ports: Vec<String> = config.get_ports().iter().map(u16::to_string).collect();
    let port = if ports.is_empty() {
        "5432".to_owned()
    } else {
        ports.join(",")
    };
    format!("{}:{port}", hosts.join(","))
}

fn connection_error(target: Option<String>, reason: String) -> Error {
    Error::Connection {
        engine: ENGINE,
        target,
        reason,
    }
}

/// Turn a failure of the migration script into a readable error, pointing at
/// the faulty line when PostgreSQL tells where it is.
fn sql_error(script: &str, error: &postgres::Error) -> Error {
    let Some(db_error) = error.as_db_error() else {
        return Error::Sql(format!("SQL Error: {error}"));
    };

    let located = match db_error.position() {
        Some(ErrorPosition::Original(position)) => locate(script, *position as usize),
        _ => None,
    };

    Error::Sql(match located {
        Some(location) => format_located(db_error, &location),
        None => format!(
            "SQL Error: {}: {}",
            db_error.code().code(),
            db_error.message()
        ),
    })
}

/// Where an error is in a script.
struct Location<'a> {
    /// 1-based line number.
    line_number: usize,
    /// 0-based column, in characters.
    column: usize,
    line: &'a str,
}

/// Find the line holding the 1-based character `position` of `script`.
fn locate(script: &str, position: usize) -> Option<Location<'_>> {
    let mut line_start = 0;
    for (index, line) in script.split_inclusive('\n').enumerate() {
        let length = line.chars().count();
        if line_start + length >= position {
            return Some(Location {
                line_number: index + 1,
                column: position.checked_sub(line_start + 1)?,
                line: line.trim_end_matches(['\n', '\r']),
            });
        }
        line_start += length;
    }
    None
}

fn format_located(db_error: &DbError, location: &Location) -> String {
    let code = location.line.trim();
    let indentation = location
        .line
        .chars()
        .take_while(|c| c.is_whitespace())
        .count();
    let caret_offset = location.column.saturating_sub(indentation);
    format!(
        "{} line {} column {}:\n\n{}\n{}^ {}: {}",
        db_error.severity(),
        location.line_number,
        location.column,
        code,
        " ".repeat(caret_offset),
        db_error.code().code(),
        db_error.message(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locates_positions() {
        let script = "SELECT 1;\n  SELEC 2;\r\nSELECT 3;";
        let first = locate(script, 1).unwrap();
        assert_eq!(
            (first.line_number, first.column, first.line),
            (1, 0, "SELECT 1;")
        );

        // `S` of `SELEC` is the 13th character.
        let second = locate(script, 13).unwrap();
        assert_eq!(
            (second.line_number, second.column, second.line),
            (2, 2, "  SELEC 2;")
        );

        assert!(locate(script, 100).is_none());
        assert!(locate(script, 0).is_none());
    }
}
