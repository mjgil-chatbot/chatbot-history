use super::*;

/// Preflight check - verify all resources are available before starting
pub(super) fn preflight_check<B: BlobStore + ?Sized>(
    operation: &RestoreOperation,
    blob_store: &B,
) -> CoreResult<()> {
    match operation {
        RestoreOperation::CreateFile { blob_hash, .. }
        | RestoreOperation::UpdateFile { blob_hash, .. } => {
            read_verified_blob(blob_store, blob_hash)?;
            // Verify we can create parent dirs (just check, don't create)
            Ok(())
        }
        RestoreOperation::DeleteFile { .. }
        | RestoreOperation::CreateDir { .. }
        | RestoreOperation::NoOp { .. } => Ok(()),
    }
}

/// Execute a single restore operation and track for rollback
pub(super) fn execute_operation_staged<B: BlobStore + ?Sized>(
    operation: &RestoreOperation,
    workspace_root: &Path,
    blob_store: &B,
    transaction: &mut RestoreTransaction,
) -> CoreResult<()> {
    match operation {
        RestoreOperation::CreateFile { path, blob_hash } => {
            execute_create_file_staged(path, blob_hash, workspace_root, blob_store, transaction)
        }
        RestoreOperation::UpdateFile { path, blob_hash } => {
            execute_update_file_staged(path, blob_hash, workspace_root, blob_store, transaction)
        }
        RestoreOperation::DeleteFile { path } => {
            execute_delete_file_staged(path, workspace_root, transaction)
        }
        RestoreOperation::CreateDir { path } => {
            execute_create_dir_staged(path, workspace_root, transaction)
        }
        RestoreOperation::NoOp { path: _ } => Ok(()),
    }
}

pub(super) fn execute_create_file<B: BlobStore + ?Sized>(
    path: &str,
    blob_hash: &ContentHash,
    workspace_root: &Path,
    blob_store: &B,
) -> CoreResult<()> {
    // Read blob from blob store
    let blob_data = read_verified_blob(blob_store, blob_hash)?;

    // Create parent directories if needed
    let full_path = destination(workspace_root, path)?;
    if let Some(parent) = full_path.parent() {
        std::fs::create_dir_all(parent)?;
    }

    // Write file
    std::fs::write(&full_path, &blob_data)?;

    Ok(())
}

/// Staged version that tracks changes for rollback
fn execute_create_file_staged<B: BlobStore + ?Sized>(
    path: &str,
    blob_hash: &ContentHash,
    workspace_root: &Path,
    blob_store: &B,
    transaction: &mut RestoreTransaction,
) -> CoreResult<()> {
    // Read blob from blob store
    let blob_data = read_verified_blob(blob_store, blob_hash)?;

    let full_path = destination(workspace_root, path)?;
    let (original_content, original_metadata) = capture_original(&full_path)?;
    transaction.record_modified(path.to_string(), original_content, original_metadata);
    if let Some(parent) = full_path.parent() {
        transaction.create_directories(parent, workspace_root)?;
    }
    std::fs::write(&full_path, &blob_data)?;

    Ok(())
}

pub(super) fn execute_update_file<B: BlobStore + ?Sized>(
    path: &str,
    blob_hash: &ContentHash,
    workspace_root: &Path,
    blob_store: &B,
) -> CoreResult<()> {
    // Same as create - just overwrite existing file
    execute_create_file(path, blob_hash, workspace_root, blob_store)
}

/// Staged version that tracks changes for rollback
fn execute_update_file_staged<B: BlobStore + ?Sized>(
    path: &str,
    blob_hash: &ContentHash,
    workspace_root: &Path,
    blob_store: &B,
    transaction: &mut RestoreTransaction,
) -> CoreResult<()> {
    // Same implementation as create file staged (overwrites are tracked)
    execute_create_file_staged(path, blob_hash, workspace_root, blob_store, transaction)
}

pub(super) fn execute_delete_file(path: &str, workspace_root: &Path) -> CoreResult<()> {
    let full_path = destination(workspace_root, path)?;
    if full_path.exists() {
        std::fs::remove_file(&full_path)?;
    }
    Ok(())
}

/// Staged version that tracks deleted files for rollback
fn execute_delete_file_staged(
    path: &str,
    workspace_root: &Path,
    transaction: &mut RestoreTransaction,
) -> CoreResult<()> {
    let full_path = destination(workspace_root, path)?;
    if full_path.exists() {
        let (original_content, original_metadata) = capture_original(&full_path)?;

        // Record that this file was deleted with its original content
        transaction.record_deleted(path.to_string(), original_content, original_metadata);
        std::fs::remove_file(&full_path)?;
    }
    Ok(())
}

pub(super) fn execute_create_dir(path: &str, workspace_root: &Path) -> CoreResult<()> {
    let full_path = destination(workspace_root, path)?;
    std::fs::create_dir_all(&full_path)?;
    Ok(())
}

/// Staged version that tracks created directories
fn execute_create_dir_staged(
    path: &str,
    workspace_root: &Path,
    transaction: &mut RestoreTransaction,
) -> CoreResult<()> {
    let full_path = destination(workspace_root, path)?;
    transaction.create_directories(&full_path, workspace_root)?;
    Ok(())
}

fn capture_original(path: &Path) -> CoreResult<(Option<Vec<u8>>, Option<fs::Metadata>)> {
    match fs::metadata(path) {
        Ok(metadata) if metadata.is_file() => Ok((Some(fs::read(path)?), Some(metadata))),
        Ok(_) => Err(ai_history_core::CoreError::Restore(
            "restore file destination is not a regular file".into(),
        )),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok((None, None)),
        Err(e) => Err(e.into()),
    }
}

fn read_verified_blob<B: BlobStore + ?Sized>(store: &B, hash: &ContentHash) -> CoreResult<Vec<u8>> {
    let bytes = store
        .read_blob(hash.as_bytes())?
        .ok_or_else(|| ai_history_core::CoreError::Storage(format!("Blob {} not found", hash)))?;
    if ContentHash::new(&bytes) != *hash {
        return Err(ai_history_core::CoreError::Checksum(format!(
            "Blob {} does not match its content",
            hash
        )));
    }
    Ok(bytes)
}
