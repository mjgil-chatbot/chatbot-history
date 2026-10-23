use super::*;

pub(super) struct Graph {
    pub session: SessionId,
    pub branch: BranchId,
    pub turn: TurnId,
    pub checkpoint: CheckpointId,
    pub manifest: ManifestId,
}

pub(super) fn graph(store: &SqliteStore) -> Graph {
    let graph = Graph {
        session: SessionId::new(),
        branch: BranchId::new(),
        turn: TurnId::new(),
        checkpoint: CheckpointId::new(),
        manifest: ManifestId::new(),
    };
    store.create_session(graph.session, "/workspace").unwrap();
    store
        .create_branch(&branch(graph.session, graph.branch))
        .unwrap();
    store
        .create_turn(&turn(graph.session, graph.branch, graph.turn))
        .unwrap();
    store
        .create_checkpoint(&CheckpointInfo {
            id: graph.checkpoint,
            session_id: graph.session,
            branch_id: graph.branch,
            turn_id: Some(graph.turn),
            manifest_id: graph.manifest,
            reason: "before write".into(),
            created_at: "2026-10-25T00:00:00Z".into(),
        })
        .unwrap();
    store
        .create_manifest(&ManifestInfo {
            id: graph.manifest,
            session_id: graph.session,
            checkpoint_id: graph.checkpoint,
            manifest_data: r#"{"entries":{}}"#.into(),
            created_at: "2026-10-25T00:00:00Z".into(),
        })
        .unwrap();
    graph
}

pub(super) fn branch(session: SessionId, id: BranchId) -> BranchInfo {
    BranchInfo {
        id,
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
    }
}

pub(super) fn turn(session: SessionId, branch: BranchId, id: TurnId) -> TurnInfo {
    TurnInfo {
        id,
        session_id: session,
        branch_id: branch,
        parent_turn_id: None,
        actor: "User".into(),
        created_at: "2026-10-25T00:00:00Z".into(),
        finalized_at: None,
    }
}

pub(super) fn event(session: SessionId) -> Event {
    Event::SessionCreated(ai_history_events::SessionCreatedData {
        session_id: session,
        workspace_root: "/workspace".into(),
        timestamp: ai_history_core::Timestamp::now(),
    })
}

pub(super) fn context(turn: TurnId) -> ContextSnapshotRecord {
    ContextSnapshotRecord::new(
        turn,
        r#"{"files":["src/main.rs"]}"#.into(),
        2,
        3,
        4,
        5,
        6,
        7,
    )
    .with_system_prompt_hash("prompt-hash")
    .with_model_config(r#"{"provider":"fixture","model":"local"}"#)
}

pub(super) fn journal(store: &SqliteStore, session: SessionId) -> Vec<(i64, String)> {
    store
        .conn
        .prepare(
            "SELECT sequence_num,event_data FROM events WHERE session_id=?1 ORDER BY sequence_num",
        )
        .unwrap()
        .query_map(params![session.to_string()], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
}
