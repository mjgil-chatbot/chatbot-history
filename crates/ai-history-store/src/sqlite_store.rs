//! SQLite storage adapter for persistent event store
//!
//! Task 29: Implement SQLite storage adapter
//!
//! This module provides a SQLite-backed implementation of the storage traits
//! defined in the store crate. It uses rusqlite for database operations.
//!
//! ## Features
//!
//! - Full schema support via migrations
//! - Transactional operations
//! - Foreign key enforcement
//! - Indexed queries for performance

use crate::traits::BlobStore;
pub use crate::traits::{
    BlobInfo, BranchInfo, CheckpointInfo, ManifestInfo, SessionInfo, TurnInfo,
};
use ai_history_core::gc::GcStore;
use ai_history_core::{
    BlobId, BranchId, CheckpointId, CoreError, CoreResult, ManifestId, SessionId, TurnId,
};
use ai_history_events::Event;
use rusqlite::{params, Connection};
use std::collections::HashMap;
use std::path::Path;

/// First-class message record for persistent message storage (task 27)
#[derive(Debug, Clone)]
pub struct MessageRecord {
    pub id: ai_history_core::MessageId,
    pub turn_id: TurnId,
    pub message_type: String,
    pub role: String,
    pub content: String,
    pub metadata: HashMap<String, String>,
    pub sequence_num: u64,
    pub created_at: String,
}

impl MessageRecord {
    pub fn new(
        turn_id: TurnId,
        message_type: &str,
        role: &str,
        content: &str,
        sequence_num: u64,
    ) -> Self {
        Self {
            id: ai_history_core::MessageId::new(),
            turn_id,
            message_type: message_type.to_string(),
            role: role.to_string(),
            content: content.to_string(),
            metadata: HashMap::new(),
            sequence_num,
            created_at: chrono::Utc::now().to_rfc3339(),
        }
    }

    pub fn with_metadata(mut self, key: &str, value: &str) -> Self {
        self.metadata.insert(key.to_string(), value.to_string());
        self
    }
}

/// Context snapshot record for task 12 - persisted reproducibility context
#[derive(Debug, Clone)]
pub struct ContextSnapshotRecord {
    pub id: String,
    pub turn_id: TurnId,
    pub snapshot_data: String, // JSON serialized ai_history_context::ContextSnapshot
    pub selected_files_count: usize,
    pub retrieved_chunks_count: usize,
    pub tool_outputs_count: usize,
    pub summary_refs_count: usize,
    pub memory_refs_count: usize,
    pub rule_refs_count: usize,
    pub system_prompt_hash: Option<String>,
    pub model_config_data: Option<String>,
    pub created_at: String,
}

impl ContextSnapshotRecord {
    pub fn new(
        turn_id: TurnId,
        snapshot_data: String,
        selected_files_count: usize,
        retrieved_chunks_count: usize,
        tool_outputs_count: usize,
        summary_refs_count: usize,
        memory_refs_count: usize,
        rule_refs_count: usize,
    ) -> Self {
        Self {
            id: format!("ctx:{}", uuid::Uuid::new_v4()),
            turn_id,
            snapshot_data,
            selected_files_count,
            retrieved_chunks_count,
            tool_outputs_count,
            summary_refs_count,
            memory_refs_count,
            rule_refs_count,
            system_prompt_hash: None,
            model_config_data: None,
            created_at: chrono::Utc::now().to_rfc3339(),
        }
    }

    pub fn with_system_prompt_hash(mut self, hash: &str) -> Self {
        self.system_prompt_hash = Some(hash.to_string());
        self
    }

    pub fn with_model_config(mut self, config: &str) -> Self {
        self.model_config_data = Some(config.to_string());
        self
    }
}

/// SQLite-backed event store
pub struct SqliteStore {
    conn: Connection,
}

/// Transaction guard for atomic operations
pub struct Transaction<'a> {
    conn: &'a Connection,
    savepoint: String,
    finished: bool,
}

mod blobs;
mod branches;
mod export_support;
pub use export_support::{BlobRow, EventRow};
mod checkpoints;
mod context;
mod cursor;
mod events;
mod gc;
mod manifests;
mod messages;
mod recovery;
mod rows;

use self::rows::{
    encode_count, encode_sequence, read_id, read_json, read_nonnegative, read_optional_id,
};
mod sessions;
mod turns;

impl SqliteStore {
    pub(crate) fn connection(&self) -> &Connection {
        &self.conn
    }

    /// Open a database at the given path
    pub fn open<P: AsRef<Path>>(path: P) -> CoreResult<Self> {
        let conn = Connection::open(path).map_err(|e| CoreError::Storage(e.to_string()))?;

        // Enable foreign keys
        conn.execute("PRAGMA foreign_keys = ON", [])
            .map_err(|e| CoreError::Storage(e.to_string()))?;

        let store = Self { conn };
        store.run_migrations()?;
        Ok(store)
    }

    /// Create an in-memory database for testing
    pub fn in_memory() -> CoreResult<Self> {
        let conn = Connection::open_in_memory().map_err(|e| CoreError::Storage(e.to_string()))?;

        conn.execute("PRAGMA foreign_keys = ON", [])
            .map_err(|e| CoreError::Storage(e.to_string()))?;

        let store = Self { conn };
        store.run_migrations()?;
        Ok(store)
    }

    /// Run database migrations
    pub fn run_migrations(&self) -> CoreResult<()> {
        // Create schema_version table if not exists
        self.conn
            .execute(
                "CREATE TABLE IF NOT EXISTS schema_version (
                    version INTEGER PRIMARY KEY,
                    applied_at TEXT NOT NULL
                )",
                [],
            )
            .map_err(|e| CoreError::Storage(e.to_string()))?;

        // Check current version
        let version: Option<i32> =
            match self
                .conn
                .query_row("SELECT version FROM schema_version LIMIT 1", [], |row| {
                    row.get::<_, i32>(0)
                }) {
                Ok(version) => Some(version),
                Err(rusqlite::Error::QueryReturnedNoRows) => None,
                Err(error) => return Err(CoreError::Storage(error.to_string())),
            };

        if version.is_none() {
            // Run initial migration
            self.conn
                .execute_batch(include_str!("../migrations/init.sql"))
                .map_err(|e| CoreError::Storage(e.to_string()))?;

            // Record schema version
            self.conn
                .execute(
                    "INSERT INTO schema_version (version, applied_at) VALUES (1, datetime('now'))",
                    [],
                )
                .map_err(|e| CoreError::Storage(e.to_string()))?;
        }

        Ok(())
    }

    /// Begin a transaction
    pub fn transaction(&self) -> CoreResult<Transaction<'_>> {
        let savepoint = format!("ai_history_{}", uuid::Uuid::new_v4().simple());
        self.conn
            .execute(&format!("SAVEPOINT {savepoint}"), [])
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(Transaction {
            conn: &self.conn,
            savepoint,
            finished: false,
        })
    }
}

// Safety: SqliteStore uses interior mutability via RefCell, but is only used
// from single-threaded contexts in this codebase. The Connection is wrapped
// in a Mutex in multi-threaded scenarios by the caller.
unsafe impl Send for SqliteStore {}
unsafe impl Sync for SqliteStore {}

impl<'a> Transaction<'a> {
    /// Commit the transaction
    pub fn commit(mut self) -> CoreResult<()> {
        self.conn
            .execute(&format!("RELEASE SAVEPOINT {}", self.savepoint), [])
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        self.finished = true;
        Ok(())
    }

    /// Rollback the transaction
    pub fn rollback(mut self) {
        self.rollback_scope();
        self.finished = true;
    }

    fn rollback_scope(&self) {
        let _ = self.conn.execute_batch(&format!(
            "ROLLBACK TO SAVEPOINT {0}; RELEASE SAVEPOINT {0}",
            self.savepoint
        ));
    }
}

impl Drop for Transaction<'_> {
    fn drop(&mut self) {
        if !self.finished {
            self.rollback_scope();
        }
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod transaction_lifecycle_tests;

#[cfg(test)]
mod corruption_tests;
#[cfg(test)]
mod fixtures;

#[cfg(test)]
mod crud_reopen_tests;

#[cfg(test)]
mod atomicity_tests;
#[cfg(test)]
mod query_error_tests;

#[cfg(test)]
mod migration_tests;

#[cfg(test)]
mod lineage_tests;
