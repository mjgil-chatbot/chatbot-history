use super::*;

/// One persisted event row including storage metadata that cannot be rebuilt
/// from the serialized event payload alone.
#[derive(Debug, Clone)]
pub struct EventRow {
    pub sequence_num: u64,
    pub branch_id: String,
    pub event_type: String,
    pub event_data: String,
    pub actor: String,
    pub checksum: String,
    pub created_at: String,
    pub causation_id: Option<String>,
    pub correlation_id: Option<String>,
    pub turn_id: Option<String>,
}

/// One persisted blob row including its binary content.
#[derive(Debug, Clone)]
pub struct BlobRow {
    pub id: String,
    pub session_id: Option<String>,
    pub hash: String,
    pub size: u64,
    pub content: Vec<u8>,
    pub created_at: String,
}

impl SqliteStore {
    /// Return raw event rows for a session ordered by sequence number.
    pub fn list_event_rows(&self, session_id: SessionId) -> CoreResult<Vec<EventRow>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT sequence_num, branch_id, event_type, event_data, actor, checksum, created_at,
                        causation_id, correlation_id, turn_id
                 FROM events WHERE session_id = ?1 ORDER BY sequence_num",
            )
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map(params![session_id.to_string()], |row| {
                Ok(EventRow {
                    sequence_num: read_nonnegative(row, 0)?,
                    branch_id: row.get(1)?,
                    event_type: row.get(2)?,
                    event_data: row.get(3)?,
                    actor: row.get(4)?,
                    checksum: row.get(5)?,
                    created_at: row.get(6)?,
                    causation_id: row.get(7)?,
                    correlation_id: row.get(8)?,
                    turn_id: row.get(9)?,
                })
            })
            .map_err(|e| CoreError::Storage(e.to_string()))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(rows)
    }

    /// Return every blob row with its content.
    pub fn list_blob_rows(&self) -> CoreResult<Vec<BlobRow>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, session_id, hash, size, content, created_at FROM blobs ORDER BY created_at")
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map([], |row| {
                Ok(BlobRow {
                    id: row.get(0)?,
                    session_id: row.get(1)?,
                    hash: row.get(2)?,
                    size: read_nonnegative(row, 3)?,
                    content: row.get(4)?,
                    created_at: row.get(5)?,
                })
            })
            .map_err(|e| CoreError::Storage(e.to_string()))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(rows)
    }

    /// Return every manifest belonging to a session.
    pub fn list_manifests(&self, session_id: SessionId) -> CoreResult<Vec<ManifestInfo>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, session_id, checkpoint_id, manifest_data, created_at
                 FROM manifests WHERE session_id = ?1 ORDER BY created_at",
            )
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map(params![session_id.to_string()], |row| {
                Ok(ManifestInfo {
                    id: read_id(row, 0)?,
                    session_id: read_id(row, 1)?,
                    checkpoint_id: read_id(row, 2)?,
                    manifest_data: row.get(3)?,
                    created_at: row.get(4)?,
                })
            })
            .map_err(|e| CoreError::Storage(e.to_string()))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(rows)
    }

    /// Insert a raw event row with its original sequence number and metadata
    /// (used by import so the original ordering and checksums are preserved).
    pub fn insert_event_row(&self, session_id: SessionId, row: &EventRow) -> CoreResult<()> {
        let sequence = i64::try_from(row.sequence_num)
            .map_err(|_| CoreError::InvalidSequence("sequence out of range".into()))?;
        self.conn
            .execute(
                "INSERT INTO events (session_id, branch_id, sequence_num, event_type, event_data,
                                     actor, checksum, created_at, causation_id, correlation_id, turn_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    session_id.to_string(),
                    row.branch_id,
                    sequence,
                    row.event_type,
                    row.event_data,
                    row.actor,
                    row.checksum,
                    row.created_at,
                    row.causation_id,
                    row.correlation_id,
                    row.turn_id,
                ],
            )
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(())
    }

    /// Insert a blob row preserving its original hash and content.
    pub fn insert_blob_row(&self, row: &BlobRow) -> CoreResult<()> {
        let size = i64::try_from(row.content.len())
            .map_err(|_| CoreError::Storage("blob size exceeds sqlite range".into()))?;
        self.conn
            .execute(
                "INSERT OR REPLACE INTO blobs (id, session_id, hash, size, content, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    row.id,
                    row.session_id,
                    row.hash,
                    size,
                    row.content,
                    row.created_at,
                ],
            )
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(())
    }
}
