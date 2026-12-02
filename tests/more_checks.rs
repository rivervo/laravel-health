mod common;

use std::fs;
use std::time::{Duration, SystemTime};

use common::configure_with;
use laravel::config::broadcasting::Reverb;
use laravel::http::client;
use laravel::storage;
use laravel::testing::prelude::*;
use laravel::time::{Dates, Timestamp, ToSpan};
use laravel_health::checks::{
    BackupsCheck, DatabaseConnectionCountCheck, DatabaseSizeCheck, DatabaseTableSizeCheck,
    FlareErrorOccurrenceCountCheck, MeilisearchCheck, ReverbCheck,
};
use laravel_health::{Check, CheckExt, HealthServiceProvider, Status};
use serde_json::json;

fn create() -> Application {
    configure_with(HealthServiceProvider::new()).create()
}

#[laravel::test(app = create)]
async fn the_database_checks_do_not_support_sqlite(_app: Application) {
    let message = "The database driver `sqlite` is not supported by this package.";

    let error = DatabaseConnectionCountCheck::new().run().await.unwrap_err();
    assert_eq!(error.to_string(), message);

    let error = DatabaseSizeCheck::new().run().await.unwrap_err();
    assert_eq!(error.to_string(), message);

    let error = DatabaseTableSizeCheck::new().table("users", 1).run().await.unwrap_err();
    assert_eq!(error.to_string(), message);
}

#[laravel::test(app = create)]
async fn the_table_size_check_without_tables_is_ok(_app: Application) -> laravel::Result<()> {
    let result = DatabaseTableSizeCheck::new().run().await?;

    assert_eq!(result.status, Status::Ok);
    assert_eq!(result.short_summary, "Table sizes are ok");

    Ok(())
}

/// A directory of backups for one test, removed when it ends.
struct Backups(std::path::PathBuf);

impl Backups {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("laravel-health-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn add(&self, name: &str, megabytes: usize, age: Duration) {
        let path = self.0.join(name);
        fs::write(&path, vec![0_u8; megabytes * 1024 * 1024]).unwrap();
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(SystemTime::now() - age)
            .unwrap();
    }

    fn glob(&self) -> String {
        format!("{}/*.zip", self.0.display())
    }
}

impl Drop for Backups {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const DAY: Duration = Duration::from_secs(86_400);

#[laravel::test(app = create)]
async fn the_backups_check_reads_local_backups(_app: Application) -> laravel::Result<()> {
    let backups = Backups::new("local");

    let result = BackupsCheck::new().located_at(backups.glob()).run().await?;
    assert_eq!(result.status, Status::Failed);
    assert_eq!(result.notification_message, "No backups found");

    backups.add("first.zip", 1, 3 * DAY);
    backups.add("second.zip", 1, DAY);
    backups.add("third.zip", 0, Duration::from_secs(60));
    backups.add("ignored.txt", 0, Duration::ZERO);

    let result = BackupsCheck::new().located_at(backups.glob()).run().await?;
    assert_eq!(result.status, Status::Ok);
    assert_eq!(result.meta["backup_count"], 3);
    assert_eq!(result.meta["minimum_size"], "0MB");

    let result = BackupsCheck::new()
        .located_at(backups.glob())
        .number_of_backups(Some(4), None)
        .run()
        .await?;
    assert_eq!(result.notification_message, "Not enough backups found");

    let result = BackupsCheck::new()
        .located_at(backups.glob())
        .number_of_backups(None, Some(2))
        .run()
        .await?;
    assert_eq!(result.notification_message, "Too many backups found");

    let now = laravel::now().timestamp();
    let result = BackupsCheck::new()
        .located_at(backups.glob())
        .youngest_back_should_have_been_made_before(now.minus(5.minutes()))
        .run()
        .await?;
    assert_eq!(result.status, Status::Ok);

    let result = BackupsCheck::new()
        .located_at(backups.glob())
        .youngest_back_should_have_been_made_before(now.plus(5.minutes()))
        .run()
        .await?;
    assert_eq!(result.notification_message, "The youngest backup was too old");

    let result = BackupsCheck::new()
        .located_at(backups.glob())
        .oldest_back_should_have_been_made_after(now.minus(2.days()))
        .run()
        .await?;
    assert_eq!(result.status, Status::Ok);

    let result = BackupsCheck::new()
        .located_at(backups.glob())
        .oldest_back_should_have_been_made_after(now.minus(4.days()))
        .run()
        .await?;
    assert_eq!(result.notification_message, "The oldest backup was too young");

    let result = BackupsCheck::new()
        .located_at(backups.glob())
        .at_least_size_in_mb(1)
        .run()
        .await?;
    assert_eq!(result.status, Status::Ok);

    let result = BackupsCheck::new()
        .located_at(backups.glob())
        .at_least_size_in_mb(2)
        .run()
        .await?;
    assert_eq!(result.notification_message, "Backups are not large enough");

    // The youngest backup is 0 MB, but the oldest is 1 MB: one large enough backup passes.
    let result = BackupsCheck::new()
        .located_at(backups.glob())
        .at_least_size_in_mb(1)
        .only_check_size_on_first_and_last(true)
        .run()
        .await?;
    assert_eq!(result.status, Status::Ok);

    Ok(())
}

#[laravel::test(app = create)]
async fn the_backups_check_reads_a_disk_and_dates_from_file_names(_app: Application) -> laravel::Result<()> {
    let disk = storage::fake("local")?;
    disk.put("my-app/2026-01-01-10-00-00.zip", vec![0_u8; 1024 * 1024])
        .await?;
    disk.put("my-app/2026-01-03-10-00-00.zip", vec![0_u8; 10]).await?;

    let result = BackupsCheck::new()
        .on_disk("local")
        .located_at("my-app")
        .parse_modified_format("Y-m-d-H-i-s")
        .at_least_size_in_mb(1)
        .youngest_back_should_have_been_made_before("2026-01-02T00:00:00Z".parse::<Timestamp>()?)
        .run()
        .await?;

    assert_eq!(result.status, Status::Ok);
    assert_eq!(result.meta["backup_count"], 2);
    assert_eq!(result.meta["youngest_backup"], "2026-01-03 10:00:00");
    assert_eq!(result.meta["oldest_backup"], "2026-01-01 10:00:00");

    let result = BackupsCheck::new()
        .on_disk("local")
        .located_at("my-app")
        .parse_modified_format("Y-m-d-H-i-s")
        .youngest_back_should_have_been_made_before("2026-01-04T00:00:00Z".parse::<Timestamp>()?)
        .run()
        .await?;
    assert_eq!(result.notification_message, "The youngest backup was too old");

    Ok(())
}

#[laravel::test(app = create)]
async fn the_meilisearch_check_reads_the_health_endpoint(_app: Application) -> laravel::Result<()> {
    let http = client::fake()
        .with("http://127.0.0.1:7700/*", json!({ "status": "available" }))
        .with("http://down.test/*", client::failed_connection())
        .with("http://broken.test/*", json!({ "other": true }))
        .with("http://busy.test/*", json!({ "status": "indexing" }));

    let result = MeilisearchCheck::new().token("secret").run().await?;
    assert_eq!(result.status, Status::Ok);
    assert_eq!(result.short_summary, "Available");
    http.assert_sent(|request| request.has_header("authorization", "Bearer secret"));

    let result = MeilisearchCheck::new().url("http://down.test/health").run().await?;
    assert_eq!(result.status, Status::Failed);
    assert_eq!(result.short_summary, "Unreachable");
    assert_eq!(result.notification_message, "Could not reach http://down.test/health.");

    let result = MeilisearchCheck::new().url("http://broken.test/health").run().await?;
    assert_eq!(result.short_summary, "Invalid response");
    assert_eq!(
        result.notification_message,
        "The response did not contain a `status` key."
    );

    let result = MeilisearchCheck::new().url("http://busy.test/health").run().await?;
    assert_eq!(result.short_summary, "Indexing");
    assert_eq!(
        result.notification_message,
        "The health check returned a status `indexing`."
    );

    let check = MeilisearchCheck::new().label("Search");
    assert_eq!(check.get_label(), "Meilisearch");

    Ok(())
}

#[laravel::test(app = create)]
async fn the_flare_check_counts_errors(_app: Application) -> laravel::Result<()> {
    let http = client::fake().with("https://flareapp.io/*", json!({ "count": 600 }));

    let check = FlareErrorOccurrenceCountCheck::new().project_id(42).api_token("token");
    assert_eq!(check.get_label(), "Flare error count");
    assert_eq!(check.clone().label("Errors").get_label(), "Errors");

    let result = check.run().await?;
    assert_eq!(result.status, Status::Warning);
    assert_eq!(result.short_summary, "600 errors in past 60 minutes");
    assert_eq!(
        result.notification_message,
        "In the past 60 minutes, 600 errors occurred."
    );
    assert_eq!(result.meta, json!({ "count": 600 }));

    http.assert_sent(|request| {
        request
            .url()
            .starts_with("https://flareapp.io/api/projects/42/error-occurrence-count?")
            && request.url().contains("api_token=token")
            && request.has_header("accept", "application/json")
    });

    let result = check.clone().fail_when_more_errors_received_than(599).run().await?;
    assert_eq!(result.status, Status::Failed);

    let result = check
        .warn_when_more_errors_received_than(1000)
        .fail_when_more_errors_received_than(2000)
        .period_in_minutes(5)
        .run()
        .await?;
    assert_eq!(result.status, Status::Ok);
    assert_eq!(result.short_summary, "600 errors in past 5 minutes");

    Ok(())
}

fn create_with_reverb() -> Application {
    configure_with(HealthServiceProvider::new())
        .with_config(|config, _| {
            config.broadcasting.add_connection(
                "reverb",
                Reverb::new("app-1", "key", "secret").endpoint("http://reverb.test:8080"),
            );
            config.broadcasting.add_connection(
                "unset",
                Reverb::new("", "key", "secret").endpoint("http://reverb.test:8080"),
            );
        })
        .create()
}

#[laravel::test(app = create_with_reverb)]
async fn the_reverb_check_lists_the_channels(_app: Application) -> laravel::Result<()> {
    let http = client::fake().with("http://reverb.test:8080/*", json!({ "channels": [] }));

    let result = ReverbCheck::new().run().await?;
    assert_eq!(result.status, Status::Ok);
    assert_eq!(result.short_summary, "Connected");
    assert_eq!(
        result.meta,
        json!({ "connection_name": "reverb", "host": "reverb.test" })
    );
    http.assert_sent(|request| {
        request
            .url()
            .starts_with("http://reverb.test:8080/apps/app-1/channels?auth_key=key&auth_timestamp=")
            && request.url().contains("&auth_version=1.0&auth_signature=")
    });

    let result = ReverbCheck::new().connection_name("log").run().await?;
    assert_eq!(result.short_summary, "Not configured");
    assert_eq!(
        result.notification_message,
        "The broadcasting connection `log` does not exist or does not use the `reverb` driver."
    );

    let result = ReverbCheck::new().connection_name("unset").run().await?;
    assert_eq!(
        result.notification_message,
        "The `app_id` of broadcasting connection `unset` is not set."
    );

    Ok(())
}

#[laravel::test(app = create_with_reverb)]
async fn the_reverb_check_reports_refusals_and_outages(_app: Application) -> laravel::Result<()> {
    let _http = client::fake().with("http://reverb.test:8080/*", 401);
    let result = ReverbCheck::new().run().await?;
    assert_eq!(result.short_summary, "Unauthorized");
    assert_eq!(
        result.notification_message,
        "The Reverb server rejected the credentials of broadcasting connection `reverb`."
    );

    let _http = client::fake().with("http://reverb.test:8080/*", 500);
    let result = ReverbCheck::new().run().await?;
    assert_eq!(result.short_summary, "Unexpected response");
    assert_eq!(
        result.notification_message,
        "The Reverb server returned an unexpected status code `500`."
    );

    let _http = client::fake().with("http://reverb.test:8080/*", json!({ "other": [] }));
    let result = ReverbCheck::new().run().await?;
    assert_eq!(
        result.notification_message,
        "The Reverb server did not return a channel listing."
    );

    let _http = client::fake().with("http://reverb.test:8080/*", "not json");
    let result = ReverbCheck::new().run().await?;
    assert_eq!(
        result.notification_message,
        "The Reverb server did not return a valid channel listing."
    );

    let _http = client::fake().with("http://reverb.test:8080/*", client::failed_connection());
    let result = ReverbCheck::new().run().await?;
    assert_eq!(result.short_summary, "Unreachable");
    assert_eq!(result.notification_message, "Could not reach the Reverb server.");

    Ok(())
}

#[test]
#[should_panic(expected = "The Reverb check timeout must be at least one second.")]
fn the_reverb_timeout_is_at_least_a_second() {
    let _ = ReverbCheck::new().timeout(0);
}

#[cfg(feature = "redis")]
mod redis {
    use laravel::testing::prelude::*;
    use laravel_health::checks::{RedisCheck, RedisMemoryUsageCheck};
    use laravel_health::{Check, HealthServiceProvider, Status};
    use serde_json::json;

    use super::common::configure_with;

    fn create() -> Application {
        configure_with(HealthServiceProvider::new()).create()
    }

    #[laravel::test(app = create)]
    async fn the_redis_memory_check_compares_the_usage_with_thresholds(_app: Application) -> laravel::Result<()> {
        let result = RedisMemoryUsageCheck::new()
            .fake_memory_usage_in_mb(100.5)
            .run()
            .await?;
        assert_eq!(result.status, Status::Ok);
        assert_eq!(result.short_summary, "100.5 MB used");
        assert_eq!(
            result.meta,
            json!({ "connection_name": "default", "memory_usage": 100.5 })
        );

        let result = RedisMemoryUsageCheck::new()
            .fake_memory_usage_in_mb(100.5)
            .warn_when_above_mb(100.0)
            .run()
            .await?;
        assert_eq!(result.status, Status::Warning);
        assert_eq!(
            result.notification_message,
            "Redis memory usage is 100.5 MB. The warning threshold is 100 MB."
        );

        let result = RedisMemoryUsageCheck::new()
            .fake_memory_usage_in_mb(600.0)
            .run()
            .await?;
        assert_eq!(result.status, Status::Failed);
        assert_eq!(
            result.notification_message,
            "Redis memory usage is 600 MB. The fail threshold is 500 MB."
        );

        Ok(())
    }

    fn create_with_redis() -> Application {
        let url = std::env::var("HEALTH_TEST_REDIS_URL").unwrap_or_else(|_| "redis://127.0.0.1:6399".to_owned());
        configure_with(HealthServiceProvider::new())
            .with_envs([("REDIS_URL", url)])
            .create()
    }

    /// Needs a Redis server: `HEALTH_TEST_REDIS_URL`, `redis://127.0.0.1:6399` by default.
    #[laravel::test(app = create_with_redis)]
    #[ignore = "needs a Redis server"]
    async fn the_redis_checks_talk_to_redis(_app: Application) -> laravel::Result<()> {
        let result = RedisCheck::new().run().await?;
        assert_eq!(result.status, Status::Ok);
        assert_eq!(result.meta, json!({ "connection_name": "default" }));

        let result = RedisMemoryUsageCheck::new().run().await?;
        assert_eq!(result.status, Status::Ok);
        assert!(result.meta["memory_usage"].as_f64().is_some_and(|usage| usage > 0.0));

        let result = RedisCheck::new().connection_name("missing").run().await?;
        assert_eq!(result.status, Status::Failed);
        assert!(
            result
                .notification_message
                .starts_with("An exception occurred when connecting to Redis: `")
        );

        Ok(())
    }
}

#[cfg(feature = "mysql")]
mod mysql {
    use laravel::db;
    use laravel::testing::prelude::*;
    use laravel_health::checks::{DatabaseConnectionCountCheck, DatabaseSizeCheck, DatabaseTableSizeCheck};
    use laravel_health::{Check, HealthServiceProvider, Status};

    use super::common::configure_with;

    fn create_with_mysql() -> Application {
        let url = std::env::var("HEALTH_TEST_MYSQL_URL")
            .or_else(|_| std::env::var("DB_HEALTH_TEST_MYSQL_URL"))
            .unwrap_or_else(|_| "mysql://root:secret@127.0.0.1:3397/health".to_owned());
        configure_with(HealthServiceProvider::new())
            .with_envs([("DATABASE_URL", url)])
            .create()
    }

    /// Needs MySQL: `HEALTH_TEST_MYSQL_URL`, `mysql://root:secret@127.0.0.1:3397/health` by default.
    #[laravel::test(app = create_with_mysql)]
    #[ignore = "needs a MySQL server"]
    async fn the_database_checks_measure_mysql(_app: Application) -> laravel::Result<()> {
        db::query!("CREATE TABLE IF NOT EXISTS health_size_test (id INT PRIMARY KEY, body TEXT)")
            .statement()
            .await?;

        let result = DatabaseConnectionCountCheck::new().run().await?;
        assert_eq!(result.status, Status::Ok);
        let count = result.meta["connection_count"].as_i64().unwrap();
        assert!(count >= 1);
        assert_eq!(
            result.short_summary,
            format!("{count} {}", if count == 1 { "connection" } else { "connections" })
        );

        let result = DatabaseConnectionCountCheck::new()
            .fail_when_more_connections_than(0)
            .run()
            .await?;
        assert_eq!(result.status, Status::Failed);
        assert_eq!(
            result.notification_message,
            format!("There are too many database connections ({count} connections)")
        );

        let result = DatabaseSizeCheck::new().run().await?;
        assert_eq!(result.status, Status::Ok);
        assert_eq!(result.short_summary, "0 GB");

        let result = DatabaseSizeCheck::new().fail_when_size_above_gb(0.0).run().await?;
        assert_eq!(result.status, Status::Failed);
        assert_eq!(
            result.notification_message,
            "Database size is 0 GB, which is above the threshold of 0 GB"
        );

        let result = DatabaseTableSizeCheck::new()
            .table("health_size_test", 100)
            .run()
            .await?;
        assert_eq!(result.status, Status::Ok);
        assert_eq!(result.meta["health_size_test"]["maxSize"], 100);
        assert!(result.meta["health_size_test"]["actualSize"].as_f64().unwrap() > 0.0);

        let result = DatabaseTableSizeCheck::new()
            .table("health_size_test", 0)
            .table("health_check_result_history_items", 0)
            .run()
            .await?;
        assert_eq!(result.status, Status::Failed);
        assert!(
            result
                .notification_message
                .starts_with("These tables are too big: `health_size_test` (")
        );
        assert!(
            result
                .notification_message
                .contains(" MB) and `health_check_result_history_items` (")
        );

        Ok(())
    }
}

#[cfg(feature = "horizon")]
mod horizon {
    use laravel::http::client;
    use laravel::testing::prelude::*;
    use laravel_health::checks::HorizonCheck;
    use laravel_health::{Check, CheckExt, HealthServiceProvider, Status};
    use laravel_horizon::HorizonConfig;
    use laravel_horizon::repositories::supervisors::{MasterRecord, MasterSupervisorRepository};

    use super::common::configure_with;

    fn create_without_horizon_connection() -> Application {
        configure_with(HealthServiceProvider::new())
            .with_config(|config, _| {
                config.set(HorizonConfig {
                    use_connection: "missing".to_owned(),
                    ..HorizonConfig::default()
                });
            })
            .create()
    }

    #[laravel::test(app = create_without_horizon_connection)]
    async fn the_horizon_check_fails_without_horizon(_app: Application) -> laravel::Result<()> {
        let result = HorizonCheck::new().run().await?;

        assert_eq!(result.status, Status::Failed);
        assert_eq!(
            result.notification_message,
            "Horizon does not seem to be installed correctly."
        );

        Ok(())
    }

    fn create_with_redis() -> Application {
        let url = std::env::var("HEALTH_TEST_REDIS_URL").unwrap_or_else(|_| "redis://127.0.0.1:6399".to_owned());
        let prefix = format!("health-horizon-test-{}:", std::process::id());
        configure_with(HealthServiceProvider::new())
            .with_envs([
                ("REDIS_URL", url),
                ("HORIZON_PREFIX", prefix),
                ("HORIZON_HEARTBEAT_URL", "https://beat.test/horizon".to_owned()),
            ])
            .create()
    }

    fn master(status: &str) -> MasterRecord {
        MasterRecord {
            name: format!("host-{}", std::process::id()),
            environment: None,
            pid: "1".to_owned(),
            status: status.to_owned(),
            supervisors: Vec::new(),
        }
    }

    /// Needs a Redis server: `HEALTH_TEST_REDIS_URL`, `redis://127.0.0.1:6399` by default.
    #[laravel::test(app = create_with_redis)]
    #[ignore = "needs a Redis server"]
    async fn the_horizon_check_reads_the_master_supervisors(_app: Application) -> laravel::Result<()> {
        let http = client::fake();
        let horizon = MasterSupervisorRepository::current()?;
        horizon.forget(&master("running").name).await?;

        let result = HorizonCheck::new().run().await?;
        assert_eq!(result.status, Status::Failed);
        assert_eq!(result.notification_message, "Horizon is not running.");
        assert_eq!(result.short_summary, "Not running");

        let result = HorizonCheck::new()
            .name("HorizonLater")
            .fail_after_minutes(5)
            .run()
            .await?;
        assert_eq!(result.status, Status::Warning);
        assert_eq!(result.short_summary, "Not running");

        horizon.update(&master("paused")).await?;
        let result = HorizonCheck::new().run().await?;
        assert_eq!(result.status, Status::Warning);
        assert_eq!(
            result.notification_message,
            "Horizon is running, but the status is paused."
        );
        assert_eq!(result.short_summary, "Paused");
        http.assert_nothing_sent();

        horizon.update(&master("running")).await?;
        let result = HorizonCheck::new().run().await?;
        assert_eq!(result.status, Status::Ok);
        assert_eq!(result.short_summary, "Running");
        http.assert_sent(|request| request.url() == "https://beat.test/horizon");

        HorizonCheck::new()
            .heartbeat_url("https://other.test/beat")
            .run()
            .await?;
        http.assert_sent(|request| request.url() == "https://other.test/beat");

        horizon.forget(&master("running").name).await?;

        Ok(())
    }

    #[laravel::test(app = create_without_horizon_connection)]
    async fn the_provider_silences_the_health_queue_job(_app: Application) {
        assert!(
            laravel_horizon::silenced_job_names().contains(&laravel_health::checks::HEALTH_QUEUE_JOB_NAME.to_owned())
        );
    }

    fn create_with_horizon_queue() -> Application {
        let url = std::env::var("HEALTH_TEST_REDIS_URL").unwrap_or_else(|_| "redis://127.0.0.1:6399".to_owned());
        let prefix = format!("health-horizon-queue-{}:", std::process::id());
        configure_with(HealthServiceProvider::new())
            .with_envs([
                ("REDIS_URL", url),
                ("HORIZON_PREFIX", prefix),
                ("QUEUE_CONNECTION", "redis".to_owned()),
                ("CACHE_STORE", "memory".to_owned()),
            ])
            .with_providers(|providers| {
                providers.add(laravel_horizon::HorizonServiceProvider::new());
            })
            .create()
    }

    /// Needs a Redis server: `HEALTH_TEST_REDIS_URL`, `redis://127.0.0.1:6399` by default.
    #[laravel::test(app = create_with_horizon_queue)]
    #[ignore = "needs a Redis server"]
    async fn horizon_records_the_health_queue_job_as_silenced(_app: Application) -> laravel::Result<()> {
        use laravel_health::checks::{HEALTH_QUEUE_JOB_NAME, HealthQueueJob, QueueCheck};
        use laravel_horizon::repositories::jobs::JobRepository;

        let queue = format!("health-{}", std::process::id());
        HealthQueueJob::for_check(&QueueCheck::new())
            .dispatch()
            .on_queue(&queue)
            .await?;

        let pending = JobRepository::current()?.get_by_type("pending_jobs", None).await?;
        let job = pending
            .iter()
            .find(|job| job["queue"] == queue.as_str())
            .expect("Horizon recorded the job");
        assert_eq!(job["name"], HEALTH_QUEUE_JOB_NAME);

        let payload: serde_json::Value = serde_json::from_str(job["payload"].as_str().unwrap())?;
        assert_eq!(payload["displayName"], HEALTH_QUEUE_JOB_NAME);
        assert_eq!(payload["silenced"], true);

        JobRepository::current()?.purge(&queue).await?;

        Ok(())
    }
}
