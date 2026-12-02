use super::support::{cache_store, minutes_since, ping_url};
use crate::check::{Check, CheckOptions};
use crate::result::{CheckResult, php_float, round2};

/// Fails when the scheduler stops running: `ScheduleCheck`.
///
/// Schedule `health:schedule-check-heartbeat` every minute: it records a heartbeat in the
/// cache. The check fails when the latest heartbeat is older than a minute. When it succeeds,
/// it pings `SCHEDULE_HEARTBEAT_URL`, if set.
#[derive(Debug, Clone)]
pub struct ScheduleCheck {
    options: CheckOptions,
    cache_key: String,
    cache_store_name: Option<String>,
    heartbeat_max_age_in_minutes: i64,
    ping_timeout: u64,
    ping_retry_times: u32,
}

impl Default for ScheduleCheck {
    fn default() -> Self {
        Self {
            options: CheckOptions::default(),
            cache_key: "health:checks:schedule:latestHeartbeatAt".to_owned(),
            cache_store_name: None,
            heartbeat_max_age_in_minutes: 1,
            ping_timeout: 3,
            ping_retry_times: 1,
        }
    }
}

impl ScheduleCheck {
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn use_cache_store(mut self, cache_store_name: impl Into<String>) -> Self {
        self.cache_store_name = Some(cache_store_name.into());
        self
    }

    /// `getCacheStoreName()`.
    pub fn get_cache_store_name(&self) -> String {
        self.cache_store_name
            .clone()
            .unwrap_or_else(|| laravel::config().cache.default.clone())
    }

    #[must_use]
    pub fn cache_key(mut self, cache_key: impl Into<String>) -> Self {
        self.cache_key = cache_key.into();
        self
    }

    #[must_use]
    pub fn heartbeat_max_age_in_minutes(mut self, minutes: i64) -> Self {
        self.heartbeat_max_age_in_minutes = minutes;
        self
    }

    /// `getCacheKey()`.
    pub fn get_cache_key(&self) -> &str {
        &self.cache_key
    }

    /// The timeout of the heartbeat URL's ping, 3 seconds by default: `pingTimeout($seconds)`.
    ///
    /// # Panics
    ///
    /// Panics when `seconds` is 0, as the PHP package throws: "Timeout must be a positive integer."
    #[must_use]
    pub fn ping_timeout(mut self, seconds: u64) -> Self {
        assert!(seconds > 0, "Timeout must be a positive integer.");
        self.ping_timeout = seconds;
        self
    }

    #[must_use]
    pub fn ping_retry_times(mut self, times: u32) -> Self {
        self.ping_retry_times = times;
        self
    }
}

impl Check for ScheduleCheck {
    fn options(&self) -> &CheckOptions {
        &self.options
    }

    fn options_mut(&mut self) -> &mut CheckOptions {
        &mut self.options
    }

    async fn run(&self) -> laravel::Result<CheckResult> {
        let result = CheckResult::make().ok();

        let last_heartbeat: Option<i64> = cache_store(self.cache_store_name.as_deref())?
            .get(&self.cache_key)
            .await?;

        let Some(last_heartbeat) = last_heartbeat.filter(|timestamp| *timestamp != 0) else {
            return Ok(result.failed("The schedule did not run yet."));
        };

        let minutes_ago = minutes_since(last_heartbeat);

        if minutes_ago > self.heartbeat_max_age_in_minutes as f64 {
            return Ok(result.failed(format!(
                "The last run of the schedule was more than {} minutes ago.",
                php_float(round2(minutes_ago))
            )));
        }

        let heartbeat_url = crate::config::current().schedule_heartbeat_url;
        ping_url(heartbeat_url.as_deref(), self.ping_timeout, self.ping_retry_times).await;

        Ok(result)
    }
}
