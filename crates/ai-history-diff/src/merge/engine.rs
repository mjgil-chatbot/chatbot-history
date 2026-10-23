use super::MergeConflict;
use similar::{ChangeTag, TextDiff};

struct Edit {
    start: usize,
    end: usize,
    replacement: Vec<String>,
}

fn edits(base: &str, version: &str) -> Vec<Edit> {
    let diff = TextDiff::from_lines(base, version);
    let mut result = Vec::new();
    let mut active: Option<Edit> = None;
    let mut position = 0;
    for change in diff.iter_all_changes() {
        match change.tag() {
            ChangeTag::Equal => {
                if let Some(edit) = active.take() {
                    result.push(edit);
                }
                position += 1;
            }
            ChangeTag::Delete => {
                let edit = active.get_or_insert_with(|| Edit {
                    start: position,
                    end: position,
                    replacement: Vec::new(),
                });
                position += 1;
                edit.end = position;
            }
            ChangeTag::Insert => {
                active
                    .get_or_insert_with(|| Edit {
                        start: position,
                        end: position,
                        replacement: Vec::new(),
                    })
                    .replacement
                    .push(change.to_string());
            }
        }
    }
    if let Some(edit) = active {
        result.push(edit);
    }
    let original: Vec<_> = base.split_inclusive('\n').collect();
    let mut aligned = Vec::new();
    for edit in result {
        // Equal-length replacements can be compared at individual source lines.
        // This lets a shared adjacent edit agree without masking another edit.
        if edit.end - edit.start == edit.replacement.len() && edit.replacement.len() > 1 {
            for (offset, line) in edit.replacement.into_iter().enumerate() {
                let start = edit.start + offset;
                if original[start] != line {
                    aligned.push(Edit {
                        start,
                        end: start + 1,
                        replacement: vec![line],
                    });
                }
            }
        } else {
            aligned.push(edit);
        }
    }
    aligned
}

fn apply_region(base: &[String], start: usize, end: usize, edits: &[Edit]) -> String {
    let mut result = String::new();
    let mut cursor = start;
    for edit in edits {
        result.push_str(&base[cursor..edit.start].concat());
        result.push_str(&edit.replacement.concat());
        cursor = edit.end;
    }
    result.push_str(&base[cursor..end].concat());
    result
}

fn conflict_text(output: &mut String, ours: &str, theirs: &str) {
    output.push_str("<<<<<<< ours\n");
    output.push_str(ours);
    if !ours.is_empty() && !ours.ends_with('\n') {
        output.push('\n');
    }
    output.push_str("=======\n");
    output.push_str(theirs);
    if !theirs.is_empty() && !theirs.ends_with('\n') {
        output.push('\n');
    }
    output.push_str(">>>>>>> theirs\n");
}

pub(super) fn merge_text(base: &str, ours: &str, theirs: &str) -> (String, Vec<MergeConflict>) {
    let base_lines: Vec<String> = if base.is_empty() {
        Vec::new()
    } else {
        base.split_inclusive('\n').map(str::to_owned).collect()
    };
    let ours = edits(base, ours);
    let theirs = edits(base, theirs);
    let (mut left, mut right, mut cursor) = (0, 0, 0);
    let mut output = String::new();
    let mut conflicts = Vec::new();
    while left < ours.len() || right < theirs.len() {
        let start = match (ours.get(left), theirs.get(right)) {
            (Some(left), Some(right)) => left.start.min(right.start),
            (Some(left), None) => left.start,
            (None, Some(right)) => right.start,
            (None, None) => break,
        };
        output.push_str(&base_lines[cursor..start].concat());
        let (left_start, right_start) = (left, right);
        let mut end = start;
        // Collect overlapping edits, including transitive overlaps. Adjacent
        // source intervals remain independent; same-position insertions meet.
        loop {
            let previous = (left, right, end);
            while let Some(edit) = ours.get(left) {
                if edit.start < end || edit.start == start {
                    end = end.max(edit.end);
                    left += 1;
                } else {
                    break;
                }
            }
            while let Some(edit) = theirs.get(right) {
                if edit.start < end || edit.start == start {
                    end = end.max(edit.end);
                    right += 1;
                } else {
                    break;
                }
            }
            if previous == (left, right, end) {
                break;
            }
        }
        let ours_content = apply_region(&base_lines, start, end, &ours[left_start..left]);
        let theirs_content = apply_region(&base_lines, start, end, &theirs[right_start..right]);
        let original = base_lines[start..end].concat();
        if ours_content == theirs_content || right_start == right || theirs_content == original {
            output.push_str(&ours_content);
        } else if left_start == left || ours_content == original {
            output.push_str(&theirs_content);
        } else {
            conflicts.push(MergeConflict {
                base_start: start + 1,
                base_end: end,
                base_content: original,
                current_content: ours_content.clone(),
                target_content: theirs_content.clone(),
            });
            conflict_text(&mut output, &ours_content, &theirs_content);
        }
        cursor = end;
    }
    output.push_str(&base_lines[cursor..].concat());
    (output, conflicts)
}
