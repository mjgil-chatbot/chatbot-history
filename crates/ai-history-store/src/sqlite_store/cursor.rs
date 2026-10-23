use super::*;

impl SqliteStore {
    /// Get cursor position for a branch
    pub fn get_cursor(
        &self,
        session_id: SessionId,
        branch_id: BranchId,
    ) -> CoreResult<Option<TurnId>> {
        let mut stmt = self
            .conn
            .prepare("SELECT turn_id FROM cursor_position WHERE session_id = ?1 AND branch_id = ?2")
            .map_err(|e| CoreError::Storage(e.to_string()))?;

        let result = stmt.query_row(
            params![session_id.to_string(), branch_id.to_string()],
            |row| read_id(row, 0),
        );

        match result {
            Ok(turn_id) => Ok(Some(turn_id)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(CoreError::Storage(e.to_string())),
        }
    }

    /// Set cursor position for a branch
    pub fn set_cursor(
        &self,
        session_id: SessionId,
        branch_id: BranchId,
        turn_id: TurnId,
    ) -> CoreResult<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO cursor_position (session_id, branch_id, turn_id, updated_at)
             VALUES (?1, ?2, ?3, datetime('now'))",
            params![session_id.to_string(), branch_id.to_string(), turn_id.to_string()],
        ).map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(())
    }

    /// Get forward child turn ID for a turn (first child in sequence)
    pub fn get_turn_forward_child(&self, turn_id: TurnId) -> CoreResult<Option<TurnId>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id FROM turns WHERE parent_turn_id = ?1 ORDER BY created_at LIMIT 1")
            .map_err(|e| CoreError::Storage(e.to_string()))?;

        let result = stmt.query_row(params![turn_id.to_string()], |row| read_id(row, 0));

        match result {
            Ok(turn_id) => Ok(Some(turn_id)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(CoreError::Storage(e.to_string())),
        }
    }

    /// Get all child turn IDs for a turn (for ambiguous forward navigation)
    pub fn get_turn_forward_children(&self, turn_id: TurnId) -> CoreResult<Vec<TurnId>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id FROM turns WHERE parent_turn_id = ?1 ORDER BY created_at")
            .map_err(|e| CoreError::Storage(e.to_string()))?;

        let children = stmt
            .query_map(params![turn_id.to_string()], |row| read_id(row, 0))
            .map_err(|e| CoreError::Storage(e.to_string()))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| CoreError::Storage(e.to_string()))?;

        Ok(children)
    }
}
