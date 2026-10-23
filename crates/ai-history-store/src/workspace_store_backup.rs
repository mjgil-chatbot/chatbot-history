use crate::workspace_store::HistoryStore;
use ai_history_core::{CoreError, CoreResult};
use rusqlite::{params, Connection};
use std::fs;
use std::path::{Path, PathBuf};

const BACKUP_SNAPSHOT_KIND_KEY: &str = "backup_snapshot_kind";
const BACKUP_SNAPSHOT_KIND_METADATA: &str = "metadata-snapshot";

impl HistoryStore {
    pub fn write_metadata_snapshot<P: AsRef<Path>>(&self, destination: P) -> CoreResult<()> {
        let destination = destination.as_ref();
        self.validate_snapshot_destination(destination)?;
        self.migrate_all_legacy_inline_blobs()?;
        let parent = destination
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(parent).map_err(io_err)?;
        let pending = PendingSnapshot::new(parent)?;
        self.populate_metadata_snapshot(&pending.path)?;
        fs::File::open(&pending.path)
            .map_err(io_err)?
            .sync_all()
            .map_err(io_err)?;
        fs::rename(&pending.path, destination).map_err(io_err)?;
        Ok(())
    }

    fn validate_snapshot_destination(&self, destination: &Path) -> CoreResult<()> {
        let source = fs::canonicalize(self.db_path()).map_err(io_err)?;
        let target = match fs::canonicalize(destination) {
            Ok(path) => path,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(io_err(error)),
        };
        let mut same_file = source == target;
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let source_metadata = fs::metadata(&source).map_err(io_err)?;
            let target_metadata = fs::metadata(&target).map_err(io_err)?;
            same_file |= source_metadata.dev() == target_metadata.dev()
                && source_metadata.ino() == target_metadata.ino();
        }
        if same_file {
            return Err(CoreError::Validation(
                "metadata snapshot cannot replace its live source database".into(),
            ));
        }
        Ok(())
    }

    fn populate_metadata_snapshot(&self, destination: &Path) -> CoreResult<()> {
        let _ = Self::open(destination)?;
        let destination_conn = Connection::open(destination).map_err(storage_err)?;
        let source_path = self.db_path().display().to_string();
        destination_conn
            .execute("ATTACH DATABASE ?1 AS source", [source_path.as_str()])
            .map_err(storage_err)?;
        destination_conn
            .execute_batch(
                "BEGIN;
                 DELETE FROM sessions;
                 DELETE FROM branches;
                 DELETE FROM turns;
                 DELETE FROM events;
                 DELETE FROM checkpoints;
                 DELETE FROM manifests;
                 DELETE FROM blobs;
                 DELETE FROM materialized_views;
                 DELETE FROM cursor_position;
                 DELETE FROM app_state;
                 DELETE FROM messages;
                 DELETE FROM context_snapshots;
                 DELETE FROM blob_objects;
                 DELETE FROM blob_refs;
                 DELETE FROM store_settings;
                 INSERT INTO sessions SELECT * FROM source.sessions;
                 INSERT INTO branches SELECT * FROM source.branches;
                 INSERT INTO turns SELECT * FROM source.turns;
                 INSERT INTO events SELECT * FROM source.events;
                 INSERT INTO checkpoints SELECT * FROM source.checkpoints;
                 INSERT INTO manifests SELECT * FROM source.manifests;
                 INSERT INTO blobs (id, session_id, hash, size, content, created_at)
                 SELECT id, session_id, hash, size, X'', created_at FROM source.blobs;
                 INSERT INTO materialized_views SELECT * FROM source.materialized_views;
                 INSERT INTO cursor_position SELECT * FROM source.cursor_position;
                 INSERT INTO app_state SELECT * FROM source.app_state;
                 INSERT INTO messages SELECT * FROM source.messages;
                 INSERT INTO context_snapshots SELECT * FROM source.context_snapshots;
                 INSERT INTO blob_objects SELECT * FROM source.blob_objects;
                 INSERT INTO blob_refs SELECT * FROM source.blob_refs;
                 INSERT INTO store_settings SELECT * FROM source.store_settings;
                 COMMIT;",
            )
            .map_err(storage_err)?;
        destination_conn
            .execute("DETACH DATABASE source", [])
            .map_err(storage_err)?;
        destination_conn
            .execute(
                "INSERT INTO store_settings (key, value, updated_at)
                 VALUES (?1, ?2, datetime('now'))
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
                params![BACKUP_SNAPSHOT_KIND_KEY, BACKUP_SNAPSHOT_KIND_METADATA],
            )
            .map_err(storage_err)?;
        destination_conn
            .execute_batch("VACUUM")
            .map_err(storage_err)?;
        Ok(())
    }
}

struct PendingSnapshot {
    path: PathBuf,
}

impl PendingSnapshot {
    fn new(parent: &Path) -> CoreResult<Self> {
        let path = parent.join(format!(
            ".pending-snapshot-{}.db",
            uuid::Uuid::new_v4().simple()
        ));
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(io_err)?;
        Ok(Self { path })
    }
}

impl Drop for PendingSnapshot {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn io_err(error: std::io::Error) -> CoreError {
    CoreError::Storage(error.to_string())
}

fn storage_err(error: rusqlite::Error) -> CoreError {
    CoreError::Storage(error.to_string())
}

#[cfg(test)]
mod tests;
