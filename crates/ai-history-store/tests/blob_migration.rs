use ai_history_core::{ContentHash, SessionId};
use ai_history_store::{BlobStore, HistoryStore};
use rusqlite::{params, Connection};
use std::fs;
use std::path::PathBuf;

fn object_path(connection: &Connection, hash: &ContentHash) -> PathBuf {
    PathBuf::from(
        connection
            .query_row::<String, _, _>(
                "SELECT path FROM blob_objects WHERE hash = ?1",
                [hash.to_hex()],
                |row| row.get(0),
            )
            .unwrap(),
    )
}

#[test]
fn bounded_legacy_migration_preserves_bytes_across_reopen_and_resumes_to_completion() {
    let temporary = tempfile::tempdir().unwrap();
    let path = temporary.path().join("history.db");
    let store = HistoryStore::open(&path).unwrap();
    assert_eq!(store.db_path(), path);
    assert!(store.uses_metadata_snapshots().unwrap());
    let contents = [
        b"first legacy payload".as_slice(),
        b"second legacy payload".as_slice(),
    ];
    let connection = Connection::open(&path).unwrap();
    for (index, bytes) in contents.iter().enumerate() {
        connection.execute("INSERT INTO blobs (id, hash, size, content, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![format!("legacy-{index}"), ContentHash::new(bytes).to_hex(), bytes.len() as i64, bytes, format!("2026-01-0{}", index+1)]).unwrap();
    }
    let quota = store.quota_report().unwrap();
    assert_eq!(quota.inline_blob_count, 2);
    assert_eq!(
        quota.inline_blob_bytes,
        contents.iter().map(|bytes| bytes.len() as u64).sum::<u64>()
    );
    assert_eq!(quota.object_count, 0);
    let zero = store.migrate_legacy_inline_blobs(0).unwrap();
    assert_eq!(zero.migrated_blobs, 0);
    assert_eq!(zero.remaining_inline_blobs, 2);
    assert!(!zero.vacuum_performed);
    let first = store.migrate_legacy_inline_blobs(1).unwrap();
    assert_eq!(first.migrated_blobs, 1);
    assert_eq!(first.migrated_bytes, contents[0].len() as u64);
    assert_eq!(first.remaining_inline_blobs, 1);
    assert!(!first.vacuum_performed);
    drop(store);
    let mut store = HistoryStore::open(&path).unwrap();
    let rest = store.migrate_all_legacy_inline_blobs().unwrap();
    assert_eq!(rest.migrated_blobs, 1);
    assert_eq!(rest.migrated_bytes, contents[1].len() as u64);
    assert_eq!(rest.remaining_inline_blobs, 0);
    assert!(rest.vacuum_performed);
    assert_eq!(
        store
            .migrate_all_legacy_inline_blobs()
            .unwrap()
            .migrated_blobs,
        0
    );
    let listed = store.list_blobs(SessionId::new()).unwrap();
    assert_eq!(listed.len(), 2);
    for bytes in contents {
        let hash = ContentHash::new(bytes);
        assert_eq!(store.read_blob(hash.as_bytes()).unwrap().unwrap(), bytes);
        assert!(store.has_blob(hash.as_bytes()));
        let row = listed.iter().find(|row| row.hash == hash.to_hex()).unwrap();
        assert_eq!(row.size, bytes.len() as u64);
        assert_eq!(fs::read(object_path(&connection, &hash)).unwrap(), bytes);
    }
    store.set_max_total_blob_bytes(1).unwrap();
    assert!(store.quota_report().unwrap().over_quota());
    let missing = ContentHash::new(b"absent");
    assert!(!store.has_blob(missing.as_bytes()));
    assert!(store.read_blob(missing.as_bytes()).unwrap().is_none());
    let hash = ContentHash::new(contents[0]);
    fs::remove_file(object_path(&connection, &hash)).unwrap();
    store.delete_blob(hash.as_bytes()).unwrap();
    assert_eq!(store.list_blobs(SessionId::new()).unwrap().len(), 1);
    assert_eq!(
        store
            .read_blob(ContentHash::new(contents[1]).as_bytes())
            .unwrap()
            .unwrap(),
        contents[1]
    );
}

#[test]
fn unknown_external_codec_and_malformed_listing_return_errors_then_allow_retry() {
    let temporary = tempfile::tempdir().unwrap();
    let path = temporary.path().join("history.db");
    let mut store = HistoryStore::open(&path).unwrap();
    let bytes = b"codec fixture";
    let hash = ContentHash::new(bytes);
    store.write_blob(hash.as_bytes(), bytes).unwrap();
    let connection = Connection::open(&path).unwrap();
    connection
        .execute("UPDATE blob_objects SET codec = 'unsupported-fixture'", [])
        .unwrap();
    assert!(store
        .read_blob(hash.as_bytes())
        .unwrap_err()
        .to_string()
        .contains("unsupported blob codec"));
    assert!(!store.has_blob(hash.as_bytes()));
    connection
        .execute("UPDATE blob_objects SET codec = 'identity'", [])
        .unwrap();
    assert_eq!(store.read_blob(hash.as_bytes()).unwrap().unwrap(), bytes);
    connection
        .execute("UPDATE blobs SET created_at = X'ff'", [])
        .unwrap();
    assert!(store.list_blobs(SessionId::new()).is_err());
    connection
        .execute("UPDATE blobs SET created_at = '2026-10-25T12:00:00Z'", [])
        .unwrap();
    assert_eq!(store.list_blobs(SessionId::new()).unwrap().len(), 1);
    let removed_path = object_path(&connection, &hash);
    store.delete_blob(hash.as_bytes()).unwrap();
    assert_eq!(store.quota_report().unwrap().stored_bytes, 0);
    assert!(!store.quota_report().unwrap().over_quota());
    assert!(!removed_path.exists());
}
