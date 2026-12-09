use super::{AppliedMigration, SqlEngine};
use crate::error::{DatabaseContext, Error, Result};
use mysql::prelude::Queryable;
use mysql::{Params, Pool, PooledConn, TxOpts, Value};

pub struct Mysql {
    client: PooledConn,
    table: String,
}

impl Mysql {
    pub fn connect(url: &str, table: String) -> Result<Self> {
        let connection_error = |e: mysql::Error| Error::Connection {
            engine: "MySQL",
            target: None,
            reason: e.to_string(),
        };
        let pool = Pool::new(url).map_err(connection_error)?;
        let client = pool.get_conn().map_err(connection_error)?;
        Ok(Self { client, table })
    }

    fn execute(
        client: &mut impl Queryable,
        script: &str,
        bookkeeping: &str,
        params: &[&str],
    ) -> Result<()> {
        client
            .query_drop(script)
            .map_err(|e| Error::Sql(format!("SQL Error: {e}")))?;
        let params = Params::Positional(params.iter().map(|&p| Value::from(p)).collect());
        client
            .exec_drop(bookkeeping, params)
            .context("could not update the migration table")
    }
}

impl SqlEngine for Mysql {
    fn create_migration_table(&mut self) -> Result<()> {
        let statement = format!(
            "CREATE TABLE IF NOT EXISTS `{}` (`migration` VARCHAR(20) PRIMARY KEY, `hash` VARCHAR(32), `type` VARCHAR(255), `file_name` TEXT, `created_at` TIMESTAMP DEFAULT CURRENT_TIMESTAMP)",
            self.table
        );
        self.client.query_drop(statement).context(format!(
            "could not create the migration table `{}`",
            self.table
        ))
    }

    fn applied_versions(&mut self) -> Result<Vec<String>> {
        let query = format!(
            "SELECT `migration` FROM `{}` ORDER BY `migration` DESC",
            self.table
        );
        self.client
            .query(query)
            .context("could not read the applied migrations")
    }

    fn applied_migrations(&mut self, migration_type: &str) -> Result<Vec<AppliedMigration>> {
        let query = format!(
            "SELECT `migration`, `hash`, `file_name` FROM `{}` WHERE `type` = ? ORDER BY `migration` DESC",
            self.table
        );
        self.client
            .exec_map(query, (migration_type,), |(version, hash, file_name)| {
                AppliedMigration {
                    version,
                    hash,
                    file_name,
                }
            })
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
            .start_transaction(TxOpts::default())
            .context("could not start a transaction")?;
        Self::execute(&mut transaction, script, bookkeeping, params)?;
        transaction
            .commit()
            .context("could not commit the transaction")
    }

    fn insert_statement(&self) -> String {
        format!(
            "INSERT INTO `{}` (`migration`, `hash`, `type`, `file_name`, `created_at`) VALUES (?, ?, ?, ?, NOW());",
            self.table
        )
    }

    fn delete_statement(&self) -> String {
        format!("DELETE FROM `{}` WHERE `migration` = ?;", self.table)
    }
}
