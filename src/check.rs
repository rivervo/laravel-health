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
    should_run: Vec<Condition>,
}

impl Default for CheckOptions {
    fn default() -> Self {
        Self {
            name: None,
            label: None,
            expression: ["*", "*", "*", "*", "*"].map(str::to_owned),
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
            .field("conditions", &self.should_run.len())
            .finish()
    }
}

impl CheckOptions {
    /// The cron expression that decides when the check runs, `* * * * *` by default.
    pub fn expression(&self) -> String {
        self.expression.join(" ")
    }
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

        is_due(&self.options().expression, laravel::now().timestamp())
    }

    /// The result of a check whose `run` failed: `markAsCrashed()`.
    fn mark_as_crashed(&self) -> CheckResult {
        CheckResult::new(Status::Crashed)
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

    #[must_use]
    fn hourly_at(self, minute: u8) -> Self {
        self.splice(0, &minute.to_string())
    }

    #[must_use]
    fn every_two_hours(self) -> Self {
        self.splice(0, "0").splice(1, "*/2")
    }

    #[must_use]
    fn every_three_hours(self) -> Self {
        self.splice(0, "0").splice(1, "*/3")
    }

    #[must_use]
    fn every_four_hours(self) -> Self {
        self.splice(0, "0").splice(1, "*/4")
    }

    #[must_use]
    fn every_six_hours(self) -> Self {
        self.splice(0, "0").splice(1, "*/6")
    }

    #[must_use]
    fn daily(self) -> Self {
        self.splice(0, "0").splice(1, "0")
    }

    /// Runs the check daily at `HH:MM`: `dailyAt($time)`.
    #[must_use]
    fn daily_at(self, time: &str) -> Self {
        let (hour, minute) = time.split_once(':').unwrap_or((time, "0"));
        let hour = hour.trim().parse::<u8>().unwrap_or(0).to_string();
        let minute = minute.trim().parse::<u8>().unwrap_or(0).to_string();
        self.splice(1, &hour).splice(0, &minute)
    }

    #[must_use]
    fn weekly(self) -> Self {
        self.splice(0, "0").splice(1, "0").splice(4, "0")
    }

    #[must_use]
    fn monthly(self) -> Self {
        self.splice(0, "0").splice(1, "0").splice(2, "1")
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

/// Whether a five-field cron expression is due at `timestamp`, in UTC, like the scheduler.
pub(crate) fn is_due(fields: &[String; 5], timestamp: Timestamp) -> bool {
    let parse = |fields: &[String; 5]| cronexpr::parse_crontab(&format!("{} UTC", fields.join(" "))).ok();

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
