//! `MeilisearchCheck`.

use laravel::http::client;
use laravel::time::ToSpan;
use serde_json::Value as Json;

use crate::check::{Check, CheckOptions};
use crate::result::{CheckResult, ucfirst};

/// Fails when Meilisearch's `/health` endpoint doesn't report `available` or `running`:
/// `MeilisearchCheck`.
///
/// Its label is always its name, as in the PHP package.
#[derive(Debug, Clone)]
pub struct MeilisearchCheck {
    options: CheckOptions,
    timeout: i64,
    url: String,
    token: Option<String>,
}

impl Default for MeilisearchCheck {
    fn default() -> Self {
        Self {
            options: CheckOptions::default(),
            timeout: 1,
            url: "http://127.0.0.1:7700/health".to_owned(),
            token: None,
        }
    }
}

impl MeilisearchCheck {
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn timeout(mut self, seconds: i64) -> Self {
        self.timeout = seconds;
        self
    }

    /// The health endpoint, `http://127.0.0.1:7700/health` by default.
    #[must_use]
    pub fn url(mut self, url: impl Into<String>) -> Self {
        self.url = url.into();
        self
    }

    /// A bearer token for the request.
    #[must_use]
    pub fn token(mut self, token: impl Into<String>) -> Self {
        self.token = Some(token.into());
        self
    }
}

/// A JSON value as PHP prints it in a string.
fn php_string(value: &Json) -> String {
    match value {
        Json::String(text) => text.clone(),
        Json::Bool(true) => "1".to_owned(),
        Json::Bool(false) | Json::Null => String::new(),
        other => other.to_string(),
    }
}

impl Check for MeilisearchCheck {
    fn options(&self) -> &CheckOptions {
        &self.options
    }

    fn options_mut(&mut self) -> &mut CheckOptions {
        &mut self.options
    }

    /// The name: `getLabel()` returns `getName()`.
    fn get_label(&self) -> String {
        self.get_name()
    }

    async fn run(&self) -> laravel::Result<CheckResult> {
        let mut request = client::get(&self.url)
            .timeout(self.timeout.seconds())
            .header("content-type", "application/json");
        if let Some(token) = &self.token {
            request = request.token(token);
        }

        let response = match request.send().await {
            Ok(response) => response,
            Err(_) => {
                return Ok(CheckResult::make()
                    .failed("")
                    .short_summary("Unreachable")
                    .notification_message(format!("Could not reach {}.", self.url)));
            }
        };

        let status = response
            .json::<Json>()
            .ok()
            .and_then(|json| json.get("status").cloned());

        let Some(status) = status else {
            return Ok(CheckResult::make()
                .failed("")
                .short_summary("Invalid response")
                .notification_message("The response did not contain a `status` key."));
        };

        let status_text = php_string(&status);

        if !matches!(status.as_str(), Some("available" | "running")) {
            return Ok(CheckResult::make()
                .failed("")
                .short_summary(ucfirst(&status_text))
                .notification_message(format!("The health check returned a status `{status_text}`.")));
        }

        Ok(CheckResult::make().ok().short_summary(ucfirst(&status_text)))
    }
}
