# Laravel Health for Laravel Rust

`laravel-health` is a port of [spatie/laravel-health](https://github.com/spatie/laravel-health) to [Laravel Rust](https://crates.io/crates/laravel-rust). It monitors the health of your application by registering checks: disk space, the database and its size, the cache, Redis, the queues, the scheduler, backups, debug mode, the environment, Meilisearch, Reverb, Flare, and any URL. It stores the results, shows them on a page, as JSON, to Oh Dear, and in the console, and notifies you by mail, Slack, or Microsoft Teams when something goes wrong.

> [!NOTE]
> This is a community port maintained by [Rivervo](https://github.com/rivervo). It is not an official Spatie package. It follows spatie/laravel-health **1.42.0**: the same table and columns, the same settings and environment variables, the same commands, messages and JSON, with Rust naming. All credit for the design goes to [Spatie](https://spatie.be) and the package's contributors.
>
>
> [Not ported](#not-ported) lists the few parts that Laravel Rust doesn't allow, and why.

- [Installation](#installation)
- [Registering checks](#registering-checks)
- [Available checks](#available-checks)
- [Writing your own checks](#writing-your-own-checks)
- [Running the checks](#running-the-checks)
- [Viewing the results](#viewing-the-results)
- [Result stores](#result-stores)
- [Notifications](#notifications)
- [Oh Dear](#oh-dear)
- [Events](#events)
- [Testing](#testing)
- [Configuration](#configuration)
- [Differences from spatie/laravel-health](#differences-from-spatielaravel-health)
- [Not ported](#not-ported)
- [License](#license)

## Installation

```shell
cargo add laravel-health
```

Your application selects its database driver on `laravel-rust` as usual. When nothing else does, enable one of this crate's `sqlite`, `postgres`, or `mysql` features. The Redis checks need the `redis` feature, and `HorizonCheck` the `horizon` feature, which reads Horizon's state from Rivervo's [`laravel-horizon`](https://crates.io/crates/laravel-horizon) crate:

```shell
cargo add laravel-health --features redis
cargo add laravel-health --features horizon
```

Register the provider, with your checks, in `src/app.rs`:

```rust
use laravel_health::checks::{CacheCheck, DatabaseCheck, DebugModeCheck, EnvironmentCheck, UsedDiskSpaceCheck};
use laravel_health::HealthServiceProvider;

Application::configure()
    .with_providers(|providers| {
        providers.add(
            HealthServiceProvider::new()
                .check(UsedDiskSpaceCheck::new())
                .check(DatabaseCheck::new())
                .check(CacheCheck::new())
                .check(DebugModeCheck::new())
                .check(EnvironmentCheck::new()),
        );
    })
```

The provider adds the migration of the `health_check_result_history_items` table, so run it:

```shell
laravel migrate
```

## Registering checks

`HealthServiceProvider::check` registers one check; `checks` takes several of different types, as `Health::checks([...])` does:

```rust
use std::sync::Arc;
use laravel_health::{AnyCheck, HealthServiceProvider};

HealthServiceProvider::new().checks([
    Arc::new(UsedDiskSpaceCheck::new()) as AnyCheck,
    Arc::new(DatabaseCheck::new()),
]);
```

At runtime, the `Health` service has `checks`, `check`, `clear_checks`, and `registered_checks`.

Each check has a name, by default its type's name without `Check` (`UsedDiskSpace`), and a label, by default the name in title case (`Used Disk Space`). Two checks must not share a name: give a second check of the same type its own with `name`. Import `CheckExt` for the methods every check has:

```rust
use laravel_health::CheckExt;

DatabaseCheck::new().connection_name("reporting").name("ReportingDatabase").label("Reporting DB");
```

### Running checks conditionally and on a schedule

`health:check` runs every check whose conditions hold and whose frequency is due:

```rust
UsedDiskSpaceCheck::new().every_five_minutes();
DebugModeCheck::new().if_(|| laravel::config().app.env.is_production());
EnvironmentCheck::new().unless(true);
DatabaseCheck::new().cron("*/10 * * * *");
```

The frequencies of Laravel's `ManagesFrequencies`:

- `cron`, `every_minute` … `every_thirty_minutes` (2, 3, 4, 5, 10, 15, 30), `hourly`, `hourly_at(17)`, `hourly_at_minutes([15, 45])`, `every_odd_hour(minute)`, `every_two_hours`, `every_three_hours`, `every_four_hours`, `every_six_hours` (and `every_two_hours_at(minute)` … for PHP's offset argument);
- `daily`, `daily_at("13:00")` (or `at`), `twice_daily(1, 13)`, `twice_daily_at(1, 13, 15)`;
- `weekdays`, `weekends`, `mondays` … `sundays`, `days("1,3")`, `on_days([1, 3])`, `weekly`, `weekly_on(1, "8:00")`;
- `monthly`, `monthly_on(4, "15:00")`, `twice_monthly(1, 16, "13:00")`, `last_day_of_month("15:00")`, `quarterly`, `quarterly_on(4, "14:00")`, `yearly`, `yearly_on(6, 1, "17:00")`;
- `every_second` … `every_thirty_seconds`, which run the check every minute, as they do in PHP.

Frequencies are evaluated in UTC, or in the time zone you pass to `timezone("Europe/Amsterdam")`. A check that doesn't run is stored as `skipped`.

## Available checks

All live in `laravel_health::checks`.

| Check | What it does |
| --- | --- |
| `UsedDiskSpaceCheck` | Reads `df -P`. Warns above 70%, fails above 90%: `warn_when_used_space_is_above_percentage`, `fail_when_used_space_is_above_percentage`, `filesystem_name`. |
| `DatabaseCheck` | Fails when the connection (`connection_name`, the default otherwise) can't run a query. |
| `CacheCheck` | Writes, reads, and forgets a value in a cache store (`driver`, the default otherwise). |
| `QueueCheck` | Fails when a queue's heartbeat is older than 5 minutes (`fail_when_health_job_takes_longer_than_minutes`). `on_queue([...])`, `use_cache_store`, `cache_key`, `fail_after_minutes`. Needs `health:queue-check-heartbeat` scheduled every minute. |
| `ScheduleCheck` | Fails when the scheduler's heartbeat is older than a minute (`heartbeat_max_age_in_minutes`). `use_cache_store`, `cache_key`; pings `SCHEDULE_HEARTBEAT_URL` on success. Needs `health:schedule-check-heartbeat` scheduled every minute. |
| `DebugModeCheck` | Fails when debug mode isn't `expected_to_be(..)`, off by default. |
| `EnvironmentCheck` | Fails when the environment isn't `expect_environment(..)`, `production` by default. |
| `PingCheck` | Fails when `url(..)` doesn't answer with a 2xx. `timeout`, `timeout_ms`, `method`, `retry_times`, `headers`, `failure_message`, `fail_after_minutes`. |
| `DatabaseConnectionCountCheck` | Fails above 50 connections (`fail_when_more_connections_than`), warns above `warn_when_more_connections_than` when set. MySQL, MariaDB, PostgreSQL. |
| `DatabaseSizeCheck` | Fails when the database is 1 GB or bigger (`fail_when_size_above_gb`). MySQL, MariaDB, PostgreSQL. |
| `DatabaseTableSizeCheck` | Fails when a table is bigger than its maximum: `table("users", 100)` (megabytes). MySQL, MariaDB, PostgreSQL. |
| `RedisCheck` | Fails when a Redis connection (`connection_name`, `default` otherwise) doesn't answer `PING`. Needs the `redis` feature. |
| `RedisMemoryUsageCheck` | Fails when Redis uses 500 MB or more (`fail_when_above_mb`), warns above `warn_when_above_mb` when set. Needs the `redis` feature. |
| `HorizonCheck` | Fails when `laravel-horizon` isn't running (no master supervisor), warns when it's paused, and pings `heartbeat_url` (or `HORIZON_HEARTBEAT_URL`) when it runs. `fail_after_minutes`, `use_cache_store`, `cache_key_prefix`, `ping_timeout`, `ping_retry_times`. Needs the `horizon` feature. |
| `BackupsCheck` | Checks backups: `located_at` (a glob of local files, or a directory with `on_disk`), `number_of_backups(min, max)`, `youngest_back_should_have_been_made_before`, `oldest_back_should_have_been_made_after`, `at_least_size_in_mb`, `only_check_size_on_first_and_last`, `parse_modified_format`. |
| `MeilisearchCheck` | Fails when Meilisearch's health endpoint (`url`, `http://127.0.0.1:7700/health` by default) doesn't report `available` or `running`. `timeout`, `token`. |
| `ReverbCheck` | Fails when the Reverb server of a broadcast connection (`connection_name`, `reverb` by default) doesn't list its channels. `timeout`. |
| `FlareErrorOccurrenceCountCheck` | Warns above 500 and fails above 1000 errors received by Flare in the past 60 minutes. `project_id`, `api_token`, `period_in_minutes`, `warn_when_more_errors_received_than`, `fail_when_more_errors_received_than`. |

The database size checks run on the check's connection (`connection_name`, the default otherwise); on SQLite they crash with `The database driver `sqlite` is not supported by this package.`, as in PHP.

`BackupsCheck` works with [`laravel-backup`](https://crates.io/crates/laravel-backup), which stores its zips in a directory named after the backup on each of its disks, named after the date:

```rust
BackupsCheck::new()
    .on_disk("local")
    .located_at("my-app")
    .parse_modified_format("Y-m-d-H-i-s")
    .youngest_back_should_have_been_made_before(laravel::now().timestamp().minus(1.day()))
    .at_least_size_in_mb(20);
```

`parse_modified_format` takes PHP's date format, as `Carbon::createFromFormat` does: `d j m n Y y H G h g i s A a U`, `\` escapes, `!`, and `|`.

Schedule the heartbeats in your application:

```rust
#[schedule::tasks]
fn schedule(schedule: &mut Schedule) {
    schedule.command("health:check").every_minute();
    schedule.command("health:schedule-check-heartbeat").every_minute();
    schedule.command("health:queue-check-heartbeat").every_minute();
}
```

`fail_after_minutes` (PHP's `HasFailedAfter`) makes `QueueCheck`, `PingCheck`, and `HorizonCheck` report a warning first and fail only after the problem has lasted that many minutes.

## Writing your own checks

A check holds `CheckOptions` and implements `run`. An error from `run` marks the check as `crashed`:

```rust
use laravel_health::{Check, CheckOptions, CheckResult};
use serde_json::json;

#[derive(Default)]
pub struct UsersCheck {
    options: CheckOptions,
}

impl Check for UsersCheck {
    fn options(&self) -> &CheckOptions { &self.options }
    fn options_mut(&mut self) -> &mut CheckOptions { &mut self.options }

    async fn run(&self) -> laravel::Result<CheckResult> {
        let count = User::query().count().await?;

        let result = CheckResult::make()
            .meta(json!({ "count": count }))
            .short_summary(format!("{count} users"));

        Ok(if count == 0 { result.failed("There are no users, only :count.") } else { result.ok() })
    }
}
```

`CheckResult` has `ok()`, `warning(..)`, `failed(..)`, `short_summary`, `notification_message`, `meta`, and `append_meta`. `:key` placeholders in the message are replaced with the scalar values of `meta`, as `trans()` does.

A check that measures requests implements `on_terminate`, which [`health_middleware`](#viewing-the-results) calls for every registered check once the response is on its way:

```rust
async fn on_terminate(&self, request: &TerminatingRequest, response: &TerminatingResponse) {
    // Count `response.status`, time `request.uri`, ...
}
```

## Running the checks

```shell
laravel health:check
laravel health:check --do-not-store-results --fail-command-on-failing-check
laravel health:list
laravel health:list --fresh --fail-command-on-failing-check
laravel health:pause 300
laravel health:resume
```

`--fail-command-on-failing-check` exits with status 1 when a check fails, crashes, or warns. `--no-notification` doesn't send the [notification](#notifications). In code, `laravel_health::run_health_checks(RunOptions::default())` runs the checks and stores the results, as `Artisan::call(RunHealthChecksCommand::class)` does.

## Viewing the results

Register the endpoints you want in your routes:

```rust
route.get("/health", laravel_health::health_check_results);          // the HTML page
route.get("/health.json", laravel_health::health_check_json_results); // the results as JSON
route.get("/up", laravel_health::simple_health_check);               // {"healthy": true} or 503
```

The page shows the latest stored results; `?fresh` runs the checks first. The JSON endpoint and the simple endpoint run the checks before they respond when `always_send_fresh_results` is on (the default) or with `?fresh`. The JSON endpoint answers with `json_results_failure_status` (200 by default) when a check fails.

`requires_secret_token` (PHP's `RequiresSecretToken`) lets requests through only with `HEALTH_SECRET_TOKEN` in their `X-Secret-Token` header, when the token is set:

```rust
route.get("/health.json", laravel_health::health_check_json_results)
    .middleware(laravel_health::requires_secret_token);
```

`health_middleware` (PHP's `HealthMiddleware`) calls `on_terminate` of every check after the response; add it to the routes your checks measure.

The page uses the package's stylesheet inline. Add your own with `Health::inline_stylesheet`, and override the views in `resources/views/vendor/health/` (`list.html`, `logo.html`, `status-indicator.html`).

When the request has a Content Security Policy nonce, the page's `<style>` tags and the Inter font's stylesheet `<link>` carry it as `nonce="..."` (as Laravel's Vite helper does for stylesheets); without one, they have no `nonce` attribute. The nonce is Laravel Rust's per-request [`laravel::view::csp_nonce()`](https://docs.rs/laravel-rust/latest/laravel/view/fn.csp_nonce.html), which [laravel-csp](https://crates.io/crates/laravel-csp)'s middleware sets, or `laravel::view::use_csp_nonce(..)` in your own middleware. The PHP package has no nonce setting. As in PHP, the page loads the Inter font from `rsms.me`, so allow that host in `font-src`.

## Result stores

`HealthConfig::result_stores` lists the stores, `[ResultStoreKind::Database]` by default:

- `Database` saves each run in `health_check_result_history_items`, one row per check with a shared `batch` UUID, on `HEALTH_DB_CONNECTION` (the default connection otherwise). `HealthCheckResultHistoryItem::prune()` deletes rows older than `keep_history_for_days` (5); schedule it, as you would schedule `model:prune` in PHP.
- `InMemory` keeps the latest run in the process's memory.
- `Cache` keeps the latest run as JSON in the cache store `cache_store` (the default store when `None`), under `cache_key` (`health:storeResults`).
- `JsonFile` keeps the latest run as JSON in the file `json_file_path` (`health.json`) on the storage disk `json_file_disk` (the default disk when `None`).

The first store is the one the endpoints and `health:list` read.

## Notifications

When a check has a problem, `health:check` (and the endpoints that run the checks) sends `CheckFailedNotification` with every result that has a notification message, to `HealthNotifiable`, the addresses and webhooks of the configuration. It goes by mail by default; choose the channels in `notification_channels`:

```rust
use laravel_health::{HealthConfig, NotificationChannel};

.with_config(|config, _| {
    let health = config.section_mut::<HealthConfig>();
    health.notification_channels = vec![NotificationChannel::Mail, NotificationChannel::Slack, NotificationChannel::Teams];
})
```

- **Mail** goes to `HEALTH_TO_ADDRESS` (`mail_to`; a comma separates several addresses), from `mail_from_address` and `mail_from_name`, or the application's `MAIL_FROM_*`. Subject: "Some of the health checks on <APP_NAME> have failed".
- **Slack** posts to the incoming webhook `HEALTH_SLACK_WEBHOOK_URL`, with a colored attachment per result, and `slack_channel`, `slack_username`, and `slack_icon` when set: the payload of Laravel's `SlackWebhookChannel`.
- **Microsoft Teams** posts an Adaptive Card to the Workflows webhook `HEALTH_TEAMS_WEBHOOK_URL`.

A channel without a route (no address, an empty webhook URL) sends nothing. Each channel is throttled: after a notification, the next one on that channel waits `throttle_notifications_for_minutes` (60; `0` sends every one), remembered in the cache under `throttle_notifications_key` + the channel. `only_on_failure` leaves out warnings and crashes. `HEALTH_NOTIFICATIONS_ENABLED=false` turns notifications off.

## Oh Dear

Turn on `oh_dear_endpoint_enabled` and set `OH_DEAR_HEALTH_CHECK_SECRET`, and the provider registers the JSON endpoint at `oh_dear_url` (`/oh-dear-health-check-results`), outside the `web` and `api` groups, behind `requires_secret`, which answers 403 unless the `oh-dear-health-check-secret` header holds the secret. Enter the URL and the secret in Oh Dear's Application Health settings.

## Events

`CheckStartingEvent { check }` is dispatched before each check runs, and `CheckEndedEvent { check, result }` after it. Listen to them like any event.

## Testing

`Health::fake` (PHP's `Health::fake([...])`) replaces the registered checks of some types with `FakeCheck`s that return the result you give, and keeps the others:

```rust
use laravel_health::checks::{DatabaseCheck, UsedDiskSpaceCheck};
use laravel_health::{CheckResult, FakeCheck, FakeHealth, Health};

laravel::resolve::<Health>().await?.fake(
    FakeHealth::new()
        .check::<DatabaseCheck>(CheckResult::make().failed("We're down!"))
        // `Some(false)`: the check doesn't run, `None`: it keeps its own conditions.
        .check::<UsedDiskSpaceCheck>(FakeCheck::result(CheckResult::make().ok(), Some(false)))
        .check_with(|check: &PingCheck| CheckResult::make().warning(check.get_label())),
);
```

The package's own tests run on SQLite. The tests against MySQL and Redis are ignored; run them with `cargo test --features mysql,horizon -- --include-ignored`, `HEALTH_TEST_MYSQL_URL` (`mysql://root:secret@127.0.0.1:3397/health` by default), and `HEALTH_TEST_REDIS_URL` (`redis://127.0.0.1:6399`).

## Configuration

Change `HealthConfig` in `with_config`:

| Field | PHP setting | Default |
| --- | --- | --- |
| `result_stores` | `result_stores` | `[Database]` |
| `db_connection` | `result_stores.*.connection` | `HEALTH_DB_CONNECTION` |
| `keep_history_for_days` | `result_stores.*.keep_history_for_days` | `5` |
| `cache_store`, `cache_key` | `CacheHealthResultStore.store`, `.cacheKey` | default store, `health:storeResults` |
| `json_file_disk`, `json_file_path` | `JsonFileHealthResultStore.disk`, `.path` | default disk, `health.json` |
| `notifications_enabled` | `notifications.enabled` | `HEALTH_NOTIFICATIONS_ENABLED`, `true` |
| `notification_channels` | `notifications.notifications` | `[Mail]` |
| `throttle_notifications_for_minutes` | `notifications.throttle_notifications_for_minutes` | `60` |
| `throttle_notifications_key` | `notifications.throttle_notifications_key` | `health:latestNotificationSentAt:` |
| `only_on_failure` | `notifications.only_on_failure` | `false` |
| `mail_to` | `notifications.mail.to` | `HEALTH_TO_ADDRESS` |
| `mail_from_address`, `mail_from_name` | `notifications.mail.from` | `MAIL_FROM_ADDRESS`, `MAIL_FROM_NAME` |
| `slack_webhook_url` | `notifications.slack.webhook_url` | `HEALTH_SLACK_WEBHOOK_URL` |
| `slack_channel`, `slack_username`, `slack_icon` | `notifications.slack.*` | `None` |
| `teams_webhook_url` | `notifications.teams.webhook_url` | `HEALTH_TEAMS_WEBHOOK_URL` |
| `oh_dear_endpoint_enabled` | `oh_dear_endpoint.enabled` | `false` |
| `oh_dear_secret` | `oh_dear_endpoint.secret` | `OH_DEAR_HEALTH_CHECK_SECRET` |
| `oh_dear_url` | `oh_dear_endpoint.url` | `/oh-dear-health-check-results` |
| `secret_token` | `secret_token` | `HEALTH_SECRET_TOKEN` |
| `horizon_heartbeat_url` | `horizon.heartbeat_url` | `HORIZON_HEARTBEAT_URL` |
| `silence_health_queue_job` | `silence_health_queue_job` | `true` (needs the `horizon` feature) |
| `schedule_heartbeat_url` | `schedule.heartbeat_url` | `SCHEDULE_HEARTBEAT_URL` |
| `theme` | `theme` | `light` |
| `json_results_failure_status` | `json_results_failure_status` | `200` |
| `always_send_fresh_results` | `oh_dear_endpoint.always_send_fresh_results` | `true` |
| `treat_skipped_as_failure` | `treat_skipped_as_failure` | `true` |

## Differences from spatie/laravel-health

- Checks are registered on `HealthServiceProvider` (or the `Health` service) rather than through the `Health` facade in a provider's `boot`. Duplicate names stop the application from booting.
- `if` is `if_`, as `if` is a Rust keyword. `getName`/`getLabel` are `get_name`/`get_label`; `name`/`label` set them.
- Laravel Rust has no translations, so texts are English only (the PHP package ships 20 languages).
- Laravel Rust's cache needs an expiration for every value: the heartbeats, the `firstFailureAt` keys, the notification throttle, and the `Cache` store's results, stored forever in PHP, are stored for 10 years.
- Frequencies run in UTC unless you call `timezone(..)`. `last_day_of_month` reads the current month in UTC, Laravel Rust's application time zone. PHP's optional offset arguments are separate methods (`every_two_hours_at`, `twice_daily_at`, `hourly_at_minutes`, `on_days`).
- `health:list` prints its table with console markup instead of Termwind.
- The history table's connection: the migration creates the table on `HEALTH_DB_CONNECTION` when set, as the PHP migration does.
- There is no `model:prune` in Laravel Rust: call `HealthCheckResultHistoryItem::prune()` from your schedule.
- `health:pause`'s message is printed as a warning (PHP's `comment`).
- Notifications: the notifiable and the notification class can't be swapped by class name in the configuration (`notifications.notifiable`, the key of `notifications.notifications`); `CheckFailedNotification` and `HealthNotifiable` are the ones used. The email uses Laravel Rust's mail layout with the same heading, text, and list as PHP's Markdown mail. Slack goes through the package's own `SlackWebhook` channel, which posts the payload of Laravel's `SlackWebhookChannel` (Laravel Rust's Slack messages are Block Kit, without attachment colors); `slack_icon` is always sent as `icon_emoji`, as PHP's `from($username, $icon)` does. The Teams throttle key ends with `teams` (PHP's ends with the class name of its `TeamsChannel`). Several `mail_to` addresses receive one email together.
- The `Cache` store uses the default cache store when `cache_store` is `None` (PHP defaults to `file`, which Laravel Rust doesn't have).
- The database size checks read the database's name with `DATABASE()` (MySQL) and `current_database()` (PostgreSQL), where PHP reads it from the connection's configuration; PostgreSQL's table size casts the name with `::regclass`.
- `ReverbCheck` reads Laravel Rust's Reverb connection (`app_id`, `key`, `secret`, `endpoint`) and signs the request itself, as Pusher's PHP client does; the message for a missing host still names `options.host`. `timeout` panics below 1 second (PHP throws).
- `MeilisearchCheck`'s label is always its name, as in PHP.
- `BackupsCheck` takes `Timestamp`s for its dates and `Option`s for `number_of_backups`; a disk's listing is read file by file (PHP reads sizes and dates from one listing).
- `silence_health_queue_job` silences `laravel_health::HealthQueueJob` through `laravel-horizon`'s process-wide `silence_jobs` list (PHP adds it to `horizon.silenced`), so it applies to every application in the process once one has registered it.
- `HorizonCheck` reads `laravel-horizon`'s master supervisors. It reports "Horizon does not seem to be installed correctly." when Horizon's Redis connection isn't configured (PHP: when Horizon's repository can't be resolved).
- `RedisMemoryUsageCheck` reads `used_memory` from `INFO`; `fake_memory_usage_in_mb` stands in for the PHP tests' fake check.

## Not ported

- `OptimizedAppCheck`: a compiled binary has no config, route, or event caches to check. (OPcache isn't a check in 1.42.0.)
- `between` and `unlessBetween` of `ManagesFrequencies`: on a PHP check they return Laravel's conditional proxy rather than the check, so they don't work there either.
- Translations: Laravel Rust has no localization, so texts are English only (the PHP package ships 20 languages).

## License

The MIT License (MIT). See [LICENSE.md](LICENSE.md).
