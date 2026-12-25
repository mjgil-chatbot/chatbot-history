use super::fixtures::*;
use super::*;

#[test]
fn branch_lineage_flags_and_cascade_deletion_survive_reopen() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("history.db");
    let (graph, protected_id) = {
        let store = SqliteStore::open(&path).unwrap();
        let graph = graph(&store);
        let mut child = branch(graph.session, BranchId::new());
        child.name = "fork".into();
        child.parent_branch_id = Some(graph.branch);
        child.created_from_turn_id = Some(graph.turn);
        child.head_turn_id = Some(graph.turn);
        child.ancestry = vec![graph.branch];
        child.protected = true;
        child.archived = true;
        child.abandoned_future = true;
        store.create_branch(&child).unwrap();
        store
            .create_message(&MessageRecord::new(
                graph.turn,
                "UserMessageAdded",
                "User",
                "hello",
                0,
            ))
            .unwrap();
        store.create_context_snapshot(&context(graph.turn)).unwrap();
        (graph, child.id)
    };
    let store = SqliteStore::open(&path).unwrap();
    let child = store.get_branch(protected_id).unwrap().unwrap();
    assert_eq!(child.parent_branch_id, Some(graph.branch));
    assert_eq!(child.created_from_turn_id, Some(graph.turn));
    assert_eq!(child.head_turn_id, Some(graph.turn));
    assert!(child.protected && child.archived && child.abandoned_future);
    assert_eq!(
        store.get_branch_ancestry(protected_id).unwrap(),
        vec![graph.branch]
    );
    assert!(store
        .get_branch_ancestry(BranchId::new())
        .unwrap()
        .is_empty());
    let listed = store.list_branches(graph.session).unwrap();
    let listed = listed.iter().find(|b| b.id == protected_id).unwrap();
    assert!(listed.protected && listed.archived && listed.abandoned_future);
    assert!(matches!(
        store.delete_branch(protected_id, graph.branch),
        Err(CoreError::Validation(_))
    ));
    assert!(store.get_branch(protected_id).unwrap().is_some());
    let ordinary = branch(graph.session, BranchId::new());
    store.create_branch(&ordinary).unwrap();
    store.delete_branch(ordinary.id, graph.branch).unwrap();
    assert!(store.get_branch(ordinary.id).unwrap().is_none());
    store.delete_session(graph.session).unwrap();
    assert!(store.get_session(graph.session).unwrap().is_none());
    assert!(store.list_branches(graph.session).unwrap().is_empty());
    assert!(store.get_turn(graph.turn).unwrap().is_none());
    assert!(store.get_checkpoint(graph.checkpoint).unwrap().is_none());
    assert!(store.get_manifest(graph.manifest).unwrap().is_none());
    assert!(store.get_messages_for_turn(graph.turn).unwrap().is_empty());
    assert!(store
        .get_context_snapshots_for_turn(graph.turn)
        .unwrap()
        .is_empty());
}

#[test]
fn branch_ancestry_chain_is_persisted_and_active_branch_is_protected() {
    use crate::sqlite_store::SqliteStore;
    use crate::traits::{BranchInfo, SessionStore};
    use ai_history_core::{BranchId, SessionId};

    let store = SqliteStore::in_memory().unwrap();
    let session = SessionId::new();
    store.create_session(session, "/workspace").unwrap();
    let main = BranchId::new();
    store
        .create_branch(&BranchInfo {
            id: main,
            session_id: session,
            name: "main".into(),
            parent_branch_id: None,
            created_from_turn_id: None,
            head_turn_id: None,
            ancestry: vec![],
            protected: false,
            archived: false,
            abandoned_future: false,
            created_at: "2026-01-01T00:00:00Z".into(),
        })
        .unwrap();
    let child = BranchId::new();
    store
        .create_branch(&BranchInfo {
            id: child,
            session_id: session,
            name: "child".into(),
            parent_branch_id: Some(main),
            created_from_turn_id: None,
            head_turn_id: None,
            ancestry: vec![],
            protected: false,
            archived: false,
            abandoned_future: false,
            created_at: "2026-01-01T00:00:01Z".into(),
        })
        .unwrap();
    let grandchild = BranchId::new();
    store
        .create_branch(&BranchInfo {
            id: grandchild,
            session_id: session,
            name: "grandchild".into(),
            parent_branch_id: Some(child),
            created_from_turn_id: None,
            head_turn_id: None,
            ancestry: vec![],
            protected: false,
            archived: false,
            abandoned_future: false,
            created_at: "2026-01-01T00:00:02Z".into(),
        })
        .unwrap();

    assert_eq!(store.get_branch(child).unwrap().unwrap().ancestry, vec![main]);
    assert_eq!(
        store.get_branch(grandchild).unwrap().unwrap().ancestry,
        vec![child, main]
    );
    assert_eq!(store.get_branch_ancestry(grandchild).unwrap(), vec![child, main]);

    let err = store.delete_branch(main, main);
    assert!(err.is_err(), "active branch deletion must be rejected");
    store.set_active_branch_id(session, main).unwrap();
    let err = store.delete_branch(main, child);
    assert!(err.is_err(), "session's active branch must be protected too");
    store.delete_branch(child, main).unwrap();
    assert!(store.get_branch(child).unwrap().is_none());
}
