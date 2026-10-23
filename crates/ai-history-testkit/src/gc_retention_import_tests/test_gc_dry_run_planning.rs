use ai_history_core::gc::{GcOptions, GcPlan, GcPlanner};
use ai_history_core::{BlobId, BranchId, CheckpointId, ManifestId, SessionId};
use std::collections::HashMap;

/// Mock store for dry-run testing
struct DryRunTestStore {
    session_ids: Vec<SessionId>,
    // session_id -> branch ids
    branches: HashMap<SessionId, Vec<BranchId>>,
    // session_id -> checkpoint ids (partitioned by session)
    checkpoints: HashMap<SessionId, Vec<CheckpointId>>,
    // session_id -> manifest ids (partitioned by session)
    manifests: HashMap<SessionId, Vec<ManifestId>>,
    // checkpoint -> manifest mapping
    checkpoint_to_manifest: Vec<(CheckpointId, ManifestId)>,
    blob_ids: Vec<BlobId>,
}

impl DryRunTestStore {
    fn new() -> Self {
        Self {
            session_ids: vec![],
            branches: HashMap::new(),
            checkpoints: HashMap::new(),
            manifests: HashMap::new(),
            checkpoint_to_manifest: vec![],
            blob_ids: vec![],
        }
    }

    fn with_sessions(mut self, n: usize) -> Self {
        for _ in 0..n {
            let session_id = SessionId::new();
            self.session_ids.push(session_id);
            self.branches.insert(session_id, vec![]);
            self.checkpoints.insert(session_id, vec![]);
            self.manifests.insert(session_id, vec![]);
        }
        self
    }

    fn with_branches(mut self, n: usize) -> Self {
        // Add branches to the last session (or create a default one)
        let session_id = self.session_ids.last().copied().unwrap_or_else(|| {
            let s = SessionId::new();
            self.session_ids.push(s);
            self.branches.insert(s, vec![]);
            self.checkpoints.insert(s, vec![]);
            self.manifests.insert(s, vec![]);
            s
        });
        let branches = self.branches.get_mut(&session_id).unwrap();
        for _ in 0..n {
            branches.push(BranchId::new());
        }
        self
    }

    fn with_checkpoints_manifests(mut self, n: usize) -> Self {
        // Add checkpoints/manifests to the last session
        let session_id = self.session_ids.last().copied().unwrap_or_else(|| {
            let s = SessionId::new();
            self.session_ids.push(s);
            self.branches.insert(s, vec![]);
            self.checkpoints.insert(s, vec![]);
            self.manifests.insert(s, vec![]);
            s
        });
        let checkpoints = self.checkpoints.get_mut(&session_id).unwrap();
        let manifests = self.manifests.get_mut(&session_id).unwrap();
        for _ in 0..n {
            let cp_id = CheckpointId::new();
            let m_id = ManifestId::new();
            checkpoints.push(cp_id);
            manifests.push(m_id);
            self.checkpoint_to_manifest.push((cp_id, m_id));
        }
        self
    }

    fn with_blobs(mut self, n: usize) -> Self {
        for _ in 0..n {
            self.blob_ids.push(BlobId::new());
        }
        self
    }
}

impl ai_history_core::gc::GcStore for DryRunTestStore {
    fn get_all_session_ids(&self) -> ai_history_core::CoreResult<Vec<SessionId>> {
        Ok(self.session_ids.clone())
    }

    fn get_branch_ids_for_session(
        &self,
        session_id: SessionId,
    ) -> ai_history_core::CoreResult<Vec<BranchId>> {
        Ok(self.branches.get(&session_id).cloned().unwrap_or_default())
    }

    fn get_checkpoint_ids_for_session(
        &self,
        session_id: SessionId,
    ) -> ai_history_core::CoreResult<Vec<CheckpointId>> {
        Ok(self
            .checkpoints
            .get(&session_id)
            .cloned()
            .unwrap_or_default())
    }

    fn get_all_blob_ids(&self) -> ai_history_core::CoreResult<Vec<BlobId>> {
        Ok(self.blob_ids.clone())
    }

    fn get_checkpoint_info(
        &self,
        id: CheckpointId,
    ) -> ai_history_core::CoreResult<Option<ai_history_core::gc::CheckpointInfo>> {
        Ok(self
            .checkpoint_to_manifest
            .iter()
            .find(|(cp_id, _)| *cp_id == id)
            .map(|(cp_id, manifest_id)| {
                // Find which session this checkpoint belongs to
                let session_id = self
                    .checkpoints
                    .iter()
                    .find(|(_, cps)| cps.contains(cp_id))
                    .map(|(s, _)| *s)
                    .unwrap_or_else(SessionId::new);
                ai_history_core::gc::CheckpointInfo {
                    id: *cp_id,
                    session_id,
                    branch_id: BranchId::new(),
                    turn_id: None,
                    manifest_id: *manifest_id,
                }
            }))
    }

    fn get_manifest_info(
        &self,
        id: ManifestId,
    ) -> ai_history_core::CoreResult<Option<ai_history_core::gc::ManifestInfo>> {
        // Check if manifest exists in any session
        for (session_id, manifests) in &self.manifests {
            if manifests.contains(&id) {
                // Find corresponding checkpoint
                let checkpoint_id = self
                    .checkpoint_to_manifest
                    .iter()
                    .find(|(_, m)| *m == id)
                    .map(|(cp, _)| *cp)
                    .unwrap_or_else(CheckpointId::new);
                return Ok(Some(ai_history_core::gc::ManifestInfo {
                    id,
                    session_id: *session_id,
                    checkpoint_id,
                    manifest_data: r#"{"entries":{}}"#.to_string(),
                }));
            }
        }
        Ok(None)
    }

    fn get_branch_info(
        &self,
        id: BranchId,
    ) -> ai_history_core::CoreResult<Option<ai_history_core::gc::BranchInfo>> {
        for (session_id, branches) in &self.branches {
            if branches.contains(&id) {
                return Ok(Some(ai_history_core::gc::BranchInfo {
                    id,
                    session_id: *session_id,
                    name: "test".to_string(),
                    parent_branch_id: None,
                    head_turn_id: None,
                }));
            }
        }
        Ok(None)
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
fn test_empty_store_gives_empty_plan() {
    let store = DryRunTestStore::new();
    let options = GcOptions::default();

    let plan = GcPlanner::plan_dry_run(&store, &options).unwrap();

    assert!(!plan.would_delete());
    assert_eq!(plan.total_blobs, 0);
    assert_eq!(plan.total_checkpoints, 0);
}

#[test]
fn test_store_with_sessions_all_live() {
    let store = DryRunTestStore::new().with_sessions(3);
    let options = GcOptions::default();

    let plan = GcPlanner::plan_dry_run(&store, &options).unwrap();

    // All 3 sessions should be live
    let session_live = plan
        .live_entities
        .iter()
        .filter(|e| matches!(e, ai_history_core::gc::LiveEntity::Session(_)))
        .count();
    assert_eq!(session_live, 3);
}

#[test]
fn test_store_with_checkpoints_marks_checkpoints_live() {
    let store = DryRunTestStore::new()
        .with_sessions(1)
        .with_checkpoints_manifests(2);
    let options = GcOptions::default();

    let plan = GcPlanner::plan_dry_run(&store, &options).unwrap();

    // All checkpoints and manifests should be live
    let checkpoint_live = plan
        .live_entities
        .iter()
        .filter(|e| matches!(e, ai_history_core::gc::LiveEntity::Checkpoint(_)))
        .count();
    assert_eq!(checkpoint_live, 2);
}

#[test]
fn test_plan_tracks_totals() {
    let store = DryRunTestStore::new()
        .with_sessions(2)
        .with_branches(3)
        .with_checkpoints_manifests(4)
        .with_blobs(5);
    let options = GcOptions::default();

    let plan = GcPlanner::plan_dry_run(&store, &options).unwrap();

    assert_eq!(plan.total_blobs, 5);
    assert_eq!(plan.total_checkpoints, 4);
    assert_eq!(plan.total_manifests, 4); // Each checkpoint has a manifest
}

#[test]
fn test_gc_plan_would_delete_detection() {
    let mut plan = GcPlan::empty();
    assert!(!plan.would_delete());

    plan.blobs_to_delete.push(BlobId::new());
    assert!(plan.would_delete());
}

#[test]
fn test_gc_plan_total_to_delete() {
    let mut plan = GcPlan::empty();
    plan.blobs_to_delete.push(BlobId::new());
    plan.checkpoints_to_delete.push(CheckpointId::new());
    plan.manifests_to_delete.push(ManifestId::new());

    assert_eq!(plan.total_to_delete(), 3);
}
