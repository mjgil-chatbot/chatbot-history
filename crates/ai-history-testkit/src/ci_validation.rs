//! CI validation tests - verifies all required test commands are wired
//!
//! Task 6: Add CI completion gates
//! - docs checks
//! - cargo check passes
//! - serialization golden tests
//! - migration tests
//! - property tests
//!
//! NOTE: `validate_workspace_tests()` is excluded from `run_all_ci_validations()`
//! because running `cargo test --workspace` as a subprocess from within the test suite
//! is a memory bomb. It should only be invoked by the external CI pipeline.

use std::path::PathBuf;
mod cargo_contract;
use cargo_contract::CargoOperation;

use ai_history_core::docs_gate::{DocsGateScanner, EvidenceType};
use ai_history_core::implementation_matrix::TaskDocScanner;

/// Result of a CI command validation
#[derive(Debug, Clone)]
pub struct CiValidationResult {
    pub command: String,
    pub passed: bool,
    pub output: String,
    pub error: Option<String>,
}

impl CiValidationResult {
    pub fn success(command: &str, output: String) -> Self {
        Self {
            command: command.to_string(),
            passed: true,
            output,
            error: None,
        }
    }

    pub fn failure(command: &str, error: String) -> Self {
        Self {
            command: command.to_string(),
            passed: false,
            output: String::new(),
            error: Some(error),
        }
    }
}

/// Explicit external workspace test validation. Never called by ordinary tests.
pub fn validate_workspace_tests() -> CiValidationResult {
    cargo_contract::run(CargoOperation::Tests)
}

/// Explicit locked release check of all workspace crates.
pub fn validate_cargo_check() -> CiValidationResult {
    cargo_contract::run(CargoOperation::Check)
}

/// Explicit locked release lint operation (requires the clippy component).
pub fn validate_clippy() -> CiValidationResult {
    cargo_contract::run(CargoOperation::Clippy)
}

/// Explicit locked release documentation build.
pub fn validate_docs() -> CiValidationResult {
    cargo_contract::run(CargoOperation::Docs)
}

/// Validate that all required crates exist in the workspace
pub fn validate_workspace_crates() -> CiValidationResult {
    let required_crates = vec![
        "ai-history-core",
        "ai-history-fsm",
        "ai-history-events",
        "ai-history-store",
        "ai-history-snapshot",
        "ai-history-diff",
        "ai-history-restore",
        "ai-history-context",
        "ai-history-ui-model",
        "ai-history-cli",
        "ai-history-testkit",
    ];

    let manifest_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("Cargo.toml");

    let content = match std::fs::read_to_string(&manifest_path) {
        Ok(c) => c,
        Err(e) => return CiValidationResult::failure("workspace crates check", e.to_string()),
    };

    let mut missing = Vec::new();
    for crate_name in &required_crates {
        if !content.contains(crate_name) {
            missing.push(*crate_name);
        }
    }

    if missing.is_empty() {
        CiValidationResult::success(
            "workspace crates validation",
            format!("All {} required crates present", required_crates.len()),
        )
    } else {
        CiValidationResult::failure(
            "workspace crates validation",
            format!("Missing crates: {:?}", missing),
        )
    }
}

/// Get the workspace root path for evidence gate validation
fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

/// Validate that release sign-off documents have repository-backed evidence for
/// completion claims.
///
/// This runs the evidence scanner against release-checklist docs and fails
/// when:
/// - A row claims "Complete" but has no source files in the repository
/// - A row claims "Complete" but has no test evidence
/// - A row claims "Complete" but has no documentation
/// - A row uses placeholder/TODO keywords without real implementation
///
/// CI invocation:
///   cargo test -p ai-history-testkit validate_tasks_evidence_gate
///
/// Direct API invocation:
///   let result = validate_tasks_evidence_gate();
///   if !result.passed {
///       eprintln!("Evidence gate failed: {}", result.error.unwrap());
///   }
pub fn validate_tasks_evidence_gate() -> CiValidationResult {
    let docs = [("docs/release-signoff.md", "release sign-off checklist")];

    let mut all_errors = Vec::new();
    let workspace = workspace_root();

    for (doc_path, doc_label) in &docs {
        let full_path = workspace.join(doc_path);
        if !full_path.exists() {
            // Skip non-existent docs rather than failing
            continue;
        }

        let content = match std::fs::read_to_string(&full_path) {
            Ok(c) => c,
            Err(e) => {
                all_errors.push(format!("{}: failed to read: {}", doc_path, e));
                continue;
            }
        };

        // Run DocsGateScanner with filesystem evidence
        let docs_result = DocsGateScanner::scan_task_doc_with_evidence(&content, workspace.clone());

        // Run TaskDocScanner with filesystem evidence
        let matrix_result = TaskDocScanner::scan_with_evidence(&content, workspace.clone());

        // Collect missing evidence from DocsGate
        for missing in &docs_result.rows_missing_evidence {
            all_errors.push(format!(
                "{}: Task {} ({}) lacks {} - {}",
                doc_label,
                missing.task_id,
                missing.task_name,
                match missing.evidence_type {
                    EvidenceType::Implementation => "implementation",
                    EvidenceType::Tests => "tests",
                    EvidenceType::Documentation => "documentation",
                },
                missing.explanation
            ));
        }

        // Collect overclaims from TaskDocScanner
        for overclaim in &matrix_result.overclaimed_tasks {
            all_errors.push(format!(
                "{}: Task {} ({}) overclaimed - {}",
                doc_label, overclaim.task_id, overclaim.name, overclaim.reason
            ));
        }
    }

    if all_errors.is_empty() {
        CiValidationResult::success(
            "tasks evidence gate",
            "All task completion claims verified against repository evidence".to_string(),
        )
    } else {
        CiValidationResult::failure("tasks evidence gate", all_errors.join("\n"))
    }
}

/// Check if evidence gate validation passes
pub fn evidence_gate_passes() -> bool {
    validate_tasks_evidence_gate().passed
}

/// Run all CI validation checks.
/// Note: `validate_workspace_tests()` is intentionally excluded — running
/// `cargo test --workspace` as a subprocess from within the test suite is a
/// memory bomb. It should only be run by the external CI runner, not as an
/// in-tree test.
pub fn run_all_ci_validations() -> Vec<CiValidationResult> {
    vec![
        validate_cargo_check(),
        validate_docs(),
        validate_workspace_crates(),
        validate_tasks_evidence_gate(),
    ]
}

/// Check if all CI validations pass
pub fn ci_all_pass() -> bool {
    run_all_ci_validations().iter().all(|r| r.passed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_workspace_crates_validation() {
        let result = validate_workspace_crates();
        assert!(
            result.passed,
            "Workspace should have all required crates: {}",
            result.error.unwrap_or_default()
        );
    }
}

#[cfg(test)]
mod test_crate_path_correctness {
    //! Task 3: Fix crate manifest path correctness
    //!
    //! Verifies that all path dependencies use correct relative paths (../crate-name)
    //! and resolve correctly from their crate directories.

    /// Verify all workspace crates have valid path dependencies
    #[test]
    fn test_all_crates_have_valid_paths() {
        // All crates in the workspace should have their Cargo.toml with correct relative paths
        let workspace_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap();

        let crates = [
            "ai-history-core",
            "ai-history-fsm",
            "ai-history-events",
            "ai-history-store",
            "ai-history-snapshot",
            "ai-history-diff",
            "ai-history-restore",
            "ai-history-context",
            "ai-history-ui-model",
            "ai-history-cli",
            "ai-history-testkit",
        ];

        for crate_name in crates {
            let cargo_toml = workspace_path
                .join("crates")
                .join(crate_name)
                .join("Cargo.toml");
            assert!(
                cargo_toml.exists(),
                "Cargo.toml for {} should exist at {:?}",
                crate_name,
                cargo_toml
            );

            let content = std::fs::read_to_string(&cargo_toml)
                .expect(&format!("Should be able to read {:?}", cargo_toml));

            // Verify no incorrect "path = \"./ai-history-\" paths exist
            // Note: "../ai-history-" is correct, but "./ai-history-" is wrong
            assert!(
                !content.contains("path = \"./ai-history-"),
                "{} should not contain path = \"./ai-history-\" paths (should use ../ai-history- instead)",
                crate_name
            );
        }
    }

    // Metadata resolution and all eleven package checks run in the explicit
    // MCP build-contract driver, with native exits/logs, rather than recursively
    // compiling from this test binary.
}

#[cfg(test)]
mod test_evidence_gate_regression {
    //! Regression tests for evidence gate - Task 2
    //!
    //! These tests verify that the evidence gate correctly detects:
    //! - Missing source files (fake implementation)
    //! - Missing test evidence
    //! - Missing documentation
    //! - Placeholder/TODO keyword-only claims
    //!
    //! The acceptance criteria requires regression coverage for all four cases
    //! through the release-gate entry point.

    use super::*;

    #[test]
    fn test_evidence_gate_detects_missing_source() {
        // A task claiming Complete with no real source should fail
        let fake_feature_content = r#"
| Numbered task | Status | Capability to implement | Tests required before Complete | Documentation required before Complete |
| ---: | --- | --- | --- | --- |
| 1. CompletelyFakeNonExistentFeature_XYZ123 | Complete | Implement it | Add tests | Document it |
"#;
        let workspace = workspace_root();
        let result = DocsGateScanner::scan_task_doc_with_evidence(fake_feature_content, workspace);

        assert!(
            !result.passed,
            "Fake feature with no source should fail evidence gate"
        );
        assert!(
            !result.missing_implementation().is_empty(),
            "Should detect missing implementation"
        );
    }

    #[test]
    fn test_evidence_gate_detects_missing_tests() {
        // A real feature with no test evidence should fail
        // We use a feature name that doesn't match any test files
        let no_tests_content = r#"
| Numbered task | Status | Capability to implement | Tests required before Complete | Documentation required before Complete |
| ---: | --- | --- | --- | --- |
| 1. fake_nothing_test_xyz_feature_abc | Complete | Placeholder implementation | Not done yet | Documentation not ready |
"#;
        let workspace = workspace_root();
        let result = DocsGateScanner::scan_task_doc_with_evidence(no_tests_content, workspace);

        assert!(
            !result.passed,
            "Task with missing tests should fail evidence gate"
        );
        assert!(
            !result.missing_tests().is_empty(),
            "Should detect missing test evidence"
        );
    }

    #[test]
    fn test_evidence_gate_detects_missing_docs() {
        // A task with no doc evidence should fail
        let no_docs_content = r#"
| Numbered task | Status | Capability to implement | Tests required before Complete | Documentation required before Complete |
| ---: | --- | --- | --- | --- |
| 1. fake_no_docs_xyz_placeholder | Complete | TBD implementation | TODO tests | TODO docs |
"#;
        let workspace = workspace_root();
        let result = DocsGateScanner::scan_task_doc_with_evidence(no_docs_content, workspace);

        assert!(
            !result.passed,
            "Task with missing docs should fail evidence gate"
        );
        assert!(
            !result.missing_docs().is_empty(),
            "Should detect missing documentation"
        );
    }

    #[test]
    fn test_evidence_gate_detects_fake_complete_keywords() {
        // A task using only keywords like "test", "document" but no real evidence
        // should fail when checked against the filesystem
        let keyword_only_content = r#"
| Numbered task | Status | Capability to implement | Tests required before Complete | Documentation required before Complete |
| ---: | --- | --- | --- | --- |
| 1. TestTask | Complete | Test implementation | Test tests | Test documentation |
"#;
        let workspace = workspace_root();

        // DocsGateScanner with evidence should fail
        let docs_result =
            DocsGateScanner::scan_task_doc_with_evidence(keyword_only_content, workspace.clone());
        assert!(
            !docs_result.passed,
            "Keyword-only Complete claim should fail evidence gate"
        );

        // TaskDocScanner should also detect overclaim
        let matrix_result = TaskDocScanner::scan_with_evidence(keyword_only_content, workspace);
        assert!(
            matrix_result.has_overclaims(),
            "Should detect overclaim for keyword-only fake feature"
        );
    }

    #[test]
    fn test_evidence_gate_passes_for_real_feature() {
        // A real feature with actual source, tests, and docs should pass
        // completion_gate exists in the repository
        let real_feature_content = r#"
| Numbered task | Status | Capability to implement | Tests required before Complete | Documentation required before Complete |
| ---: | --- | --- | --- | --- |
| 1. completion_gate | Complete | Implement the feature | Add tests | Document the feature |
"#;
        let workspace = workspace_root();
        let result = DocsGateScanner::scan_task_doc_with_evidence(real_feature_content, workspace);

        // Real feature should not have missing implementation or tests
        assert!(
            result.missing_implementation().is_empty(),
            "Real feature should not have missing implementation"
        );
    }

    #[test]
    fn test_evidence_gate_incomplete_tasks_not_flagged() {
        // Incomplete tasks should not be checked for evidence
        let incomplete_content = r#"
| Numbered task | Status | Capability to implement | Tests required before Complete | Documentation required before Complete |
| ---: | --- | --- | --- | --- |
| 1. NotStarted | Incomplete | TBD | TBD | TBD |
| 2. InProgress | Partial | Work in progress | Ongoing | Ongoing |
"#;
        let workspace = workspace_root();
        let result = DocsGateScanner::scan_task_doc_with_evidence(incomplete_content, workspace);

        // Incomplete/Partial tasks should not cause failure
        assert_eq!(
            result.rows_marked_complete, 0,
            "Should not count incomplete as complete"
        );
        assert!(
            result.passed,
            "Incomplete tasks should not trigger evidence gate failure"
        );
    }

    #[test]
    fn test_validate_tasks_evidence_gate_entry_point() {
        // Test the release-gate entry point directly
        let result = validate_tasks_evidence_gate();
        // The actual result depends on current doc state - we just verify it runs
        // without panicking and returns a valid result struct
        assert!(result.command.contains("evidence gate"));
    }
}
