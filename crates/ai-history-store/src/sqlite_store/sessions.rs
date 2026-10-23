use super::*;

impl SqliteStore {
    /// Create a new session
    pub fn create_session(&self, session_id: SessionId, workspace_root: &str) -> CoreResult<()> {
        let active_branch = ai_history_core::BranchId::new().to_string();
        self.conn
            .execute(
                "INSERT INTO sessions (id, title, active_branch, view_cursor, workspace_root, retention_config, project_identity, operation_state, created_at, updated_at, archival_state)
                 VALUES (?1, ?2, ?3, NULL, ?4, ?5, ?6, ?7, datetime('now'), datetime('now'), 0)",
                params![
                    session_id.to_string(),
                    "Untitled Session",
                    active_branch,
                    workspace_root,
                    "default",
                    "",
                    "active"
                ],
            )
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(())
    }

    /// Get a session by ID
    pub fn get_session(&self, session_id: SessionId) -> CoreResult<Option<SessionInfo>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, title, active_branch, view_cursor, workspace_root, retention_config, project_identity, operation_state, created_at, updated_at, archival_state FROM sessions WHERE id = ?1")
            .map_err(|e| CoreError::Storage(e.to_string()))?;

        let result = stmt.query_row(params![session_id.to_string()], |row| {
            let active_branch = read_id(row, 2)?;
            let view_cursor = read_optional_id(row, 3)?;
            let archival_state_int: i32 = row.get(10)?;
            Ok(SessionInfo {
                id: read_id(row, 0)?,
                title: row.get(1)?,
                active_branch,
                view_cursor,
                workspace_root: row.get(4)?,
                retention_config: row.get(5)?,
                project_identity: row.get(6)?,
                operation_state: row.get(7)?,
                created_at: row.get(8)?,
                updated_at: row.get(9)?,
                archival_state: archival_state_int != 0,
            })
        });

        match result {
            Ok(info) => Ok(Some(info)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(CoreError::Storage(e.to_string())),
        }
    }

    /// List all sessions
    pub fn list_sessions(&self) -> CoreResult<Vec<SessionInfo>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, title, active_branch, view_cursor, workspace_root, retention_config, project_identity, operation_state, created_at, updated_at, archival_state FROM sessions")
            .map_err(|e| CoreError::Storage(e.to_string()))?;

        let sessions = stmt
            .query_map([], |row| {
                let active_branch = read_id(row, 2)?;
                let view_cursor = read_optional_id(row, 3)?;
                let archival_state_int: i32 = row.get(10)?;
                Ok(SessionInfo {
                    id: read_id(row, 0)?,
                    title: row.get(1)?,
                    active_branch,
                    view_cursor,
                    workspace_root: row.get(4)?,
                    retention_config: row.get(5)?,
                    project_identity: row.get(6)?,
                    operation_state: row.get(7)?,
                    created_at: row.get(8)?,
                    updated_at: row.get(9)?,
                    archival_state: archival_state_int != 0,
                })
            })
            .map_err(|e| CoreError::Storage(e.to_string()))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| CoreError::Storage(e.to_string()))?;

        Ok(sessions)
    }

    /// Delete a session and all its data (cascade)
    pub fn delete_session(&self, session_id: SessionId) -> CoreResult<()> {
        self.conn
            .execute(
                "DELETE FROM sessions WHERE id = ?1",
                params![session_id.to_string()],
            )
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(())
    }

    /// Update session title
    pub fn update_session_title(&self, session_id: SessionId, title: &str) -> CoreResult<()> {
        self.conn
            .execute(
                "UPDATE sessions SET title = ?1, updated_at = datetime('now') WHERE id = ?2",
                params![title, session_id.to_string()],
            )
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(())
    }

    /// Update session view cursor
    pub fn update_session_cursor(&self, session_id: SessionId, cursor: TurnId) -> CoreResult<()> {
        self.conn
            .execute(
                "UPDATE sessions SET view_cursor = ?1, updated_at = datetime('now') WHERE id = ?2",
                params![cursor.to_string(), session_id.to_string()],
            )
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(())
    }

    /// Archive a session
    pub fn archive_session(&self, session_id: SessionId) -> CoreResult<()> {
        self.conn
            .execute(
                "UPDATE sessions SET archival_state = 1, updated_at = datetime('now') WHERE id = ?1",
                params![session_id.to_string()],
            )
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(())
    }
}
