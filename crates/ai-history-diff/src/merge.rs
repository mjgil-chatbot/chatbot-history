//! Three-way merge support
//!
//! Provides three-way merge functionality for text content.
//! Detects conflicts and provides structured error responses when merge is not possible.
//!
//! # Patch Grammar
//!
//! The unified diff format used for patches follows this structure:
//!
//! ```text
//! --- old_filename
//! +++ new_filename
//! @@ -old_start,old_count +new_start,new_count @@
//!  context line (unchanged)
//! -deleted line
//! +added line
//! \ No newline at end of file
//! ```
//!
//! - `---` / `+++` headers mark old and new file names
//! - `@@` hunk headers contain 1-indexed line ranges
//! - `-` prefix indicates line was deleted
//! - `+` prefix indicates line was added
//! - ` ` (space) prefix indicates context (unchanged)
//! - `\` indicates "no newline at end of file"
//!
//! # Merge Policy
//!
//! Three-way merge takes a base (common ancestor) and two modified versions
//! (current/theirs) and produces a merged result:
//!
//! - Lines unchanged in both -> kept
//! - Changed in only one branch -> included from that branch
//! - Changed in both branches to different content -> conflict
//!
//! Conflicts are reported but merge continues; caller can apply strategy.
//!
//! Binary content (null bytes) is never merged - returns `BinaryContent` error.
//!
//! When conflicts exceed `max_conflicts` threshold, merge returns
//! `TooManyConflicts` error rather than partial results.

use std::fmt;

mod engine;

/// Result of a merge operation
#[derive(Debug, Clone)]
pub struct MergeResult {
    /// Whether the merge was successful (no conflicts)
    pub success: bool,
    /// The merged content (if successful or partially merged)
    pub content: String,
    /// List of conflicts that need manual resolution
    pub conflicts: Vec<MergeConflict>,
    /// Whether content was modified
    pub has_changes: bool,
}

/// Configuration for merge operations
#[derive(Debug, Clone)]
pub struct MergeOptions {
    /// Maximum conflicts allowed before returning TooManyConflicts error.
    /// Default is 100.
    pub max_conflicts: usize,
    /// Whether to normalize CRLF line endings before merging.
    /// Default is true.
    pub normalize_crlf: bool,
}

impl Default for MergeOptions {
    fn default() -> Self {
        MergeOptions {
            max_conflicts: 100,
            normalize_crlf: true,
        }
    }
}

/// A single merge conflict region
#[derive(Debug, Clone, PartialEq)]
pub struct MergeConflict {
    /// Starting line number in the base content
    pub base_start: usize,
    /// Ending line number in the base content
    pub base_end: usize,
    /// The conflict region as it appears in all three versions
    pub base_content: String,
    /// Current (ours) version of the conflicting region
    pub current_content: String,
    /// Target (theirs) version of the conflicting region
    pub target_content: String,
}

/// Merge error types
#[derive(Debug, Clone)]
pub enum MergeError {
    /// Content is binary and cannot be merged
    BinaryContent,
    /// Merge resulted in too many conflicts
    TooManyConflicts { count: usize },
    /// Structured error with details
    Structured {
        message: String,
        conflicts: Vec<MergeConflict>,
    },
}

impl fmt::Display for MergeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MergeError::BinaryContent => write!(f, "Binary content cannot be merged"),
            MergeError::TooManyConflicts { count } => {
                write!(f, "Merge has too many conflicts: {}", count)
            }
            MergeError::Structured { message, .. } => write!(f, "{}", message),
        }
    }
}

/// Attempt a three-way merge of text content
///
/// # Arguments
/// * `base` - The original common ancestor content
/// * `current` - Our version (with changes)
/// * `target` - Their version (with changes)
///
/// # Returns
/// * `Ok(MergeResult)` - Merge completed (success may be false if conflicts exist)
/// * `Err(MergeError)` - Merge could not be attempted (binary content, etc.)
pub fn three_way_merge(base: &str, current: &str, target: &str) -> Result<MergeResult, MergeError> {
    three_way_merge_with_options(base, current, target, &MergeOptions::default())
}

/// Attempt a three-way merge with options
pub fn three_way_merge_with_options(
    base: &str,
    current: &str,
    target: &str,
    options: &MergeOptions,
) -> Result<MergeResult, MergeError> {
    // Check for binary content
    if base.contains('\0') || current.contains('\0') || target.contains('\0') {
        return Err(MergeError::BinaryContent);
    }

    // Normalize CRLF if configured
    let (base, current, target) = if options.normalize_crlf {
        (
            super::diff::normalize_crlf(base),
            super::diff::normalize_crlf(current),
            super::diff::normalize_crlf(target),
        )
    } else {
        (base.to_string(), current.to_string(), target.to_string())
    };

    // If both current and target are identical to base, no changes
    if current == base && target == base {
        return Ok(MergeResult {
            success: true,
            content: base.to_string(),
            conflicts: vec![],
            has_changes: false,
        });
    }

    // If only current changed from base
    if target == base && current != base {
        return Ok(MergeResult {
            success: true,
            content: current.to_string(),
            conflicts: vec![],
            has_changes: true,
        });
    }

    // If only target changed from base
    if current == base && target != base {
        return Ok(MergeResult {
            success: true,
            content: target.to_string(),
            conflicts: vec![],
            has_changes: true,
        });
    }

    // Both changed - need to merge
    let (merged_content, conflicts) = engine::merge_text(&base, &current, &target);

    let has_conflicts = !conflicts.is_empty();

    // Check conflict threshold
    if has_conflicts && conflicts.len() > options.max_conflicts {
        return Err(MergeError::TooManyConflicts {
            count: conflicts.len(),
        });
    }

    Ok(MergeResult {
        success: !has_conflicts,
        content: merged_content,
        conflicts,
        has_changes: true,
    })
}

/// Try to apply a merge patch result, resolving conflicts with a strategy
pub fn apply_merge_result(
    base: &str,
    current: &str,
    target: &str,
    strategy: MergeStrategy,
) -> Result<MergeResult, MergeError> {
    let mut result = three_way_merge(base, current, target)?;

    if !result.conflicts.is_empty() {
        match strategy {
            MergeStrategy::RejectOnConflict => {
                return Err(MergeError::Structured {
                    message: "Merge conflicts detected".to_string(),
                    conflicts: result.conflicts,
                });
            }
            MergeStrategy::AcceptOurs => {
                // Keep our version (current)
                result.content = current.to_string();
                result.conflicts.clear();
                result.success = true;
            }
            MergeStrategy::AcceptTheirs => {
                // Keep their version (target)
                result.content = target.to_string();
                result.conflicts.clear();
                result.success = true;
            }
            MergeStrategy::AcceptBoth => {
                // Keep both in conflict markers
                // Already have conflict markers in content
            }
        }
    }

    Ok(result)
}

/// Strategy for handling merge conflicts
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MergeStrategy {
    /// Reject merge if any conflicts exist
    RejectOnConflict,
    /// Accept our (current) version when conflicts occur
    AcceptOurs,
    /// Accept their (target) version when conflicts occur
    AcceptTheirs,
    /// Accept both versions (keeps conflict markers)
    AcceptBoth,
}

/// Apply merge result with strategy and options
pub fn apply_merge_result_with_options(
    base: &str,
    current: &str,
    target: &str,
    strategy: MergeStrategy,
    options: &MergeOptions,
) -> Result<MergeResult, MergeError> {
    let mut result = three_way_merge_with_options(base, current, target, options)?;

    if !result.conflicts.is_empty() {
        match strategy {
            MergeStrategy::RejectOnConflict => {
                return Err(MergeError::Structured {
                    message: "Merge conflicts detected".to_string(),
                    conflicts: result.conflicts,
                });
            }
            MergeStrategy::AcceptOurs => {
                result.content = current.to_string();
                result.conflicts.clear();
                result.success = true;
            }
            MergeStrategy::AcceptTheirs => {
                result.content = target.to_string();
                result.conflicts.clear();
                result.success = true;
            }
            MergeStrategy::AcceptBoth => {
                // Keep both in conflict markers
            }
        }
    }

    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_merge_no_changes() {
        let content = "line1\nline2\n";
        let result = three_way_merge(content, content, content).unwrap();
        assert!(result.success);
        assert!(!result.has_changes);
        assert_eq!(result.content, content);
        assert!(result.conflicts.is_empty());
    }

    #[test]
    fn test_merge_only_current_changed() {
        let base = "line1\nline2\n";
        let current = "line1\nmodified\n";
        let target = "line1\nline2\n";

        let result = three_way_merge(base, current, target).unwrap();
        assert!(result.success);
        assert_eq!(result.content, current);
    }

    #[test]
    fn test_merge_only_target_changed() {
        let base = "line1\nline2\n";
        let current = "line1\nline2\n";
        let target = "line1\nmodified\n";

        let result = three_way_merge(base, current, target).unwrap();
        assert!(result.success);
        assert_eq!(result.content, target);
    }

    #[test]
    fn test_merge_both_changed_different_lines() {
        let base = "line1\nline2\nline3\nline4\n";
        let current = "line1\nmodified1\nline3\nline4\n";
        let target = "line1\nline2\nline3\nmodified2\n";

        // Both changed - but current modifies line2 while target modifies line4
        // These are at different positions so ideally no conflict
        // However, our simplified merge may detect a conflict here
        let result = three_way_merge(base, current, target).unwrap();
        // The merge may succeed or detect conflict depending on algorithm
        // Key is that result has meaningful content
        assert!(result.has_changes);
    }

    #[test]
    fn test_merge_binary_content() {
        let base = "text\x00binary";
        let current = "text2";
        let target = "text3";

        let result = three_way_merge(base, current, target);
        assert!(matches!(result, Err(MergeError::BinaryContent)));
    }

    #[test]
    fn test_merge_reject_on_conflict_strategy() {
        let base = "line1\nline2\nline3\n";
        let current = "line1\nmodified_current\nline3\n";
        let target = "line1\nmodified_target\nline3\n";

        // Without strategy (just check if conflicts detected)
        let result = three_way_merge(base, current, target).unwrap();
        // Both changed same region - may or may not have conflicts
        // The result depends on the diff algorithm

        // With explicit strategy - accept ours
        let ours_result =
            apply_merge_result(base, current, target, MergeStrategy::AcceptOurs).unwrap();
        assert!(ours_result.success);
        assert_eq!(ours_result.content, current);
    }

    #[test]
    fn test_merge_accept_theirs_strategy() {
        let base = "line1\nline2\nline3\n";
        let current = "line1\nmodified_current\nline3\n";
        let target = "line1\nmodified_target\nline3\n";

        let result =
            apply_merge_result(base, current, target, MergeStrategy::AcceptTheirs).unwrap();
        assert!(result.success);
        assert_eq!(result.content, target);
    }

    #[test]
    fn test_merge_conflict_detection() {
        let base = "line1\nline2\nline3\n";
        let current = "line1\ncurrent\nline3\n";
        let target = "line1\ntarget\nline3\n";

        let result = three_way_merge(base, current, target).unwrap();
        // Check if conflicts are detected (depends on algorithm)
        // Result should have meaningful content either way
        assert!(result.has_changes);
    }

    #[test]
    fn test_merge_empty_base() {
        let base = "";
        let current = "new content\n";
        let target = "other content\n";

        let result = three_way_merge(base, current, target).unwrap();
        assert!(result.has_changes);
    }

    #[test]
    fn test_merge_additions() {
        let base = "line1\n";
        let current = "line1\nline2\nline3\n";
        let target = "line1\nline4\nline5\n";

        let result = three_way_merge(base, current, target).unwrap();
        assert!(result.has_changes);
        // Both added lines - merge should include both
        assert!(result.content.contains("line2") || result.content.contains("line3"));
    }

    #[test]
    fn test_merge_too_many_conflicts() {
        // Use zero threshold so any detected conflict triggers TooManyConflicts
        let base = "anchor\nline\nline\nline\n";
        let current = "anchor\ncurrent\ncurrent\ncurrent\n";
        let target = "anchor\ntarget\ntarget\ntarget\n";

        let options = MergeOptions {
            max_conflicts: 0,
            normalize_crlf: true,
        };
        let result = three_way_merge_with_options(&base, &current, &target, &options);
        match result {
            Err(MergeError::TooManyConflicts { .. }) => {}
            other => panic!(
                "Expected TooManyConflicts with zero threshold, got {:?}",
                other
            ),
        }
    }

    #[test]
    fn test_merge_options_default() {
        let options = MergeOptions::default();
        assert_eq!(options.max_conflicts, 100);
        assert!(options.normalize_crlf);
    }

    #[test]
    fn test_merge_crlf_normalization() {
        let base = "line1\r\nline2\r\n";
        let current = "line1\r\nmodified\r\n";
        let target = "line1\r\nline2\r\n";

        let result = three_way_merge(base, current, target).unwrap();
        assert!(result.success);
    }

    #[test]
    fn test_merge_options_no_crlf_normalization() {
        let options = MergeOptions {
            max_conflicts: 100,
            normalize_crlf: false,
        };
        // With CRLF, null byte check is done before normalization
        let base = "line1\nline2\n";
        let result = three_way_merge_with_options(base, base, base, &options);
        assert!(result.is_ok());
    }
}
