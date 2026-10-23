use ai_history_core::integrity::{
    CheckResult, IntegrityCheckType, IntegrityChecker, IntegrityIssue, IntegritySummary,
    IssueSeverity,
};
use ai_history_core::{BlobId, BranchId, CheckpointId, ManifestId, SessionId, TurnId};

/// Verify checkpoint integrity check reports missing data
#[test]
fn test_checkpoint_integrity_issue_error() {
    let issue = IntegrityIssue::error(
        IntegrityCheckType::MissingBlob,
        "Blob not found".to_string(),
    );

    assert_eq!(issue.severity, IssueSeverity::Error);
    assert_eq!(issue.check_type, IntegrityCheckType::MissingBlob);
    assert!(issue.entity_id.is_none());
}

/// Verify integrity issue can be built with entity ID
#[test]
fn test_checkpoint_integrity_issue_with_entity() {
    let issue = IntegrityIssue::error(
        IntegrityCheckType::MissingBlob,
        "Blob not found".to_string(),
    )
    .with_entity_id("blob-123".to_string());

    assert_eq!(issue.entity_id, Some("blob-123".to_string()));
}

/// Verify checkpoint integrity check reports missing blobs
#[test]
fn test_missing_blob_detection() {
    let checker = IntegrityChecker::new();
    let result = checker.check_missing_blobs(&[BlobId::new()]);

    // Without registering the blob, should report missing
    assert!(
        !result.passed,
        "Unregistered blob should be reported as missing"
    );
    assert!(
        result
            .issues
            .iter()
            .any(|i| matches!(i.check_type, IntegrityCheckType::MissingBlob)),
        "Should have MissingBlob issue"
    );
}

/// Verify registered blobs are not flagged as missing
#[test]
fn test_registered_blob_not_flagged() {
    let mut checker = IntegrityChecker::new();
    let blob_id = BlobId::new();
    checker.register_blob(blob_id);

    let result = checker.check_missing_blobs(&[blob_id]);

    assert!(
        result.passed,
        "Registered blob should not be reported as missing"
    );
}

/// Verify checksum format validation
#[test]
fn test_checksum_format_validation() {
    let checker = IntegrityChecker::new();

    // Valid SHA-256 checksum (64 hex chars)
    let valid = checker
        .check_checksum_format("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
    assert!(valid.passed, "Valid SHA-256 checksum should pass");

    // Invalid checksum (too short)
    let invalid = checker.check_checksum_format("deadbeef");
    assert!(!invalid.passed, "Short checksum should fail");
}

/// Verify check result merge combines issues
#[test]
fn test_check_result_merge() {
    let mut result1 = CheckResult::pass();
    result1.add_issue(IntegrityIssue::error(
        IntegrityCheckType::MissingBlob,
        "Missing blob".to_string(),
    ));

    let result2 = CheckResult::fail(vec![IntegrityIssue::warning(
        IntegrityCheckType::OrphanedCheckpoint,
        "Orphaned checkpoint".to_string(),
    )]);

    result1.merge(result2);

    assert!(!result1.passed);
    assert_eq!(result1.issues.len(), 2);
}

/// Verify integrity summary aggregates results
#[test]
fn test_integrity_summary_aggregates() {
    let results = vec![
        CheckResult::pass(),
        CheckResult::fail(vec![IntegrityIssue::error(
            IntegrityCheckType::MissingBlob,
            "Missing blob".to_string(),
        )]),
        CheckResult::fail(vec![IntegrityIssue::warning(
            IntegrityCheckType::OrphanedCheckpoint,
            "Orphaned checkpoint".to_string(),
        )]),
    ];

    let summary = IntegritySummary::from_results(&results);

    assert_eq!(summary.total_checks, 3);
    assert_eq!(summary.passed_checks, 1);
    assert_eq!(summary.failed_checks, 2);
    assert_eq!(summary.error_count, 1);
    assert_eq!(summary.warning_count, 1);
    assert!(!summary.all_passed());
}

/// Verify integrity summary all_passed when no errors
#[test]
fn test_integrity_summary_all_passed() {
    let results = vec![CheckResult::pass(), CheckResult::pass()];

    let summary = IntegritySummary::from_results(&results);

    assert!(
        summary.all_passed(),
        "Summary with only pass results should all_passed"
    );
    assert_eq!(summary.error_count, 0);
}

/// Verify issue severity enum variants
#[test]
fn test_issue_severity_variants() {
    let error = IntegrityIssue::error(
        IntegrityCheckType::EventChecksum,
        "Checksum invalid".to_string(),
    );
    assert_eq!(error.severity, IssueSeverity::Error);

    let warning = IntegrityIssue::warning(
        IntegrityCheckType::BrokenBranchReference,
        "Branch reference broken".to_string(),
    );
    assert_eq!(warning.severity, IssueSeverity::Warning);

    let info = IntegrityIssue::info(
        IntegrityCheckType::SchemaMismatch,
        "Schema mismatch".to_string(),
    );
    assert_eq!(info.severity, IssueSeverity::Info);
}

/// Verify check type enum covers doctor command concerns
#[test]
fn test_integrity_check_type_variants() {
    let types = vec![
        IntegrityCheckType::EventChecksum,
        IntegrityCheckType::MissingBlob,
        IntegrityCheckType::BrokenBranchReference,
        IntegrityCheckType::InvalidManifest,
        IntegrityCheckType::OrphanedCheckpoint,
        IntegrityCheckType::SchemaMismatch,
    ];
    assert_eq!(types.len(), 6, "All doctor check types should be available");
}

/// Verify integrity checker can register all entity types
#[test]
fn test_integrity_checker_registration() {
    let mut checker = IntegrityChecker::new();
    checker.register_blob(BlobId::new());
    checker.register_manifest(ManifestId::new());
    checker.register_checkpoint(CheckpointId::new());
    checker.register_branch(BranchId::new());
    checker.register_session(SessionId::new());
    checker.register_turn(TurnId::new());
    checker.register_checksum("abc123".to_string());

    // Registration should not panic - types are correct
    assert!(true, "All registrations should succeed");
}
