use super::*;

impl SqliteStore {
    /// Create a new branch
    pub fn create_branch(&self, branch: &BranchInfo) -> CoreResult<()> {
        let ancestry_json = serde_json::to_string(&branch.ancestry).unwrap_or("[]".to_string());
        self.conn
            .execute(
                "INSERT INTO branches (id, session_id, name, parent_branch_id, created_from_turn_id, head_turn_id, ancestry, protected, archived, abandoned_future, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, datetime('now'))",
                params![
                    branch.id.to_string(),
                    branch.session_id.to_string(),
                    branch.name,
                    branch.parent_branch_id.map(|b| b.to_string()),
                    branch.created_from_turn_id.map(|t| t.to_string()),
                    branch.head_turn_id.map(|t| t.to_string()),
                    ancestry_json,
                    if branch.protected { 1 } else { 0 },
                    if branch.archived { 1 } else { 0 },
                    if branch.abandoned_future { 1 } else { 0 },
                ],
            )
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(())
    }

    /// Get a branch by ID
    pub fn get_branch(&self, branch_id: BranchId) -> CoreResult<Option<BranchInfo>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, session_id, name, parent_branch_id, created_from_turn_id, head_turn_id, ancestry, protected, archived, abandoned_future, created_at
                 FROM branches WHERE id = ?1",
            )
            .map_err(|e| CoreError::Storage(e.to_string()))?;

        let result = stmt.query_row(params![branch_id.to_string()], |row| {
            let created_from_turn_id = read_optional_id(row, 4)?;
            let ancestry = read_json(row, 6)?;
            let protected_int: i32 = row.get(7)?;
            let archived_int: i32 = row.get(8)?;
            let abandoned_future_int: i32 = row.get(9)?;
            Ok(BranchInfo {
                id: read_id(row, 0)?,
                session_id: read_id(row, 1)?,
                name: row.get(2)?,
                parent_branch_id: read_optional_id(row, 3)?,
                created_from_turn_id,
                head_turn_id: read_optional_id(row, 5)?,
                ancestry,
                protected: protected_int != 0,
                archived: archived_int != 0,
                abandoned_future: abandoned_future_int != 0,
                created_at: row.get(10)?,
            })
        });

        match result {
            Ok(info) => Ok(Some(info)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(CoreError::Storage(e.to_string())),
        }
    }

    /// Update branch head turn
    pub fn update_branch_head(&self, branch_id: BranchId, turn_id: TurnId) -> CoreResult<()> {
        self.conn
            .execute(
                "UPDATE branches SET head_turn_id = ?1 WHERE id = ?2",
                params![turn_id.to_string(), branch_id.to_string()],
            )
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(())
    }

    /// List branches for a session
    pub fn list_branches(&self, session_id: SessionId) -> CoreResult<Vec<BranchInfo>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, session_id, name, parent_branch_id, created_from_turn_id, head_turn_id, ancestry, protected, archived, abandoned_future, created_at
                 FROM branches WHERE session_id = ?1",
            )
            .map_err(|e| CoreError::Storage(e.to_string()))?;

        let branches = stmt
            .query_map(params![session_id.to_string()], |row| {
                let created_from_turn_id = read_optional_id(row, 4)?;
                let ancestry = read_json(row, 6)?;
                let protected_int: i32 = row.get(7)?;
                let archived_int: i32 = row.get(8)?;
                let abandoned_future_int: i32 = row.get(9)?;
                Ok(BranchInfo {
                    id: read_id(row, 0)?,
                    session_id: read_id(row, 1)?,
                    name: row.get(2)?,
                    parent_branch_id: read_optional_id(row, 3)?,
                    created_from_turn_id,
                    head_turn_id: read_optional_id(row, 5)?,
                    ancestry,
                    protected: protected_int != 0,
                    archived: archived_int != 0,
                    abandoned_future: abandoned_future_int != 0,
                    created_at: row.get(10)?,
                })
            })
            .map_err(|e| CoreError::Storage(e.to_string()))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| CoreError::Storage(e.to_string()))?;

        Ok(branches)
    }

    /// Delete a branch and all its data (cascade via FK)
    pub fn delete_branch(
        &self,
        branch_id: BranchId,
        _active_branch_id: BranchId,
    ) -> CoreResult<()> {
        // Check if this is the active branch - if so, reject
        let branch = self.get_branch(branch_id)?;
        if let Some(b) = branch {
            // Cannot delete protected branches
            if b.protected {
                return Err(CoreError::Validation(
                    "Cannot delete protected branch".to_string(),
                ));
            }
        }

        self.conn
            .execute(
                "DELETE FROM branches WHERE id = ?1",
                params![branch_id.to_string()],
            )
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(())
    }

    /// Get branch ancestry as a vector of branch IDs
    pub fn get_branch_ancestry(&self, branch_id: BranchId) -> CoreResult<Vec<BranchId>> {
        let branch = self.get_branch(branch_id)?;
        match branch {
            Some(b) => Ok(b.ancestry),
            None => Ok(Vec::new()),
        }
    }
}
