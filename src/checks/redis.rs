//! The Redis checks: `RedisCheck` and `RedisMemoryUsageCheck`. They need the crate's `redis`
//! feature.

use laravel::redis;
use serde_json::json;

use crate::check::{Check, CheckOptions};
use crate::result::{CheckResult, php_float, round2};

/// Fails when the application can't reach Redis: `RedisCheck`.
#[derive(Debug, Clone)]
pub struct RedisCheck {
    options: CheckOptions,
    connection_name: String,
}

impl Default for RedisCheck {
    fn default() -> Self {
        Self {
            options: CheckOptions::default(),
            connection_name: "default".to_owned(),
        }
    }
}

impl RedisCheck {
    pub fn new() -> Self {
        Self::default()
    }

    /// The Redis connection to ping, `default` otherwise: `connectionName($name)`.
    #[must_use]
    pub fn connection_name(mut self, connection_name: impl Into<String>) -> Self {
        self.connection_name = connection_name.into();
        self
    }

    async fn ping_redis(&self) -> laravel::Result<String> {
        redis::connection(&self.connection_name)?
            .command::<String>("PING")
            .await
    }
}

impl Check for RedisCheck {
    fn options(&self) -> &CheckOptions {
        &self.options
    }

    fn options_mut(&mut self) -> &mut CheckOptions {
        &mut self.options
    }

    async fn run(&self) -> laravel::Result<CheckResult> {
        let result = CheckResult::make().meta(json!({ "connection_name": self.connection_name }));

        Ok(match self.ping_redis().await {
            Ok(_) => result.ok(),
            Err(error) => result.failed(format!("An exception occurred when connecting to Redis: `{error}`")),
        })
    }
}

/// Fails when Redis uses too much memory, 500 MB by default: `RedisMemoryUsageCheck`.
#[derive(Debug, Clone)]
pub struct RedisMemoryUsageCheck {
    options: CheckOptions,
    connection_name: String,
    warn_when_above_mb: Option<f64>,
    fail_when_above_mb: f64,
    fake_memory_usage_in_mb: Option<f64>,
}

impl Default for RedisMemoryUsageCheck {
    fn default() -> Self {
        Self {
            options: CheckOptions::default(),
            connection_name: "default".to_owned(),
            warn_when_above_mb: None,
            fail_when_above_mb: 500.0,
            fake_memory_usage_in_mb: None,
        }
    }
}

impl RedisMemoryUsageCheck {
    pub fn new() -> Self {
        Self::default()
    }

    /// The Redis connection to measure, `default` otherwise: `connectionName($name)`.
    #[must_use]
    pub fn connection_name(mut self, connection_name: impl Into<String>) -> Self {
        self.connection_name = connection_name.into();
        self
    }

    #[must_use]
    pub fn warn_when_above_mb(mut self, threshold_mb: f64) -> Self {
        self.warn_when_above_mb = Some(threshold_mb);
        self
    }

    #[must_use]
    pub fn fail_when_above_mb(mut self, threshold_mb: f64) -> Self {
        self.fail_when_above_mb = threshold_mb;
        self
    }

    /// Reports `megabytes` instead of asking Redis, for tests: the PHP tests' mocked
    /// `getMemoryUsageInMb`.
    #[must_use]
    pub fn fake_memory_usage_in_mb(mut self, megabytes: f64) -> Self {
        self.fake_memory_usage_in_mb = Some(megabytes);
        self
    }

    /// `getMemoryUsageInMb()`: `used_memory` of `INFO`, in megabytes, rounded to 2 decimals.
    async fn memory_usage_in_mb(&self) -> laravel::Result<f64> {
        if let Some(megabytes) = self.fake_memory_usage_in_mb {
            return Ok(megabytes);
        }

        let info: String = redis::connection(&self.connection_name)?.command("INFO").await?;

        Ok(round2(used_memory(&info) as f64 / 1024.0 / 1024.0))
    }
}

/// The `used_memory` line of `INFO`'s reply, `0` without one.
fn used_memory(info: &str) -> i64 {
    info.lines()
        .find_map(|line| line.trim().strip_prefix("used_memory:"))
        .and_then(|value| value.trim().parse().ok())
        .unwrap_or(0)
}

impl Check for RedisMemoryUsageCheck {
    fn options(&self) -> &CheckOptions {
        &self.options
    }

    fn options_mut(&mut self) -> &mut CheckOptions {
        &mut self.options
    }

    async fn run(&self) -> laravel::Result<CheckResult> {
        let memory_usage = self.memory_usage_in_mb().await?;
        let usage = php_float(memory_usage);

        let result = CheckResult::make()
            .short_summary(format!("{usage} MB used"))
            .meta(json!({
                "connection_name": self.connection_name,
                "memory_usage": memory_usage,
            }));

        let message = |threshold_type: &str, threshold: f64| {
            format!(
                "Redis memory usage is {usage} MB. The {threshold_type} threshold is {} MB.",
                php_float(threshold)
            )
        };

        if memory_usage >= self.fail_when_above_mb {
            return Ok(result.failed(message("fail", self.fail_when_above_mb)));
        }

        if let Some(warn_when_above_mb) = self.warn_when_above_mb.filter(|threshold| *threshold != 0.0)
            && memory_usage >= warn_when_above_mb
        {
            return Ok(result.warning(message("warning", warn_when_above_mb)));
        }

        Ok(result.ok())
    }
}

#[cfg(test)]
mod tests {
    use super::used_memory;

    #[test]
    fn it_reads_used_memory_from_info() {
        let info = "# Memory\r\nused_memory:1048576\r\nused_memory_human:1.00M\r\n";

        assert_eq!(used_memory(info), 1_048_576);
        assert_eq!(used_memory("# Server\r\n"), 0);
    }
}
