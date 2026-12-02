# Laravel Health for Laravel Rust

`laravel-health` is a port of [spatie/laravel-health](https://github.com/spatie/laravel-health) to [Laravel Rust](https://crates.io/crates/laravel-rust). It monitors the health of your application by registering checks: disk space, the database, the cache, the queues, the scheduler, debug mode, the environment, and any URL. It stores the results, and shows them on a page, as JSON, and in the console.

> [!NOTE]
> This is a community port maintained by [Rivervo](https://github.com/rivervo). It is not an official Spatie package. It follows spatie/laravel-health **1.42.0**: the same table and columns, the same settings and environment variables, the same commands, messages and JSON, with Rust naming. All credit for the design goes to [Spatie](https://spatie.be) and the package's contributors.
>
> Version 0.1 ports the core of the package. [Not yet ported](#not-yet-ported-planned-for-02) lists what follows in 0.2.

- [Installation](#installation)
- [Registering checks](#registering-checks)
- [Available checks](#available-checks)
- [Writing your own checks](#writing-your-own-checks)
- [Running the checks](#running-the-checks)
- [Viewing the results](#viewing-the-results)
- [Result stores](#result-stores)
- [Events](#events)
- [Configuration](#configuration)
- [Differences from spatie/laravel-health](#differences-from-spatielaravel-health)
- [Not yet ported (planned for 0.2)](#not-yet-ported-planned-for-02)
- [License](#license)

## Installation

```shell
cargo add laravel-health
```

Your application selects its database driver on `laravel-rust` as usual. When nothing else does, enable one of this crate's `sqlite`, `postgres`, or `mysql` features.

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

Frequencies: `cron`, `every_minute`, `every_two_minutes`, `every_three_minutes`, `every_four_minutes`, `every_five_minutes`, `every_ten_minutes`, `every_fifteen_minutes`, `every_thirty_minutes`, `hourly`, `hourly_at`, `every_two_hours` … `every_six_hours`, `daily`, `daily_at("13:00")`, `weekly`, and `monthly`, evaluated in UTC. A check that doesn't run is stored as `skipped`.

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

Schedule the heartbeats in your application:

```rust
#[schedule::tasks]
fn schedule(schedule: &mut Schedule) {
    schedule.command("health:check").every_minute();
    schedule.command("health:schedule-check-heartbeat").every_minute();
    schedule.command("health:queue-check-heartbeat").every_minute();
}
```

`fail_after_minutes` (PHP's `HasFailedAfter`) makes `QueueCheck` and `PingCheck` report a warning first and fail only after the problem has lasted that many minutes.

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

## Running the checks

```shell
laravel health:check
laravel health:check --do-not-store-results --fail-command-on-failing-check
laravel health:list
laravel health:list --fresh --fail-command-on-failing-check
laravel health:pause 300
laravel health:resume
```

`--fail-command-on-failing-check` exits with status 1 when a check fails, crashes, or warns. In code, `laravel_health::run_health_checks(RunOptions::default())` runs the checks and stores the results, as `Artisan::call(RunHealthChecksCommand::class)` does.

## Viewing the results

Register the endpoints you want in your routes:

```rust
route.get("/health", laravel_health::health_check_results);          // the HTML page
route.get("/health.json", laravel_health::health_check_json_results); // the results as JSON
route.get("/up", laravel_health::simple_health_check);               // {"healthy": true} or 503
```

The page shows the latest stored results; `?fresh` runs the checks first. The JSON endpoint and the simple endpoint run the checks before they respond when `always_send_fresh_results` is on (the default) or with `?fresh`. The JSON endpoint answers with `json_results_failure_status` (200 by default) when a check fails. Protect the endpoints with your own middleware as needed.

The page uses the package's stylesheet inline. Add your own with `Health::inline_stylesheet`, and override the views in `resources/views/vendor/health/` (`list.html`, `logo.html`, `status-indicator.html`).

## Result stores

`HealthConfig::result_stores` lists the stores, `[ResultStoreKind::Database]` by default:

- `Database` saves each run in `health_check_result_history_items`, one row per check with a shared `batch` UUID, on `HEALTH_DB_CONNECTION` (the default connection otherwise). `HealthCheckResultHistoryItem::prune()` deletes rows older than `keep_history_for_days` (5); schedule it, as you would schedule `model:prune` in PHP.
- `InMemory` keeps the latest run in the process's memory.

The first store is the one the endpoints and `health:list` read.

## Events

`CheckStartingEvent { check }` is dispatched before each check runs, and `CheckEndedEvent { check, result }` after it. Listen to them like any event.

## Configuration

Change `HealthConfig` in `with_config`:

| Field | PHP setting | Default |
| --- | --- | --- |
| `result_stores` | `result_stores` | `[Database]` |
| `db_connection` | `result_stores.*.connection` | `HEALTH_DB_CONNECTION` |
| `keep_history_for_days` | `result_stores.*.keep_history_for_days` | `5` |
| `schedule_heartbeat_url` | `schedule.heartbeat_url` | `SCHEDULE_HEARTBEAT_URL` |
| `theme` | `theme` | `light` |
| `json_results_failure_status` | `json_results_failure_status` | `200` |
| `always_send_fresh_results` | `oh_dear_endpoint.always_send_fresh_results` | `true` |
| `treat_skipped_as_failure` | `treat_skipped_as_failure` | `true` |

## Differences from spatie/laravel-health

- Checks are registered on `HealthServiceProvider` (or the `Health` service) rather than through the `Health` facade in a provider's `boot`. Duplicate names stop the application from booting.
- `if` is `if_`, as `if` is a Rust keyword. `getName`/`getLabel` are `get_name`/`get_label`; `name`/`label` set them.
- Laravel Rust has no translations, so texts are English only (the PHP package ships 20 languages).
- Laravel Rust's cache needs an expiration for every value: the heartbeats and `firstFailureAt` keys, stored forever in PHP, are stored for 10 years.
- Frequencies run in UTC, Laravel Rust's only scheduler time zone; `timezone()` isn't available.
- `health:list` prints its table with console markup instead of Termwind.
- The history table's connection: the migration creates the table on `HEALTH_DB_CONNECTION` when set, as the PHP migration does.
- There is no `model:prune` in Laravel Rust: call `HealthCheckResultHistoryItem::prune()` from your schedule.
- `health:pause`'s message is printed as a warning (PHP's `comment`).

## Not yet ported (planned for 0.2)

- Notifications on failure (mail, Slack, Microsoft Teams) and their throttling. `--no-notification` is accepted and has no effect yet.
- The `Cache` and `JsonFile` result stores.
- Checks: `DatabaseConnectionCountCheck`, `DatabaseSizeCheck`, `DatabaseTableSizeCheck`, `RedisCheck`, `RedisMemoryUsageCheck`, `BackupsCheck`, `MeilisearchCheck`, `FlareErrorOccurrenceCountCheck`, `ReverbCheck`.
- The Oh Dear endpoint (`oh_dear_endpoint.enabled`, `RequiresSecret`), the `RequiresSecretToken` middleware (`HEALTH_SECRET_TOKEN`), and `HealthMiddleware`'s `onTerminate`.
- The testing fakes (`FakeHealth`, `FakeCheck`, `FakeValues`).
- The remaining frequencies of `ManagesFrequencies` (weekdays, days of the week, twice daily, quarterly, yearly, and so on).

Left out because they have no Laravel Rust counterpart: `HorizonCheck` (Laravel Rust has no Horizon) and `OptimizedAppCheck` (a compiled binary has no config, route, or event caches to check). OPcache isn't a check in 1.42.0.

## License

The MIT License (MIT). See [LICENSE.md](LICENSE.md).
