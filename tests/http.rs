mod common;

use common::{FakeCheck, configure_with};
use laravel::testing::prelude::*;
use laravel_health::checks::UsedDiskSpaceCheck;
use laravel_health::{CheckExt, HealthConfig, HealthServiceProvider, Status};

fn healthy() -> Application {
    configure_with(HealthServiceProvider::new().check(UsedDiskSpaceCheck::new().fake_disk_usage_percentage(10)))
        .create()
}

fn unhealthy() -> Application {
    configure_with(
        HealthServiceProvider::new()
            .check(UsedDiskSpaceCheck::new().fake_disk_usage_percentage(10))
            .check(FakeCheck::new(Status::Failed, "Broken").name("Broken")),
    )
    .with_config(|config, _| {
        config.section_mut::<HealthConfig>().json_results_failure_status = 503;
    })
    .create()
}

#[laravel::test(app = healthy)]
async fn the_json_endpoint_runs_the_checks_and_returns_the_results(app: Application) {
    let response = app.get("/health.json").await;
    response
        .assert_ok()
        .assert_header("content-type", "application/json")
        .assert_header(
            "cache-control",
            "no-store, no-cache, must-revalidate, post-check=0, pre-check=0",
        );

    let json: serde_json::Value = serde_json::from_str(&response.text()).unwrap();
    assert!(json["finishedAt"].is_i64());
    assert_eq!(
        json["checkResults"],
        serde_json::json!([{
            "name": "UsedDiskSpace",
            "label": "Used Disk Space",
            "notificationMessage": "",
            "shortSummary": "10%",
            "status": "ok",
            "meta": { "disk_space_used_percentage": 10 },
        }])
    );
}

#[laravel::test(app = unhealthy)]
async fn the_json_endpoint_returns_the_configured_status_for_a_failing_check(app: Application) {
    app.get("/health.json").await.assert_status(503);
}

#[laravel::test(app = healthy)]
async fn the_simple_endpoint_reports_a_healthy_application(app: Application) {
    app.get("/up").await.assert_ok().assert_see("{\"healthy\":true}");
}

#[laravel::test(app = unhealthy)]
async fn the_simple_endpoint_returns_503_for_an_unhealthy_application(app: Application) {
    app.get("/up").await.assert_status(503);
}

#[laravel::test(app = unhealthy)]
async fn the_results_page_shows_the_latest_results(app: Application) {
    app.get("/health")
        .await
        .assert_ok()
        .assert_see("Laravel Health")
        .assert_dont_see("Used Disk Space");
}

/// Sets the request's CSP nonce from an `x-csp-nonce` header, as an application's CSP middleware
/// would.
#[derive(Debug, Clone, Copy)]
struct CspNonce;

impl laravel::http::Middleware for CspNonce {
    async fn handle(
        &self,
        request: laravel::http::Request,
        next: laravel::http::Next,
    ) -> laravel::Result<laravel::http::Response> {
        if let Some(nonce) = request.header("x-csp-nonce") {
            laravel::view::use_csp_nonce(nonce.to_owned());
        }
        Ok(next.run(request).await)
    }
}

fn healthy_with_nonces() -> Application {
    configure_with(HealthServiceProvider::new().check(UsedDiskSpaceCheck::new().fake_disk_usage_percentage(10)))
        .with_middleware(|middleware, _| {
            middleware.append(CspNonce);
        })
        .create()
}

#[laravel::test(app = healthy_with_nonces)]
async fn the_results_page_styles_carry_the_csp_nonce(app: Application) {
    let page = app.get("/health").header("x-csp-nonce", "r4nd\"om<").await;
    page.assert_ok();
    let html = page.text();
    assert_eq!(html.matches("<style nonce=\"r4nd&quot;om&lt;\">").count(), 1);
    assert!(!html.contains("<style>"));
    assert!(
        html.contains("<link rel=\"stylesheet\" href=\"https://rsms.me/inter/inter.css\" nonce=\"r4nd&quot;om&lt;\">")
    );

    let page = app.get("/health").await;
    page.assert_ok();
    let html = page.text();
    assert!(!html.contains("nonce"));
    assert_eq!(html.matches("<style>").count(), 1);
    assert!(html.contains("<link rel=\"stylesheet\" href=\"https://rsms.me/inter/inter.css\">"));
}

#[laravel::test(app = unhealthy)]
async fn the_results_page_runs_the_checks_with_fresh(app: Application) {
    app.get("/health?fresh")
        .await
        .assert_ok()
        .assert_see("Used Disk Space")
        .assert_see("10%")
        .assert_see("Broken")
        .assert_see_html("text-red-500");
}
