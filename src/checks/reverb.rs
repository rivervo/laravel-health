//! `ReverbCheck`.

use hmac::{Hmac, KeyInit, Mac};
use laravel::config::broadcasting::ConnectionConfig;
use laravel::http::client;
use laravel::time::ToSpan;
use serde_json::{Value as Json, json};
use sha2::Sha256;

use crate::check::{Check, CheckOptions};
use crate::result::CheckResult;

/// Fails when the Reverb server of a broadcast connection can't list its channels: `ReverbCheck`.
///
/// It asks the server for `GET /apps/{app_id}/channels`, signed with the connection's key and
/// secret, as Pusher's client does for the PHP package.
#[derive(Debug, Clone)]
pub struct ReverbCheck {
    options: CheckOptions,
    connection_name: String,
    timeout: i64,
}

impl Default for ReverbCheck {
    fn default() -> Self {
        Self {
            options: CheckOptions::default(),
            connection_name: "reverb".to_owned(),
            timeout: 1,
        }
    }
}

impl ReverbCheck {
    pub fn new() -> Self {
        Self::default()
    }

    /// The broadcast connection, `reverb` by default: `connectionName($name)`.
    #[must_use]
    pub fn connection_name(mut self, connection_name: impl Into<String>) -> Self {
        self.connection_name = connection_name.into();
        self
    }

    /// How many seconds the request may take, 1 by default: `timeout($seconds)`.
    ///
    /// # Panics
    ///
    /// Panics when `seconds` is below 1, as the PHP package throws.
    #[must_use]
    pub fn timeout(mut self, seconds: i64) -> Self {
        assert!(seconds >= 1, "The Reverb check timeout must be at least one second.");
        self.timeout = seconds;
        self
    }
}

/// The Pusher authentication of a `GET` request: `auth_key`, `auth_timestamp`, `auth_version`,
/// and `auth_signature`.
pub(crate) fn signed_get_query(key: &str, secret: &str, path: &str, timestamp: i64) -> Vec<(&'static str, String)> {
    let mut query = vec![
        ("auth_key", key.to_owned()),
        ("auth_timestamp", timestamp.to_string()),
        ("auth_version", "1.0".to_owned()),
    ];
    let canonical = query
        .iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect::<Vec<_>>()
        .join("&");

    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("HMAC takes a key of any length");
    mac.update(format!("GET\n{path}\n{canonical}").as_bytes());
    query.push(("auth_signature", hex::encode(mac.finalize().into_bytes())));

    query
}

/// The endpoint's host: `options.host`.
fn host(endpoint: &str) -> Option<String> {
    let rest = endpoint.split_once("://").map_or(endpoint, |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let authority = authority.rsplit_once('@').map_or(authority, |(_, host)| host);

    let host = if let Some(bracketed) = authority.strip_prefix('[') {
        bracketed.split(']').next().unwrap_or_default()
    } else {
        authority.split(':').next().unwrap_or_default()
    };

    (!host.trim().is_empty()).then(|| host.to_owned())
}

impl Check for ReverbCheck {
    fn options(&self) -> &CheckOptions {
        &self.options
    }

    fn options_mut(&mut self) -> &mut CheckOptions {
        &mut self.options
    }

    async fn run(&self) -> laravel::Result<CheckResult> {
        let name = &self.connection_name;
        let result = CheckResult::make().meta(json!({ "connection_name": name }));

        let settings = match laravel::config().broadcasting.connections.get(name) {
            Some(ConnectionConfig::Reverb(settings)) => settings.clone(),
            _ => {
                return Ok(result
                    .failed(format!(
                        "The broadcasting connection `{name}` does not exist or does not use the `reverb` driver."
                    ))
                    .short_summary("Not configured"));
            }
        };

        let host = host(&settings.endpoint);
        for (setting, value) in [
            ("app_id", Some(settings.app_id.clone())),
            ("key", Some(settings.key.clone())),
            ("secret", Some(settings.secret.clone())),
            ("options.host", host.clone()),
        ] {
            if value.is_none_or(|value| value.trim().is_empty()) {
                return Ok(result
                    .failed(format!(
                        "The `{setting}` of broadcasting connection `{name}` is not set."
                    ))
                    .short_summary("Not configured"));
            }
        }

        let result = result.append_meta(json!({ "host": host.unwrap_or_default() }));

        let path = format!("/apps/{}/channels", settings.app_id);
        let query = signed_get_query(
            &settings.key,
            &settings.secret,
            &path,
            laravel::now().timestamp().as_second(),
        );

        let response = client::get(format!("{}{path}", settings.endpoint.trim_end_matches('/')))
            .query(query)
            .timeout(self.timeout.seconds())
            .send()
            .await;

        let response = match response {
            Ok(response) => response,
            Err(_) => {
                return Ok(result
                    .failed("Could not reach the Reverb server.")
                    .short_summary("Unreachable"));
            }
        };

        let status = response.status().as_u16();
        if status != 200 {
            if matches!(status, 401 | 403) {
                return Ok(result
                    .failed(format!(
                        "The Reverb server rejected the credentials of broadcasting connection `{name}`."
                    ))
                    .short_summary("Unauthorized"));
            }

            return Ok(result
                .failed(format!(
                    "The Reverb server returned an unexpected status code `{status}`."
                ))
                .short_summary("Unexpected response"));
        }

        let Ok(body) = serde_json::from_slice::<Json>(response.bytes()) else {
            return Ok(result
                .failed("The Reverb server did not return a valid channel listing.")
                .short_summary("Unexpected response"));
        };

        if !matches!(body.get("channels"), Some(Json::Array(_) | Json::Object(_))) || !body.is_object() {
            return Ok(result
                .failed("The Reverb server did not return a channel listing.")
                .short_summary("Unexpected response"));
        }

        Ok(result.ok().short_summary("Connected"))
    }
}

#[cfg(test)]
mod tests {
    use super::{host, signed_get_query};

    #[test]
    fn it_signs_like_pusher() {
        let query = signed_get_query("key", "secret", "/apps/1/channels", 1_700_000_000);

        assert_eq!(query[0], ("auth_key", "key".to_owned()));
        assert_eq!(query[2], ("auth_version", "1.0".to_owned()));
        assert_eq!(
            query[3],
            (
                "auth_signature",
                "af5bdeafccb6c14cda0c1d07a57ec67f76acae3bb0dab7ba359648bf1e0b038d".to_owned()
            )
        );
    }

    #[test]
    fn it_reads_the_host_of_the_endpoint() {
        assert_eq!(host("http://localhost:8080").as_deref(), Some("localhost"));
        assert_eq!(host("https://[::1]:8443").as_deref(), Some("::1"));
        assert_eq!(host("https://ws.example.com").as_deref(), Some("ws.example.com"));
        assert_eq!(host("http://:8080"), None);
    }
}
