use super::*;

impl GcStore for HistoryStore {
    fn get_all_session_ids(&self) -> CoreResult<Vec<SessionId>> {
        self.inner.get_all_session_ids()
    }

    fn get_branch_ids_for_session(&self, session_id: SessionId) -> CoreResult<Vec<BranchId>> {
        self.inner.get_branch_ids_for_session(session_id)
    }

    fn get_checkpoint_ids_for_session(
        &self,
        session_id: SessionId,
    ) -> CoreResult<Vec<CheckpointId>> {
        self.inner.get_checkpoint_ids_for_session(session_id)
    }

    fn get_all_blob_ids(&self) -> CoreResult<Vec<BlobId>> {
        self.inner.get_all_blob_ids()
    }

    fn get_checkpoint_info(&self, id: CheckpointId) -> CoreResult<Option<GcCheckpointInfo>> {
        self.inner.get_checkpoint_info(id)
    }

    fn get_manifest_info(&self, id: ManifestId) -> CoreResult<Option<GcManifestInfo>> {
        self.inner.get_manifest_info(id)
    }

    fn get_branch_info(&self, id: BranchId) -> CoreResult<Option<GcBranchInfo>> {
        self.inner.get_branch_info(id)
    }

    fn get_branch_head(&self, branch_id: BranchId) -> CoreResult<Option<TurnId>> {
        self.inner.get_branch_head(branch_id)
    }

    fn delete_blob(&self, blob_id: &BlobId) -> CoreResult<()> {
        let Some(hash) = self.inner.gc_blob_hash(*blob_id)? else {
            return Ok(());
        };
        let hash = hex::decode(&hash).map_err(|e| CoreError::Storage(e.to_string()))?;
        let mut clone = self.clone_for_delete()?;
        BlobStore::delete_blob(&mut clone, &hash)
    }

    fn delete_checkpoint(&self, id: &CheckpointId) -> CoreResult<()> {
        self.delete_checkpoint(*id)
    }

    fn delete_manifest(&self, id: &ManifestId) -> CoreResult<()> {
        self.delete_manifest(*id)
    }
}
