use ai_history_core::gc::{
    BranchInfo, CheckpointInfo, GcExecutor, GcOptions, GcPlan, GcPlanner, LiveEntity, ManifestInfo,
    ProtectedEntity,
};
use ai_history_core::{BlobId, BranchId, CheckpointId, ManifestId, SessionId};
use std::collections::HashSet;

/// Mock store for testing GC planning
struct MockGcStore {
    sessions: Vec<SessionId>,
    branches: Vec<BranchId>,
    checkpoints: Vec<(CheckpointId, ManifestId)>,
    manifests: Vec<(ManifestId, String)>,
    blobs: Vec<BlobId>,
}

impl MockGcStore {
    fn new() -> Self {
        Self {
            sessions: vec![],
            branches: vec![],
            checkpoints: vec![],
            manifests: vec![],
            blobs: vec![],
        }
    }

    fn with_session(mut self, id: SessionId) -> Self {
        self.sessions.push(id);
        self
    }

    fn with_branch(mut self, id: BranchId, session: SessionId) -> Self {
        self.branches.push(id);
        self
    }

    fn with_checkpoint(mut self, id: CheckpointId, manifest_id: ManifestId) -> Self {
        self.checkpoints.push((id, manifest_id));
        self
    }

    fn with_manifest(mut self, id: ManifestId, data: String) -> Self {
        self.manifests.push((id, data));
        self
    }

    fn with_blob(mut self, id: BlobId) -> Self {
        self.blobs.push(id);
        self
    }
}

impl ai_history_core::gc::GcStore for MockGcStore {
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
        Ok(self.checkpoints.iter().map(|(id, _)| *id).collect())
    }

    fn get_all_blob_ids(&self) -> ai_history_core::CoreResult<Vec<BlobId>> {
        Ok(self.blobs.clone())
    }

    fn get_checkpoint_info(
        &self,
        id: CheckpointId,
    ) -> ai_history_core::CoreResult<Option<CheckpointInfo>> {
        Ok(self
            .checkpoints
            .iter()
            .find(|(cp_id, _)| *cp_id == id)
            .map(|(cp_id, manifest_id)| CheckpointInfo {
                id: *cp_id,
                session_id: SessionId::new(),
                branch_id: BranchId::new(),
                turn_id: None,
                manifest_id: *manifest_id,
            }))
    }

    fn get_manifest_info(
        &self,
        id: ManifestId,
    ) -> ai_history_core::CoreResult<Option<ManifestInfo>> {
        Ok(self
            .manifests
            .iter()
            .find(|(m_id, _)| *m_id == id)
            .map(|(m_id, data)| ManifestInfo {
                id: *m_id,
                session_id: SessionId::new(),
                checkpoint_id: CheckpointId::new(),
                manifest_data: data.clone(),
            }))
    }

    fn get_branch_info(&self, id: BranchId) -> ai_history_core::CoreResult<Option<BranchInfo>> {
        Ok(Some(BranchInfo {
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
fn test_gc_options_default_is_dry_run() {
    let options = GcOptions::default();
    assert!(!options.execute, "GC should be dry-run by default");
    assert!(options.clean_orphaned_blobs);
    assert!(options.clean_orphaned_checkpoints);
    assert!(options.clean_orphaned_manifests);
}

#[test]
fn test_gc_options_builder_pattern() {
    let checkpoint_id = CheckpointId::new();
    let branch_id = BranchId::new();
    let options = GcOptions::new()
        .with_execute()
        .protect_checkpoint(checkpoint_id)
        .protect_branch(branch_id);

    assert!(options.execute);
    assert_eq!(options.protected_checkpoints.len(), 1);
    assert!(options.protected_checkpoints.contains(&checkpoint_id));
    assert_eq!(options.protected_branches.len(), 1);
    assert!(options.protected_branches.contains(&branch_id));
}

#[test]
fn test_gc_plan_empty_when_no_data() {
    let store = MockGcStore::new();
    let options = GcOptions::default();

    let plan = GcPlanner::plan_dry_run(&store, &options).unwrap();
    assert!(!plan.would_delete());
    assert_eq!(plan.blobs_to_delete.len(), 0);
    assert_eq!(plan.checkpoints_to_delete.len(), 0);
}

#[test]
fn test_gc_plan_with_session_marks_live() {
    let session_id = SessionId::new();
    let store = MockGcStore::new().with_session(session_id);
    let options = GcOptions::default();

    let plan = GcPlanner::plan_dry_run(&store, &options).unwrap();

    // Session should be live
    assert!(plan
        .live_entities
        .iter()
        .any(|e| matches!(e, LiveEntity::Session(id) if *id == session_id)));
}

#[test]
fn test_gc_plan_with_checkpoint_marks_live() {
    let session_id = SessionId::new();
    let manifest_id = ManifestId::new();
    let checkpoint_id = CheckpointId::new();

    let store = MockGcStore::new()
        .with_session(session_id)
        .with_checkpoint(checkpoint_id, manifest_id)
        .with_manifest(manifest_id, r#"{"entries":{}}"#.into());
    let options = GcOptions::default();

    let plan = GcPlanner::plan_dry_run(&store, &options).unwrap();

    // Checkpoint and manifest should be live
    assert!(plan
        .live_entities
        .iter()
        .any(|e| matches!(e, LiveEntity::Checkpoint(id) if *id == checkpoint_id)));
    assert!(plan
        .live_entities
        .iter()
        .any(|e| matches!(e, LiveEntity::Manifest(id) if *id == manifest_id)));
}

#[test]
fn test_protected_checkpoint_not_deleted() {
    let session_id = SessionId::new();
    let manifest_id = ManifestId::new();
    let checkpoint_id = CheckpointId::new();

    let store = MockGcStore::new()
        .with_session(session_id)
        .with_checkpoint(checkpoint_id, manifest_id)
        .with_manifest(manifest_id, r#"{"entries":{}}"#.into());
    let options = GcOptions::new().protect_checkpoint(checkpoint_id);

    let plan = GcPlanner::plan_dry_run(&store, &options).unwrap();

    // Protected checkpoint should not be in delete list
    assert!(!plan.checkpoints_to_delete.contains(&checkpoint_id));
}

#[test]
fn test_gc_execution_result_success() {
    let plan = GcPlan::empty();
    let result = ai_history_core::gc::GcExecutionResult::success(plan);

    assert!(result.success);
    assert_eq!(result.errors.len(), 0);
    assert_eq!(result.warnings.len(), 0);
}

#[test]
fn test_gc_execution_result_with_error() {
    let plan = GcPlan::empty();
    let result =
        ai_history_core::gc::GcExecutionResult::success(plan).with_error("Test error".to_string());

    assert!(!result.success);
    assert_eq!(result.errors.len(), 1);
    assert!(result.errors[0].contains("Test error"));
}

#[test]
fn test_gc_execution_result_with_warning() {
    let plan = GcPlan::empty();
    let result = ai_history_core::gc::GcExecutionResult::success(plan)
        .with_warning("Test warning".to_string());

    assert!(result.success);
    assert_eq!(result.warnings.len(), 1);
    assert!(result.warnings[0].contains("Test warning"));
}

#[test]
fn test_gc_execute_dry_run_returns_plan_only() {
    let store = MockGcStore::new().with_session(SessionId::new());
    let options = GcOptions::default();

    let result = GcExecutor::execute(&store, &options).unwrap();

    // Dry-run should not delete anything
    assert_eq!(result.blobs_deleted, 0);
    assert_eq!(result.checkpoints_deleted, 0);
    assert!(result.success);
}

#[test]
fn test_protected_entity_key() {
    let checkpoint_id = CheckpointId::new();
    let entity = ProtectedEntity::NamedCheckpoint(checkpoint_id);

    let key = entity.key();
    assert!(key.starts_with("checkpoint:"));
    assert!(key.contains(&checkpoint_id.to_string()));
}

#[test]
fn test_live_entity_variants() {
    let session = LiveEntity::Session(SessionId::new());
    let branch = LiveEntity::Branch(BranchId::new());
    let checkpoint = LiveEntity::Checkpoint(CheckpointId::new());
    let manifest = LiveEntity::Manifest(ManifestId::new());
    let blob = LiveEntity::Blob(BlobId::new());

    // All variants should be constructible
    let entities = vec![session, branch, checkpoint, manifest, blob];
    assert_eq!(entities.len(), 5);
}

#[test]
fn missing_live_manifest_rejects_planning_without_a_deletion_plan() {
    let store = MockGcStore::new()
        .with_session(SessionId::new())
        .with_checkpoint(CheckpointId::new(), ManifestId::new())
        .with_blob(BlobId::new());
    let error = GcPlanner::plan_dry_run(&store, &GcOptions::default()).unwrap_err();
    assert!(error.to_string().contains("live manifest"));
}
