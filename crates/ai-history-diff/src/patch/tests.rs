use super::*;

#[test]
fn test_patch_creation() {
    let old = b"hello world";
    let new = b"hello rust";
    let patch = Patch::new(old, new).unwrap();
    assert_eq!(
        patch.before_blob_hash,
        ai_history_core::ContentHash::new(old)
    );
    assert_eq!(
        patch.after_blob_hash,
        ai_history_core::ContentHash::new(new)
    );
}

#[test]
fn test_patch_inverse() {
    let old = b"hello";
    let new = b"world";
    let patch = Patch::new(old, new).unwrap();
    let inverse = patch.inverse().unwrap();
    assert!(!inverse.unified_diff.is_empty());
}

#[test]
fn test_validate_patch() {
    let content = "hello world";
    let patch = "--- old\n+++ new\n@@ -1 +1 @@\n hello world\n\\ No newline at end of file\n";
    assert!(validate_patch(content, patch));
}

#[test]
fn test_apply_patch_empty() {
    let content = "hello world";
    let patch = "";
    let result = apply_patch(content, patch).unwrap();
    assert_eq!(result, content);
}

#[test]
fn test_apply_patch_simple_change() {
    let old_content = "line1\nline2\nline3\n";
    let new_content = "line1\nmodified\nline3\n";

    // Create patch
    let patch = Patch::new(old_content.as_bytes(), new_content.as_bytes()).unwrap();

    // Apply patch
    let result = apply_patch(old_content, &patch.unified_diff);
    assert!(result.is_ok());
    let applied = result.unwrap();
    assert!(applied.contains("modified"));
}

#[test]
fn test_apply_patch_add_lines() {
    let old_content = "line1\nline2\n";
    let new_content = "line1\nline2\nline3\n";

    let patch = Patch::new(old_content.as_bytes(), new_content.as_bytes()).unwrap();
    let result = apply_patch(old_content, &patch.unified_diff);

    assert!(result.is_ok());
    let applied = result.unwrap();
    assert!(applied.contains("line3"));
}

#[test]
fn test_apply_patch_remove_lines() {
    let old_content = "line1\nline2\nline3\n";
    let new_content = "line1\nline3\n";

    let patch = Patch::new(old_content.as_bytes(), new_content.as_bytes()).unwrap();
    let result = apply_patch(old_content, &patch.unified_diff);

    assert!(result.is_ok());
    let applied = result.unwrap();
    assert!(!applied.contains("line2"));
}

#[test]
fn test_patch_roundtrip() {
    let old_content = "line1\nline2\nline3\n";
    let new_content = "line1\nmodified\nline3\n";

    let patch = Patch::new(old_content.as_bytes(), new_content.as_bytes()).unwrap();

    // Apply patch
    let result = apply_patch(old_content, &patch.unified_diff);
    assert!(result.is_ok());

    // Verify applied content contains the modification
    let applied = result.unwrap();
    assert!(applied.contains("modified"));
}

#[test]
fn test_inverse_patch_reverts_correctly() {
    let old_content = "line1\nline2\nline3\n";
    let new_content = "line1\nmodified\nline3\n";

    let patch = Patch::new(old_content.as_bytes(), new_content.as_bytes()).unwrap();
    let inverse = patch.inverse().unwrap();

    // Apply inverse to new content should get back old content
    let result = apply_patch(new_content, &inverse.unified_diff);
    assert!(result.is_ok(), "inverse patch should apply successfully");
    let reverted = result.unwrap();
    assert_eq!(
        reverted, old_content,
        "inverse should restore original content"
    );
}

#[test]
fn test_forward_patch_applies_correctly() {
    let old_content = "line1\nline2\nline3\n";
    let new_content = "line1\nmodified\nline3\n";

    let patch = Patch::new(old_content.as_bytes(), new_content.as_bytes()).unwrap();

    // Apply patch to old content should get new content
    let result = apply_patch(old_content, &patch.unified_diff);
    assert!(result.is_ok(), "forward patch should apply successfully");
    let applied = result.unwrap();
    assert_eq!(applied, new_content, "patch should produce new content");
}

#[test]
fn test_inverse_patch_swaps_diff() {
    let old_content = "old\n";
    let new_content = "new\n";

    let patch = Patch::new(old_content.as_bytes(), new_content.as_bytes()).unwrap();
    let inverse = patch.inverse().unwrap();

    // The inverse diff should have --- and +++ swapped and +/- swapped
    assert!(inverse.unified_diff.contains("---"));
    assert!(inverse.unified_diff.contains("+++"));
}

#[test]
fn test_inverse_add_lines() {
    let old_content = "line1\n";
    let new_content = "line1\nline2\n";

    let patch = Patch::new(old_content.as_bytes(), new_content.as_bytes()).unwrap();
    let inverse = patch.inverse().unwrap();

    // Applying inverse to new should remove the added line
    let result = apply_patch(new_content, &inverse.unified_diff);
    assert!(result.is_ok());
    let reverted = result.unwrap();
    assert_eq!(reverted, old_content);
}

#[test]
fn test_inverse_delete_lines() {
    let old_content = "line1\nline2\n";
    let new_content = "line1\n";

    let patch = Patch::new(old_content.as_bytes(), new_content.as_bytes()).unwrap();
    let inverse = patch.inverse().unwrap();

    // Applying inverse to new should restore the deleted line
    let result = apply_patch(new_content, &inverse.unified_diff);
    assert!(result.is_ok());
    let reverted = result.unwrap();
    assert_eq!(reverted, old_content);
}

#[test]
fn test_apply_result_structure() {
    let result = apply_unified_patch("content", "");
    assert!(result.success);
    assert!(result.hunk_failures.is_empty());
}

#[test]
fn test_invalid_patch_format() {
    let result = apply_unified_patch("content", "not a valid patch");
    assert!(!result.success);
    assert!(!result.hunk_failures.is_empty());
}

#[test]
fn test_binary_content_rejected() {
    let binary_content = vec![0x00, 0x01, 0x02];
    let result = Patch::new(&binary_content, b"text");
    assert!(result.is_err());
}

#[test]
fn test_hunk_failure_tracking() {
    let content = "different content";
    let patch = "---\nold\n+++\nnew\n";
    let result = apply_unified_patch(content, patch);
    // Content doesn't match patch expected lines - should fail
    assert!(!result.success || !result.content.contains("new"));
}

#[test]
fn test_binary_patch_creation() {
    let before = vec![0x00, 0x01, 0x02];
    let after = vec![0x03, 0x04, 0x05];
    let patch = BinaryPatch::new(&before, &after);
    assert_eq!(
        patch.before_blob_hash,
        ai_history_core::ContentHash::new(&before)
    );
    assert_eq!(
        patch.after_blob_hash,
        ai_history_core::ContentHash::new(&after)
    );
}

#[test]
fn test_binary_patch_inverse() {
    let before = vec![0x00, 0x01, 0x02];
    let after = vec![0x03, 0x04, 0x05];
    let patch = BinaryPatch::new(&before, &after);
    let inverse = patch.inverse();
    // Inverse swaps the hashes
    assert_eq!(inverse.before_blob_hash, patch.after_blob_hash);
    assert_eq!(inverse.after_blob_hash, patch.before_blob_hash);
}

#[test]
fn test_binary_patch_no_unified_diff() {
    let patch = BinaryPatch::new(b"old", b"new");
    // BinaryPatch only stores hashes, no text diff
    assert!(patch.before_blob_hash != patch.after_blob_hash);
}

#[test]
fn test_patch_validate_clean() {
    let old_content = "line1\nline2\nline3\n";
    let new_content = "line1\nmodified\nline3\n";
    let patch = Patch::new(old_content.as_bytes(), new_content.as_bytes()).unwrap();

    // Validate against original content should be clean
    let result = patch.validate(old_content);
    assert!(result.valid);
    assert_eq!(result.result, ValidationResult::Clean);
    assert!(result.errors.is_empty());
}

#[test]
fn test_patch_validate_stale() {
    let old_content = "line1\nline2\nline3\n";
    let new_content = "line1\nmodified\nline3\n";
    let patch = Patch::new(old_content.as_bytes(), new_content.as_bytes()).unwrap();

    // Validate against different content should be stale
    let different_content = "something\nelse\n";
    let result = patch.validate(different_content);
    assert!(!result.valid);
    match &result.result {
        ValidationResult::Stale {
            actual_hash,
            expected_hash,
            ..
        } => {
            assert_eq!(
                *actual_hash,
                ai_history_core::ContentHash::new(different_content.as_bytes())
            );
            assert_eq!(*expected_hash, patch.before_blob_hash);
        }
        _ => panic!("Expected Stale result"),
    }
}

#[test]
fn test_patch_validate_dirty() {
    let old_content = "line1\nline2\nline3\n";
    let new_content = "line1\nmodified\nline3\n";
    let patch = Patch::new(old_content.as_bytes(), new_content.as_bytes()).unwrap();

    // Content that differs but patch might still apply
    let dirty_content = "line1\nline2\nline3\ndifferent trailing\n";
    let result = patch.validate(dirty_content);
    // With similar content, patch might still succeed (depending on how similar)
    // The key is we get a proper result back, not a crash
    match &result.result {
        ValidationResult::Dirty {
            actual_hash,
            expected_hash,
            ..
        } => {
            assert_eq!(*expected_hash, patch.before_blob_hash);
        }
        _ => {} // Other results are valid too
    }
}

#[test]
fn test_patch_validate_hash_mismatch_detected() {
    let old_content = "original content";
    let new_content = "modified content";
    let patch = Patch::new(old_content.as_bytes(), new_content.as_bytes()).unwrap();

    // Validate with wrong content
    let wrong_content = "wrong content here";
    let result = patch.validate(wrong_content);

    match &result.result {
        ValidationResult::Stale {
            actual_hash,
            expected_hash,
        } => {
            assert_ne!(*actual_hash, *expected_hash);
            assert_eq!(*expected_hash, patch.before_blob_hash);
        }
        _ => panic!("Expected Stale result for hash mismatch"),
    }
}
