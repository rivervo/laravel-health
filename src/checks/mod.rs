//! The built-in checks: `Spatie\Health\Checks\Checks`.

mod backups;
mod database;
mod flare;
#[cfg(feature = "horizon")]
mod horizon;
mod meilisearch;
mod ping;
mod queue;
#[cfg(feature = "redis")]
mod redis;
mod reverb;
mod schedule;
pub(crate) mod support;

use laravel::db;
use laravel::process;
use laravel::time::ToSpan;
use serde_json::json;

use crate::check::{Check, CheckOptions};
use crate::result::CheckResult;

pub use backups::{BackupFile, BackupsCheck};
pub use database::{DatabaseConnectionCountCheck, DatabaseSizeCheck, DatabaseTableSizeCheck};
pub use flare::FlareErrorOccurrenceCountCheck;
#[cfg(feature = "horizon")]
pub use horizon::HorizonCheck;
pub use meilisearch::MeilisearchCheck;
pub use ping::PingCheck;
pub use queue::{HEALTH_QUEUE_JOB_NAME, HealthQueueJob, QueueCheck};
#[cfg(feature = "redis")]
pub use redis::{RedisCheck, RedisMemoryUsageCheck};
pub use reverb::ReverbCheck;
pub use schedule::ScheduleCheck;

/// Fails when the disk is almost full: `UsedDiskSpaceCheck`.
///
/// Reads the used percentage from `df -P`. Warns above 70% and fails above 90% by default.
#[derive(Debug, Clone)]
pub struct UsedDiskSpaceCheck {
    options: CheckOptions,
    warning_threshold: i64,
    error_threshold: i64,
    filesystem_name: Option<String>,
    fake_percentage: Option<i64>,
}

impl Default for UsedDiskSpaceCheck {
    fn default() -> Self {
        Self {
            options: CheckOptions::default(),
            warning_threshold: 70,
            error_threshold: 90,
            filesystem_name: None,
            fake_percentage: None,
        }
    }
}

impl UsedDiskSpaceCheck {
    pub fn new() -> Self {
        Self::default()
    }

    /// The path or filesystem `df` reports on, the working directory by default.
    #[must_use]
    pub fn filesystem_name(mut self, filesystem_name: impl Into<String>) -> Self {
        self.filesystem_name = Some(filesystem_name.into());
        self
    }

    #[must_use]
    pub fn warn_when_used_space_is_above_percentage(mut self, percentage: i64) -> Self {
        self.warning_threshold = percentage;
        self
    }

    #[must_use]
    pub fn fail_when_used_space_is_above_percentage(mut self, percentage: i64) -> Self {
        self.error_threshold = percentage;
        self
    }

    /// Reports `percentage` instead of asking `df`, for tests: `FakeUsedDiskSpaceCheck`.
    #[must_use]
    pub fn fake_disk_usage_percentage(mut self, percentage: i64) -> Self {
        self.fake_percentage = Some(percentage);
        self
    }

    async fn disk_usage_percentage(&self) -> laravel::Result<i64> {
        if let Some(percentage) = self.fake_percentage {
            return Ok(percentage);
        }

        let filesystem = self.filesystem_name.clone().unwrap_or_else(|| ".".to_owned());
        let result = process::run(["df", "-P", filesystem.as_str()]).await?;

        Ok(parse_df_percentage(&result.output()))
    }
}

/// The first `(\d*)%` of `df`'s output, as an integer: `(int) Regex::match('/(\d*)%/')`.
fn parse_df_percentage(output: &str) -> i64 {
    let Some(index) = output.find('%') else {
        return 0;
    };
    let digits: String = output[..index]
        .chars()
        .rev()
        .take_while(char::is_ascii_digit)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();

    digits.parse().unwrap_or(0)
}

impl Check for UsedDiskSpaceCheck {
    fn options(&self) -> &CheckOptions {
        &self.options
    }

    fn options_mut(&mut self) -> &mut CheckOptions {
        &mut self.options
    }

    async fn run(&self) -> laravel::Result<CheckResult> {
        let percentage = self.disk_usage_percentage().await?;

        let result = CheckResult::make()
            .meta(json!({ "disk_space_used_percentage": percentage }))
            .short_summary(format!("{percentage}%"));

        if percentage > self.error_threshold {
            return Ok(result.failed(format!("The disk is almost full ({percentage}% used).")));
        }

        if percentage > self.warning_threshold {
            return Ok(result.warning(format!("The disk is almost full ({percentage}% used).")));
        }

        Ok(result.ok())
    }
}

/// Fails when the application can't connect to the database: `DatabaseCheck`.
#[derive(Debug, Clone, Default)]
pub struct DatabaseCheck {
    options: CheckOptions,
    connection_name: Option<String>,
}

impl DatabaseCheck {
    pub fn new() -> Self {
        Self::default()
    }

    /// The connection to check, the default connection otherwise: `connectionName($name)`.
    #[must_use]
    pub fn connection_name(mut self, connection_name: impl Into<String>) -> Self {
        self.connection_name = Some(connection_name.into());
        self
    }
}

fn connection_name(name: Option<&String>) -> String {
    name.cloned()
        .unwrap_or_else(|| laravel::config().database.default.clone())
}

impl Check for DatabaseCheck {
    fn options(&self) -> &CheckOptions {
        &self.options
    }

    fn options_mut(&mut self) -> &mut CheckOptions {
        &mut self.options
    }

    async fn run(&self) -> laravel::Result<CheckResult> {
        let connection_name = connection_name(self.connection_name.as_ref());
        let result = CheckResult::make().meta(json!({ "connection_name": connection_name }));

        let connected: laravel::Result<()> = async {
            let connection = db::connection(&connection_name)?;
            db::query!(connection, "SELECT 1").statement().await?;
            Ok(())
        }
        .await;

        Ok(match connected {
            Ok(()) => result.ok(),
            Err(error) => result.failed(format!("Could not connect to the database: `{error}`")),
        })
    }
}

/// Fails when the application can't write to and read from the cache: `CacheCheck`.
#[derive(Debug, Clone, Default)]
pub struct CacheCheck {
    options: CheckOptions,
    driver: Option<String>,
}

impl CacheCheck {
    pub fn new() -> Self {
        Self::default()
    }

    /// The cache store to check, the default store otherwise: `driver($driver)`.
    #[must_use]
    pub fn driver(mut self, driver: impl Into<String>) -> Self {
        self.driver = Some(driver.into());
        self
    }

    async fn can_write_values_to_cache(driver: &str) -> laravel::Result<bool> {
        let expected_value = laravel::str::random(5);
        let cache_name = format!("laravel-health:check-{expected_value}");
        let store = laravel::cache::store(driver)?;

        store.put(&cache_name, &expected_value, 10.seconds()).await?;
        let actual_value: Option<String> = store.get(&cache_name).await?;
        store.forget(&cache_name).await?;

        Ok(actual_value.as_deref() == Some(expected_value.as_str()))
    }
}

impl Check for CacheCheck {
    fn options(&self) -> &CheckOptions {
        &self.options
    }

    fn options_mut(&mut self) -> &mut CheckOptions {
        &mut self.options
    }

    async fn run(&self) -> laravel::Result<CheckResult> {
        let driver = self
            .driver
            .clone()
            .unwrap_or_else(|| laravel::config().cache.default.clone());
        let result = CheckResult::make().meta(json!({ "driver": driver }));

        Ok(match Self::can_write_values_to_cache(&driver).await {
            Ok(true) => result.ok(),
            Ok(false) => result.failed("Could not set or retrieve an application cache value."),
            Err(error) => result.failed(format!("An exception occurred with the application cache: `{error}`")),
        })
    }
}

/// Fails when debug mode isn't what you expect, off by default: `DebugModeCheck`.
#[derive(Debug, Clone, Default)]
pub struct DebugModeCheck {
    options: CheckOptions,
    expected: bool,
}

impl DebugModeCheck {
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn expected_to_be(mut self, expected: bool) -> Self {
        self.expected = expected;
        self
    }
}

fn word(value: bool) -> &'static str {
    if value { "true" } else { "false" }
}

impl Check for DebugModeCheck {
    fn options(&self) -> &CheckOptions {
        &self.options
    }

    fn options_mut(&mut self) -> &mut CheckOptions {
        &mut self.options
    }

    async fn run(&self) -> laravel::Result<CheckResult> {
        let actual = laravel::config().app.debug;

        let result = CheckResult::make()
            .meta(json!({ "actual": actual, "expected": self.expected }))
            .short_summary(word(actual));

        Ok(if self.expected == actual {
            result.ok()
        } else {
            result.failed(format!(
                "The debug mode was expected to be `{}`, but actually was `{}`",
                word(self.expected),
                word(actual)
            ))
        })
    }
}

/// Fails when the environment isn't what you expect, `production` by default:
/// `EnvironmentCheck`.
#[derive(Debug, Clone)]
pub struct EnvironmentCheck {
    options: CheckOptions,
    expected_environment: String,
}

impl Default for EnvironmentCheck {
    fn default() -> Self {
        Self {
            options: CheckOptions::default(),
            expected_environment: "production".to_owned(),
        }
    }
}

impl EnvironmentCheck {
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn expect_environment(mut self, expected_environment: impl Into<String>) -> Self {
        self.expected_environment = expected_environment.into();
        self
    }
}

impl Check for EnvironmentCheck {
    fn options(&self) -> &CheckOptions {
        &self.options
    }

    fn options_mut(&mut self) -> &mut CheckOptions {
        &mut self.options
    }

    async fn run(&self) -> laravel::Result<CheckResult> {
        let actual_environment = laravel::config().app.env.as_str().to_owned();

        let result = CheckResult::make()
            .meta(json!({ "actual": actual_environment, "expected": self.expected_environment }))
            .short_summary(actual_environment.clone());

        Ok(if self.expected_environment == actual_environment {
            result.ok()
        } else {
            result.failed("The environment was expected to be `:expected`, but actually was `:actual`")
        })
    }
}

#[cfg(test)]
mod tests {
    use super::parse_df_percentage;

    #[test]
    fn it_reads_the_percentage_from_df() {
        let output = "Filesystem     1024-blocks      Used Available Capacity Mounted on\n\
                      /dev/sda1        102400000  51200000  51200000      50% /\n";

        assert_eq!(parse_df_percentage(output), 50);
        assert_eq!(parse_df_percentage("nothing"), 0);
    }
}
