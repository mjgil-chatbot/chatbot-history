/// Test: transactional restore fully succeeds with all-or-nothing guarantee
#[test]
fn test_execute_restore_all_or_nothing_create_update_delete_mix() {
    use crate::planner::{RestoreMode, RestoreOperation, RestorePlan};
    use ai_history_core::{CheckpointId, ContentHash, SessionId};

    let temp = tempfile::TempDir::new().unwrap();
    let workspace_root = temp.path();

    // Setup: create files with known content
    std::fs::write(workspace_root.join("existing.txt"), b"existing").unwrap();
    std::fs::write(workspace_root.join("to_delete.txt"), b"delete me").unwrap();

    struct TestBlobStore;
    impl BlobStore for TestBlobStore {
        fn read_blob(&self, _hash: &[u8]) -> CoreResult<Option<Vec<u8>>> {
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
    // Create new file
    plan.add_operation(RestoreOperation::CreateFile {
        path: "new_file.txt".to_string(),
        blob_hash: ContentHash::new(b"new content"),
    });
    // Update existing file
    plan.add_operation(RestoreOperation::UpdateFile {
        path: "existing.txt".to_string(),
        blob_hash: ContentHash::new(b"new content"),
    });
    // Delete a file
    plan.add_operation(RestoreOperation::DeleteFile {
        path: "to_delete.txt".to_string(),
    });
    // Create a directory
    plan.add_operation(RestoreOperation::CreateDir {
        path: "new_dir".to_string(),
    });
    let safety_cp = CheckpointId::new();
    plan = plan.with_safety_checkpoint(safety_cp);

    let result = execute_restore_transactional(&plan, workspace_root, &TestBlobStore).unwrap();

    assert!(result.success);
    assert_eq!(result.files_restored, 4);
    // Verify all changes applied
    assert!(workspace_root.join("new_file.txt").exists());
    assert_eq!(
        std::fs::read(workspace_root.join("existing.txt")).unwrap(),
        b"new content"
    );
    assert!(!workspace_root.join("to_delete.txt").exists());
    assert!(workspace_root.join("new_dir").is_dir());
}

/// Test: verify_restore_simple wrapper returns bool correctly
#[test]
fn test_verify_restore_simple_returns_bool() {
    use crate::planner::{RestoreMode, RestoreOperation, RestorePlan};
    use ai_history_core::{CheckpointId, ContentHash, SessionId};

    let temp = tempfile::TempDir::new().unwrap();
    let workspace_root = temp.path();

    // Create file matching expectation
    std::fs::write(workspace_root.join("good.txt"), b"correct").unwrap();
    let hash = ContentHash::new(b"correct");
    let mut plan = RestorePlan::new(CheckpointId::new(), SessionId::new(), RestoreMode::Both);
    plan.add_operation(RestoreOperation::CreateFile {
        path: "good.txt".to_string(),
        blob_hash: hash,
    });

    let result = verify_restore_simple(&plan, workspace_root).unwrap();
    assert!(result);

    // Mismatched file
    std::fs::write(workspace_root.join("bad.txt"), b"wrong").unwrap();
    let hash2 = ContentHash::new(b"expected");
    let mut plan2 = RestorePlan::new(CheckpointId::new(), SessionId::new(), RestoreMode::Both);
    plan2.add_operation(RestoreOperation::CreateFile {
        path: "bad.txt".to_string(),
        blob_hash: hash2,
    });

    let result2 = verify_restore_simple(&plan2, workspace_root).unwrap();
    assert!(!result2);
}
