mod common;

use common::{CrashingCheck, FakeCheck, configure_with};
use laravel::testing::prelude::*;
use laravel_health::checks::{DebugModeCheck, UsedDiskSpaceCheck};
use laravel_health::{CheckExt, Health, HealthCheckResultHistoryItem, HealthServiceProvider, Status};

fn create() -> Application {
    configure_with(
        HealthServiceProvider::new()
            .check(UsedDiskSpaceCheck::new().fake_disk_usage_percentage(10))
            .check(FakeCheck::new(Status::Warning, "Getting close").name("Close")),
    )
    .create()
}

#[laravel::test(app = create)]
async fn health_check_stores_the_results_in_the_database(app: Application) -> laravel::Result<()> {
    app.command("health:check")
        .await
        .assert_successful()
        .assert_output_contains("Running check: Used Disk Space...")
        .assert_error_output_contains("All done!");

    let items = HealthCheckResultHistoryItem::query().get().await?;
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].check_name, "UsedDiskSpace");
    assert_eq!(items[0].check_label, "Used Disk Space");
    assert_eq!(items[0].status, "ok");
    assert_eq!(items[0].short_summary.as_deref(), Some("10%"));
    assert_eq!(items[0].meta, serde_json::json!({ "disk_space_used_percentage": 10 }));
    assert_eq!(items[1].status, "warning");
    assert_eq!(items[1].notification_message.as_deref(), Some("Getting close"));
    assert_eq!(items[0].batch, items[1].batch);

    Ok(())
}

#[laravel::test(app = create)]
async fn health_check_can_skip_storing_and_fail_the_command(app: Application) -> laravel::Result<()> {
    app.command("health:check --do-not-store-results --fail-command-on-failing-check")
        .await
        .assert_exit_code(1);

    assert_eq!(HealthCheckResultHistoryItem::query().count().await?, 0);

    Ok(())
}

fn create_with_crashing_check() -> Application {
    configure_with(
        HealthServiceProvider::new()
            .check(CrashingCheck::default())
            .check(DebugModeCheck::new().if_(false)),
    )
    .create()
}

#[laravel::test(app = create_with_crashing_check)]
async fn a_crashing_check_is_stored_as_crashed_and_skipped_checks_as_skipped(app: Application) -> laravel::Result<()> {
    app.command("health:check")
        .await
        .assert_successful()
        .assert_error_output_contains("The check named `Crashing` did not complete");

    let items = HealthCheckResultHistoryItem::query().get().await?;
    assert_eq!(items[0].status, "crashed");
    assert_eq!(items[1].check_name, "DebugMode");
    assert_eq!(items[1].status, "skipped");

    Ok(())
}

#[laravel::test(app = create)]
async fn paused_checks_dont_run(app: Application) -> laravel::Result<()> {
    app.command("health:pause").await.assert_successful();
    app.command("health:check")
        .await
        .assert_successful()
        .assert_error_output_contains("Checks paused");
    assert_eq!(HealthCheckResultHistoryItem::query().count().await?, 0);

    app.command("health:resume").await.assert_successful();
    app.command("health:check").await.assert_successful();
    assert_eq!(HealthCheckResultHistoryItem::query().count().await?, 2);

    Ok(())
}

#[laravel::test(app = create)]
async fn health_list_shows_the_latest_results(app: Application) {
    app.command("health:list")
        .await
        .assert_successful()
        .assert_output_contains("No checks have run yet...");

    app.command("health:list --fresh --fail-command-on-failing-check")
        .await
        .assert_exit_code(1)
        .assert_output_contains("Used Disk Space")
        .assert_output_contains("⇂ Getting close");
}

#[laravel::test(app = create)]
async fn duplicate_check_names_are_refused(_app: Application) -> laravel::Result<()> {
    let health = laravel::resolve::<Health>().await?;
    let error = health.check(UsedDiskSpaceCheck::new()).err().expect("a duplicate");

    assert!(
        error
            .to_string()
            .starts_with("You registered checks with a non-unique name: `UsedDiskSpace`.")
    );

    Ok(())
}

#[laravel::test(app = create)]
async fn old_history_items_are_pruned(app: Application) -> laravel::Result<()> {
    app.command("health:check").await.assert_successful();
    use laravel::time::ToSpan;
    app.travel(5.days());
    assert_eq!(HealthCheckResultHistoryItem::prune().await?, 2);

    Ok(())
}
