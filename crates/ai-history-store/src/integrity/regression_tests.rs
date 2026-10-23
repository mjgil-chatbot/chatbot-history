use super::*;
use crate::{BlobStore, BranchInfo};
use ai_history_core::ContentHash;
use ai_history_events::{Event, SessionCreatedData};

fn seeded_store() -> (SqliteStore, SessionId, BranchId) {
    let store = SqliteStore::in_memory().unwrap();
    let session = SessionId::new();
    let branch = BranchId::new();
    store.create_session(session, "/workspace").unwrap();
    store
        .create_branch(&BranchInfo {
            id: branch,
            session_id: session,
            name: "main".into(),
            parent_branch_id: None,
            created_from_turn_id: None,
            head_turn_id: None,
            ancestry: vec![],
            protected: false,
            archived: false,
            abandoned_future: false,
            created_at: "2026-10-25T00:00:00Z".into(),
        })
        .unwrap();
    (store, session, branch)
}

#[test]
fn first_journal_record_checksum_is_compared_to_stored_value() {
    let (store, session, branch) = seeded_store();
    let event = Event::SessionCreated(SessionCreatedData {
        session_id: session,
        workspace_root: "/workspace".into(),
        timestamp: ai_history_core::Timestamp::now(),
    });
    store
        .append_events(session, branch, &[event.clone()])
        .unwrap();
    let conn = store.connection();
    let sequence: i64 = conn
        .query_row("SELECT sequence_num FROM events", [], |r| r.get(0))
        .unwrap();
    assert_eq!(sequence, 0);
    conn.execute("UPDATE events SET checksum=?1", ["0".repeat(64)])
        .unwrap();
    let mut scanner = StoreIntegrityScanner::new(&store);
    let result = scanner.scan().unwrap();
    assert!(!result.passed);
    assert_eq!(
        result
            .issues
            .iter()
            .filter(|i| i.check_type == IntegrityCheckType::EventChecksum)
            .count(),
        1
    );
    conn.execute("UPDATE events SET checksum=?1", [event.checksum()])
        .unwrap();
    assert!(scanner.scan().unwrap().passed);
}

#[test]
fn repeated_scans_drop_deleted_entities_and_count_current_blobs() {
    let (mut store, session, _) = seeded_store();
    store
        .write_blob(ContentHash::new(b"bytes").as_bytes(), b"bytes")
        .unwrap();
    let mut scanner = StoreIntegrityScanner::new(&store);
    let first = scanner.scan().unwrap();
    assert_eq!(
        (
            first.scanned_sessions,
            first.scanned_branches,
            first.scanned_blobs
        ),
        (1, 1, 1)
    );
    store.delete_session(session).unwrap();
    let second = scanner.scan().unwrap();
    assert_eq!(
        (
            second.scanned_sessions,
            second.scanned_branches,
            second.scanned_checkpoints
        ),
        (0, 0, 0)
    );
    assert_eq!(second.scanned_blobs, 1);
}

#[test]
fn malformed_event_data_is_reported_even_at_sequence_zero() {
    let (store, session, branch) = seeded_store();
    let event = Event::SessionCreated(SessionCreatedData {
        session_id: session,
        workspace_root: "/workspace".into(),
        timestamp: ai_history_core::Timestamp::now(),
    });
    store.append_events(session, branch, &[event]).unwrap();
    store
        .connection()
        .execute("UPDATE events SET event_data='{'", [])
        .unwrap();
    let mut scanner = StoreIntegrityScanner::new(&store);
    assert!(scanner.scan().is_err());
}
