use super::*;

impl SqliteStore {
    /// Get events for a branch
    pub fn get_branch_events(
        &self,
        session_id: SessionId,
        branch_id: ai_history_core::BranchId,
    ) -> CoreResult<Vec<Event>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT event_data FROM events
                 WHERE session_id = ?1 AND branch_id = ?2
                 ORDER BY sequence_num",
            )
            .map_err(|e| CoreError::Storage(e.to_string()))?;

        let events = stmt
            .query_map(
                params![session_id.to_string(), branch_id.to_string()],
                |row| {
                    let event_data: String = row.get(0)?;
                    Ok(event_data)
                },
            )
            .map_err(|e| CoreError::Storage(e.to_string()))?
            .map(|data| {
                let data = data.map_err(|error| CoreError::Storage(error.to_string()))?;
                serde_json::from_str::<Event>(&data)
                    .map_err(|error| CoreError::Serialization(error.to_string()))
            })
            .collect::<CoreResult<Vec<_>>>()?;

        Ok(events)
    }

    /// Get events since sequence number
    pub fn get_events_since(&self, session_id: SessionId, since: u64) -> CoreResult<Vec<Event>> {
        let Ok(since) = i64::try_from(since) else {
            return Ok(Vec::new());
        };
        let mut stmt = self
            .conn
            .prepare(
                "SELECT event_data FROM events
                 WHERE session_id = ?1 AND sequence_num > ?2
                 ORDER BY sequence_num",
            )
            .map_err(|e| CoreError::Storage(e.to_string()))?;

        let events = stmt
            .query_map(params![session_id.to_string(), since], |row| {
                let event_data: String = row.get(0)?;
                Ok(event_data)
            })
            .map_err(|e| CoreError::Storage(e.to_string()))?
            .map(|data| {
                let data = data.map_err(|error| CoreError::Storage(error.to_string()))?;
                serde_json::from_str::<Event>(&data)
                    .map_err(|error| CoreError::Serialization(error.to_string()))
            })
            .collect::<CoreResult<Vec<_>>>()?;

        Ok(events)
    }

    /// Append events to the store with proper sequence numbers
    pub fn append_events(
        &self,
        session_id: SessionId,
        branch_id: ai_history_core::BranchId,
        events: &[Event],
    ) -> CoreResult<()> {
        // Use a transaction to ensure atomic sequence assignment
        let tx = self.transaction()?;

        for event in events {
            let event_data = serde_json::to_string(event)
                .map_err(|e| CoreError::Serialization(e.to_string()))?;
            let event_type = event.event_type();
            let checksum = event.checksum();

            // Get next sequence number within transaction for atomicity
            let previous_seq: i64 = self
                .conn
                .query_row(
                    "SELECT COALESCE(MAX(sequence_num), -1) FROM events WHERE session_id = ?1",
                    params![session_id.to_string()],
                    |row| row.get(0),
                )
                .map_err(|error| CoreError::Storage(error.to_string()))?;

            let sequence_num = previous_seq.checked_add(1).ok_or_else(|| {
                CoreError::InvalidSequence("event sequence exceeds SQLite integer range".into())
            })?;

            // Enforce monotonic sequence using invariant
            if sequence_num <= previous_seq {
                return Err(CoreError::InvalidSequence(format!(
                    "Sequence {} is not greater than previous {}",
                    sequence_num, previous_seq
                )));
            }

            self.conn
                .execute(
                    "INSERT INTO events (session_id, branch_id, sequence_num, event_type, event_data, actor, checksum, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, datetime('now'))",
                    params![
                        session_id.to_string(),
                        branch_id.to_string(),
                        sequence_num,
                        event_type,
                        event_data,
                        "system",
                        checksum,
                    ],
                )
                .map_err(|e| CoreError::Storage(e.to_string()))?;
        }

        tx.commit()
    }

    /// Get events for a session
    pub fn get_events(&self, session_id: SessionId) -> CoreResult<Vec<Event>> {
        let mut stmt = self
            .conn
            .prepare("SELECT event_data FROM events WHERE session_id = ?1 ORDER BY sequence_num")
            .map_err(|e| CoreError::Storage(e.to_string()))?;

        let events = stmt
            .query_map(params![session_id.to_string()], |row| {
                let event_data: String = row.get(0)?;
                Ok(event_data)
            })
            .map_err(|e| CoreError::Storage(e.to_string()))?
            .map(|data| {
                let data = data.map_err(|error| CoreError::Storage(error.to_string()))?;
                serde_json::from_str::<Event>(&data)
                    .map_err(|error| CoreError::Serialization(error.to_string()))
            })
            .collect::<CoreResult<Vec<_>>>()?;

        Ok(events)
    }
}
