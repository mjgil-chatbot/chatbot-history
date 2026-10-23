use ai_history_core::gc::{BranchInfo, CheckpointInfo, ManifestInfo};
use ai_history_core::gc::{GcOptions, GcPlan};
use ai_history_core::{BlobId, BranchId, CheckpointId, ManifestId, SessionId, TurnId};

#[test]
fn test_checkpoint_info_has_required_fields() {
    let info = CheckpointInfo {
        id: CheckpointId::new(),
        session_id: SessionId::new(),
        branch_id: BranchId::new(),
        turn_id: Some(TurnId::new()),
        manifest_id: ManifestId::new(),
    };

    assert!(!info.id.to_string().is_empty());
    assert!(!info.manifest_id.to_string().is_empty());
}

#[test]
fn test_manifest_info_has_required_fields() {
    let info = ManifestInfo {
        id: ManifestId::new(),
        session_id: SessionId::new(),
        checkpoint_id: CheckpointId::new(),
        manifest_data: r#"{"entries":{}}"#.to_string(),
    };

    assert!(!info.id.to_string().is_empty());
    assert!(!info.manifest_data.is_empty());
}

#[test]
fn test_branch_info_has_required_fields() {
    let info = BranchInfo {
        id: BranchId::new(),
        session_id: SessionId::new(),
        name: "feature-branch".to_string(),
        parent_branch_id: Some(BranchId::new()),
        head_turn_id: Some(TurnId::new()),
    };

    assert!(!info.name.is_empty());
    assert!(info.parent_branch_id.is_some());
    assert!(info.head_turn_id.is_some());
}

#[test]
fn test_gc_plan_clone_is_independent() {
    let mut plan = GcPlan::empty();
    plan.blobs_to_delete.push(BlobId::new());
    plan.total_blobs = 1;

    let cloned = plan.clone();
    assert_eq!(cloned.blobs_to_delete.len(), 1);
    assert_eq!(cloned.total_blobs, 1);

    // Modify original
    plan.blobs_to_delete.push(BlobId::new());
    assert_eq!(plan.blobs_to_delete.len(), 2);
    assert_eq!(cloned.blobs_to_delete.len(), 1); // Clone is independent
}
