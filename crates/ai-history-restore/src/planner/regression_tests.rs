use super::*;
use crate::conflict::has_unresolved_conflicts;
use crate::executor::{execute_restore_transactional, verify_restore};
use ai_history_snapshot::manifest::{FileEntry, FileOwnership};
use ai_history_store::{BlobStore, SqliteStore};

fn manifest(files: &[(&str, &[u8], Option<FileOwnership>)]) -> Manifest {
    let mut manifest = Manifest::new(ai_history_core::ManifestId::new());
    for (path, bytes, ownership) in files {
        manifest.add_entry(FileEntry {
            path: (*path).into(),
            blob_hash: ContentHash::new(bytes),
            size: bytes.len() as u64,
            mode: 0o644,
            mime_type: None,
            executable: false,
            symlink_target: None,
            modified: None,
            ownership: *ownership,
        });
    }
    manifest.finalize();
    manifest
}

#[test]
fn prompt_and_cancel_conflicts_preserve_workspace_bytes() {
    let temporary = tempfile::tempdir().unwrap();
    std::fs::write(temporary.path().join("dirty.txt"), b"user bytes").unwrap();
    let current = manifest(&[("dirty.txt", b"user bytes", Some(FileOwnership::UserOwned))]);
    let target = manifest(&[("dirty.txt", b"checkpoint bytes", None)]);
    let mut store = SqliteStore::in_memory().unwrap();
    store
        .write_blob(
            ContentHash::new(b"checkpoint bytes").as_bytes(),
            b"checkpoint bytes",
        )
        .unwrap();
    for policy in [ConflictPolicy::Prompt, ConflictPolicy::Cancel] {
        let plan = build_restore_plan(&current, &target, None, policy, RestoreMode::Both)
            .with_safety_checkpoint(CheckpointId::new());
        assert!(has_unresolved_conflicts(&plan.conflicts));
        let result = execute_restore_transactional(&plan, temporary.path(), &store).unwrap();
        assert!(!result.success, "unresolved {:?} executed", policy);
        assert_eq!(
            std::fs::read(temporary.path().join("dirty.txt")).unwrap(),
            b"user bytes"
        );
    }
}

#[test]
fn automatic_policy_restores_checkpoint_and_preserves_owned_changes() {
    let temporary = tempfile::tempdir().unwrap();
    let current = manifest(&[
        ("user.txt", b"user bytes", Some(FileOwnership::UserOwned)),
        ("ai.txt", b"ai bytes", Some(FileOwnership::AiOwned)),
        (
            "external.txt",
            b"external bytes",
            Some(FileOwnership::External),
        ),
        (
            "new-user.txt",
            b"new user bytes",
            Some(FileOwnership::UserOwned),
        ),
    ]);
    for (path, bytes) in [
        ("user.txt", b"user bytes".as_slice()),
        ("ai.txt", b"ai bytes"),
        ("external.txt", b"external bytes"),
        ("new-user.txt", b"new user bytes"),
    ] {
        std::fs::write(temporary.path().join(path), bytes).unwrap();
    }
    let target = manifest(&[
        ("user.txt", b"old user", None),
        ("ai.txt", b"old ai", None),
        ("external.txt", b"old external", None),
        ("deleted.txt", b"restore deleted", None),
    ]);
    let mut store = SqliteStore::in_memory().unwrap();
    for bytes in [
        b"old user".as_slice(),
        b"old ai",
        b"old external",
        b"restore deleted",
    ] {
        store
            .write_blob(ContentHash::new(bytes).as_bytes(), bytes)
            .unwrap();
    }
    for mode in [RestoreMode::WorkspaceOnly, RestoreMode::Both] {
        let plan = build_restore_plan(&current, &target, None, ConflictPolicy::Automatic, mode)
            .with_safety_checkpoint(CheckpointId::new());
        assert!(!has_unresolved_conflicts(&plan.conflicts));
        assert!(plan.is_safe());
        assert!(plan
            .operations
            .iter()
            .any(|op| matches!(op, RestoreOperation::NoOp { path } if path=="new-user.txt")));
        let result = execute_restore_transactional(&plan, temporary.path(), &store).unwrap();
        assert!(result.success, "{:?}", result.errors);
        for (path, bytes) in [
            ("user.txt", b"user bytes".as_slice()),
            ("ai.txt", b"ai bytes"),
            ("external.txt", b"old external"),
            ("new-user.txt", b"new user bytes"),
            ("deleted.txt", b"restore deleted"),
        ] {
            assert_eq!(std::fs::read(temporary.path().join(path)).unwrap(), bytes);
        }
        let verified = verify_restore(&plan, temporary.path()).unwrap();
        assert!(verified.0, "{:?}", verified.1);
    }
}

#[test]
fn conversation_plans_do_not_include_workspace_mutations_or_conflicts() {
    let current = manifest(&[("dirty.txt", b"dirty", Some(FileOwnership::UserOwned))]);
    let target = manifest(&[("target.txt", b"target", None)]);
    for mode in [RestoreMode::ConversationOnly, RestoreMode::Fork] {
        let plan = build_restore_plan(&current, &target, None, ConflictPolicy::Prompt, mode);
        assert!(plan.operations.is_empty());
        assert!(plan.conflicts.is_empty());
    }
}

#[test]
#[allow(deprecated)]
fn legacy_plan_constructor_preserves_requested_identity_and_mode() {
    let checkpoint = CheckpointId::new();
    let session = SessionId::new();
    let plan = create_restore_plan(checkpoint, session, RestoreMode::ConversationOnly).unwrap();
    assert_eq!(plan.checkpoint_id, checkpoint);
    assert_eq!(plan.session_id, session);
    assert_eq!(plan.mode, RestoreMode::ConversationOnly);
}
