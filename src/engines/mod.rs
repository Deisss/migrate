//! Database engines.
//!
//! Each engine only knows how to talk to its database; the bookkeeping logic
//! shared by all of them lives in the provided methods of [`SqlEngine`].

mod mysql;
mod postgresql;
mod sqlite;

use crate::config::{Connection, Engine};
use crate::error::Result;
use std::fmt::Write;

/// A migration recorded in the migration table.
#[derive(Debug, Clone)]
pub struct AppliedMigration {
    pub version: String,
    /// MD5 of the SQL that was run.
    pub hash: String,
    /// Path of the file the SQL came from.
    pub file_name: String,
}

pub trait SqlEngine {
    /// Create the migration table if it does not exist yet.
    fn create_migration_table(&mut self) -> Result<()>;

    /// Versions of every applied migration, most recent first.
    fn applied_versions(&mut self) -> Result<Vec<String>>;

    /// Applied migrations of the given type, most recent first.
    fn applied_migrations(&mut self, migration_type: &str) -> Result<Vec<AppliedMigration>>;

    /// Run a migration script followed by `bookkeeping` (a statement on the
    /// migration table taking `params`), inside a single transaction when
    /// `use_transaction` is set.
    fn run_script(
        &mut self,
        script: &str,
        bookkeeping: &str,
        params: &[&str],
        use_transaction: bool,
    ) -> Result<()>;

    /// Statement recording a migration: `(migration, hash, type, file_name)`.
    fn insert_statement(&self) -> String;

    /// Statement forgetting a migration: `(migration)`.
    fn delete_statement(&self) -> String;

    /// Apply a migration and record it in the migration table.
    fn migrate(
        &mut self,
        version: &str,
        migration_type: &str,
        file_name: &str,
        sql: &str,
        use_transaction: bool,
    ) -> Result<()> {
        let hash = format!("{:x}", md5::compute(sql));
        let insert = self.insert_statement();
        self.run_script(
            sql,
            &insert,
            &[version, &hash, migration_type, file_name],
            use_transaction,
        )
    }

    /// Revert a migration and remove it from the migration table.
    fn rollback(&mut self, version: &str, sql: &str, use_transaction: bool) -> Result<()> {
        let delete = self.delete_statement();
        self.run_script(sql, &delete, &[version], use_transaction)
    }
}

/// Open a connection to the configured database.
pub fn connect(connection: &Connection, migration_table: &str) -> Result<Box<dyn SqlEngine>> {
    let table = migration_table.to_owned();
    Ok(match connection.engine {
        Engine::PostgreSql => Box::new(postgresql::Postgresql::connect(
            &postgresql_url(connection),
            table,
        )?),
        Engine::MySql => Box::new(mysql::Mysql::connect(&mysql_url(connection), table)?),
        Engine::Sqlite => Box::new(sqlite::Sqlite::connect(sqlite_url(connection), table)?),
    })
}

/// A libpq style connection string, e.g. `host='127.0.0.1' user='postgres'`.
fn postgresql_url(connection: &Connection) -> String {
    if let Some(url) = &connection.url {
        return url.clone();
    }

    let quote = |value: &str| format!("'{}'", value.replace('\\', "\\\\").replace('\'', "\\'"));
    let mut url = format!(
        "host={} user={}",
        quote(&connection.host),
        quote(&connection.username)
    );
    if connection.port != 5432 {
        let _ = write!(url, " port={}", connection.port);
    }
    if !connection.password.is_empty() {
        let _ = write!(url, " password={}", quote(&connection.password));
    }
    if connection.database != "postgres" {
        let _ = write!(url, " dbname={}", quote(&connection.database));
    }
    url
}

/// A `mysql://user:password@host:port/database` url.
fn mysql_url(connection: &Connection) -> String {
    if let Some(url) = &connection.url {
        return url.clone();
    }

    let mut url = String::from("mysql://");
    url.push_str(if connection.username.is_empty() {
        "root"
    } else {
        &connection.username
    });
    if !connection.password.is_empty() {
        url.push(':');
        url.push_str(&connection.password);
    }
    url.push('@');
    url.push_str(&connection.host);
    if connection.port != 3306 {
        let _ = write!(url, ":{}", connection.port);
    }
    if !connection.database.is_empty() {
        url.push('/');
        url.push_str(&connection.database);
    }
    url
}

/// For SQLite, the "host" is the database file.
fn sqlite_url(connection: &Connection) -> &str {
    connection.url.as_deref().unwrap_or(&connection.host)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn connection(engine: Engine, port: u32) -> Connection {
        Connection {
            url: None,
            engine,
            host: "localhost".into(),
            port,
            database: "app".into(),
            username: "me".into(),
            password: "secret".into(),
        }
    }

    #[test]
    fn builds_postgresql_url() {
        assert_eq!(
            postgresql_url(&connection(Engine::PostgreSql, 5432)),
            "host='localhost' user='me' password='secret' dbname='app'"
        );
        let mut tricky = connection(Engine::PostgreSql, 5433);
        tricky.password = r"it's\".into();
        assert_eq!(
            postgresql_url(&tricky),
            r"host='localhost' user='me' port=5433 password='it\'s\\' dbname='app'"
        );
    }

    #[test]
    fn builds_mysql_url() {
        assert_eq!(
            mysql_url(&connection(Engine::MySql, 3306)),
            "mysql://me:secret@localhost/app"
        );
        assert_eq!(
            mysql_url(&connection(Engine::MySql, 3307)),
            "mysql://me:secret@localhost:3307/app"
        );
    }

    #[test]
    fn url_overrides_everything() {
        let mut with_url = connection(Engine::Sqlite, 0);
        with_url.url = Some("db.sqlite".into());
        assert_eq!(sqlite_url(&with_url), "db.sqlite");
        assert_eq!(postgresql_url(&with_url), "db.sqlite");
    }
}
