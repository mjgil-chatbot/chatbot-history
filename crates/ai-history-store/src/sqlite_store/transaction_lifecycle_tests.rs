use super::*;
use crate::UnitOfWork;

fn seed(store: &SqliteStore) -> (SessionId, BranchId) {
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
    (session, branch)
}

fn event(session: SessionId) -> Event {
    Event::SessionCreated(ai_history_events::SessionCreatedData {
        session_id: session,
        workspace_root: "/workspace".into(),
        timestamp: ai_history_core::Timestamp::now(),
    })
}

#[test]
fn failed_unit_of_work_undoes_prior_writes_and_allows_retry() {
    let store = SqliteStore::in_memory().unwrap();
    let (session, branch) = seed(&store);
    let turn = TurnInfo {
        id: TurnId::new(),
        session_id: session,
        branch_id: branch,
        parent_turn_id: None,
        actor: "User".into(),
        created_at: "2026-10-25T00:00:00Z".into(),
        finalized_at: None,
    };
    let mut failed = UnitOfWork::new();
    failed.create_turn(turn.clone());
    failed.create_session(session, "/duplicate".into());
    assert!(matches!(failed.commit(&store), Err(CoreError::Storage(_))));
    assert!(store.get_turn(turn.id).unwrap().is_none());
    let mut retry = UnitOfWork::new();
    retry.create_turn(turn.clone());
    retry.commit(&store).unwrap();
    assert_eq!(store.get_turn(turn.id).unwrap().unwrap().actor, "User");
}

#[test]
fn appended_events_are_committed_and_visible_after_reopen() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("history.db");
    let (session, branch) = {
        let store = SqliteStore::open(&path).unwrap();
        let (session, branch) = seed(&store);
        store
            .append_events(session, branch, &[event(session)])
            .unwrap();
        assert!(store.conn.is_autocommit());
        (session, branch)
    };
    let reopened = SqliteStore::open(&path).unwrap();
    assert_eq!(
        reopened.get_branch_events(session, branch).unwrap().len(),
        1
    );
}
