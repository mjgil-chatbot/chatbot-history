use super::*;
use crate::planner::{RestoreMode, RestoreOperation, RestorePlan};
use ai_history_core::{CoreError, CoreResult};
use ai_history_store::{BlobInfo, SqliteStore};
use std::cell::Cell;

struct FailingReads {
    store: SqliteStore,
    calls: Cell<usize>,
    fail_on: Cell<usize>,
}
impl BlobStore for FailingReads {
    fn read_blob(&self, hash: &[u8]) -> CoreResult<Option<Vec<u8>>> {
        let call = self.calls.get() + 1;
        self.calls.set(call);
        if call == self.fail_on.get() {
            return Err(CoreError::Storage("injected late read failure".into()));
        }
        self.store.read_blob(hash)
    }
    fn has_blob(&self, hash: &[u8]) -> bool {
        self.store.has_blob(hash)
    }
    fn write_blob(&mut self, hash: &[u8], bytes: &[u8]) -> CoreResult<()> {
        self.store.write_blob(hash, bytes)
    }
    fn delete_blob(&mut self, hash: &[u8]) -> CoreResult<()> {
        self.store.delete_blob(hash)
    }
    fn list_blobs(&self, session: SessionId) -> CoreResult<Vec<BlobInfo>> {
        self.store.list_blobs(session)
    }
}
fn blobs() -> FailingReads {
    let mut store = SqliteStore::in_memory().unwrap();
    for bytes in [b"first".as_slice(), b"second".as_slice()] {
        store
            .write_blob(ContentHash::new(bytes).as_bytes(), bytes)
            .unwrap();
    }
    FailingReads {
        store,
        calls: Cell::new(0),
        fail_on: Cell::new(usize::MAX),
    }
}
fn plan() -> RestorePlan {
    RestorePlan::new(CheckpointId::new(), SessionId::new(), RestoreMode::Both)
        .with_safety_checkpoint(CheckpointId::new())
}
fn create(path: &str) -> RestoreOperation {
    RestoreOperation::CreateFile {
        path: path.into(),
        blob_hash: ContentHash::new(b"first"),
    }
}

#[test]
fn late_failure_removes_creations_restores_first_bytes_and_allows_retry() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path();
    fs::write(root.join("old.txt"), b"original").unwrap();
    fs::write(root.join("deleted.txt"), b"keep deleted bytes").unwrap();
    let mut plan = plan();
    plan.add_operation(RestoreOperation::UpdateFile {
        path: "old.txt".into(),
        blob_hash: ContentHash::new(b"first"),
    });
    plan.add_operation(create("new/nested.txt"));
    plan.add_operation(RestoreOperation::DeleteFile {
        path: "deleted.txt".into(),
    });
    plan.add_operation(RestoreOperation::CreateDir {
        path: "new-dir/nested".into(),
    });
    plan.add_operation(RestoreOperation::UpdateFile {
        path: "old.txt".into(),
        blob_hash: ContentHash::new(b"second"),
    });
    plan.add_operation(create("last.txt"));
    let store = blobs();
    store.fail_on.set(8); // Four preflight reads; fail on the fourth execution read.
    let failed = execute_restore_transactional(&plan, root, &store).unwrap();
    assert!(!failed.success);
    assert_eq!(store.calls.get(), 8);
    assert!(failed
        .errors
        .iter()
        .any(|e| e.contains("injected late read failure")));
    assert_eq!(fs::read(root.join("old.txt")).unwrap(), b"original");
    assert_eq!(
        fs::read(root.join("deleted.txt")).unwrap(),
        b"keep deleted bytes"
    );
    assert!(!root.join("new").exists());
    assert!(!root.join("new-dir").exists());
    assert!(!root.join("last.txt").exists());
    store.fail_on.set(usize::MAX);
    let retry = execute_restore_transactional(&plan, root, &store).unwrap();
    assert!(retry.success, "{:?}", retry.errors);
    assert_eq!(fs::read(root.join("old.txt")).unwrap(), b"second");
    assert_eq!(fs::read(root.join("new/nested.txt")).unwrap(), b"first");
    assert!(!root.join("deleted.txt").exists());
    assert!(root.join("new-dir/nested").is_dir());
}

#[test]
fn traversal_and_absolute_destinations_do_not_mutate_outside_bytes() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().join("workspace");
    fs::create_dir(&root).unwrap();
    let sentinel = temporary.path().join("outside.txt");
    fs::write(&sentinel, b"keep").unwrap();
    let store = blobs();
    for path in [
        "../outside.txt".to_string(),
        sentinel.to_str().unwrap().to_string(),
    ] {
        assert!(execute_operation(&create(&path), &root, &store).is_err());
        let mut plan = plan();
        plan.add_operation(create(&path));
        assert!(
            !execute_restore_transactional(&plan, &root, &store)
                .unwrap()
                .success
        );
        assert_eq!(fs::read(&sentinel).unwrap(), b"keep");
    }
}

#[cfg(unix)]
#[test]
fn missing_leaf_under_symlink_cannot_escape_workspace() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().join("workspace");
    let outside = temporary.path().join("outside");
    fs::create_dir(&root).unwrap();
    fs::create_dir(&outside).unwrap();
    std::os::unix::fs::symlink(&outside, root.join("link")).unwrap();
    let mut plan = plan();
    plan.add_operation(create("link/new.txt"));
    assert!(
        !execute_restore_transactional(&plan, &root, &blobs())
            .unwrap()
            .success
    );
    assert!(!outside.join("new.txt").exists());
    assert_eq!(fs::read_link(root.join("link")).unwrap(), outside);
}

#[test]
fn conversation_modes_never_execute_workspace_operations() {
    let temporary = tempfile::tempdir().unwrap();
    fs::write(temporary.path().join("unrelated.txt"), b"keep").unwrap();
    for mode in [RestoreMode::ConversationOnly, RestoreMode::Fork] {
        let mut plan = RestorePlan::new(CheckpointId::new(), SessionId::new(), mode);
        plan.add_operation(create("should-not-exist.txt"));
        let store = blobs();
        let result = execute_restore_transactional(&plan, temporary.path(), &store).unwrap();
        assert!(result.success);
        assert_eq!(result.files_restored, 0);
        assert_eq!(store.calls.get(), 0);
        assert!(verify_restore(&plan, temporary.path()).unwrap().0);
        assert_eq!(
            fs::read(temporary.path().join("unrelated.txt")).unwrap(),
            b"keep"
        );
        assert!(!temporary.path().join("should-not-exist.txt").exists());
    }
}
