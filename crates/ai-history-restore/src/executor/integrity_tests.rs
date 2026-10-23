use super::*;
use crate::planner::RestoreMode;
use ai_history_core::{BranchId, ManifestId};
use ai_history_snapshot::manifest::{FileEntry, Manifest};
use ai_history_store::{BranchInfo, CheckpointInfo, ManifestInfo, SqliteStore};

#[test]
fn corrupt_blob_bytes_fail_before_overwriting_existing_workspace_bytes() {
    let mut store = SqliteStore::in_memory().unwrap();
    let expected = ContentHash::new(b"expected");
    store.write_blob(expected.as_bytes(), b"corrupt").unwrap();
    let temporary = tempfile::tempdir().unwrap();
    fs::write(temporary.path().join("file.txt"), b"keep").unwrap();
    let operation = RestoreOperation::UpdateFile {
        path: "file.txt".into(),
        blob_hash: expected,
    };
    let mut plan = RestorePlan::new(CheckpointId::new(), SessionId::new(), RestoreMode::Both)
        .with_safety_checkpoint(CheckpointId::new());
    plan.add_operation(operation.clone());
    let result = execute_restore_transactional(&plan, temporary.path(), &store).unwrap();
    assert!(!result.success);
    assert_eq!(
        fs::read(temporary.path().join("file.txt")).unwrap(),
        b"keep"
    );
    assert!(execute_operation(&operation, temporary.path(), &store).is_err());
}

#[test]
fn verification_rejects_traversal_without_accepting_outside_content() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().join("workspace");
    fs::create_dir(&root).unwrap();
    fs::write(temporary.path().join("outside.txt"), b"outside").unwrap();
    let mut plan = RestorePlan::new(CheckpointId::new(), SessionId::new(), RestoreMode::Both);
    plan.add_operation(RestoreOperation::CreateFile {
        path: "../outside.txt".into(),
        blob_hash: ContentHash::new(b"outside"),
    });
    assert!(verify_restore(&plan, &root).is_err());
}

#[cfg(unix)]
#[test]
fn verification_does_not_follow_outside_directory_links() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().join("workspace");
    let outside = temporary.path().join("outside");
    fs::create_dir(&root).unwrap();
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("private.txt"), b"keep").unwrap();
    std::os::unix::fs::symlink(&outside, root.join("link")).unwrap();
    let plan = RestorePlan::new(CheckpointId::new(), SessionId::new(), RestoreMode::Both);
    let result = verify_restore(&plan, &root).unwrap();
    assert!(!result.0);
    assert!(result
        .1
        .iter()
        .any(|e| matches!(e, RestoreVerificationError::UnexpectedFile { path } if path=="link")));
    assert!(!result.1.iter().any(|e| matches!(e, RestoreVerificationError::UnexpectedFile { path } if path.contains("private.txt"))));
}

#[cfg(unix)]
#[test]
fn unreadable_directory_is_an_io_failure_instead_of_a_clean_verification() {
    use std::os::unix::fs::PermissionsExt;
    let temporary = tempfile::tempdir().unwrap();
    let denied = temporary.path().join("denied");
    fs::create_dir(&denied).unwrap();
    fs::write(denied.join("file"), b"bytes").unwrap();
    fs::set_permissions(&denied, fs::Permissions::from_mode(0)).unwrap();
    let fixture_denied = fs::read_dir(&denied).is_err();
    let plan = RestorePlan::new(CheckpointId::new(), SessionId::new(), RestoreMode::Both);
    let result = verify_restore(&plan, temporary.path()).unwrap();
    fs::set_permissions(&denied, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(
        fixture_denied,
        "fixture requires the configured unprivileged MCP builder"
    );
    assert!(!result.0);
    assert!(result
        .1
        .iter()
        .any(|e| matches!(e, RestoreVerificationError::IoError { path, .. } if path=="denied")));
}

fn safety_store() -> (SqliteStore, SessionId, CheckpointId, ManifestId) {
    let mut store = SqliteStore::in_memory().unwrap();
    let session = SessionId::new();
    let branch = BranchId::new();
    let checkpoint = CheckpointId::new();
    let manifest = ManifestId::new();
    store.create_session(session, "/workspace").unwrap();
    store
        .create_branch(&BranchInfo {
            id: branch,
            session_id: session,
            name: "main".into(),
            parent_branch_id: None,
            created_from_turn_id: None,
            head_turn_id: None,
            ancestry: vec![],
            protected: false,
            archived: false,
            abandoned_future: false,
            created_at: "2026-10-25T00:00:00Z".into(),
        })
        .unwrap();
    store
        .create_checkpoint(&CheckpointInfo {
            id: checkpoint,
            session_id: session,
            branch_id: branch,
            turn_id: None,
            manifest_id: manifest,
            reason: "safety".into(),
            created_at: "2026-10-25T00:00:00Z".into(),
        })
        .unwrap();
    store
        .write_blob(ContentHash::new(b"safe bytes").as_bytes(), b"safe bytes")
        .unwrap();
    (store, session, checkpoint, manifest)
}
fn save_manifest(
    store: &SqliteStore,
    session: SessionId,
    checkpoint: CheckpointId,
    manifest: ManifestId,
    data_id: ManifestId,
) {
    let mut data = Manifest::new(data_id);
    data.add_entry(FileEntry {
        path: "file.txt".into(),
        blob_hash: ContentHash::new(b"safe bytes"),
        size: 10,
        mode: 0o644,
        mime_type: None,
        executable: false,
        symlink_target: None,
        modified: None,
        ownership: None,
    });
    data.finalize();
    store
        .create_manifest(&ManifestInfo {
            id: manifest,
            session_id: session,
            checkpoint_id: checkpoint,
            manifest_data: serde_json::to_string(&data).unwrap(),
            created_at: "2026-10-25T00:00:00Z".into(),
        })
        .unwrap();
}

#[test]
fn safety_rollback_checks_missing_corrupt_and_cross_session_metadata_then_restores_bytes() {
    let (store, session, checkpoint, manifest) = safety_store();
    let temporary = tempfile::tempdir().unwrap();
    fs::write(temporary.path().join("file.txt"), b"dirty").unwrap();
    fs::write(temporary.path().join("extra.txt"), b"remove this").unwrap();
    assert!(rollback_restore(
        session,
        CheckpointId::new(),
        temporary.path(),
        &store,
        &store
    )
    .is_err());
    assert!(rollback_restore(session, checkpoint, temporary.path(), &store, &store).is_err());
    save_manifest(&store, session, checkpoint, manifest, ManifestId::new());
    assert!(rollback_restore(session, checkpoint, temporary.path(), &store, &store).is_err());
    assert_eq!(
        fs::read(temporary.path().join("file.txt")).unwrap(),
        b"dirty"
    );
    ai_history_core::gc::GcStore::delete_manifest(&store, &manifest).unwrap();
    store
        .create_manifest(&ManifestInfo {
            id: manifest,
            session_id: session,
            checkpoint_id: checkpoint,
            manifest_data: "{".into(),
            created_at: "2026-10-25T00:00:00Z".into(),
        })
        .unwrap();
    assert!(matches!(
        rollback_restore(session, checkpoint, temporary.path(), &store, &store),
        Err(ai_history_core::CoreError::Serialization(_))
    ));
    ai_history_core::gc::GcStore::delete_manifest(&store, &manifest).unwrap();
    save_manifest(&store, session, checkpoint, manifest, manifest);
    assert!(rollback_restore(
        SessionId::new(),
        checkpoint,
        temporary.path(),
        &store,
        &store
    )
    .is_err());
    assert_eq!(
        fs::read(temporary.path().join("file.txt")).unwrap(),
        b"dirty"
    );
    rollback_restore(session, checkpoint, temporary.path(), &store, &store).unwrap();
    assert_eq!(
        fs::read(temporary.path().join("file.txt")).unwrap(),
        b"safe bytes"
    );
    assert!(!temporary.path().join("extra.txt").exists());
}
