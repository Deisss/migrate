//! Sample SQL generated from the migration name.
//!
//! A name like `create_table_users` or `add_column_email_to_users` gives a
//! ready to edit statement for both directions. Names that are not
//! understood fall back to a placeholder comment.

use crate::config::Engine;
use crate::migration::Direction;
use regex::{Regex, RegexBuilder};
use std::sync::LazyLock;

const IDENTIFIER: &str = r"[a-zA-Z0-9\-_]+";

/// The kind of database object a migration name talks about.
#[derive(Debug, Clone, Copy)]
enum Object {
    Table,
    Column,
    Index,
    Function,
    Enum,
    Type,
    Domain,
    View,
    MaterializedView,
    Trigger,
}

/// How an object appears in a migration name, after the verb, when it is
/// created and when it is dropped. `{id}` stands for an identifier, `name`
/// being the object itself and `other` the table it belongs to (if any).
const NAME_PATTERNS: &[(Object, &str, &str)] = &[
    (
        Object::Table,
        "table_?(?P<name>{id})",
        "table_?(?P<name>{id})",
    ),
    (
        Object::Column,
        "column_?(?P<name>{id})_?to_?(?P<other>{id})",
        "column_?(?P<name>{id})_?from_?(?P<other>{id})",
    ),
    (
        Object::Index,
        "index_?for_?(?P<name>{id})_?on_?(?P<other>{id})",
        "index_?for_?(?P<name>{id})_?on_?(?P<other>{id})",
    ),
    (
        Object::Function,
        "(?:function|plsql|psql)_?(?P<name>{id})",
        "(?:function|plsql|psql)_?(?P<name>{id})",
    ),
    (Object::Enum, "enum_?(?P<name>{id})", "enum_?(?P<name>{id})"),
    (Object::Type, "type_?(?P<name>{id})", "type_?(?P<name>{id})"),
    (
        Object::Domain,
        "domain_?(?P<name>{id})",
        "domain_?(?P<name>{id})",
    ),
    (Object::View, "view_?(?P<name>{id})", "view_?(?P<name>{id})"),
    (
        Object::MaterializedView,
        "materialized_view_?(?P<name>{id})",
        "materialized_view_?(?P<name>{id})",
    ),
    (
        Object::Trigger,
        "trigger_?(?P<name>{id})_?on_?(?P<other>{id})",
        "trigger_?(?P<name>{id})_?on_?(?P<other>{id})",
    ),
];

struct Rule {
    object: Object,
    /// `true` for `create_...`/`add_...`, `false` for `remove_...`/`drop_...`.
    creates: bool,
    regex: Regex,
}

/// For every object, the "create" rule then the "drop" one, in this order.
static RULES: LazyLock<Vec<Rule>> = LazyLock::new(|| {
    let rule = |object, creates, verbs: &str, pattern: &str| Rule {
        object,
        creates,
        regex: RegexBuilder::new(&format!(
            "^(?:{verbs})_?{}$",
            pattern.replace("{id}", IDENTIFIER)
        ))
        .case_insensitive(true)
        .build()
        .expect("valid regex"),
    };
    NAME_PATTERNS
        .iter()
        .flat_map(|&(object, create, drop)| {
            [
                rule(object, true, "create|add", create),
                rule(object, false, "remove|drop", drop),
            ]
        })
        .collect()
});

/// The SQL to put in the given direction of a migration named `name`.
pub fn sample(engine: Engine, name: &str, direction: Direction) -> String {
    let generated = RULES.iter().find_map(|rule| {
        let captures = rule.regex.captures(name)?;
        let target = captures.name("name")?.as_str();
        let other = captures.name("other").map_or("", |m| m.as_str());

        let sql = if rule.creates == (direction == Direction::Up) {
            create_sql(engine, rule.object, target, other)
        } else {
            drop_sql(engine, rule.object, target, other)
        };
        // Some engines cannot undo everything, keep looking in that case.
        (!sql.is_empty()).then_some(sql)
    });

    generated.unwrap_or_else(|| match direction {
        Direction::Up => "-- Your migration goes here".to_owned(),
        Direction::Down => "-- Your revert goes here".to_owned(),
    })
}

fn create_sql(engine: Engine, object: Object, name: &str, other: &str) -> String {
    use Engine::{MySql, PostgreSql, Sqlite};

    match (object, engine) {
        (Object::Table, MySql) => format!("CREATE TABLE `{name}` (\n\t`id` INT NOT NULL AUTO_INCREMENT PRIMARY KEY\n);"),
        (Object::Table, Sqlite) => format!("CREATE TABLE \"{name}\" (\n\t\"id\" INTEGER PRIMARY KEY AUTOINCREMENT\n);"),
        (Object::Table, PostgreSql) => format!("CREATE TABLE \"{name}\" (\n\t\"id\" SERIAL PRIMARY KEY\n);"),

        (Object::Column, MySql) => format!("ALTER TABLE `{other}` ADD COLUMN `{}` VARCHAR(255);", trim_underscores(name)),
        (Object::Column, _) => format!("ALTER TABLE \"{other}\" ADD COLUMN \"{}\" TEXT;", trim_underscores(name)),

        (Object::Index, _) => {
            let column = trim_underscores(name);
            format!("CREATE INDEX \"idx_{other}_{column}\" ON \"{other}\"(\"{column}\");")
        }

        (Object::Function, MySql) => format!(
            "DELIMITER $$\nCREATE FUNCTION `{name}`()\nRETURNS decimal\nDETERMINISTIC\nBEGIN\nRETURN 10;\nEND$$\nDELIMITER;"
        ),
        (Object::Function, Sqlite) => "-- SQLite doesn't support SQL functions".to_owned(),
        (Object::Function, PostgreSql) => format!(
            "CREATE OR REPLACE FUNCTION \"{name}\"() RETURNS void AS $func$\nDECLARE\nBEGIN\nEND\n$func$ LANGUAGE plpgsql;"
        ),

        (Object::Enum, PostgreSql) => format!("CREATE TYPE \"{name}\" AS ENUM (\n    'first',\n    'second'\n);"),
        (Object::Type, PostgreSql) => {
            format!("CREATE TYPE \"{name}\" AS (\n    \"property1\" INT,\n    \"property2\" TEXT\n);")
        }
        (Object::Enum | Object::Type, _) => unsupported(engine, "user defined types"),

        (Object::Domain, PostgreSql) => format!("CREATE DOMAIN \"{name}\" INT CHECK (VALUE > 0 AND VALUE < 999);"),
        (Object::Domain, _) => unsupported(engine, "domain"),

        (Object::View, MySql) => format!("CREATE OR REPLACE VIEW `{name}` AS SELECT 'Hello World' AS `hello`"),
        (Object::View, Sqlite) => format!("CREATE VIEW \"{name}\" AS SELECT 'Hello World' AS \"hello\""),
        (Object::View, PostgreSql) => {
            format!("CREATE OR REPLACE VIEW \"{name}\" AS SELECT text 'Hello World' AS \"hello\";")
        }

        (Object::MaterializedView, PostgreSql) => {
            format!("CREATE MATERIALIZED VIEW \"{name}\" AS SELECT text 'Hello World' AS \"hello\";")
        }
        (Object::MaterializedView, _) => unsupported(engine, "materialized view"),

        (Object::Trigger, MySql) => format!(
            "DELIMITER $$\n\nCREATE TRIGGER `{}`\n    AFTER INSERT\n    ON `{other}` FOR EACH ROW\nBEGIN\n    -- statements\nEND$$\n\nDELIMITER ;",
            trim_underscores(name)
        ),
        (Object::Trigger, Sqlite) => format!(
            "CREATE TRIGGER IF NOT EXISTS \"{}\"\n    AFTER INSERT\n   ON \"{other}\"\nBEGIN\n    -- statements\nEND;",
            trim_underscores(name)
        ),
        (Object::Trigger, PostgreSql) => format!(
            "CREATE TRIGGER \"{}\"\n    AFTER INSERT OR UPDATE OR DELETE OR TRUNCATE\n    ON \"{other}\"\n    FOR EACH STATEMENT\nEXECUTE PROCEDURE my_function();",
            trim_underscores(name)
        ),
    }
}

fn drop_sql(engine: Engine, object: Object, name: &str, other: &str) -> String {
    use Engine::{MySql, PostgreSql, Sqlite};

    match (object, engine) {
        (Object::Table, MySql) => format!("DROP TABLE IF EXISTS `{name}`;"),
        (Object::Table, _) => format!("DROP TABLE IF EXISTS \"{name}\";"),

        (Object::Column, MySql) => {
            format!("ALTER TABLE `{other}` DROP `{}`;", trim_underscores(name))
        }
        (Object::Column, PostgreSql) => format!(
            "ALTER TABLE \"{other}\" DROP COLUMN \"{}\";",
            trim_underscores(name)
        ),
        // SQLite cannot drop columns, so no sample on purpose.
        (Object::Column, Sqlite) => String::new(),

        (Object::Index, _) => format!(
            "DROP INDEX IF EXISTS \"idx_{other}_{}\";",
            trim_underscores(name)
        ),

        (Object::Function, MySql) => format!("DROP FUNCTION IF EXISTS `{name}`;"),
        (Object::Function, Sqlite) => "-- SQLite doesn't support SQL functions".to_owned(),
        (Object::Function, PostgreSql) => format!("DROP FUNCTION IF EXISTS \"{name}\"();"),

        (Object::Enum | Object::Type, PostgreSql) => format!("DROP TYPE IF EXISTS \"{name}\";"),
        (Object::Enum | Object::Type, _) => unsupported(engine, "user defined types"),

        (Object::Domain, PostgreSql) => format!("DROP DOMAIN IF EXISTS \"{name}\";"),
        (Object::Domain, _) => unsupported(engine, "domain"),

        (Object::View, MySql) => format!("DROP VIEW IF EXISTS `{name}`"),
        (Object::View, Sqlite) => format!("DROP VIEW IF EXISTS \"{name}\""),
        (Object::View, PostgreSql) => format!("DROP VIEW IF EXISTS \"{name}\";"),

        (Object::MaterializedView, PostgreSql) => {
            format!("DROP MATERIALIZED VIEW IF EXISTS \"{name}\";")
        }
        (Object::MaterializedView, _) => unsupported(engine, "materialized view"),

        (Object::Trigger, MySql) => format!("DROP TRIGGER IF EXISTS `{}`;", trim_underscores(name)),
        (Object::Trigger, PostgreSql) => {
            format!(
                "DROP TRIGGER IF EXISTS \"{}\" ON \"{other}\";",
                trim_underscores(name)
            )
        }
        (Object::Trigger, Sqlite) => {
            format!("DROP TRIGGER IF EXISTS \"{}\";", trim_underscores(name))
        }
    }
}

fn unsupported(engine: Engine, feature: &str) -> String {
    format!("-- {} doesn't support {feature}", engine.display_name())
}

/// The identifier patterns are greedy and may swallow the `_` separator.
fn trim_underscores(name: &str) -> &str {
    name.trim_end_matches('_')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn samples(engine: Engine, name: &str) -> (String, String) {
        (
            sample(engine, name, Direction::Up),
            sample(engine, name, Direction::Down),
        )
    }

    #[test]
    fn generates_table_samples() {
        let (up, down) = samples(Engine::PostgreSql, "create_table_users");
        assert_eq!(
            up,
            "CREATE TABLE \"users\" (\n\t\"id\" SERIAL PRIMARY KEY\n);"
        );
        assert_eq!(down, "DROP TABLE IF EXISTS \"users\";");

        let (up, down) = samples(Engine::MySql, "drop_table_users");
        assert_eq!(up, "DROP TABLE IF EXISTS `users`;");
        assert!(down.starts_with("CREATE TABLE `users`"));
    }

    #[test]
    fn generates_column_and_index_samples() {
        let (up, down) = samples(Engine::PostgreSql, "add_column_email_to_users");
        assert_eq!(up, "ALTER TABLE \"users\" ADD COLUMN \"email\" TEXT;");
        assert_eq!(down, "ALTER TABLE \"users\" DROP COLUMN \"email\";");

        // "to" is only understood when adding, "from" when removing.
        assert_eq!(
            sample(
                Engine::PostgreSql,
                "add_column_email_from_users",
                Direction::Up
            ),
            "-- Your migration goes here"
        );

        let (up, _) = samples(Engine::Sqlite, "create_index_for_email_on_users");
        assert_eq!(
            up,
            "CREATE INDEX \"idx_users_email\" ON \"users\"(\"email\");"
        );
    }

    #[test]
    fn generates_trigger_samples() {
        let (up, down) = samples(Engine::PostgreSql, "create_trigger_audit_on_users");
        assert!(up.starts_with("CREATE TRIGGER \"audit\""));
        assert_eq!(down, "DROP TRIGGER IF EXISTS \"audit\" ON \"users\";");
    }

    #[test]
    fn falls_back_to_placeholders() {
        assert_eq!(
            samples(Engine::PostgreSql, "something_else"),
            (
                "-- Your migration goes here".to_owned(),
                "-- Your revert goes here".to_owned()
            )
        );
        // SQLite cannot drop a column: only that direction gets a placeholder.
        assert_eq!(
            samples(Engine::Sqlite, "add_column_email_to_users"),
            (
                "ALTER TABLE \"users\" ADD COLUMN \"email\" TEXT;".to_owned(),
                "-- Your revert goes here".to_owned()
            )
        );
    }

    #[test]
    fn mentions_unsupported_features() {
        assert_eq!(
            sample(Engine::MySql, "create_enum_mood", Direction::Up),
            "-- MySQL doesn't support user defined types"
        );
    }
}
