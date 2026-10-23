use super::fixtures::*;
use super::*;

#[test]
fn durable_records_preserve_metadata_ordering_and_navigation() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("history.db");
    let (graph, early_id, late_id, context_id) = {
        let store = SqliteStore::open(&path).unwrap();
        let graph = graph(&store);
        store
            .update_session_title(graph.session, "日本語 session")
            .unwrap();
        store
            .update_session_cursor(graph.session, graph.turn)
            .unwrap();
        store.archive_session(graph.session).unwrap();
        store.set_active_session_id(graph.session).unwrap();
        store
            .set_active_branch_id(graph.session, graph.branch)
            .unwrap();
        store
            .set_cursor(graph.session, graph.branch, graph.turn)
            .unwrap();
        let early = MessageRecord::new(graph.turn, "UserMessageAdded", "User", "first", 2)
            .with_metadata("language", "日本語");
        let late = MessageRecord::new(
            graph.turn,
            "AssistantMessageCompleted",
            "Assistant",
            "last",
            9,
        );
        store.create_message(&late).unwrap();
        store.create_message(&early).unwrap();
        let mut context = context(graph.turn);
        context.created_at = "2026-10-25T00:00:00Z".into();
        store.create_context_snapshot(&context).unwrap();
        let mut later = context.clone();
        later.id = "later-context".into();
        later.created_at = "2026-10-25T01:00:00Z".into();
        store.create_context_snapshot(&later).unwrap();
        store.finalize_turn(graph.turn).unwrap();
        (graph, early.id, late.id, context.id)
    };
    let store = SqliteStore::open(&path).unwrap();
    let session = store.get_session(graph.session).unwrap().unwrap();
    assert_eq!(session.title, "日本語 session");
    assert_eq!(session.workspace_root, "/workspace");
    assert_eq!(session.view_cursor, Some(graph.turn));
    assert!(session.archival_state);
    assert_eq!(store.list_sessions().unwrap().len(), 1);
    assert_eq!(store.get_active_session_id().unwrap(), Some(graph.session));
    assert_eq!(
        store.get_active_branch_id(graph.session).unwrap(),
        Some(graph.branch)
    );
    assert_eq!(
        store.get_cursor(graph.session, graph.branch).unwrap(),
        Some(graph.turn)
    );
    let messages = store.get_messages_for_turn(graph.turn).unwrap();
    assert_eq!(
        messages
            .iter()
            .map(|m| (m.sequence_num, m.content.as_str()))
            .collect::<Vec<_>>(),
        vec![(2, "first"), (9, "last")]
    );
    assert_eq!(
        store
            .get_message(&early_id.to_string())
            .unwrap()
            .unwrap()
            .metadata["language"],
        "日本語"
    );
    assert_eq!(
        store
            .get_message(&late_id.to_string())
            .unwrap()
            .unwrap()
            .role,
        "Assistant"
    );
    let context = store.get_context_snapshot(&context_id).unwrap().unwrap();
    assert_eq!(
        [
            context.selected_files_count,
            context.retrieved_chunks_count,
            context.tool_outputs_count,
            context.summary_refs_count,
            context.memory_refs_count,
            context.rule_refs_count
        ],
        [2, 3, 4, 5, 6, 7]
    );
    assert_eq!(context.system_prompt_hash.as_deref(), Some("prompt-hash"));
    assert_eq!(
        context.model_config_data.as_deref(),
        Some(r#"{"provider":"fixture","model":"local"}"#)
    );
    assert_eq!(
        store
            .get_context_snapshots_for_turn(graph.turn)
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        store
            .list_context_snapshots_for_session(graph.session)
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        store
            .get_latest_context_snapshot_for_turn(graph.turn)
            .unwrap()
            .unwrap()
            .id,
        "later-context"
    );
    assert!(store
        .get_turn(graph.turn)
        .unwrap()
        .unwrap()
        .finalized_at
        .is_some());
    assert_eq!(store.get_turns_for_branch(graph.branch).unwrap().len(), 1);
    assert_eq!(
        store
            .get_manifest(graph.manifest)
            .unwrap()
            .unwrap()
            .manifest_data,
        r#"{"entries":{}}"#
    );
    assert_eq!(
        store
            .get_checkpoint(graph.checkpoint)
            .unwrap()
            .unwrap()
            .reason,
        "before write"
    );
    store.delete_messages_for_turn(graph.turn).unwrap();
    store.delete_context_snapshots_for_turn(graph.turn).unwrap();
    assert!(store.get_messages_for_turn(graph.turn).unwrap().is_empty());
    assert!(store.get_message(&early_id.to_string()).unwrap().is_none());
    assert!(store
        .get_context_snapshots_for_turn(graph.turn)
        .unwrap()
        .is_empty());
    assert!(store
        .get_latest_context_snapshot_for_turn(graph.turn)
        .unwrap()
        .is_none());
    assert!(store
        .list_context_snapshots_for_session(graph.session)
        .unwrap()
        .is_empty());
}

#[test]
fn missing_and_constraint_failures_preserve_existing_records() {
    let store = SqliteStore::in_memory().unwrap();
    assert!(store.get_session(SessionId::new()).unwrap().is_none());
    assert!(store.get_branch(BranchId::new()).unwrap().is_none());
    assert!(store.get_turn(TurnId::new()).unwrap().is_none());
    assert!(store.get_checkpoint(CheckpointId::new()).unwrap().is_none());
    assert!(store.get_manifest(ManifestId::new()).unwrap().is_none());
    assert!(store.get_message("missing").unwrap().is_none());
    assert!(store.get_context_snapshot("missing").unwrap().is_none());
    assert!(store.get_active_session_id().unwrap().is_none());
    let graph = graph(&store);
    let message = MessageRecord::new(graph.turn, "UserMessageAdded", "User", "original", 0);
    store.create_message(&message).unwrap();
    assert!(matches!(
        store.create_message(&message),
        Err(CoreError::Storage(_))
    ));
    let orphan = MessageRecord::new(TurnId::new(), "UserMessageAdded", "User", "orphan", 1);
    assert!(matches!(
        store.create_message(&orphan),
        Err(CoreError::Storage(_))
    ));
    let snapshot = context(graph.turn);
    store.create_context_snapshot(&snapshot).unwrap();
    assert!(matches!(
        store.create_context_snapshot(&snapshot),
        Err(CoreError::Storage(_))
    ));
    assert!(matches!(
        store.create_context_snapshot(&context(TurnId::new())),
        Err(CoreError::Storage(_))
    ));
    let orphan = branch(SessionId::new(), BranchId::new());
    assert!(matches!(
        store.create_branch(&orphan),
        Err(CoreError::Storage(_))
    ));
    let original = store.get_branch(graph.branch).unwrap().unwrap();
    assert!(matches!(
        store.create_branch(&original),
        Err(CoreError::Storage(_))
    ));
    assert_eq!(store.get_messages_for_turn(graph.turn).unwrap().len(), 1);
    assert_eq!(
        store
            .get_context_snapshots_for_turn(graph.turn)
            .unwrap()
            .len(),
        1
    );
    assert_eq!(store.list_branches(graph.session).unwrap().len(), 1);
    assert!(store
        .get_branch(graph.branch)
        .unwrap()
        .unwrap()
        .head_turn_id
        .is_none());
    assert!(journal(&store, graph.session).is_empty());
}

#[test]
fn migrations_are_idempotent_and_corrupt_files_are_not_replaced() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("history.db");
    let session = SessionId::new();
    {
        let store = SqliteStore::open(&path).unwrap();
        store.create_session(session, "/workspace").unwrap();
        store.run_migrations().unwrap();
        let versions: i64 = store
            .conn
            .query_row("SELECT COUNT(*) FROM schema_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(versions, 1);
        for table in [
            "sessions",
            "branches",
            "turns",
            "events",
            "checkpoints",
            "manifests",
            "blobs",
            "messages",
            "context_snapshots",
        ] {
            let count: i64 = store
                .conn
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name=?1",
                    [table],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(count, 1, "missing runtime table {table}");
        }
    }
    assert_eq!(
        SqliteStore::open(&path)
            .unwrap()
            .get_session(session)
            .unwrap()
            .unwrap()
            .workspace_root,
        "/workspace"
    );
    let corrupt = directory.path().join("corrupt.db");
    let bytes = b"deliberately invalid SQLite database contents";
    std::fs::write(&corrupt, bytes).unwrap();
    assert!(matches!(
        SqliteStore::open(&corrupt),
        Err(CoreError::Storage(_))
    ));
    assert_eq!(std::fs::read(&corrupt).unwrap(), bytes);
    assert!(matches!(
        SqliteStore::open(directory.path()),
        Err(CoreError::Storage(_))
    ));
}
