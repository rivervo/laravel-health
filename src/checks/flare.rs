//! `FlareErrorOccurrenceCountCheck`.

use laravel::http::client;
use laravel::time::{Dates, ToSpan};
use serde_json::{Value as Json, json};

use super::database::plural;
use crate::check::{Check, CheckOptions};
use crate::result::CheckResult;

/// Warns, then fails, when Flare received too many errors in a period: `FlareErrorOccurrenceCountCheck`.
///
/// Asks Flare's API (`https://flareapp.io/api/projects/{id}/error-occurrence-count`) how many
/// errors the project received in the last 60 minutes. Warns above 500 and fails above 1000 by
/// default. Its label is `Flare error count` unless you set one.
#[derive(Debug, Clone)]
pub struct FlareErrorOccurrenceCountCheck {
    options: CheckOptions,
    warning_threshold: i64,
    error_threshold: i64,
    period_in_minutes: i64,
    flare_project_id: Option<i64>,
    flare_api_token: Option<String>,
}

impl Default for FlareErrorOccurrenceCountCheck {
    fn default() -> Self {
        Self {
            options: CheckOptions::default(),
            warning_threshold: 500,
            error_threshold: 1000,
            period_in_minutes: 60,
            flare_project_id: None,
            flare_api_token: None,
        }
    }
}

impl FlareErrorOccurrenceCountCheck {
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn warn_when_more_errors_received_than(mut self, warning_threshold: i64) -> Self {
        self.warning_threshold = warning_threshold;
        self
    }

    #[must_use]
    pub fn fail_when_more_errors_received_than(mut self, error_threshold: i64) -> Self {
        self.error_threshold = error_threshold;
        self
    }

    #[must_use]
    pub fn period_in_minutes(mut self, period_in_minutes: i64) -> Self {
        self.period_in_minutes = period_in_minutes;
        self
    }

    #[must_use]
    pub fn api_token(mut self, api_token: impl Into<String>) -> Self {
        self.flare_api_token = Some(api_token.into());
        self
    }

    #[must_use]
    pub fn project_id(mut self, project_id: i64) -> Self {
        self.flare_project_id = Some(project_id);
        self
    }

    /// `getFlareErrorOccurrenceCount()`: the response's `count`, `0` without one.
    async fn flare_error_occurrence_count(&self) -> laravel::Result<i64> {
        let now = laravel::now().timestamp();
        let start_date = now.minus(self.period_in_minutes.minutes()).format("%Y-%m-%d %H:%M:%S");
        let end_date = now.format("%Y-%m-%d %H:%M:%S");

        let project_id = self.flare_project_id.map(|id| id.to_string()).unwrap_or_default();
        let response = client::get(format!(
            "https://flareapp.io/api/projects/{project_id}/error-occurrence-count"
        ))
        .accept_json()
        .query(json!({
            "start_date": start_date,
            "end_date": end_date,
            "api_token": self.flare_api_token,
        }))
        .send()
        .await?;

        let count = response
            .json::<Json>()
            .ok()
            .and_then(|json| json.get("count").cloned())
            .unwrap_or(Json::from(0));

        Ok(match count {
            Json::Number(number) => number.as_i64().unwrap_or_else(|| number.as_f64().unwrap_or(0.0) as i64),
            Json::String(text) => text.trim().parse::<f64>().map_or(0, |value| value as i64),
            Json::Bool(value) => i64::from(value),
            _ => 0,
        })
    }
}

impl Check for FlareErrorOccurrenceCountCheck {
    fn options(&self) -> &CheckOptions {
        &self.options
    }

    fn options_mut(&mut self) -> &mut CheckOptions {
        &mut self.options
    }

    /// The label, `Flare error count` without one: `getLabel()`.
    fn get_label(&self) -> String {
        self.options
            .label()
            .filter(|label| !label.is_empty())
            .map_or_else(|| "Flare error count".to_owned(), str::to_owned)
    }

    async fn run(&self) -> laravel::Result<CheckResult> {
        let count = self.flare_error_occurrence_count().await?;
        let period = self.period_in_minutes;

        let result = CheckResult::make()
            .ok()
            .meta(json!({ "count": count }))
            .short_summary(format!("{count} {} in past {period} minutes", plural("error", count)));

        let message = format!("In the past {period} minutes, {count} errors occurred.");

        if count > self.error_threshold {
            return Ok(result.failed(message));
        }

        if count > self.warning_threshold {
            return Ok(result.warning(message));
        }

        Ok(result)
    }
}
