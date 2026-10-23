use super::fixtures::*;
use super::*;
use crate::UnitOfWork;

#[test]
fn unit_of_work_commits_nested_events_and_metadata_across_reopen() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("history.db");
    let session = SessionId::new();
    let branch_id = BranchId::new();
    let turn_id = TurnId::new();
    let checkpoint = CheckpointId::new();
    let manifest = ManifestId::new();
    {
        let store = SqliteStore::open(&path).unwrap();
        let mut work = UnitOfWork::new();
        work.create_session(session, "/workspace".into());
        work.create_branch(branch(session, branch_id));
        work.create_turn(turn(session, branch_id, turn_id));
        work.append_events(session, branch_id, vec![event(session), event(session)]);
        work.create_checkpoint(CheckpointInfo {
            id: checkpoint,
            session_id: session,
            branch_id,
            turn_id: Some(turn_id),
            manifest_id: manifest,
            reason: "atomic checkpoint".into(),
            created_at: "2026-10-25T00:00:00Z".into(),
        });
        work.move_branch_head(branch_id, turn_id);
        work.update_branch_head(branch_id, turn_id);
        work.update_session(session); // Compatibility: the existing operation has no metadata payload.
        work.commit(&store).unwrap();
        assert!(store.conn.is_autocommit());
        assert_eq!(
            journal(&store, session)
                .iter()
                .map(|r| r.0)
                .collect::<Vec<_>>(),
            vec![0, 1]
        );
    }
    let reopened = SqliteStore::open(&path).unwrap();
    assert_eq!(
        reopened
            .get_session(session)
            .unwrap()
            .unwrap()
            .workspace_root,
        "/workspace"
    );
    assert_eq!(
        reopened
            .get_branch(branch_id)
            .unwrap()
            .unwrap()
            .head_turn_id,
        Some(turn_id)
    );
    assert_eq!(
        reopened.get_turn(turn_id).unwrap().unwrap().branch_id,
        branch_id
    );
    assert_eq!(
        reopened
            .get_checkpoint(checkpoint)
            .unwrap()
            .unwrap()
            .manifest_id,
        manifest
    );
    assert_eq!(reopened.get_events(session).unwrap().len(), 2);
    assert_eq!(reopened.get_events_since(session, 0).unwrap().len(), 1);
    assert!(reopened
        .get_events_since(session, u64::MAX)
        .unwrap()
        .is_empty());
}

#[test]
fn later_failure_undoes_nested_events_and_head_without_consuming_sequence() {
    let store = SqliteStore::in_memory().unwrap();
    let graph = graph(&store);
    store
        .append_events(graph.session, graph.branch, &[event(graph.session)])
        .unwrap();
    let before = journal(&store, graph.session);
    let next_turn = TurnId::new();
    let mut failed = UnitOfWork::new();
    failed.create_turn(turn(graph.session, graph.branch, next_turn));
    failed.append_events(
        graph.session,
        graph.branch,
        vec![event(graph.session), event(graph.session)],
    );
    failed.move_branch_head(graph.branch, next_turn);
    failed.create_session(graph.session, "/duplicate".into());
    assert!(matches!(failed.commit(&store), Err(CoreError::Storage(_))));
    assert_eq!(journal(&store, graph.session), before);
    assert!(store.get_turn(next_turn).unwrap().is_none());
    assert!(store
        .get_branch(graph.branch)
        .unwrap()
        .unwrap()
        .head_turn_id
        .is_none());
    assert!(store.conn.is_autocommit());
    let mut retry = UnitOfWork::new();
    retry.create_turn(turn(graph.session, graph.branch, next_turn));
    retry.append_events(graph.session, graph.branch, vec![event(graph.session)]);
    retry.update_branch_head(graph.branch, next_turn);
    retry.commit(&store).unwrap();
    assert_eq!(
        journal(&store, graph.session)
            .iter()
            .map(|r| r.0)
            .collect::<Vec<_>>(),
        vec![0, 1]
    );
}

#[test]
fn failed_event_batch_rolls_back_only_its_own_scope() {
    let store = SqliteStore::in_memory().unwrap();
    let graph = graph(&store);
    store.conn.execute_batch("CREATE TRIGGER reject_second BEFORE INSERT ON events WHEN NEW.sequence_num=1 BEGIN SELECT RAISE(ABORT,'fixture rejection'); END;").unwrap();
    let outer = store.transaction().unwrap();
    store
        .update_session_title(graph.session, "outer survives")
        .unwrap();
    assert!(matches!(
        store.append_events(
            graph.session,
            graph.branch,
            &[event(graph.session), event(graph.session)]
        ),
        Err(CoreError::Storage(_))
    ));
    assert!(journal(&store, graph.session).is_empty());
    outer.commit().unwrap();
    assert_eq!(
        store.get_session(graph.session).unwrap().unwrap().title,
        "outer survives"
    );
    assert!(store.conn.is_autocommit());
    store
        .conn
        .execute_batch("DROP TRIGGER reject_second")
        .unwrap();
    store
        .append_events(graph.session, graph.branch, &[event(graph.session)])
        .unwrap();
    assert_eq!(
        journal(&store, graph.session)
            .iter()
            .map(|r| r.0)
            .collect::<Vec<_>>(),
        vec![0]
    );
}

#[test]
fn dropped_panicking_and_explicitly_rolled_back_guards_leave_no_writes() {
    let store = SqliteStore::in_memory().unwrap();
    let first = SessionId::new();
    {
        let _guard = store.transaction().unwrap();
        store.create_session(first, "/dropped").unwrap();
    }
    assert!(store.get_session(first).unwrap().is_none());
    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _guard = store.transaction().unwrap();
        store.create_session(first, "/panicking").unwrap();
        panic!("intentional unwind fixture");
    }));
    assert!(panic.is_err());
    assert!(store.get_session(first).unwrap().is_none());
    let guard = store.transaction().unwrap();
    store.create_session(first, "/rollback").unwrap();
    guard.rollback();
    assert!(store.get_session(first).unwrap().is_none());
    assert!(store.conn.is_autocommit());
}

#[test]
fn failed_deferred_constraint_commit_rolls_back_and_releases_connection() {
    let store = SqliteStore::in_memory().unwrap();
    let guard = store.transaction().unwrap();
    store
        .conn
        .execute_batch("PRAGMA defer_foreign_keys=ON")
        .unwrap();
    let orphan_session = SessionId::new();
    store
        .create_branch(&branch(orphan_session, BranchId::new()))
        .unwrap();
    assert!(matches!(guard.commit(), Err(CoreError::Storage(_))));
    assert!(store.list_branches(orphan_session).unwrap().is_empty());
    assert!(store.conn.is_autocommit());
    let guard = store.transaction().unwrap();
    store.create_session(orphan_session, "/retry").unwrap();
    guard.commit().unwrap();
}

#[test]
fn sequence_exhaustion_and_invalid_parent_do_not_modify_the_journal() {
    let store = SqliteStore::in_memory().unwrap();
    let graph = graph(&store);
    assert!(matches!(
        store.append_events(graph.session, BranchId::new(), &[event(graph.session)]),
        Err(CoreError::Storage(_))
    ));
    assert!(journal(&store, graph.session).is_empty());
    store
        .append_events(graph.session, graph.branch, &[event(graph.session)])
        .unwrap();
    store
        .conn
        .execute("UPDATE events SET sequence_num=?1", [i64::MAX])
        .unwrap();
    let before = journal(&store, graph.session);
    assert!(matches!(
        store.append_events(graph.session, graph.branch, &[event(graph.session)]),
        Err(CoreError::InvalidSequence(_))
    ));
    assert_eq!(journal(&store, graph.session), before);
    assert!(store.conn.is_autocommit());
}
