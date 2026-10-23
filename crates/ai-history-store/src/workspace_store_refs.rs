use super::*;

impl HistoryStore {
    pub(super) fn record_manifest_blob_refs(
        &self,
        manifest_id: ManifestId,
        manifest_data: &str,
    ) -> CoreResult<()> {
        let hashes = extract_manifest_blob_hashes(manifest_data)?;
        let transaction = self.inner.transaction()?;
        let conn = self.inner.connection();
        conn.execute(
            "DELETE FROM blob_refs WHERE owner_kind = 'manifest' AND owner_id = ?1",
            [manifest_id.to_string()],
        )
        .map_err(storage_err)?;
        for hash in hashes {
            conn.execute(
                "INSERT OR IGNORE INTO blob_refs (owner_kind, owner_id, hash, ref_kind, created_at)
                 VALUES ('manifest', ?1, ?2, 'entry', datetime('now'))",
                params![manifest_id.to_string(), hash],
            )
            .map_err(storage_err)?;
        }
        transaction.commit()
    }

    pub(super) fn rebuild_manifest_blob_refs(&self) -> CoreResult<()> {
        let transaction = self.inner.transaction()?;
        let conn = self.inner.connection();
        let mut stmt = conn
            .prepare("SELECT id, manifest_data FROM manifests")
            .map_err(storage_err)?;
        let manifests = collect_mapped_rows(
            stmt.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(storage_err)?,
        )?;
        drop(stmt);
        // Validate every source record before replacing any derived references.
        for (_, data) in &manifests {
            extract_manifest_blob_hashes(data)?;
        }
        conn.execute("DELETE FROM blob_refs WHERE owner_kind = 'manifest'", [])
            .map_err(storage_err)?;
        for (id, data) in manifests {
            self.record_manifest_blob_refs(
                id.parse()
                    .map_err(|_| CoreError::Storage("invalid manifest id".into()))?,
                &data,
            )?;
        }
        transaction.commit()
    }

    pub(super) fn live_manifest_hashes(
        &self,
        conn: &Connection,
    ) -> CoreResult<std::collections::HashSet<String>> {
        let mut stmt = conn.prepare(
            "SELECT DISTINCT r.hash FROM blob_refs r INNER JOIN manifests m ON m.id = r.owner_id
             WHERE r.owner_kind = 'manifest'",
        ).map_err(storage_err)?;
        let hashes = collect_mapped_rows(
            stmt.query_map([], |row| row.get::<_, String>(0))
                .map_err(storage_err)?,
        )?;
        Ok(hashes.into_iter().collect())
    }

    pub(super) fn validate_object_deletion_path(
        &self,
        hash: &str,
        raw_path: &str,
    ) -> CoreResult<PathBuf> {
        // Metadata must name precisely this content key, never an arbitrary file.
        ai_history_core::ContentHash::from_hex(hash)
            .map_err(|e| CoreError::Storage(format!("invalid object hash: {}", e)))?;
        let expected = self.object_path_for_hash(hash);
        let path = PathBuf::from(raw_path);
        if path != expected {
            return Err(CoreError::Storage(
                "object metadata points outside its content key".into(),
            ));
        }
        if path.exists() {
            let root = fs::canonicalize(self.object_store_dir())
                .map_err(|e| CoreError::Storage(e.to_string()))?;
            let canonical =
                fs::canonicalize(&path).map_err(|e| CoreError::Storage(e.to_string()))?;
            if !canonical.starts_with(root) {
                return Err(CoreError::Storage(
                    "object path escapes the object store".into(),
                ));
            }
        }
        Ok(path)
    }
}
