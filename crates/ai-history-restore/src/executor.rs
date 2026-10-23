//! Restore execution with transactional support

use super::planner::{RestoreOperation, RestorePlan};
use ai_history_core::{CheckpointId, ContentHash, CoreResult, SessionId};
use ai_history_store::traits::BlobStore;
use std::collections::HashSet;
use std::fs;
use std::path::Path;

mod operations;
mod paths;
use paths::destination;
mod verification;
use operations::{
    execute_create_dir, execute_create_file, execute_delete_file, execute_operation_staged,
    execute_update_file, preflight_check,
};
pub use verification::{verify_restore, verify_restore_simple};

/// Detailed error categories for restore verification
#[derive(Debug, Clone, PartialEq)]
pub enum RestoreVerificationError {
    /// A file exists in the workspace that is not part of the restore plan
    UnexpectedFile { path: String },
    /// A file required by the plan does not exist in the workspace
    MissingFile { path: String },
    /// A file's content does not match the expected hash
    ContentMismatch {
        path: String,
        expected: ContentHash,
        actual: ContentHash,
    },
    /// A required directory does not exist
    MissingDirectory { path: String },
    /// A file exists that should have been deleted
    FileShouldNotExist { path: String },
    /// A directory exists that should have been deleted
    DirectoryShouldNotExist { path: String },
    /// IO error while reading or accessing a file (permission denied, etc.)
    IoError { path: String, message: String },
    /// Generic verification failure
    VerificationFailed { message: String },
}

/// Result of a restore execution
#[derive(Debug, Clone)]
pub struct RestoreResult {
    pub success: bool,
    pub files_restored: usize,
    pub files_failed: usize,
    pub errors: Vec<String>,
}

impl RestoreResult {
    pub fn success(files_restored: usize) -> Self {
        Self {
            success: true,
            files_restored,
            files_failed: 0,
            errors: Vec::new(),
        }
    }

    pub fn failure(error: String) -> Self {
        Self {
            success: false,
            files_restored: 0,
            files_failed: 0,
            errors: vec![error],
        }
    }

    pub fn add_error(&mut self, error: String) {
        self.errors.push(error);
        self.files_failed += 1;
    }
}

/// Pre-mutation state captured for rollback
#[derive(Debug, Clone)]
struct RollbackEntry {
    /// Original content if file existed and was modified/deleted
    content: Option<Vec<u8>>,
    /// Original metadata if file existed
    metadata: std::fs::Metadata,
}

/// Transactional restore execution state
pub struct RestoreTransaction {
    /// Files that were created/modified (for rollback)
    modified_files: HashSet<String>,
    /// Files that were deleted (for rollback)
    deleted_files: HashSet<String>,
    /// Pre-mutation state captured before mutations
    rollback_data: std::collections::HashMap<String, RollbackEntry>,
    created_dirs: HashSet<String>,
}

impl Default for RestoreTransaction {
    fn default() -> Self {
        Self::new()
    }
}

impl RestoreTransaction {
    pub fn new() -> Self {
        Self {
            modified_files: HashSet::new(),
            deleted_files: HashSet::new(),
            rollback_data: std::collections::HashMap::new(),
            created_dirs: HashSet::new(),
        }
    }

    /// Record that a file was modified with its pre-mutation state
    pub fn record_modified(
        &mut self,
        path: String,
        original_content: Option<Vec<u8>>,
        metadata: Option<std::fs::Metadata>,
    ) {
        if !self.modified_files.contains(&path) && !self.deleted_files.contains(&path) {
            if let (Some(content), Some(meta)) = (original_content, metadata) {
                self.rollback_data.insert(
                    path.clone(),
                    RollbackEntry {
                        content: Some(content),
                        metadata: meta,
                    },
                );
            }
        }
        self.modified_files.insert(path);
    }

    /// Record that a file was deleted with its pre-mutation state
    pub fn record_deleted(
        &mut self,
        path: String,
        original_content: Option<Vec<u8>>,
        metadata: Option<std::fs::Metadata>,
    ) {
        if !self.modified_files.contains(&path) && !self.deleted_files.contains(&path) {
            if let (Some(content), Some(meta)) = (original_content, metadata) {
                self.rollback_data.insert(
                    path.clone(),
                    RollbackEntry {
                        content: Some(content),
                        metadata: meta,
                    },
                );
            }
        }
        self.deleted_files.insert(path);
    }

    /// Commit the transaction
    pub fn commit(&mut self) {
        // Clear state
        self.modified_files.clear();
        self.deleted_files.clear();
        self.rollback_data.clear();
        self.created_dirs.clear();
    }

    /// Rollback all changes
    pub fn rollback(&self, workspace_root: &Path) -> CoreResult<()> {
        for path in self.modified_files.union(&self.deleted_files) {
            let full_path = destination(workspace_root, path)?;
            if let Some(entry) = self.rollback_data.get(path) {
                if let Some(content) = &entry.content {
                    if let Some(parent) = full_path.parent() {
                        fs::create_dir_all(parent)?;
                    }
                    fs::write(&full_path, content)?;
                    fs::set_permissions(&full_path, entry.metadata.permissions())?;
                }
            } else {
                match fs::remove_file(&full_path) {
                    Ok(()) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => return Err(e.into()),
                }
            }
        }
        let mut directories: Vec<_> = self.created_dirs.iter().collect();
        directories.sort_by_key(|path| std::cmp::Reverse(Path::new(path).components().count()));
        for path in directories {
            let full_path = destination(workspace_root, path)?;
            match fs::remove_dir(full_path) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
        }
        Ok(())
    }

    fn create_directories(&mut self, path: &Path, root: &Path) -> CoreResult<()> {
        let mut current = path;
        while current != root && !current.exists() {
            let relative = current
                .strip_prefix(root)
                .map_err(|e| ai_history_core::CoreError::Validation(e.to_string()))?;
            self.created_dirs
                .insert(relative.to_string_lossy().into_owned());
            current = current.parent().ok_or_else(|| {
                ai_history_core::CoreError::Validation("directory has no workspace parent".into())
            })?;
        }
        fs::create_dir_all(path)?;
        Ok(())
    }

    /// Get list of modified files
    pub fn modified_files(&self) -> &HashSet<String> {
        &self.modified_files
    }

    /// Get list of deleted files
    pub fn deleted_files(&self) -> &HashSet<String> {
        &self.deleted_files
    }
}

/// Execute a restore plan transactionally against a workspace and blob store
pub fn execute_restore<B: BlobStore + ?Sized>(
    plan: &RestorePlan,
    workspace_root: &Path,
    blob_store: &B,
) -> CoreResult<RestoreResult> {
    execute_restore_transactional(plan, workspace_root, blob_store)
}

/// Execute a restore plan transactionally with rollback on failure
pub fn execute_restore_transactional<B: BlobStore + ?Sized>(
    plan: &RestorePlan,
    workspace_root: &Path,
    blob_store: &B,
) -> CoreResult<RestoreResult> {
    if !plan.mode.includes_workspace() {
        return Ok(RestoreResult::success(0));
    }
    if crate::conflict::has_unresolved_conflicts(&plan.conflicts) {
        return Ok(RestoreResult::failure(
            "Restore has unresolved or unsupported conflicts".into(),
        ));
    }
    // Validate safety checkpoint requirement for destructive restore modes
    if plan.mode.includes_workspace() {
        if plan.safety_checkpoint_id.is_none() {
            return Ok(RestoreResult::failure(
                "Safety checkpoint required for destructive restore but not provided".to_string(),
            ));
        }
    }

    let mut transaction = RestoreTransaction::new();
    let mut result = RestoreResult::success(0);

    // Stage 1: Pre-flight check all operations before executing any
    for operation in &plan.operations {
        if let Err(e) = destination(workspace_root, operation.path())
            .and_then(|_| preflight_check(operation, blob_store))
        {
            result.add_error(format!("Preflight failed for {}: {}", operation.path(), e));
            result.success = false;
            return Ok(result); // Fail fast before any modifications
        }
    }

    // Stage 2: Execute all operations, rolling back on failure
    for operation in &plan.operations {
        let op_result =
            execute_operation_staged(operation, workspace_root, blob_store, &mut transaction);
        match op_result {
            Ok(()) => result.files_restored += 1,
            Err(e) => {
                result.add_error(format!("{}: {}", operation.path(), e));
                result.success = false;
                // Rollback on failure
                if let Err(error) = transaction.rollback(workspace_root) {
                    result.add_error(format!("Rollback failed: {}", error));
                }
                result.files_restored = 0;
                return Ok(result);
            }
        }
    }

    // Stage 3: Commit transaction on success
    transaction.commit();
    Ok(result)
}

/// Non-staged execute_operation for backward compatibility (no transaction tracking)
pub fn execute_operation<B: BlobStore + ?Sized>(
    operation: &RestoreOperation,
    workspace_root: &Path,
    blob_store: &B,
) -> CoreResult<()> {
    destination(workspace_root, operation.path())?;
    match operation {
        RestoreOperation::CreateFile { path, blob_hash } => {
            execute_create_file(path, blob_hash, workspace_root, blob_store)
        }
        RestoreOperation::UpdateFile { path, blob_hash } => {
            execute_update_file(path, blob_hash, workspace_root, blob_store)
        }
        RestoreOperation::DeleteFile { path } => execute_delete_file(path, workspace_root),
        RestoreOperation::CreateDir { path } => execute_create_dir(path, workspace_root),
        RestoreOperation::NoOp { path: _ } => Ok(()),
    }
}

/// Rollback a failed restore using safety checkpoint
///
/// This recovers the workspace to its state before the failed restore by:
/// 1. Loading the safety checkpoint's manifest
/// 2. Getting the current workspace manifest (via scanner)
/// 3. Building a restore plan from current to safety checkpoint state
/// 4. Executing that plan
pub fn rollback_restore<B: BlobStore + ?Sized>(
    session_id: SessionId,
    safety_checkpoint_id: CheckpointId,
    workspace_root: &Path,
    store: &ai_history_store::sqlite_store::SqliteStore,
    blob_store: &B,
) -> CoreResult<()> {
    // Step 1: Load the safety checkpoint to get its manifest
    let checkpoint = store.get_checkpoint(safety_checkpoint_id)?.ok_or_else(|| {
        ai_history_core::CoreError::Storage(format!(
            "Safety checkpoint {} not found",
            safety_checkpoint_id
        ))
    })?;

    if checkpoint.session_id != session_id {
        return Err(ai_history_core::CoreError::Validation(
            "safety checkpoint belongs to a different session".into(),
        ));
    }

    // Step 2: Get the safety manifest
    let safety_manifest_info = store.get_manifest(checkpoint.manifest_id)?.ok_or_else(|| {
        ai_history_core::CoreError::Storage(format!(
            "Safety manifest {} not found",
            checkpoint.manifest_id
        ))
    })?;

    if safety_manifest_info.session_id != session_id
        || safety_manifest_info.checkpoint_id != checkpoint.id
    {
        return Err(ai_history_core::CoreError::Validation(
            "safety manifest ownership does not match checkpoint".into(),
        ));
    }

    // Deserialize manifest_data to Manifest
    let safety_manifest: ai_history_snapshot::manifest::Manifest =
        serde_json::from_str(&safety_manifest_info.manifest_data)
            .map_err(|e| ai_history_core::CoreError::Serialization(e.to_string()))?;

    if safety_manifest.id != safety_manifest_info.id {
        return Err(ai_history_core::CoreError::Validation(
            "safety manifest identity does not match metadata".into(),
        ));
    }

    // Step 3: Scan current workspace to get its manifest
    use ai_history_snapshot::scanner::{Scanner, ScannerConfig};
    let scanner = Scanner::new(ScannerConfig::default());
    let ws_path =
        ai_history_core::WorkspacePath::from_string(workspace_root.to_str().ok_or_else(|| {
            ai_history_core::CoreError::Validation("workspace root must be UTF-8".into())
        })?);
    let current_manifest = scanner.scan(&ws_path)?;

    // Step 4: Build a restore plan from current to safety checkpoint
    use super::planner::{build_restore_plan, ConflictPolicy, RestoreMode};
    let mut plan = build_restore_plan(
        &current_manifest,
        &safety_manifest,
        None,
        ConflictPolicy::Automatic,
        RestoreMode::Both,
    );

    // Set the safety checkpoint - we're rolling back TO this checkpoint,
    // so it serves as the safety net for the rollback operation itself
    plan.safety_checkpoint_id = Some(safety_checkpoint_id);

    // Step 5: Execute the plan
    let result = execute_restore_transactional(&plan, workspace_root, blob_store)?;

    if result.success {
        Ok(())
    } else {
        Err(ai_history_core::CoreError::Restore(format!(
            "Rollback failed: {:?}",
            result.errors
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ai_history_store::traits::BlobInfo;

    include!("executor/tests_1.rs");
    include!("executor/tests_2.rs");
    include!("executor/tests_3.rs");
}

#[cfg(test)]
mod regression_tests;

#[cfg(test)]
mod integrity_tests;
