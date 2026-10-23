use ai_history_diff::patch::{apply_patch, apply_unified_patch, Patch};

#[test]
fn hunk_coordinates_and_zero_count_insertions_use_original_source_positions() {
    for (before, patch, expected) in [
        (
            "one\ntwo\nthree\n",
            "--- a/f\n+++ b/f\n@@ -2,1 +2,1 @@\n-two\n+TWO\n",
            "one\nTWO\nthree\n",
        ),
        (
            "one\ntwo\n",
            "--- a/f\n+++ b/f\n@@ -1,0 +2,1 @@\n+between\n",
            "one\nbetween\ntwo\n",
        ),
        (
            "one\ntwo\nthree\nfour\nfive\n",
            "--- a/f\n+++ b/f\n@@ -1,1 +0,0 @@\n-one\n@@ -4,1 +3,1 @@\n-four\n+FOUR\n",
            "two\nthree\nFOUR\nfive\n",
        ),
    ] {
        let result = apply_unified_patch(before, patch);
        assert!(result.success, "{:?}", result.hunk_failures);
        assert_eq!(result.content, expected);
        assert_eq!(apply_patch(before, patch).unwrap(), expected);
    }
}

#[test]
fn malformed_or_truncated_hunks_are_rejected_without_partial_output_or_panics() {
    for patch in [
        "--- a/f\n+++ b/f\n@@ invalid @@\n-one\n+new\n",
        "--- a/f\n+++ b/f\n@@ -1,2 +1,1 @@\n-one\n+new\n",
        "--- a/f\n+++ b/f\n@@ -1,1 +1,1 @@\n wrong context\n",
        "--- a/f\n+++ b/f\n@@ -0,1 +1,1 @@\n-one\n+new\n",
        "--- a/f\n+++ b/f\n@@ -999,1 +1,1 @@\n-one\n+new\n",
        "--- a/f\n+++ b/f\n@@ -1,1 +1,1 @@\n-one\n+new\n?unknown\n",
        "prefix --- does not form a file header +++\n",
        "+++ b/f\n--- a/f\n@@ -1 +1 @@\n-one\n+new\n",
        "--- a/f\n+++ b/f\n@@ -18446744073709551615,2 +1,1 @@\n-one\n+new\n",
    ] {
        let result = std::panic::catch_unwind(|| apply_unified_patch("one\ntwo\n", patch))
            .expect("invalid patch panicked");
        assert!(!result.success, "accepted malformed patch {:?}", patch);
        assert_eq!(result.content, "one\ntwo\n");
        assert!(!result.hunk_failures.is_empty());
        assert!(apply_patch("one\ntwo\n", patch).is_err());
    }
}

#[test]
fn generated_patches_and_inverses_preserve_exact_final_newline_bytes() {
    for (before, after) in [
        ("one\n", "ONE\n"),
        ("", "first\n"),
        ("without newline", "with newline\n"),
        ("with newline\n", "without newline"),
        ("one\r\ntwo\r\n", "one\r\nTWO\r\n"),
    ] {
        let patch = Patch::new(before.as_bytes(), after.as_bytes()).unwrap();
        let applied = patch.apply(before);
        assert!(applied.success, "{:?}", applied.hunk_failures);
        assert_eq!(applied.content, after);
        let inverse = patch.inverse().unwrap();
        let restored = apply_unified_patch(after, &inverse.unified_diff);
        assert!(restored.success, "{:?}", restored.hunk_failures);
        assert_eq!(restored.content, before);
    }
}

#[test]
fn second_hunk_failures_report_the_correct_index_and_preserve_input() {
    let before = "one\ntwo\nthree\n";
    let patch =
        "--- a/f\n+++ b/f\n@@ -1,1 +1,1 @@\n-one\n+ONE\n@@ -3,1 +3,1 @@\n-not-three\n+THREE\n";
    let result = apply_unified_patch(before, patch);
    assert!(!result.success);
    assert_eq!(result.content, before);
    assert_eq!(result.hunk_failures[0].hunk_index, 1);
}
