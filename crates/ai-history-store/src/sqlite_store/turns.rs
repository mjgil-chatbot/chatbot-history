use super::*;

impl SqliteStore {
    /// Create a new turn
    pub fn create_turn(&self, turn: &TurnInfo) -> CoreResult<()> {
        self.conn
            .execute(
                "INSERT INTO turns (id, session_id, branch_id, parent_turn_id, actor, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, datetime('now'))",
                params![
                    turn.id.to_string(),
                    turn.session_id.to_string(),
                    turn.branch_id.to_string(),
                    turn.parent_turn_id.map(|t| t.to_string()),
                    turn.actor,
                ],
            )
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(())
    }

    /// Get a turn by ID
    pub fn get_turn(&self, turn_id: TurnId) -> CoreResult<Option<TurnInfo>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, session_id, branch_id, parent_turn_id, actor, created_at, finalized_at
                 FROM turns WHERE id = ?1",
            )
            .map_err(|e| CoreError::Storage(e.to_string()))?;

        let result = stmt.query_row(params![turn_id.to_string()], |row| {
            Ok(TurnInfo {
                id: read_id(row, 0)?,
                session_id: read_id(row, 1)?,
                branch_id: read_id(row, 2)?,
                parent_turn_id: read_optional_id(row, 3)?,
                actor: row.get(4)?,
                created_at: row.get(5)?,
                finalized_at: row.get(6)?,
            })
        });

        match result {
            Ok(info) => Ok(Some(info)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(CoreError::Storage(e.to_string())),
        }
    }

    /// Finalize a turn
    pub fn finalize_turn(&self, turn_id: TurnId) -> CoreResult<()> {
        self.conn
            .execute(
                "UPDATE turns SET finalized_at = datetime('now') WHERE id = ?1",
                params![turn_id.to_string()],
            )
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(())
    }

    /// Get all turns for a branch in order
    pub fn get_turns_for_branch(&self, branch_id: BranchId) -> CoreResult<Vec<TurnInfo>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, session_id, branch_id, parent_turn_id, actor, created_at, finalized_at
             FROM turns WHERE branch_id = ?1 ORDER BY created_at",
            )
            .map_err(|e| CoreError::Storage(e.to_string()))?;

        let turns = stmt
            .query_map(params![branch_id.to_string()], |row| {
                Ok(TurnInfo {
                    id: read_id(row, 0)?,
                    session_id: read_id(row, 1)?,
                    branch_id: read_id(row, 2)?,
                    parent_turn_id: read_optional_id(row, 3)?,
                    actor: row.get(4)?,
                    created_at: row.get(5)?,
                    finalized_at: row.get(6)?,
                })
            })
            .map_err(|e| CoreError::Storage(e.to_string()))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| CoreError::Storage(e.to_string()))?;

        Ok(turns)
    }
}
