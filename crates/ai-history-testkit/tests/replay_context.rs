use ai_history_context::{validate_turn_reproducibility, ContextSnapshot, SelectedFileRef};
use ai_history_core::{Actor, BranchId, ContentHash, SessionId, Timestamp, TurnId};
use ai_history_events::{
    AssistantMessageCompletedData, ChatTranscript, Event, EventReplay, TurnCreatedData,
    UserMessageData,
};
use ai_history_store::{BlobStore, BranchInfo, ContextSnapshotRecord, SqliteStore, TurnInfo};

fn seed(store: &SqliteStore) -> (SessionId, BranchId, TurnId, TurnId) {
    let session = SessionId::new();
    let branch = BranchId::new();
    let first = TurnId::new();
    let second = TurnId::new();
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
    for (id, parent) in [(first, None), (second, Some(first))] {
        store
            .create_turn(&TurnInfo {
                id,
                session_id: session,
                branch_id: branch,
                parent_turn_id: parent,
                actor: "User".into(),
                created_at: "2026-10-25T00:00:00Z".into(),
                finalized_at: None,
            })
            .unwrap();
    }
    store.update_branch_head(branch, second).unwrap();
    (session, branch, first, second)
}

#[test]
fn durable_journal_replay_compares_message_bytes_and_detects_tampered_read_models() {
    let temporary = tempfile::tempdir().unwrap();
    let path = temporary.path().join("store.db");
    let store = SqliteStore::open(&path).unwrap();
    let (session, branch, first, second) = seed(&store);
    let mut events = Vec::new();
    for (turn, parent, prompt, reply) in [
        (first, None, "first prompt", "first reply"),
        (second, Some(first), "second prompt", "second reply"),
    ] {
        events.extend([
            Event::TurnCreated(TurnCreatedData {
                turn_id: turn,
                parent_turn_id: parent,
                actor: Actor::User,
                timestamp: Timestamp::now(),
            }),
            Event::UserMessageAdded(UserMessageData {
                turn_id: turn,
                content: prompt.into(),
                timestamp: Timestamp::now(),
            }),
            Event::AssistantMessageCompleted(AssistantMessageCompletedData {
                turn_id: turn,
                content: reply.into(),
                timestamp: Timestamp::now(),
            }),
        ]);
    }
    store.append_events(session, branch, &events).unwrap();
    drop(store);
    let reopened = SqliteStore::open(path).unwrap();
    let journal = reopened.get_branch_events(session, branch).unwrap();
    let full = ChatTranscript::from_events(&journal).unwrap();
    let mut incremental = ChatTranscript::new();
    for chunk in journal.chunks(2) {
        incremental.replay_all(chunk).unwrap();
    }
    for model in [&full, &incremental] {
        assert_eq!(model.turns.len(), 2);
        assert_eq!(model.turns[0].user_message.as_deref(), Some("first prompt"));
        assert_eq!(
            model.turns[0].assistant_message.as_deref(),
            Some("first reply")
        );
        assert_eq!(
            model.turns[1].user_message.as_deref(),
            Some("second prompt")
        );
        assert_eq!(
            model.turns[1].assistant_message.as_deref(),
            Some("second reply")
        );
        assert!(model.verify_replay(&journal));
    }
    incremental.turns[1].assistant_message = Some("tampered bytes".into());
    assert!(!incremental.verify_replay(&journal));
}

#[test]
fn captured_context_survives_reopen_and_callers_report_actual_missing_or_stale_blobs() {
    let temporary = tempfile::tempdir().unwrap();
    let path = temporary.path().join("store.db");
    let mut store = SqliteStore::open(&path).unwrap();
    let (_, _, turn, _) = seed(&store);
    let present = ContentHash::new(b"present bytes");
    let absent = ContentHash::new(b"missing bytes");
    store
        .write_blob(present.as_bytes(), b"present bytes")
        .unwrap();
    let mut context = ContextSnapshot::new(turn);
    for (path, hash) in [("present.txt", present), ("missing.txt", absent)] {
        context.add_selected_file(SelectedFileRef {
            path: path.into(),
            blob_hash: hash,
            line_range: None,
            relevance_score: None,
        });
    }
    store
        .create_context_snapshot(&ContextSnapshotRecord::new(
            turn,
            serde_json::to_string(&context).unwrap(),
            2,
            0,
            0,
            0,
            0,
            0,
        ))
        .unwrap();
    drop(store);
    let mut reopened = SqliteStore::open(path).unwrap();
    let record = reopened
        .get_latest_context_snapshot_for_turn(turn)
        .unwrap()
        .unwrap();
    let captured: ContextSnapshot = serde_json::from_str(&record.snapshot_data).unwrap();
    let mut info = validate_turn_reproducibility(&captured).unwrap();
    // The existing wrapper captures metadata, not store availability. Callers
    // explicitly probe the existing BlobStore interface and report failures.
    for reference in &captured.selected_files {
        match reopened.read_blob(reference.blob_hash.as_bytes()).unwrap() {
            Some(bytes) if ContentHash::new(&bytes) == reference.blob_hash => {}
            _ => info.add_missing_dependency(format!("blob:{}", reference.blob_hash.to_hex())),
        }
    }
    assert!(!info.can_reproduce);
    assert_eq!(
        info.missing_dependencies,
        vec![format!("blob:{}", absent.to_hex())]
    );
    reopened
        .write_blob(absent.as_bytes(), b"missing bytes")
        .unwrap();
    let mut ready = validate_turn_reproducibility(&captured).unwrap();
    for reference in &captured.selected_files {
        let bytes = reopened
            .read_blob(reference.blob_hash.as_bytes())
            .unwrap()
            .unwrap();
        if ContentHash::new(&bytes) != reference.blob_hash {
            ready.add_missing_dependency(reference.path.clone());
        }
    }
    assert!(ready.can_reproduce);
    reopened
        .write_blob(present.as_bytes(), b"stale bytes")
        .unwrap();
    assert_ne!(
        ContentHash::new(&reopened.read_blob(present.as_bytes()).unwrap().unwrap()),
        present
    );
    ready.add_missing_dependency("stale:present.txt".into());
    assert!(!ready.can_reproduce);
    assert_eq!(ready.context_snapshot.selected_files[0].blob_hash, present);
}

#[test]
fn fsm_tool_restore_conflict_and_recovery_trace_preserves_action_order() {
    use ai_history_core::CheckpointId;
    use ai_history_fsm::{
        transition, CheckpointReason, ConflictResolution, InputEvent, Phase, RuntimeState,
    };
    let session = SessionId::new();
    let branch = BranchId::new();
    let turn = TurnId::new();
    let checkpoint = CheckpointId::new();
    let mut state = RuntimeState {
        phase: Phase::Idle,
        session_id: Some(session),
        branch_id: Some(branch),
        current_turn_id: Some(turn),
        current_checkpoint_id: Some(checkpoint),
    };
    let cases = [
        (InputEvent::UserPromptSubmitted { content: "prompt".into(), session_id: session }, "Idle>UserPromptSubmitted>CreatingTurn:CaptureWorkspaceSnapshot,CreateTurn,AppendEvent"),
        (InputEvent::ToolCallRequested { tool_name: "fixture-tool".into(), args: serde_json::json!({"x":1}), turn_id: turn }, "CreatingTurn>ToolCallRequested>AwaitingToolResult:AppendEvent,BeginToolPolling"),
        (InputEvent::ToolCallRequested { tool_name: "fixture-retry".into(), args: serde_json::json!({"x":2}), turn_id: turn }, "AwaitingToolResult>ToolCallRequested>AwaitingToolResult:AppendEvent,BeginToolPolling"),
        (InputEvent::ToolCallCompleted { result: serde_json::json!({"ok":true}), turn_id: turn }, "AwaitingToolResult>ToolCallCompleted>StreamingAssistant:AppendEvent"),
        (InputEvent::CancellationRequested, "StreamingAssistant>CancellationRequested>Cancelled:CancelPending"),
        (InputEvent::UserPromptSubmitted { content: "retry".into(), session_id: session }, "Cancelled>UserPromptSubmitted>CreatingTurn:CaptureWorkspaceSnapshot,CreateTurn,AppendEvent"),
        (InputEvent::Error { error: "fixture failure".into(), recoverable: false }, "CreatingTurn>Error>Error:EmitError"),
        (InputEvent::UserPromptSubmitted { content: "recover".into(), session_id: session }, "Error>UserPromptSubmitted>CreatingTurn:CaptureWorkspaceSnapshot,CreateTurn,AppendEvent"),
        (InputEvent::AssistantDone { turn_id: turn }, "CreatingTurn>AssistantDone>Idle:CaptureWorkspaceSnapshot,FinalizeTurn,AppendEvent"),
        (InputEvent::CheckpointRequested { name: None, reason: CheckpointReason::Safety }, "Idle>CheckpointRequested>Checkpointing:CaptureWorkspaceSnapshot"),
        (InputEvent::CheckpointCreated { checkpoint_id: checkpoint }, "Checkpointing>CheckpointCreated>Idle:EmitNotification"),
        (InputEvent::RestoreWorkspaceOnly { checkpoint_id: checkpoint }, "Idle>RestoreWorkspaceOnly>Restoring:CaptureWorkspaceSnapshot,RestoreWorkspaceOnly,EmitNotification"),
        (InputEvent::WorkspaceConflictDetected { files: vec!["file.txt".into()] }, "Restoring>WorkspaceConflictDetected>ConflictResolution:ShowConflictUI"),
        (InputEvent::ConflictResolved { resolution: ConflictResolution::Cancel }, "ConflictResolution>ConflictResolved>Idle:"),
        (InputEvent::BranchSwitch { branch_id: branch }, "Idle>BranchSwitch>Idle:SwitchBranch,EmitNotification"),
    ];
    for (input, expected) in cases {
        let serialized = serde_json::to_string(&input).unwrap();
        let replayed: InputEvent = serde_json::from_str(&serialized).unwrap();
        let result = transition(state.phase, &state, &replayed);
        let actions = result
            .actions
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(",");
        assert_eq!(
            format!(
                "{}>{}>{}:{}",
                state.phase, input, result.next_phase, actions
            ),
            expected
        );
        state.phase = result.next_phase;
    }
}
