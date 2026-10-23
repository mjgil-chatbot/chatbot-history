use ai_history_core::{Actor, BranchId, CheckpointId, ManifestId, SessionId, Timestamp, TurnId};
use ai_history_events::*;
use ai_history_store::{views::*, SqliteStore};
use rusqlite::Connection;

fn metadata(kind: ViewType, session: SessionId, branch: Option<BranchId>) -> ViewMetadata {
    ViewMetadata {
        view_type: kind,
        session_id: session,
        branch_id: branch,
        updated_at: "2026-10-25T12:00:00Z".into(),
        version: 1,
    }
}

#[test]
fn all_view_kinds_replace_reopen_and_delete_only_the_owned_session() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("views.db");
    let store = SqliteStore::open(&path).unwrap();
    let first = SessionId::new();
    let second = SessionId::new();
    for session in [first, second] {
        store.create_session(session, "/workspace").unwrap();
    }
    let branch = BranchId::new();
    let kinds = [
        ViewType::ChatTranscript,
        ViewType::BranchTimeline,
        ViewType::CheckpointList,
        ViewType::FileChangeSummary,
        ViewType::RestoreHistory,
        ViewType::WorkspaceState,
    ];
    {
        let connection = Connection::open(&path).unwrap();
        let mut views = SqliteViewStore::new(&connection);
        assert!(views
            .load_view(ViewType::ChatTranscript, first, None)
            .unwrap()
            .is_none());
        for kind in &kinds {
            for branch in [None, Some(branch)] {
                views
                    .save_view(&metadata(kind.clone(), first, branch), b"initial")
                    .unwrap();
            }
        }
        let mut replacement = metadata(ViewType::ChatTranscript, first, Some(branch));
        replacement.version = 9;
        replacement.updated_at = "2026-10-25T13:00:00Z".into();
        views
            .save_view(&replacement, b"replacement\0bytes")
            .unwrap();
        views
            .save_view(
                &metadata(ViewType::WorkspaceState, second, None),
                b"other session",
            )
            .unwrap();
    }
    drop(store);
    let connection = Connection::open(&path).unwrap();
    let mut views = SqliteViewStore::new(&connection);
    let listed = views.list_views(first).unwrap();
    assert_eq!(listed.len(), 12);
    for kind in &kinds {
        for scope in [None, Some(branch)] {
            let row = listed
                .iter()
                .find(|row| row.view_type == *kind && row.branch_id == scope)
                .unwrap();
            assert_eq!(row.session_id, first);
            let expected = if *kind == ViewType::ChatTranscript && scope.is_some() {
                assert_eq!(row.version, 9);
                assert_eq!(row.updated_at, "2026-10-25T13:00:00Z");
                b"replacement\0bytes".as_slice()
            } else {
                assert_eq!(row.version, 1);
                b"initial".as_slice()
            };
            assert_eq!(
                views
                    .load_view(kind.clone(), first, scope)
                    .unwrap()
                    .unwrap(),
                expected
            );
        }
    }
    views.delete_views_for_session(first).unwrap();
    views.delete_views_for_session(first).unwrap();
    assert!(views.list_views(first).unwrap().is_empty());
    assert_eq!(
        views
            .load_view(ViewType::WorkspaceState, second, None)
            .unwrap()
            .unwrap(),
        b"other session"
    );
}

#[test]
fn database_failures_and_wrong_blob_types_are_reported_without_partial_replacement() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("errors.db");
    let store = SqliteStore::open(&path).unwrap();
    let session = SessionId::new();
    store.create_session(session, "/workspace").unwrap();
    let connection = Connection::open(&path).unwrap();
    let mut views = SqliteViewStore::new(&connection);
    let meta = metadata(ViewType::ChatTranscript, session, None);
    views.save_view(&meta, b"saved").unwrap();
    connection.execute_batch("PRAGMA query_only = ON").unwrap();
    assert!(views.save_view(&meta, b"rejected").is_err());
    assert!(views.delete_views_for_session(session).is_err());
    assert_eq!(
        views
            .load_view(ViewType::ChatTranscript, session, None)
            .unwrap()
            .unwrap(),
        b"saved"
    );
    connection
        .execute_batch(
            "PRAGMA query_only = OFF; UPDATE materialized_views SET data = 'wrong text type'",
        )
        .unwrap();
    assert!(views
        .load_view(ViewType::ChatTranscript, session, None)
        .is_err());
    connection
        .execute_batch("UPDATE materialized_views SET updated_at = X'ff'")
        .unwrap();
    assert!(views.list_views(session).is_err());
    connection
        .execute_batch("DROP TABLE materialized_views")
        .unwrap();
    assert!(views
        .load_view(ViewType::ChatTranscript, session, None)
        .is_err());
    assert!(views.list_views(session).is_err());
    assert!(views.save_view(&meta, b"missing table").is_err());
}

#[test]
fn corrupt_metadata_and_overflow_versions_cannot_be_reinterpreted_as_valid_views() {
    let temporary = tempfile::tempdir().unwrap();
    let path = temporary.path().join("corruption.db");
    let store = SqliteStore::open(&path).unwrap();
    let session = SessionId::new();
    store.create_session(session, "/workspace").unwrap();
    let connection = Connection::open(&path).unwrap();
    let mut views = SqliteViewStore::new(&connection);
    let mut meta = metadata(ViewType::ChatTranscript, session, None);
    views.save_view(&meta, b"original").unwrap();
    for mutation in [
        "view_type = 'UnknownView'",
        "branch_id = 'broken-id'",
        "version = -1",
    ] {
        connection
            .execute(&format!("UPDATE materialized_views SET {mutation}"), [])
            .unwrap();
        assert!(
            views.list_views(session).is_err(),
            "accepted corrupt metadata: {mutation}"
        );
        connection.execute_batch("UPDATE materialized_views SET view_type = 'ChatTranscript', branch_id = NULL, version = 1").unwrap();
    }
    meta.version = u64::MAX;
    assert!(views.save_view(&meta, b"must not replace").is_err());
    assert_eq!(
        views
            .load_view(ViewType::ChatTranscript, session, None)
            .unwrap()
            .unwrap(),
        b"original"
    );
}

#[test]
fn event_views_rebuild_ordered_state_and_round_trip_the_persisted_transcript() {
    let session = SessionId::new();
    let branch = BranchId::new();
    let turn = TurnId::new();
    let orphan = TurnId::new();
    let checkpoint = CheckpointId::new();
    let other_checkpoint = CheckpointId::new();
    let timestamp = Timestamp::now();
    let events = vec![
        Event::UserMessageAdded(UserMessageData {
            turn_id: orphan,
            content: "orphan".into(),
            timestamp,
        }),
        Event::BranchCreated(BranchCreatedData {
            branch_id: branch,
            name: "topic".into(),
            parent_branch_id: None,
            from_turn_id: turn,
            timestamp,
        }),
        Event::TurnCreated(TurnCreatedData {
            turn_id: turn,
            parent_turn_id: None,
            actor: Actor::User,
            timestamp,
        }),
        Event::UserMessageAdded(UserMessageData {
            turn_id: turn,
            content: "question".into(),
            timestamp,
        }),
        Event::AssistantMessageCompleted(AssistantMessageCompletedData {
            turn_id: turn,
            content: "answer".into(),
            timestamp,
        }),
        Event::BranchHeadMoved(BranchHeadMovedData {
            branch_id: branch,
            previous_turn_id: orphan,
            new_turn_id: turn,
            timestamp,
        }),
        Event::BranchHeadMoved(BranchHeadMovedData {
            branch_id: BranchId::new(),
            previous_turn_id: orphan,
            new_turn_id: orphan,
            timestamp,
        }),
        Event::CheckpointCreated(CheckpointCreatedData {
            checkpoint_id: checkpoint,
            reason: "manual".into(),
            manifest_id: ManifestId::new(),
            turn_id: Some(turn),
            timestamp,
        }),
        Event::RestoreStarted(RestoreStartedData {
            checkpoint_id: checkpoint,
            mode: "WorkspaceOnly".into(),
            timestamp,
        }),
        Event::RestoreCompleted(RestoreCompletedData {
            checkpoint_id: checkpoint,
            timestamp,
        }),
        Event::RestoreStarted(RestoreStartedData {
            checkpoint_id: other_checkpoint,
            mode: "Both".into(),
            timestamp,
        }),
        Event::RestoreFailed(RestoreFailedData {
            checkpoint_id: other_checkpoint,
            error: "owned fixture".into(),
            timestamp,
        }),
    ];
    let transcript = ChatTranscriptView::from_events(session, branch, &events);
    assert_eq!(transcript.total_messages, 2);
    assert_eq!(transcript.turns.len(), 1);
    assert_eq!(
        transcript.turns[0]
            .messages
            .iter()
            .map(|message| (message.role.as_str(), message.content.as_str()))
            .collect::<Vec<_>>(),
        [("user", "question"), ("assistant", "answer")]
    );
    let replacement = ChatTranscriptView::new(session, branch).with_turns(transcript.turns.clone());
    assert_eq!(replacement.total_messages, 2);
    let timeline = BranchTimelineView::from_events(session, &events);
    assert_eq!(timeline.branches.len(), 1);
    assert_eq!(timeline.branches[0].head_turn_id, Some(turn));
    let checkpoints = CheckpointListView::from_events(session, &events);
    assert_eq!(checkpoints.checkpoints.len(), 1);
    assert_eq!(checkpoints.checkpoints[0].turn_id, Some(turn));
    let restores = RestoreHistoryView::from_events(session, &events);
    assert_eq!(restores.restores.len(), 2);
    assert!(restores.restores[0].success);
    assert!(!restores.restores[1].success);
    assert_eq!(transcript.version, events.len() as u64 + 1);
    assert!(FileChangeSummaryView::new(session, branch)
        .changes
        .is_empty());
    assert_eq!(
        WorkspaceStateView::new(session, branch).current_head_turn_id,
        None
    );
    let bytes = serde_json::to_vec(&transcript).unwrap();
    for split in 0..=events.len() {
        let mut resumed = ChatTranscriptView::from_events(session, branch, &events[..split]);
        resumed.apply_events(&events[split..]);
        assert_eq!(
            serde_json::to_vec(&resumed).unwrap(),
            bytes,
            "split at {split}"
        );
    }
    let decoded: ChatTranscriptView = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        serde_json::to_value(decoded).unwrap(),
        serde_json::to_value(transcript).unwrap()
    );
}
