//! `HasFailedAfter` and `Pingable`, the traits several checks share.

use laravel::cache::{self, Repository};
use laravel::http::client;
use laravel::str::Str;
use laravel::time::{Timestamp, ToSpan};

use crate::result::CheckResult;

/// How long values without an expiration stay in the cache. Laravel Rust's cache needs a
/// lifetime for every value, where the PHP package stores these forever.
pub(crate) fn forever() -> laravel::time::Span {
    3650.days()
}

/// The cache store `name`, or the default store.
pub(crate) fn cache_store(name: Option<&str>) -> laravel::Result<Repository> {
    match name {
        Some(name) => cache::store(name),
        None => cache::store(&laravel::config().cache.default),
    }
}

/// Minutes since a unix timestamp, with fractions, like Carbon 3's `diffInMinutes()`.
pub(crate) fn minutes_since(timestamp: i64) -> f64 {
    let now = laravel::now().timestamp();
    let then = Timestamp::from_second(timestamp).unwrap_or(now);
    (now.as_millisecond() - then.as_millisecond()) as f64 / 60_000.0
}

/// The settings of `HasFailedAfter`: a check reports a warning until it has failed for
/// `fail_after_minutes`.
#[derive(Debug, Clone)]
pub(crate) struct FailedAfter {
    pub fail_after_minutes: i64,
    pub cache_store_name: Option<String>,
    pub cache_key_prefix: String,
}

impl FailedAfter {
    pub fn new(cache_key_prefix: &str) -> Self {
        Self {
            fail_after_minutes: 0,
            cache_store_name: None,
            cache_key_prefix: cache_key_prefix.to_owned(),
        }
    }

    /// `getCacheStoreName()`.
    pub fn cache_store_name(&self) -> String {
        self.cache_store_name
            .clone()
            .unwrap_or_else(|| laravel::config().cache.default.clone())
    }

    /// `getCacheKey()`: `{prefix}:{slug of the name}:firstFailureAt`.
    pub fn cache_key(&self, check_name: &str) -> String {
        format!("{}:{}:firstFailureAt", self.cache_key_prefix, check_name.slug())
    }

    /// `handleFailure()`.
    pub async fn handle_failure(
        &self,
        check_name: &str,
        warning: CheckResult,
        failed: CheckResult,
    ) -> laravel::Result<CheckResult> {
        if self.fail_after_minutes <= 0 {
            return Ok(failed);
        }

        let cache = cache_store(self.cache_store_name.as_deref())?;
        let key = self.cache_key(check_name);
        let first_failure_at: Option<String> = cache.get(&key).await.unwrap_or(None);

        let Some(first_failure_at) = first_failure_at.and_then(|value| value.parse::<Timestamp>().ok()) else {
            cache
                .put(&key, laravel::now().timestamp().to_string(), forever())
                .await?;
            return Ok(warning);
        };

        let minutes = minutes_since(first_failure_at.as_second());

        Ok(if minutes >= self.fail_after_minutes as f64 {
            failed
        } else {
            warning
        })
    }

    /// `handleSuccess()`: forgets the first failure.
    pub async fn handle_success(&self, check_name: &str) -> laravel::Result<CheckResult> {
        cache_store(self.cache_store_name.as_deref())?
            .forget(&self.cache_key(check_name))
            .await?;

        Ok(CheckResult::make().ok())
    }
}

/// `Pingable::pingUrl()`: requests `url` and logs failures without failing the check.
pub(crate) async fn ping_url(url: Option<&str>, timeout_seconds: u64, retry_times: u32) {
    let Some(url) = url.filter(|url| !url.is_empty()) else {
        return;
    };

    if !is_valid_url(url) {
        tracing::error!("Invalid URL provided for health check ping: {url}");
        return;
    }

    let result = client::get(url)
        .timeout((timeout_seconds as i64).seconds())
        .retry(retry_times.max(1), 0.milliseconds())
        .await;

    if let Err(error) = result {
        tracing::error!("Failed to ping health check URL: {error}");
    }
}

/// `filter_var($url, FILTER_VALIDATE_URL)`, roughly: a scheme and a host.
fn is_valid_url(url: &str) -> bool {
    let Some((scheme, rest)) = url.split_once("://") else {
        return false;
    };

    !scheme.is_empty()
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        && !rest.is_empty()
        && !rest.starts_with('/')
        && !url.contains(char::is_whitespace)
}
