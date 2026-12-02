//! The checks that measure the database: `DatabaseConnectionCountCheck`, `DatabaseSizeCheck`,
//! and `DatabaseTableSizeCheck`, with `DbConnectionInfo` and `HasDatabaseConnection`.

use laravel::db::{self, AnyConnection, Driver};
use serde_json::{Map, Value as Json, json};

use crate::check::{Check, CheckOptions};
use crate::result::{CheckResult, php_float, round2};

/// `HasDatabaseConnection`: the connection to measure, the default one otherwise.
fn connection(name: Option<&String>) -> laravel::Result<AnyConnection> {
    let name = name
        .cloned()
        .unwrap_or_else(|| laravel::config().database.default.clone());

    db::connection(&name)
}

/// The database a driver can't measure: `DatabaseNotSupported`.
fn not_supported(connection: &AnyConnection) -> laravel::Error {
    let driver = match connection.driver() {
        Driver::Postgres => "pgsql",
        Driver::MySql => "mysql",
        Driver::MariaDb => "mariadb",
        Driver::Sqlite => "sqlite",
    };

    laravel::Error::msg(format!(
        "The database driver `{driver}` is not supported by this package."
    ))
}

fn is_mysql(connection: &AnyConnection) -> bool {
    matches!(connection.driver(), Driver::MySql | Driver::MariaDb)
}

fn missing(what: &str) -> laravel::Error {
    laravel::Error::msg(format!("The database didn't report {what}."))
}

/// `DbConnectionInfo::connectionCount()`.
async fn connection_count(connection: &AnyConnection) -> laravel::Result<i64> {
    let count = match connection.driver() {
        Driver::MySql | Driver::MariaDb => {
            db::query!(connection, "SELECT COUNT(*) FROM information_schema.PROCESSLIST")
                .scalar::<i64>()
                .await?
        }
        Driver::Postgres => {
            db::query!(connection, "select count(*) as connections from pg_stat_activity")
                .scalar::<i64>()
                .await?
        }
        Driver::Sqlite => return Err(not_supported(connection)),
    };

    count.ok_or_else(|| missing("its connection count"))
}

/// `DbConnectionInfo::tableSizeInMb()`.
async fn table_size_in_mb(connection: &AnyConnection, table: &str) -> laravel::Result<f64> {
    let size_in_bytes = if is_mysql(connection) {
        db::query!(
            connection,
            "SELECT (data_length + index_length) AS size FROM information_schema.TABLES WHERE table_schema = \
             DATABASE() AND table_name = {table}"
        )
        .scalar::<i64>()
        .await?
    } else if connection.driver() == Driver::Postgres {
        db::query!(connection, "SELECT pg_total_relation_size({table}::regclass) AS size;")
            .scalar::<i64>()
            .await?
    } else {
        return Err(not_supported(connection));
    };

    let size_in_bytes = size_in_bytes.ok_or_else(|| missing(&format!("the size of the table `{table}`")))?;

    Ok(size_in_bytes as f64 / 1024.0 / 1024.0)
}

/// `DbConnectionInfo::databaseSizeInMb()`.
async fn database_size_in_mb(connection: &AnyConnection) -> laravel::Result<f64> {
    let size = if is_mysql(connection) {
        db::query!(
            connection,
            "SELECT size from (SELECT table_schema \"name\", ROUND(SUM(data_length + index_length) / 1024 / 1024) \
             as size FROM information_schema.tables GROUP BY table_schema) alias_one where name = DATABASE()"
        )
        .scalar::<i64>()
        .await?
    } else if connection.driver() == Driver::Postgres {
        db::query!(
            connection,
            "SELECT pg_database_size(current_database()) / 1024 / 1024 AS size;"
        )
        .scalar::<i64>()
        .await?
    } else {
        return Err(not_supported(connection));
    };

    Ok(size.ok_or_else(|| missing("its size"))? as f64)
}

/// `Str::plural($word, $count)` for the words these checks use.
pub(crate) fn plural(word: &str, count: i64) -> String {
    if count == 1 || count == -1 {
        word.to_owned()
    } else {
        format!("{word}s")
    }
}

/// Fails when the database has too many connections: `DatabaseConnectionCountCheck`.
///
/// Fails above 50 connections by default; warns only when you set a warning threshold. Works on
/// MySQL, MariaDB, and PostgreSQL.
#[derive(Debug, Clone)]
pub struct DatabaseConnectionCountCheck {
    options: CheckOptions,
    connection_name: Option<String>,
    warning_threshold: Option<i64>,
    error_threshold: i64,
}

impl Default for DatabaseConnectionCountCheck {
    fn default() -> Self {
        Self {
            options: CheckOptions::default(),
            connection_name: None,
            warning_threshold: None,
            error_threshold: 50,
        }
    }
}

impl DatabaseConnectionCountCheck {
    pub fn new() -> Self {
        Self::default()
    }

    /// The connection to measure, the default connection otherwise: `connectionName($name)`.
    #[must_use]
    pub fn connection_name(mut self, connection_name: impl Into<String>) -> Self {
        self.connection_name = Some(connection_name.into());
        self
    }

    #[must_use]
    pub fn warn_when_more_connections_than(mut self, warning_threshold: i64) -> Self {
        self.warning_threshold = Some(warning_threshold);
        self
    }

    #[must_use]
    pub fn fail_when_more_connections_than(mut self, error_threshold: i64) -> Self {
        self.error_threshold = error_threshold;
        self
    }
}

impl Check for DatabaseConnectionCountCheck {
    fn options(&self) -> &CheckOptions {
        &self.options
    }

    fn options_mut(&mut self) -> &mut CheckOptions {
        &mut self.options
    }

    async fn run(&self) -> laravel::Result<CheckResult> {
        let connection = connection(self.connection_name.as_ref())?;
        let connection_count = connection_count(&connection).await?;

        let short_summary = format!("{connection_count} {}", plural("connection", connection_count));

        let result = CheckResult::make()
            .ok()
            .meta(json!({ "connection_count": connection_count }))
            .short_summary(short_summary.clone());

        if connection_count > self.error_threshold {
            return Ok(result.failed(format!(
                "There are too many database connections ({connection_count} connections)"
            )));
        }

        if let Some(warning_threshold) = self.warning_threshold
            && connection_count > warning_threshold
        {
            return Ok(result.warning(short_summary));
        }

        Ok(result)
    }
}

/// Fails when the database is too big, 1 GB by default: `DatabaseSizeCheck`. Works on MySQL,
/// MariaDB, and PostgreSQL.
#[derive(Debug, Clone)]
pub struct DatabaseSizeCheck {
    options: CheckOptions,
    connection_name: Option<String>,
    fail_when_size_above_gb: f64,
}

impl Default for DatabaseSizeCheck {
    fn default() -> Self {
        Self {
            options: CheckOptions::default(),
            connection_name: None,
            fail_when_size_above_gb: 1.0,
        }
    }
}

impl DatabaseSizeCheck {
    pub fn new() -> Self {
        Self::default()
    }

    /// The connection to measure, the default connection otherwise: `connectionName($name)`.
    #[must_use]
    pub fn connection_name(mut self, connection_name: impl Into<String>) -> Self {
        self.connection_name = Some(connection_name.into());
        self
    }

    #[must_use]
    pub fn fail_when_size_above_gb(mut self, error_threshold_gb: f64) -> Self {
        self.fail_when_size_above_gb = error_threshold_gb;
        self
    }
}

impl Check for DatabaseSizeCheck {
    fn options(&self) -> &CheckOptions {
        &self.options
    }

    fn options_mut(&mut self) -> &mut CheckOptions {
        &mut self.options
    }

    async fn run(&self) -> laravel::Result<CheckResult> {
        let connection = connection(self.connection_name.as_ref())?;
        let database_size_in_gb = round2(database_size_in_mb(&connection).await? / 1000.0);
        let size = php_float(database_size_in_gb);

        let result = CheckResult::make()
            .meta(json!({ "database_size": database_size_in_gb }))
            .short_summary(format!("{size} GB"));

        Ok(if database_size_in_gb >= self.fail_when_size_above_gb {
            result.failed(format!(
                "Database size is {size} GB, which is above the threshold of {} GB",
                php_float(self.fail_when_size_above_gb)
            ))
        } else {
            result.ok()
        })
    }
}

/// Fails when a table is bigger than its maximum: `DatabaseTableSizeCheck`. Works on MySQL,
/// MariaDB, and PostgreSQL.
#[derive(Debug, Clone, Default)]
pub struct DatabaseTableSizeCheck {
    options: CheckOptions,
    connection_name: Option<String>,
    checking_tables: Vec<(String, i64)>,
}

impl DatabaseTableSizeCheck {
    pub fn new() -> Self {
        Self::default()
    }

    /// The connection to measure, the default connection otherwise: `connectionName($name)`.
    #[must_use]
    pub fn connection_name(mut self, connection_name: impl Into<String>) -> Self {
        self.connection_name = Some(connection_name.into());
        self
    }

    /// Fails when `name` is bigger than `max_size_in_mb`: `table($name, $maxSizeInMb)`.
    #[must_use]
    pub fn table(mut self, name: impl Into<String>, max_size_in_mb: i64) -> Self {
        let name = name.into();
        match self.checking_tables.iter_mut().find(|(table, _)| *table == name) {
            Some(entry) => entry.1 = max_size_in_mb,
            None => self.checking_tables.push((name, max_size_in_mb)),
        }
        self
    }
}

impl Check for DatabaseTableSizeCheck {
    fn options(&self) -> &CheckOptions {
        &self.options
    }

    fn options_mut(&mut self) -> &mut CheckOptions {
        &mut self.options
    }

    async fn run(&self) -> laravel::Result<CheckResult> {
        let mut table_sizes: Vec<(String, f64, i64)> = Vec::new();
        if !self.checking_tables.is_empty() {
            let connection = connection(self.connection_name.as_ref())?;
            for (table, max_size) in &self.checking_tables {
                table_sizes.push((table.clone(), table_size_in_mb(&connection, table).await?, *max_size));
            }
        }

        let meta: Map<String, Json> = table_sizes
            .iter()
            .map(|(name, actual_size, max_size)| {
                (
                    name.clone(),
                    json!({ "name": name, "actualSize": actual_size, "maxSize": max_size }),
                )
            })
            .collect();
        let result = CheckResult::make().meta(meta);

        let too_big_tables: Vec<String> = table_sizes
            .iter()
            .filter(|(_, actual_size, max_size)| *actual_size > *max_size as f64)
            .map(|(name, actual_size, _)| format!("`{name}` ({} MB)", php_float(*actual_size)))
            .collect();

        if too_big_tables.is_empty() {
            return Ok(result.ok().short_summary("Table sizes are ok"));
        }

        let message_start = if too_big_tables.len() == 1 {
            "This table is"
        } else {
            "These tables are"
        };

        Ok(result.failed(format!("{message_start} too big: {}", join_and(&too_big_tables))))
    }
}

/// `Collection::join(', ', ' and ')`.
pub(crate) fn join_and(items: &[String]) -> String {
    match items.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        Some((last, _)) => last.clone(),
        None => String::new(),
    }
}
