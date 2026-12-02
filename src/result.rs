//! The outcome of a check: `Spatie\Health\Checks\Result` and `Spatie\Health\Enums\Status`.

use std::fmt;

use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value as Json};

/// The status of a check's result: `Spatie\Health\Enums\Status`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Ok,
    Warning,
    Failed,
    Crashed,
    Skipped,
}

impl Status {
    /// The status as it's stored: `ok`, `warning`, `failed`, `crashed`, or `skipped`.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Warning => "warning",
            Self::Failed => "failed",
            Self::Crashed => "crashed",
            Self::Skipped => "skipped",
        }
    }

    /// Reads a stored status.
    pub fn from_str_value(value: &str) -> Option<Self> {
        Some(match value {
            "ok" => Self::Ok,
            "warning" => Self::Warning,
            "failed" => Self::Failed,
            "crashed" => Self::Crashed,
            "skipped" => Self::Skipped,
            _ => return None,
        })
    }

    /// The color of the status in a Slack message: `getSlackColor()`.
    pub fn slack_color(&self) -> &'static str {
        match self {
            Self::Ok => "#2EB67D",
            Self::Warning => "#ECB22E",
            Self::Failed | Self::Crashed => "#E01E5A",
            Self::Skipped => "",
        }
    }

    /// The color of the status in a Microsoft Teams Adaptive Card: `getTeamsColor()`.
    pub fn teams_color(&self) -> &'static str {
        match self {
            Self::Ok => "Good",
            Self::Warning => "Warning",
            Self::Failed | Self::Crashed => "Attention",
            Self::Skipped => "Default",
        }
    }
}

impl fmt::Display for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The result of running a check: `Spatie\Health\Checks\Result`.
///
/// ```
/// use laravel_health::CheckResult;
///
/// let result = CheckResult::make()
///     .meta(serde_json::json!({ "disk_space_used_percentage": 95 }))
///     .short_summary("95%")
///     .failed("The disk is almost full (95% used).");
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct CheckResult {
    pub status: Status,
    /// The message notifications and the results page show. It may hold `:key` placeholders
    /// for the scalar values of `meta`.
    pub notification_message: String,
    pub short_summary: String,
    /// Extra data of the result, an object or a list. `[]` when empty, as in the PHP package.
    pub meta: Json,
    /// The name of the check that produced the result, set by the runner.
    pub check_name: String,
    /// The label of the check that produced the result, set by the runner.
    pub check_label: String,
    /// When the check ended, set by the runner.
    pub ended_at: Option<Timestamp>,
}

impl CheckResult {
    /// A result with the `ok` status: `Result::make()`.
    pub fn make() -> Self {
        Self::new(Status::Ok)
    }

    /// A result with the `ok` status and a notification message: `Result::make($message)`.
    pub fn make_with(message: impl Into<String>) -> Self {
        Self::make().notification_message(message)
    }

    /// A result with the given status: `new Result($status)`.
    pub fn new(status: Status) -> Self {
        Self {
            status,
            notification_message: String::new(),
            short_summary: String::new(),
            meta: Json::Array(Vec::new()),
            check_name: String::new(),
            check_label: String::new(),
            ended_at: None,
        }
    }

    #[must_use]
    pub fn short_summary(mut self, short_summary: impl Into<String>) -> Self {
        self.short_summary = short_summary.into();
        self
    }

    /// The short summary, or the status in title case without one: `getShortSummary()`.
    pub fn get_short_summary(&self) -> String {
        if !self.short_summary.is_empty() {
            return self.short_summary.clone();
        }

        ucfirst(self.status.as_str())
    }

    #[must_use]
    pub fn notification_message(mut self, notification_message: impl Into<String>) -> Self {
        self.notification_message = notification_message.into();
        self
    }

    /// The notification message with its `:key` placeholders replaced by the scalar values of
    /// `meta`: `getNotificationMessage()`, which passes the message through `trans()`.
    pub fn get_notification_message(&self) -> String {
        let Json::Object(meta) = &self.meta else {
            return self.notification_message.clone();
        };

        replace_placeholders(&self.notification_message, meta)
    }

    /// Sets the status to `ok` and the notification message: `ok($message)`.
    #[must_use]
    pub fn ok(self) -> Self {
        self.ok_with("")
    }

    #[must_use]
    pub fn ok_with(mut self, message: impl Into<String>) -> Self {
        self.notification_message = message.into();
        self.status = Status::Ok;
        self
    }

    /// Sets the status to `warning` and the notification message: `warning($message)`.
    #[must_use]
    pub fn warning(mut self, message: impl Into<String>) -> Self {
        self.notification_message = message.into();
        self.status = Status::Warning;
        self
    }

    /// Sets the status to `failed` and the notification message: `failed($message)`.
    #[must_use]
    pub fn failed(mut self, message: impl Into<String>) -> Self {
        self.notification_message = message.into();
        self.status = Status::Failed;
        self
    }

    /// Replaces the meta data: `meta($meta)`.
    #[must_use]
    pub fn meta(mut self, meta: impl Serialize) -> Self {
        self.meta = serde_json::to_value(meta).unwrap_or(Json::Null);
        if matches!(&self.meta, Json::Object(map) if map.is_empty()) {
            self.meta = Json::Array(Vec::new());
        }
        self
    }

    /// Merges an object into the meta data: `appendMeta($meta)`.
    #[must_use]
    pub fn append_meta(mut self, meta: impl Serialize) -> Self {
        let Ok(Json::Object(extra)) = serde_json::to_value(meta) else {
            return self;
        };

        let mut merged = match std::mem::take(&mut self.meta) {
            Json::Object(map) => map,
            Json::Array(list) => list
                .into_iter()
                .enumerate()
                .map(|(index, value)| (index.to_string(), value))
                .collect(),
            _ => Map::new(),
        };
        merged.extend(extra);
        self.meta = Json::Object(merged);
        self
    }

    #[must_use]
    pub fn ended_at(mut self, ended_at: Timestamp) -> Self {
        self.ended_at = Some(ended_at);
        self
    }
}

/// `"ok"` → `"Ok"`.
pub(crate) fn ucfirst(value: &str) -> String {
    let mut chars = value.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// Laravel's translator replacements: `:key`, `:Key`, and `:KEY`, longest keys first.
fn replace_placeholders(message: &str, meta: &Map<String, Json>) -> String {
    let mut replacements: Vec<(&String, String)> = meta
        .iter()
        .filter_map(|(key, value)| {
            let text = match value {
                Json::String(text) => text.clone(),
                Json::Bool(true) => "1".to_owned(),
                Json::Bool(false) => String::new(),
                Json::Number(number) => number.to_string(),
                _ => return None,
            };
            Some((key, text))
        })
        .collect();
    replacements.sort_by_key(|(key, _)| std::cmp::Reverse(key.len()));

    let mut output = message.to_owned();
    for (key, value) in replacements {
        output = output
            .replace(&format!(":{}", ucfirst(key)), &ucfirst(&value))
            .replace(&format!(":{}", key.to_uppercase()), &value.to_uppercase())
            .replace(&format!(":{key}"), &value);
    }
    output
}

/// Formats a float the way PHP prints one, with 14 significant digits: `5` for `5.0`, `6.5` for
/// `6.5`, `0.33333333333333` for a third.
pub(crate) fn php_float(value: f64) -> String {
    if !value.is_finite() {
        return format!("{value}");
    }
    if value == 0.0 {
        return "0".to_owned();
    }

    let exponent = value.abs().log10().floor() as i32;
    if !(-4..14).contains(&exponent) {
        return format!("{value:.13e}");
    }

    let decimals = (13 - exponent).max(0) as usize;
    let fixed = format!("{value:.decimals$}");
    let trimmed = if fixed.contains('.') {
        fixed.trim_end_matches('0').trim_end_matches('.')
    } else {
        fixed.as_str()
    };

    if trimmed == "-0" {
        "0".to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// `round($value, 2)`.
pub(crate) fn round2(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::php_float;

    #[test]
    fn it_formats_floats_like_php() {
        assert_eq!(php_float(5.0), "5");
        assert_eq!(php_float(6.5), "6.5");
        assert_eq!(php_float(1.0 / 3.0), "0.33333333333333");
        assert_eq!(php_float(0.015625), "0.015625");
        assert_eq!(php_float(1234.56), "1234.56");
        assert_eq!(php_float(-2.25), "-2.25");
        assert_eq!(php_float(0.0), "0");
    }
}
