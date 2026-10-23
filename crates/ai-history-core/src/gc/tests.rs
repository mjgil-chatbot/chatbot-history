use super::*;

#[test]
fn test_garbage_collector_new() {
    let gc = GarbageCollector::new();
    assert!(gc.protected.is_empty());
}

#[test]
fn test_protect_named_checkpoint() {
    let mut gc = GarbageCollector::new();
    let checkpoint_id = CheckpointId::new();

    gc.protect(ProtectedEntity::NamedCheckpoint(checkpoint_id));
    assert!(gc.is_protected(&ProtectedEntity::NamedCheckpoint(checkpoint_id)));
}

#[test]
fn test_protect_active_branch() {
    let mut gc = GarbageCollector::new();
    let branch_id = BranchId::new();

    gc.protect(ProtectedEntity::ActiveBranch(branch_id));
    assert!(gc.is_protected(&ProtectedEntity::ActiveBranch(branch_id)));
}

#[test]
fn test_protect_session() {
    let mut gc = GarbageCollector::new();
    let session_id = SessionId::new();

    gc.protect(ProtectedEntity::Session(session_id));
    assert!(gc.is_protected(&ProtectedEntity::Session(session_id)));
}

#[test]
fn test_mark_live_blobs() {
    let gc = GarbageCollector::new();
    let manifests = vec![ManifestId::new()];
    let checkpoints = vec![CheckpointId::new()];
    let branches = vec![BranchId::new()];
    let sessions = vec![SessionId::new()];

    let live = gc.mark_live_blobs(&manifests, &checkpoints, &branches, &sessions);
    assert!(!live.is_empty());
}

#[test]
fn test_sweep_removes_orphaned_blobs() {
    let gc = GarbageCollector::new();
    let blobs = vec![BlobId::new(), BlobId::new(), BlobId::new()];
    let live = HashSet::new();

    let orphaned = gc.sweep(&blobs, &live);
    assert_eq!(orphaned.len(), 3);
}

#[test]
fn test_sweep_keeps_live_blobs() {
    let gc = GarbageCollector::new();
    let blob1 = BlobId::new();
    let blob2 = BlobId::new();
    let blobs = vec![blob1, blob2];

    let mut live = HashSet::new();
    live.insert(blob1);

    let orphaned = gc.sweep(&blobs, &live);
    assert_eq!(orphaned.len(), 1);
    assert_eq!(orphaned[0], blob2);
}

#[test]
fn test_calculate_ref_counts() {
    let gc = GarbageCollector::new();
    let blob1 = BlobId::new();
    let blob2 = BlobId::new();
    let blobs = vec![blob1, blob2];

    let manifest_id = ManifestId::new();
    let references = vec![
        (blob1, RefSource::Manifest(manifest_id)),
        (blob1, RefSource::Checkpoint(CheckpointId::new())),
    ];

    let ref_counts = gc.calculate_ref_counts(&blobs, &references);

    assert_eq!(ref_counts[&blob1].ref_count, 2);
    assert_eq!(ref_counts[&blob2].ref_count, 0);
}

#[test]
fn test_is_orphaned() {
    let gc = GarbageCollector::new();
    let blob = BlobId::new();

    let orphaned_ref = BlobRefCount {
        blob_id: blob,
        ref_count: 0,
        referenced_by: vec![],
    };

    assert!(gc.is_orphaned(&orphaned_ref));

    let referenced_ref = BlobRefCount {
        blob_id: blob,
        ref_count: 1,
        referenced_by: vec![RefSource::Manifest(ManifestId::new())],
    };

    assert!(!gc.is_orphaned(&referenced_ref));
}

#[test]
fn test_get_stats() {
    let gc = GarbageCollector::new();
    let blobs = vec![BlobId::new(), BlobId::new()];
    let manifests = vec![ManifestId::new()];
    let checkpoints = vec![CheckpointId::new()];
    let branches = vec![BranchId::new()];
    let sessions = vec![SessionId::new()];

    let stats = gc.get_stats(&blobs, &manifests, &checkpoints, &branches, &sessions);

    assert_eq!(stats.total_blobs, 2);
    assert_eq!(stats.total_manifests, 1);
    assert_eq!(stats.total_checkpoints, 1);
    assert_eq!(stats.total_branches, 1);
    assert_eq!(stats.total_sessions, 1);
}

#[test]
fn test_run_gc() {
    let gc = GarbageCollector::new();
    let blobs = vec![BlobId::new(), BlobId::new()];
    let manifests = vec![ManifestId::new()];
    let checkpoints = vec![CheckpointId::new()];
    let branches = vec![BranchId::new()];
    let sessions = vec![SessionId::new()];

    let result = gc.run_gc(&blobs, &manifests, &checkpoints, &branches, &sessions);

    assert!(result.blobs_marked_live > 0);
    assert_eq!(result.blobs_removed, 2); // 2 blobs not in live set
}

#[test]
fn test_gc_safety_checker_new() {
    let checker = GcSafetyChecker::new();
    let (cp_count, br_count) = checker.protected_count();
    assert_eq!(cp_count, 0);
    assert_eq!(br_count, 0);
}

#[test]
fn test_gc_safety_checker_protect_checkpoint() {
    let mut checker = GcSafetyChecker::new();
    let checkpoint_id = CheckpointId::new();

    checker.protect_checkpoint(checkpoint_id);
    // Protected checkpoints cannot be deleted
    assert!(!checker.can_delete_checkpoint(&checkpoint_id));
    assert_eq!(checker.protected_count().0, 1);
}

#[test]
fn test_gc_safety_checker_protect_branch() {
    let mut checker = GcSafetyChecker::new();
    let branch_id = BranchId::new();

    checker.protect_branch(branch_id);
    assert!(!checker.can_delete_branch(&branch_id));
    assert_eq!(checker.protected_count().1, 1);
}

#[test]
fn test_gc_safety_checker_multiple_protections() {
    let mut checker = GcSafetyChecker::new();

    checker.protect_checkpoint(CheckpointId::new());
    checker.protect_checkpoint(CheckpointId::new());
    checker.protect_branch(BranchId::new());

    assert_eq!(checker.protected_count(), (2, 1));
}

#[test]
fn test_blob_ref_count_clone() {
    let blob_id = BlobId::new();
    let ref_count = BlobRefCount {
        blob_id,
        ref_count: 5,
        referenced_by: vec![
            RefSource::Manifest(ManifestId::new()),
            RefSource::Branch(BranchId::new()),
        ],
    };

    let cloned = ref_count.clone();
    assert_eq!(cloned.ref_count, 5);
    assert_eq!(cloned.referenced_by.len(), 2);
}

#[test]
fn test_protected_entity_equality() {
    let checkpoint_id = CheckpointId::new();
    let entity1 = ProtectedEntity::NamedCheckpoint(checkpoint_id);
    let entity2 = ProtectedEntity::NamedCheckpoint(checkpoint_id);

    assert_eq!(entity1, entity2);
}

#[test]
fn test_gc_options_default() {
    let options = GcOptions::default();
    assert!(!options.execute); // Dry-run by default
    assert!(options.clean_orphaned_blobs);
    assert!(options.clean_orphaned_checkpoints);
    assert!(options.clean_orphaned_manifests);
}

#[test]
fn test_gc_options_builder() {
    let options = GcOptions::new()
        .with_execute()
        .protect_checkpoint(CheckpointId::new())
        .protect_branch(BranchId::new());

    assert!(options.execute);
    assert_eq!(options.protected_checkpoints.len(), 1);
    assert_eq!(options.protected_branches.len(), 1);
}

#[test]
fn test_gc_plan_empty() {
    let plan = GcPlan::empty();
    assert!(!plan.would_delete());
    assert_eq!(plan.total_to_delete(), 0);
}

#[test]
fn test_gc_plan_would_delete() {
    let mut plan = GcPlan::empty();
    plan.blobs_to_delete.push(BlobId::new());
    assert!(plan.would_delete());
    assert_eq!(plan.total_to_delete(), 1);
}

#[test]
fn test_gc_execution_result_success() {
    let plan = GcPlan::empty();
    let result = GcExecutionResult::success(plan);
    assert!(result.success);
    assert_eq!(result.errors.len(), 0);
}

#[test]
fn test_gc_execution_result_with_error() {
    let plan = GcPlan::empty();
    let result = GcExecutionResult::success(plan).with_error("Test error".to_string());
    assert!(!result.success);
    assert_eq!(result.errors.len(), 1);
}

#[test]
fn test_protected_entity_key() {
    let checkpoint_id = CheckpointId::new();
    let entity = ProtectedEntity::NamedCheckpoint(checkpoint_id);
    assert!(entity.key().starts_with("checkpoint:"));
}

#[test]
fn test_checkpoint_info_clone() {
    let info = CheckpointInfo {
        id: CheckpointId::new(),
        session_id: SessionId::new(),
        branch_id: BranchId::new(),
        turn_id: Some(TurnId::new()),
        manifest_id: ManifestId::new(),
    };
    let cloned = info.clone();
    assert_eq!(info.id, cloned.id);
}

#[test]
fn test_manifest_info_clone() {
    let info = ManifestInfo {
        id: ManifestId::new(),
        session_id: SessionId::new(),
        checkpoint_id: CheckpointId::new(),
        manifest_data: "{}".to_string(),
    };
    let cloned = info.clone();
    assert_eq!(info.id, cloned.id);
}

#[test]
fn test_branch_info_clone() {
    let info = BranchInfo {
        id: BranchId::new(),
        session_id: SessionId::new(),
        name: "test".to_string(),
        parent_branch_id: None,
        head_turn_id: None,
    };
    let cloned = info.clone();
    assert_eq!(info.id, cloned.id);
}

#[test]
fn test_live_entity_variants() {
    let session = LiveEntity::Session(SessionId::new());
    let branch = LiveEntity::Branch(BranchId::new());
    let checkpoint = LiveEntity::Checkpoint(CheckpointId::new());
    let manifest = LiveEntity::Manifest(ManifestId::new());
    let blob = LiveEntity::Blob(BlobId::new());

    // Just verify they can be created and used in a context
    let entities = vec![session, branch, checkpoint, manifest, blob];
    assert_eq!(entities.len(), 5);
}

#[test]
fn test_gc_plan_with_data() {
    let blob_id = BlobId::new();
    let checkpoint_id = CheckpointId::new();
    let manifest_id = ManifestId::new();

    let plan = GcPlan {
        blobs_to_delete: vec![blob_id],
        checkpoints_to_delete: vec![checkpoint_id],
        manifests_to_delete: vec![manifest_id],
        protected_blobs: vec![],
        live_entities: vec![],
        total_blobs: 1,
        total_checkpoints: 1,
        total_manifests: 1,
    };

    assert!(plan.would_delete());
    assert_eq!(plan.total_to_delete(), 3);
}
