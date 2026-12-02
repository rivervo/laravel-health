//! The history table's model: `Spatie\Health\Models\HealthCheckResultHistoryItem`.

use laravel::model::model;
use laravel::str::Uuid;
use laravel::time::{Dates, Timestamp, ToSpan};
use serde_json::Value as Json;

/// A stored result: a row of the `health_check_result_history_items` table.
#[model(table = "health_check_result_history_items")]
pub struct HealthCheckResultHistoryItem {
    pub id: i64,
    pub check_name: String,
    pub check_label: String,
    pub status: String,
    pub notification_message: Option<String>,
    pub short_summary: Option<String>,
    pub meta: Json,
    pub ended_at: Timestamp,
    pub batch: Uuid,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
}

impl HealthCheckResultHistoryItem {
    /// Deletes the rows created `keep_history_for_days` days ago or earlier, and returns how
    /// many it deleted: the model's `prunable()`, which `model:prune` runs in the PHP package.
    /// Schedule it in your application.
    ///
    /// # Errors
    ///
    /// Fails when the query fails.
    pub async fn prune() -> laravel::Result<u64> {
        let days = crate::config::current().keep_history_for_days;
        let cut_off = laravel::now().minus(days.days()).timestamp();

        crate::stores::on_health_connection(
            async move { Self::query().filter(Self::created_at.le(cut_off)).delete().await },
        )
        .await
    }
}
