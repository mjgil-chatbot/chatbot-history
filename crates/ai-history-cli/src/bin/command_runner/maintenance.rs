use ai_history_core::export::{
    BlobExport, BranchExport, CheckpointExport, EventExport, ExportPackage, Exporter, Importer,
    ManifestExport, SessionExport,
};
use ai_history_core::gc::{GcExecutor, GcOptions};
use ai_history_core::recovery::{RecoveryExecutor, RecoveryReport, RecoveryResult};
use ai_history_core::{BlobId, BranchId, CheckpointId, SessionId};
use ai_history_store::sqlite_store::{BlobRow, EventRow, SqliteStore};
use ai_history_store::StoreIntegrityScanner;
use std::fs::File;
use std::io::{Read, Write};
use std::path::PathBuf;

pub(super) fn gc(
    execute: bool,
    protected: &[String],
    workspace: &PathBuf,
    store: &mut SqliteStore,
) -> Result<String, String> {
    let mut options = GcOptions::new();
    if execute {
        options = options.with_execute();
    }
    for raw in protected {
        let id = raw
            .parse::<CheckpointId>()
            .map_err(|_| format!("Invalid protected checkpoint ID: {}", raw))?;
        options = options.protect_checkpoint(id);
    }
    let session_res = store
        .resolve_active_session(workspace.to_str().unwrap_or("."))
        .map_err(|e| e.to_string())?;

    options = options.protect_session(session_res.session.id);
    if let Some(active_branch) = &session_res.active_branch {
        options = options.protect_branch(active_branch.id);
    }

    GcExecutor::execute_with_summary(store, &options).map_err(|e| e.to_string())
}

pub(super) fn doctor(fix: bool, store: &mut SqliteStore) -> Result<String, String> {
    let mut scanner = StoreIntegrityScanner::new(store);
    let report = scanner
        .scan()
        .map_err(|e| format!("Integrity scan failed: {}", e))?;

    if report.issues.is_empty() {
        Ok("Store integrity: OK. No issues found.".to_string())
    } else {
        let issues_text = format!("{} issues found", report.issues.len());
        let summary_text = format!(
            "Sessions: {}, Branches: {}, Checkpoints: {}, Turns: {}, Blobs: {}, Manifests: {}",
            report.scanned_sessions,
            report.scanned_branches,
            report.scanned_checkpoints,
            report.scanned_turns,
            report.scanned_blobs,
            report.scanned_manifests
        );
        Err(format!(
            "Store integrity problems:\n  {}\n  {}\n\n{} (auto-fix not yet implemented)",
            issues_text,
            summary_text,
            if fix { "Fix mode" } else { "Dry-run mode" }
        ))
    }
}

pub(super) fn recover(execute: bool, store: &mut SqliteStore) -> Result<String, String> {
    let sessions = store.list_sessions().map_err(|e| e.to_string())?;
    if sessions.is_empty() {
        return Ok("No sessions found. Nothing to recover.".to_string());
    }

    let mut report = RecoveryReport::new();
    for session in &sessions {
        let states = store
            .detect_recovery_state(session.id)
            .map_err(|e| format!("Recovery detection failed: {}", e))?;

        for state in states {
            let result = if execute {
                RecoveryExecutor::execute(&state)
            } else {
                match state.recovery_action() {
                    ai_history_core::recovery::RecoveryAction::UserConfirmation => {
                        RecoveryResult::RequiresConfirmation("dry-run".to_string())
                    }
                    _ => RecoveryResult::Success,
                }
            };
            report.add_result(state, result);
        }
    }

    report.finalize();
    if report.all_successful {
        if execute {
            Ok("Recovery completed successfully.".to_string())
        } else {
            Ok("Recovery would succeed. No issues found.".to_string())
        }
    } else {
        let confirmation_count = report.confirmation_count();
        if confirmation_count > 0 {
            Err(format!(
                "Recovery requires {} confirmation(s). Run with --execute to proceed.",
                confirmation_count
            ))
        } else {
            Err("Recovery failed. Run with --execute to attempt recovery.".to_string())
        }
    }
}

pub(super) fn export(
    output: &str,
    include_blobs: bool,
    store: &mut SqliteStore,
) -> Result<String, String> {
    let sessions = store
        .list_sessions()
        .map_err(|e| format!("Failed to list sessions: {}", e))?;

    let mut branches = Vec::new();
    let mut checkpoints = Vec::new();
    let mut manifests = Vec::new();
    let mut events = Vec::new();

    for session in &sessions {
        let session_branches = store
            .list_branches(session.id)
            .map_err(|e| format!("Failed to list branches: {}", e))?;
        for branch in session_branches {
            branches.push(BranchExport {
                id: branch.id,
                session_id: branch.session_id,
                name: branch.name,
                parent_branch_id: branch.parent_branch_id,
                head_turn_id: branch.head_turn_id,
                created_at: branch.created_at,
            });
        }

        let session_checkpoints = store
            .list_checkpoints(session.id)
            .map_err(|e| format!("Failed to list checkpoints: {}", e))?;
        for checkpoint in session_checkpoints {
            checkpoints.push(CheckpointExport {
                id: checkpoint.id,
                session_id: checkpoint.session_id,
                branch_id: checkpoint.branch_id,
                turn_id: checkpoint.turn_id,
                manifest_id: checkpoint.manifest_id,
                reason: checkpoint.reason,
                created_at: checkpoint.created_at,
            });
        }

        let session_manifests = store
            .list_manifests(session.id)
            .map_err(|e| format!("Failed to list manifests: {}", e))?;
        for manifest in session_manifests {
            manifests.push(ManifestExport {
                id: manifest.id,
                session_id: manifest.session_id,
                checkpoint_id: manifest.checkpoint_id,
                manifest_data: manifest.manifest_data,
                created_at: manifest.created_at,
            });
        }

        let event_rows = store
            .list_event_rows(session.id)
            .map_err(|e| format!("Failed to list events: {}", e))?;
        for (index, row) in event_rows.iter().enumerate() {
            let branch_id = row
                .branch_id
                .parse::<BranchId>()
                .map_err(|_| format!("Invalid branch id on event row: {}", row.branch_id))?;
            let turn_id = match row.turn_id.as_deref() {
                Some(raw) => Some(
                    raw.parse::<ai_history_core::TurnId>()
                        .map_err(|_| format!("Invalid turn id on event row: {}", raw))?,
                ),
                None => None,
            };
            events.push(EventExport {
                id: index,
                session_id: session.id,
                branch_id,
                turn_id,
                sequence_num: row.sequence_num,
                event_type: row.event_type.clone(),
                event_data: row.event_data.clone(),
                causation_id: row.causation_id.clone(),
                correlation_id: row.correlation_id.clone(),
                actor: row.actor.clone(),
                checksum: row.checksum.clone(),
                created_at: row.created_at.clone(),
            });
        }
    }

    let blob_rows = if include_blobs {
        store
            .list_blob_rows()
            .map_err(|e| format!("Failed to list blobs: {}", e))?
    } else {
        Vec::new()
    };
    let mut blobs = Vec::new();
    for row in blob_rows {
        let session_id = row
            .session_id
            .as_deref()
            .and_then(|id| id.parse::<SessionId>().ok())
            .or_else(|| sessions.first().map(|session| session.id));
        let Some(session_id) = session_id else {
            continue;
        };
        let blob_id = row
            .id
            .parse::<BlobId>()
            .map_err(|_| format!("Invalid blob id: {}", row.id))?;
        blobs.push(BlobExport {
            id: blob_id,
            session_id,
            hash: row.hash.clone(),
            size: row.size,
            content: row.content.clone(),
            created_at: row.created_at.clone(),
        });
    }

    let exporter = Exporter::new();
    let metadata = exporter.create_metadata(
        sessions
            .first()
            .map(|session| session.id)
            .unwrap_or_default(),
        sessions.len(),
        events.len(),
        branches.len(),
        checkpoints.len(),
        manifests.len(),
        blobs.len(),
    );

    let package = ExportPackage {
        metadata,
        sessions: sessions
            .iter()
            .map(|session| SessionExport {
                id: session.id,
                workspace_root: session.workspace_root.clone(),
                created_at: session.created_at.clone(),
                updated_at: session.updated_at.clone(),
            })
            .collect(),
        branches,
        checkpoints,
        manifests,
        events,
        blobs,
    };

    let json = serde_json::to_string_pretty(&package)
        .map_err(|e| format!("Failed to serialize export: {}", e))?;
    let mut file =
        File::create(output).map_err(|e| format!("Failed to create output file: {}", e))?;
    file.write_all(json.as_bytes())
        .map_err(|e| format!("Failed to write export file: {}", e))?;

    Ok(format!(
        "Exported {} sessions, {} branches, {} checkpoints, {} manifests, {} events, {} blobs to {}",
        package.sessions.len(),
        package.branches.len(),
        package.checkpoints.len(),
        package.manifests.len(),
        package.events.len(),
        package.blobs.len(),
        output
    ))
}

pub(super) fn import(
    input: &str,
    session_id: Option<&String>,
    store: &mut SqliteStore,
) -> Result<String, String> {
    let mut file = File::open(input).map_err(|e| format!("Failed to open import file: {}", e))?;
    let mut contents = String::new();
    file.read_to_string(&mut contents)
        .map_err(|e| format!("Failed to read import file: {}", e))?;

    let package: ExportPackage = serde_json::from_str(&contents).map_err(|e| {
        format!(
            "Failed to parse import file: {}. Ensure it's a valid export JSON.",
            e
        )
    })?;

    let importer = Importer::new();
    let verification = importer.verify_integrity(&package);
    if !verification.all_passed() {
        let issues = if !verification.checksum_valid {
            "invalid checksums"
        } else if !verification.blob_hash_valid {
            "invalid blob hashes"
        } else {
            "invalid references"
        };
        return Err(format!(
            "Import failed: package integrity check failed - {}",
            issues
        ));
    }

    let target_session_filter = session_id
        .map(|raw| raw.parse::<SessionId>().map_err(|_| format!("Invalid session ID: {}", raw)))
        .transpose()?;

    for session in &package.sessions {
        if target_session_filter.is_some_and(|filter| filter != session.id) {
            continue;
        }
        if store
            .get_session(session.id)
            .map_err(|e| format!("Failed to inspect session {}: {}", session.id, e))?
            .is_none()
        {
            store
                .create_session(session.id, &session.workspace_root)
                .map_err(|e| format!("Failed to import session {}: {}", session.id, e))?;
        }
    }

    let imported_sessions: Vec<SessionId> = package
        .sessions
        .iter()
        .filter(|session| target_session_filter.is_none_or(|filter| filter == session.id))
        .map(|session| session.id)
        .collect();

    for branch in &package.branches {
        if !imported_sessions.contains(&branch.session_id) {
            continue;
        }
        if store
            .get_branch(branch.id)
            .map_err(|e| format!("Failed to inspect branch {}: {}", branch.id, e))?
            .is_some()
        {
            continue;
        }
        store
            .create_branch(&ai_history_store::BranchInfo {
                id: branch.id,
                session_id: branch.session_id,
                name: branch.name.clone(),
                parent_branch_id: branch.parent_branch_id,
                created_from_turn_id: None,
                head_turn_id: branch.head_turn_id,
                ancestry: Vec::new(),
                protected: false,
                archived: false,
                abandoned_future: false,
                created_at: branch.created_at.clone(),
            })
            .map_err(|e| format!("Failed to import branch {}: {}", branch.id, e))?;
    }

    for checkpoint in &package.checkpoints {
        if !imported_sessions.contains(&checkpoint.session_id) {
            continue;
        }
        if store
            .get_checkpoint(checkpoint.id)
            .map_err(|e| format!("Failed to inspect checkpoint {}: {}", checkpoint.id, e))?
            .is_some()
        {
            continue;
        }
        store
            .create_manifest(&ai_history_store::ManifestInfo {
                id: checkpoint.manifest_id,
                session_id: checkpoint.session_id,
                checkpoint_id: checkpoint.id,
                manifest_data: "{}".to_string(),
                created_at: checkpoint.created_at.clone(),
            })
            .ok();
        store
            .create_checkpoint(&ai_history_store::CheckpointInfo {
                id: checkpoint.id,
                session_id: checkpoint.session_id,
                branch_id: checkpoint.branch_id,
                turn_id: checkpoint.turn_id,
                manifest_id: checkpoint.manifest_id,
                reason: checkpoint.reason.clone(),
                created_at: checkpoint.created_at.clone(),
            })
            .map_err(|e| format!("Failed to import checkpoint {}: {}", checkpoint.id, e))?;
    }

    for manifest in &package.manifests {
        if !imported_sessions.contains(&manifest.session_id) {
            continue;
        }
        if store
            .get_manifest(manifest.id)
            .map_err(|e| format!("Failed to inspect manifest {}: {}", manifest.id, e))?
            .is_some()
        {
            continue;
        }
        store
            .create_manifest(&ai_history_store::ManifestInfo {
                id: manifest.id,
                session_id: manifest.session_id,
                checkpoint_id: manifest.checkpoint_id,
                manifest_data: manifest.manifest_data.clone(),
                created_at: manifest.created_at.clone(),
            })
            .map_err(|e| format!("Failed to import manifest {}: {}", manifest.id, e))?;
    }

    let mut events_imported = 0usize;
    for event in &package.events {
        if !imported_sessions.contains(&event.session_id) {
            continue;
        }
        let row = EventRow {
            sequence_num: event.sequence_num,
            branch_id: event.branch_id.to_string(),
            event_type: event.event_type.clone(),
            event_data: event.event_data.clone(),
            actor: event.actor.clone(),
            checksum: event.checksum.clone(),
            created_at: event.created_at.clone(),
            causation_id: event.causation_id.clone(),
            correlation_id: event.correlation_id.clone(),
            turn_id: event.turn_id.map(|turn| turn.to_string()),
        };
        match store.insert_event_row(event.session_id, &row) {
            Ok(()) => events_imported += 1,
            Err(error) => {
                return Err(format!(
                    "Failed to import event {} at sequence {}: {}",
                    event.id, event.sequence_num, error
                ))
            }
        }
    }

    let mut blobs_imported = 0usize;
    for blob in &package.blobs {
        if !imported_sessions.contains(&blob.session_id) {
            continue;
        }
        store
            .insert_blob_row(&BlobRow {
                id: blob.id.to_string(),
                session_id: Some(blob.session_id.to_string()),
                hash: blob.hash.clone(),
                size: blob.size,
                content: blob.content.clone(),
                created_at: blob.created_at.clone(),
            })
            .map_err(|e| format!("Failed to import blob {}: {}", blob.id, e))?;
        blobs_imported += 1;
    }

    Ok(format!(
        "Import successful: {} sessions, {} branches, {} checkpoints, {} manifests, {} events, {} blobs imported.",
        imported_sessions.len(),
        package.branches.len(),
        package.checkpoints.len(),
        package.manifests.len(),
        events_imported,
        blobs_imported
    ))
}

pub(super) fn verify(
    checkpoint_id: Option<&str>,
    store: &mut SqliteStore,
) -> Result<String, String> {
    let parsed = checkpoint_id
        .map(|raw| {
            raw.parse::<CheckpointId>()
                .map_err(|_| format!("Invalid checkpoint ID: {}", raw))
        })
        .transpose()?;
    if let Some(id) = parsed {
        store
            .get_checkpoint(id)
            .map_err(|e| e.to_string())?
            .ok_or("Checkpoint not found")?;
    }
    let mut scanner = StoreIntegrityScanner::new(store);
    let result = scanner.scan().map_err(|e| e.to_string())?;

    match parsed {
        Some(cp_id) => {
            let checkpoint_id = cp_id.to_string();

            let checkpoint_issues: Vec<_> = result
                .issues
                .iter()
                .filter(|issue| {
                    issue
                        .entity_id
                        .as_ref()
                        .map(|entity_id| entity_id.contains(&checkpoint_id))
                        .unwrap_or(false)
                })
                .collect();

            if checkpoint_issues.is_empty() && result.passed {
                Ok(format!("Checkpoint {} verified successfully.", cp_id))
            } else if !checkpoint_issues.is_empty() {
                let message = checkpoint_issues
                    .iter()
                    .map(|issue| {
                        format!(
                            "  [{}] {}",
                            format!("{:?}", issue.check_type).to_uppercase(),
                            issue.description
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                Err(format!(
                    "Checkpoint {} verification failed:\n{}",
                    cp_id, message
                ))
            } else {
                Err(format!(
                    "Checkpoint {} verification failed (store integrity issues present).",
                    cp_id
                ))
            }
        }
        None => {
            if result.passed {
                Ok(format!(
                    "Store integrity verification passed.\nScanned: {} sessions, {} branches, {} checkpoints, {} manifests",
                    result.scanned_sessions,
                    result.scanned_branches,
                    result.scanned_checkpoints,
                    result.scanned_manifests
                ))
            } else {
                let error_count = result
                    .issues
                    .iter()
                    .filter(|issue| matches!(issue.severity, ai_history_core::IssueSeverity::Error))
                    .count();
                let warning_count = result
                    .issues
                    .iter()
                    .filter(|issue| {
                        matches!(issue.severity, ai_history_core::IssueSeverity::Warning)
                    })
                    .count();
                Err(format!(
                    "Store integrity verification FAILED: {} errors, {} warnings.\nIssues:\n{}",
                    error_count,
                    warning_count,
                    result
                        .issues
                        .iter()
                        .map(|issue| format!(
                            "  [{}] {}",
                            format!("{:?}", issue.check_type).to_uppercase(),
                            issue.description
                        ))
                        .collect::<Vec<_>>()
                        .join("\n")
                ))
            }
        }
    }
}
