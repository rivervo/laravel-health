//! The console commands: `Spatie\Health\Commands`.

use laravel::console::{Console, command, escape_markup};
use laravel::time::{Dates, ToSpan};

use crate::checks::support::forever;
use crate::checks::{HealthQueueJob, QueueCheck, ScheduleCheck};
use crate::health::{Health, result_store};
use crate::result::Status;
use crate::runner::{self, PAUSE_CACHE_KEY, RunOptions};
use crate::stores::StoredCheckResults;

/// Run all health checks
#[command("health:check")]
pub async fn check(
    /// Don't save the results in the result stores.
    #[arg(long)]
    do_not_store_results: bool,
    /// Don't send notifications.
    #[arg(long)]
    no_notification: bool,
    /// Exit with status 1 when a check fails, crashes, or warns.
    #[arg(long)]
    fail_command_on_failing_check: bool,
    console: &mut Console,
) -> laravel::Result<u8> {
    let outcome = runner::run(
        Some(console),
        RunOptions {
            do_not_store_results,
            no_notification,
        },
    )
    .await?;

    if outcome.paused || !fail_command_on_failing_check {
        return Ok(0);
    }

    Ok(u8::from(outcome.contains_failing_check()))
}

/// List all health checks
#[command("health:list")]
pub async fn list(
    /// Run the checks before listing their results.
    #[arg(long)]
    fresh: bool,
    /// With `--fresh`, don't save the results.
    #[arg(long)]
    do_not_store_results: bool,
    /// With `--fresh`, don't send notifications.
    #[arg(long)]
    no_notification: bool,
    /// Exit with status 1 when a check fails, crashes, or warns.
    #[arg(long)]
    fail_command_on_failing_check: bool,
    console: &mut Console,
) -> laravel::Result<u8> {
    if fresh {
        runner::run_health_checks(RunOptions {
            do_not_store_results,
            no_notification,
        })
        .await?;
    }

    let check_results = match result_store() {
        Some(store) => store.latest_results().await?,
        None => None,
    };

    render_list(console, check_results.as_ref());

    let Some(results) = check_results.filter(|_| fail_command_on_failing_check) else {
        return Ok(0);
    };

    Ok(u8::from(results.contains_check_with_status(&[
        Status::Crashed,
        Status::Failed,
        Status::Warning,
    ])))
}

fn color(status: &str) -> &'static str {
    match status {
        "ok" => "green-600",
        "warning" => "yellow-600",
        "skipped" => "blue-600",
        "failed" | "crashed" => "red-600",
        _ => "default",
    }
}

/// `health::list-cli`.
fn render_list(console: &mut Console, check_results: Option<&StoredCheckResults>) {
    let Some(results) = check_results.filter(|results| !results.stored_check_results.is_empty()) else {
        console.line("No checks have run yet...");
        console.line("Please execute this command:");
        console.new_line();
        console.markup("<options=bold>health:check</>");
        return;
    };

    let last_ran = if results.finished_at.diff_in_minutes(&laravel::now().timestamp()) < 1 {
        "just now".to_owned()
    } else {
        results.finished_at.for_humans()
    };

    console.markup(format!(
        "<fg=white;bg=blue-800> Laravel Health Check Results </><fg=white;bg=blue-800> Last ran all the checks {} </>",
        escape_markup(&last_ran)
    ));

    for result in &results.stored_check_results {
        let color = color(&result.status);
        console.markup(format!(
            "<fg={color};options=bold>{}</> {} <fg=gray>›</> <fg={color}>{}</>",
            escape_markup(result.status.to_uppercase()),
            escape_markup(&result.label),
            escape_markup(&result.short_summary),
        ));

        if let Some(message) = result
            .notification_message
            .as_deref()
            .filter(|message| !message.is_empty())
        {
            console.markup(format!("<fg=gray>           ⇂ {}</>", escape_markup(message)));
        }
    }
}

/// Set the heartbeat for the schedule health check.
#[command("health:schedule-check-heartbeat")]
pub async fn schedule_check_heartbeat(console: &mut Console) -> laravel::Result<u8> {
    let health = laravel::resolve::<Health>().await?;
    let checks = health.registered_checks();

    let Some(schedule_check) = checks.iter().find_map(|check| check.downcast_ref::<ScheduleCheck>()) else {
        console.error("In order to use this command, you should register the `laravel_health::ScheduleCheck`");
        return Ok(1);
    };

    let cache_key = schedule_check.get_cache_key();

    if cache_key.is_empty() {
        console.error("You must set the `cacheKey` of `laravel_health::ScheduleCheck` to a non-empty value");
        return Ok(1);
    }

    laravel::cache::store(&schedule_check.get_cache_store_name())?
        .put(cache_key, laravel::now().timestamp().as_second(), forever())
        .await?;

    Ok(0)
}

/// Dispatch health check jobs for all monitored queues.
#[command("health:queue-check-heartbeat")]
pub async fn queue_check_heartbeat() -> laravel::Result<u8> {
    let health = laravel::resolve::<Health>().await?;

    for check in health.registered_checks() {
        let Some(queue_check) = check.downcast_ref::<QueueCheck>() else {
            continue;
        };

        for queue in queue_check.get_queues() {
            HealthQueueJob::for_check(queue_check)
                .dispatch()
                .on_queue(queue)
                .await?;
        }
    }

    Ok(0)
}

/// Pause all health checks for the giving time
#[command("health:pause")]
pub async fn pause(
    /// The number of seconds to pause the checks for.
    #[arg(default_value_t = runner::PAUSE_DEFAULT_TTL)]
    seconds: u64,
    console: &mut Console,
) -> laravel::Result<()> {
    let seconds_span = (seconds as i64).seconds();
    laravel::cache::put(PAUSE_CACHE_KEY, true, seconds_span).await?;

    let until = laravel::now().plus(seconds_span);
    console.warn(format!(
        "All health check paused until {}",
        until.format("%Y-%m-%d %H:%M:%S")
    ));

    Ok(())
}

/// Resume all health checks
#[command("health:resume")]
pub async fn resume(console: &mut Console) -> laravel::Result<()> {
    laravel::cache::forget(PAUSE_CACHE_KEY).await?;
    console.warn("All health check resumed");

    Ok(())
}
