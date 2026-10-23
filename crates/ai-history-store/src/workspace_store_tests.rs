use super::HistoryStore;
use crate::{BlobStore, CheckpointInfo, ManifestInfo};
use ai_history_core::{BranchId, CheckpointId, ContentHash, ManifestId, SessionId, TurnId};
use rusqlite::Connection;

fn create_store() -> (HistoryStore, tempfile::TempDir) {
    let temp = tempfile::tempdir().unwrap();
    let store = HistoryStore::open(temp.path().join("store.db")).unwrap();
    (store, temp)
}

fn seed_session(store: &mut HistoryStore) -> (SessionId, BranchId, CheckpointId, ManifestId) {
    let session_id = SessionId::new();
    let branch_id = BranchId::new();
    let checkpoint_id = CheckpointId::new();
    let manifest_id = ManifestId::new();
    store.create_session(session_id, "/tmp").unwrap();
    store
        .create_branch(&crate::BranchInfo {
            id: branch_id,
            session_id,
            name: "main".to_string(),
            parent_branch_id: None,
            created_from_turn_id: None,
            head_turn_id: None,
            ancestry: Vec::new(),
            protected: false,
            archived: false,
            abandoned_future: false,
            created_at: "2026-05-21T00:00:00Z".to_string(),
        })
        .unwrap();
    store
        .create_turn(&crate::TurnInfo {
            id: TurnId::new(),
            session_id,
            branch_id,
            parent_turn_id: None,
            actor: "User".to_string(),
            created_at: "2026-05-21T00:00:00Z".to_string(),
            finalized_at: None,
        })
        .unwrap();
    store
        .create_checkpoint(&CheckpointInfo {
            id: checkpoint_id,
            session_id,
            branch_id,
            turn_id: None,
            manifest_id,
            reason: "test".to_string(),
            created_at: "2026-05-21T00:00:00Z".to_string(),
        })
        .unwrap();
    (session_id, branch_id, checkpoint_id, manifest_id)
}

#[test]
fn write_blob_externalizes_content_and_tracks_metadata() {
    let (mut store, _temp) = create_store();
    let contents = b"hello blob";
    let hash = ContentHash::new(contents);

    store.write_blob(hash.as_bytes(), contents).unwrap();

    let quota = store.quota_report().unwrap();
    assert_eq!(quota.object_count, 1);
    assert_eq!(quota.inline_blob_count, 0);
    assert_eq!(
        store.read_blob(hash.as_bytes()).unwrap().as_deref(),
        Some(contents.as_slice())
    );
    assert!(store.object_path_for_hash(&hash.to_hex()).is_file());
}

#[test]
fn write_blob_migrates_matching_inline_blob() {
    let (mut store, _temp) = create_store();
    let contents = b"legacy inline blob";
    let hash_hex = ContentHash::new(contents).to_hex();
    Connection::open(store.db_path())
        .unwrap()
        .execute(
            "INSERT INTO blobs (id, session_id, hash, size, content, created_at)
             VALUES ('legacy', NULL, ?1, ?2, ?3, datetime('now'))",
            rusqlite::params![hash_hex, contents.len() as i64, contents],
        )
        .unwrap();

    store
        .write_blob(ContentHash::new(contents).as_bytes(), contents)
        .unwrap();

    let quota = store.quota_report().unwrap();
    assert_eq!(quota.inline_blob_count, 0);
    assert_eq!(quota.object_count, 1);
}

#[test]
fn metadata_snapshot_omits_inline_blob_content() {
    let (mut store, temp) = create_store();
    let contents = b"checkpoint payload";
    let hash = ContentHash::new(contents);
    let (session_id, _branch_id, checkpoint_id, manifest_id) = seed_session(&mut store);
    store.write_blob(hash.as_bytes(), contents).unwrap();
    store
        .create_manifest(&ManifestInfo {
            id: manifest_id,
            session_id,
            checkpoint_id,
            manifest_data: format!(
                "{{\"entries\":{{\"file.txt\":{{\"blob_hash\":\"{}\"}}}}}}",
                hash.to_hex()
            ),
            created_at: "2026-05-21T00:00:00Z".to_string(),
        })
        .unwrap();

    let snapshot_path = temp.path().join("backup.db");
    store.write_metadata_snapshot(&snapshot_path).unwrap();
    let snapshot = HistoryStore::open(&snapshot_path).unwrap();
    let quota = snapshot.quota_report().unwrap();
    assert_eq!(quota.inline_blob_count, 0);
    assert_eq!(quota.object_count, 1);
    assert_eq!(
        snapshot.read_blob(hash.as_bytes()).unwrap().as_deref(),
        Some(contents.as_slice())
    );
}

#[test]
fn quota_enforcement_rejects_new_blob_over_limit() {
    let (mut store, _temp) = create_store();
    store.set_max_total_blob_bytes(4).unwrap();

    let contents = b"too large";
    let error = store
        .write_blob(ContentHash::new(contents).as_bytes(), contents)
        .unwrap_err();

    assert!(error.to_string().contains("blob quota exceeded"));
}

#[test]
fn quota_usage_survives_reopen_migration_and_other_writers() {
    let (mut store, _temp) = create_store();
    store.set_max_total_blob_bytes(8).unwrap();
    store
        .write_blob(ContentHash::new(b"1234").as_bytes(), b"1234")
        .unwrap();

    // Simulate a pre-counter database, then verify the one-time initialization.
    let conn = Connection::open(store.db_path()).unwrap();
    conn.execute_batch(
        "DROP TRIGGER blob_usage_insert; DROP TRIGGER blob_usage_delete;
        DROP TRIGGER blob_usage_update; DROP TABLE blob_usage;",
    )
    .unwrap();
    let mut second = HistoryStore::open(store.db_path()).unwrap();
    assert_eq!(second.quota_report().unwrap().stored_bytes, 4);
    second
        .write_blob(ContentHash::new(b"5678").as_bytes(), b"5678")
        .unwrap();
    assert_eq!(store.quota_report().unwrap().stored_bytes, 8);
    assert!(store
        .write_blob(ContentHash::new(b"9").as_bytes(), b"9")
        .is_err());
    // Deduplicated writes neither consume quota nor fail at the limit.
    store
        .write_blob(ContentHash::new(b"1234").as_bytes(), b"1234")
        .unwrap();
    second
        .delete_blob(ContentHash::new(b"5678").as_bytes())
        .unwrap();
    assert_eq!(store.quota_report().unwrap().stored_bytes, 4);
    store
        .write_blob(ContentHash::new(b"9").as_bytes(), b"9")
        .unwrap();
    assert_eq!(
        HistoryStore::open(store.db_path())
            .unwrap()
            .quota_report()
            .unwrap()
            .stored_bytes,
        5
    );
}

#[test]
fn quota_usage_tracks_object_replacement_and_size_updates() {
    let (mut store, _temp) = create_store();
    let hash = ContentHash::new(b"1234");
    store.write_blob(hash.as_bytes(), b"1234").unwrap();
    let conn = store.metadata_connection().unwrap();
    conn.execute(
        "UPDATE blob_objects SET stored_size = 6 WHERE hash = ?1",
        [hash.to_hex()],
    )
    .unwrap();
    assert_eq!(store.quota_report().unwrap().stored_bytes, 6);
    conn.execute("INSERT OR REPLACE INTO blob_objects
        SELECT hash, codec, logical_size, 4, path, created_at, last_verified_at FROM blob_objects WHERE hash = ?1",
        [hash.to_hex()]).unwrap();
    assert_eq!(store.quota_report().unwrap().stored_bytes, 4);
}

#[test]
fn concurrent_blob_writers_share_one_quota_budget() {
    let (first, _temp) = create_store();
    first.set_max_total_blob_bytes(4).unwrap();
    let second = HistoryStore::open(first.db_path()).unwrap();
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
    let handles: Vec<_> = [(first, b"1234"), (second, b"5678")]
        .into_iter()
        .map(|(mut store, contents)| {
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                barrier.wait();
                store.write_blob(ContentHash::new(contents).as_bytes(), contents)
            })
        })
        .collect();
    let results: Vec<_> = handles
        .into_iter()
        .map(|handle| handle.join().unwrap())
        .collect();
    assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
    assert!(results
        .iter()
        .filter_map(|result| result.as_ref().err())
        .all(|error| error.to_string().contains("blob quota exceeded")));
}

#[test]
fn garbage_collect_objects_removes_unreferenced_rows_and_files() {
    let (mut store, _temp) = create_store();
    let contents = b"orphan";
    let hash = ContentHash::new(contents);
    let (session_id, _branch_id, checkpoint_id, manifest_id) = seed_session(&mut store);
    store.write_blob(hash.as_bytes(), contents).unwrap();
    store
        .create_manifest(&ManifestInfo {
            id: manifest_id,
            session_id,
            checkpoint_id,
            manifest_data: format!(
                "{{\"entries\":{{\"file.txt\":{{\"blob_hash\":\"{}\"}}}}}}",
                hash.to_hex()
            ),
            created_at: "2026-05-21T00:00:00Z".to_string(),
        })
        .unwrap();
    let path = store.object_path_for_hash(&hash.to_hex());
    assert!(path.is_file());
    store.delete_checkpoint(checkpoint_id).unwrap();
    Connection::open(store.db_path())
        .unwrap()
        .execute(
            "INSERT INTO store_settings (key, value, updated_at)
             VALUES ('fresh_write_grace_hours', '0', datetime('now'))
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
            [],
        )
        .unwrap();

    let report = store.garbage_collect_objects(true).unwrap();

    assert_eq!(report.deleted_rows, 1);
    assert!(!path.exists());
}

fn referenced_object(store: &mut HistoryStore, canonical_array: bool) -> (ContentHash, ManifestId) {
    let (session, _, checkpoint, manifest) = seed_session(store);
    let contents = b"live referenced payload";
    let hash = ContentHash::new(contents);
    store.write_blob(hash.as_bytes(), contents).unwrap();
    let reference = if canonical_array {
        serde_json::to_value(hash).unwrap()
    } else {
        serde_json::json!(hash.to_hex())
    };
    store
        .create_manifest(&ManifestInfo {
            id: manifest,
            session_id: session,
            checkpoint_id: checkpoint,
            manifest_data: serde_json::json!({"entries":{"file.txt":{"blob_hash":reference}}})
                .to_string(),
            created_at: "2026-10-25T00:00:00Z".into(),
        })
        .unwrap();
    store.set_setting("fresh_write_grace_hours", "0").unwrap();
    (hash, manifest)
}

#[test]
fn canonical_content_hash_array_references_survive_object_gc() {
    let (mut store, _temporary) = create_store();
    let (hash, _) = referenced_object(&mut store, true);
    let result = store.garbage_collect_objects(true).unwrap();
    assert_eq!(result.deleted_rows, 0);
    assert_eq!(
        store.read_blob(hash.as_bytes()).unwrap().as_deref(),
        Some(b"live referenced payload".as_slice())
    );
}

#[test]
fn malformed_manifest_aborts_gc_without_losing_refs_or_bytes() {
    let (mut store, _temporary) = create_store();
    let (hash, manifest) = referenced_object(&mut store, false);
    let conn = store.metadata_connection().unwrap();
    conn.execute(
        "UPDATE manifests SET manifest_data='{' WHERE id=?1",
        [manifest.to_string()],
    )
    .unwrap();
    assert!(store.garbage_collect_objects(true).is_err());
    let refs: i64 = conn
        .query_row("SELECT COUNT(*) FROM blob_refs", [], |r| r.get(0))
        .unwrap();
    assert_eq!(refs, 1);
    assert_eq!(
        store.read_blob(hash.as_bytes()).unwrap().as_deref(),
        Some(b"live referenced payload".as_slice())
    );
}

#[test]
fn reference_rebuild_failure_rolls_back_derived_rows() {
    let (mut store, _temporary) = create_store();
    let (hash, _) = referenced_object(&mut store, false);
    let conn = store.metadata_connection().unwrap();
    conn.execute_batch("CREATE TRIGGER reject_refs BEFORE INSERT ON blob_refs BEGIN SELECT RAISE(ABORT,'fixture ref failure'); END;").unwrap();
    assert!(store.garbage_collect_objects(false).is_err());
    let refs: i64 = conn
        .query_row("SELECT COUNT(*) FROM blob_refs", [], |r| r.get(0))
        .unwrap();
    assert_eq!(refs, 1);
    conn.execute_batch("DROP TRIGGER reject_refs").unwrap();
    assert_eq!(store.garbage_collect_objects(true).unwrap().deleted_rows, 0);
    assert_eq!(
        store.read_blob(hash.as_bytes()).unwrap().as_deref(),
        Some(b"live referenced payload".as_slice())
    );
}

#[test]
fn missing_and_corrupt_objects_are_reported_without_false_presence() {
    let (mut store, _temporary) = create_store();
    let (hash, _) = referenced_object(&mut store, false);
    let path = store.object_path_for_hash(&hash.to_hex());
    std::fs::remove_file(&path).unwrap();
    assert!(store.read_blob(hash.as_bytes()).is_err());
    assert!(!store.has_blob(hash.as_bytes()));
    assert!(store.garbage_collect_objects(true).is_err());
    std::fs::write(&path, b"corrupt payload").unwrap();
    assert!(store.read_blob(hash.as_bytes()).is_err());
    assert!(!store.has_blob(hash.as_bytes()));
    assert!(store
        .write_blob(hash.as_bytes(), b"live referenced payload")
        .is_err());
    std::fs::write(&path, b"live referenced payload").unwrap();
    store
        .write_blob(hash.as_bytes(), b"live referenced payload")
        .unwrap();
    assert!(store.has_blob(hash.as_bytes()));
    assert_eq!(store.quota_report().unwrap().object_count, 1);
}

#[test]
fn gc_rejects_metadata_pointing_outside_the_object_store() {
    let (mut store, temporary) = create_store();
    let hash = ContentHash::new(b"orphan");
    store.write_blob(hash.as_bytes(), b"orphan").unwrap();
    let sentinel = temporary.path().join("outside-object-store.bin");
    std::fs::write(&sentinel, b"keep this file").unwrap();
    let conn = store.metadata_connection().unwrap();
    conn.execute(
        "UPDATE blob_objects SET path=?1",
        [sentinel.display().to_string()],
    )
    .unwrap();
    store.set_setting("fresh_write_grace_hours", "0").unwrap();
    assert!(store.garbage_collect_objects(true).is_err());
    assert_eq!(std::fs::read(sentinel).unwrap(), b"keep this file");
    assert!(store.object_path_for_hash(&hash.to_hex()).is_file());
}

#[test]
fn malformed_legacy_hash_returns_error_and_preserves_inline_content() {
    let (store, _temporary) = create_store();
    let conn = store.metadata_connection().unwrap();
    conn.execute("INSERT INTO blobs(id,hash,size,content,created_at) VALUES('legacy','x',6,?1,datetime('now'))", [b"legacy".as_slice()]).unwrap();
    assert!(store.migrate_legacy_inline_blobs(1).is_err());
    let contents: Vec<u8> = conn
        .query_row("SELECT content FROM blobs WHERE id='legacy'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(contents, b"legacy");
}

#[test]
fn failed_filesystem_write_preserves_quota_and_can_be_retried() {
    let (mut store, _temporary) = create_store();
    let contents = b"retry bytes";
    let hash = ContentHash::new(contents);
    store
        .set_max_total_blob_bytes(contents.len() as u64)
        .unwrap();
    let expected = store.object_path_for_hash(&hash.to_hex());
    let blocked = expected.parent().unwrap();
    std::fs::create_dir_all(blocked.parent().unwrap()).unwrap();
    std::fs::write(blocked, b"not a directory").unwrap();
    assert!(store.write_blob(hash.as_bytes(), contents).is_err());
    let before = store.quota_report().unwrap();
    assert_eq!((before.object_count, before.stored_bytes), (0, 0));
    std::fs::remove_file(blocked).unwrap();
    store.write_blob(hash.as_bytes(), contents).unwrap();
    assert_eq!(
        store.read_blob(hash.as_bytes()).unwrap().as_deref(),
        Some(contents.as_slice())
    );
    assert_eq!(
        store.quota_report().unwrap().stored_bytes,
        contents.len() as u64
    );
}

fn plan_fixture(
    store: &mut HistoryStore,
    external: bool,
) -> (ContentHash, ContentHash, CheckpointId, ManifestId) {
    let (session, _, checkpoint, manifest) = seed_session(store);
    let live = ContentHash::new(b"live");
    let orphan = ContentHash::new(b"orphan");
    for (hash, bytes) in [(live, b"live".as_slice()), (orphan, b"orphan".as_slice())] {
        if external {
            store.write_blob(hash.as_bytes(), bytes).unwrap();
        } else {
            store.inner.write_blob(hash.as_bytes(), bytes).unwrap();
        }
    }
    let info = ManifestInfo {
        id: manifest,
        session_id: session,
        checkpoint_id: checkpoint,
        manifest_data: serde_json::json!({"entries":{"live.txt":{"blob_hash":live}}}).to_string(),
        created_at: "2026-10-25T00:00:00Z".into(),
    };
    if external {
        store.create_manifest(&info).unwrap();
    } else {
        store.inner.create_manifest(&info).unwrap();
    }
    (live, orphan, checkpoint, manifest)
}

#[test]
fn inline_gc_planner_resolves_content_hashes_and_deletes_only_orphans() {
    use ai_history_core::gc::{GcExecutor, GcOptions, GcPlanner};
    let (mut store, _temporary) = create_store();
    let (live, orphan, _, _) = plan_fixture(&mut store, false);
    let options = GcOptions::default().with_execute();
    let plan = GcPlanner::plan_dry_run(&store.inner, &options).unwrap();
    assert_eq!(plan.blobs_to_delete.len(), 1);
    let result = GcExecutor::execute(&store.inner, &options).unwrap();
    assert!(result.errors.is_empty(), "{:?}", result.errors);
    assert_eq!(result.blobs_deleted, 1);
    assert_eq!(
        store.inner.read_blob(live.as_bytes()).unwrap().as_deref(),
        Some(b"live".as_slice())
    );
    assert_eq!(store.inner.read_blob(orphan.as_bytes()).unwrap(), None);
}

#[test]
fn protected_checkpoint_keeps_its_manifest_and_external_blob() {
    use ai_history_core::gc::{GcExecutor, GcOptions, GcPlanner};
    let (mut store, _temporary) = create_store();
    let (live, orphan, checkpoint, manifest) = plan_fixture(&mut store, true);
    let options = GcOptions::default()
        .with_execute()
        .protect_checkpoint(checkpoint);
    let plan = GcPlanner::plan_dry_run(&store, &options).unwrap();
    assert!(!plan.manifests_to_delete.contains(&manifest));
    assert_eq!(plan.blobs_to_delete.len(), 1);
    let result = GcExecutor::execute(&store, &options).unwrap();
    assert!(result.errors.is_empty(), "{:?}", result.errors);
    assert_eq!(result.blobs_deleted, 1);
    assert_eq!(
        store.read_blob(live.as_bytes()).unwrap().as_deref(),
        Some(b"live".as_slice())
    );
    assert_eq!(store.read_blob(orphan.as_bytes()).unwrap(), None);
    assert!(store.get_manifest(manifest).unwrap().is_some());
}

#[test]
fn malformed_live_manifest_blocks_the_core_gc_planner() {
    use ai_history_core::gc::{GcOptions, GcPlanner};
    let (mut store, _temporary) = create_store();
    let (live, orphan, _, _) = plan_fixture(&mut store, false);
    store
        .inner
        .connection()
        .execute("UPDATE manifests SET manifest_data='{'", [])
        .unwrap();
    assert!(GcPlanner::plan_dry_run(&store.inner, &GcOptions::default()).is_err());
    assert!(store.inner.has_blob(live.as_bytes()));
    assert!(store.inner.has_blob(orphan.as_bytes()));
}

#[path = "workspace_store_tests/recovery_tests.rs"]
mod recovery_tests;
