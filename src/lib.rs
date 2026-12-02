//! Monitor the health of your Laravel Rust application by registering checks.
//!
//! A community port of [spatie/laravel-health](https://github.com/spatie/laravel-health) by
//! Rivervo, following its version 1.42.0. See the README for installation and usage.

extern crate self as laravel_health;

mod check;
pub mod checks;
pub mod commands;
mod config;
mod health;
mod http;
mod model;
pub mod notifications;
mod provider;
mod result;
mod runner;
mod stores;
pub mod testing;

#[doc(hidden)]
pub use check::ErasedCheck;
pub use check::{AnyCheck, Check, CheckExt, CheckOptions, IntoCondition, TerminatingRequest, TerminatingResponse};
pub use config::{HealthConfig, NotificationChannel, ResultStoreKind};
pub use health::{DuplicateCheckNamesFound, Health, result_store};
pub use http::{
    health_check_json_results, health_check_results, health_middleware, requires_secret, requires_secret_token,
    simple_health_check,
};
pub use model::HealthCheckResultHistoryItem;
pub use provider::{HEALTH_CSS, HealthServiceProvider};
pub use result::{CheckResult, Status};
pub use runner::{
    CheckDidNotComplete, CheckEndedEvent, CheckStartingEvent, PAUSE_CACHE_KEY, RunOptions, RunOutcome,
    run_health_checks,
};
pub use stores::{
    CacheHealthResultStore, DatabaseHealthResultStore, InMemoryHealthResultStore, JsonFileHealthResultStore,
    ResultStore, StoredCheckResult, StoredCheckResults,
};
pub use testing::{FakeCheck, FakeHealth, FakeValues};
