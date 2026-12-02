//! Result stores: `Spatie\Health\ResultStores`.

use std::sync::{Mutex, OnceLock};

use futures_util::future::BoxFuture;
use laravel::model::create;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};

use crate::model::HealthCheckResultHistoryItem;
use crate::result::{CheckResult, Status};

/// Saves the results of a run, and returns the latest ones: `ResultStore`.
pub trait ResultStore: Send + Sync {
    /// Saves the results of one run: `save($checkResults)`.
    fn save<'a>(&'a self, check_results: &'a [CheckResult]) -> BoxFuture<'a, laravel::Result<()>>;

    /// The results of the latest run, `None` before the first: `latestResults()`.
    fn latest_results(&self) -> BoxFuture<'_, laravel::Result<Option<StoredCheckResults>>>;
}

/// One stored result: `StoredCheckResult`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredCheckResult {
    pub name: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub notification_message: Option<String>,
    #[serde(default)]
    pub short_summary: String,
    #[serde(default)]
    pub status: String,
    #[serde(default = "empty_meta")]
    pub meta: Json,
}

fn empty_meta() -> Json {
    json!([])
}

impl StoredCheckResult {
    /// `StoredCheckResult::make($name)`.
    pub fn make(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            label: String::new(),
            notification_message: Some(String::new()),
            short_summary: String::new(),
            status: String::new(),
            meta: empty_meta(),
        }
    }

    fn from_result(result: &CheckResult) -> Self {
        Self {
            name: result.check_name.clone(),
            label: result.check_label.clone(),
            notification_message: Some(result.get_notification_message()),
            short_summary: result.get_short_summary(),
            status: result.status.as_str().to_owned(),
            meta: result.meta.clone(),
        }
    }
}

/// The results of one run: `StoredCheckResults`.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredCheckResults {
    pub finished_at: Timestamp,
    pub stored_check_results: Vec<StoredCheckResult>,
    ok_statuses: Vec<&'static str>,
}

impl StoredCheckResults {
    /// Results finished at `finished_at`, now without one.
    pub fn new(finished_at: Option<Timestamp>, check_results: Vec<StoredCheckResult>) -> Self {
        let treat_skipped_as_failure = laravel::config()
            .get::<crate::HealthConfig>()
            .is_none_or(|config| config.treat_skipped_as_failure);

        Self {
            finished_at: finished_at.unwrap_or_else(|| laravel::now().timestamp()),
            stored_check_results: check_results,
            ok_statuses: if treat_skipped_as_failure {
                vec![Status::Ok.as_str()]
            } else {
                vec![Status::Ok.as_str(), Status::Skipped.as_str()]
            },
        }
    }

    /// Reads results from their JSON, without duplicate names and sorted by label: `fromJson`.
    ///
    /// # Errors
    ///
    /// Fails when the JSON isn't valid.
    pub fn from_json(json: &str) -> laravel::Result<Self> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Properties {
            finished_at: i64,
            check_results: Vec<StoredCheckResult>,
        }

        let properties: Properties = serde_json::from_str(json)?;
        let mut results: Vec<StoredCheckResult> = Vec::new();
        for result in properties.check_results {
            if !results.iter().any(|existing| existing.name == result.name) {
                results.push(result);
            }
        }
        results.sort_by_key(|result| result.label.to_lowercase());

        Ok(Self::new(
            Some(
                Timestamp::from_second(properties.finished_at)
                    .map_err(|error| laravel::Error::msg(error.to_string()))?,
            ),
            results,
        ))
    }

    /// `addCheck($line)`.
    pub fn add_check(&mut self, line: StoredCheckResult) -> &mut Self {
        self.stored_check_results.push(line);
        self
    }

    /// `allChecksOk()`.
    pub fn all_checks_ok(&self) -> bool {
        !self.contains_failing_check()
    }

    /// Whether a result isn't ok (nor skipped, when skipped checks don't count as failures):
    /// `containsFailingCheck()`.
    pub fn contains_failing_check(&self) -> bool {
        self.stored_check_results
            .iter()
            .any(|line| !self.ok_statuses.contains(&line.status.as_str()))
    }

    /// `containsCheckWithStatus($statuses)`.
    pub fn contains_check_with_status(&self, statuses: &[Status]) -> bool {
        self.stored_check_results
            .iter()
            .any(|line| statuses.iter().any(|status| status.as_str() == line.status))
    }

    /// `toJson()`: `{"finishedAt": <unix seconds>, "checkResults": [...]}`.
    pub fn to_json(&self) -> String {
        json!({
            "finishedAt": self.finished_at.as_second(),
            "checkResults": self.stored_check_results,
        })
        .to_string()
    }

    fn from_results(results: &[CheckResult]) -> Self {
        Self::new(None, results.iter().map(StoredCheckResult::from_result).collect())
    }

    /// The results of a run, finished now, as the cache and JSON file stores save them.
    pub fn from_check_results(results: &[CheckResult]) -> Self {
        Self::from_results(results)
    }
}

/// Saves results in the `health_check_result_history_items` table: `EloquentHealthResultStore`.
///
/// Rows go to the `HEALTH_DB_CONNECTION` connection, or the default one.
#[derive(Debug, Clone, Copy, Default)]
pub struct DatabaseHealthResultStore;

impl ResultStore for DatabaseHealthResultStore {
    fn save<'a>(&'a self, check_results: &'a [CheckResult]) -> BoxFuture<'a, laravel::Result<()>> {
        Box::pin(on_health_connection(async move {
            let batch = laravel::str::uuid();
            for result in check_results {
                create!(HealthCheckResultHistoryItem {
                    check_name: result.check_name.clone(),
                    check_label: result.check_label.clone(),
                    status: result.status.as_str().to_owned(),
                    notification_message: Some(result.get_notification_message()),
                    short_summary: Some(result.get_short_summary()),
                    meta: result.meta.clone(),
                    batch: batch,
                    ended_at: result.ended_at.unwrap_or_else(|| laravel::now().timestamp()),
                })
                .await?;
            }
            Ok(())
        }))
    }

    fn latest_results(&self) -> BoxFuture<'_, laravel::Result<Option<StoredCheckResults>>> {
        Box::pin(on_health_connection(async {
            let Some(latest_item) = HealthCheckResultHistoryItem::query()
                .order_by(HealthCheckResultHistoryItem::created_at.desc())
                .order_by(HealthCheckResultHistoryItem::id.desc())
                .first()
                .await?
            else {
                return Ok(None);
            };

            let items = HealthCheckResultHistoryItem::query()
                .filter(HealthCheckResultHistoryItem::batch.eq(latest_item.batch))
                .order_by(HealthCheckResultHistoryItem::id.asc())
                .get()
                .await?;

            let results = items
                .into_iter()
                .map(|item| StoredCheckResult {
                    name: item.check_name,
                    label: item.check_label,
                    notification_message: item.notification_message,
                    short_summary: item.short_summary.unwrap_or_default(),
                    status: item.status,
                    meta: item.meta,
                })
                .collect();

            Ok(Some(StoredCheckResults::new(latest_item.created_at, results)))
        }))
    }
}

/// Runs `future` with the health connection as the default connection, when one is set.
pub(crate) async fn on_health_connection<T>(future: impl Future<Output = laravel::Result<T>>) -> laravel::Result<T> {
    match crate::config::current().db_connection {
        Some(connection) => laravel::db::using_connection(&connection, future).await,
        None => future.await,
    }
}

/// Keeps the latest results in the memory of the process: `InMemoryHealthResultStore`.
#[derive(Debug, Clone, Copy, Default)]
pub struct InMemoryHealthResultStore;

fn in_memory() -> &'static Mutex<Option<StoredCheckResults>> {
    static RESULTS: OnceLock<Mutex<Option<StoredCheckResults>>> = OnceLock::new();
    RESULTS.get_or_init(|| Mutex::new(None))
}

impl ResultStore for InMemoryHealthResultStore {
    fn save<'a>(&'a self, check_results: &'a [CheckResult]) -> BoxFuture<'a, laravel::Result<()>> {
        let results = StoredCheckResults::from_results(check_results);
        *in_memory().lock().expect("in-memory results lock") = Some(results);
        Box::pin(async { Ok(()) })
    }

    fn latest_results(&self) -> BoxFuture<'_, laravel::Result<Option<StoredCheckResults>>> {
        let results = in_memory().lock().expect("in-memory results lock").clone();
        Box::pin(async move { Ok(results) })
    }
}

/// Saves the latest results as JSON in a cache store: `CacheHealthResultStore`.
///
/// The store is `HealthConfig::cache_store` (the default store when `None`) and the key
/// `HealthConfig::cache_key` (`health:storeResults`). Laravel Rust's cache needs a lifetime for
/// every value, so the results are kept for 10 years, where the PHP package keeps them forever.
#[derive(Debug, Clone, Default)]
pub struct CacheHealthResultStore {
    /// The cache store, the default store when `None`.
    pub store: Option<String>,
    /// The cache key.
    pub cache_key: String,
}

impl CacheHealthResultStore {
    /// The store the configuration describes.
    pub fn from_config(config: &crate::HealthConfig) -> Self {
        Self {
            store: config.cache_store.clone(),
            cache_key: config.cache_key.clone(),
        }
    }
}

impl ResultStore for CacheHealthResultStore {
    fn save<'a>(&'a self, check_results: &'a [CheckResult]) -> BoxFuture<'a, laravel::Result<()>> {
        Box::pin(async move {
            let report = StoredCheckResults::from_results(check_results);

            crate::checks::support::cache_store(self.store.as_deref())?
                .put(&self.cache_key, report.to_json(), crate::checks::support::forever())
                .await
        })
    }

    fn latest_results(&self) -> BoxFuture<'_, laravel::Result<Option<StoredCheckResults>>> {
        Box::pin(async move {
            let json: Option<String> = crate::checks::support::cache_store(self.store.as_deref())?
                .get(&self.cache_key)
                .await?;

            match json.filter(|json| !json.is_empty()) {
                Some(json) => Ok(Some(StoredCheckResults::from_json(&json)?)),
                None => Ok(None),
            }
        })
    }
}

/// Saves the latest results as JSON in a file on a storage disk: `JsonFileHealthResultStore`.
///
/// The disk is `HealthConfig::json_file_disk` (the default disk when `None`) and the path
/// `HealthConfig::json_file_path` (`health.json`).
#[derive(Debug, Clone, Default)]
pub struct JsonFileHealthResultStore {
    /// The storage disk, the default disk when `None`.
    pub disk: Option<String>,
    /// The file's path on the disk.
    pub path: String,
}

impl JsonFileHealthResultStore {
    /// The store the configuration describes.
    pub fn from_config(config: &crate::HealthConfig) -> Self {
        Self {
            disk: config.json_file_disk.clone(),
            path: config.json_file_path.clone(),
        }
    }

    fn disk(&self) -> laravel::Result<laravel::storage::Disk> {
        match &self.disk {
            Some(disk) => laravel::storage::disk(disk),
            None => laravel::storage::disk(&laravel::config().filesystems.default),
        }
    }
}

impl ResultStore for JsonFileHealthResultStore {
    fn save<'a>(&'a self, check_results: &'a [CheckResult]) -> BoxFuture<'a, laravel::Result<()>> {
        Box::pin(async move {
            let contents = StoredCheckResults::from_results(check_results).to_json();
            let disk = self.disk()?;

            if disk.exists(&self.path).await? {
                disk.delete(&self.path).await?;
            }
            disk.put(&self.path, contents).await
        })
    }

    fn latest_results(&self) -> BoxFuture<'_, laravel::Result<Option<StoredCheckResults>>> {
        Box::pin(async move {
            let content = match async { self.disk()?.get(&self.path).await }.await {
                Ok(content) => Some(content),
                Err(error) => {
                    laravel::report(error);
                    None
                }
            };

            match content.filter(|content| !content.is_empty()) {
                Some(content) => Ok(Some(StoredCheckResults::from_json(&String::from_utf8_lossy(&content))?)),
                None => Ok(None),
            }
        })
    }
}
