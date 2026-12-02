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
    /// Saves the latest results as JSON in a cache store (`cache_store`, under `cache_key`):
    /// `CacheHealthResultStore`.
    Cache,
    /// Saves the latest results as JSON in a file (`json_file_path`) on a storage disk
    /// (`json_file_disk`): `JsonFileHealthResultStore`.
    JsonFile,
}

/// A channel the failure notification goes out on: an entry of
/// `health.notifications.notifications.CheckFailedNotification`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NotificationChannel {
    /// An email to `mail_to`.
    Mail,
    /// A Slack message to the `slack_webhook_url` incoming webhook.
    Slack,
    /// An Adaptive Card posted to the `teams_webhook_url` Microsoft Teams workflow.
    Teams,
}

impl NotificationChannel {
    /// The channel's name, which ends its throttle cache key: `mail`, `slack`, or `teams`.
    /// (The PHP package's Teams key ends with the class name of its `TeamsChannel`.)
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Mail => "mail",
            Self::Slack => "slack",
            Self::Teams => "teams",
        }
    }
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

    /// The cache store of the `Cache` result store, the default store when `None`:
    /// `health.result_stores.CacheHealthResultStore.store`.
    pub cache_store: Option<String>,

    /// The cache key of the `Cache` result store:
    /// `health.result_stores.CacheHealthResultStore.cacheKey`.
    #[section(default = "health:storeResults".to_owned())]
    pub cache_key: String,

    /// The storage disk of the `JsonFile` result store, the default disk when `None`:
    /// `health.result_stores.JsonFileHealthResultStore.disk`.
    pub json_file_disk: Option<String>,

    /// The path of the `JsonFile` result store's file on its disk:
    /// `health.result_stores.JsonFileHealthResultStore.path`.
    #[section(default = "health.json".to_owned())]
    pub json_file_path: String,

    /// Whether notifications are sent when checks report problems:
    /// `health.notifications.enabled`.
    #[env("HEALTH_NOTIFICATIONS_ENABLED", default = true)]
    pub notifications_enabled: bool,

    /// The channels of the failure notification:
    /// `health.notifications.notifications.CheckFailedNotification`.
    #[section(default = vec![NotificationChannel::Mail])]
    pub notification_channels: Vec<NotificationChannel>,

    /// For how many minutes after a notification on a channel no other one goes out on it, `0`
    /// to send every one: `health.notifications.throttle_notifications_for_minutes`.
    #[section(default = 60)]
    pub throttle_notifications_for_minutes: i64,

    /// The start of the cache keys that remember when each channel last sent a notification:
    /// `health.notifications.throttle_notifications_key`.
    #[section(default = "health:latestNotificationSentAt:".to_owned())]
    pub throttle_notifications_key: String,

    /// Whether only `failed` results are notified, warnings and others left out:
    /// `health.notifications.only_on_failure`.
    pub only_on_failure: bool,

    /// Where the email goes: `health.notifications.mail.to`. A comma separates several
    /// addresses in `HEALTH_TO_ADDRESS`.
    #[env("HEALTH_TO_ADDRESS", separator = ",")]
    pub mail_to: Vec<String>,

    /// The sender's address, the application's `MAIL_FROM_ADDRESS` when `None`:
    /// `health.notifications.mail.from.address`.
    pub mail_from_address: Option<String>,

    /// The sender's name, the application's `MAIL_FROM_NAME` when `None`:
    /// `health.notifications.mail.from.name`.
    pub mail_from_name: Option<String>,

    /// The Slack incoming webhook the Slack message goes to:
    /// `health.notifications.slack.webhook_url`.
    #[env("HEALTH_SLACK_WEBHOOK_URL", default = String::new())]
    pub slack_webhook_url: String,

    /// The channel the Slack message goes to, the webhook's own channel when `None`:
    /// `health.notifications.slack.channel`.
    pub slack_channel: Option<String>,

    /// The name the Slack message is posted under: `health.notifications.slack.username`.
    pub slack_username: Option<String>,

    /// The icon of the Slack message, an emoji such as `:ambulance:`:
    /// `health.notifications.slack.icon`.
    pub slack_icon: Option<String>,

    /// The Microsoft Teams Workflows webhook the Adaptive Card goes to:
    /// `health.notifications.teams.webhook_url`.
    #[env("HEALTH_TEAMS_WEBHOOK_URL", default = String::new())]
    pub teams_webhook_url: String,

    /// Whether the provider registers the Oh Dear endpoint: `health.oh_dear_endpoint.enabled`.
    pub oh_dear_endpoint_enabled: bool,

    /// The secret Oh Dear sends in the `oh-dear-health-check-secret` header:
    /// `health.oh_dear_endpoint.secret`.
    #[env("OH_DEAR_HEALTH_CHECK_SECRET")]
    pub oh_dear_secret: Option<String>,

    /// The path of the Oh Dear endpoint: `health.oh_dear_endpoint.url`.
    #[section(default = "/oh-dear-health-check-results".to_owned())]
    pub oh_dear_url: String,

    /// The token [`requires_secret_token`](crate::requires_secret_token) expects in the
    /// `X-Secret-Token` header, no token needed when `None`: `health.secret_token`.
    #[env("HEALTH_SECRET_TOKEN")]
    pub secret_token: Option<String>,

    /// Whether the provider silences [`HealthQueueJob`](crate::checks::HealthQueueJob) in
    /// `laravel-horizon`, so it doesn't show among completed jobs: `health.silence_health_queue_job`.
    /// It needs the `horizon` feature.
    #[section(default = true)]
    pub silence_health_queue_job: bool,

    /// The URL the Horizon check pings when Horizon runs: `health.horizon.heartbeat_url`.
    #[env("HORIZON_HEARTBEAT_URL")]
    pub horizon_heartbeat_url: Option<String>,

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
