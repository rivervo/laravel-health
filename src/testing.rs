//! Faking checks in your tests: `Spatie\Health\Testing`.
//!
//! [`Health::fake`](crate::Health::fake) replaces the registered checks of some types with
//! [`FakeCheck`]s that return a given result, as `Health::fake([...])` does:
//!
//! ```ignore
//! use laravel_health::checks::{DatabaseCheck, UsedDiskSpaceCheck};
//! use laravel_health::{CheckResult, FakeCheck, FakeHealth, Health};
//!
//! laravel::resolve::<Health>().await?.fake(
//!     FakeHealth::new()
//!         .check::<DatabaseCheck>(CheckResult::make().failed("We're down!"))
//!         .check::<UsedDiskSpaceCheck>(FakeCheck::result(CheckResult::make().ok(), Some(false)))
//!         .check_with(|check: &UsedDiskSpaceCheck| CheckResult::make().warning(check.get_label())),
//! );
//! ```

use std::any::{Any, TypeId};
use std::sync::Arc;

use crate::check::{AnyCheck, Check, CheckExt, CheckOptions, ErasedCheck, TerminatingRequest, TerminatingResponse};
use crate::result::CheckResult;

/// The result a faked check returns, and whether it runs: `FakeValues`.
#[derive(Debug, Clone, PartialEq)]
pub struct FakeValues {
    result: CheckResult,
    should_run: Option<bool>,
}

impl FakeValues {
    /// Values with `result`. `should_run` overrides whether the check runs; `None` keeps the
    /// faked check's own conditions and frequency.
    pub fn new(result: CheckResult, should_run: Option<bool>) -> Self {
        Self { result, should_run }
    }

    /// `FakeValues::from($result)`.
    pub fn from_result(result: CheckResult) -> Self {
        Self::new(result, None)
    }

    /// `getResult()`.
    pub fn get_result(&self) -> &CheckResult {
        &self.result
    }

    /// `shouldRun()`.
    pub fn should_run(&self) -> Option<bool> {
        self.should_run
    }
}

impl From<CheckResult> for FakeValues {
    fn from(result: CheckResult) -> Self {
        Self::from_result(result)
    }
}

/// A check that stands in for another one and returns a fixed result: `FakeCheck`.
///
/// It has the faked check's name and label, runs when the faked check would (unless the values
/// say otherwise), and passes [`on_terminate`](Check::on_terminate) on to it.
#[derive(Clone)]
pub struct FakeCheck {
    options: CheckOptions,
    faked_check: AnyCheck,
    fake_values: FakeValues,
}

impl std::fmt::Debug for FakeCheck {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FakeCheck")
            .field("faked_check", &self.faked_check.get_name())
            .field("fake_values", &self.fake_values)
            .finish()
    }
}

impl FakeCheck {
    /// `FakeCheck::result($result, $shouldRun)`: the values of a fake.
    pub fn result(result: CheckResult, should_run: Option<bool>) -> FakeValues {
        FakeValues::new(result, should_run)
    }

    /// `FakeCheck::new()->fake($fakedCheck, $values)`.
    pub fn fake(faked_check: AnyCheck, values: FakeValues) -> Self {
        let name = faked_check.get_name();
        let label = faked_check.get_label();

        let check = Self {
            options: CheckOptions::default(),
            faked_check,
            fake_values: values,
        };

        check.name(name).label(label)
    }

    /// The check this one stands in for.
    pub fn faked_check(&self) -> &AnyCheck {
        &self.faked_check
    }

    /// The values it returns.
    pub fn fake_values(&self) -> &FakeValues {
        &self.fake_values
    }
}

impl Check for FakeCheck {
    fn options(&self) -> &CheckOptions {
        &self.options
    }

    fn options_mut(&mut self) -> &mut CheckOptions {
        &mut self.options
    }

    async fn run(&self) -> laravel::Result<CheckResult> {
        Ok(self.fake_values.result.clone())
    }

    fn should_run(&self) -> bool {
        self.fake_values
            .should_run
            .unwrap_or_else(|| self.faked_check.should_run())
    }

    async fn on_terminate(&self, request: &TerminatingRequest, response: &TerminatingResponse) {
        self.faked_check.on_terminate(request, response).await;
    }
}

type BuildFake = Arc<dyn Fn(&dyn ErasedCheck) -> FakeValues + Send + Sync>;

/// The checks [`Health::fake`](crate::Health::fake) replaces, by type, with what they return:
/// `Health::fake([CheckClass::class => $result, ...])`.
#[derive(Clone, Default)]
pub struct FakeHealth {
    fakes: Vec<(TypeId, BuildFake)>,
}

impl std::fmt::Debug for FakeHealth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FakeHealth").field("fakes", &self.fakes.len()).finish()
    }
}

impl FakeHealth {
    pub fn new() -> Self {
        Self::default()
    }

    /// Checks of type `C` return `values`: a [`CheckResult`], or [`FakeValues`] from
    /// [`FakeCheck::result`].
    #[must_use]
    pub fn check<C: Check>(self, values: impl Into<FakeValues>) -> Self {
        let values = values.into();
        self.add::<C>(Arc::new(move |_| values.clone()))
    }

    /// Checks of type `C` return what `values` returns for them: the closure form of
    /// `Health::fake`.
    #[must_use]
    pub fn check_with<C: Check, V: Into<FakeValues>>(self, values: impl Fn(&C) -> V + Send + Sync + 'static) -> Self {
        self.add::<C>(Arc::new(move |check: &dyn ErasedCheck| {
            let check = check
                .as_any()
                .downcast_ref::<C>()
                .expect("a faked check has the type it was registered for");
            values(check).into()
        }))
    }

    fn add<C: Check>(mut self, build: BuildFake) -> Self {
        self.fakes.retain(|(type_id, _)| *type_id != TypeId::of::<C>());
        self.fakes.push((TypeId::of::<C>(), build));
        self
    }

    /// `registeredChecks()`'s mapping: each faked check replaced by a [`FakeCheck`].
    pub(crate) fn apply(&self, checks: Vec<AnyCheck>) -> Vec<AnyCheck> {
        checks
            .into_iter()
            .map(|check| {
                let type_id = Any::type_id(check.as_any());
                match self.fakes.iter().find(|(faked, _)| *faked == type_id) {
                    Some((_, build)) => {
                        let values = build(check.as_ref());
                        Arc::new(FakeCheck::fake(check, values)) as AnyCheck
                    }
                    None => check,
                }
            })
            .collect()
    }
}
