use super::*;
use rusqlite::OptionalExtension;

impl GcStore for SqliteStore {
    fn get_all_session_ids(&self) -> CoreResult<Vec<SessionId>> {
        let sessions = self.list_sessions()?;
        Ok(sessions.into_iter().map(|s| s.id).collect())
    }

    fn get_branch_ids_for_session(&self, session_id: SessionId) -> CoreResult<Vec<BranchId>> {
        let branches = self.list_branches(session_id)?;
        Ok(branches.into_iter().map(|b| b.id).collect())
    }

    fn get_checkpoint_ids_for_session(
        &self,
        session_id: SessionId,
    ) -> CoreResult<Vec<CheckpointId>> {
        let checkpoints = self.list_checkpoints(session_id)?;
        Ok(checkpoints.into_iter().map(|c| c.id).collect())
    }

    fn get_all_blob_ids(&self) -> CoreResult<Vec<BlobId>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id FROM blobs")
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        let ids = stmt
            .query_map([], |row| read_id(row, 0))
            .map_err(|e| CoreError::Storage(e.to_string()))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(ids)
    }

    fn get_checkpoint_info(
        &self,
        id: CheckpointId,
    ) -> CoreResult<Option<ai_history_core::gc::CheckpointInfo>> {
        let checkpoint = self.get_checkpoint(id)?;
        Ok(checkpoint.map(|c| ai_history_core::gc::CheckpointInfo {
            id: c.id,
            session_id: c.session_id,
            branch_id: c.branch_id,
            turn_id: c.turn_id,
            manifest_id: c.manifest_id,
        }))
    }

    fn get_manifest_info(
        &self,
        id: ManifestId,
    ) -> CoreResult<Option<ai_history_core::gc::ManifestInfo>> {
        let Some(manifest) = self.get_manifest(id)? else {
            return Ok(None);
        };
        // The core GC DTO carries typed blob IDs. Persisted manifests retain
        // canonical content hashes; resolve only this projection, not stored JSON.
        let mut data: serde_json::Value = serde_json::from_str(&manifest.manifest_data)
            .map_err(|e| CoreError::Storage(format!("invalid GC manifest: {}", e)))?;
        let object = data
            .as_object_mut()
            .ok_or_else(|| CoreError::Storage("manifest must be an object".into()))?;
        if let Some(entries) = object.get_mut("entries") {
            let entries = entries
                .as_object_mut()
                .ok_or_else(|| CoreError::Storage("manifest entries must be an object".into()))?;
            for entry in entries.values_mut() {
                let reference = entry
                    .get_mut("blob_hash")
                    .ok_or_else(|| CoreError::Storage("missing manifest blob hash".into()))?;
                let id = if let Some(id) = reference.as_str().and_then(|s| s.parse::<BlobId>().ok())
                {
                    self.gc_blob_hash(id)?
                        .ok_or_else(|| CoreError::Storage("manifest blob ID is missing".into()))?;
                    id
                } else {
                    let hash = if let Some(raw) = reference.as_str() {
                        ai_history_core::ContentHash::from_hex(
                            raw.strip_prefix("blob:").unwrap_or(raw),
                        )
                        .map_err(|e| CoreError::Storage(e.into()))?
                    } else {
                        serde_json::from_value::<ai_history_core::ContentHash>(reference.clone())
                            .map_err(|e| CoreError::Storage(e.to_string()))?
                    };
                    self.conn
                        .query_row(
                            "SELECT id FROM blobs WHERE hash=?1",
                            [hash.to_hex()],
                            |row| read_id(row, 0),
                        )
                        .map_err(|e| {
                            CoreError::Storage(format!(
                                "manifest references missing or invalid blob: {}",
                                e
                            ))
                        })?
                };
                *reference = serde_json::Value::String(id.to_string());
            }
        }
        Ok(Some(ai_history_core::gc::ManifestInfo {
            id: manifest.id,
            session_id: manifest.session_id,
            checkpoint_id: manifest.checkpoint_id,
            manifest_data: data.to_string(),
        }))
    }

    fn get_branch_info(&self, id: BranchId) -> CoreResult<Option<ai_history_core::gc::BranchInfo>> {
        let branch = self.get_branch(id)?;
        Ok(branch.map(|b| ai_history_core::gc::BranchInfo {
            id: b.id,
            session_id: b.session_id,
            name: b.name,
            parent_branch_id: b.parent_branch_id,
            head_turn_id: b.head_turn_id,
        }))
    }

    fn get_branch_head(&self, branch_id: BranchId) -> CoreResult<Option<TurnId>> {
        let branch = self.get_branch(branch_id)?;
        Ok(branch.and_then(|b| b.head_turn_id))
    }

    fn delete_blob(&self, blob_id: &BlobId) -> CoreResult<()> {
        self.conn
            .execute(
                "DELETE FROM blobs WHERE id IN (?1, ?2, ?3)",
                params![
                    blob_id.to_string(),
                    blob_id.as_uuid().to_string(),
                    blob_id.as_uuid().simple().to_string()
                ],
            )
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(())
    }

    fn delete_checkpoint(&self, id: &CheckpointId) -> CoreResult<()> {
        self.delete_checkpoint(*id)
    }

    fn delete_manifest(&self, id: &ManifestId) -> CoreResult<()> {
        self.conn
            .execute(
                "DELETE FROM manifests WHERE id = ?1",
                params![id.to_string()],
            )
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(())
    }
}

impl SqliteStore {
    pub(crate) fn gc_blob_hash(&self, id: BlobId) -> CoreResult<Option<String>> {
        self.conn
            .query_row(
                "SELECT hash FROM blobs WHERE id IN (?1, ?2, ?3)",
                params![
                    id.to_string(),
                    id.as_uuid().to_string(),
                    id.as_uuid().simple().to_string()
                ],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| CoreError::Storage(e.to_string()))
    }
}
