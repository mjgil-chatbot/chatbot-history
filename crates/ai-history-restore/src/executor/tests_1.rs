#[test]
fn test_restore_result_success() {
    let result = RestoreResult::success(5);
    assert!(result.success);
    assert_eq!(result.files_restored, 5);
    assert!(result.errors.is_empty());
}

#[test]
fn test_restore_result_failure() {
    let result = RestoreResult::failure("Test error".to_string());
    assert!(!result.success);
    assert!(result.errors.contains(&"Test error".to_string()));
}

#[test]
fn test_restore_result_add_error() {
    let mut result = RestoreResult::success(3);
    result.add_error("Error 1".to_string());
    result.add_error("Error 2".to_string());
    assert_eq!(result.files_failed, 2);
    assert_eq!(result.errors.len(), 2);
}

#[test]
fn test_verify_restore_noop() {
    use crate::planner::{RestoreMode, RestoreOperation, RestorePlan};
    use ai_history_core::{CheckpointId, SessionId};

    // Create temp workspace
    let temp = tempfile::TempDir::new().unwrap();

    // Create a plan with NoOp operations
    let mut plan = RestorePlan::new(CheckpointId::new(), SessionId::new(), RestoreMode::Both);
    plan.add_operation(RestoreOperation::NoOp {
        path: "nonexistent.txt".to_string(),
    });

    // Verify should succeed (NoOp doesn't require file to exist)
    let result = verify_restore(&plan, temp.path());
    assert!(result.is_ok());
    assert!(result.unwrap().0);
}

#[test]
fn test_execute_create_file_creates_parent_dirs() {
    use ai_history_core::ContentHash;

    let temp = tempfile::TempDir::new().unwrap();
    let workspace_root = temp.path();

    // Create a mock blob store
    struct MockBlobStore;
    impl BlobStore for MockBlobStore {
        fn read_blob(&self, _hash: &[u8]) -> CoreResult<Option<Vec<u8>>> {
            Ok(Some(b"test content".to_vec()))
        }
        fn has_blob(&self, _hash: &[u8]) -> bool {
            true
        }
        fn write_blob(&mut self, _hash: &[u8], _data: &[u8]) -> CoreResult<()> {
            Ok(())
        }
        fn delete_blob(&mut self, _hash: &[u8]) -> CoreResult<()> {
            Ok(())
        }
        fn list_blobs(&self, _session_id: SessionId) -> CoreResult<Vec<BlobInfo>> {
            Ok(vec![])
        }
    }

    let operation = RestoreOperation::CreateFile {
        path: "subdir/nested/file.txt".to_string(),
        blob_hash: ContentHash::new(b"test content"),
    };

    let result = execute_operation(&operation, workspace_root, &MockBlobStore);
    assert!(result.is_ok());
    assert!(workspace_root.join("subdir/nested/file.txt").exists());
}

#[test]
fn test_execute_delete_file() {
    let temp = tempfile::TempDir::new().unwrap();
    let workspace_root = temp.path();

    // Create a file first
    std::fs::write(workspace_root.join("to_delete.txt"), b"content").unwrap();
    assert!(workspace_root.join("to_delete.txt").exists());

    let operation = RestoreOperation::DeleteFile {
        path: "to_delete.txt".to_string(),
    };

    let result = execute_delete_file("to_delete.txt", workspace_root);
    assert!(result.is_ok());
    assert!(!workspace_root.join("to_delete.txt").exists());
}

#[test]
fn test_execute_delete_file_nonexistent() {
    let temp = tempfile::TempDir::new().unwrap();
    let workspace_root = temp.path();

    // Deleting a non-existent file should succeed
    let operation = RestoreOperation::DeleteFile {
        path: "does_not_exist.txt".to_string(),
    };

    let result = execute_delete_file("does_not_exist.txt", workspace_root);
    assert!(result.is_ok());
}

#[test]
fn test_execute_create_dir() {
    let temp = tempfile::TempDir::new().unwrap();
    let workspace_root = temp.path();

    let operation = RestoreOperation::CreateDir {
        path: "new_directory".to_string(),
    };

    let result = execute_create_dir("new_directory", workspace_root);
    assert!(result.is_ok());
    assert!(workspace_root.join("new_directory").is_dir());
}

#[test]
fn test_execute_create_dir_nested() {
    let temp = tempfile::TempDir::new().unwrap();
    let workspace_root = temp.path();

    let operation = RestoreOperation::CreateDir {
        path: "a/b/c".to_string(),
    };

    let result = execute_create_dir("a/b/c", workspace_root);
    assert!(result.is_ok());
    assert!(workspace_root.join("a/b/c").is_dir());
}

#[test]
fn test_verify_restore_create_file() {
    use crate::planner::{RestoreMode, RestoreOperation, RestorePlan};
    use ai_history_core::{CheckpointId, ContentHash, SessionId};

    let temp = tempfile::TempDir::new().unwrap();
    let workspace_root = temp.path();

    // Create a file that matches the expected content
    let content = b"expected content";
    std::fs::write(workspace_root.join("file.txt"), content).unwrap();

    let hash = ContentHash::new(content);
    let mut plan = RestorePlan::new(CheckpointId::new(), SessionId::new(), RestoreMode::Both);
    plan.add_operation(RestoreOperation::CreateFile {
        path: "file.txt".to_string(),
        blob_hash: hash,
    });

    let result = verify_restore(&plan, workspace_root);
    assert!(result.is_ok());
    assert!(result.unwrap().0);
}

#[test]
fn test_verify_restore_delete_file() {
    use crate::planner::{RestoreMode, RestoreOperation, RestorePlan};
    use ai_history_core::{CheckpointId, SessionId};

    let temp = tempfile::TempDir::new().unwrap();
    let workspace_root = temp.path();

    // Don't create the file - that's what we're verifying (it should be deleted)
    let mut plan = RestorePlan::new(CheckpointId::new(), SessionId::new(), RestoreMode::Both);
    plan.add_operation(RestoreOperation::DeleteFile {
        path: "deleted_file.txt".to_string(),
    });

    let result = verify_restore(&plan, workspace_root);
    assert!(result.is_ok());
    assert!(result.unwrap().0); // File doesn't exist, so delete is verified
}

#[test]
fn test_verify_restore_content_mismatch() {
    use crate::planner::{RestoreMode, RestoreOperation, RestorePlan};
    use ai_history_core::{CheckpointId, ContentHash, SessionId};

    let temp = tempfile::TempDir::new().unwrap();
    let workspace_root = temp.path();

    // Create a file with WRONG content
    std::fs::write(workspace_root.join("file.txt"), b"wrong content").unwrap();

    let hash = ContentHash::new(b"expected content"); // Different content
    let mut plan = RestorePlan::new(CheckpointId::new(), SessionId::new(), RestoreMode::Both);
    plan.add_operation(RestoreOperation::CreateFile {
        path: "file.txt".to_string(),
        blob_hash: hash,
    });

    let result = verify_restore(&plan, workspace_root);
    assert!(result.is_ok());
    assert!(!result.unwrap().0); // Content mismatch
}

#[test]
fn test_transaction_rollback_restores_modified_file() {
    let temp = tempfile::TempDir::new().unwrap();
    let workspace_root = temp.path();

    // Create original file
    let file_path = workspace_root.join("original.txt");
    std::fs::write(&file_path, b"original content").unwrap();
    let original_meta = std::fs::metadata(&file_path).unwrap();

    // Create transaction and record modification
    let mut transaction = RestoreTransaction::new();
    transaction.record_modified(
        "original.txt".to_string(),
        Some(b"original content".to_vec()),
        Some(original_meta),
    );

    // Simulate modification (overwrite file)
    std::fs::write(&file_path, b"modified content").unwrap();
    assert_eq!(std::fs::read(&file_path).unwrap(), b"modified content");

    // Rollback
    transaction.rollback(workspace_root).unwrap();

    // File should be restored to original content
    assert_eq!(std::fs::read(&file_path).unwrap(), b"original content");
}

#[test]
fn test_transaction_rollback_restores_deleted_file() {
    let temp = tempfile::TempDir::new().unwrap();
    let workspace_root = temp.path();

    // Create original file
    let file_path = workspace_root.join("deleted_file.txt");
    std::fs::write(&file_path, b"file content").unwrap();
    let original_meta = std::fs::metadata(&file_path).unwrap();

    // Create transaction and record deletion
    let mut transaction = RestoreTransaction::new();
    transaction.record_deleted(
        "deleted_file.txt".to_string(),
        Some(b"file content".to_vec()),
        Some(original_meta),
    );

    // Simulate deletion
    std::fs::remove_file(&file_path).unwrap();
    assert!(!file_path.exists());

    // Rollback
    transaction.rollback(workspace_root).unwrap();

    // File should be restored
    assert!(file_path.exists());
    assert_eq!(std::fs::read(&file_path).unwrap(), b"file content");
}

#[test]
fn test_transaction_rollback_restores_deleted_nested_file() {
    let temp = tempfile::TempDir::new().unwrap();
    let workspace_root = temp.path();

    // Create nested file
    let file_path = workspace_root.join("a/b/c/nested.txt");
    std::fs::create_dir_all(file_path.parent().unwrap()).unwrap();
    std::fs::write(&file_path, b"nested content").unwrap();
    let original_meta = std::fs::metadata(&file_path).unwrap();

    // Create transaction and record deletion
    let mut transaction = RestoreTransaction::new();
    transaction.record_deleted(
        "a/b/c/nested.txt".to_string(),
        Some(b"nested content".to_vec()),
        Some(original_meta),
    );

    // Simulate deletion
    std::fs::remove_file(&file_path).unwrap();
    assert!(!file_path.exists());

    // Rollback
    transaction.rollback(workspace_root).unwrap();

    // File should be restored including parent directories
    assert!(file_path.exists());
    assert_eq!(std::fs::read(&file_path).unwrap(), b"nested content");
}

#[test]
fn test_execute_restore_transactional_rollback_on_failure() {
    use crate::planner::{RestoreMode, RestoreOperation, RestorePlan};
    use ai_history_core::{CheckpointId, ContentHash, SessionId};

    let temp = tempfile::TempDir::new().unwrap();
    let workspace_root = temp.path();

    // Create original file with known content
    std::fs::write(workspace_root.join("file.txt"), b"original").unwrap();

    // Create a blob store that will fail on second file
    struct FailingBlobStore {
        call_count: std::sync::Mutex<u32>,
    }
    impl BlobStore for FailingBlobStore {
        fn read_blob(&self, _hash: &[u8]) -> CoreResult<Option<Vec<u8>>> {
            let mut count = self.call_count.lock().unwrap();
            *count += 1;
            // Fail on 3rd+ call: preflight calls read_blob once per operation (2 calls),
            // then execution calls again per operation. Fail on 4th call (second operation execution).
            if *count > 3 {
                return Err(ai_history_core::CoreError::Storage(
                    "Blob not found".to_string(),
                ));
            }
            Ok(Some(b"new content".to_vec()))
        }
        fn has_blob(&self, _hash: &[u8]) -> bool {
            true
        }
        fn write_blob(&mut self, _hash: &[u8], _data: &[u8]) -> CoreResult<()> {
            Ok(())
        }
        fn delete_blob(&mut self, _hash: &[u8]) -> CoreResult<()> {
            Ok(())
        }
        fn list_blobs(&self, _session_id: SessionId) -> CoreResult<Vec<BlobInfo>> {
            Ok(vec![])
        }
    }

    let mut plan = RestorePlan::new(CheckpointId::new(), SessionId::new(), RestoreMode::Both);
    plan.add_operation(RestoreOperation::UpdateFile {
        path: "file.txt".to_string(),
        blob_hash: ContentHash::new(b"new content"),
    });
    // Second operation will fail
    plan.add_operation(RestoreOperation::UpdateFile {
        path: "another.txt".to_string(),
        blob_hash: ContentHash::new(b"another content"),
    });

    let store = FailingBlobStore {
        call_count: std::sync::Mutex::new(0),
    };
    let result = execute_restore_transactional(&plan, workspace_root, &store).unwrap();

    // Restore should fail
    assert!(!result.success);

    // Original file should be restored (rollback happened)
    let content = std::fs::read_to_string(workspace_root.join("file.txt")).unwrap();
    assert_eq!(content, "original");
}

#[test]
fn test_execute_restore_transactional_preserves_state_on_success() {
    use crate::planner::{RestoreMode, RestoreOperation, RestorePlan};
    use ai_history_core::{CheckpointId, ContentHash, SessionId};

    let temp = tempfile::TempDir::new().unwrap();
    let workspace_root = temp.path();

    // Create blob store with content
    struct TestBlobStore;
    impl BlobStore for TestBlobStore {
        fn read_blob(&self, hash: &[u8]) -> CoreResult<Option<Vec<u8>>> {
            // Return different content based on hash
            if hash == ContentHash::new(b"content1").as_bytes() {
                Ok(Some(b"content1".to_vec()))
            } else {
                Ok(Some(b"content2".to_vec()))
            }
        }
        fn has_blob(&self, _hash: &[u8]) -> bool {
            true
        }
        fn write_blob(&mut self, _hash: &[u8], _data: &[u8]) -> CoreResult<()> {
            Ok(())
        }
        fn delete_blob(&mut self, _hash: &[u8]) -> CoreResult<()> {
            Ok(())
        }
        fn list_blobs(&self, _session_id: SessionId) -> CoreResult<Vec<BlobInfo>> {
            Ok(vec![])
        }
    }

    let mut plan = RestorePlan::new(CheckpointId::new(), SessionId::new(), RestoreMode::Both);
    plan.add_operation(RestoreOperation::CreateFile {
        path: "new1.txt".to_string(),
        blob_hash: ContentHash::new(b"content1"), // hash1
    });
    plan.add_operation(RestoreOperation::CreateFile {
        path: "new2.txt".to_string(),
        blob_hash: ContentHash::new(b"content2"), // hash2
    });
    // Safety checkpoint required for destructive restore
    plan = plan.with_safety_checkpoint(CheckpointId::new());

    let result = execute_restore_transactional(&plan, workspace_root, &TestBlobStore).unwrap();

    assert!(result.success);
    assert_eq!(result.files_restored, 2);
    assert!(workspace_root.join("new1.txt").exists());
    assert!(workspace_root.join("new2.txt").exists());
    assert_eq!(
        std::fs::read(workspace_root.join("new1.txt")).unwrap(),
        b"content1"
    );
    assert_eq!(
        std::fs::read(workspace_root.join("new2.txt")).unwrap(),
        b"content2"
    );
}

#[test]
fn test_verify_restore_missing_file() {
    use crate::planner::{RestoreMode, RestoreOperation, RestorePlan};
    use ai_history_core::{CheckpointId, ContentHash, SessionId};

    let temp = tempfile::TempDir::new().unwrap();
    let workspace_root = temp.path();

    // Create one file correctly
    let content = b"expected content";
    std::fs::write(workspace_root.join("file.txt"), content).unwrap();

    // Plan expects two files, but second is missing
    let hash = ContentHash::new(content);
    let mut plan = RestorePlan::new(CheckpointId::new(), SessionId::new(), RestoreMode::Both);
    plan.add_operation(RestoreOperation::CreateFile {
        path: "file.txt".to_string(),
        blob_hash: hash,
    });
    plan.add_operation(RestoreOperation::CreateFile {
        path: "missing_file.txt".to_string(),
        blob_hash: hash,
    });

    let result = verify_restore(&plan, workspace_root);
    assert!(result.is_ok());
    assert!(!result.unwrap().0, "Should fail when file is missing");
}

#[test]
fn test_verify_restore_corrupt_truncated_file() {
    use crate::planner::{RestoreMode, RestoreOperation, RestorePlan};
    use ai_history_core::{CheckpointId, ContentHash, SessionId};

    let temp = tempfile::TempDir::new().unwrap();
    let workspace_root = temp.path();

    // Create a file with truncated content (corruption)
    let full_content = b"expected content very long and detailed";
    std::fs::write(workspace_root.join("file.txt"), &full_content[..10]).unwrap();

    let hash = ContentHash::new(full_content);
    let mut plan = RestorePlan::new(CheckpointId::new(), SessionId::new(), RestoreMode::Both);
    plan.add_operation(RestoreOperation::CreateFile {
        path: "file.txt".to_string(),
        blob_hash: hash,
    });

    let result = verify_restore(&plan, workspace_root);
    assert!(result.is_ok());
    assert!(!result.unwrap().0, "Should fail on content hash mismatch");
}

#[test]
fn test_verify_restore_creates_parent_directories() {
    use crate::planner::{RestoreMode, RestoreOperation, RestorePlan};
    use ai_history_core::{CheckpointId, ContentHash, SessionId};

    let temp = tempfile::TempDir::new().unwrap();
    let workspace_root = temp.path();

    struct TestBlobStore;
    impl BlobStore for TestBlobStore {
        fn read_blob(&self, _hash: &[u8]) -> CoreResult<Option<Vec<u8>>> {
            Ok(Some(b"content".to_vec()))
        }
        fn has_blob(&self, _hash: &[u8]) -> bool {
            true
        }
        fn write_blob(&mut self, _hash: &[u8], _data: &[u8]) -> CoreResult<()> {
            Ok(())
        }
        fn delete_blob(&mut self, _hash: &[u8]) -> CoreResult<()> {
            Ok(())
        }
        fn list_blobs(&self, _session_id: SessionId) -> CoreResult<Vec<BlobInfo>> {
            Ok(vec![])
        }
    }

    let hash = ContentHash::new(b"content");
    let mut plan = RestorePlan::new(CheckpointId::new(), SessionId::new(), RestoreMode::Both);
    plan.add_operation(RestoreOperation::CreateFile {
        path: "a/b/c/deep/file.txt".to_string(),
        blob_hash: hash,
    });
    // Safety checkpoint required for destructive restore
    plan = plan.with_safety_checkpoint(CheckpointId::new());

    let result = execute_restore_transactional(&plan, workspace_root, &TestBlobStore);
    assert!(result.is_ok());
    assert!(result.unwrap().success);
    assert!(workspace_root.join("a/b/c/deep/file.txt").exists());
}

#[test]
fn test_execute_restore_transactional_fails_without_safety_checkpoint() {
    use crate::planner::{RestoreMode, RestoreOperation};
    use ai_history_core::{CheckpointId, ContentHash, SessionId};

    let temp = tempfile::TempDir::new().unwrap();
    let workspace_root = temp.path();

    struct TestBlobStore;
    impl BlobStore for TestBlobStore {
        fn read_blob(&self, _hash: &[u8]) -> CoreResult<Option<Vec<u8>>> {
            Ok(Some(b"content".to_vec()))
        }
        fn has_blob(&self, _hash: &[u8]) -> bool {
            true
        }
        fn write_blob(&mut self, _hash: &[u8], _data: &[u8]) -> CoreResult<()> {
            Ok(())
        }
        fn delete_blob(&mut self, _hash: &[u8]) -> CoreResult<()> {
            Ok(())
        }
        fn list_blobs(&self, _session_id: SessionId) -> CoreResult<Vec<BlobInfo>> {
            Ok(vec![])
        }
    }

    // WorkspaceOnly mode is destructive - requires safety checkpoint
    let mut plan = RestorePlan::new(
        CheckpointId::new(),
        SessionId::new(),
        RestoreMode::WorkspaceOnly,
    );
    // No safety checkpoint set - should fail
    plan.add_operation(RestoreOperation::CreateFile {
        path: "new_file.txt".to_string(),
        blob_hash: ContentHash::new(b"content"),
    });

    let result = execute_restore_transactional(&plan, workspace_root, &TestBlobStore).unwrap();

    // Should fail because destructive workspace restore has no safety checkpoint
    assert!(!result.success);
    assert!(result
        .errors
        .iter()
        .any(|e| e.contains("Safety checkpoint")));
}
