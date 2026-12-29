use super::{AppliedMigration, SqlEngine};
use crate::error::{DatabaseContext, Error, Result};
use rusqlite::{params_from_iter, Connection, ErrorCode};

pub struct Sqlite {
    client: Connection,
    table: String,
}

impl Sqlite {
    pub fn connect(path: &str, table: String) -> Result<Self> {
        let client = Connection::open(path).map_err(|e| Error::Connection {
            engine: "SQLite",
            target: Some(format!("\"{path}\"")),
            reason: e.to_string(),
        })?;
        Ok(Self { client, table })
    }

    fn execute(
        client: &Connection,
        script: &str,
        bookkeeping: &str,
        params: &[&str],
    ) -> Result<()> {
        client.execute(script, []).map_err(|e| {
            let hint = if e.sqlite_error_code() == Some(ErrorCode::ApiMisuse) {
                " (is the script empty or only made of comments?)"
            } else {
                ""
            };
            Error::Sql(format!("SQL Error: {e}{hint}"))
        })?;
        client
            .execute(bookkeeping, params_from_iter(params))
            .context("could not update the migration table")?;
        Ok(())
    }
}

impl SqlEngine for Sqlite {
    fn create_migration_table(&mut self) -> Result<()> {
        let statement = format!(
            "CREATE TABLE IF NOT EXISTS \"{}\" (\"migration\" TEXT PRIMARY KEY, \"hash\" TEXT, \"type\" TEXT, \"file_name\" TEXT, \"created_at\" TIMESTAMP)",
            self.table
        );
        self.client.execute(&statement, []).context(format!(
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
        let read = || -> rusqlite::Result<Vec<String>> {
            self.client
                .prepare(&query)?
                .query_map([], |row| row.get(0))?
                .collect()
        };
        read().context("could not read the applied migrations")
    }

    fn applied_migrations(&mut self, migration_type: &str) -> Result<Vec<AppliedMigration>> {
        let query = format!(
            "SELECT \"migration\", \"hash\", \"file_name\" FROM \"{}\" WHERE \"type\" = $1 ORDER BY \"migration\" DESC",
            self.table
        );
        let read = || -> rusqlite::Result<Vec<AppliedMigration>> {
            self.client
                .prepare(&query)?
                .query_map([migration_type], |row| {
                    Ok(AppliedMigration {
                        version: row.get(0)?,
                        hash: row.get(1)?,
                        file_name: row.get(2)?,
                    })
                })?
                .collect()
        };
        read().context("could not read the applied migrations")
    }

    fn run_script(
        &mut self,
        script: &str,
        bookkeeping: &str,
        params: &[&str],
        use_transaction: bool,
    ) -> Result<()> {
        if !use_transaction {
            return Self::execute(&self.client, script, bookkeeping, params);
        }
        let transaction = self
            .client
            .transaction()
            .context("could not start a transaction")?;
        Self::execute(&transaction, script, bookkeeping, params)?;
        transaction
            .commit()
            .context("could not commit the transaction")
    }

    fn insert_statement(&self) -> String {
        format!(
            "INSERT INTO \"{}\" (\"migration\", \"hash\", \"type\", \"file_name\", \"created_at\") VALUES ($1, $2, $3, $4, CURRENT_TIMESTAMP);",
            self.table
        )
    }

    fn delete_statement(&self) -> String {
        format!("DELETE FROM \"{}\" WHERE \"migration\" = $1;", self.table)
    }
}
