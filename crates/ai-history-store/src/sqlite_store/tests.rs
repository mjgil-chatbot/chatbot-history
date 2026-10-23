use super::*;
use tempfile::tempdir;

#[test]
fn test_sqlite_store_in_memory() {
    let store = SqliteStore::in_memory().unwrap();
    assert!(store.list_sessions().unwrap().is_empty());
}

#[test]
fn test_create_and_get_session() {
    let store = SqliteStore::in_memory().unwrap();
    let session_id = SessionId::new();
    store.create_session(session_id, "/tmp/test").unwrap();

    let session = store.get_session(session_id).unwrap();
    assert!(session.is_some());
    assert_eq!(session.unwrap().workspace_root, "/tmp/test");
}

#[test]
fn test_create_and_get_branch() {
    let store = SqliteStore::in_memory().unwrap();
    let session_id = SessionId::new();
    let branch_id = BranchId::new();

    store.create_session(session_id, "/tmp/test").unwrap();
    store
        .create_branch(&BranchInfo {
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
            created_at: "2024-01-01T00:00:00Z".to_string(),
        })
        .unwrap();

    let branch = store.get_branch(branch_id).unwrap();
    assert!(branch.is_some());
    assert_eq!(branch.unwrap().name, "main");
}

#[test]
fn test_create_and_get_turn() {
    let store = SqliteStore::in_memory().unwrap();
    let session_id = SessionId::new();
    let branch_id = BranchId::new();
    let turn_id = TurnId::new();

    store.create_session(session_id, "/tmp/test").unwrap();
    store
        .create_branch(&BranchInfo {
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
            created_at: "2024-01-01T00:00:00Z".to_string(),
        })
        .unwrap();
    store
        .create_turn(&TurnInfo {
            id: turn_id,
            session_id,
            branch_id,
            parent_turn_id: None,
            actor: "User".to_string(),
            created_at: "2024-01-01T00:00:00Z".to_string(),
            finalized_at: None,
        })
        .unwrap();

    let turn = store.get_turn(turn_id).unwrap();
    assert!(turn.is_some());
    assert_eq!(turn.unwrap().actor, "User");
}

#[test]
fn test_finalize_turn() {
    let store = SqliteStore::in_memory().unwrap();
    let session_id = SessionId::new();
    let branch_id = BranchId::new();
    let turn_id = TurnId::new();

    store.create_session(session_id, "/tmp/test").unwrap();
    store
        .create_branch(&BranchInfo {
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
            created_at: "2024-01-01T00:00:00Z".to_string(),
        })
        .unwrap();
    store
        .create_turn(&TurnInfo {
            id: turn_id,
            session_id,
            branch_id,
            parent_turn_id: None,
            actor: "User".to_string(),
            created_at: "2024-01-01T00:00:00Z".to_string(),
            finalized_at: None,
        })
        .unwrap();

    store.finalize_turn(turn_id).unwrap();

    let turn = store.get_turn(turn_id).unwrap().unwrap();
    assert!(turn.finalized_at.is_some());
}

#[test]
fn test_list_branches() {
    let store = SqliteStore::in_memory().unwrap();
    let session_id = SessionId::new();
    let branch_id1 = BranchId::new();
    let branch_id2 = BranchId::new();

    store.create_session(session_id, "/tmp/test").unwrap();
    store
        .create_branch(&BranchInfo {
            id: branch_id1,
            session_id,
            name: "main".to_string(),
            parent_branch_id: None,
            created_from_turn_id: None,
            head_turn_id: None,
            ancestry: Vec::new(),
            protected: false,
            archived: false,
            abandoned_future: false,
            created_at: "2024-01-01T00:00:00Z".to_string(),
        })
        .unwrap();
    store
        .create_branch(&BranchInfo {
            id: branch_id2,
            session_id,
            name: "feature".to_string(),
            parent_branch_id: Some(branch_id1),
            created_from_turn_id: None,
            head_turn_id: None,
            ancestry: vec![branch_id1],
            protected: false,
            archived: false,
            abandoned_future: false,
            created_at: "2024-01-01T00:00:00Z".to_string(),
        })
        .unwrap();

    let branches = store.list_branches(session_id).unwrap();
    assert_eq!(branches.len(), 2);
}

#[test]
fn test_file_based_store() {
    let dir = tempdir().unwrap();
    let db_path = dir.path().join("test.db");
    let store = SqliteStore::open(&db_path).unwrap();

    let session_id = SessionId::new();
    store.create_session(session_id, "/tmp/test").unwrap();

    let session = store.get_session(session_id).unwrap();
    assert!(session.is_some());
}

#[test]
fn test_transaction_commit() {
    let store = SqliteStore::in_memory().unwrap();
    let txn = store.transaction().unwrap();
    txn.commit().unwrap();
}

#[test]
fn test_update_branch_head() {
    let store = SqliteStore::in_memory().unwrap();
    let session_id = SessionId::new();
    let branch_id = BranchId::new();
    let turn_id = TurnId::new();

    store.create_session(session_id, "/tmp/test").unwrap();
    store
        .create_branch(&BranchInfo {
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
            created_at: "2024-01-01T00:00:00Z".to_string(),
        })
        .unwrap();

    store.update_branch_head(branch_id, turn_id).unwrap();

    let branch = store.get_branch(branch_id).unwrap().unwrap();
    assert!(branch.head_turn_id.is_some());
}

#[test]
fn test_get_operation_state() {
    let store = SqliteStore::in_memory().unwrap();
    let session_id = SessionId::new();

    store.create_session(session_id, "/tmp/test").unwrap();

    let state = store.get_operation_state(session_id).unwrap();
    assert_eq!(state, Some("active".to_string()));
}

#[test]
fn test_set_operation_state() {
    let store = SqliteStore::in_memory().unwrap();
    let session_id = SessionId::new();

    store.create_session(session_id, "/tmp/test").unwrap();

    store
        .set_operation_state(session_id, "interrupted")
        .unwrap();
    let state = store.get_operation_state(session_id).unwrap();
    assert_eq!(state, Some("interrupted".to_string()));

    store.set_operation_state(session_id, "active").unwrap();
    let state = store.get_operation_state(session_id).unwrap();
    assert_eq!(state, Some("active".to_string()));
}

#[test]
fn test_find_incomplete_turns() {
    let store = SqliteStore::in_memory().unwrap();
    let session_id = SessionId::new();
    let branch_id = BranchId::new();

    store.create_session(session_id, "/tmp/test").unwrap();
    store
        .create_branch(&BranchInfo {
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
            created_at: "2024-01-01T00:00:00Z".to_string(),
        })
        .unwrap();

    // Create a turn
    let turn_id = TurnId::new();
    store
        .create_turn(&TurnInfo {
            id: turn_id,
            session_id,
            branch_id,
            parent_turn_id: None,
            actor: "User".to_string(),
            created_at: "2024-01-01T00:00:00Z".to_string(),
            finalized_at: None,
        })
        .unwrap();

    // Should find the incomplete turn
    let incomplete = store.find_incomplete_turns(session_id).unwrap();
    assert_eq!(incomplete.len(), 1);
    assert_eq!(incomplete[0].id, turn_id);
}

#[test]
fn test_find_incomplete_turns_empty_when_all_finalized() {
    let store = SqliteStore::in_memory().unwrap();
    let session_id = SessionId::new();
    let branch_id = BranchId::new();

    store.create_session(session_id, "/tmp/test").unwrap();
    store
        .create_branch(&BranchInfo {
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
            created_at: "2024-01-01T00:00:00Z".to_string(),
        })
        .unwrap();

    // Create a finalized turn
    let turn_id = TurnId::new();
    store
        .create_turn(&TurnInfo {
            id: turn_id,
            session_id,
            branch_id,
            parent_turn_id: None,
            actor: "User".to_string(),
            created_at: "2024-01-01T00:00:00Z".to_string(),
            finalized_at: None, // create_turn always sets NULL, then we finalize
        })
        .unwrap();

    // Finalize the turn to make it complete
    store.finalize_turn(turn_id).unwrap();

    // Should find no incomplete turns
    let incomplete = store.find_incomplete_turns(session_id).unwrap();
    assert!(incomplete.is_empty());
}

#[test]
fn test_count_uncommitted_events() {
    let store = SqliteStore::in_memory().unwrap();
    let session_id = SessionId::new();
    let branch_id = BranchId::new();

    store.create_session(session_id, "/tmp/test").unwrap();
    store
        .create_branch(&BranchInfo {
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
            created_at: "2024-01-01T00:00:00Z".to_string(),
        })
        .unwrap();

    // No events yet
    let count = store.count_uncommitted_events(session_id).unwrap();
    assert_eq!(count, 0);
}

#[test]
fn test_begin_and_clear_restore_operation() {
    let store = SqliteStore::in_memory().unwrap();

    // Should not have incomplete restore initially
    let has_incomplete = store.has_incomplete_restore_operation().unwrap();
    assert!(!has_incomplete);

    // Begin a restore operation
    store.begin_restore_operation("restore-123").unwrap();

    // Should now have incomplete restore
    let has_incomplete = store.has_incomplete_restore_operation().unwrap();
    assert!(has_incomplete);

    // Clear it
    store.clear_restore_operation("restore-123").unwrap();

    // Should no longer have incomplete restore
    let has_incomplete = store.has_incomplete_restore_operation().unwrap();
    assert!(!has_incomplete);
}

#[test]
fn test_detect_recovery_state_clean() {
    let store = SqliteStore::in_memory().unwrap();
    let session_id = SessionId::new();

    store.create_session(session_id, "/tmp/test").unwrap();

    let states = store.detect_recovery_state(session_id).unwrap();
    assert_eq!(states.len(), 1);
    assert!(matches!(
        states[0],
        ai_history_core::recovery::RecoveryState::Clean
    ));
}

#[test]
fn test_detect_recovery_state_with_incomplete_turn() {
    let store = SqliteStore::in_memory().unwrap();
    let session_id = SessionId::new();
    let branch_id = BranchId::new();

    store.create_session(session_id, "/tmp/test").unwrap();
    store
        .create_branch(&BranchInfo {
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
            created_at: "2024-01-01T00:00:00Z".to_string(),
        })
        .unwrap();

    // Create incomplete turn
    let turn_id = TurnId::new();
    store
        .create_turn(&TurnInfo {
            id: turn_id,
            session_id,
            branch_id,
            parent_turn_id: None,
            actor: "User".to_string(),
            created_at: "2024-01-01T00:00:00Z".to_string(),
            finalized_at: None,
        })
        .unwrap();

    let states = store.detect_recovery_state(session_id).unwrap();
    assert!(!states.is_empty());
    // Should have at least one non-clean state
    let has_incomplete = states.iter().any(|s| {
        matches!(
            s,
            ai_history_core::recovery::RecoveryState::IncompleteTransaction(_)
        )
    });
    assert!(has_incomplete);
}
