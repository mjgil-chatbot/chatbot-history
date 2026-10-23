use super::fixtures::*;
use super::*;

#[test]
fn malformed_required_id_returns_storage_error_instead_of_panicking() {
    let store = SqliteStore::in_memory().unwrap();
    let id = SessionId::new();
    store.create_session(id, "/workspace").unwrap();
    store
        .conn
        .execute("UPDATE sessions SET id='invalid-uuid'", [])
        .unwrap();
    assert!(matches!(store.list_sessions(), Err(CoreError::Storage(_))));
}

#[test]
fn malformed_branch_reference_and_ancestry_are_errors() {
    let store = SqliteStore::in_memory().unwrap();
    let graph = graph(&store);
    store
        .conn
        .execute("UPDATE branches SET head_turn_id='invalid-uuid'", [])
        .unwrap();
    assert!(matches!(
        store.get_branch(graph.branch),
        Err(CoreError::Storage(_))
    ));
    assert!(matches!(
        store.list_branches(graph.session),
        Err(CoreError::Storage(_))
    ));
    store
        .conn
        .execute("UPDATE branches SET head_turn_id=NULL, ancestry='{'", [])
        .unwrap();
    assert!(matches!(
        store.get_branch(graph.branch),
        Err(CoreError::Storage(_))
    ));
    assert!(matches!(
        store.list_branches(graph.session),
        Err(CoreError::Storage(_))
    ));
}

#[test]
fn malformed_message_metadata_and_negative_context_count_are_errors() {
    let store = SqliteStore::in_memory().unwrap();
    let graph = graph(&store);
    let message = MessageRecord::new(graph.turn, "UserMessageAdded", "User", "hello", 0);
    store.create_message(&message).unwrap();
    store
        .conn
        .execute("UPDATE messages SET metadata='{'", [])
        .unwrap();
    assert!(matches!(
        store.get_message(&message.id.to_string()),
        Err(CoreError::Storage(_))
    ));
    assert!(matches!(
        store.get_messages_for_turn(graph.turn),
        Err(CoreError::Storage(_))
    ));
    let context = context(graph.turn);
    store.create_context_snapshot(&context).unwrap();
    store
        .conn
        .execute("UPDATE context_snapshots SET selected_files_count=-1", [])
        .unwrap();
    assert!(matches!(
        store.get_context_snapshot(&context.id),
        Err(CoreError::Storage(_))
    ));
    assert!(matches!(
        store.get_context_snapshots_for_turn(graph.turn),
        Err(CoreError::Storage(_))
    ));
    assert!(matches!(
        store.list_context_snapshots_for_session(graph.session),
        Err(CoreError::Storage(_))
    ));
    assert!(matches!(
        store.get_latest_context_snapshot_for_turn(graph.turn),
        Err(CoreError::Storage(_))
    ));
}

#[test]
fn malformed_journal_is_reported_in_all_read_views_without_deleting_rows() {
    let store = SqliteStore::in_memory().unwrap();
    let graph = graph(&store);
    store
        .append_events(graph.session, graph.branch, &[event(graph.session)])
        .unwrap();
    store
        .conn
        .execute("UPDATE events SET event_data='{'", [])
        .unwrap();
    assert!(matches!(
        store.get_events(graph.session),
        Err(CoreError::Serialization(_))
    ));
    assert!(matches!(
        store.get_branch_events(graph.session, graph.branch),
        Err(CoreError::Serialization(_))
    ));
    assert!(matches!(store.get_events_since(graph.session, 0), Ok(events) if events.is_empty()));
    store
        .conn
        .execute("UPDATE events SET sequence_num=1", [])
        .unwrap();
    assert!(matches!(
        store.get_events_since(graph.session, 0),
        Err(CoreError::Serialization(_))
    ));
    assert_eq!(journal(&store, graph.session), vec![(1, "{".into())]);
}
