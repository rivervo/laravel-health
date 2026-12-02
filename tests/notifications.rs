mod common;

use common::{FakeCheck, configure_with};
use laravel::http::client;
use laravel::notification;
use laravel::testing::prelude::*;
use laravel_health::notifications::{CheckFailedNotification, SlackWebhook, Teams};
use laravel_health::{CheckExt, CheckResult, HealthConfig, HealthServiceProvider, NotificationChannel, Status};
use serde_json::json;

fn provider() -> HealthServiceProvider {
    HealthServiceProvider::new()
        .check(FakeCheck::new(Status::Ok, "").name("Fine"))
        .check(FakeCheck::new(Status::Failed, "The disk is full").name("Disk"))
        .check(FakeCheck::new(Status::Warning, "Almost full").name("Memory"))
}

fn create() -> Application {
    configure_with(provider())
        .with_config(|config, _| {
            config.section_mut::<HealthConfig>().mail_to = vec!["ops@example.com".to_owned()];
        })
        .create()
}

#[laravel::test(app = create)]
async fn a_failing_check_sends_the_notification_by_mail(app: Application) {
    let notifications = notification::fake();

    app.command("health:check").await.assert_successful();

    notifications.assert_sent_times::<CheckFailedNotification>(1);
    notifications.assert_sent_where::<CheckFailedNotification>(|sent| {
        let names: Vec<&str> = sent
            .notification()
            .results
            .iter()
            .map(|result| result.check_name.as_str())
            .collect();

        names == ["Disk", "Memory"]
            && sent.mail().is_some_and(|mail| {
                mail.subject() == "Some of the health checks on Laravel have failed"
                    && mail.html().is_some_and(|html| {
                        html.contains("The following checks reported warnings and errors:")
                            && html.contains("Disk: The disk is full")
                    })
            })
    });
}

#[laravel::test(app = create)]
async fn notifications_are_throttled_per_channel(app: Application) {
    let notifications = notification::fake();

    app.command("health:check").await.assert_successful();
    app.command("health:check").await.assert_successful();

    notifications.assert_sent_times::<CheckFailedNotification>(1);
}

fn create_without_throttle() -> Application {
    configure_with(provider())
        .with_config(|config, _| {
            let health = config.section_mut::<HealthConfig>();
            health.mail_to = vec!["ops@example.com".to_owned()];
            health.throttle_notifications_for_minutes = 0;
        })
        .create()
}

#[laravel::test(app = create_without_throttle)]
async fn a_zero_throttle_sends_every_notification(app: Application) {
    let notifications = notification::fake();

    app.command("health:check").await.assert_successful();
    app.command("health:check").await.assert_successful();

    notifications.assert_sent_times::<CheckFailedNotification>(2);
}

#[laravel::test(app = create)]
async fn the_throttle_ends_after_its_minutes(app: Application) -> laravel::Result<()> {
    let notifications = notification::fake();

    app.command("health:check").await.assert_successful();
    let sent_at: i64 = laravel::cache::get("health:latestNotificationSentAt:mail")
        .await?
        .expect("the throttle remembers the notification");
    laravel::cache::put(
        "health:latestNotificationSentAt:mail",
        sent_at - 61 * 60,
        laravel::time::ToSpan::days(1),
    )
    .await?;
    app.command("health:check").await.assert_successful();

    notifications.assert_sent_times::<CheckFailedNotification>(2);

    Ok(())
}

#[laravel::test(app = create)]
async fn no_notification_is_sent_with_no_notification(app: Application) {
    let notifications = notification::fake();

    app.command("health:check --no-notification").await.assert_successful();

    notifications.assert_nothing_sent();
}

fn create_disabled() -> Application {
    configure_with(provider())
        .with_config(|config, _| {
            config.section_mut::<HealthConfig>().notifications_enabled = false;
        })
        .create()
}

#[laravel::test(app = create_disabled)]
async fn no_notification_is_sent_when_notifications_are_disabled(app: Application) {
    let notifications = notification::fake();

    app.command("health:check").await.assert_successful();

    notifications.assert_nothing_sent();
}

fn create_healthy() -> Application {
    configure_with(HealthServiceProvider::new().check(FakeCheck::new(Status::Ok, "").name("Fine"))).create()
}

#[laravel::test(app = create_healthy)]
async fn no_notification_is_sent_when_no_result_has_a_message(app: Application) {
    let notifications = notification::fake();

    app.command("health:check").await.assert_successful();

    notifications.assert_nothing_sent();
}

fn create_only_on_failure() -> Application {
    configure_with(HealthServiceProvider::new().check(FakeCheck::new(Status::Warning, "Almost full").name("Memory")))
        .with_config(|config, _| {
            config.section_mut::<HealthConfig>().only_on_failure = true;
        })
        .create()
}

#[laravel::test(app = create_only_on_failure)]
async fn only_on_failure_leaves_out_warnings(app: Application) {
    let notifications = notification::fake();

    app.command("health:check").await.assert_successful();

    notifications.assert_nothing_sent();
}

fn create_with_webhooks() -> Application {
    configure_with(provider())
        .with_config(|config, _| {
            let health = config.section_mut::<HealthConfig>();
            health.notification_channels = vec![NotificationChannel::Slack, NotificationChannel::Teams];
            health.slack_webhook_url = "https://hooks.slack.test/services/abc".to_owned();
            health.slack_username = Some("Health".to_owned());
            health.slack_icon = Some(":ambulance:".to_owned());
            health.teams_webhook_url = "https://teams.test/workflows/abc".to_owned();
        })
        .create()
}

#[laravel::test(app = create_with_webhooks)]
async fn slack_and_teams_receive_their_messages(app: Application) {
    let http = client::fake();

    app.command("health:check").await.assert_successful();

    http.assert_sent_count(2);
    http.assert_sent(|request| {
        request.url() == "https://hooks.slack.test/services/abc"
            && request.data()
                == json!({
                    "text": "Some of the health checks on Laravel have failed.",
                    "username": "Health",
                    "icon_emoji": ":ambulance:",
                    "attachments": [
                        { "color": "#E01E5A", "title": "Disk", "text": "The disk is full" },
                        { "color": "#ECB22E", "title": "Memory", "text": "Almost full" },
                    ],
                })
    });
    http.assert_sent(|request| {
        let card = &request.data()["attachments"][0];

        request.url() == "https://teams.test/workflows/abc"
            && request.data()["type"] == "message"
            && card["contentType"] == "application/vnd.microsoft.card.adaptive"
            && card["content"]["body"][0]["text"] == "Some of the health checks on Laravel have failed."
            && card["content"]["body"][1]["items"][0]
                == json!({
                    "type": "TextBlock",
                    "text": "Disk — Failed",
                    "weight": "Bolder",
                    "color": "Attention",
                    "wrap": true,
                })
            && card["content"]["body"][2]["items"][1]["text"] == "Almost full"
    });
}

#[laravel::test(app = create_with_webhooks)]
async fn a_refused_webhook_fails_the_command(app: Application) {
    let _http = client::fake().with("https://teams.test/*", 500);

    app.command("health:check").await.assert_failed();
}

#[laravel::test(app = create)]
async fn the_slack_message_falls_back_to_danger_and_leaves_out_empty_fields(_app: Application) {
    let mut skipped = CheckResult::new(Status::Skipped).notification_message("Skipped");
    skipped.check_label = "Skipped check".to_owned();

    let slack = CheckFailedNotification::new(vec![skipped]).to_slack();

    assert_eq!(
        slack,
        json!({
            "text": "Some of the health checks on Laravel have failed.",
            "attachments": [{ "color": "danger", "title": "Skipped check", "text": "Skipped" }],
        })
    );
}

#[laravel::test(app = create_with_webhooks)]
async fn the_fake_records_the_webhook_messages(app: Application) {
    let notifications = notification::fake();

    app.command("health:check").await.assert_successful();

    notifications.assert_sent_where::<CheckFailedNotification>(|sent| {
        sent.mail().is_none()
            && sent
                .message::<SlackWebhook>()
                .is_some_and(|message| message["attachments"][0]["title"] == "Disk")
            && sent
                .message::<Teams>()
                .is_some_and(|message| message["type"] == "message")
    });
}
