use super::*;
use crate::CoreError;

impl GcPlanner {
    /// Build a GC plan by tracing live references (dry-run)
    pub fn plan_dry_run<S: GcStore>(store: &S, options: &GcOptions) -> CoreResult<GcPlan> {
        let protected = Self::build_protected_set(options);

        // Collect all sessions - all are live
        let session_ids = store.get_all_session_ids()?;
        let mut live_entities = Vec::new();
        for session_id in &session_ids {
            live_entities.push(LiveEntity::Session(*session_id));
        }

        // Collect all live branches
        let mut live_checkpoints: HashSet<CheckpointId> = HashSet::new();
        let mut live_manifests: HashSet<ManifestId> = HashSet::new();
        let mut live_blobs: HashSet<BlobId> = HashSet::new();

        for session_id in &session_ids {
            let branch_ids = store.get_branch_ids_for_session(*session_id)?;
            for branch_id in &branch_ids {
                live_entities.push(LiveEntity::Branch(*branch_id));
            }

            // Checkpoints are live if their branch is live
            let checkpoint_ids = store.get_checkpoint_ids_for_session(*session_id)?;
            for checkpoint_id in &checkpoint_ids {
                // Protected checkpoints are live
                if protected.contains(&ProtectedEntity::NamedCheckpoint(*checkpoint_id).key()) {
                    live_checkpoints.insert(*checkpoint_id);
                    // Protection must still trace this checkpoint's manifest.
                }

                // Get checkpoint info to find its manifest
                if let Some(info) = store.get_checkpoint_info(*checkpoint_id)? {
                    live_entities.push(LiveEntity::Checkpoint(*checkpoint_id));
                    live_checkpoints.insert(*checkpoint_id);

                    // Manifests referenced by live checkpoints are live
                    live_manifests.insert(info.manifest_id);
                    live_entities.push(LiveEntity::Manifest(info.manifest_id));
                }
            }
        }

        // Blobs referenced by live manifests are live
        for manifest_id in &live_manifests {
            let info = store.get_manifest_info(*manifest_id)?.ok_or_else(|| {
                CoreError::Storage(format!("live manifest {} is missing", manifest_id))
            })?;
            for blob_id in Self::parse_manifest_blob_refs(&info.manifest_data)? {
                live_blobs.insert(blob_id);
                live_entities.push(LiveEntity::Blob(blob_id));
            }
        }

        // All blobs are live if no manifests exist (edge case)
        if live_manifests.is_empty() {
            let all_blobs_initial = store.get_all_blob_ids()?;
            for blob_id in all_blobs_initial {
                live_blobs.insert(blob_id);
            }
        }

        // Get all blobs and compute orphaned ones
        let all_blobs = store.get_all_blob_ids()?;
        let total_blobs = all_blobs.len();
        let blobs_to_delete: Vec<BlobId> = all_blobs
            .iter()
            .filter(|b| !live_blobs.contains(b))
            .cloned()
            .collect();

        // All checkpoints and manifests are considered for deletion if orphaned
        let mut all_checkpoints = Vec::new();
        for session in &session_ids {
            all_checkpoints.extend(store.get_checkpoint_ids_for_session(*session)?);
        }
        let total_checkpoints = all_checkpoints.len();

        let checkpoints_to_delete: Vec<CheckpointId> = all_checkpoints
            .iter()
            .filter(|c| !live_checkpoints.contains(c))
            .cloned()
            .collect();

        // Collect all manifest IDs from checkpoints
        let mut all_manifests = Vec::new();
        for checkpoint in &all_checkpoints {
            let info = store.get_checkpoint_info(*checkpoint)?.ok_or_else(|| {
                CoreError::Storage(format!("checkpoint {} is missing", checkpoint))
            })?;
            all_manifests.push(info.manifest_id);
        }
        let total_manifests = all_manifests.len();

        let manifests_to_delete: Vec<ManifestId> = all_manifests
            .iter()
            .filter(|m| !live_manifests.contains(m))
            .cloned()
            .collect();

        Ok(GcPlan {
            blobs_to_delete,
            checkpoints_to_delete,
            manifests_to_delete,
            protected_blobs: Vec::new(),
            live_entities,
            total_blobs,
            total_checkpoints,
            total_manifests,
        })
    }

    /// Build the set of protected entity keys
    fn build_protected_set(options: &GcOptions) -> HashSet<String> {
        let mut protected = HashSet::new();
        for id in &options.protected_checkpoints {
            protected.insert(ProtectedEntity::NamedCheckpoint(*id).key());
        }
        for id in &options.protected_branches {
            protected.insert(ProtectedEntity::ActiveBranch(*id).key());
        }
        for id in &options.protected_sessions {
            protected.insert(ProtectedEntity::Session(*id).key());
        }
        protected
    }

    /// Parse blob references from manifest data (JSON)
    fn parse_manifest_blob_refs(manifest_data: &str) -> CoreResult<Vec<BlobId>> {
        let json: serde_json::Value = serde_json::from_str(manifest_data)
            .map_err(|e| CoreError::Storage(format!("invalid GC manifest: {}", e)))?;
        let object = json
            .as_object()
            .ok_or_else(|| CoreError::Storage("manifest must be an object".into()))?;
        let Some(entries) = object.get("entries") else {
            return Ok(Vec::new());
        };
        let entries = entries
            .as_object()
            .ok_or_else(|| CoreError::Storage("manifest entries must be an object".into()))?;
        entries
            .values()
            .map(|entry| {
                let id = entry
                    .get("blob_hash")
                    .and_then(|value| value.as_str())
                    .ok_or_else(|| {
                        CoreError::Storage("manifest is missing a typed blob reference".into())
                    })?;
                id.parse()
                    .map_err(|_| CoreError::Storage("invalid manifest blob ID".into()))
            })
            .collect()
    }
}
