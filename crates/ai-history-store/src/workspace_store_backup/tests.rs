use super::*;
use crate::BlobStore;
use ai_history_core::{ContentHash, SessionId};

fn source() -> (HistoryStore, tempfile::TempDir, SessionId, ContentHash) {
    let temporary = tempfile::tempdir().unwrap();
    let mut store = HistoryStore::open(temporary.path().join("source.db")).unwrap();
    let session = SessionId::new();
    store.create_session(session, "/workspace").unwrap();
    store.update_session_title(session, "first").unwrap();
    let hash = ContentHash::new(b"immutable backup payload");
    store
        .write_blob(hash.as_bytes(), b"immutable backup payload")
        .unwrap();
    (store, temporary, session, hash)
}

#[test]
fn failed_snapshot_preserves_prior_backup_and_retry_restores_complete_state() {
    let (store, temporary, session, hash) = source();
    let destination = temporary.path().join("backup.db");
    store.write_metadata_snapshot(&destination).unwrap();
    let previous = fs::read(&destination).unwrap();
    store.update_session_title(session, "second").unwrap();
    let source = Connection::open(store.db_path()).unwrap();
    let table: String = source
        .query_row(
            "SELECT sql FROM sqlite_master WHERE name='materialized_views'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    source
        .execute_batch("DROP TABLE materialized_views")
        .unwrap();
    assert!(store.write_metadata_snapshot(&destination).is_err());
    assert!(
        fs::read(&destination).unwrap() == previous,
        "previous backup bytes changed after a failed copy"
    );
    let old = Connection::open_with_flags(&destination, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .unwrap();
    let title: String = old
        .query_row(
            "SELECT title FROM sessions WHERE id=?1",
            [session.to_string()],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(title, "first");
    drop(old);
    assert!(fs::read_dir(temporary.path()).unwrap().all(|entry| !entry
        .unwrap()
        .file_name()
        .to_string_lossy()
        .starts_with(".pending-snapshot-")));
    source.execute_batch(&table).unwrap();
    store.write_metadata_snapshot(&destination).unwrap();
    let restored = HistoryStore::open(&destination).unwrap();
    assert_eq!(
        restored.get_session(session).unwrap().unwrap().title,
        "second"
    );
    assert_eq!(
        restored.read_blob(hash.as_bytes()).unwrap().as_deref(),
        Some(b"immutable backup payload".as_slice())
    );
}

#[test]
fn snapshot_cannot_replace_its_live_source_database() {
    let (store, _temporary, session, _) = source();
    let before = fs::read(store.db_path()).unwrap();
    assert!(matches!(
        store.write_metadata_snapshot(store.db_path()),
        Err(CoreError::Validation(_))
    ));
    assert!(
        fs::read(store.db_path()).unwrap() == before,
        "live database bytes changed"
    );
    assert_eq!(
        HistoryStore::open(store.db_path())
            .unwrap()
            .get_session(session)
            .unwrap()
            .unwrap()
            .title,
        "first"
    );
}

#[cfg(unix)]
#[test]
fn snapshot_rejects_source_aliases_without_removing_them() {
    let (store, temporary, _, _) = source();
    let symlink = temporary.path().join("symlink.db");
    std::os::unix::fs::symlink(store.db_path(), &symlink).unwrap();
    assert!(matches!(
        store.write_metadata_snapshot(&symlink),
        Err(CoreError::Validation(_))
    ));
    assert_eq!(fs::read_link(&symlink).unwrap(), store.db_path());
    let hardlink = temporary.path().join("hardlink.db");
    fs::hard_link(store.db_path(), &hardlink).unwrap();
    assert!(matches!(
        store.write_metadata_snapshot(&hardlink),
        Err(CoreError::Validation(_))
    ));
    assert!(
        fs::read(&hardlink).unwrap() == fs::read(store.db_path()).unwrap(),
        "source alias bytes changed"
    );
}

#[test]
fn blocked_destination_directory_can_be_retried_without_changing_source_bytes() {
    let (store, temporary, session, hash) = source();
    let blocked = temporary.path().join("blocked");
    fs::write(&blocked, b"not a directory").unwrap();
    let destination = blocked.join("backup.db");
    assert!(store.write_metadata_snapshot(&destination).is_err());
    assert_eq!(store.get_session(session).unwrap().unwrap().title, "first");
    assert_eq!(
        store.read_blob(hash.as_bytes()).unwrap().as_deref(),
        Some(b"immutable backup payload".as_slice())
    );
    fs::remove_file(&blocked).unwrap();
    store.write_metadata_snapshot(&destination).unwrap();
    let restored = HistoryStore::open(destination).unwrap();
    assert_eq!(
        restored.get_session(session).unwrap().unwrap().title,
        "first"
    );
    assert_eq!(
        restored.read_blob(hash.as_bytes()).unwrap().as_deref(),
        Some(b"immutable backup payload".as_slice())
    );
}

#[test]
fn snapshot_accepts_a_relative_filename_without_a_parent_component() {
    let (store, _temporary, session, _) = source();
    let owned = tempfile::NamedTempFile::new_in(std::env::current_dir().unwrap())
        .unwrap()
        .into_temp_path();
    let relative = PathBuf::from(owned.file_name().unwrap());
    store.write_metadata_snapshot(&relative).unwrap();
    let restored = HistoryStore::open(&relative).unwrap();
    assert_eq!(
        restored.get_session(session).unwrap().unwrap().title,
        "first"
    );
    drop(restored);
}
