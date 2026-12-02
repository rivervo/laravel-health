mod common;

use common::{CrashingCheck, FakeCheck, configure_with};
use laravel::http::client;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use laravel_health::checks::{
    CacheCheck, DatabaseCheck, DebugModeCheck, EnvironmentCheck, PingCheck, QueueCheck, ScheduleCheck,
    UsedDiskSpaceCheck,
};
use laravel_health::{Check, CheckExt, CheckResult, HealthServiceProvider, Status};

fn create() -> Application {
    configure_with(HealthServiceProvider::new()).create()
}

#[laravel::test(app = create)]
async fn a_check_has_a_name_and_label_from_its_type(_app: Application) {
    let check = UsedDiskSpaceCheck::new();
    assert_eq!(check.get_name(), "UsedDiskSpace");
    assert_eq!(check.get_label(), "Used Disk Space");

    let check = UsedDiskSpaceCheck::new().name("disk").label("My disk");
    assert_eq!(check.get_name(), "disk");
    assert_eq!(check.get_label(), "My disk");

    assert_eq!(CrashingCheck::default().get_name(), "Crashing");
}

#[laravel::test(app = create)]
async fn conditions_decide_whether_a_check_runs(_app: Application) {
    assert!(DebugModeCheck::new().should_run());
    assert!(!DebugModeCheck::new().if_(false).should_run());
    assert!(DebugModeCheck::new().if_(|| true).should_run());
    assert!(!DebugModeCheck::new().unless(true).should_run());
    assert!(DebugModeCheck::new().unless(|| false).should_run());
}

#[laravel::test(app = create)]
async fn frequencies_decide_when_a_check_runs(app: Application) {
    app.travel_to("2026-01-05T10:00:00Z".parse::<laravel::time::Timestamp>().unwrap());
    assert!(DebugModeCheck::new().every_five_minutes().should_run());
    assert!(DebugModeCheck::new().hourly().should_run());
    assert!(DebugModeCheck::new().daily_at("10:00").should_run());
    assert!(!DebugModeCheck::new().daily().should_run());

    app.travel(3.minutes());
    assert!(!DebugModeCheck::new().every_five_minutes().should_run());
    assert!(DebugModeCheck::new().every_minute().should_run());
    assert!(DebugModeCheck::new().cron("3 10 * * *").should_run());
}

#[laravel::test(app = create)]
async fn the_remaining_frequencies_build_laravels_expressions(app: Application) {
    let expression = |check: DebugModeCheck| check.options().expression();

    assert_eq!(expression(DebugModeCheck::new().every_thirty_seconds()), "* * * * *");
    assert_eq!(
        expression(DebugModeCheck::new().hourly_at_minutes([15, 45])),
        "15,45 * * * *"
    );
    assert_eq!(expression(DebugModeCheck::new().every_odd_hour(5)), "5 1-23/2 * * *");
    assert_eq!(expression(DebugModeCheck::new().every_two_hours_at(7)), "7 */2 * * *");
    assert_eq!(expression(DebugModeCheck::new().twice_daily(1, 13)), "0 1,13 * * *");
    assert_eq!(
        expression(DebugModeCheck::new().twice_daily_at(1, 13, 15)),
        "15 1,13 * * *"
    );
    assert_eq!(
        expression(DebugModeCheck::new().weekdays().daily_at("13:15")),
        "15 13 * * 1-5"
    );
    assert_eq!(expression(DebugModeCheck::new().weekends()), "* * * * 6,0");
    assert_eq!(expression(DebugModeCheck::new().sundays()), "* * * * 0");
    assert_eq!(expression(DebugModeCheck::new().on_days([1, 3])), "* * * * 1,3");
    assert_eq!(expression(DebugModeCheck::new().weekly_on(1, "8:00")), "0 8 * * 1");
    assert_eq!(expression(DebugModeCheck::new().monthly_on(4, "15:00")), "0 15 4 * *");
    assert_eq!(
        expression(DebugModeCheck::new().twice_monthly(1, 16, "13:00")),
        "0 13 1,16 * *"
    );
    assert_eq!(expression(DebugModeCheck::new().quarterly()), "0 0 1 1-12/3 *");
    assert_eq!(
        expression(DebugModeCheck::new().quarterly_on(4, "14:00")),
        "0 14 4 1-12/3 *"
    );
    assert_eq!(expression(DebugModeCheck::new().yearly()), "0 0 1 1 *");
    assert_eq!(expression(DebugModeCheck::new().yearly_on(6, 1, "17:00")), "0 17 1 6 *");

    app.travel_to("2026-02-10T10:00:00Z".parse::<laravel::time::Timestamp>().unwrap());
    assert_eq!(
        expression(DebugModeCheck::new().last_day_of_month("15:00")),
        "0 15 28 * *"
    );

    // 10:00 UTC is 11:00 in Amsterdam in February.
    assert!(
        DebugModeCheck::new()
            .daily_at("11:00")
            .timezone("Europe/Amsterdam")
            .should_run()
    );
    assert!(
        !DebugModeCheck::new()
            .daily_at("10:00")
            .timezone("Europe/Amsterdam")
            .should_run()
    );
}

#[laravel::test(app = create)]
async fn the_used_disk_space_check_warns_and_fails_on_thresholds(_app: Application) -> laravel::Result<()> {
    let result = UsedDiskSpaceCheck::new().fake_disk_usage_percentage(0).run().await?;
    assert_eq!(result.status, Status::Ok);
    assert_eq!(result.short_summary, "0%");

    let result = UsedDiskSpaceCheck::new().fake_disk_usage_percentage(71).run().await?;
    assert_eq!(result.status, Status::Warning);
    assert_eq!(result.notification_message, "The disk is almost full (71% used).");

    let result = UsedDiskSpaceCheck::new().fake_disk_usage_percentage(91).run().await?;
    assert_eq!(result.status, Status::Failed);
    assert_eq!(result.meta, serde_json::json!({ "disk_space_used_percentage": 91 }));

    let real = UsedDiskSpaceCheck::new().run().await?;
    assert!(real.short_summary.ends_with('%'));

    Ok(())
}

#[laravel::test(app = create)]
async fn the_debug_mode_check_compares_the_debug_mode(_app: Application) -> laravel::Result<()> {
    let debug = laravel::config().app.debug;

    let result = DebugModeCheck::new().expected_to_be(debug).run().await?;
    assert_eq!(result.status, Status::Ok);

    let result = DebugModeCheck::new().expected_to_be(!debug).run().await?;
    assert_eq!(result.status, Status::Failed);
    assert_eq!(
        result.notification_message,
        format!(
            "The debug mode was expected to be `{}`, but actually was `{}`",
            !debug, debug
        )
    );

    Ok(())
}

#[laravel::test(app = create)]
async fn the_environment_check_compares_the_environment(_app: Application) -> laravel::Result<()> {
    let result = EnvironmentCheck::new().expect_environment("testing").run().await?;
    assert_eq!(result.status, Status::Ok);
    assert_eq!(result.short_summary, "testing");

    let result = EnvironmentCheck::new().run().await?;
    assert_eq!(result.status, Status::Failed);
    assert_eq!(
        result.get_notification_message(),
        "The environment was expected to be `production`, but actually was `testing`"
    );

    Ok(())
}

#[laravel::test(app = create)]
async fn the_cache_check_writes_and_reads_the_cache(_app: Application) -> laravel::Result<()> {
    let result = CacheCheck::new().run().await?;
    assert_eq!(result.status, Status::Ok);

    let result = CacheCheck::new().driver("does-not-exist").run().await?;
    assert_eq!(result.status, Status::Failed);
    assert!(
        result
            .notification_message
            .starts_with("An exception occurred with the application cache")
    );

    Ok(())
}

#[laravel::test(app = create)]
async fn the_database_check_connects_to_the_database(_app: Application) -> laravel::Result<()> {
    let result = DatabaseCheck::new().run().await?;
    assert_eq!(result.status, Status::Ok);

    let result = DatabaseCheck::new().connection_name("does-not-exist").run().await?;
    assert_eq!(result.status, Status::Failed);
    assert!(
        result
            .notification_message
            .starts_with("Could not connect to the database")
    );

    Ok(())
}

fn create_with_schedule_check() -> Application {
    configure_with(HealthServiceProvider::new().check(ScheduleCheck::new())).create()
}

#[laravel::test(app = create_with_schedule_check)]
async fn the_schedule_check_reads_the_heartbeat(app: Application) -> laravel::Result<()> {
    let check = ScheduleCheck::new();

    let result = check.run().await?;
    assert_eq!(result.status, Status::Failed);
    assert_eq!(result.notification_message, "The schedule did not run yet.");

    app.freeze_second();
    app.command("health:schedule-check-heartbeat").await.assert_successful();
    assert_eq!(check.run().await?.status, Status::Ok);

    app.travel(1.minute());
    assert_eq!(check.run().await?.status, Status::Ok);

    app.travel(1.minute());
    let result = check.run().await?;
    assert_eq!(result.status, Status::Failed);
    assert_eq!(
        result.notification_message,
        "The last run of the schedule was more than 2 minutes ago."
    );

    Ok(())
}

#[laravel::test(app = create)]
async fn the_schedule_heartbeat_command_needs_the_schedule_check(app: Application) {
    app.command("health:schedule-check-heartbeat")
        .await
        .assert_failed()
        .assert_error_output_contains("you should register the `laravel_health::ScheduleCheck`");
}

fn create_with_queue_check() -> Application {
    configure_with(HealthServiceProvider::new().check(QueueCheck::new()))
        .with_envs([("QUEUE_CONNECTION", "sync")])
        .create()
}

#[laravel::test(app = create_with_queue_check)]
async fn the_queue_check_reads_the_heartbeat_of_each_queue(app: Application) -> laravel::Result<()> {
    let check = QueueCheck::new();

    let result = check.run().await?;
    assert_eq!(result.status, Status::Failed);
    assert_eq!(result.meta, serde_json::json!(["The `default` queue did not run yet."]));

    app.freeze_second();
    app.command("health:queue-check-heartbeat").await.assert_successful();
    assert_eq!(check.run().await?.status, Status::Ok);

    app.travel(6.minutes());
    let result = check.run().await?;
    assert_eq!(result.status, Status::Failed);
    assert_eq!(
        result.meta,
        serde_json::json!(["The last run of the `default` queue was more than 6 minutes ago."])
    );

    Ok(())
}

#[laravel::test(app = create)]
async fn the_queue_check_warns_before_it_fails_with_fail_after_minutes(app: Application) -> laravel::Result<()> {
    let check = QueueCheck::new().fail_after_minutes(2);

    assert_eq!(check.run().await?.status, Status::Warning);
    app.travel(1.minute());
    assert_eq!(check.run().await?.status, Status::Warning);
    app.travel(1.minute());
    assert_eq!(check.run().await?.status, Status::Failed);

    Ok(())
}

#[laravel::test(app = create)]
async fn the_ping_check_requests_the_url(_app: Application) -> laravel::Result<()> {
    let _http = client::fake()
        .with("https://up.test/*", 200)
        .with("https://down.test/*", 500);

    let result = PingCheck::new().url("https://up.test/ping").run().await?;
    assert_eq!(result.status, Status::Ok);
    assert_eq!(result.short_summary, "Reachable");

    let result = PingCheck::new().url("https://down.test/ping").run().await?;
    assert_eq!(result.status, Status::Failed);
    assert_eq!(result.short_summary, "Unreachable");
    assert_eq!(result.notification_message, "Pinging Ping failed.");

    let result = PingCheck::new()
        .url("https://down.test/ping")
        .failure_message("Down!")
        .run()
        .await?;
    assert_eq!(result.notification_message, "Down!");

    let result = PingCheck::new().run().await?;
    assert_eq!(result.status, Status::Failed);
    assert_eq!(
        result.short_summary,
        "When using the `PingCheck` you must call `url` to pass the URL you want to ping."
    );

    Ok(())
}

#[test]
fn notification_messages_replace_meta_placeholders() {
    let result = CheckResult::make()
        .meta(serde_json::json!({ "actual": "local", "expected": "production" }))
        .failed("expected :expected, got :actual (:Actual)");

    assert_eq!(
        result.get_notification_message(),
        "expected production, got local (Local)"
    );
    assert_eq!(CheckResult::make().get_short_summary(), "Ok");
    assert_eq!(FakeCheck::new(Status::Ok, "").get_name(), "Fake");
}
