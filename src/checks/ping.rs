use laravel::http::Method;
use laravel::http::client;
use laravel::time::ToSpan;

use super::support::FailedAfter;
use crate::check::{Check, CheckOptions};
use crate::result::CheckResult;

/// Fails when a URL doesn't respond successfully: `PingCheck`.
#[derive(Debug, Clone)]
pub struct PingCheck {
    options: CheckOptions,
    failed_after: FailedAfter,
    url: Option<String>,
    failure_message: Option<String>,
    timeout_ms: i64,
    retry_times: u32,
    method: String,
    headers: Vec<(String, String)>,
}

impl Default for PingCheck {
    fn default() -> Self {
        Self {
            options: CheckOptions::default(),
            failed_after: FailedAfter::new("health:checks:ping"),
            url: None,
            failure_message: None,
            timeout_ms: 1000,
            retry_times: 1,
            method: "GET".to_owned(),
            headers: Vec::new(),
        }
    }
}

impl PingCheck {
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn url(mut self, url: impl Into<String>) -> Self {
        self.url = Some(url.into());
        self
    }

    #[must_use]
    pub fn timeout(mut self, seconds: i64) -> Self {
        self.timeout_ms = seconds * 1000;
        self
    }

    #[must_use]
    pub fn timeout_ms(mut self, milliseconds: i64) -> Self {
        self.timeout_ms = milliseconds;
        self
    }

    #[must_use]
    pub fn method(mut self, method: impl Into<String>) -> Self {
        self.method = method.into();
        self
    }

    #[must_use]
    pub fn retry_times(mut self, times: u32) -> Self {
        self.retry_times = times;
        self
    }

    #[must_use]
    pub fn headers(mut self, headers: impl IntoIterator<Item = (impl Into<String>, impl Into<String>)>) -> Self {
        self.headers = headers
            .into_iter()
            .map(|(name, value)| (name.into(), value.into()))
            .collect();
        self
    }

    #[must_use]
    pub fn failure_message(mut self, failure_message: impl Into<String>) -> Self {
        self.failure_message = Some(failure_message.into());
        self
    }

    /// Reports a warning until the URL has failed for `minutes`: `failAfterMinutes($minutes)`.
    #[must_use]
    pub fn fail_after_minutes(mut self, minutes: i64) -> Self {
        self.failed_after.fail_after_minutes = minutes;
        self
    }

    #[must_use]
    pub fn use_cache_store(mut self, cache_store_name: impl Into<String>) -> Self {
        self.failed_after.cache_store_name = Some(cache_store_name.into());
        self
    }

    /// `getCacheKey()`.
    pub fn get_cache_key(&self) -> String {
        self.failed_after.cache_key(&self.get_name())
    }

    async fn reachable(&self, url: &str) -> bool {
        let Ok(method) = Method::from_bytes(self.method.to_uppercase().as_bytes()) else {
            return false;
        };

        let request = client::request(method, url)
            .headers(self.headers.clone())
            .timeout(self.timeout_ms.milliseconds())
            .retry(self.retry_times.max(1), 0.milliseconds());

        matches!(request.await, Ok(response) if response.successful())
    }
}

impl Check for PingCheck {
    fn options(&self) -> &CheckOptions {
        &self.options
    }

    fn options_mut(&mut self) -> &mut CheckOptions {
        &mut self.options
    }

    async fn run(&self) -> laravel::Result<CheckResult> {
        let Some(url) = &self.url else {
            return Ok(CheckResult::make()
                .failed("")
                .short_summary("When using the `PingCheck` you must call `url` to pass the URL you want to ping."));
        };

        let name = self.get_name();

        if !self.reachable(url).await {
            let warning = CheckResult::make()
                .warning("")
                .short_summary("Unreachable")
                .notification_message(
                    self.failure_message
                        .clone()
                        .unwrap_or_else(|| format!("Pinging {name} is failing.")),
                );
            let failed = CheckResult::make()
                .failed("")
                .short_summary("Unreachable")
                .notification_message(
                    self.failure_message
                        .clone()
                        .unwrap_or_else(|| format!("Pinging {name} failed.")),
                );

            return self.failed_after.handle_failure(&name, warning, failed).await;
        }

        Ok(self
            .failed_after
            .handle_success(&name)
            .await?
            .short_summary("Reachable"))
    }
}
