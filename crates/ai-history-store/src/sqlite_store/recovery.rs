use super::*;

impl SqliteStore {
    /// Get the active session ID, falling back to first session if not set
    pub fn get_active_session_id(&self) -> CoreResult<Option<SessionId>> {
        let mut stmt = self
            .conn
            .prepare("SELECT value FROM app_state WHERE key = 'active_session_id'")
            .map_err(|e| CoreError::Storage(e.to_string()))?;

        let result = stmt.query_row([], |row| read_id(row, 0));

        match result {
            Ok(value) => Ok(Some(value)),
            Err(rusqlite::Error::QueryReturnedNoRows) => {
                // Fall back to first session
                let sessions = self.list_sessions()?;
                Ok(sessions.first().map(|s| s.id))
            }
            Err(e) => Err(CoreError::Storage(e.to_string())),
        }
    }

    /// Set the active session ID
    pub fn set_active_session_id(&self, session_id: SessionId) -> CoreResult<()> {
        self.conn
            .execute(
                "INSERT OR REPLACE INTO app_state (key, value, updated_at)
             VALUES ('active_session_id', ?1, datetime('now'))",
                params![session_id.to_string()],
            )
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(())
    }

    /// Get the active branch ID for a session, falling back to "main" if not set
    pub fn get_active_branch_id(&self, session_id: SessionId) -> CoreResult<Option<BranchId>> {
        // First check if active branch is stored
        let mut stmt = self
            .conn
            .prepare("SELECT value FROM app_state WHERE key = ?1")
            .map_err(|e| CoreError::Storage(e.to_string()))?;

        let key = format!("active_branch_id:{}", session_id);
        let result = stmt.query_row(params![key], |row| read_id(row, 0));

        match result {
            Ok(value) => Ok(Some(value)),
            Err(rusqlite::Error::QueryReturnedNoRows) => {
                // Fall back to "main" branch
                let branches = self.list_branches(session_id)?;
                let main = branches.iter().find(|b| b.name == "main");
                Ok(main.map(|b| b.id))
            }
            Err(e) => Err(CoreError::Storage(e.to_string())),
        }
    }

    /// Set the active branch ID for a session
    pub fn set_active_branch_id(
        &self,
        session_id: SessionId,
        branch_id: BranchId,
    ) -> CoreResult<()> {
        let key = format!("active_branch_id:{}", session_id);
        self.conn
            .execute(
                "INSERT OR REPLACE INTO app_state (key, value, updated_at)
             VALUES (?1, ?2, datetime('now'))",
                params![key, branch_id.to_string()],
            )
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(())
    }

    /// Get the operation state for a session
    pub fn get_operation_state(&self, session_id: SessionId) -> CoreResult<Option<String>> {
        let mut stmt = self
            .conn
            .prepare("SELECT operation_state FROM sessions WHERE id = ?1")
            .map_err(|e| CoreError::Storage(e.to_string()))?;

        let result = stmt.query_row(params![session_id.to_string()], |row| {
            let value: String = row.get(0)?;
            Ok(value)
        });

        match result {
            Ok(value) => Ok(Some(value)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(CoreError::Storage(e.to_string())),
        }
    }

    /// Set the operation state for a session
    pub fn set_operation_state(&self, session_id: SessionId, state: &str) -> CoreResult<()> {
        self.conn.execute(
            "UPDATE sessions SET operation_state = ?1, updated_at = datetime('now') WHERE id = ?2",
            params![state, session_id.to_string()],
        ).map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(())
    }

    /// Find turns that are not finalized (have NULL finalized_at)
    pub fn find_incomplete_turns(&self, session_id: SessionId) -> CoreResult<Vec<TurnInfo>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, session_id, branch_id, parent_turn_id, actor, created_at, finalized_at
             FROM turns WHERE session_id = ?1 AND finalized_at IS NULL",
            )
            .map_err(|e| CoreError::Storage(e.to_string()))?;

        let turns = stmt
            .query_map(params![session_id.to_string()], |row| {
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
            .map_err(|e| CoreError::Storage(e.to_string()))?;

        let mut result = Vec::new();
        for turn in turns {
            result.push(turn.map_err(|e| CoreError::Storage(e.to_string()))?);
        }
        Ok(result)
    }

    /// Count events that are not associated with a finalized turn
    pub fn count_uncommitted_events(&self, session_id: SessionId) -> CoreResult<usize> {
        let count: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM events e
             LEFT JOIN turns t ON e.turn_id = t.id
             WHERE e.session_id = ?1 AND (t.finalized_at IS NULL OR t.id IS NULL)",
                params![session_id.to_string()],
                |row| row.get(0),
            )
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(count as usize)
    }

    /// Check if the store has any in-progress restore operations recorded
    pub fn has_incomplete_restore_operation(&self) -> CoreResult<bool> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM app_state WHERE key LIKE 'restore_operation:%' AND value = 'in_progress'",
            [],
            |row| row.get(0),
        ).map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(count > 0)
    }

    /// Record an in-progress restore operation
    pub fn begin_restore_operation(&self, restore_id: &str) -> CoreResult<()> {
        let key = format!("restore_operation:{}", restore_id);
        self.conn
            .execute(
                "INSERT OR REPLACE INTO app_state (key, value, updated_at)
             VALUES (?1, 'in_progress', datetime('now'))",
                params![key],
            )
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(())
    }

    /// Clear a restore operation record
    pub fn clear_restore_operation(&self, restore_id: &str) -> CoreResult<()> {
        let key = format!("restore_operation:{}", restore_id);
        self.conn
            .execute("DELETE FROM app_state WHERE key = ?1", params![key])
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(())
    }

    /// Detect all recovery states for a session
    pub fn detect_recovery_state(
        &self,
        session_id: SessionId,
    ) -> CoreResult<Vec<ai_history_core::recovery::RecoveryState>> {
        use ai_history_core::recovery::RecoveryDetector;

        let mut incomplete_transactions = Vec::new();
        let mut uncommitted_events_list = Vec::new();

        // Check for incomplete turns
        let incomplete_turns = self.find_incomplete_turns(session_id)?;
        for turn in &incomplete_turns {
            let info = RecoveryDetector::create_incomplete_transaction(
                &format!("turn:{}", turn.id),
                Some(&session_id.to_string()),
                Some(&turn.branch_id.to_string()),
            );
            incomplete_transactions.push(info);
        }

        // Check for uncommitted events
        let uncommitted_count = self.count_uncommitted_events(session_id)?;
        if uncommitted_count > 0 {
            // Find the first uncommitted sequence
            let first_uncommitted: Option<i64> = self
                .conn
                .query_row(
                    "SELECT MIN(e.sequence_num) FROM events e
                 LEFT JOIN turns t ON e.turn_id = t.id
                 WHERE e.session_id = ?1 AND (t.finalized_at IS NULL OR t.id IS NULL)",
                    params![session_id.to_string()],
                    |row| row.get(0),
                )
                .ok();

            let last_committed: Option<i64> = self
                .conn
                .query_row(
                    "SELECT MAX(e.sequence_num) FROM events e
                 INNER JOIN turns t ON e.turn_id = t.id
                 WHERE e.session_id = ?1 AND t.finalized_at IS NOT NULL",
                    params![session_id.to_string()],
                    |row| row.get(0),
                )
                .ok();

            if let (Some(first), Some(last)) = (first_uncommitted, last_committed) {
                let branches = self.list_branches(session_id)?;
                let branch_id = branches
                    .first()
                    .map(|b| b.id.to_string())
                    .unwrap_or_default();
                let info = RecoveryDetector::create_uncommitted_events(
                    &session_id.to_string(),
                    &branch_id,
                    first as u64,
                    last as u64,
                );
                uncommitted_events_list.push(info);
            }
        }

        let states = RecoveryDetector::detect_recovery_state(
            &incomplete_transactions,
            &[],
            &[],
            &uncommitted_events_list,
        );

        Ok(states)
    }
}
