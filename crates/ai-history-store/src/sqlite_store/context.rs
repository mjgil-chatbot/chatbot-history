use super::*;

impl SqliteStore {
    /// Persist a context snapshot for a turn (task 12)
    pub fn create_context_snapshot(&self, snapshot: &ContextSnapshotRecord) -> CoreResult<()> {
        self.conn
            .execute(
                "INSERT INTO context_snapshots (id, turn_id, snapshot_data, selected_files_count, retrieved_chunks_count, tool_outputs_count, summary_refs_count, memory_refs_count, rule_refs_count, system_prompt_hash, model_config_data, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                params![
                    snapshot.id,
                    snapshot.turn_id.to_string(),
                    snapshot.snapshot_data,
                    encode_count(snapshot.selected_files_count)?,
                    encode_count(snapshot.retrieved_chunks_count)?,
                    encode_count(snapshot.tool_outputs_count)?,
                    encode_count(snapshot.summary_refs_count)?,
                    encode_count(snapshot.memory_refs_count)?,
                    encode_count(snapshot.rule_refs_count)?,
                    snapshot.system_prompt_hash,
                    snapshot.model_config_data,
                    snapshot.created_at,
                ],
            )
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(())
    }

    /// Get context snapshots for a turn
    pub fn get_context_snapshots_for_turn(
        &self,
        turn_id: TurnId,
    ) -> CoreResult<Vec<ContextSnapshotRecord>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, turn_id, snapshot_data, selected_files_count, retrieved_chunks_count, tool_outputs_count, summary_refs_count, memory_refs_count, rule_refs_count, system_prompt_hash, model_config_data, created_at
             FROM context_snapshots WHERE turn_id = ?1 ORDER BY created_at"
        ).map_err(|e| CoreError::Storage(e.to_string()))?;

        let snapshots = stmt
            .query_map(params![turn_id.to_string()], |row| {
                Ok(ContextSnapshotRecord {
                    id: row.get(0)?,
                    turn_id: read_id(row, 1)?,
                    snapshot_data: row.get(2)?,
                    selected_files_count: read_nonnegative(row, 3)?,
                    retrieved_chunks_count: read_nonnegative(row, 4)?,
                    tool_outputs_count: read_nonnegative(row, 5)?,
                    summary_refs_count: read_nonnegative(row, 6)?,
                    memory_refs_count: read_nonnegative(row, 7)?,
                    rule_refs_count: read_nonnegative(row, 8)?,
                    system_prompt_hash: row.get(9)?,
                    model_config_data: row.get(10)?,
                    created_at: row.get(11)?,
                })
            })
            .map_err(|e| CoreError::Storage(e.to_string()))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| CoreError::Storage(e.to_string()))?;

        Ok(snapshots)
    }

    /// Get a context snapshot by ID
    pub fn get_context_snapshot(&self, id: &str) -> CoreResult<Option<ContextSnapshotRecord>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, turn_id, snapshot_data, selected_files_count, retrieved_chunks_count, tool_outputs_count, summary_refs_count, memory_refs_count, rule_refs_count, system_prompt_hash, model_config_data, created_at
             FROM context_snapshots WHERE id = ?1"
        ).map_err(|e| CoreError::Storage(e.to_string()))?;

        let result = stmt.query_row(params![id], |row| {
            Ok(ContextSnapshotRecord {
                id: row.get(0)?,
                turn_id: read_id(row, 1)?,
                snapshot_data: row.get(2)?,
                selected_files_count: read_nonnegative(row, 3)?,
                retrieved_chunks_count: read_nonnegative(row, 4)?,
                tool_outputs_count: read_nonnegative(row, 5)?,
                summary_refs_count: read_nonnegative(row, 6)?,
                memory_refs_count: read_nonnegative(row, 7)?,
                rule_refs_count: read_nonnegative(row, 8)?,
                system_prompt_hash: row.get(9)?,
                model_config_data: row.get(10)?,
                created_at: row.get(11)?,
            })
        });

        match result {
            Ok(snapshot) => Ok(Some(snapshot)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(CoreError::Storage(e.to_string())),
        }
    }

    /// Delete context snapshots for a turn
    pub fn delete_context_snapshots_for_turn(&self, turn_id: TurnId) -> CoreResult<()> {
        self.conn
            .execute(
                "DELETE FROM context_snapshots WHERE turn_id = ?1",
                params![turn_id.to_string()],
            )
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(())
    }

    /// List all context snapshots for a session (via turns)
    pub fn list_context_snapshots_for_session(
        &self,
        session_id: SessionId,
    ) -> CoreResult<Vec<ContextSnapshotRecord>> {
        let mut stmt = self.conn.prepare(
            "SELECT cs.id, cs.turn_id, cs.snapshot_data, cs.selected_files_count, cs.retrieved_chunks_count, cs.tool_outputs_count, cs.summary_refs_count, cs.memory_refs_count, cs.rule_refs_count, cs.system_prompt_hash, cs.model_config_data, cs.created_at
             FROM context_snapshots cs
             INNER JOIN turns t ON cs.turn_id = t.id
             WHERE t.session_id = ?1
             ORDER BY cs.created_at"
        ).map_err(|e| CoreError::Storage(e.to_string()))?;

        let snapshots = stmt
            .query_map(params![session_id.to_string()], |row| {
                Ok(ContextSnapshotRecord {
                    id: row.get(0)?,
                    turn_id: read_id(row, 1)?,
                    snapshot_data: row.get(2)?,
                    selected_files_count: read_nonnegative(row, 3)?,
                    retrieved_chunks_count: read_nonnegative(row, 4)?,
                    tool_outputs_count: read_nonnegative(row, 5)?,
                    summary_refs_count: read_nonnegative(row, 6)?,
                    memory_refs_count: read_nonnegative(row, 7)?,
                    rule_refs_count: read_nonnegative(row, 8)?,
                    system_prompt_hash: row.get(9)?,
                    model_config_data: row.get(10)?,
                    created_at: row.get(11)?,
                })
            })
            .map_err(|e| CoreError::Storage(e.to_string()))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| CoreError::Storage(e.to_string()))?;

        Ok(snapshots)
    }

    /// Get latest context snapshot for a turn (for reproducibility checks)
    pub fn get_latest_context_snapshot_for_turn(
        &self,
        turn_id: TurnId,
    ) -> CoreResult<Option<ContextSnapshotRecord>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, turn_id, snapshot_data, selected_files_count, retrieved_chunks_count, tool_outputs_count, summary_refs_count, memory_refs_count, rule_refs_count, system_prompt_hash, model_config_data, created_at
             FROM context_snapshots WHERE turn_id = ?1 ORDER BY created_at DESC LIMIT 1"
        ).map_err(|e| CoreError::Storage(e.to_string()))?;

        let result = stmt.query_row(params![turn_id.to_string()], |row| {
            Ok(ContextSnapshotRecord {
                id: row.get(0)?,
                turn_id: read_id(row, 1)?,
                snapshot_data: row.get(2)?,
                selected_files_count: read_nonnegative(row, 3)?,
                retrieved_chunks_count: read_nonnegative(row, 4)?,
                tool_outputs_count: read_nonnegative(row, 5)?,
                summary_refs_count: read_nonnegative(row, 6)?,
                memory_refs_count: read_nonnegative(row, 7)?,
                rule_refs_count: read_nonnegative(row, 8)?,
                system_prompt_hash: row.get(9)?,
                model_config_data: row.get(10)?,
                created_at: row.get(11)?,
            })
        });

        match result {
            Ok(snapshot) => Ok(Some(snapshot)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(CoreError::Storage(e.to_string())),
        }
    }
}
