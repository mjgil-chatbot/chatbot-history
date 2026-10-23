use ai_history_core::{CheckpointId, SessionId};
use ai_history_snapshot::Manifest;
use ai_history_store::{BlobStore, SqliteStore};
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

struct Fixture {
    temporary: tempfile::TempDir,
    workspace: PathBuf,
}
impl Fixture {
    fn new() -> Self {
        let temporary = tempfile::tempdir().unwrap();
        let workspace = temporary.path().join("workspace");
        fs::create_dir(&workspace).unwrap();
        Self {
            temporary,
            workspace,
        }
    }
    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_ai-history"))
            .arg("--workspace")
            .arg(&self.workspace)
            .args(args)
            .env_remove("RUST_LOG")
            .env("NO_COLOR", "1")
            .current_dir(self.temporary.path())
            .output()
            .unwrap()
    }
    fn ok(&self, args: &[&str]) -> String {
        let output = self.run(args);
        assert_eq!(
            output.status.code(),
            Some(0),
            "{:?}: {}",
            args,
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            output.stderr.is_empty(),
            "{:?}: {}",
            args,
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }
    fn error(&self, args: &[&str], code: i32, message: &str) {
        let output = self.run(args);
        assert_eq!(
            output.status.code(),
            Some(code),
            "{:?}: stdout={} stderr={}",
            args,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(output.stdout.is_empty(), "unexpected stdout for {:?}", args);
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(message),
            "{:?}: {}",
            args,
            String::from_utf8_lossy(&output.stderr)
        );
    }
    fn db_path(&self) -> PathBuf {
        self.workspace.join(".ai-history/store.db")
    }
    fn store(&self) -> SqliteStore {
        SqliteStore::open(self.db_path()).unwrap()
    }
    fn init(&self) -> SessionId {
        assert!(self.ok(&["init"]).contains("Initialized session"));
        self.store().list_sessions().unwrap()[0].id
    }
    fn checkpoint(&self, session: SessionId) -> CheckpointId {
        assert!(self
            .ok(&[
                "checkpoint",
                "--name",
                "fixture",
                "--reason",
                "process fixture"
            ])
            .contains("Created checkpoint"));
        self.store().list_checkpoints(session).unwrap()[0].id
    }
}

#[test]
fn help_and_malformed_arguments_have_native_exit_codes_without_creating_a_store() {
    let fixture = Fixture::new();
    let help = fixture.ok(&["--help"]);
    for command in [
        "init",
        "checkpoint",
        "restore",
        "fork",
        "diff",
        "gc",
        "export",
        "import",
    ] {
        assert!(help.contains(command));
    }
    fixture.error(&["unknown-command"], 2, "unrecognized subcommand");
    fixture.error(&["restore"], 2, "required");
    fixture.error(
        &["restore", "invalid", "--mode", "invalid"],
        2,
        "invalid value",
    );
    fixture.error(&["navigate-back", "-1"], 2, "unexpected argument");
    assert!(!fixture.db_path().exists());
}

#[test]
fn init_persists_the_requested_title_and_main_branch() {
    let fixture = Fixture::new();
    let text = fixture.ok(&["init", "--title", "process title"]);
    let store = fixture.store();
    let sessions = store.list_sessions().unwrap();
    assert_eq!(sessions.len(), 1);
    assert!(text.contains(&sessions[0].id.to_string()));
    assert_eq!(sessions[0].title, "process title");
    assert_eq!(store.list_branches(sessions[0].id).unwrap()[0].name, "main");
}

#[test]
fn checkpoint_branch_diff_and_restore_round_trip_real_bytes_and_safety_state() {
    let fixture = Fixture::new();
    fs::write(fixture.workspace.join("file.txt"), b"checkpoint bytes\n").unwrap();
    let session = fixture.init();
    let checkpoint = fixture.checkpoint(session);
    let id = checkpoint.to_string();
    assert!(fixture.ok(&["list-checkpoints"]).contains(&id));
    assert!(fixture
        .ok(&["fork", &id, "--name", "topic"])
        .contains("Forked branch 'topic'"));
    let branches = fixture.ok(&["branches"]);
    assert!(branches.contains("main") && branches.contains("topic"));
    let store = fixture.store();
    let cp = store.get_checkpoint(checkpoint).unwrap().unwrap();
    let manifest: Manifest = serde_json::from_str(
        &store
            .get_manifest(cp.manifest_id)
            .unwrap()
            .unwrap()
            .manifest_data,
    )
    .unwrap();
    let hash = manifest.entries["file.txt"].blob_hash;
    assert_eq!(
        store.read_blob(hash.as_bytes()).unwrap().as_deref(),
        Some(b"checkpoint bytes\n".as_slice())
    );
    drop(store);
    fs::write(fixture.workspace.join("file.txt"), b"dirty bytes\n").unwrap();
    fs::write(fixture.workspace.join("extra.txt"), b"extra bytes").unwrap();
    let diff = fixture.ok(&["diff", "--checkpoint-id", &id, "--files-only"]);
    assert!(diff.contains("Modified: file.txt"), "{}", diff);
    assert!(diff.contains("Added: extra.txt"), "{}", diff);
    assert!(fixture
        .ok(&["diff", "--checkpoint-id", &id])
        .contains("Modified: 1"));
    assert!(fixture
        .ok(&["restore", &id, "--mode", "workspace-only"])
        .contains("Restored checkpoint"));
    assert_eq!(
        fs::read(fixture.workspace.join("file.txt")).unwrap(),
        b"checkpoint bytes\n"
    );
    assert!(!fixture.workspace.join("extra.txt").exists());
    let store = fixture.store();
    let safety = store
        .list_checkpoints(session)
        .unwrap()
        .into_iter()
        .find(|cp| cp.id != checkpoint)
        .unwrap();
    let saved = store.get_manifest(safety.manifest_id).unwrap().unwrap();
    let manifest: Manifest = serde_json::from_str(&saved.manifest_data).unwrap();
    assert_eq!(manifest.id, saved.id);
    assert_eq!(
        store
            .read_blob(manifest.entries["extra.txt"].blob_hash.as_bytes())
            .unwrap()
            .as_deref(),
        Some(b"extra bytes".as_slice())
    );
    assert!(fixture.ok(&["gc", "--protected", &id]).contains("dry-run"));
    assert!(fixture
        .ok(&["gc", "--execute", "--protected", &id])
        .contains("executed"));
    assert!(fixture.ok(&["doctor"]).contains("OK"));
    assert!(fixture
        .ok(&["verify", &id])
        .contains("verified successfully"));
}

#[test]
fn conversation_restore_leaves_workspace_and_checkpoint_count_unchanged() {
    let fixture = Fixture::new();
    fs::write(fixture.workspace.join("file.txt"), b"checkpoint").unwrap();
    let session = fixture.init();
    let checkpoint = fixture.checkpoint(session);
    fs::write(fixture.workspace.join("file.txt"), b"keep dirty bytes").unwrap();
    let text = fixture.ok(&[
        "restore",
        &checkpoint.to_string(),
        "--mode",
        "conversation-only",
    ]);
    assert_eq!(
        fs::read(fixture.workspace.join("file.txt")).unwrap(),
        b"keep dirty bytes"
    );
    assert_eq!(fixture.store().list_checkpoints(session).unwrap().len(), 1);
    assert!(text.contains("0 files"), "{}", text);
}

#[test]
fn checkpoint_listing_respects_the_requested_branch() {
    let fixture = Fixture::new();
    let session = fixture.init();
    let checkpoint = fixture.checkpoint(session);
    fixture.ok(&["fork", &checkpoint.to_string(), "--name", "topic"]);
    assert!(fixture
        .ok(&["list-checkpoints", "--branch", "topic"])
        .contains("No checkpoints"));
    assert!(fixture
        .ok(&["list-checkpoints", "--branch", "main"])
        .contains(&checkpoint.to_string()));
}

#[test]
fn explicit_session_selection_is_respected_and_invalid_ids_report_errors() {
    let fixture = Fixture::new();
    fixture.init();
    fixture.ok(&["init"]);
    let sessions = fixture.store().list_sessions().unwrap();
    assert_eq!(sessions.len(), 2);
    let selected = sessions.last().unwrap().id;
    assert!(fixture
        .ok(&["--session-id", &selected.to_string(), "status"])
        .contains(&format!("Session: {}", selected)));
    fixture.error(
        &["--session-id", "invalid", "status"],
        1,
        "Invalid session ID",
    );
    fixture.error(
        &["--session-id", &SessionId::new().to_string(), "status"],
        1,
        "Session not found",
    );
    assert_eq!(fixture.store().list_sessions().unwrap().len(), 2);
}

#[test]
fn valid_but_missing_checkpoint_ids_do_not_verify_successfully() {
    let fixture = Fixture::new();
    fixture.init();
    let id = CheckpointId::new().to_string();
    fixture.error(&["verify", &id], 1, "Checkpoint not found");
}

#[test]
fn invalid_protected_ids_fail_gc_instead_of_silently_ignoring_protection() {
    let fixture = Fixture::new();
    let session = fixture.init();
    fixture.error(
        &["gc", "--execute", "--protected", "invalid"],
        1,
        "Invalid protected checkpoint ID",
    );
    assert!(fixture
        .store()
        .list_checkpoints(session)
        .unwrap()
        .is_empty());
}

#[test]
fn missing_and_malformed_records_and_input_files_report_native_errors() {
    let fixture = Fixture::new();
    fixture.error(&["checkpoint"], 1, "No active session");
    fixture.init();
    for command in [
        vec!["restore", "invalid"],
        vec!["fork", "invalid", "--name", "topic"],
        vec!["diff", "--checkpoint-id", "invalid"],
    ] {
        fixture.error(&command, 1, "Invalid checkpoint ID");
    }
    let id = CheckpointId::new().to_string();
    fixture.error(&["restore", &id], 1, "Checkpoint not found");
    fixture.error(&["fork", &id, "--name", "topic"], 1, "Checkpoint not found");
    fixture.error(
        &["import", "--input", "missing.json"],
        1,
        "Failed to open import file",
    );
    let invalid = fixture.temporary.path().join("invalid.json");
    fs::write(&invalid, b"{").unwrap();
    fixture.error(
        &["import", "--input", invalid.to_str().unwrap()],
        1,
        "Failed to parse import file",
    );
}

#[test]
fn export_and_validation_only_import_have_reviewable_files_and_store_state() {
    let fixture = Fixture::new();
    let session = fixture.init();
    let output = fixture.temporary.path().join("archive.json");
    assert!(fixture
        .ok(&["export", "--output", output.to_str().unwrap()])
        .contains("Exported 1 sessions"));
    let package: ai_history_core::export::ExportPackage =
        serde_json::from_slice(&fs::read(&output).unwrap()).unwrap();
    assert_eq!(package.sessions[0].id, session);
    assert_eq!(package.branches.len(), 1);
    let destination = Fixture::new();
    let text = destination.ok(&["import", "--input", output.to_str().unwrap()]);
    assert!(text.contains("verified"));
    // Existing import validates the package; it does not persist data. Keep this
    // limit explicit instead of treating a success message as an import feature.
    assert!(destination.store().list_sessions().unwrap().is_empty());
    let blocked = fixture.temporary.path().join("blocked");
    fs::write(&blocked, b"keep").unwrap();
    let path = blocked.join("archive.json");
    fixture.error(
        &["export", "--output", path.to_str().unwrap()],
        1,
        "Failed to create output file",
    );
    assert_eq!(fs::read(&blocked).unwrap(), b"keep");
}

#[test]
fn inaccessible_workspace_and_corrupt_database_preserve_previous_bytes() {
    let mut fixture = Fixture::new();
    let blocked = fixture.temporary.path().join("not-a-directory");
    fs::write(&blocked, b"keep").unwrap();
    fixture.workspace = blocked.clone();
    fixture.error(&["status"], 1, "Failed to open store");
    assert_eq!(fs::read(&blocked).unwrap(), b"keep");
    let fixture = Fixture::new();
    fs::create_dir(fixture.workspace.join(".ai-history")).unwrap();
    fs::write(fixture.db_path(), b"not a SQLite database").unwrap();
    fixture.error(&["status"], 1, "Failed to open store");
    assert_eq!(
        fs::read(fixture.db_path()).unwrap(),
        b"not a SQLite database"
    );
}

#[test]
fn rejected_metadata_writes_rollback_partial_records_and_allow_retry() {
    let fixture = Fixture::new();
    fs::create_dir_all(fixture.db_path().parent().unwrap()).unwrap();
    drop(fixture.store());
    let conn = rusqlite::Connection::open(fixture.db_path()).unwrap();
    conn.execute_batch("CREATE TRIGGER reject_branch BEFORE INSERT ON branches BEGIN SELECT RAISE(ABORT,'fixture branch rejection'); END;").unwrap();
    fixture.error(
        &["init", "--title", "retry title"],
        1,
        "fixture branch rejection",
    );
    assert!(fixture.store().list_sessions().unwrap().is_empty());
    conn.execute_batch("DROP TRIGGER reject_branch").unwrap();
    fixture.ok(&["init", "--title", "retry title"]);
    let session = fixture.store().list_sessions().unwrap()[0].id;
    assert_eq!(
        fixture.store().get_session(session).unwrap().unwrap().title,
        "retry title"
    );
    fs::write(fixture.workspace.join("file.txt"), b"fixture bytes").unwrap();
    conn.execute_batch("CREATE TRIGGER reject_manifest BEFORE INSERT ON manifests BEGIN SELECT RAISE(ABORT,'fixture manifest rejection'); END;").unwrap();
    fixture.error(&["checkpoint"], 1, "fixture manifest rejection");
    assert!(fixture
        .store()
        .list_checkpoints(session)
        .unwrap()
        .is_empty());
    let manifests: i64 = conn
        .query_row("SELECT COUNT(*) FROM manifests", [], |row| row.get(0))
        .unwrap();
    assert_eq!(manifests, 0);
    conn.execute_batch("DROP TRIGGER reject_manifest").unwrap();
    fixture.checkpoint(session);
    assert_eq!(fixture.store().list_checkpoints(session).unwrap().len(), 1);
}

#[test]
fn rejected_safety_manifest_preserves_workspace_and_prior_checkpoint_then_retries() {
    let fixture = Fixture::new();
    let session = fixture.init();
    fs::write(fixture.workspace.join("file.txt"), b"checkpoint").unwrap();
    let checkpoint = fixture.checkpoint(session);
    fs::write(fixture.workspace.join("file.txt"), b"keep dirty").unwrap();
    fs::write(fixture.workspace.join("extra.txt"), b"keep extra").unwrap();
    let conn = rusqlite::Connection::open(fixture.db_path()).unwrap();
    conn.execute_batch("CREATE TRIGGER reject_manifest BEFORE INSERT ON manifests BEGIN SELECT RAISE(ABORT,'fixture safety rejection'); END;").unwrap();
    fixture.error(
        &["restore", &checkpoint.to_string()],
        1,
        "fixture safety rejection",
    );
    assert_eq!(
        fs::read(fixture.workspace.join("file.txt")).unwrap(),
        b"keep dirty"
    );
    assert_eq!(
        fs::read(fixture.workspace.join("extra.txt")).unwrap(),
        b"keep extra"
    );
    assert_eq!(fixture.store().list_checkpoints(session).unwrap().len(), 1);
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM manifests", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 1);
    conn.execute_batch("DROP TRIGGER reject_manifest").unwrap();
    fixture.ok(&["restore", &checkpoint.to_string()]);
    assert_eq!(
        fs::read(fixture.workspace.join("file.txt")).unwrap(),
        b"checkpoint"
    );
    assert!(!fixture.workspace.join("extra.txt").exists());
    assert_eq!(fixture.store().list_checkpoints(session).unwrap().len(), 2);
}

#[test]
fn cursor_navigation_preserves_branching_history_and_reports_a_missing_head_without_panicking() {
    let fixture = Fixture::new();
    let session = fixture.init();
    let store = fixture.store();
    let branch = store
        .list_branches(session)
        .unwrap()
        .into_iter()
        .find(|b| b.name == "main")
        .unwrap();
    let ids = [
        ai_history_core::TurnId::new(),
        ai_history_core::TurnId::new(),
        ai_history_core::TurnId::new(),
    ];
    for (index, id) in ids.iter().enumerate() {
        store
            .create_turn(&ai_history_store::TurnInfo {
                id: *id,
                session_id: session,
                branch_id: branch.id,
                parent_turn_id: index.checked_sub(1).map(|i| ids[i]),
                actor: "User".into(),
                created_at: format!("2026-10-25T00:00:0{}Z", index),
                finalized_at: None,
            })
            .unwrap();
    }
    store.update_branch_head(branch.id, ids[2]).unwrap();
    assert!(fixture
        .ok(&["navigate-back", "2"])
        .contains(&ids[0].to_string()));
    assert_eq!(
        fixture.store().get_cursor(session, branch.id).unwrap(),
        Some(ids[0])
    );
    assert!(fixture
        .ok(&["navigate-forward"])
        .contains(&ids[1].to_string()));
    fixture.ok(&[
        "fork-from-cursor",
        &ids[0].to_string(),
        "--name",
        "historical",
    ]);
    let fork = fixture
        .store()
        .list_branches(session)
        .unwrap()
        .into_iter()
        .find(|b| b.name == "historical")
        .unwrap();
    assert_eq!(fork.head_turn_id, Some(ids[0]));
    assert_eq!(fork.parent_branch_id, Some(branch.id));
    fixture.ok(&[
        "continue-from-cursor",
        &ids[0].to_string(),
        "--prompt",
        "fixture prompt",
    ]);
    let created = fixture
        .store()
        .list_branches(session)
        .unwrap()
        .into_iter()
        .find(|b| b.name.starts_with("continue-"))
        .unwrap();
    assert_eq!(
        fixture
            .store()
            .get_turn(created.head_turn_id.unwrap())
            .unwrap()
            .unwrap()
            .parent_turn_id,
        Some(ids[0])
    );
    store.set_cursor(session, branch.id, ids[0]).unwrap();
    assert!(fixture
        .ok(&["navigate-forward"])
        .contains("Ambiguous forward path"));
    assert_eq!(
        fixture.store().get_cursor(session, branch.id).unwrap(),
        Some(ids[0])
    );
    let conn = rusqlite::Connection::open(fixture.db_path()).unwrap();
    conn.execute(
        "UPDATE branches SET head_turn_id=NULL WHERE id=?1",
        [branch.id.to_string()],
    )
    .unwrap();
    fixture.error(&["navigate-back"], 1, "No branch head");
    assert_eq!(
        fixture.store().get_cursor(session, branch.id).unwrap(),
        Some(ids[0])
    );
}

#[path = "process/maintenance.rs"]
mod maintenance;
