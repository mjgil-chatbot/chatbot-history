use ai_history_diff::merge::{
    apply_merge_result, apply_merge_result_with_options, three_way_merge,
    three_way_merge_with_options, MergeError, MergeOptions, MergeStrategy,
};

#[test]
fn nonoverlapping_edits_and_identical_changes_merge_to_independently_expected_bytes() {
    for (base, ours, theirs, expected) in [
        (
            "a\nb\nc\nd\n",
            "a\nB\nc\nd\n",
            "a\nb\nc\nD\n",
            "a\nB\nc\nD\n",
        ),
        ("a\nb\nc\n", "a\nc\n", "a\nb\nc\ntail\n", "a\nc\ntail\n"),
        (
            "a\nb\nc\n",
            "head\na\nb\nc\n",
            "a\nB\nc\n",
            "head\na\nB\nc\n",
        ),
        ("a\nb\nc\n", "a\nB\nc\n", "a\nB\nc\n", "a\nB\nc\n"),
        (
            "a\nb\nc\nd\n",
            "a\nB\nC\nd\n",
            "a\nb\nC\nd\n",
            "a\nB\nC\nd\n",
        ),
    ] {
        let merged = three_way_merge(base, ours, theirs).unwrap();
        assert!(merged.success, "{:?}", merged.conflicts);
        assert!(merged.conflicts.is_empty());
        assert_eq!(merged.content, expected);
    }
}

#[test]
fn conflicts_preserve_base_provenance_and_accept_both_contains_both_versions() {
    let (base, ours, theirs) = ("a\nb\nc\n", "a\nours\nc\n", "a\ntheirs\nc\n");
    let merged = three_way_merge(base, ours, theirs).unwrap();
    assert!(!merged.success);
    assert_eq!(merged.conflicts.len(), 1);
    let conflict = &merged.conflicts[0];
    assert_eq!((conflict.base_start, conflict.base_end), (2, 2));
    assert_eq!(conflict.base_content, "b\n");
    assert_eq!(conflict.current_content, "ours\n");
    assert_eq!(conflict.target_content, "theirs\n");
    let both = apply_merge_result(base, ours, theirs, MergeStrategy::AcceptBoth).unwrap();
    assert!(!both.success);
    assert_eq!(
        both.content,
        "a\n<<<<<<< ours\nours\n=======\ntheirs\n>>>>>>> theirs\nc\n"
    );
    assert!(
        matches!(apply_merge_result(base, ours, theirs, MergeStrategy::RejectOnConflict), Err(MergeError::Structured { conflicts, .. }) if conflicts.len()==1)
    );
}

#[test]
fn options_and_strategies_preserve_line_endings_and_enforce_conflict_limits() {
    let options = MergeOptions {
        max_conflicts: 1,
        normalize_crlf: false,
    };
    let result = three_way_merge_with_options(
        "a\r\nb\r\nc\r\n",
        "A\r\nb\r\nc\r\n",
        "a\r\nb\r\nC\r\n",
        &options,
    )
    .unwrap();
    assert!(result.success);
    assert_eq!(result.content, "A\r\nb\r\nC\r\n");
    for (strategy, expected) in [
        (MergeStrategy::AcceptOurs, "ours\n"),
        (MergeStrategy::AcceptTheirs, "theirs\n"),
    ] {
        let result =
            apply_merge_result_with_options("base\n", "ours\n", "theirs\n", strategy, &options)
                .unwrap();
        assert!(result.success);
        assert_eq!(result.content, expected);
    }
    let limit = MergeOptions {
        max_conflicts: 0,
        ..options
    };
    assert!(matches!(
        three_way_merge_with_options("base\n", "ours\n", "theirs\n", &limit),
        Err(MergeError::TooManyConflicts { count: 1 })
    ));
    assert!(matches!(
        three_way_merge("a\0", "ours", "theirs"),
        Err(MergeError::BinaryContent)
    ));
}
