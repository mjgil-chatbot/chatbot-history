use super::*;

impl SqliteStore {
    /// Create a manifest
    pub fn create_manifest(&self, manifest: &ManifestInfo) -> CoreResult<()> {
        self.conn
            .execute(
                "INSERT INTO manifests (id, session_id, checkpoint_id, manifest_data, created_at)
                 VALUES (?1, ?2, ?3, ?4, datetime('now'))",
                params![
                    manifest.id.to_string(),
                    manifest.session_id.to_string(),
                    manifest.checkpoint_id.to_string(),
                    manifest.manifest_data,
                ],
            )
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(())
    }

    /// Get a manifest by ID
    pub fn get_manifest(
        &self,
        manifest_id: ai_history_core::ManifestId,
    ) -> CoreResult<Option<ManifestInfo>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, session_id, checkpoint_id, manifest_data, created_at
                 FROM manifests WHERE id = ?1",
            )
            .map_err(|e| CoreError::Storage(e.to_string()))?;

        let result = stmt.query_row(params![manifest_id.to_string()], |row| {
            Ok(ManifestInfo {
                id: read_id(row, 0)?,
                session_id: read_id(row, 1)?,
                checkpoint_id: read_id(row, 2)?,
                manifest_data: row.get(3)?,
                created_at: row.get(4)?,
            })
        });

        match result {
            Ok(info) => Ok(Some(info)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(CoreError::Storage(e.to_string())),
        }
    }
}
