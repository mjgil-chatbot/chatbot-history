use super::*;

impl SqliteStore {
    /// Create a new checkpoint
    pub fn create_checkpoint(&self, checkpoint: &CheckpointInfo) -> CoreResult<()> {
        self.conn
            .execute(
                "INSERT INTO checkpoints (id, session_id, branch_id, turn_id, manifest_id, reason, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, datetime('now'))",
                params![
                    checkpoint.id.to_string(),
                    checkpoint.session_id.to_string(),
                    checkpoint.branch_id.to_string(),
                    checkpoint.turn_id.map(|t| t.to_string()),
                    checkpoint.manifest_id.to_string(),
                    checkpoint.reason,
                ],
            )
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(())
    }

    /// Get a checkpoint by ID
    pub fn get_checkpoint(
        &self,
        checkpoint_id: ai_history_core::CheckpointId,
    ) -> CoreResult<Option<CheckpointInfo>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, session_id, branch_id, turn_id, manifest_id, reason, created_at
                 FROM checkpoints WHERE id = ?1",
            )
            .map_err(|e| CoreError::Storage(e.to_string()))?;

        let result = stmt.query_row(params![checkpoint_id.to_string()], |row| {
            Ok(CheckpointInfo {
                id: read_id(row, 0)?,
                session_id: read_id(row, 1)?,
                branch_id: read_id(row, 2)?,
                turn_id: read_optional_id(row, 3)?,
                manifest_id: read_id(row, 4)?,
                reason: row.get(5)?,
                created_at: row.get(6)?,
            })
        });

        match result {
            Ok(info) => Ok(Some(info)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(CoreError::Storage(e.to_string())),
        }
    }

    /// List checkpoints for a session
    pub fn list_checkpoints(&self, session_id: SessionId) -> CoreResult<Vec<CheckpointInfo>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, session_id, branch_id, turn_id, manifest_id, reason, created_at
                 FROM checkpoints WHERE session_id = ?1",
            )
            .map_err(|e| CoreError::Storage(e.to_string()))?;

        let checkpoints = stmt
            .query_map(params![session_id.to_string()], |row| {
                Ok(CheckpointInfo {
                    id: read_id(row, 0)?,
                    session_id: read_id(row, 1)?,
                    branch_id: read_id(row, 2)?,
                    turn_id: read_optional_id(row, 3)?,
                    manifest_id: read_id(row, 4)?,
                    reason: row.get(5)?,
                    created_at: row.get(6)?,
                })
            })
            .map_err(|e| CoreError::Storage(e.to_string()))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| CoreError::Storage(e.to_string()))?;

        Ok(checkpoints)
    }

    /// Delete a checkpoint
    pub fn delete_checkpoint(
        &self,
        checkpoint_id: ai_history_core::CheckpointId,
    ) -> CoreResult<()> {
        self.conn
            .execute(
                "DELETE FROM checkpoints WHERE id = ?1",
                params![checkpoint_id.to_string()],
            )
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(())
    }
}
