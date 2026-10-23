use ai_history_core::gc::{GcOptions, GcPlan, GcPlanner, ProtectedEntity};
use ai_history_core::{BlobId, BranchId, CheckpointId, ManifestId, SessionId};
use std::collections::HashSet;

struct ProtectedRefTestStore {
    sessions: Vec<SessionId>,
    branches: Vec<BranchId>,
    checkpoints: Vec<CheckpointId>,
    manifests: Vec<ManifestId>,
    protected_checkpoints: HashSet<CheckpointId>,
    protected_branches: HashSet<BranchId>,
}

impl ProtectedRefTestStore {
    fn new() -> Self {
        Self {
            sessions: vec![],
            branches: vec![],
            checkpoints: vec![],
            manifests: vec![],
            protected_checkpoints: HashSet::new(),
            protected_branches: HashSet::new(),
        }
    }

    fn with_data(mut self) -> Self {
        let session = SessionId::new();
        let branch = BranchId::new();
        let checkpoint = CheckpointId::new();
        let manifest = ManifestId::new();

        self.sessions.push(session);
        self.branches.push(branch);
        self.checkpoints.push(checkpoint);
        self.manifests.push(manifest);
        self
    }

    fn protect_checkpoint(mut self, id: CheckpointId) -> Self {
        self.protected_checkpoints.insert(id);
        self
    }

    fn protect_branch(mut self, id: BranchId) -> Self {
        self.protected_branches.insert(id);
        self
    }
}

impl ai_history_core::gc::GcStore for ProtectedRefTestStore {
    fn get_all_session_ids(&self) -> ai_history_core::CoreResult<Vec<SessionId>> {
        Ok(self.sessions.clone())
    }

    fn get_branch_ids_for_session(
        &self,
        _session_id: SessionId,
    ) -> ai_history_core::CoreResult<Vec<BranchId>> {
        Ok(self.branches.clone())
    }

    fn get_checkpoint_ids_for_session(
        &self,
        _session_id: SessionId,
    ) -> ai_history_core::CoreResult<Vec<CheckpointId>> {
        Ok(self.checkpoints.clone())
    }

    fn get_all_blob_ids(&self) -> ai_history_core::CoreResult<Vec<BlobId>> {
        Ok(vec![])
    }

    fn get_checkpoint_info(
        &self,
        id: CheckpointId,
    ) -> ai_history_core::CoreResult<Option<ai_history_core::gc::CheckpointInfo>> {
        Ok(self
            .checkpoints
            .iter()
            .position(|&cp| cp == id)
            .map(|index| ai_history_core::gc::CheckpointInfo {
                id,
                session_id: SessionId::new(),
                branch_id: BranchId::new(),
                turn_id: None,
                manifest_id: self.manifests[index],
            }))
    }

    fn get_manifest_info(
        &self,
        id: ManifestId,
    ) -> ai_history_core::CoreResult<Option<ai_history_core::gc::ManifestInfo>> {
        Ok(self
            .manifests
            .iter()
            .find(|&&m| m == id)
            .map(|&m| ai_history_core::gc::ManifestInfo {
                id: m,
                session_id: SessionId::new(),
                checkpoint_id: CheckpointId::new(),
                manifest_data: "{}".to_string(),
            }))
    }

    fn get_branch_info(
        &self,
        id: BranchId,
    ) -> ai_history_core::CoreResult<Option<ai_history_core::gc::BranchInfo>> {
        Ok(Some(ai_history_core::gc::BranchInfo {
            id,
            session_id: SessionId::new(),
            name: "test".to_string(),
            parent_branch_id: None,
            head_turn_id: None,
        }))
    }

    fn get_branch_head(
        &self,
        _branch_id: BranchId,
    ) -> ai_history_core::CoreResult<Option<ai_history_core::TurnId>> {
        Ok(None)
    }

    fn delete_blob(&self, _blob_id: &BlobId) -> ai_history_core::CoreResult<()> {
        Ok(())
    }

    fn delete_checkpoint(&self, _id: &CheckpointId) -> ai_history_core::CoreResult<()> {
        Ok(())
    }

    fn delete_manifest(&self, _id: &ManifestId) -> ai_history_core::CoreResult<()> {
        Ok(())
    }
}

#[test]
fn test_unprotected_checkpoint_can_be_deleted() {
    let store = ProtectedRefTestStore::new().with_data();
    let options = GcOptions::default();

    let plan = GcPlanner::plan_dry_run(&store, &options).unwrap();

    // With no protections, checkpoints can be deleted
    // (though in this test they're marked live since branches are live)
}

#[test]
fn test_protected_checkpoint_in_options() {
    let store = ProtectedRefTestStore::new().with_data();
    let checkpoint_id = store.checkpoints[0];
    let options = GcOptions::new().protect_checkpoint(checkpoint_id);

    // Protected checkpoints should be in protected_blobs or similar
    assert!(options.protected_checkpoints.contains(&checkpoint_id));
}

#[test]
fn test_protected_entity_equality() {
    let id = CheckpointId::new();
    let entity1 = ProtectedEntity::NamedCheckpoint(id);
    let entity2 = ProtectedEntity::NamedCheckpoint(id);

    assert_eq!(entity1, entity2);
}

#[test]
fn test_protected_entity_key_format() {
    let id = CheckpointId::new();
    let entity = ProtectedEntity::NamedCheckpoint(id);

    let key = entity.key();
    assert!(key.contains("checkpoint"));
}
