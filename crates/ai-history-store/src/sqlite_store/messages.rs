use super::*;

impl SqliteStore {
    /// Persist a message record (first-class message for task 27)
    pub fn create_message(&self, message: &crate::MessageRecord) -> CoreResult<()> {
        let metadata_json =
            serde_json::to_string(&message.metadata).unwrap_or_else(|_| "{}".to_string());

        self.conn
            .execute(
                "INSERT INTO messages (id, turn_id, message_type, role, content, metadata, sequence_num, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    message.id.to_string(),
                    message.turn_id.to_string(),
                    message.message_type,
                    message.role,
                    message.content,
                    metadata_json,
                    encode_sequence(message.sequence_num)?,
                    message.created_at,
                ],
            )
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(())
    }

    /// Get all messages for a turn, ordered by sequence number
    pub fn get_messages_for_turn(&self, turn_id: TurnId) -> CoreResult<Vec<crate::MessageRecord>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, turn_id, message_type, role, content, metadata, sequence_num, created_at
             FROM messages WHERE turn_id = ?1 ORDER BY sequence_num"
        ).map_err(|e| CoreError::Storage(e.to_string()))?;

        let messages = stmt
            .query_map(params![turn_id.to_string()], |row| {
                let metadata = read_json(row, 5)?;

                Ok(crate::MessageRecord {
                    id: read_id(row, 0)?,
                    turn_id: read_id(row, 1)?,
                    message_type: row.get(2)?,
                    role: row.get(3)?,
                    content: row.get(4)?,
                    metadata,
                    sequence_num: read_nonnegative(row, 6)?,
                    created_at: row.get(7)?,
                })
            })
            .map_err(|e| CoreError::Storage(e.to_string()))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| CoreError::Storage(e.to_string()))?;

        Ok(messages)
    }

    /// Get message by ID
    pub fn get_message(&self, message_id: &str) -> CoreResult<Option<crate::MessageRecord>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, turn_id, message_type, role, content, metadata, sequence_num, created_at
             FROM messages WHERE id = ?1"
        ).map_err(|e| CoreError::Storage(e.to_string()))?;

        let result = stmt.query_row(params![message_id], |row| {
            let metadata = read_json(row, 5)?;

            Ok(crate::MessageRecord {
                id: read_id(row, 0)?,
                turn_id: read_id(row, 1)?,
                message_type: row.get(2)?,
                role: row.get(3)?,
                content: row.get(4)?,
                metadata,
                sequence_num: read_nonnegative(row, 6)?,
                created_at: row.get(7)?,
            })
        });

        match result {
            Ok(msg) => Ok(Some(msg)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(CoreError::Storage(e.to_string())),
        }
    }

    /// Delete all messages for a turn
    pub fn delete_messages_for_turn(&self, turn_id: TurnId) -> CoreResult<()> {
        self.conn
            .execute(
                "DELETE FROM messages WHERE turn_id = ?1",
                params![turn_id.to_string()],
            )
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(())
    }
}
