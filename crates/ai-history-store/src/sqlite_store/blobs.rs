use super::*;

impl BlobStore for SqliteStore {
    fn write_blob(&mut self, hash: &[u8], data: &[u8]) -> CoreResult<()> {
        let hash_hex = hex::encode(hash);
        let size = i64::try_from(data.len()).map_err(|_| {
            CoreError::Storage("blob size exceeds sqlite integer range".to_string())
        })?;
        self.conn
            .execute(
                "INSERT OR REPLACE INTO blobs (id, session_id, hash, size, content, created_at)
                 VALUES (lower(hex(randomblob(16))), NULL, ?1, ?2, ?3, datetime('now'))",
                params![hash_hex, size, data],
            )
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(())
    }

    fn read_blob(&self, hash: &[u8]) -> CoreResult<Option<Vec<u8>>> {
        let hash_hex = hex::encode(hash);
        let mut stmt = self
            .conn
            .prepare("SELECT content FROM blobs WHERE hash = ?1")
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        let result = stmt.query_row(params![hash_hex], |row| Ok(row.get::<_, Vec<u8>>(0)?));
        match result {
            Ok(data) => Ok(Some(data)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(CoreError::Storage(e.to_string())),
        }
    }

    fn has_blob(&self, hash: &[u8]) -> bool {
        let hash_hex = hex::encode(hash);
        let mut stmt = match self.conn.prepare("SELECT 1 FROM blobs WHERE hash = ?1") {
            Ok(stmt) => stmt,
            Err(_) => return false,
        };
        stmt.query_row(params![hash_hex], |_| Ok(())).is_ok()
    }

    fn delete_blob(&mut self, hash: &[u8]) -> CoreResult<()> {
        let hash_hex = hex::encode(hash);
        self.conn
            .execute("DELETE FROM blobs WHERE hash = ?1", params![hash_hex])
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(())
    }

    fn list_blobs(&self, session_id: SessionId) -> CoreResult<Vec<crate::traits::BlobInfo>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, hash, size, created_at FROM blobs WHERE session_id = ?1")
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        let blobs = stmt
            .query_map(params![session_id.to_string()], |row| {
                Ok(crate::traits::BlobInfo {
                    id: row.get(0)?,
                    hash: row.get(1)?,
                    size: read_nonnegative(row, 2)?,
                    created_at: row.get(3)?,
                })
            })
            .map_err(|e| CoreError::Storage(e.to_string()))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(blobs)
    }
}
