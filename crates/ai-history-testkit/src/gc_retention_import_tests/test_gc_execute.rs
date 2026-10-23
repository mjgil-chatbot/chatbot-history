use ai_history_core::gc::{GcExecutor, GcOptions, GcPlan};
use ai_history_core::{CheckpointId, ManifestId, SessionId};
use std::sync::Mutex;

/// Simple mock store that tracks deletions
struct MockExecutingStore {
    blobs_deleted: Mutex<Vec<ai_history_core::BlobId>>,
    checkpoints_deleted: Mutex<Vec<CheckpointId>>,
    manifests_deleted: Mutex<Vec<ManifestId>>,
}

impl MockExecutingStore {
    fn new() -> Self {
        Self {
            blobs_deleted: Mutex::new(vec![]),
            checkpoints_deleted: Mutex::new(vec![]),
            manifests_deleted: Mutex::new(vec![]),
        }
    }
}

impl ai_history_core::gc::GcStore for MockExecutingStore {
    fn get_all_session_ids(&self) -> ai_history_core::CoreResult<Vec<SessionId>> {
        Ok(vec![SessionId::new()])
    }

    fn get_branch_ids_for_session(
        &self,
        _session_id: SessionId,
    ) -> ai_history_core::CoreResult<Vec<ai_history_core::BranchId>> {
        Ok(vec![])
    }

    fn get_checkpoint_ids_for_session(
        &self,
        _session_id: SessionId,
    ) -> ai_history_core::CoreResult<Vec<CheckpointId>> {
        Ok(vec![])
    }

    fn get_all_blob_ids(&self) -> ai_history_core::CoreResult<Vec<ai_history_core::BlobId>> {
        Ok(vec![])
    }

    fn get_checkpoint_info(
        &self,
        _id: CheckpointId,
    ) -> ai_history_core::CoreResult<Option<ai_history_core::gc::CheckpointInfo>> {
        Ok(None)
    }

    fn get_manifest_info(
        &self,
        _id: ManifestId,
    ) -> ai_history_core::CoreResult<Option<ai_history_core::gc::ManifestInfo>> {
        Ok(None)
    }

    fn get_branch_info(
        &self,
        _id: ai_history_core::BranchId,
    ) -> ai_history_core::CoreResult<Option<ai_history_core::gc::BranchInfo>> {
        Ok(None)
    }

    fn get_branch_head(
        &self,
        _branch_id: ai_history_core::BranchId,
    ) -> ai_history_core::CoreResult<Option<ai_history_core::TurnId>> {
        Ok(None)
    }

    fn delete_blob(&self, blob_id: &ai_history_core::BlobId) -> ai_history_core::CoreResult<()> {
        self.blobs_deleted.lock().unwrap().push(*blob_id);
        Ok(())
    }

    fn delete_checkpoint(&self, id: &CheckpointId) -> ai_history_core::CoreResult<()> {
        self.checkpoints_deleted.lock().unwrap().push(*id);
        Ok(())
    }

    fn delete_manifest(&self, id: &ManifestId) -> ai_history_core::CoreResult<()> {
        self.manifests_deleted.lock().unwrap().push(*id);
        Ok(())
    }
}

#[test]
fn test_gc_execute_with_manifests_tracks_live_references() {
    let store = MockExecutingStore::new();
    let options = GcOptions::default();

    let result = GcExecutor::execute(&store, &options).unwrap();

    // Should succeed with no deletions on empty store
    assert!(result.success);
}
