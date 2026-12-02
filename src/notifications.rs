//! The failure notification: `Spatie\Health\Notifications`.
//!
//! After the checks ran, `health:check` (and the endpoints that run the checks) sends
//! [`CheckFailedNotification`] to [`HealthNotifiable`] with every result that has a notification
//! message, on the channels of `HealthConfig::notification_channels`. Each channel is throttled:
//! after a notification on a channel, none goes out on it for
//! `throttle_notifications_for_minutes`.

use laravel::http::client;
use laravel::mail::{Address, Message};
use laravel::notification;
use laravel::notification::{Mail, Receives, ReceivesMail, Selected};
use laravel::time::{Timestamp, ToSpan};
use laravel::view::{data, view};
use serde_json::{Map, Value as Json, json};

use crate::checks::support::forever;
use crate::config::{HealthConfig, NotificationChannel};
use crate::result::{CheckResult, Status};

/// Who receives the failure notification: the addresses and webhooks of the configuration.
/// `Spatie\Health\Notifications\Notifiable`.
#[derive(Debug, Clone)]
pub struct HealthNotifiable {
    config: HealthConfig,
}

/// Two notifiables are the same when they have the same routes.
impl PartialEq for HealthNotifiable {
    fn eq(&self, other: &Self) -> bool {
        self.config.mail_to == other.config.mail_to
            && self.config.slack_webhook_url == other.config.slack_webhook_url
            && self.config.teams_webhook_url == other.config.teams_webhook_url
    }
}

impl HealthNotifiable {
    /// The notifiable of the configuration in use.
    pub fn new() -> Self {
        Self::with_config(crate::config::current())
    }

    /// The notifiable of `config`.
    pub fn with_config(config: HealthConfig) -> Self {
        Self { config }
    }

    /// Where the email goes: `routeNotificationForMail()`.
    pub fn route_notification_for_mail(&self) -> &[String] {
        &self.config.mail_to
    }

    /// The Slack webhook: `routeNotificationForSlack()`.
    pub fn route_notification_for_slack(&self) -> &str {
        &self.config.slack_webhook_url
    }

    /// The Microsoft Teams webhook: `routeNotificationForTeams()`.
    pub fn route_notification_for_teams(&self) -> &str {
        &self.config.teams_webhook_url
    }

    fn mail_addresses(&self) -> Vec<&String> {
        self.config
            .mail_to
            .iter()
            .filter(|address| !address.trim().is_empty())
            .collect()
    }
}

impl Default for HealthNotifiable {
    fn default() -> Self {
        Self::new()
    }
}

/// The first address of `mail_to`; the email adds the others as recipients, so every address
/// receives the same email. No email when `mail_to` is empty.
impl ReceivesMail for HealthNotifiable {
    fn mail_address(&self) -> Option<Address> {
        self.mail_addresses()
            .first()
            .map(|address| Address::new(address.trim()))
    }
}

/// `slack_webhook_url`, or no Slack message when it's empty, as the Slack channel skips an empty
/// route.
impl Receives<SlackWebhook> for HealthNotifiable {
    fn route(&self) -> Option<String> {
        let url = &self.config.slack_webhook_url;

        (!url.is_empty()).then(|| url.clone())
    }
}

/// `teams_webhook_url`, or no Teams message when it's empty: `TeamsChannel` returns early.
impl Receives<Teams> for HealthNotifiable {
    fn route(&self) -> Option<String> {
        let url = &self.config.teams_webhook_url;

        (!url.is_empty()).then(|| url.clone())
    }
}

/// Posts a Slack message to an incoming webhook, with the JSON body of Laravel's
/// `SlackWebhookChannel`: `text`, colored `attachments`, and the optional `channel`,
/// `username`, and `icon_emoji`.
#[derive(Debug, Clone, Copy)]
pub struct SlackWebhook;

#[notification::channel(name = "laravel-health-slack")]
impl SlackWebhook {
    async fn send(webhook_url: String, payload: Json) -> laravel::Result<()> {
        client::post(webhook_url).json(&payload).ensure_successful().await?;

        Ok(())
    }
}

/// Posts an Adaptive Card to a Microsoft Teams Workflows webhook: `TeamsChannel`.
#[derive(Debug, Clone, Copy)]
pub struct Teams;

#[notification::channel(name = "laravel-health-teams")]
impl Teams {
    async fn send(webhook_url: String, payload: Json) -> laravel::Result<()> {
        client::post(webhook_url).json(&payload).ensure_successful().await?;

        Ok(())
    }
}

/// Some checks reported a warning or a failure: `CheckFailedNotification`.
#[derive(Debug, Clone)]
pub struct CheckFailedNotification {
    /// The results with a notification message.
    pub results: Vec<CheckResult>,
    /// The channels it goes out on: the configured channels that aren't throttled.
    pub channels: Vec<NotificationChannel>,
    config: HealthConfig,
}

#[notification]
impl CheckFailedNotification {
    fn mail(&self, notifiable: &HealthNotifiable) -> laravel::Result<Message> {
        Ok(self.to_mail(notifiable))
    }

    #[via(SlackWebhook)]
    fn slack(&self, _notifiable: &HealthNotifiable) -> laravel::Result<Json> {
        Ok(self.to_slack())
    }

    #[via(Teams)]
    fn teams(&self, _notifiable: &HealthNotifiable) -> laravel::Result<Json> {
        Ok(self.to_teams())
    }

    fn channels(&self, _notifiable: &HealthNotifiable, channels: &mut Selected<Self, HealthNotifiable>) {
        for channel in &self.channels {
            match channel {
                NotificationChannel::Mail => {
                    channels.add(Mail);
                }
                NotificationChannel::Slack => {
                    channels.add(SlackWebhook);
                }
                NotificationChannel::Teams => {
                    channels.add(Teams);
                }
            }
        }
    }
}

impl CheckFailedNotification {
    /// The notification of `results`, on every configured channel.
    pub fn new(results: Vec<CheckResult>) -> Self {
        let config = crate::config::current();

        Self {
            results,
            channels: config.notification_channels.clone(),
            config,
        }
    }

    /// `transParameters()`'s `application_name`: the application's name.
    pub fn application_name(&self) -> String {
        laravel::config().app.name.clone()
    }

    /// The email: `toMail()`.
    pub fn to_mail(&self, notifiable: &HealthNotifiable) -> Message {
        let app_from = laravel::config().mail.from.clone();
        let mut from = Address::new(
            self.config
                .mail_from_address
                .clone()
                .unwrap_or_else(|| app_from.email().to_owned()),
        );
        if let Some(name) = self
            .config
            .mail_from_name
            .clone()
            .or_else(|| app_from.name().map(str::to_owned))
        {
            from = from.with_name(name);
        }

        let results: Vec<Json> = self
            .results
            .iter()
            .map(|result| json!({ "label": result.check_label, "message": result.get_notification_message() }))
            .collect();

        let mut message = Message::new()
            .from(from)
            .subject(format!(
                "Some of the health checks on {} have failed",
                self.application_name()
            ))
            .view(view("health::mail.check-failed-notification", data! { results }));

        let others: Vec<Address> = notifiable
            .mail_addresses()
            .into_iter()
            .skip(1)
            .map(|address| Address::new(address.trim()))
            .collect();
        if !others.is_empty() {
            message = message.to(others);
        }

        message
    }

    /// The JSON Slack's incoming webhook receives: `toSlack()`, as Laravel's
    /// `SlackWebhookChannel` builds it.
    pub fn to_slack(&self) -> Json {
        let attachments: Vec<Json> = self
            .results
            .iter()
            .map(|result| {
                let color = match result.status.slack_color() {
                    "" => "danger",
                    color => color,
                };

                filtered([
                    ("color", Json::from(color)),
                    ("text", Json::from(result.get_notification_message())),
                    ("title", Json::from(result.check_label.clone())),
                ])
            })
            .collect();

        let mut payload = Map::new();
        payload.insert(
            "text".to_owned(),
            Json::from(format!(
                "Some of the health checks on {} have failed.",
                self.application_name()
            )),
        );
        payload.insert("attachments".to_owned(), Json::from(attachments));
        if let Json::Object(optional) = filtered([
            ("channel", Json::from(self.config.slack_channel.clone())),
            ("icon_emoji", Json::from(self.config.slack_icon.clone())),
            ("username", Json::from(self.config.slack_username.clone())),
        ]) {
            payload.extend(optional);
        }

        Json::Object(payload)
    }

    /// The Adaptive Card message Microsoft Teams receives: `toTeams()`.
    pub fn to_teams(&self) -> Json {
        let mut body = vec![json!({
            "type": "TextBlock",
            "text": format!("Some of the health checks on {} have failed.", self.application_name()),
            "weight": "Bolder",
            "size": "Medium",
            "wrap": true,
        })];

        for result in &self.results {
            body.push(json!({
                "type": "Container",
                "separator": true,
                "items": [
                    {
                        "type": "TextBlock",
                        "text": format!("{} — {}", result.check_label, result.get_short_summary()),
                        "weight": "Bolder",
                        "color": result.status.teams_color(),
                        "wrap": true,
                    },
                    {
                        "type": "TextBlock",
                        "text": result.get_notification_message(),
                        "wrap": true,
                        "spacing": "Small",
                    },
                ],
            }));
        }

        json!({
            "type": "message",
            "attachments": [{
                "contentType": "application/vnd.microsoft.card.adaptive",
                "contentUrl": null,
                "content": {
                    "$schema": "http://adaptivecards.io/schemas/adaptive-card.json",
                    "type": "AdaptiveCard",
                    "version": "1.4",
                    "msteams": { "width": "Full" },
                    "body": body,
                },
            }],
        })
    }
}

/// `array_filter`: leaves out `null`, empty strings, and `false`.
fn filtered<const N: usize>(entries: [(&str, Json); N]) -> Json {
    Json::Object(
        entries
            .into_iter()
            .filter(|(_, value)| !matches!(value, Json::Null | Json::Bool(false)) && value.as_str() != Some(""))
            .map(|(key, value)| (key.to_owned(), value))
            .collect(),
    )
}

/// `shouldSend($notifiable, $channel)`: whether a notification may go out on `channel` now, and,
/// when it may, remembers that one did.
///
/// # Errors
///
/// Fails when the cache can't be read or written.
pub async fn should_send(config: &HealthConfig, channel: NotificationChannel) -> laravel::Result<bool> {
    if !config.notifications_enabled {
        return Ok(false);
    }

    let throttle_minutes = config.throttle_notifications_for_minutes;
    if throttle_minutes == 0 {
        return Ok(true);
    }

    let cache_key = format!("{}{}", config.throttle_notifications_key, channel.as_str());
    let timestamp: Option<i64> = laravel::cache::get(&cache_key).await?;
    let now = laravel::now().timestamp();

    if let Some(timestamp) = timestamp.filter(|timestamp| *timestamp != 0) {
        let sent_at = Timestamp::from_second(timestamp).unwrap_or(now);
        if sent_at + throttle_minutes.minutes() > now {
            return Ok(false);
        }
    }

    laravel::cache::put(&cache_key, now.as_second(), forever()).await?;

    Ok(true)
}

/// `sendNotification($results)`: notifies the results that have a notification message (only
/// the failed ones with `only_on_failure`), on the channels that aren't throttled.
pub(crate) async fn send_notification(results: &[CheckResult]) -> laravel::Result<()> {
    let config = crate::config::current();

    let results_with_messages: Vec<CheckResult> = results
        .iter()
        .filter(|result| !result.get_notification_message().is_empty())
        .filter(|result| !config.only_on_failure || result.status == Status::Failed)
        .cloned()
        .collect();

    if results_with_messages.is_empty() {
        return Ok(());
    }

    let mut channels = Vec::new();
    for channel in config.notification_channels.iter().copied() {
        if !channels.contains(&channel) && should_send(&config, channel).await? {
            channels.push(channel);
        }
    }

    if channels.is_empty() {
        return Ok(());
    }

    let notifiable = HealthNotifiable::with_config(config.clone());
    let notification = CheckFailedNotification {
        results: results_with_messages,
        channels,
        config,
    };

    notification::to(&notifiable).send(notification).await?;

    Ok(())
}
