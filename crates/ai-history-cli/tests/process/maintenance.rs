use super::*;
use ai_history_core::{Actor, BlobId, ManifestId, Timestamp, TurnId};
use ai_history_events::{Event, TurnCreatedData};

#[test]
fn populated_export_and_validation_failures_keep_actual_source_and_destination_state() {
    let fixture = Fixture::new();
    let session = fixture.init();
    let checkpoint = fixture.checkpoint(session);
    let store = fixture.store();
    let branch = store.list_branches(session).unwrap()[0].id;
    let turn = TurnId::new();
    let event = Event::TurnCreated(TurnCreatedData {
        turn_id: turn,
        parent_turn_id: None,
        actor: Actor::User,
        timestamp: Timestamp::now(),
    });
    store
        .append_events(session, branch, &[event.clone(), event.clone()])
        .unwrap();
    let output = fixture.temporary.path().join("populated.json");
    let export = fixture.ok(&[
        "export",
        "--output",
        output.to_str().unwrap(),
        "--include-blobs",
    ]);
    assert!(export.contains("1 checkpoints"));
    let mut package: ai_history_core::export::ExportPackage =
        serde_json::from_slice(&fs::read(&output).unwrap()).unwrap();
    assert_eq!(package.checkpoints[0].id, checkpoint);
    // Current archive export uses the strictly-after-zero event query and its
    // placeholder sequence/branch projection; this is not a lossless archive.
    assert_eq!(package.events.len(), 1);
    assert_eq!(
        serde_json::from_str::<Event>(&package.events[0].event_data)
            .unwrap()
            .checksum(),
        event.checksum()
    );
    assert_eq!(package.events[0].checksum, event.checksum());
    let destination = Fixture::new();
    package.events[0].checksum = "invalid".into();
    fs::write(&output, serde_json::to_vec(&package).unwrap()).unwrap();
    destination.error(
        &["import", "--input", output.to_str().unwrap()],
        1,
        "invalid checksums",
    );
    package.events[0].checksum = event.checksum();
    package.blobs.push(ai_history_core::export::BlobExport {
        id: BlobId::new(),
        session_id: session,
        hash: "invalid".into(),
        size: 1,
        content: vec![1],
        created_at: "2026-10-25T00:00:00Z".into(),
    });
    fs::write(&output, serde_json::to_vec(&package).unwrap()).unwrap();
    destination.error(
        &["import", "--input", output.to_str().unwrap()],
        1,
        "invalid blob hashes",
    );
    package.blobs.clear();
    package.branches[0].session_id = SessionId::new();
    fs::write(&output, serde_json::to_vec(&package).unwrap()).unwrap();
    destination.error(
        &["import", "--input", output.to_str().unwrap()],
        1,
        "invalid references",
    );
    assert!(destination.store().list_sessions().unwrap().is_empty());
    assert_eq!(store.list_checkpoints(session).unwrap().len(), 1);
    fixture.error(
        &["import", "--input", fixture.workspace.to_str().unwrap()],
        1,
        "Failed to read import file",
    );
}

#[test]
fn doctor_and_verify_report_checkpoint_specific_and_unrelated_store_corruption() {
    let fixture = Fixture::new();
    let session = fixture.init();
    let checkpoint = fixture.checkpoint(session);
    let id = checkpoint.to_string();
    assert!(fixture.ok(&["verify"]).contains("verification passed"));
    let connection = rusqlite::Connection::open(fixture.db_path()).unwrap();
    let original: String = connection
        .query_row(
            "SELECT manifest_id FROM checkpoints WHERE id = ?1",
            [&id],
            |row| row.get(0),
        )
        .unwrap();
    connection
        .execute_batch("PRAGMA foreign_keys = OFF")
        .unwrap();
    connection
        .execute(
            "UPDATE checkpoints SET manifest_id = ?1 WHERE id = ?2",
            rusqlite::params![ManifestId::new().to_string(), id],
        )
        .unwrap();
    for args in [vec!["doctor"], vec!["doctor", "--fix"]] {
        fixture.error(&args, 1, "auto-fix not yet implemented");
    }
    fixture.error(&["verify", &id], 1, "references non-existent manifest");
    fixture.error(&["verify"], 1, "verification FAILED");
    connection
        .execute(
            "UPDATE checkpoints SET manifest_id = ?1 WHERE id = ?2",
            rusqlite::params![original, id],
        )
        .unwrap();
    let store = fixture.store();
    let branch = store.list_branches(session).unwrap()[0].id;
    store
        .append_events(
            session,
            branch,
            &[Event::TurnCreated(TurnCreatedData {
                turn_id: TurnId::new(),
                parent_turn_id: None,
                actor: Actor::User,
                timestamp: Timestamp::now(),
            })],
        )
        .unwrap();
    connection
        .execute("UPDATE events SET checksum = 'corrupt'", [])
        .unwrap();
    fixture.error(&["verify", &id], 1, "store integrity issues present");
    fixture.error(&["doctor"], 1, "1 issues found");
    assert_eq!(
        fixture.store().list_checkpoints(session).unwrap()[0]
            .manifest_id
            .to_string(),
        original
    );
}

#[test]
fn recovery_diagnoses_committed_and_pending_turns_without_claiming_durable_repair() {
    let fixture = Fixture::new();
    assert!(fixture.ok(&["recover"]).contains("No sessions found"));
    let session = fixture.init();
    let store = fixture.store();
    let branch = store.list_branches(session).unwrap()[0].id;
    let completed = TurnId::new();
    let pending = TurnId::new();
    for turn in [completed, pending] {
        store
            .create_turn(&ai_history_store::TurnInfo {
                id: turn,
                session_id: session,
                branch_id: branch,
                parent_turn_id: None,
                actor: "User".into(),
                created_at: "2026-10-25T00:00:00Z".into(),
                finalized_at: None,
            })
            .unwrap();
        store
            .append_events(
                session,
                branch,
                &[Event::TurnCreated(TurnCreatedData {
                    turn_id: turn,
                    parent_turn_id: None,
                    actor: Actor::User,
                    timestamp: Timestamp::now(),
                })],
            )
            .unwrap();
    }
    store.finalize_turn(completed).unwrap();
    let connection = rusqlite::Connection::open(fixture.db_path()).unwrap();
    for (sequence, turn) in [(0, completed), (1, pending)] {
        connection
            .execute(
                "UPDATE events SET turn_id = ?1 WHERE sequence_num = ?2",
                rusqlite::params![turn.to_string(), sequence],
            )
            .unwrap();
    }
    let states = store.detect_recovery_state(session).unwrap();
    assert_eq!(states.len(), 2);
    assert_eq!(store.find_incomplete_turns(session).unwrap()[0].id, pending);
    assert!(fixture.ok(&["recover"]).contains("Recovery would succeed"));
    assert!(fixture
        .ok(&["recover", "--execute"])
        .contains("Recovery completed successfully"));
    // Existing RecoveryExecutor returns action results without store mutations.
    // Assert the durable state rather than advertising rollback implementation.
    assert!(fixture
        .store()
        .get_turn(pending)
        .unwrap()
        .unwrap()
        .finalized_at
        .is_none());
    assert_eq!(fixture.store().get_events(session).unwrap().len(), 2);
}

#[cfg(target_os = "linux")]
#[test]
fn export_reports_write_failure_without_mutating_source_records() {
    let fixture = Fixture::new();
    let session = fixture.init();
    fixture.error(
        &["export", "--output", "/dev/full"],
        1,
        "Failed to write export file",
    );
    assert!(fixture.store().get_session(session).unwrap().is_some());
}
