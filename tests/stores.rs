mod common;

use common::{FakeCheck, configure_with};
use laravel::storage;
use laravel::testing::prelude::*;
use laravel_health::{
    CacheHealthResultStore, CheckExt, HealthConfig, HealthServiceProvider, JsonFileHealthResultStore, ResultStore,
    ResultStoreKind, Status, result_store,
};

fn provider() -> HealthServiceProvider {
    HealthServiceProvider::new()
        .check(FakeCheck::new(Status::Ok, "").name("Beta"))
        .check(FakeCheck::new(Status::Failed, "Broken").name("Alpha"))
}

fn create_with_cache_store() -> Application {
    configure_with(provider())
        .with_config(|config, _| {
            let health = config.section_mut::<HealthConfig>();
            health.result_stores = vec![ResultStoreKind::Cache];
            health.notifications_enabled = false;
        })
        .create()
}

#[laravel::test(app = create_with_cache_store)]
async fn the_cache_store_keeps_the_latest_results(app: Application) -> laravel::Result<()> {
    let store = result_store().expect("a store");
    assert!(store.latest_results().await?.is_none());

    app.command("health:check").await.assert_successful();

    let json: String = laravel::cache::get("health:storeResults").await?.expect("the results");
    let decoded: serde_json::Value = serde_json::from_str(&json)?;
    assert_eq!(decoded["checkResults"][0]["name"], "Beta");

    let results = store.latest_results().await?.expect("the results");
    let labels: Vec<&str> = results
        .stored_check_results
        .iter()
        .map(|result| result.label.as_str())
        .collect();
    assert_eq!(labels, ["Alpha", "Beta"]);
    assert!(results.contains_failing_check());

    Ok(())
}

#[laravel::test(app = create_with_cache_store)]
async fn the_cache_store_uses_its_store_and_key(_app: Application) -> laravel::Result<()> {
    let store = CacheHealthResultStore {
        store: Some("memory".to_owned()),
        cache_key: "custom:key".to_owned(),
    };

    let mut result = laravel_health::CheckResult::make().ok();
    result.check_name = "One".to_owned();
    result.check_label = "One".to_owned();
    store.save(&[result]).await?;

    let json: Option<String> = laravel::cache::store("memory")?.get("custom:key").await?;
    assert!(json.is_some_and(|json| json.contains("\"name\":\"One\"")));
    assert_eq!(
        store
            .latest_results()
            .await?
            .expect("results")
            .stored_check_results
            .len(),
        1
    );

    Ok(())
}

fn create_with_json_file_store() -> Application {
    configure_with(provider())
        .with_config(|config, _| {
            let health = config.section_mut::<HealthConfig>();
            health.result_stores = vec![ResultStoreKind::JsonFile];
            health.json_file_disk = Some("local".to_owned());
            health.json_file_path = "health/results.json".to_owned();
            health.notifications_enabled = false;
        })
        .create()
}

#[laravel::test(app = create_with_json_file_store)]
async fn the_json_file_store_keeps_the_latest_results(app: Application) -> laravel::Result<()> {
    let disk = storage::fake("local")?;
    let store = result_store().expect("a store");

    assert!(store.latest_results().await?.is_none());

    app.command("health:check").await.assert_successful();
    disk.assert_exists("health/results.json").await;

    let results = store.latest_results().await?.expect("the results");
    assert_eq!(results.stored_check_results.len(), 2);
    assert_eq!(results.stored_check_results[0].name, "Alpha");
    assert_eq!(
        results.stored_check_results[0].notification_message.as_deref(),
        Some("Broken")
    );

    app.command("health:check").await.assert_successful();
    let again = store.latest_results().await?.expect("the results");
    assert!(again.finished_at >= results.finished_at);

    Ok(())
}

#[laravel::test(app = create_with_json_file_store)]
async fn the_json_endpoint_reads_the_json_file_store(app: Application) -> laravel::Result<()> {
    let _disk = storage::fake("local")?;

    let response = app.get("/health.json").await;
    response.assert_ok();
    let json: serde_json::Value = serde_json::from_str(&response.text())?;
    assert_eq!(json["checkResults"].as_array().map(Vec::len), Some(2));

    let store = JsonFileHealthResultStore {
        disk: Some("local".to_owned()),
        path: "elsewhere.json".to_owned(),
    };
    assert!(store.latest_results().await?.is_none());

    Ok(())
}
