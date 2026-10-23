#[test]
fn test_execute_restore_transactional_fails_without_safety_checkpoint_both_mode() {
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

    // Both mode is destructive - requires safety checkpoint
    let mut plan = RestorePlan::new(CheckpointId::new(), SessionId::new(), RestoreMode::Both);
    // No safety checkpoint set - should fail
    plan.add_operation(RestoreOperation::CreateFile {
        path: "new_file.txt".to_string(),
        blob_hash: ContentHash::new(b"content"),
    });

    let result = execute_restore_transactional(&plan, workspace_root, &TestBlobStore).unwrap();

    // Should fail because destructive restore has no safety checkpoint
    assert!(!result.success);
    assert!(result
        .errors
        .iter()
        .any(|e| e.contains("Safety checkpoint")));
}

#[test]
fn test_execute_restore_transactional_succeeds_with_safety_checkpoint() {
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

    // Both mode with safety checkpoint should succeed
    let mut plan = RestorePlan::new(CheckpointId::new(), SessionId::new(), RestoreMode::Both);
    plan.add_operation(RestoreOperation::CreateFile {
        path: "new_file.txt".to_string(),
        blob_hash: ContentHash::new(b"content"),
    });
    // Safety checkpoint set - should allow execution
    let safety_cp = CheckpointId::new();
    plan = plan.with_safety_checkpoint(safety_cp);

    let result = execute_restore_transactional(&plan, workspace_root, &TestBlobStore).unwrap();

    // Should succeed because safety checkpoint is provided
    assert!(result.success);
    assert!(workspace_root.join("new_file.txt").exists());
}

#[test]
fn test_execute_restore_conversation_only_no_safety_checkpoint() {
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

    // ConversationOnly is NOT destructive - should work without safety checkpoint
    let mut plan = RestorePlan::new(
        CheckpointId::new(),
        SessionId::new(),
        RestoreMode::ConversationOnly,
    );
    plan.add_operation(RestoreOperation::CreateFile {
        path: "new_file.txt".to_string(),
        blob_hash: ContentHash::new(b"content"),
    });
    // No safety checkpoint - should still work because conversation-only is not destructive

    let result = execute_restore_transactional(&plan, workspace_root, &TestBlobStore).unwrap();

    // Should succeed - conversation-only restore doesn't require safety checkpoint
    assert!(result.success);
}

// =====================================================================
// Task 61 & 62: Failure-injection, corrupt content, missing blobs,
// partial failure, and post-restore verification tests
// =====================================================================

/// Test: corrupt content is detected by verify_restore after restore completes
#[test]
fn test_verify_restore_detects_corrupt_file_content() {
    use crate::planner::{RestoreMode, RestoreOperation, RestorePlan};
    use ai_history_core::{CheckpointId, ContentHash, SessionId};

    let temp = tempfile::TempDir::new().unwrap();
    let workspace_root = temp.path();

    // Create a file with CORRUPT content (different from expected)
    let wrong_content = b"this is not the right content";
    std::fs::write(workspace_root.join("file.txt"), wrong_content).unwrap();

    let hash = ContentHash::new(b"expected correct content");
    let mut plan = RestorePlan::new(CheckpointId::new(), SessionId::new(), RestoreMode::Both);
    plan.add_operation(RestoreOperation::CreateFile {
        path: "file.txt".to_string(),
        blob_hash: hash,
    });

    let (success, errors) = verify_restore(&plan, workspace_root).unwrap();

    // Verification should FAIL because content doesn't match
    assert!(!success);
    assert!(!errors.is_empty());
    // Should report content mismatch
    let mismatch = errors
        .iter()
        .find(|e| matches!(e, RestoreVerificationError::ContentMismatch { .. }));
    assert!(
        mismatch.is_some(),
        "Expected ContentMismatch error, got: {:?}",
        errors
    );
}

/// Test: missing file is detected by verify_restore
#[test]
fn test_verify_restore_detects_missing_file() {
    use crate::planner::{RestoreMode, RestoreOperation, RestorePlan};
    use ai_history_core::{CheckpointId, ContentHash, SessionId};

    let temp = tempfile::TempDir::new().unwrap();
    let workspace_root = temp.path();

    // Don't create any file - plan expects it
    let hash = ContentHash::new(b"some content");
    let mut plan = RestorePlan::new(CheckpointId::new(), SessionId::new(), RestoreMode::Both);
    plan.add_operation(RestoreOperation::CreateFile {
        path: "missing.txt".to_string(),
        blob_hash: hash,
    });

    let (success, errors) = verify_restore(&plan, workspace_root).unwrap();

    // Verification should FAIL - file is missing
    assert!(!success);
    let missing = errors
        .iter()
        .find(|e| matches!(e, RestoreVerificationError::MissingFile { .. }));
    assert!(
        missing.is_some(),
        "Expected MissingFile error, got: {:?}",
        errors
    );
}

/// Test: unexpected file in workspace is detected by verify_restore
#[test]
fn test_verify_restore_detects_unexpected_file() {
    use crate::planner::{RestoreMode, RestoreOperation, RestorePlan};
    use ai_history_core::{CheckpointId, SessionId};

    let temp = tempfile::TempDir::new().unwrap();
    let workspace_root = temp.path();

    // Create a file that is NOT part of the plan
    std::fs::write(workspace_root.join("extra_file.txt"), b"should not be here").unwrap();

    // Plan has only a NoOp - no expected files
    let mut plan = RestorePlan::new(CheckpointId::new(), SessionId::new(), RestoreMode::Both);
    plan.add_operation(RestoreOperation::NoOp {
        path: "noop.txt".to_string(),
    });

    let (success, errors) = verify_restore(&plan, workspace_root).unwrap();

    // Verification should FAIL - unexpected file exists
    assert!(!success);
    let unexpected = errors
        .iter()
        .find(|e| matches!(e, RestoreVerificationError::UnexpectedFile { .. }));
    assert!(
        unexpected.is_some(),
        "Expected UnexpectedFile error, got: {:?}",
        errors
    );
}

/// Test: missing blob causes restore to fail and rollback workspace
#[test]
fn test_execute_restore_transactional_fails_and_rolls_back_when_blob_missing() {
    use crate::planner::{RestoreMode, RestoreOperation, RestorePlan};
    use ai_history_core::{CheckpointId, ContentHash, SessionId};

    let temp = tempfile::TempDir::new().unwrap();
    let workspace_root = temp.path();

    // Create original file with known content
    std::fs::write(workspace_root.join("original.txt"), b"original content").unwrap();

    // Blob store that fails with error on read (simulates missing blob)
    struct MissingBlobStore;
    impl BlobStore for MissingBlobStore {
        fn read_blob(&self, _hash: &[u8]) -> CoreResult<Option<Vec<u8>>> {
            Err(ai_history_core::CoreError::Storage(
                "Blob not found".to_string(),
            ))
        }
        fn has_blob(&self, _hash: &[u8]) -> bool {
            false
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
        path: "original.txt".to_string(),
        blob_hash: ContentHash::new(b"new content"),
    });
    let safety_cp = CheckpointId::new();
    plan = plan.with_safety_checkpoint(safety_cp);

    let result = execute_restore_transactional(&plan, workspace_root, &MissingBlobStore).unwrap();

    // Restore should fail
    assert!(!result.success, "Expected restore to fail but got success");
    // Original file should be restored (rollback happened)
    assert_eq!(
        std::fs::read(workspace_root.join("original.txt")).unwrap(),
        b"original content"
    );
}

/// Test: partial failure - second file fails, first is rolled back
#[test]
fn test_execute_restore_transactional_partial_failure_rolls_back_all() {
    use crate::planner::{RestoreMode, RestoreOperation, RestorePlan};
    use ai_history_core::{CheckpointId, ContentHash, SessionId};

    let temp = tempfile::TempDir::new().unwrap();
    let workspace_root = temp.path();

    // Create two original files
    std::fs::write(workspace_root.join("file1.txt"), b"original1").unwrap();
    std::fs::write(workspace_root.join("file2.txt"), b"original2").unwrap();

    // Blob store that fails on second blob
    struct PartialFailBlobStore {
        call_count: std::sync::Mutex<u32>,
    }
    impl BlobStore for PartialFailBlobStore {
        fn read_blob(&self, hash: &[u8]) -> CoreResult<Option<Vec<u8>>> {
            let mut count = self.call_count.lock().unwrap();
            *count += 1;
            // Return content for first blob, fail for second
            if *count <= 2 {
                // First two calls (preflight + execution for first file) return Some
                // But actually let's be more precise:
                // preflight calls once per CreateFile (2 calls), execution calls once per CreateFile (2 calls)
                // Total: 4 calls. Fail at call 3 (second preflight or second execution)
                Ok(Some(b"new content".to_vec()))
            } else {
                Err(ai_history_core::CoreError::Storage(
                    "Blob missing mid-operation".to_string(),
                ))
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
    plan.add_operation(RestoreOperation::UpdateFile {
        path: "file1.txt".to_string(),
        blob_hash: ContentHash::new(b"content1"),
    });
    plan.add_operation(RestoreOperation::UpdateFile {
        path: "file2.txt".to_string(),
        blob_hash: ContentHash::new(b"content2"),
    });
    let safety_cp = CheckpointId::new();
    plan = plan.with_safety_checkpoint(safety_cp);

    let result = execute_restore_transactional(
        &plan,
        workspace_root,
        &PartialFailBlobStore {
            call_count: std::sync::Mutex::new(0),
        },
    )
    .unwrap();

    // Restore should fail
    assert!(!result.success);
    // Both files should be rolled back to original content
    assert_eq!(
        std::fs::read(workspace_root.join("file1.txt")).unwrap(),
        b"original1"
    );
    assert_eq!(
        std::fs::read(workspace_root.join("file2.txt")).unwrap(),
        b"original2"
    );
}

/// Test: verify_restore returns specific error types for different failure modes
#[test]
fn test_verify_restore_error_type_classification() {
    use crate::planner::{RestoreMode, RestoreOperation, RestorePlan};
    use ai_history_core::{CheckpointId, ContentHash, SessionId};

    let temp = tempfile::TempDir::new().unwrap();
    let workspace_root = temp.path();

    // Test 1: CreateFile plan but file doesn't exist -> MissingFile
    {
        let hash = ContentHash::new(b"content");
        let mut plan = RestorePlan::new(CheckpointId::new(), SessionId::new(), RestoreMode::Both);
        plan.add_operation(RestoreOperation::CreateFile {
            path: "missing.txt".to_string(),
            blob_hash: hash,
        });
        let (_, errors) = verify_restore(&plan, workspace_root).unwrap();
        assert!(errors
            .iter()
            .any(|e| matches!(e, RestoreVerificationError::MissingFile { .. })));
    }

    // Test 2: File with wrong content -> ContentMismatch
    {
        std::fs::write(workspace_root.join("wrong.txt"), b"wrong").unwrap();
        let hash = ContentHash::new(b"expected");
        let mut plan = RestorePlan::new(CheckpointId::new(), SessionId::new(), RestoreMode::Both);
        plan.add_operation(RestoreOperation::CreateFile {
            path: "wrong.txt".to_string(),
            blob_hash: hash,
        });
        let (_, errors) = verify_restore(&plan, workspace_root).unwrap();
        assert!(errors
            .iter()
            .any(|e| matches!(e, RestoreVerificationError::ContentMismatch { .. })));
    }

    // Test 3: DeleteFile plan but file still exists -> FileShouldNotExist
    {
        std::fs::write(workspace_root.join("should_delete.txt"), b"content").unwrap();
        let mut plan = RestorePlan::new(CheckpointId::new(), SessionId::new(), RestoreMode::Both);
        plan.add_operation(RestoreOperation::DeleteFile {
            path: "should_delete.txt".to_string(),
        });
        let (_, errors) = verify_restore(&plan, workspace_root).unwrap();
        assert!(errors
            .iter()
            .any(|e| matches!(e, RestoreVerificationError::FileShouldNotExist { .. })));
    }
}

/// Test: successful restore passes verification
#[test]
fn test_verify_restore_succeeds_after_successful_restore() {
    use crate::planner::{RestoreMode, RestoreOperation, RestorePlan};
    use ai_history_core::{CheckpointId, ContentHash, SessionId};

    let temp = tempfile::TempDir::new().unwrap();
    let workspace_root = temp.path();

    // Create a file manually with specific content, then verify it passes
    let content = b"this is the restored file content";
    let hash = ContentHash::new(content);
    std::fs::write(workspace_root.join("restored_file.txt"), content).unwrap();

    let mut plan = RestorePlan::new(CheckpointId::new(), SessionId::new(), RestoreMode::Both);
    plan.add_operation(RestoreOperation::CreateFile {
        path: "restored_file.txt".to_string(),
        blob_hash: hash,
    });

    // Verify should pass because file exists with correct content
    let (success, errors) = verify_restore(&plan, workspace_root).unwrap();
    assert!(
        success,
        "Restore verification should pass, errors: {:?}",
        errors
    );
    assert!(errors.is_empty());
}

/// Test: directory creation is verified correctly
#[test]
fn test_verify_restore_detects_missing_directory() {
    use crate::planner::{RestoreMode, RestoreOperation, RestorePlan};
    use ai_history_core::{CheckpointId, SessionId};

    let temp = tempfile::TempDir::new().unwrap();
    let workspace_root = temp.path();

    let mut plan = RestorePlan::new(CheckpointId::new(), SessionId::new(), RestoreMode::Both);
    plan.add_operation(RestoreOperation::CreateDir {
        path: "missing_dir".to_string(),
    });

    let (success, errors) = verify_restore(&plan, workspace_root).unwrap();

    // Should fail because directory doesn't exist
    assert!(!success);
    assert!(errors
        .iter()
        .any(|e| matches!(e, RestoreVerificationError::MissingDirectory { .. })));
}

/// Test: directory creation verification passes when directory exists
#[test]
fn test_verify_restore_succeeds_for_directory_creation() {
    use crate::planner::{RestoreMode, RestoreOperation, RestorePlan};
    use ai_history_core::{CheckpointId, SessionId};

    let temp = tempfile::TempDir::new().unwrap();
    let workspace_root = temp.path();

    // Create the directory first
    std::fs::create_dir(workspace_root.join("existing_dir")).unwrap();

    let mut plan = RestorePlan::new(CheckpointId::new(), SessionId::new(), RestoreMode::Both);
    plan.add_operation(RestoreOperation::CreateDir {
        path: "existing_dir".to_string(),
    });

    let (success, errors) = verify_restore(&plan, workspace_root).unwrap();

    // Should pass
    assert!(
        success,
        "Directory verification should pass, errors: {:?}",
        errors
    );
}

/// Test: verify restore with multiple operation types succeeds
#[test]
fn test_verify_restore_mixed_operations_all_succeed() {
    use crate::planner::{RestoreMode, RestoreOperation, RestorePlan};
    use ai_history_core::{CheckpointId, ContentHash, SessionId};

    let temp = tempfile::TempDir::new().unwrap();
    let workspace_root = temp.path();

    // Create a file that matches expected content
    std::fs::write(workspace_root.join("updated.txt"), b"correct content").unwrap();
    // Delete a file that should be deleted (doesn't exist, which is correct)
    // Create a directory
    std::fs::create_dir(workspace_root.join("new_dir")).unwrap();

    let mut plan = RestorePlan::new(CheckpointId::new(), SessionId::new(), RestoreMode::Both);
    plan.add_operation(RestoreOperation::UpdateFile {
        path: "updated.txt".to_string(),
        blob_hash: ContentHash::new(b"correct content"),
    });
    plan.add_operation(RestoreOperation::DeleteFile {
        path: "deleted.txt".to_string(),
    });
    plan.add_operation(RestoreOperation::CreateDir {
        path: "new_dir".to_string(),
    });

    let (success, errors) = verify_restore(&plan, workspace_root).unwrap();

    assert!(
        success,
        "Mixed operations should verify successfully, errors: {:?}",
        errors
    );
}

/// Test: execute_restore_transactional with preflight failure - no files modified
#[test]
fn test_execute_restore_transactional_preflight_failure_no_modifications() {
    use crate::planner::{RestoreMode, RestoreOperation, RestorePlan};
    use ai_history_core::{CheckpointId, ContentHash, SessionId};

    let temp = tempfile::TempDir::new().unwrap();
    let workspace_root = temp.path();

    // Create original file
    std::fs::write(workspace_root.join("file.txt"), b"original").unwrap();

    // Blob store that fails with error on read (blob not found)
    struct PreflightFailBlobStore;
    impl BlobStore for PreflightFailBlobStore {
        fn read_blob(&self, _hash: &[u8]) -> CoreResult<Option<Vec<u8>>> {
            Err(ai_history_core::CoreError::Storage(
                "Blob not found".to_string(),
            ))
        }
        fn has_blob(&self, _hash: &[u8]) -> bool {
            false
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
    let safety_cp = CheckpointId::new();
    plan = plan.with_safety_checkpoint(safety_cp);

    let result =
        execute_restore_transactional(&plan, workspace_root, &PreflightFailBlobStore).unwrap();

    // Should fail during preflight
    assert!(!result.success, "Expected restore to fail during preflight");
    // Original file should be unchanged (no rollback needed since nothing was modified)
    assert_eq!(
        std::fs::read(workspace_root.join("file.txt")).unwrap(),
        b"original"
    );
}
