#![allow(dead_code)]

use laravel::foundation::ApplicationBuilder;
use laravel::testing::prelude::*;
use laravel_health::{Check, CheckOptions, CheckResult, HealthServiceProvider, Status};

pub fn configure_with(provider: HealthServiceProvider) -> ApplicationBuilder {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([("DATABASE_URL", "sqlite::memory:")])
        .with_providers(|providers| {
            providers.add(provider);
        })
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/health", laravel_health::health_check_results);
                route.get("/health.json", laravel_health::health_check_json_results);
                route.get("/up", laravel_health::simple_health_check);
            });
        })
        .refresh_database()
}

/// A check that returns the result it's given: the PHP tests' fake checks.
#[derive(Clone)]
pub struct FakeCheck {
    options: CheckOptions,
    status: Status,
    message: String,
}

impl FakeCheck {
    pub fn new(status: Status, message: &str) -> Self {
        Self {
            options: CheckOptions::default(),
            status,
            message: message.to_owned(),
        }
    }
}

impl Check for FakeCheck {
    fn options(&self) -> &CheckOptions {
        &self.options
    }

    fn options_mut(&mut self) -> &mut CheckOptions {
        &mut self.options
    }

    async fn run(&self) -> laravel::Result<CheckResult> {
        let result = CheckResult::make();
        Ok(match self.status {
            Status::Ok => result.ok_with(self.message.clone()),
            Status::Warning => result.warning(self.message.clone()),
            _ => result.failed(self.message.clone()),
        })
    }
}

/// A check whose `run` fails: `CrashingCheck`.
#[derive(Default)]
pub struct CrashingCheck {
    options: CheckOptions,
}

impl Check for CrashingCheck {
    fn options(&self) -> &CheckOptions {
        &self.options
    }

    fn options_mut(&mut self) -> &mut CheckOptions {
        &mut self.options
    }

    async fn run(&self) -> laravel::Result<CheckResult> {
        Err(laravel::Error::msg("This check will always crash"))
    }
}
