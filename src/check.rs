//! The check base: `Spatie\Health\Checks\Check`.

use std::any::Any;
use std::future::Future;
use std::sync::Arc;

use futures_util::future::BoxFuture;
use laravel::str::Str;
use laravel::time::Timestamp;

use crate::result::{CheckResult, Status};

type Condition = Arc<dyn Fn() -> bool + Send + Sync>;

/// The settings every check shares: its name, label, frequency, and run conditions. A check
/// holds one and returns it from [`Check::options`].
#[derive(Clone)]
pub struct CheckOptions {
    name: Option<String>,
    label: Option<String>,
    expression: [String; 5],
    timezone: String,
    should_run: Vec<Condition>,
}

impl Default for CheckOptions {
    fn default() -> Self {
        Self {
            name: None,
            label: None,
            expression: ["*", "*", "*", "*", "*"].map(str::to_owned),
            timezone: "UTC".to_owned(),
            should_run: Vec::new(),
        }
    }
}

impl std::fmt::Debug for CheckOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CheckOptions")
            .field("name", &self.name)
            .field("label", &self.label)
            .field("expression", &self.expression.join(" "))
            .field("timezone", &self.timezone)
            .field("conditions", &self.should_run.len())
            .finish()
    }
}

impl CheckOptions {
    /// The cron expression that decides when the check runs, `* * * * *` by default.
    pub fn expression(&self) -> String {
        self.expression.join(" ")
    }

    /// The name set with `name`, if any.
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    /// The label set with `label`, if any.
    pub fn label(&self) -> Option<&str> {
        self.label.as_deref()
    }

    /// The time zone the expression is evaluated in, `UTC` by default.
    pub fn timezone(&self) -> &str {
        &self.timezone
    }
}

/// The request [`health_middleware`](crate::health_middleware) handled, which
/// [`Check::on_terminate`] receives: its method, URI, and headers.
#[derive(Debug, Clone)]
pub struct TerminatingRequest {
    pub method: laravel::http::Method,
    pub uri: laravel::axum::http::Uri,
    pub headers: laravel::http::HeaderMap,
}

/// The response [`health_middleware`](crate::health_middleware) sent, which
/// [`Check::on_terminate`] receives: its status and headers.
#[derive(Debug, Clone)]
pub struct TerminatingResponse {
    pub status: laravel::http::StatusCode,
    pub headers: laravel::http::HeaderMap,
}

/// A condition for [`CheckExt::if_`] and [`CheckExt::unless`]: a `bool` or a closure returning
/// one.
pub trait IntoCondition {
    fn into_condition(self) -> Condition;
}

impl IntoCondition for bool {
    fn into_condition(self) -> Condition {
        Arc::new(move || self)
    }
}

impl<F: Fn() -> bool + Send + Sync + 'static> IntoCondition for F {
    fn into_condition(self) -> Condition {
        Arc::new(self)
    }
}

/// A health check: a class extending `Spatie\Health\Checks\Check`.
///
/// A check holds [`CheckOptions`] and implements `run`:
///
/// ```
/// use laravel_health::{Check, CheckOptions, CheckResult};
///
/// #[derive(Default)]
/// pub struct UsersCheck {
///     options: CheckOptions,
/// }
///
/// impl Check for UsersCheck {
///     fn options(&self) -> &CheckOptions {
///         &self.options
///     }
///
///     fn options_mut(&mut self) -> &mut CheckOptions {
///         &mut self.options
///     }
///
///     async fn run(&self) -> laravel::Result<CheckResult> {
///         Ok(CheckResult::make().ok())
///     }
/// }
/// ```
///
/// An error from `run` marks the check as crashed, as an exception does in the PHP package.
pub trait Check: Send + Sync + 'static {
    fn options(&self) -> &CheckOptions;

    fn options_mut(&mut self) -> &mut CheckOptions;

    /// Runs the check.
    fn run(&self) -> impl Future<Output = laravel::Result<CheckResult>> + Send;

    /// The name of the check without `name()`: the type's name without `Check`, as
    /// `UsedDiskSpace` for `UsedDiskSpaceCheck`.
    fn default_name(&self) -> String {
        let full = std::any::type_name::<Self>();
        let base = full.split('<').next().unwrap_or(full);
        let base = base.rsplit("::").next().unwrap_or(base);

        match base.rfind("Check") {
            Some(index) => base[..index].to_owned(),
            None => base.to_owned(),
        }
    }

    /// `getName()`.
    fn get_name(&self) -> String {
        self.options().name.clone().unwrap_or_else(|| self.default_name())
    }

    /// `getLabel()`: the label, or the name in title case, as `Used Disk Space`.
    fn get_label(&self) -> String {
        if let Some(label) = &self.options().label {
            return label.clone();
        }

        self.get_name().snake().replace('_', " ").title()
    }

    /// Whether every condition holds and the check's cron expression is due now: `shouldRun()`.
    fn should_run(&self) -> bool {
        if !self.options().should_run.iter().all(|condition| condition()) {
            return false;
        }

        is_due_in(
            &self.options().expression,
            &self.options().timezone,
            laravel::now().timestamp(),
        )
    }

    /// The result of a check whose `run` failed: `markAsCrashed()`.
    fn mark_as_crashed(&self) -> CheckResult {
        CheckResult::new(Status::Crashed)
    }

    /// Runs after [`health_middleware`](crate::health_middleware) sent a response, for a check
    /// that measures requests: `onTerminate($request, $response)`. Does nothing by default.
    fn on_terminate(
        &self,
        request: &TerminatingRequest,
        response: &TerminatingResponse,
    ) -> impl Future<Output = ()> + Send {
        let _ = (request, response);
        async {}
    }
}

/// The builder methods every check has: `name`, `label`, the frequencies of
/// `ManagesFrequencies`, `if`, and `unless`.
pub trait CheckExt: Check + Sized {
    #[must_use]
    fn name(mut self, name: impl Into<String>) -> Self {
        self.options_mut().name = Some(name.into());
        self
    }

    #[must_use]
    fn label(mut self, label: impl Into<String>) -> Self {
        self.options_mut().label = Some(label.into());
        self
    }

    /// Runs the check only when `condition` holds: `if($condition)`.
    #[must_use]
    fn if_(mut self, condition: impl IntoCondition) -> Self {
        self.options_mut().should_run.push(condition.into_condition());
        self
    }

    /// Runs the check only when `condition` doesn't hold: `unless($condition)`.
    #[must_use]
    fn unless(mut self, condition: impl IntoCondition) -> Self {
        let condition = condition.into_condition();
        self.options_mut().should_run.push(Arc::new(move || !condition()));
        self
    }

    /// Runs the check on a cron expression: `cron($expression)`.
    #[must_use]
    fn cron(mut self, expression: &str) -> Self {
        let fields: Vec<String> = expression.split_whitespace().map(str::to_owned).collect();
        if let Ok(fields) = <[String; 5]>::try_from(fields) {
            self.options_mut().expression = fields;
        }
        self
    }

    /// Evaluates the frequency in `timezone`, such as `Europe/Amsterdam`, instead of UTC:
    /// `timezone($timezone)`.
    #[must_use]
    fn timezone(mut self, timezone: impl Into<String>) -> Self {
        self.options_mut().timezone = timezone.into();
        self
    }

    /// `everySecond()`. A check has no sub-minute repetition, so, as in the PHP package, this runs
    /// it every minute.
    #[must_use]
    fn every_second(self) -> Self {
        self.every_minute()
    }

    /// `everyTwoSeconds()`: every minute, see [`every_second`](Self::every_second).
    #[must_use]
    fn every_two_seconds(self) -> Self {
        self.every_minute()
    }

    /// `everyFiveSeconds()`: every minute, see [`every_second`](Self::every_second).
    #[must_use]
    fn every_five_seconds(self) -> Self {
        self.every_minute()
    }

    /// `everyTenSeconds()`: every minute, see [`every_second`](Self::every_second).
    #[must_use]
    fn every_ten_seconds(self) -> Self {
        self.every_minute()
    }

    /// `everyFifteenSeconds()`: every minute, see [`every_second`](Self::every_second).
    #[must_use]
    fn every_fifteen_seconds(self) -> Self {
        self.every_minute()
    }

    /// `everyTwentySeconds()`: every minute, see [`every_second`](Self::every_second).
    #[must_use]
    fn every_twenty_seconds(self) -> Self {
        self.every_minute()
    }

    /// `everyThirtySeconds()`: every minute, see [`every_second`](Self::every_second).
    #[must_use]
    fn every_thirty_seconds(self) -> Self {
        self.every_minute()
    }

    #[must_use]
    fn every_minute(self) -> Self {
        self.splice(0, "*")
    }

    #[must_use]
    fn every_two_minutes(self) -> Self {
        self.splice(0, "*/2")
    }

    #[must_use]
    fn every_three_minutes(self) -> Self {
        self.splice(0, "*/3")
    }

    #[must_use]
    fn every_four_minutes(self) -> Self {
        self.splice(0, "*/4")
    }

    #[must_use]
    fn every_five_minutes(self) -> Self {
        self.splice(0, "*/5")
    }

    #[must_use]
    fn every_ten_minutes(self) -> Self {
        self.splice(0, "*/10")
    }

    #[must_use]
    fn every_fifteen_minutes(self) -> Self {
        self.splice(0, "*/15")
    }

    #[must_use]
    fn every_thirty_minutes(self) -> Self {
        self.splice(0, "0,30")
    }

    #[must_use]
    fn hourly(self) -> Self {
        self.splice(0, "0")
    }

    /// Runs the check every hour at `minute`: `hourlyAt($offset)`.
    #[must_use]
    fn hourly_at(self, minute: u8) -> Self {
        self.hour_based_schedule(&minute.to_string(), "*")
    }

    /// Runs the check every hour at these minutes: `hourlyAt([...])`.
    #[must_use]
    fn hourly_at_minutes(self, minutes: impl IntoIterator<Item = u8>) -> Self {
        self.hour_based_schedule(&join(minutes), "*")
    }

    /// `everyOddHour($offset)`: at `minute` past every odd hour.
    #[must_use]
    fn every_odd_hour(self, minute: u8) -> Self {
        self.hour_based_schedule(&minute.to_string(), "1-23/2")
    }

    #[must_use]
    fn every_two_hours(self) -> Self {
        self.every_two_hours_at(0)
    }

    /// `everyTwoHours($offset)`.
    #[must_use]
    fn every_two_hours_at(self, minute: u8) -> Self {
        self.hour_based_schedule(&minute.to_string(), "*/2")
    }

    #[must_use]
    fn every_three_hours(self) -> Self {
        self.every_three_hours_at(0)
    }

    /// `everyThreeHours($offset)`.
    #[must_use]
    fn every_three_hours_at(self, minute: u8) -> Self {
        self.hour_based_schedule(&minute.to_string(), "*/3")
    }

    #[must_use]
    fn every_four_hours(self) -> Self {
        self.every_four_hours_at(0)
    }

    /// `everyFourHours($offset)`.
    #[must_use]
    fn every_four_hours_at(self, minute: u8) -> Self {
        self.hour_based_schedule(&minute.to_string(), "*/4")
    }

    #[must_use]
    fn every_six_hours(self) -> Self {
        self.every_six_hours_at(0)
    }

    /// `everySixHours($offset)`.
    #[must_use]
    fn every_six_hours_at(self, minute: u8) -> Self {
        self.hour_based_schedule(&minute.to_string(), "*/6")
    }

    #[must_use]
    fn daily(self) -> Self {
        self.hour_based_schedule("0", "0")
    }

    /// Runs the check daily at `HH:MM`: `at($time)`, the same as [`daily_at`](Self::daily_at).
    #[must_use]
    fn at(self, time: &str) -> Self {
        self.daily_at(time)
    }

    /// Runs the check daily at `HH:MM`: `dailyAt($time)`.
    #[must_use]
    fn daily_at(self, time: &str) -> Self {
        let (hour, minute) = parse_time(time);
        self.hour_based_schedule(&minute, &hour)
    }

    /// Runs the check daily at minute 0 of the hours `first` and `second`: `twiceDaily($first,
    /// $second)`, 1 and 13 in PHP's defaults.
    #[must_use]
    fn twice_daily(self, first: u8, second: u8) -> Self {
        self.twice_daily_at(first, second, 0)
    }

    /// `twiceDailyAt($first, $second, $offset)`.
    #[must_use]
    fn twice_daily_at(self, first: u8, second: u8, minute: u8) -> Self {
        self.hour_based_schedule(&minute.to_string(), &format!("{first},{second}"))
    }

    /// Mondays to Fridays: `weekdays()`.
    #[must_use]
    fn weekdays(self) -> Self {
        self.days("1-5")
    }

    /// Saturdays and Sundays: `weekends()`.
    #[must_use]
    fn weekends(self) -> Self {
        self.days("6,0")
    }

    #[must_use]
    fn mondays(self) -> Self {
        self.days("1")
    }

    #[must_use]
    fn tuesdays(self) -> Self {
        self.days("2")
    }

    #[must_use]
    fn wednesdays(self) -> Self {
        self.days("3")
    }

    #[must_use]
    fn thursdays(self) -> Self {
        self.days("4")
    }

    #[must_use]
    fn fridays(self) -> Self {
        self.days("5")
    }

    #[must_use]
    fn saturdays(self) -> Self {
        self.days("6")
    }

    #[must_use]
    fn sundays(self) -> Self {
        self.days("0")
    }

    #[must_use]
    fn weekly(self) -> Self {
        self.splice(0, "0").splice(1, "0").splice(4, "0")
    }

    /// On `day_of_week` (0 is Sunday) at `HH:MM`: `weeklyOn($dayOfWeek, $time)`, `0:0` in PHP's
    /// default.
    #[must_use]
    fn weekly_on(self, day_of_week: u8, time: &str) -> Self {
        self.daily_at(time).days(&day_of_week.to_string())
    }

    #[must_use]
    fn monthly(self) -> Self {
        self.splice(0, "0").splice(1, "0").splice(2, "1")
    }

    /// On `day_of_month` at `HH:MM`: `monthlyOn($dayOfMonth, $time)`.
    #[must_use]
    fn monthly_on(self, day_of_month: u8, time: &str) -> Self {
        self.daily_at(time).splice(2, &day_of_month.to_string())
    }

    /// On the days `first` and `second` of the month at `HH:MM`: `twiceMonthly($first, $second,
    /// $time)`, 1, 16, and `0:0` in PHP's defaults.
    #[must_use]
    fn twice_monthly(self, first: u8, second: u8, time: &str) -> Self {
        self.daily_at(time).splice(2, &format!("{first},{second}"))
    }

    /// On the last day of the current month at `HH:MM`: `lastDayOfMonth($time)`. As in PHP, the
    /// day is the current month's last day when this is called.
    #[must_use]
    fn last_day_of_month(self, time: &str) -> Self {
        let today = laravel::now()
            .timestamp()
            .to_zoned_datetime(laravel::time::tz::TimeZone::UTC)
            .date();
        let last_day = today.last_of_month().day();
        self.daily_at(time).splice(2, &last_day.to_string())
    }

    #[must_use]
    fn quarterly(self) -> Self {
        self.splice(0, "0").splice(1, "0").splice(2, "1").splice(3, "1-12/3")
    }

    /// On `day_of_quarter` of each quarter's first month at `HH:MM`: `quarterlyOn($dayOfQuarter,
    /// $time)`.
    #[must_use]
    fn quarterly_on(self, day_of_quarter: u8, time: &str) -> Self {
        self.daily_at(time)
            .splice(2, &day_of_quarter.to_string())
            .splice(3, "1-12/3")
    }

    #[must_use]
    fn yearly(self) -> Self {
        self.splice(0, "0").splice(1, "0").splice(2, "1").splice(3, "1")
    }

    /// On `day_of_month` of `month` at `HH:MM`: `yearlyOn($month, $dayOfMonth, $time)`.
    #[must_use]
    fn yearly_on(self, month: u8, day_of_month: u8, time: &str) -> Self {
        self.daily_at(time)
            .splice(2, &day_of_month.to_string())
            .splice(3, &month.to_string())
    }

    /// On these days of the week, such as `"1,3"` or `"1-5"` (0 is Sunday): `days($days)`.
    #[must_use]
    fn days(self, days: &str) -> Self {
        self.splice(4, days)
    }

    /// On these days of the week (0 is Sunday): `days([...])`.
    #[must_use]
    fn on_days(self, days: impl IntoIterator<Item = u8>) -> Self {
        self.days(&join(days))
    }

    #[doc(hidden)]
    #[must_use]
    fn hour_based_schedule(self, minutes: &str, hours: &str) -> Self {
        self.splice(0, minutes).splice(1, hours)
    }

    #[doc(hidden)]
    #[must_use]
    fn splice(mut self, position: usize, value: &str) -> Self {
        value.clone_into(&mut self.options_mut().expression[position]);
        self
    }
}

impl<C: Check> CheckExt for C {}

/// A registered check, of any type.
pub type AnyCheck = Arc<dyn ErasedCheck>;

/// [`Check`] behind `dyn`, which the registry stores. Implemented for every check.
#[doc(hidden)]
pub trait ErasedCheck: Send + Sync + 'static {
    fn get_name(&self) -> String;
    fn get_label(&self) -> String;
    fn should_run(&self) -> bool;
    fn run(&self) -> BoxFuture<'_, laravel::Result<CheckResult>>;
    fn mark_as_crashed(&self) -> CheckResult;
    fn on_terminate<'a>(
        &'a self,
        request: &'a TerminatingRequest,
        response: &'a TerminatingResponse,
    ) -> BoxFuture<'a, ()>;
    fn as_any(&self) -> &dyn Any;
}

impl<C: Check> ErasedCheck for C {
    fn get_name(&self) -> String {
        Check::get_name(self)
    }

    fn get_label(&self) -> String {
        Check::get_label(self)
    }

    fn should_run(&self) -> bool {
        Check::should_run(self)
    }

    fn run(&self) -> BoxFuture<'_, laravel::Result<CheckResult>> {
        Box::pin(Check::run(self))
    }

    fn mark_as_crashed(&self) -> CheckResult {
        Check::mark_as_crashed(self)
    }

    fn on_terminate<'a>(
        &'a self,
        request: &'a TerminatingRequest,
        response: &'a TerminatingResponse,
    ) -> BoxFuture<'a, ()> {
        Box::pin(Check::on_terminate(self, request, response))
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

impl dyn ErasedCheck {
    /// The check as a `C`, when it's one.
    pub fn downcast_ref<C: Check>(&self) -> Option<&C> {
        self.as_any().downcast_ref()
    }
}

fn join(values: impl IntoIterator<Item = u8>) -> String {
    values
        .into_iter()
        .map(|value| value.to_string())
        .collect::<Vec<_>>()
        .join(",")
}

/// `HH:MM` as the hour and the minute, as `dailyAt` reads it: `(int)` of each segment.
fn parse_time(time: &str) -> (String, String) {
    let mut segments = time.split(':');
    let int = |segment: Option<&str>| {
        let digits: String = segment
            .unwrap_or("0")
            .trim()
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        digits.parse::<u32>().unwrap_or(0).to_string()
    };
    let hour = int(segments.next());
    let minute = int(segments.next());
    (hour, minute)
}

/// Whether a five-field cron expression is due at `timestamp` in `timezone`, as
/// `CronExpression::isDue` is.
pub(crate) fn is_due_in(fields: &[String; 5], timezone: &str, timestamp: Timestamp) -> bool {
    let parse = |fields: &[String; 5]| cronexpr::parse_crontab(&format!("{} {timezone}", fields.join(" "))).ok();

    // Separate restricted day fields so they keep cron's union semantics, as the scheduler does.
    let expressions = if fields[2] != "*" && fields[4] != "*" {
        let mut month_days = fields.clone();
        "*".clone_into(&mut month_days[4]);
        let mut week_days = fields.clone();
        "*".clone_into(&mut week_days[2]);
        vec![parse(&month_days), parse(&week_days)]
    } else {
        vec![parse(fields)]
    };

    let Ok(timestamp) = cronexpr::jiff::Timestamp::from_second(timestamp.as_second() - timestamp.as_second() % 60)
    else {
        return false;
    };

    expressions
        .into_iter()
        .flatten()
        .any(|expression| expression.matches(timestamp).unwrap_or(false))
}
