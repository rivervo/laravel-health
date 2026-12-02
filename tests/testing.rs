mod common;

use common::configure_with;
use laravel::testing::prelude::*;
use laravel_health::checks::{DebugModeCheck, EnvironmentCheck, UsedDiskSpaceCheck};
use laravel_health::{
    Check, CheckExt, CheckResult, FakeCheck, FakeHealth, FakeValues, Health, HealthConfig, HealthServiceProvider,
    Status, StoredCheckResults,
};

fn create() -> Application {
    configure_with(
        HealthServiceProvider::new()
            .check(UsedDiskSpaceCheck::new().fake_disk_usage_percentage(10))
            .check(DebugModeCheck::new())
            .check(EnvironmentCheck::new().label("Env")),
    )
    .with_config(|config, _| {
        config.section_mut::<HealthConfig>().notifications_enabled = false;
    })
    .create()
}

async fn stored_statuses() -> laravel::Result<Vec<(String, String)>> {
    let results: StoredCheckResults = laravel_health::result_store()
        .expect("a store")
        .latest_results()
        .await?
        .expect("results");

    Ok(results
        .stored_check_results
        .into_iter()
        .map(|result| (result.name, result.status))
        .collect())
}

#[laravel::test(app = create)]
async fn faked_checks_return_their_fake_results(app: Application) -> laravel::Result<()> {
    let health = laravel::resolve::<Health>().await?;
    health.fake(
        FakeHealth::new()
            .check::<UsedDiskSpaceCheck>(CheckResult::make().failed("The disk is full"))
            .check::<DebugModeCheck>(FakeCheck::result(CheckResult::make().ok(), Some(false)))
            .check_with(|check: &EnvironmentCheck| CheckResult::make().warning(check.get_label())),
    );

    let checks = health.registered_checks();
    assert_eq!(checks[0].get_name(), "UsedDiskSpace");
    assert_eq!(checks[2].get_label(), "Env");
    assert!(checks[0].downcast_ref::<FakeCheck>().is_some());

    app.command("health:check").await.assert_successful();

    let statuses = stored_statuses().await?;
    assert!(statuses.contains(&("UsedDiskSpace".to_owned(), "failed".to_owned())));
    assert!(statuses.contains(&("DebugMode".to_owned(), "skipped".to_owned())));
    assert!(statuses.contains(&("Environment".to_owned(), "warning".to_owned())));

    Ok(())
}

#[laravel::test(app = create)]
async fn checks_that_are_not_faked_run_as_usual(app: Application) -> laravel::Result<()> {
    laravel::resolve::<Health>()
        .await?
        .fake(FakeHealth::new().check::<DebugModeCheck>(CheckResult::make().failed("Debug!")));

    app.command("health:check").await.assert_successful();

    let statuses = stored_statuses().await?;
    assert!(statuses.contains(&("UsedDiskSpace".to_owned(), "ok".to_owned())));
    assert!(statuses.contains(&("DebugMode".to_owned(), "failed".to_owned())));

    Ok(())
}

#[laravel::test(app = create)]
async fn a_fake_keeps_the_conditions_of_the_faked_check_without_should_run(_app: Application) -> laravel::Result<()> {
    let faked = FakeCheck::fake(
        std::sync::Arc::new(DebugModeCheck::new().unless(true)),
        FakeValues::from(CheckResult::make().ok()),
    );
    assert!(!faked.should_run());
    assert_eq!(faked.run().await?.status, Status::Ok);

    let forced = FakeCheck::fake(
        std::sync::Arc::new(DebugModeCheck::new().unless(true)),
        FakeCheck::result(CheckResult::make().ok(), Some(true)),
    );
    assert!(forced.should_run());
    assert_eq!(forced.fake_values().should_run(), Some(true));

    Ok(())
}
