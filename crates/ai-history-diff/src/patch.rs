//! Patch creation and application

use super::diff::{denormalize_crlf, has_crlf, is_text_content, normalize_crlf};
use ai_history_core::{CoreError, CoreResult};
use serde::{Deserialize, Serialize};
use similar::TextDiff;
use std::fmt;

mod apply;

/// A patch that can be applied to transform old content into new content
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Patch {
    pub before_blob_hash: ai_history_core::ContentHash,
    pub after_blob_hash: ai_history_core::ContentHash,
    pub unified_diff: String,
}

/// An inverse patch (to go from new back to old)
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InversePatch {
    pub unified_diff: String,
}

/// A binary patch storing whole before/after blobs
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BinaryPatch {
    pub before_blob_hash: ai_history_core::ContentHash,
    pub after_blob_hash: ai_history_core::ContentHash,
}

impl BinaryPatch {
    /// Create a binary patch from before and after content
    pub fn new(before_content: &[u8], after_content: &[u8]) -> Self {
        Self {
            before_blob_hash: ai_history_core::ContentHash::new(before_content),
            after_blob_hash: ai_history_core::ContentHash::new(after_content),
        }
    }

    /// Create inverse binary patch (swap before/after)
    pub fn inverse(&self) -> Self {
        Self {
            before_blob_hash: self.after_blob_hash,
            after_blob_hash: self.before_blob_hash,
        }
    }
}

/// Result of patch application
#[derive(Debug, Clone)]
pub struct ApplyResult {
    pub success: bool,
    pub content: String,
    pub hunk_failures: Vec<HunkFailure>,
}

/// Information about a failed hunk
#[derive(Debug, Clone)]
pub struct HunkFailure {
    pub hunk_index: usize,
    pub reason: String,
}

/// Result of patch validation
#[derive(Debug, Clone, PartialEq)]
pub enum ValidationResult {
    /// Content matches expected before state - patch can be applied cleanly
    Clean,
    /// Content differs but patch might still apply
    Dirty {
        /// Hash of the actual content
        actual_hash: ai_history_core::ContentHash,
        /// Hash the patch expects
        expected_hash: ai_history_core::ContentHash,
        /// Number of lines that don't match the expected content
        line_mismatches: usize,
    },
    /// Content hash doesn't match and patch cannot be applied
    Stale {
        /// Hash of the actual content
        actual_hash: ai_history_core::ContentHash,
        /// Hash the patch expects
        expected_hash: ai_history_core::ContentHash,
    },
}

/// Result of patch validation
#[derive(Debug, Clone)]
pub struct ValidatePatchResult {
    pub valid: bool,
    pub result: ValidationResult,
    pub errors: Vec<String>,
}

impl Patch {
    /// Create a patch from old and new content
    pub fn new(old_content: &[u8], new_content: &[u8]) -> CoreResult<Self> {
        // For binary content, use whole-blob approach
        if !is_text_content(old_content) || !is_text_content(new_content) {
            return Err(CoreError::Deserialization(
                "Binary content not supported for diffing".to_string(),
            ));
        }

        Self::new_impl(old_content, new_content)
    }

    /// Create a patch, falling back to BinaryPatch for binary content.
    /// Returns Ok(Patch) for text content, Err(BinaryPatch) for binary content.
    pub fn try_new(old_content: &[u8], new_content: &[u8]) -> Result<Self, BinaryPatch> {
        if !is_text_content(old_content) || !is_text_content(new_content) {
            return Err(BinaryPatch::new(old_content, new_content));
        }
        Self::new_impl(old_content, new_content)
            .map_err(|_| BinaryPatch::new(old_content, new_content))
    }

    /// Internal implementation of patch creation (always text path)
    fn new_impl(old_content: &[u8], new_content: &[u8]) -> CoreResult<Self> {
        // Normalize CRLF to LF for consistent diffing
        let old_str = normalize_crlf(&String::from_utf8_lossy(old_content));
        let new_str = normalize_crlf(&String::from_utf8_lossy(new_content));
        let unified_diff = super::diff::unified_diff(&old_str, &new_str, 3);

        Ok(Self {
            before_blob_hash: ai_history_core::ContentHash::new(old_content),
            after_blob_hash: ai_history_core::ContentHash::new(new_content),
            unified_diff,
        })
    }

    /// Create an inverse patch (to revert changes)
    pub fn inverse(&self) -> CoreResult<InversePatch> {
        // Parse the unified diff and swap old/new for inverse
        let inverse_diff = swap_unified_diff(&self.unified_diff)?;
        Ok(InversePatch {
            unified_diff: inverse_diff,
        })
    }

    /// Apply this patch to content
    pub fn apply(&self, content: &str) -> ApplyResult {
        apply_unified_patch(content, &self.unified_diff)
    }

    /// Validate that the content matches what the patch expects
    pub fn validate(&self, content: &str) -> ValidatePatchResult {
        // Normalize for comparison if needed
        let normalized_content = if has_crlf(content) {
            normalize_crlf(content)
        } else {
            content.to_string()
        };

        let actual_hash = ai_history_core::ContentHash::new(content.as_bytes());

        // First check if hash matches - if so, patch is clean
        if actual_hash == self.before_blob_hash {
            return ValidatePatchResult {
                valid: true,
                result: ValidationResult::Clean,
                errors: vec![],
            };
        }

        // Hash mismatch - check if content can still be patched
        let apply_result = apply_unified_patch(content, &self.unified_diff);

        if apply_result.success && apply_result.hunk_failures.is_empty() {
            // Patch applied but content was different - compute line mismatches
            let _diff = TextDiff::from_lines(&normalized_content, &self.before_blob_hash.to_hex());
            // Actually, we need the original content hash's hex to compare
            // Let me just compute a line-level diff against the expected content
            // For Dirty case, we compute how many lines differ
            let line_mismatches = compute_line_mismatches(&normalized_content, &self.unified_diff);

            ValidatePatchResult {
                valid: true,
                result: ValidationResult::Dirty {
                    actual_hash,
                    expected_hash: self.before_blob_hash,
                    line_mismatches,
                },
                errors: vec![],
            }
        } else {
            // Patch failed to apply - stale case
            ValidatePatchResult {
                valid: false,
                result: ValidationResult::Stale {
                    actual_hash,
                    expected_hash: self.before_blob_hash,
                },
                errors: apply_result
                    .hunk_failures
                    .iter()
                    .map(|f| format!("Hunk {}: {}", f.hunk_index, f.reason))
                    .collect(),
            }
        }
    }
}

impl fmt::Display for Patch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Patch {{ {} -> {} }}",
            self.before_blob_hash, self.after_blob_hash
        )
    }
}

/// Swap old and new file names in unified diff header
fn swap_unified_diff(diff: &str) -> CoreResult<String> {
    let lines: Vec<&str> = diff.lines().collect();
    let mut result = Vec::new();

    let mut old_name = None;
    for line in lines {
        if let Some(name) = line.strip_prefix("--- ") {
            old_name = Some(name);
        } else if let Some(name) = line.strip_prefix("+++ ") {
            let old = old_name
                .take()
                .ok_or_else(|| CoreError::Deserialization("Invalid patch header order".into()))?;
            result.push(format!("--- {}", name));
            result.push(format!("+++ {}", old));
        } else {
            result.push(line.to_string());
        }
    }
    // Also need to swap +/-, so process hunk headers
    let processed = swap_diff_hunks(&result.join("\n"))?;
    Ok(processed)
}

/// Swap deletion and insertion lines in a diff
fn swap_diff_hunks(diff: &str) -> CoreResult<String> {
    let lines: Vec<&str> = diff.lines().collect();
    let mut result = Vec::new();
    let mut i = 0;

    while i < lines.len() {
        let line = lines[i];

        // Check for hunk header like "@@ -1,3 +1,4 @@"
        if line.starts_with("@@") {
            // Parse and swap the ranges
            let swapped = swap_hunk_range(line)?;
            result.push(swapped);
            i += 1;

            // Process lines until next hunk or EOF
            while i < lines.len() && !lines[i].starts_with("@@") {
                let diff_line = lines[i];
                if diff_line.starts_with('-') {
                    // Deletion becomes insertion
                    result.push(format!("+{}", &diff_line[1..]));
                } else if diff_line.starts_with('+') {
                    // Insertion becomes deletion
                    result.push(format!("-{}", &diff_line[1..]));
                } else if diff_line.starts_with(' ') || diff_line.is_empty() {
                    // Context lines stay as-is
                    result.push(diff_line.to_string());
                } else {
                    // Unknown line type - keep as-is
                    result.push(diff_line.to_string());
                }
                i += 1;
            }
        } else {
            result.push(line.to_string());
            i += 1;
        }
    }

    Ok(result.join("\n"))
}

/// Swap the range information in an hunk header
fn swap_hunk_range(line: &str) -> CoreResult<String> {
    let hunk = apply::parse_header(line, 0).map_err(|e| CoreError::Deserialization(e.message))?;
    Ok(format!(
        "@@ -{},{} +{},{} @@",
        hunk.new_start, hunk.new_count, hunk.old_start, hunk.old_count
    ))
}

/// Compute the number of lines that differ between content and what patch expects
fn compute_line_mismatches(content: &str, patch: &str) -> usize {
    // Extract the expected old content from the patch
    let expected_lines = extract_patch_old_lines(patch);
    let content_lines: Vec<&str> = content.lines().collect();

    let mut mismatches = 0;
    let min_len = content_lines.len().min(expected_lines.len());

    for i in 0..min_len {
        if content_lines[i] != expected_lines[i] {
            mismatches += 1;
        }
    }

    // Any extra lines count as mismatches
    if content_lines.len() > expected_lines.len() {
        mismatches += content_lines.len() - expected_lines.len();
    }

    mismatches
}

/// Extract the expected "old" lines from a unified diff patch
fn extract_patch_old_lines(patch: &str) -> Vec<String> {
    let mut result = Vec::new();
    let lines: Vec<&str> = patch.lines().collect();

    let mut in_old_section = false;
    let mut in_hunk = false;

    for line in lines {
        if line.starts_with("--- ") {
            in_old_section = true;
            continue;
        }
        if line.starts_with("+++ ") {
            in_old_section = false;
            continue;
        }
        if line.starts_with("@@") {
            in_hunk = true;
            continue;
        }

        if in_old_section && in_hunk {
            if line.starts_with('-') {
                result.push(line[1..].to_string());
            } else if line.starts_with('+') || line.starts_with(' ') {
                // Skip additions and context
                continue;
            } else if line.starts_with('\\') {
                continue;
            } else {
                result.push(line.to_string());
            }
        }
    }

    result
}

/// Apply a unified diff patch to content with hunk failure reporting
pub fn apply_unified_patch(content: &str, patch: &str) -> ApplyResult {
    if patch.is_empty() {
        return ApplyResult {
            success: true,
            content: content.to_string(),
            hunk_failures: vec![],
        };
    }

    if !patch.contains("---") || !patch.contains("+++") {
        return ApplyResult {
            success: false,
            content: content.to_string(),
            hunk_failures: vec![HunkFailure {
                hunk_index: 0,
                reason: "Invalid patch format: missing --- or +++ lines".to_string(),
            }],
        };
    }

    // Detect if input has CRLF and normalize for processing
    let original_has_crlf = has_crlf(content);
    let normalized_content = normalize_crlf(content);

    match apply::apply(&normalized_content, patch) {
        Ok(applied) => {
            // Restore CRLF if original had it
            let final_content = denormalize_crlf(&applied, original_has_crlf);
            ApplyResult {
                success: true,
                content: final_content,
                hunk_failures: vec![],
            }
        }
        Err(e) => ApplyResult {
            success: false,
            content: content.to_string(),
            hunk_failures: vec![HunkFailure {
                hunk_index: e.index,
                reason: e.message,
            }],
        },
    }
}

/// Validate a patch
pub fn apply_patch(content: &str, patch: &str) -> CoreResult<String> {
    apply::apply(content, patch).map_err(|error| CoreError::Deserialization(error.message))
}

/// Validate a patch
pub fn validate_patch(content: &str, patch: &str) -> bool {
    apply_patch(content, patch).is_ok()
}

#[cfg(test)]
mod tests;
