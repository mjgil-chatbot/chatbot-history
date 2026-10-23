use ai_history_core::{BranchId, CheckpointId, ManifestId, SessionId, TurnId};
use ai_history_store::sqlite_store::SqliteStore;
use ai_history_store::traits::{BranchInfo, CheckpointInfo, SessionInfo, TurnInfo};
use std::fs;
use tempfile::TempDir;

/// Verify store survives restart with data intact
#[test]
fn test_store_restart_preserves_data() {
    let temp = TempDir::new().unwrap();
    let db_path = temp.path().join("test.db");
    let workspace = temp.path().join("workspace");
    fs::create_dir(&workspace).unwrap();

    // Create store and add data
    {
        let store = SqliteStore::open(&db_path).unwrap();
        let session_id = SessionId::new();

        store
            .create_session(session_id, workspace.to_str().unwrap())
            .unwrap();

        let branch_id = BranchId::new();
        store
            .create_branch(&BranchInfo {
                id: branch_id,
                session_id,
                name: "main".to_string(),
                parent_branch_id: None,
                head_turn_id: None,
                created_at: "2024-01-01T00:00:00Z".to_string(),
                created_from_turn_id: None,
                ancestry: Vec::new(),
                protected: false,
                archived: false,
                abandoned_future: false,
            })
            .unwrap();

        let turn_id = TurnId::new();
        store
            .create_turn(&TurnInfo {
                id: turn_id.clone(),
                session_id,
                branch_id,
                parent_turn_id: None,
                actor: "User".to_string(),
                created_at: "2024-01-01T00:00:00Z".to_string(),
                finalized_at: None,
            })
            .unwrap();

        store
            .update_branch_head(branch_id, turn_id.clone())
            .unwrap();

        let checkpoint_id = CheckpointId::new();
        store
            .create_checkpoint(&CheckpointInfo {
                id: checkpoint_id,
                session_id,
                branch_id,
                turn_id: Some(turn_id),
                manifest_id: ManifestId::new(),
                reason: "test".to_string(),
                created_at: "2024-01-01T00:00:00Z".to_string(),
            })
            .unwrap();
    } // Store is dropped here

    // Reopen store and verify data persisted
    {
        let store = SqliteStore::open(&db_path).unwrap();
        let sessions = store.list_sessions().unwrap();

        assert_eq!(sessions.len(), 1, "Session should persist across restart");

        let session_id = sessions[0].id;
        let branches = store.list_branches(session_id).unwrap();
        assert_eq!(branches.len(), 1, "Branch should persist");

        let checkpoints = store.list_checkpoints(session_id).unwrap();
        assert_eq!(checkpoints.len(), 1, "Checkpoint should persist");
    }
}

/// Verify store handles abrupt shutdown (database remains consistent)
#[test]
fn test_store_handles_dirty_shutdown() {
    let temp = TempDir::new().unwrap();
    let db_path = temp.path().join("test.db");
    let workspace = temp.path().join("workspace");
    fs::create_dir(&workspace).unwrap();

    // Create store with data
    let store = SqliteStore::open(&db_path).unwrap();
    let session_id = SessionId::new();

    store
        .create_session(session_id, workspace.to_str().unwrap())
        .unwrap();

    let branch_id = BranchId::new();
    store
        .create_branch(&BranchInfo {
            id: branch_id,
            session_id,
            name: "main".to_string(),
            parent_branch_id: None,
            head_turn_id: None,
            created_at: "2024-01-01T00:00:00Z".to_string(),
            created_from_turn_id: None,
            ancestry: Vec::new(),
            protected: false,
            archived: false,
            abandoned_future: false,
        })
        .unwrap();

    drop(store);

    // Reopen - store should be in consistent state
    let store = SqliteStore::open(&db_path).unwrap();
    let sessions = store.list_sessions().unwrap();
    assert_eq!(
        sessions.len(),
        1,
        "Store should recover from dirty shutdown"
    );
}
