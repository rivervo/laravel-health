//! `HorizonCheck`. It needs the crate's `horizon` feature, which reads the master supervisors of
//! the `laravel-horizon` crate.

use laravel_horizon::repositories::supervisors::MasterSupervisorRepository;

use super::support::{FailedAfter, ping_url};
use crate::check::{Check, CheckOptions};
use crate::result::CheckResult;

/// Fails when Horizon isn't running, and warns when it's paused: `HorizonCheck`.
///
/// It reads the master supervisors that `laravel-horizon`'s `horizon` command reports to Redis.
/// When Horizon runs, it pings `heartbeat_url`, or `HORIZON_HEARTBEAT_URL` without one.
#[derive(Debug, Clone)]
pub struct HorizonCheck {
    options: CheckOptions,
    failed_after: FailedAfter,
    heartbeat_url: Option<String>,
    ping_timeout: u64,
    ping_retry_times: u32,
}

impl Default for HorizonCheck {
    fn default() -> Self {
        Self {
            options: CheckOptions::default(),
            failed_after: FailedAfter::new("health:checks"),
            heartbeat_url: None,
            ping_timeout: 3,
            ping_retry_times: 1,
        }
    }
}

impl HorizonCheck {
    pub fn new() -> Self {
        Self::default()
    }

    /// The URL to ping when Horizon runs, instead of `HORIZON_HEARTBEAT_URL`: `heartbeatUrl($url)`.
    #[must_use]
    pub fn heartbeat_url(mut self, url: impl Into<String>) -> Self {
        self.heartbeat_url = Some(url.into());
        self
    }

    /// How many seconds the ping may take, 3 by default: `pingTimeout($seconds)`.
    ///
    /// # Panics
    ///
    /// Panics when `seconds` is 0, as the PHP package throws.
    #[must_use]
    pub fn ping_timeout(mut self, seconds: u64) -> Self {
        assert!(seconds > 0, "Timeout must be a positive integer.");
        self.ping_timeout = seconds;
        self
    }

    /// `pingRetryTimes($times)`.
    #[must_use]
    pub fn ping_retry_times(mut self, times: u32) -> Self {
        self.ping_retry_times = times;
        self
    }

    /// Reports a warning until Horizon has been down for `minutes`: `failAfterMinutes($minutes)`.
    #[must_use]
    pub fn fail_after_minutes(mut self, minutes: i64) -> Self {
        self.failed_after.fail_after_minutes = minutes;
        self
    }

    /// The cache store of the first failure, the default store otherwise: `useCacheStore($name)`.
    #[must_use]
    pub fn use_cache_store(mut self, cache_store_name: impl Into<String>) -> Self {
        self.failed_after.cache_store_name = Some(cache_store_name.into());
        self
    }

    /// `getCacheStoreName()`.
    pub fn get_cache_store_name(&self) -> String {
        self.failed_after.cache_store_name()
    }

    #[must_use]
    pub fn cache_key_prefix(mut self, prefix: impl Into<String>) -> Self {
        self.failed_after.cache_key_prefix = prefix.into();
        self
    }

    /// `getCacheKey()`: `{prefix}:{slug of the name}:firstFailureAt`.
    pub fn get_cache_key(&self) -> String {
        self.failed_after.cache_key(&self.get_name())
    }
}

impl Check for HorizonCheck {
    fn options(&self) -> &CheckOptions {
        &self.options
    }

    fn options_mut(&mut self) -> &mut CheckOptions {
        &mut self.options
    }

    async fn run(&self) -> laravel::Result<CheckResult> {
        let Ok(horizon) = MasterSupervisorRepository::current() else {
            return Ok(CheckResult::make().failed("Horizon does not seem to be installed correctly."));
        };

        let master_supervisors = horizon.all().await?;
        let name = self.get_name();

        let Some(master_supervisor) = master_supervisors.first() else {
            let message = "Horizon is not running.";
            let result = self
                .failed_after
                .handle_failure(
                    &name,
                    CheckResult::make().warning(message),
                    CheckResult::make().failed(message),
                )
                .await?;

            return Ok(result.short_summary("Not running"));
        };

        if master_supervisor.status == "paused" {
            return Ok(CheckResult::make()
                .warning("Horizon is running, but the status is paused.")
                .short_summary("Paused"));
        }

        let heartbeat_url = self
            .heartbeat_url
            .clone()
            .or_else(|| crate::config::current().horizon_heartbeat_url);
        ping_url(heartbeat_url.as_deref(), self.ping_timeout, self.ping_retry_times).await;

        Ok(self.failed_after.handle_success(&name).await?.short_summary("Running"))
    }
}
