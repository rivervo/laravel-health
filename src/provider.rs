//! The service provider: `HealthServiceProvider`.

use std::sync::{Arc, Mutex};

use laravel::config::{Config, Env};
use laravel::container::{Container, Registrar};
use laravel::foundation::ServiceProvider;

use crate::check::{AnyCheck, Check};
use crate::health::Health;

laravel::db::migrations!(fn migrations = "database/migrations");

/// The stylesheet of the results page: `resources/dist/health.min.css`.
pub const HEALTH_CSS: &str = include_str!("../resources/dist/health.min.css");

/// Registers the configuration, the `Health` service with your checks, the views, the migration,
/// the commands, and the queue job.
///
/// ```ignore
/// use laravel_health::checks::{DatabaseCheck, UsedDiskSpaceCheck};
/// use laravel_health::{CheckExt, HealthServiceProvider};
///
/// Application::configure()
///     .with_providers(|providers| {
///         providers.add(
///             HealthServiceProvider::new()
///                 .check(UsedDiskSpaceCheck::new())
///                 .check(DatabaseCheck::new().every_five_minutes()),
///         );
///     })
/// ```
#[derive(Clone)]
pub struct HealthServiceProvider {
    checks: Arc<Mutex<Vec<AnyCheck>>>,
    registers_migrations: bool,
}

impl Default for HealthServiceProvider {
    fn default() -> Self {
        Self {
            checks: Arc::new(Mutex::new(Vec::new())),
            registers_migrations: true,
        }
    }
}

impl HealthServiceProvider {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a check: an entry of `Health::checks([...])`.
    #[must_use]
    pub fn check(self, check: impl Check) -> Self {
        self.checks.lock().expect("health provider lock").push(Arc::new(check));
        self
    }

    /// Registers checks of different types: `Health::checks([...])`.
    #[must_use]
    pub fn checks(self, checks: impl IntoIterator<Item = AnyCheck>) -> Self {
        self.checks.lock().expect("health provider lock").extend(checks);
        self
    }

    /// Doesn't register the migration of the `health_check_result_history_items` table, for an
    /// application that runs its own copy.
    #[must_use]
    pub fn ignore_migrations(mut self) -> Self {
        self.registers_migrations = false;
        self
    }
}

impl ServiceProvider for HealthServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        let health = Health::default();
        health.inline_stylesheet(HEALTH_CSS);
        app.instance(health);

        app.views().namespace("health", laravel::embed!("resources/views"));

        if self.registers_migrations {
            app.migrations().add(migrations());
        }

        app.discover(env!("CARGO_CRATE_NAME"));

        register_oh_dear_endpoint(app);

        #[cfg(feature = "horizon")]
        if app.config().section::<crate::HealthConfig>().silence_health_queue_job {
            silence_health_queue_job();
        }
    }

    async fn boot(&self, app: &Container) -> laravel::Result<()> {
        let checks = self.checks.lock().expect("health provider lock").clone();
        let health = app.resolve::<Health>().await?;

        health
            .checks(checks)
            .map_err(|error| laravel::Error::msg(error.to_string()))?;

        Ok(())
    }
}

/// `registerOhDearEndpoint()`: the JSON results at `oh_dear_url`, behind
/// [`requires_secret`](crate::requires_secret), when the endpoint is enabled and has a secret
/// and a URL.
fn register_oh_dear_endpoint(app: &mut Registrar) {
    let config = app.config().section::<crate::HealthConfig>().clone();

    if !config.oh_dear_endpoint_enabled
        || config.oh_dear_secret.as_deref().is_none_or(str::is_empty)
        || config.oh_dear_url.is_empty()
    {
        return;
    }

    app.routing().routes(move |route| {
        route
            .get(&config.oh_dear_url, crate::http::health_check_json_results)
            .middleware(crate::http::requires_secret);
    });
}

/// `silenceHealthQueueJob()`: hides `HealthQueueJob` among Horizon's completed jobs, through
/// `laravel-horizon`'s process-wide list of silenced jobs.
#[cfg(feature = "horizon")]
fn silence_health_queue_job() {
    laravel_horizon::silence_jobs([crate::checks::HEALTH_QUEUE_JOB_NAME]);
}
