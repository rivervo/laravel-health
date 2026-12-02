//! The registry of checks: `Spatie\Health\Health`.

use std::sync::{Arc, RwLock};

use crate::check::{AnyCheck, Check};
use crate::config::{HealthConfig, ResultStoreKind};
use crate::stores::{
    CacheHealthResultStore, DatabaseHealthResultStore, InMemoryHealthResultStore, JsonFileHealthResultStore,
    ResultStore,
};
use crate::testing::FakeHealth;

/// The registered checks and the results page's inline stylesheets: the `Health` singleton.
///
/// The provider registers it as a service, so resolve it with `Inject<Health>` or
/// `laravel::resolve::<Health>()`.
#[derive(Clone, Default)]
pub struct Health {
    checks: Arc<RwLock<Vec<AnyCheck>>>,
    inline_stylesheets: Arc<RwLock<Vec<String>>>,
    fake: Arc<RwLock<Option<FakeHealth>>>,
}

impl Health {
    /// Registers checks: `Health::checks([...])`.
    ///
    /// # Errors
    ///
    /// Fails with [`DuplicateCheckNamesFound`] when two checks have the same name.
    pub fn checks(&self, checks: impl IntoIterator<Item = AnyCheck>) -> Result<&Self, DuplicateCheckNamesFound> {
        let mut registered = self.checks.write().expect("health checks lock");
        let mut merged = registered.clone();
        merged.extend(checks);
        guard_against_duplicate_check_names(&merged)?;
        *registered = merged;
        drop(registered);

        Ok(self)
    }

    /// Registers one check.
    ///
    /// # Errors
    ///
    /// Fails with [`DuplicateCheckNamesFound`] when a check with the same name is registered.
    pub fn check(&self, check: impl Check) -> Result<&Self, DuplicateCheckNamesFound> {
        self.checks([Arc::new(check) as AnyCheck])
    }

    /// Removes every check: `clearChecks()`.
    pub fn clear_checks(&self) -> &Self {
        self.checks.write().expect("health checks lock").clear();
        self
    }

    /// The registered checks, in order: `registeredChecks()`. While [faked](Self::fake), the
    /// faked checks are [`FakeCheck`](crate::FakeCheck)s.
    pub fn registered_checks(&self) -> Vec<AnyCheck> {
        let checks = self.checks.read().expect("health checks lock").clone();

        match self.fake.read().expect("health fake lock").as_ref() {
            Some(fake) => fake.apply(checks),
            None => checks,
        }
    }

    /// Replaces the registered checks of the types `fake` lists with [`FakeCheck`](crate::FakeCheck)s
    /// that return the given results, for tests: `Health::fake([...])`. A later call replaces
    /// the earlier fakes.
    pub fn fake(&self, fake: FakeHealth) -> &Self {
        *self.fake.write().expect("health fake lock") = Some(fake);
        self
    }

    /// The configured result stores, in order: `resultStores()`.
    pub fn result_stores(&self) -> Vec<Arc<dyn ResultStore>> {
        result_stores_from(&crate::config::current())
    }

    /// Adds a stylesheet to the results page: `inlineStylesheet($stylesheet)`.
    pub fn inline_stylesheet(&self, stylesheet: impl Into<String>) -> &Self {
        self.inline_stylesheets
            .write()
            .expect("health stylesheets lock")
            .push(stylesheet.into());
        self
    }

    /// The `<style>` tags of the inline stylesheets: `assets()`. In a request with a Content
    /// Security Policy nonce ([`laravel::view::use_csp_nonce`]), each tag carries it.
    pub fn assets(&self) -> String {
        let nonce = nonce_attribute();
        self.inline_stylesheets
            .read()
            .expect("health stylesheets lock")
            .iter()
            .map(|stylesheet| format!("<style{nonce}>{stylesheet}</style>"))
            .collect()
    }
}

pub(crate) fn result_stores_from(config: &HealthConfig) -> Vec<Arc<dyn ResultStore>> {
    config
        .result_stores
        .iter()
        .map(|kind| -> Arc<dyn ResultStore> {
            match kind {
                ResultStoreKind::Database => Arc::new(DatabaseHealthResultStore),
                ResultStoreKind::InMemory => Arc::new(InMemoryHealthResultStore),
                ResultStoreKind::Cache => Arc::new(CacheHealthResultStore::from_config(config)),
                ResultStoreKind::JsonFile => Arc::new(JsonFileHealthResultStore::from_config(config)),
            }
        })
        .collect()
}

/// The result store that the results page, the JSON endpoint, and `health:list` read: the first
/// configured store, as the PHP package binds `ResultStore`.
pub fn result_store() -> Option<Arc<dyn ResultStore>> {
    result_stores_from(&crate::config::current()).into_iter().next()
}

fn guard_against_duplicate_check_names(checks: &[AnyCheck]) -> Result<(), DuplicateCheckNamesFound> {
    let names: Vec<String> = checks.iter().map(|check| check.get_name()).collect();
    let mut duplicates: Vec<String> = Vec::new();

    for (index, name) in names.iter().enumerate() {
        if names[..index].contains(name) && !duplicates.contains(name) {
            duplicates.push(name.clone());
        }
    }

    if duplicates.is_empty() {
        Ok(())
    } else {
        Err(DuplicateCheckNamesFound(duplicates))
    }
}

/// Two registered checks have the same name: `DuplicateCheckNamesFound`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DuplicateCheckNamesFound(pub Vec<String>);

impl std::fmt::Display for DuplicateCheckNamesFound {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let names: Vec<String> = self.0.iter().map(|name| format!("`{name}`")).collect();
        let joined = match names.split_last() {
            Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
            _ => names.join(""),
        };

        write!(
            f,
            "You registered checks with a non-unique name: {joined}. Each check should be unique. If you really \
             want to use the same check class twice, make sure to call `name()` on them to ensure that they all \
             have unique names."
        )
    }
}

impl std::error::Error for DuplicateCheckNamesFound {}

/// ` nonce="..."` with the request's Content Security Policy nonce, or nothing outside a request
/// or without a nonce.
pub(crate) fn nonce_attribute() -> String {
    laravel::context::Context::current()
        .and_then(|_| laravel::view::csp_nonce())
        .map(|nonce| format!(" nonce=\"{}\"", escape(&nonce)))
        .unwrap_or_default()
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#039;")
}
