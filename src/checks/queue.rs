use laravel::queue::{Attempt, Queueable, job};

use super::support::{FailedAfter, cache_store, forever, minutes_since};
use crate::check::{Check, CheckOptions};
use crate::result::{CheckResult, php_float, round2};

/// Fails when the queues stop processing jobs: `QueueCheck`.
///
/// Schedule `health:queue-check-heartbeat` every minute: it dispatches a [`HealthQueueJob`] on
/// each queue, which records a heartbeat in the cache. The check fails when a queue's latest
/// heartbeat is older than 5 minutes.
#[derive(Debug, Clone)]
pub struct QueueCheck {
    options: CheckOptions,
    failed_after: FailedAfter,
    cache_key: String,
    fail_when_test_job_takes_longer_than_minutes: i64,
    on_queues: Option<Vec<String>>,
}

impl Default for QueueCheck {
    fn default() -> Self {
        Self {
            options: CheckOptions::default(),
            failed_after: FailedAfter::new("health:checks"),
            cache_key: "health:checks:queue:latestHeartbeatAt".to_owned(),
            fail_when_test_job_takes_longer_than_minutes: 5,
            on_queues: None,
        }
    }
}

impl QueueCheck {
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn cache_key(mut self, cache_key: impl Into<String>) -> Self {
        self.cache_key = cache_key.into();
        self
    }

    #[must_use]
    pub fn fail_when_health_job_takes_longer_than_minutes(mut self, minutes: i64) -> Self {
        self.fail_when_test_job_takes_longer_than_minutes = minutes;
        self
    }

    /// `getHeartbeatCacheKey($queue)`: `{cache_key}.{queue}`.
    pub fn get_heartbeat_cache_key(&self, queue: &str) -> String {
        format!("{}.{queue}", self.cache_key)
    }

    /// The queues to check, without duplicates: `onQueue($queue)`.
    #[must_use]
    pub fn on_queue(mut self, queues: impl IntoIterator<Item = impl Into<String>>) -> Self {
        let mut unique: Vec<String> = Vec::new();
        for queue in queues {
            let queue = queue.into();
            if !unique.contains(&queue) {
                unique.push(queue);
            }
        }
        self.on_queues = Some(unique);
        self
    }

    /// The checked queues, the default connection's default queue otherwise: `getQueues()`.
    pub fn get_queues(&self) -> Vec<String> {
        if let Some(queues) = &self.on_queues {
            return queues.clone();
        }

        let config = laravel::config();
        let queue = config
            .queue
            .connections
            .get(&config.queue.default)
            .map_or_else(|| "default".to_owned(), |connection| connection.queue().to_owned());

        vec![queue]
    }

    /// Reports a warning until the check has failed for `minutes`: `failAfterMinutes($minutes)`.
    #[must_use]
    pub fn fail_after_minutes(mut self, minutes: i64) -> Self {
        self.failed_after.fail_after_minutes = minutes;
        self
    }

    /// The cache store of the heartbeats, the default store otherwise: `useCacheStore($name)`.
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
}

impl Check for QueueCheck {
    fn options(&self) -> &CheckOptions {
        &self.options
    }

    fn options_mut(&mut self) -> &mut CheckOptions {
        &mut self.options
    }

    async fn run(&self) -> laravel::Result<CheckResult> {
        let cache = cache_store(self.failed_after.cache_store_name.as_deref())?;
        let mut fails: Vec<String> = Vec::new();

        for queue in self.get_queues() {
            let last_heartbeat: Option<i64> = cache.get(&self.get_heartbeat_cache_key(&queue)).await?;

            let Some(last_heartbeat) = last_heartbeat.filter(|timestamp| *timestamp != 0) else {
                fails.push(format!("The `{queue}` queue did not run yet."));
                continue;
            };

            let minutes_ago = minutes_since(last_heartbeat);

            if minutes_ago > self.fail_when_test_job_takes_longer_than_minutes as f64 {
                fails.push(format!(
                    "The last run of the `{queue}` queue was more than {} minutes ago.",
                    php_float(round2(minutes_ago))
                ));
            }
        }

        let name = self.get_name();

        if !fails.is_empty() {
            let message = "Queue jobs running failed. Check meta for more information.";
            let result = self
                .failed_after
                .handle_failure(
                    &name,
                    CheckResult::make().warning(message),
                    CheckResult::make().failed(message),
                )
                .await?;

            return Ok(result.meta(fails));
        }

        self.failed_after.handle_success(&name).await
    }
}

/// The name `HealthQueueJob` is queued under, which `laravel-horizon` shows and silences.
pub const HEALTH_QUEUE_JOB_NAME: &str = "laravel_health::HealthQueueJob";

/// Records a queue's heartbeat for the [`QueueCheck`]: `HealthQueueJob`.
#[derive(Queueable)]
pub struct HealthQueueJob {
    pub cache_store: String,
    pub cache_key: String,
}

#[job(name = "laravel_health::HealthQueueJob")]
impl HealthQueueJob {
    async fn handle(self, attempt: &Attempt) -> laravel::Result<()> {
        laravel::cache::store(&self.cache_store)?
            .put(
                &format!("{}.{}", self.cache_key, attempt.queue()),
                laravel::now().timestamp().as_second(),
                forever(),
            )
            .await
    }
}

impl HealthQueueJob {
    /// The job for `check`.
    pub fn for_check(check: &QueueCheck) -> Self {
        Self {
            cache_store: check.get_cache_store_name(),
            cache_key: check.cache_key.clone(),
        }
    }
}
