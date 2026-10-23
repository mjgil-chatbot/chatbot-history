use ai_history_core::export::{
    ArchiveFormat, BlobExport, BranchExport, CheckpointExport, EventExport, ExportMetadata,
    ExportPackage, Exporter, ImportResult, Importer, ManifestExport, SessionExport,
};
use ai_history_core::{BlobId, BranchId, CheckpointId, ManifestId, SessionId};
use std::fs;
use tempfile::TempDir;

/// Create a minimal export package for testing
fn create_minimal_package() -> ExportPackage {
    let session_id = SessionId::new();
    let branch_id = BranchId::new();
    let manifest_id = ManifestId::new();
    let checkpoint_id = CheckpointId::new();

    let metadata = ExportMetadata {
        version: "1.0".to_string(),
        session_id,
        exported_at: "2024-01-01T00:00:00Z".to_string(),
        session_count: 1,
        event_count: 0,
        branch_count: 1,
        checkpoint_count: 1,
        manifest_count: 1,
        blob_count: 0,
    };

    ExportPackage {
        metadata,
        sessions: vec![SessionExport {
            id: session_id,
            workspace_root: "/tmp/test".to_string(),
            created_at: "2024-01-01T00:00:00Z".to_string(),
            updated_at: "2024-01-01T00:00:00Z".to_string(),
        }],
        branches: vec![BranchExport {
            id: branch_id,
            session_id,
            name: "main".to_string(),
            parent_branch_id: None,
            head_turn_id: None,
            created_at: "2024-01-01T00:00:00Z".to_string(),
        }],
        checkpoints: vec![CheckpointExport {
            id: checkpoint_id,
            session_id,
            branch_id,
            turn_id: None,
            manifest_id,
            reason: "test".to_string(),
            created_at: "2024-01-01T00:00:00Z".to_string(),
        }],
        manifests: vec![ManifestExport {
            id: manifest_id,
            session_id,
            checkpoint_id,
            manifest_data: r#"{"entries":{}}"#.to_string(),
            created_at: "2024-01-01T00:00:00Z".to_string(),
        }],
        events: vec![],
        blobs: vec![],
    }
}

/// Verify export to file and import back produces equivalent data
#[test]
fn test_export_to_file_round_trip() {
    let temp = TempDir::new().unwrap();
    let export_path = temp.path().join("export.json");

    let package = create_minimal_package();
    let serialized = ArchiveFormat::serialize(&package).unwrap();

    fs::write(&export_path, &serialized).unwrap();

    let readback = fs::read(&export_path).unwrap();
    let deserialized = ArchiveFormat::deserialize(&readback).unwrap();

    assert_eq!(deserialized.sessions.len(), 1);
    assert_eq!(deserialized.branches.len(), 1);
    assert_eq!(deserialized.checkpoints.len(), 1);
    assert_eq!(deserialized.manifests.len(), 1);
    assert_eq!(deserialized.metadata.version, "1.0");
}

/// Verify serialization preserves blob content exactly
#[test]
fn test_export_blob_content_preserved() {
    let temp = TempDir::new().unwrap();
    let export_path = temp.path().join("export.json");

    let mut package = create_minimal_package();
    let blob_content = vec![0xDE, 0xAD, 0xBE, 0xEF];
    let blob_id = BlobId::new();

    package.blobs.push(BlobExport {
        id: blob_id,
        session_id: package.metadata.session_id,
        hash: "deadbeef".to_string(),
        size: 4,
        content: blob_content.clone(),
        created_at: "2024-01-01T00:00:00Z".to_string(),
    });
    package.metadata.blob_count = 1;

    let serialized = ArchiveFormat::serialize(&package).unwrap();
    fs::write(&export_path, &serialized).unwrap();

    let readback = fs::read(&export_path).unwrap();
    let deserialized = ArchiveFormat::deserialize(&readback).unwrap();

    assert_eq!(deserialized.blobs.len(), 1);
    assert_eq!(deserialized.blobs[0].content, blob_content);
}

/// Verify importer rejects corrupt archive
#[test]
fn test_import_rejects_corrupt_archive() {
    let temp = TempDir::new().unwrap();
    let export_path = temp.path().join("corrupt.json");

    // Write invalid JSON
    fs::write(&export_path, b"not valid json{{{").unwrap();

    let data = fs::read(&export_path).unwrap();
    let result = ArchiveFormat::deserialize(&data);

    assert!(result.is_err(), "Corrupt JSON should fail to deserialize");
}

/// Verify integrity verification catches bad checksums
#[test]
fn test_integrity_check_catches_bad_checksum() {
    let mut package = create_minimal_package();
    // Add event with invalid checksum (not 64 hex chars)
    package.events.push(EventExport {
        id: 1,
        session_id: SessionId::new(),
        branch_id: BranchId::new(),
        turn_id: None,
        sequence_num: 1,
        event_type: "Test".to_string(),
        event_data: "{}".to_string(),
        causation_id: None,
        correlation_id: None,
        actor: "User".to_string(),
        checksum: "bad".to_string(), // Invalid: not 64 chars
        created_at: "2024-01-01T00:00:00Z".to_string(),
    });
    package.metadata.event_count = 1;

    let importer = Importer::new();
    let verification = importer.verify_integrity(&package);

    assert!(
        !verification.checksum_valid,
        "Invalid checksum should fail verification"
    );
}

/// Verify full import pipeline succeeds for valid package
#[test]
fn test_full_import_pipeline_succeeds() {
    let package = create_minimal_package();
    let importer = Importer::new();

    let result = importer.import(&package);

    assert!(
        result.is_success(),
        "Valid package should import successfully"
    );
    assert_eq!(result.sessions_imported, 1);
    assert_eq!(result.branches_imported, 1);
    assert_eq!(result.checkpoints_imported, 1);
    assert_eq!(result.manifests_imported, 1);
    assert_eq!(result.errors.len(), 0);
}
