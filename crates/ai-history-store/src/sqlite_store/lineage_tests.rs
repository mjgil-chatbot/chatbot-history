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
