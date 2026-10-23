use super::fixtures::*;
use super::*;

#[test]
fn message_and_context_integer_overflow_is_rejected_without_insertion() {
    let store = SqliteStore::in_memory().unwrap();
    let graph = graph(&store);
    let message = MessageRecord::new(graph.turn, "UserMessageAdded", "User", "overflow", u64::MAX);
    assert!(matches!(
        store.create_message(&message),
        Err(CoreError::Storage(_))
    ));
    assert!(store.get_messages_for_turn(graph.turn).unwrap().is_empty());
    let mut snapshot = context(graph.turn);
    snapshot.selected_files_count = usize::MAX;
    assert!(matches!(
        store.create_context_snapshot(&snapshot),
        Err(CoreError::Storage(_))
    ));
    assert!(store.get_context_snapshot(&snapshot.id).unwrap().is_none());
}

#[test]
fn missing_context_table_produces_errors_instead_of_empty_results() {
    let store = SqliteStore::in_memory().unwrap();
    store
        .conn
        .execute_batch("DROP TABLE context_snapshots")
        .unwrap();
    let turn = TurnId::new();
    assert!(matches!(
        store.get_context_snapshot("missing"),
        Err(CoreError::Storage(_))
    ));
    assert!(matches!(
        store.get_context_snapshots_for_turn(turn),
        Err(CoreError::Storage(_))
    ));
    assert!(matches!(
        store.list_context_snapshots_for_session(SessionId::new()),
        Err(CoreError::Storage(_))
    ));
    assert!(matches!(
        store.get_latest_context_snapshot_for_turn(turn),
        Err(CoreError::Storage(_))
    ));
    assert!(matches!(
        store.delete_context_snapshots_for_turn(turn),
        Err(CoreError::Storage(_))
    ));
    assert!(matches!(
        store.create_context_snapshot(&context(turn)),
        Err(CoreError::Storage(_))
    ));
}

#[test]
fn malformed_state_and_message_identifiers_are_storage_errors() {
    let store = SqliteStore::in_memory().unwrap();
    let graph = graph(&store);
    store.set_active_session_id(graph.session).unwrap();
    store
        .set_active_branch_id(graph.session, graph.branch)
        .unwrap();
    store
        .conn
        .execute("UPDATE app_state SET value='invalid-uuid'", [])
        .unwrap();
    assert!(matches!(
        store.get_active_session_id(),
        Err(CoreError::Storage(_))
    ));
    assert!(matches!(
        store.get_active_branch_id(graph.session),
        Err(CoreError::Storage(_))
    ));
    store
        .set_cursor(graph.session, graph.branch, graph.turn)
        .unwrap();
    store
        .conn
        .execute("UPDATE cursor_position SET turn_id='invalid-uuid'", [])
        .unwrap();
    assert!(matches!(
        store.get_cursor(graph.session, graph.branch),
        Err(CoreError::Storage(_))
    ));
    let message = MessageRecord::new(graph.turn, "UserMessageAdded", "User", "hello", 0);
    store.create_message(&message).unwrap();
    store
        .conn
        .execute("UPDATE messages SET id='invalid-uuid'", [])
        .unwrap();
    assert!(matches!(
        store.get_message("invalid-uuid"),
        Err(CoreError::Storage(_))
    ));
    assert!(matches!(
        store.get_messages_for_turn(graph.turn),
        Err(CoreError::Storage(_))
    ));
}

#[test]
fn journal_row_type_and_sequence_corruption_are_not_silently_skipped() {
    let store = SqliteStore::in_memory().unwrap();
    let graph = graph(&store);
    store
        .append_events(graph.session, graph.branch, &[event(graph.session)])
        .unwrap();
    store
        .conn
        .execute(
            "UPDATE events SET event_data=?1, sequence_num=1",
            [vec![0xff_u8]],
        )
        .unwrap();
    assert!(matches!(
        store.get_events(graph.session),
        Err(CoreError::Storage(_))
    ));
    assert!(matches!(
        store.get_branch_events(graph.session, graph.branch),
        Err(CoreError::Storage(_))
    ));
    assert!(matches!(
        store.get_events_since(graph.session, 0),
        Err(CoreError::Storage(_))
    ));
    store
        .conn
        .execute("UPDATE events SET sequence_num='invalid'", [])
        .unwrap();
    assert!(matches!(
        store.append_events(graph.session, graph.branch, &[event(graph.session)]),
        Err(CoreError::Storage(_))
    ));
    assert!(store.conn.is_autocommit());
    let count: i64 = store
        .conn
        .query_row("SELECT COUNT(*) FROM events", [], |r| r.get(0))
        .unwrap();
    assert_eq!(count, 1);
}
