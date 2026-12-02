//! The health checks' configuration section: `config/health.php` in the PHP package.

use laravel::config::Section;
use serde::{Deserialize, Serialize};

/// A result store that saves the results of the checks: a key of `health.result_stores`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResultStoreKind {
    /// Saves the results in the `health_check_result_history_items` table:
    /// `EloquentHealthResultStore`.
    Database,
    /// Keeps the latest results in the memory of the process: `InMemoryHealthResultStore`.
    InMemory,
}

/// The health checks' settings, read like `config/health.php`.
///
/// Change any field in your application's `with_config` callback:
///
/// ```ignore
/// use laravel_health::HealthConfig;
///
/// Application::configure()
///     .with_config(|config, _| {
///         let health = config.section_mut::<HealthConfig>();
///         health.keep_history_for_days = 10;
///         health.theme = "dark".to_owned();
///     })
/// ```
#[derive(Debug, Clone, Section)]
pub struct HealthConfig {
    /// The result stores, in order. The first one is the store the results page, the JSON
    /// endpoint, and `health:list` read. `health.result_stores`.
    #[section(default = vec![ResultStoreKind::Database])]
    pub result_stores: Vec<ResultStoreKind>,

    /// The database connection of the `Database` store, the default connection when `None`:
    /// `health.result_stores.EloquentHealthResultStore.connection`.
    #[env("HEALTH_DB_CONNECTION")]
    pub db_connection: Option<String>,

    /// How many days of history the `Database` store keeps when you prune it:
    /// `health.result_stores.EloquentHealthResultStore.keep_history_for_days`.
    #[section(default = 5)]
    pub keep_history_for_days: i64,

    /// The URL the schedule check pings when it succeeds: `health.schedule.heartbeat_url`.
    #[env("SCHEDULE_HEARTBEAT_URL")]
    pub schedule_heartbeat_url: Option<String>,

    /// The theme of the results page, `light` or `dark`: `health.theme`.
    #[section(default = "light".to_owned())]
    pub theme: String,

    /// The status code of the JSON endpoint when a check fails: `health.json_results_failure_status`.
    #[section(default = 200)]
    pub json_results_failure_status: u16,

    /// Whether the JSON and simple endpoints run the checks before they respond:
    /// `health.oh_dear_endpoint.always_send_fresh_results`.
    #[section(default = true)]
    pub always_send_fresh_results: bool,

    /// Whether a skipped check counts as a failure: `health.treat_skipped_as_failure`.
    #[section(default = true)]
    pub treat_skipped_as_failure: bool,
}

/// The health section of the application handling the current request, job, or command.
pub(crate) fn current() -> HealthConfig {
    laravel::config().section::<HealthConfig>().clone()
}
