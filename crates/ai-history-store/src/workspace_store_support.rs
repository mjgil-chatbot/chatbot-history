use ai_history_core::{CoreError, CoreResult};
use chrono::{DateTime, NaiveDate, NaiveDateTime, Utc};
use rusqlite::Connection;
use serde_json::Value;
use std::fs;
use std::path::Path;
use std::time::Duration;

/// Initialize totals once for older stores, then maintain them on every SQL
/// mutation, including migrations, garbage collection, and other connections.
pub(super) fn initialize_blob_usage(conn: &mut Connection) -> CoreResult<()> {
    let tx = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(storage_err)?;
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS blob_usage (
            id INTEGER PRIMARY KEY CHECK (id = 1),
            stored_bytes INTEGER NOT NULL
         );",
    )
    .map_err(storage_err)?;
    let initialized: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM blob_usage WHERE id = 1)",
            [],
            |row| row.get(0),
        )
        .map_err(storage_err)?;
    if !initialized {
        tx.execute(
            "INSERT INTO blob_usage (id, stored_bytes)
             SELECT 1, COALESCE(SUM(stored_size), 0) FROM blob_objects",
            [],
        )
        .map_err(storage_err)?;
    }
    tx.execute_batch(
        "CREATE TRIGGER IF NOT EXISTS blob_usage_insert AFTER INSERT ON blob_objects
         BEGIN UPDATE blob_usage SET stored_bytes = stored_bytes + NEW.stored_size WHERE id = 1; END;
         CREATE TRIGGER IF NOT EXISTS blob_usage_delete AFTER DELETE ON blob_objects
         BEGIN UPDATE blob_usage SET stored_bytes = stored_bytes - OLD.stored_size WHERE id = 1; END;
         CREATE TRIGGER IF NOT EXISTS blob_usage_update AFTER UPDATE OF stored_size ON blob_objects
         BEGIN UPDATE blob_usage SET stored_bytes = stored_bytes + NEW.stored_size - OLD.stored_size WHERE id = 1; END;",
    ).map_err(storage_err)?;
    tx.commit().map_err(storage_err)
}

pub(super) fn extract_manifest_blob_hashes(manifest_data: &str) -> CoreResult<Vec<String>> {
    let json: Value = serde_json::from_str(manifest_data)
        .map_err(|e| CoreError::Storage(format!("invalid manifest JSON: {}", e)))?;
    let object = json
        .as_object()
        .ok_or_else(|| CoreError::Storage("manifest must be an object".into()))?;
    let Some(entries) = object.get("entries") else {
        return Ok(Vec::new());
    };
    let entries = entries
        .as_object()
        .ok_or_else(|| CoreError::Storage("manifest entries must be an object".into()))?;
    entries
        .values()
        .map(|entry| {
            let value = entry
                .get("blob_hash")
                .ok_or_else(|| CoreError::Storage("manifest entry is missing blob_hash".into()))?;
            if let Some(raw) = value.as_str() {
                let raw = raw.strip_prefix("blob:").unwrap_or(raw);
                let hash = ai_history_core::ContentHash::from_hex(raw).map_err(|e| {
                    CoreError::Storage(format!("invalid manifest blob hash: {}", e))
                })?;
                Ok(hash.to_hex())
            } else {
                let hash: ai_history_core::ContentHash = serde_json::from_value(value.clone())
                    .map_err(|e| {
                        CoreError::Storage(format!("invalid manifest blob hash: {}", e))
                    })?;
                Ok(hash.to_hex())
            }
        })
        .collect()
}

pub(super) fn is_older_than_grace(raw: &str, grace: Duration) -> bool {
    parse_store_timestamp(raw)
        .and_then(|created_at| Utc::now().signed_duration_since(created_at).to_std().ok())
        .map(|age| age >= grace)
        .unwrap_or(false)
}

pub(super) fn prune_empty_object_dirs(root: &Path, mut current: Option<&Path>) {
    while let Some(path) = current {
        if path == root {
            break;
        }
        match fs::remove_dir(path) {
            Ok(()) => current = path.parent(),
            Err(_) => break,
        }
    }
}

pub(super) fn query_count(conn: &Connection, sql: &str) -> CoreResult<usize> {
    conn.query_row(sql, [], |row| row.get::<_, i64>(0))
        .map(|count| count as usize)
        .map_err(storage_err)
}

pub(super) fn query_sum(conn: &Connection, sql: &str) -> CoreResult<u64> {
    conn.query_row(sql, [], |row| row.get::<_, i64>(0))
        .map(|sum| sum.max(0) as u64)
        .map_err(storage_err)
}

pub(super) fn collect_mapped_rows<T, F>(mapped: rusqlite::MappedRows<'_, F>) -> CoreResult<Vec<T>>
where
    F: FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
{
    mapped.collect::<Result<Vec<_>, _>>().map_err(storage_err)
}

pub(super) fn storage_err(error: rusqlite::Error) -> CoreError {
    CoreError::Storage(error.to_string())
}

fn parse_store_timestamp(raw: &str) -> Option<DateTime<Utc>> {
    if let Ok(parsed) = DateTime::parse_from_rfc3339(raw) {
        return Some(parsed.with_timezone(&Utc));
    }
    if let Ok(parsed) = NaiveDateTime::parse_from_str(raw, "%Y-%m-%d %H:%M:%S%.f") {
        return Some(parsed.and_utc());
    }
    NaiveDate::parse_from_str(raw, "%Y-%m-%d")
        .ok()?
        .and_hms_opt(0, 0, 0)
        .map(|naive| naive.and_utc())
}
