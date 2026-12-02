mod common;

use std::sync::atomic::{AtomicUsize, Ordering};

use common::{FakeCheck, configure_with};
use laravel::testing::prelude::*;
use laravel_health::{
    Check, CheckExt, CheckOptions, CheckResult, HealthConfig, HealthServiceProvider, Status, TerminatingRequest,
    TerminatingResponse,
};

fn create_with_oh_dear() -> Application {
    configure_with(HealthServiceProvider::new().check(FakeCheck::new(Status::Ok, "").name("Fine")))
        .with_config(|config, _| {
            let health = config.section_mut::<HealthConfig>();
            health.oh_dear_endpoint_enabled = true;
            health.oh_dear_secret = Some("my-secret".to_owned());
        })
        .create()
}

#[laravel::test(app = create_with_oh_dear)]
async fn the_oh_dear_endpoint_needs_the_secret(app: Application) {
    app.get("/oh-dear-health-check-results").await.assert_status(403);

    app.get("/oh-dear-health-check-results")
        .header("oh-dear-health-check-secret", "wrong")
        .await
        .assert_status(403);

    let response = app
        .get("/oh-dear-health-check-results")
        .header("oh-dear-health-check-secret", "my-secret")
        .await;
    response.assert_ok().assert_header("content-type", "application/json");
    assert!(response.text().contains("\"name\":\"Fine\""));
}

fn create_without_secret() -> Application {
    configure_with(HealthServiceProvider::new())
        .with_config(|config, _| {
            config.section_mut::<HealthConfig>().oh_dear_endpoint_enabled = true;
        })
        .create()
}

#[laravel::test(app = create_without_secret)]
async fn the_oh_dear_endpoint_needs_a_configured_secret(app: Application) {
    app.get("/oh-dear-health-check-results").await.assert_not_found();
}

fn create_with_secret_token() -> Application {
    configure_with(HealthServiceProvider::new().check(FakeCheck::new(Status::Ok, "").name("Fine")))
        .with_config(|config, _| {
            config.section_mut::<HealthConfig>().secret_token = Some("token".to_owned());
        })
        .with_routing(|routing, _| {
            routing.web(|route| {
                route
                    .get("/secured-health.json", laravel_health::health_check_json_results)
                    .middleware(laravel_health::requires_secret_token);
            });
        })
        .create()
}

#[laravel::test(app = create_with_secret_token)]
async fn the_secret_token_middleware_checks_the_header(app: Application) {
    app.get("/secured-health.json").await.assert_status(403);
    app.get("/secured-health.json")
        .header("X-Secret-Token", "nope")
        .await
        .assert_status(403);
    app.get("/secured-health.json")
        .header("X-Secret-Token", "token")
        .await
        .assert_ok();
}

fn create_without_secret_token() -> Application {
    configure_with(HealthServiceProvider::new())
        .with_routing(|routing, _| {
            routing.web(|route| {
                route
                    .get("/secured-health.json", laravel_health::health_check_json_results)
                    .middleware(laravel_health::requires_secret_token);
            });
        })
        .create()
}

#[laravel::test(app = create_without_secret_token)]
async fn without_a_secret_token_the_middleware_lets_requests_through(app: Application) {
    app.get("/secured-health.json").await.assert_ok();
}

static TERMINATED: AtomicUsize = AtomicUsize::new(0);

/// A check that counts the requests it saw end.
#[derive(Default)]
struct RequestCountCheck {
    options: CheckOptions,
}

impl Check for RequestCountCheck {
    fn options(&self) -> &CheckOptions {
        &self.options
    }

    fn options_mut(&mut self) -> &mut CheckOptions {
        &mut self.options
    }

    async fn run(&self) -> laravel::Result<CheckResult> {
        Ok(CheckResult::make().ok())
    }

    async fn on_terminate(&self, request: &TerminatingRequest, response: &TerminatingResponse) {
        if request.uri.path() == "/measured" && response.status.as_u16() == 200 {
            TERMINATED.fetch_add(1, Ordering::SeqCst);
        }
    }
}

fn create_with_health_middleware() -> Application {
    configure_with(HealthServiceProvider::new().check(RequestCountCheck::default()))
        .with_routing(|routing, _| {
            routing.web(|route| {
                route
                    .get("/measured", async || "measured")
                    .middleware(laravel_health::health_middleware);
            });
        })
        .create()
}

#[laravel::test(app = create_with_health_middleware)]
async fn the_health_middleware_calls_on_terminate_of_every_check(app: Application) {
    app.get("/measured").await.assert_ok().assert_see("measured");

    for _ in 0..200 {
        if TERMINATED.load(Ordering::SeqCst) == 1 {
            break;
        }
        tokio_sleep().await;
    }

    assert_eq!(TERMINATED.load(Ordering::SeqCst), 1);
}

async fn tokio_sleep() {
    laravel::task::sleep(laravel::time::ToSpan::milliseconds(10)).await;
}
