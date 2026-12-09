//! Command line definition.

use clap::{value_parser, Arg, ArgAction, Command};

/// Build the whole command line interface.
pub fn command() -> Command {
    let interactive = interactive();
    let status = interactive
        .clone()
        .name("status")
        .about("check the database status regarding migrations");

    Command::new("Migration")
        .version(env!("CARGO_PKG_VERSION"))
        .about("Handle migration of database schema")
        .subcommand(with_help(create()))
        .subcommand(with_help(up()))
        .subcommand(with_help(down()))
        .subcommand(with_help(interactive))
        .subcommand(with_help(status))
}

fn create() -> Command {
    base("create")
        .about("Create a new migration file")
        .arg(
            Arg::new("folder_type")
                .long("folder_type")
                .value_name("FOLDER_TYPE")
                .help("Create a folder containing up and down files [default: folder]"),
        )
        .arg(
            Arg::new("name")
                .value_name("MIGRATION_NAME")
                .help("The migration's name")
                .required(true),
        )
}

fn up() -> Command {
    base("up")
        .about("migrate database")
        .arg(
            version("Take care of only one specific migration script (based on timestamp)")
                .conflicts_with("step"),
        )
        .arg(migration_table())
        .arg(
            step("Apply X step(s) from the first one not yet in database")
                .conflicts_with("version"),
        )
        .arg(skip_transactions())
        .arg(continue_on_error())
}

fn down() -> Command {
    base("down")
        .about("rollback database")
        .arg(
            version("Take care of only one specific migration script (based on timestamp)")
                .conflicts_with("step"),
        )
        .arg(skip_transactions())
        .arg(continue_on_error())
        .arg(migration_table())
        .arg(step("Rollback X step(s) from the last found in database").conflicts_with("version"))
        .arg(switch(
            "all",
            "If set, will rollback everything (dangerous)",
        ))
}

fn interactive() -> Command {
    base("interactive")
        .about("migrate up/down in an easy way")
        .arg(version("Start from the given version (don't care of previous ones)"))
        .arg(migration_table())
        .arg(
            Arg::new("days")
                .long("days")
                .value_name("NUMBER_OF_DAYS")
                .value_parser(value_parser!(u32))
                .help("How many days back we should use for the interactive mode (any migration before X days will not be shown)"),
        )
        .arg(switch("last-month", "Same as days except it automatically takes 31 days"))
        .arg(skip_transactions())
}

/// Arguments shared by every sub-command.
fn base(name: &'static str) -> Command {
    Command::new(name)
        .disable_help_flag(true)
        .arg(
            Arg::new("url")
                .short('u')
                .long("url")
                .value_name("URL")
                .help("Set the url used to connect to database")
                .conflicts_with_all([
                    "config", "engine", "host", "port", "database", "username", "password",
                ]),
        )
        .arg(
            Arg::new("config")
                .short('c')
                .long("config")
                .value_name("FILE")
                .help("Load config file [default: migration.(json|hjson|yml|toml)]")
                .conflicts_with("url"),
        )
        .arg(
            Arg::new("engine")
                .short('e')
                .long("engine")
                .value_name("ENGINE")
                .help("Define which engine [default: postgresql]")
                .conflicts_with("url"),
        )
        .arg(
            Arg::new("host")
                .short('h')
                .long("host")
                .value_name("HOST")
                .help("Set the database host [default: 127.0.0.1]")
                .conflicts_with("url"),
        )
        .arg(
            Arg::new("port")
                .short('p')
                .long("port")
                .value_name("PORT")
                .value_parser(value_parser!(u32))
                .help("Set the database port [default: 5432 (postgres) | 3306 (mysql)]")
                .conflicts_with("url"),
        )
        .arg(
            Arg::new("database")
                .short('d')
                .long("database")
                .value_name("DATABASE")
                .help("Set the database name [default: postgres (postgres) | mysql (mysql)]")
                .conflicts_with("url"),
        )
        .arg(
            Arg::new("username")
                .short('U')
                .long("username")
                .value_name("USERNAME")
                .help("Set the database username [default: postgres (postgres) | root (mysql)]")
                .conflicts_with("url"),
        )
        .arg(
            switch("password", "Set the database password")
                .short('W')
                .conflicts_with("url"),
        )
        .arg(
            Arg::new("path")
                .long("path")
                .value_name("PATH")
                .help("Folder to locate migration scripts [default: ./migrations]"),
        )
        .arg(
            Arg::new("migration_type")
                .long("migration_type")
                .value_name("MIGRATION_TYPE")
                .help("Set the type of migration [default: migration]"),
        )
        .arg(switch(
            "debug",
            "If set, this parameter will only print the configuration and do nothing",
        ))
}

/// `-h` is taken by `--host`, so help is only available as `--help`, listed
/// last like clap does by default.
fn with_help(command: Command) -> Command {
    command.arg(
        Arg::new("help")
            .long("help")
            .action(ArgAction::Help)
            .help("Print help"),
    )
}

fn switch(name: &'static str, help: &'static str) -> Arg {
    Arg::new(name)
        .long(name)
        .help(help)
        .action(ArgAction::SetTrue)
}

fn version(help: &'static str) -> Arg {
    Arg::new("version")
        .long("version")
        .value_name("VERSION")
        .help(help)
}

fn step(help: &'static str) -> Arg {
    Arg::new("step")
        .long("step")
        .value_name("NUMBER_OF_STEP")
        .value_parser(value_parser!(u32))
        .help(help)
}

fn migration_table() -> Arg {
    Arg::new("migration_table")
        .long("migration_table")
        .short('t')
        .value_name("TABLE_NAME")
        .help("Set the default migration table name")
}

fn skip_transactions() -> Arg {
    switch(
        "skip-transactions",
        "If set, each file that has to be migrated WILL NOT run in a transaction, note that you can set this per file",
    )
}

fn continue_on_error() -> Arg {
    switch(
        "continue-on-error",
        "Continue if an error is encountered (not recommended)",
    )
}
