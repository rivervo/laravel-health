# Changelog

## Unreleased

## 0.7.0 — 2026-12-30

- Requires laravel-rust 0.7 (`laravel-rust = "0.7"`) and, with the `horizon` feature, laravel-horizon 0.6. There is no release of this crate for laravel-rust 0.6; it moves straight from laravel-rust 0.5 to 0.7. The result model names its table (`health_check_result_history_items`), and the crate uses none of the other APIs 0.6 and 0.7 changed, so there are no code changes. Applications follow the [laravel-rust upgrade guide](https://github.com/laravel/rust-framework/blob/v0.7.0/docs/upgrade.md).

## 0.6.0 — 2026-12-24

- Requires laravel-rust 0.5 (`laravel-rust = "0.5"`). The health checks use none of the APIs 0.5 changed (job dispatch returning `Option`, the removed `retry_on_lost_connection`, the new `locale` fields on `config::app::App`), so the code doesn't change. Applications follow the [laravel-rust upgrade guide](https://github.com/laravel/rust-framework/blob/v0.5.0/docs/upgrade.md).
- The `horizon` feature uses laravel-horizon 0.5 (`laravel-horizon = "0.5"`), the release for laravel-rust 0.5.
- Dependencies: tokio 1.55.0, libc 0.2.192, thiserror 2.0.24, uuid 1.30.0 (lockfile).

## 0.5.0 — 2026-12-17

- Requires laravel-rust 0.4 (`laravel-rust = "0.4"`). The health checks use none of the APIs 0.4 changed, so the code doesn't change. Thanks @MElkmeshi (#2). Applications follow the [laravel-rust upgrade guide](https://github.com/laravel/rust-framework/blob/v0.4.0/docs/upgrade.md).
- The `horizon` feature uses laravel-horizon 0.4 (`laravel-horizon = "0.4"`), the release for laravel-rust 0.4.
- Dependencies: tokio 1.54.2, indexmap 2.15 (lockfile).

## 0.4.0 — 2026-12-09

- Requires laravel-rust 0.3 (`laravel-rust = "0.3"`; unified database API without sqlx, CSRF mismatches answered with 403). The database checks and the migration use `laravel::db::Connection` instead of the removed `AnyConnection`.
- The `horizon` feature uses laravel-horizon 0.3 (`laravel-horizon = "0.3"`).
- Dependencies: `cronexpr` 1.7 -> 2.0 (#1); 2.0 only follows jiff 1's renames, matching is unchanged.

## 0.3.0 — 2026-12-04

- Requires laravel-rust 0.2 (`laravel-rust = "0.2"`): the provider declares its migrations with `laravel::db::migrations!` at module level, as 0.2 requires. See laravel-rust's upgrade guide for the application side (sticky connections by default, `first_or_create` / `update_or_create` read from the writer).
- The `horizon` feature uses laravel-horizon 0.2 (`laravel-horizon = "0.2"`).

## 0.2.1

- The results page's `<style>` tags (`Health::assets()`) and the Inter font's stylesheet `<link>` carry the request's Content Security Policy nonce (`laravel::view::csp_nonce()`, which laravel-csp sets) as `nonce="..."`, so a nonce-based policy no longer blocks them. Without a nonce, the page is unchanged.

## 0.2.0

Full parity with spatie/laravel-health 1.42.0, as far as Laravel Rust allows.

- Notifications on failure (`CheckFailedNotification` to `HealthNotifiable`) by mail, Slack, and Microsoft Teams, through Laravel Rust's notifications, throttled per channel like the PHP package. `--no-notification` now works.
- The `Cache` and `JsonFile` result stores.
- Checks: `DatabaseConnectionCountCheck`, `DatabaseSizeCheck`, `DatabaseTableSizeCheck`, `RedisCheck` and `RedisMemoryUsageCheck` (with the new `redis` feature), `HorizonCheck` (with the new `horizon` feature, on the `laravel-horizon` crate 0.1.2, which also silences `HealthQueueJob` as `silence_health_queue_job` does), `BackupsCheck`, `MeilisearchCheck`, `ReverbCheck`, and `FlareErrorOccurrenceCountCheck`.
- The Oh Dear endpoint (`oh_dear_endpoint_enabled`, `OH_DEAR_HEALTH_CHECK_SECRET`) with the `requires_secret` middleware, the `requires_secret_token` middleware (`HEALTH_SECRET_TOKEN`), and `health_middleware`, which calls the checks' new `on_terminate`.
- The testing fakes: `Health::fake` with `FakeHealth`, `FakeCheck`, and `FakeValues`.
- The remaining frequencies of `ManagesFrequencies` (seconds, odd hours, hour offsets, twice daily, weekdays and days of the week, `weekly_on`, `monthly_on`, `twice_monthly`, `last_day_of_month`, `quarterly`, `quarterly_on`, `yearly`, `yearly_on`, `days`), and `timezone`.
- PHP's float formatting (14 significant digits) in messages.

### Behaviour changes

- Notifications are on by default (`HEALTH_NOTIFICATIONS_ENABLED`, as in PHP), by mail to `HEALTH_TO_ADDRESS`. Without an address, no email goes out. Set `notifications_enabled = false` to keep 0.1's behaviour.
- `Check::on_terminate` is a new provided method, and `ErasedCheck` (hidden) has a new method. Checks written for 0.1 compile unchanged.

## 0.1.0

- Port of spatie/laravel-health 1.42.0: the core (checks, results, the database store, commands, endpoints, events).
