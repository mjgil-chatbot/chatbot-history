#[derive(Debug)]
pub(super) struct Failure {
    pub(super) index: usize,
    pub(super) message: String,
}
fn fail(index: usize, message: impl Into<String>) -> Failure {
    Failure {
        index,
        message: message.into(),
    }
}

pub(super) struct Hunk {
    pub(super) old_start: usize,
    pub(super) old_count: usize,
    pub(super) new_start: usize,
    pub(super) new_count: usize,
}

fn range(raw: &str, prefix: char, index: usize) -> Result<(usize, usize), Failure> {
    let raw = raw
        .strip_prefix(prefix)
        .ok_or_else(|| fail(index, "Invalid hunk range prefix"))?;
    let (start, count) = raw.split_once(',').unwrap_or((raw, "1"));
    let start: usize = start
        .parse()
        .map_err(|_| fail(index, "Invalid hunk start"))?;
    let count: usize = count
        .parse()
        .map_err(|_| fail(index, "Invalid hunk count"))?;
    if (count != 0 && start == 0) || start.checked_add(count).is_none() {
        return Err(fail(index, "Invalid or overflowing hunk range"));
    }
    Ok((start, count))
}

pub(super) fn parse_header(line: &str, index: usize) -> Result<Hunk, Failure> {
    let body = line
        .strip_prefix("@@")
        .and_then(|s| s.split_once("@@").map(|p| p.0))
        .ok_or_else(|| fail(index, "Invalid hunk header"))?;
    let parts: Vec<_> = body.split_whitespace().collect();
    if parts.len() != 2 {
        return Err(fail(index, "Invalid hunk ranges"));
    }
    let (old_start, old_count) = range(parts[0], '-', index)?;
    let (new_start, new_count) = range(parts[1], '+', index)?;
    Ok(Hunk {
        old_start,
        old_count,
        new_start,
        new_count,
    })
}

#[derive(Clone, Copy)]
struct Line<'a> {
    text: &'a str,
    newline: bool,
}

pub(super) fn apply<'a>(content: &'a str, patch: &'a str) -> Result<String, Failure> {
    if patch.is_empty() {
        return Ok(content.to_owned());
    }
    let lines: Vec<_> = patch.lines().collect();
    if lines.len() < 2 || !lines[0].starts_with("--- ") || !lines[1].starts_with("+++ ") {
        return Err(fail(
            0,
            "Invalid patch format: expected ordered --- and +++ headers",
        ));
    }
    let source: Vec<_> = if content.is_empty() {
        Vec::new()
    } else {
        content
            .split_inclusive('\n')
            .map(|line| {
                let text = line.strip_suffix('\n').unwrap_or(line);
                Line {
                    text: text.strip_suffix('\r').unwrap_or(text),
                    newline: line.ends_with('\n'),
                }
            })
            .collect()
    };
    let mut output: Vec<Line<'a>> = Vec::new();
    let mut cursor = 0;
    let mut offset = 2;
    let mut index = 0;
    while offset < lines.len() {
        let hunk = parse_header(lines[offset], index)?;
        let start = if hunk.old_count == 0 {
            hunk.old_start
        } else {
            hunk.old_start - 1
        };
        if start < cursor || start > source.len() || hunk.old_count > source.len() - start {
            return Err(fail(
                index,
                "Hunk range is outside content or overlaps an earlier hunk",
            ));
        }
        output.extend_from_slice(&source[cursor..start]);
        cursor = start;
        let new_start = if hunk.new_count == 0 {
            hunk.new_start
        } else {
            hunk.new_start - 1
        };
        if new_start != output.len() {
            return Err(fail(
                index,
                "New hunk position is inconsistent with previous changes",
            ));
        }
        offset += 1;
        let mut old_seen = 0;
        let mut new_seen = 0;
        let mut previous: Option<(Option<usize>, Option<usize>)> = None;
        while offset < lines.len() && !lines[offset].starts_with("@@") {
            let line = lines[offset];
            if line == "\\ No newline at end of file" {
                let (old, new) = previous
                    .take()
                    .ok_or_else(|| fail(index, "Unexpected no-newline marker"))?;
                if let Some(old) = old {
                    if source[old].newline || old + 1 != source.len() {
                        return Err(fail(index, "No-newline marker does not match source"));
                    }
                }
                if let Some(new) = new {
                    output[new].newline = false;
                }
                offset += 1;
                continue;
            }
            if previous.is_some_and(|(old, _)| old.is_some_and(|old| !source[old].newline)) {
                return Err(fail(index, "Missing no-newline marker for source"));
            }
            let (tag, text) = line
                .split_at_checked(1)
                .ok_or_else(|| fail(index, "Empty hunk line lacks a prefix"))?;
            match tag {
                "-" | " " => {
                    if old_seen >= hunk.old_count || cursor >= source.len() {
                        return Err(fail(index, "Hunk consumes more source lines than declared"));
                    }
                    if source[cursor].text != text {
                        return Err(fail(
                            index,
                            format!(
                                "Patch mismatch at line {}: expected {:?}, got {:?}",
                                cursor + 1,
                                text,
                                source[cursor].text
                            ),
                        ));
                    }
                    let old = cursor;
                    cursor += 1;
                    old_seen += 1;
                    if tag == " " {
                        if new_seen >= hunk.new_count {
                            return Err(fail(index, "Hunk exceeds declared output count"));
                        }
                        output.push(Line {
                            text,
                            newline: true,
                        });
                        new_seen += 1;
                        previous = Some((Some(old), Some(output.len() - 1)));
                    } else {
                        previous = Some((Some(old), None));
                    }
                }
                "+" => {
                    if new_seen >= hunk.new_count {
                        return Err(fail(index, "Hunk exceeds declared output count"));
                    }
                    output.push(Line {
                        text,
                        newline: true,
                    });
                    new_seen += 1;
                    previous = Some((None, Some(output.len() - 1)));
                }
                _ => return Err(fail(index, "Invalid hunk line prefix")),
            }
            offset += 1;
        }
        if previous.is_some_and(|(old, _)| old.is_some_and(|old| !source[old].newline)) {
            return Err(fail(index, "Missing no-newline marker for source"));
        }
        if old_seen != hunk.old_count || new_seen != hunk.new_count {
            return Err(fail(index, "Hunk line counts do not match header"));
        }
        index += 1;
    }
    output.extend_from_slice(&source[cursor..]);
    let mut result = String::new();
    for (position, line) in output.iter().enumerate() {
        if !line.newline && position + 1 != output.len() {
            return Err(fail(
                index.saturating_sub(1),
                "No-newline marker occurs before end of output",
            ));
        }
        result.push_str(line.text);
        if line.newline {
            result.push('\n');
        }
    }
    Ok(result)
}
