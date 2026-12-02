//! The endpoints: `HealthCheckResultsController`, `HealthCheckJsonResultsController`, and
//! `SimpleHealthCheckController`. Register them in your routes.

use laravel::http::{Next, Request, Response, StatusCode, middleware};
use laravel::prelude::*;
use laravel::time::Dates;
use laravel::view::{View, data, view};
use serde_json::{Value as Json, json};

use crate::check::{TerminatingRequest, TerminatingResponse};
use crate::health::{Health, result_store};
use crate::runner::{self, PAUSE_CACHE_KEY, RunOptions};
use crate::stores::StoredCheckResults;

const CACHE_CONTROL: &str = "no-store, no-cache, must-revalidate, post-check=0, pre-check=0";

fn has_fresh(request: &Request) -> bool {
    request
        .uri()
        .query()
        .is_some_and(|query| query.split('&').any(|pair| pair.split('=').next() == Some("fresh")))
}

async fn latest_results() -> laravel::Result<Option<StoredCheckResults>> {
    match result_store() {
        Some(store) => store.latest_results().await,
        None => Ok(None),
    }
}

/// The results page: `HealthCheckResultsController`. Pass `?fresh` to run the checks first.
///
/// ```ignore
/// route.get("/health", laravel_health::health_check_results);
/// ```
pub async fn health_check_results(request: Request) -> laravel::Result<View> {
    if has_fresh(&request) {
        runner::run_health_checks(RunOptions::default()).await?;
    }

    let check_results = latest_results().await?;
    let health = laravel::resolve::<Health>().await?;
    let config = crate::config::current();

    let last_ran_at = check_results
        .as_ref()
        .map_or_else(|| laravel::now().timestamp(), |results| results.finished_at);
    let now = laravel::now().timestamp();

    let results: Vec<Json> = check_results
        .iter()
        .flat_map(|results| &results.stored_check_results)
        .map(|result| {
            let (background, icon_color, icon) = indicator(&result.status);
            json!({
                "label": result.label,
                "notification_message": result.notification_message.clone().unwrap_or_default(),
                "short_summary": result.short_summary,
                "status": result.status,
                "background_color": background,
                "icon_color": icon_color,
                "icon": icon,
            })
        })
        .collect();

    Ok(view(
        "health::list",
        data! {
            last_ran_at => last_ran_at.for_humans(),
            last_ran_long_ago => last_ran_at.diff_in_minutes(&now) > 5,
            results => results,
            assets => health.assets(),
            nonce_attribute => crate::health::nonce_attribute(),
            theme => config.theme,
        },
    ))
}

/// `StatusIndicator`'s background color, icon color, and icon.
fn indicator(status: &str) -> (&'static str, &'static str, &'static str) {
    match status {
        "ok" => (
            "md:bg-emerald-100 md:dark:bg-emerald-800",
            "text-emerald-500",
            "check-circle",
        ),
        "warning" => (
            "md:bg-yellow-100  md:dark:bg-yellow-800",
            "text-yellow-500",
            "exclamation-circle",
        ),
        "skipped" => (
            "md:bg-blue-100  md:dark:bg-blue-800",
            "text-blue-500",
            "arrow-circle-right",
        ),
        "failed" | "crashed" => ("md:bg-red-100  md:dark:bg-red-800", "text-red-500", "x-circle"),
        _ => ("md:bg-gray-100 md:dark:bg-gray-600", "text-gray-500", ""),
    }
}

/// The results as JSON: `HealthCheckJsonResultsController`. Runs the checks first with
/// `?fresh`, or always when `always_send_fresh_results` is on. It's also the Oh Dear endpoint,
/// which the provider registers when `oh_dear_endpoint_enabled` is on.
///
/// ```ignore
/// route.get("/health.json", laravel_health::health_check_json_results);
/// ```
pub async fn health_check_json_results(request: Request) -> laravel::Result<Response> {
    let config = crate::config::current();

    if has_fresh(&request) || config.always_send_fresh_results {
        runner::run_health_checks(RunOptions::default()).await?;
    }

    let check_results = latest_results().await?;

    let status = if check_results
        .as_ref()
        .is_some_and(StoredCheckResults::contains_failing_check)
    {
        StatusCode::from_u16(config.json_results_failure_status).unwrap_or(StatusCode::OK)
    } else {
        StatusCode::OK
    };

    let body = check_results.map(|results| results.to_json()).unwrap_or_default();

    Ok(body
        .with_status(status)
        .with_headers([("content-type", "application/json"), ("cache-control", CACHE_CONTROL)]))
}

/// `{"healthy": true}`, or `503` when a check isn't ok: `SimpleHealthCheckController`.
///
/// ```ignore
/// route.get("/up", laravel_health::simple_health_check);
/// ```
pub async fn simple_health_check(request: Request) -> laravel::Result<Response> {
    let config = crate::config::current();

    if (has_fresh(&request) || config.always_send_fresh_results) && !laravel::cache::has(PAUSE_CACHE_KEY).await? {
        runner::run_health_checks(RunOptions::default()).await?;
    }

    let healthy = latest_results().await?.is_some_and(|results| results.all_checks_ok());

    if !healthy {
        return Err(laravel::abort_with(503, "Application not healthy"));
    }

    Ok(json!({ "healthy": true })
        .to_string()
        .with_headers([("content-type", "application/json"), ("cache-control", CACHE_CONTROL)]))
}

/// Lets a request through only with the Oh Dear secret in its `oh-dear-health-check-secret`
/// header: `RequiresSecret`. The provider puts it on the Oh Dear endpoint.
#[middleware]
pub async fn requires_secret(request: Request, next: Next) -> laravel::Result<Response> {
    let Some(secret) = header(&request, "oh-dear-health-check-secret") else {
        return Err(laravel::abort_with(403, "Secret header not set"));
    };

    if Some(secret.as_str()) != crate::config::current().oh_dear_secret.as_deref() {
        return Err(laravel::abort_with(403, "Incorrect secret"));
    }

    Ok(next.run(request).await)
}

/// Lets a request through only with `health.secret_token` (`HEALTH_SECRET_TOKEN`) in its
/// `X-Secret-Token` header, when a token is set: `RequiresSecretToken`.
///
/// ```ignore
/// route.get("/health.json", laravel_health::health_check_json_results)
///     .middleware(laravel_health::requires_secret_token);
/// ```
#[middleware]
pub async fn requires_secret_token(request: Request, next: Next) -> laravel::Result<Response> {
    if let Some(token) = crate::config::current().secret_token.filter(|token| !token.is_empty())
        && header(&request, "X-Secret-Token").as_deref() != Some(token.as_str())
    {
        return Err(laravel::abort_with(403, "Incorrect secret token"));
    }

    Ok(next.run(request).await)
}

/// Calls [`Check::on_terminate`](crate::Check::on_terminate) of every registered check once the
/// response is on its way: `HealthMiddleware`. Add it to the routes, or the middleware, whose
/// requests your checks measure.
#[middleware]
pub async fn health_middleware(request: Request, next: Next) -> Response {
    let terminating_request = TerminatingRequest {
        method: request.method().clone(),
        uri: request.uri().clone(),
        headers: request.headers().clone(),
    };

    let response = next.run(request).await;

    let terminating_response = TerminatingResponse {
        status: response.status(),
        headers: response.headers().clone(),
    };

    let terminated = laravel::task::background(async move {
        let health = laravel::resolve::<Health>().await?;
        for check in health.registered_checks() {
            check.on_terminate(&terminating_request, &terminating_response).await;
        }

        Ok(())
    });

    if let Err(error) = terminated {
        laravel::report(error);
    }

    response
}

fn header(request: &Request, name: &str) -> Option<String> {
    request
        .headers()
        .get(name)
        .and_then(|value| value.to_str().ok())
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}
