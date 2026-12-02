//! Running the checks: `RunHealthChecksCommand`'s logic, shared by `health:check` and the
//! endpoints that run the checks before they respond.

use laravel::console::Console;
use laravel::event::Event;

use crate::check::AnyCheck;
use crate::health::Health;
use crate::result::{CheckResult, Status};

/// The cache key `health:pause` sets: `PauseHealthChecksCommand::CACHE_KEY`.
pub const PAUSE_CACHE_KEY: &str = "health_paused";

/// The default number of seconds `health:pause` pauses the checks for:
/// `PauseHealthChecksCommand::DEFAULT_TTL`.
pub const PAUSE_DEFAULT_TTL: u64 = 300;

/// A check is starting: `CheckStartingEvent`.
#[derive(Event)]
pub struct CheckStartingEvent {
    pub check: AnyCheck,
}

/// A check ended, with its result: `CheckEndedEvent`.
#[derive(Event)]
pub struct CheckEndedEvent {
    pub check: AnyCheck,
    pub result: CheckResult,
}

/// A check's `run` returned an error: `CheckDidNotComplete`.
#[derive(Debug)]
pub struct CheckDidNotComplete {
    message: String,
}

impl CheckDidNotComplete {
    fn make(check_name: &str, error: &laravel::Error) -> Self {
        Self {
            message: format!(
                "The check named `{check_name}` did not complete. An exception was thrown with this message: `{error}`"
            ),
        }
    }
}

impl std::fmt::Display for CheckDidNotComplete {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for CheckDidNotComplete {}

/// The options of a run, the flags of `health:check`.
#[derive(Debug, Clone, Copy, Default)]
pub struct RunOptions {
    /// `--do-not-store-results`.
    pub do_not_store_results: bool,
    /// `--no-notification`: don't send the failure notification.
    pub no_notification: bool,
}

/// What a run produced.
#[derive(Debug, Clone, Default)]
pub struct RunOutcome {
    /// `true` when the checks are paused and nothing ran.
    pub paused: bool,
    /// The results, in the order the checks were registered.
    pub results: Vec<CheckResult>,
    /// How many checks returned an error.
    pub thrown_exceptions: usize,
}

impl RunOutcome {
    /// Whether a result is `crashed`, `failed`, or `warning`, or a check returned an error.
    pub fn contains_failing_check(&self) -> bool {
        self.thrown_exceptions > 0
            || self
                .results
                .iter()
                .any(|result| matches!(result.status, Status::Crashed | Status::Failed | Status::Warning))
    }
}

/// Runs the registered checks and stores their results, like `health:check` without output.
///
/// # Errors
///
/// Fails when an event listener or a result store fails.
pub async fn run_health_checks(options: RunOptions) -> laravel::Result<RunOutcome> {
    run(None, options).await
}

pub(crate) async fn run(mut console: Option<&mut Console>, options: RunOptions) -> laravel::Result<RunOutcome> {
    if laravel::cache::get::<bool>(PAUSE_CACHE_KEY).await?.unwrap_or(false) {
        if let Some(console) = console.as_deref_mut() {
            console.info("Checks paused");
        }

        return Ok(RunOutcome {
            paused: true,
            ..RunOutcome::default()
        });
    }

    if let Some(console) = console.as_deref_mut() {
        console.info("Running checks...");
    }

    let health = laravel::resolve::<Health>().await?;
    let mut outcome = RunOutcome::default();

    let checks = health.registered_checks();
    let should_run: Vec<bool> = checks.iter().map(|check| check.should_run()).collect();

    for (check, should_run) in checks.into_iter().zip(should_run) {
        let result = if should_run {
            run_check(console.as_deref_mut(), check, &mut outcome).await?
        } else {
            let mut result = CheckResult::new(Status::Skipped).ended_at(laravel::now().timestamp());
            result.check_name = check.get_name();
            result.check_label = check.get_label();
            result
        };
        outcome.results.push(result);
    }

    if !options.no_notification && crate::config::current().notifications_enabled {
        crate::notifications::send_notification(&outcome.results).await?;
    }

    if !options.do_not_store_results {
        for store in health.result_stores() {
            store.save(&outcome.results).await?;
        }
    }

    if let Some(console) = console {
        console.new_line();
        console.info("All done!");
    }

    Ok(outcome)
}

async fn run_check(
    console: Option<&mut Console>,
    check: AnyCheck,
    outcome: &mut RunOutcome,
) -> laravel::Result<CheckResult> {
    CheckStartingEvent { check: check.clone() }.dispatch().await?;

    let label = check.get_label();
    let mut console = console;
    if let Some(console) = console.as_deref_mut() {
        console.new_line();
        console.line(format!("Running check: {label}..."));
    }

    let mut crash_message = None;
    let mut result = match check.run().await {
        Ok(result) => result,
        Err(error) => {
            let exception = CheckDidNotComplete::make(&check.get_name(), &error);
            crash_message = Some(exception.to_string());
            laravel::report(laravel::Error::msg(exception.to_string()));
            outcome.thrown_exceptions += 1;
            check.mark_as_crashed()
        }
    };

    result.check_name = check.get_name();
    result.check_label = label;
    result.ended_at = Some(laravel::now().timestamp());

    if let Some(console) = console {
        output_result(console, &result, crash_message.as_deref());
    }

    CheckEndedEvent {
        check: check.clone(),
        result: result.clone(),
    }
    .dispatch()
    .await?;

    Ok(result)
}

fn output_result(console: &mut Console, result: &CheckResult, exception: Option<&str>) {
    let status = crate::result::ucfirst(result.status.as_str());

    match result.status {
        Status::Ok => {
            let mut message = status;
            if !result.short_summary.is_empty() {
                message.push_str(&format!(": {}", result.short_summary));
            }
            console.info(message);
        }
        Status::Warning => console.warn(format!("{status}: {}", result.get_notification_message())),
        Status::Failed => console.error(format!("{status}: {}", result.get_notification_message())),
        Status::Crashed => console.error(format!("{status}: `{}`", exception.unwrap_or_default())),
        Status::Skipped => {}
    }
}
