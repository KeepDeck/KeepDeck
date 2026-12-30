//! Resolve positions only against edits computed from the accepted text pair.
use super::edits::MAX_LINES;
use crate::domain::wire::*;
use GitFailure::{IndexTooLarge, IndexUnsupported, Stale};

pub(crate) struct Partial<'a> {
    pub index: &'a GitStage,
    pub head: &'a GitStage,
    pub working: Option<&'a str>,
    pub result: Vec<u8>,
}

pub(crate) fn resolve<'a>(
    change: &'a GitChange,
    pair: &'a GitComparison,
    action: GitIndexAction,
    ranges: &[GitLineRange],
) -> Result<Partial<'a>, GitFailure> {
    let GitDetail::Tracked {
        head,
        index,
        movement: None,
        worktree_mode,
        ..
    } = &change.detail
    else {
        return Err(IndexUnsupported);
    };
    let stage = action == GitIndexAction::Stage;
    let code = if stage {
        change.unstaged
    } else {
        change.staged
    };
    if code != 'M'
        || !matches!(index.mode, 0o100644 | 0o100755)
        || head.mode != index.mode
        || *worktree_mode != index.mode
    {
        return Err(IndexUnsupported);
    }
    let text = |file: &'a Option<GitFileVersion>, oid: Option<&str>| {
        let file = file.as_ref().ok_or(IndexUnsupported)?;
        if file.path != change.path || file.mode != Some(index.mode) || file.oid.as_deref() != oid {
            return Err(Stale);
        }
        match &file.content {
            GitContent::Text { text } => Ok(text.as_str()),
            GitContent::TooLarge { .. } => Err(IndexTooLarge),
            _ => Err(IndexUnsupported),
        }
    };
    let before = text(
        &pair.before,
        Some(if stage { &index.oid } else { &head.oid }),
    )?;
    let after = text(&pair.after, (!stage).then_some(index.oid.as_str()))?;
    let edits = pair.edits.as_deref().ok_or(IndexTooLarge)?;
    Ok(Partial {
        index,
        head,
        working: stage.then_some(after),
        result: assemble(before, after, edits, stage, ranges)?,
    })
}

fn assemble(
    before: &str,
    after: &str,
    edits: &[GitLineEdit],
    stage: bool,
    ranges: &[GitLineRange],
) -> Result<Vec<u8>, GitFailure> {
    if ranges.is_empty() {
        return Err(Stale);
    }
    if ranges.len() > MAX_LINES {
        return Err(IndexTooLarge);
    }
    let old: Vec<_> = before.split_inclusive('\n').collect();
    let new: Vec<_> = after.split_inclusive('\n').collect();
    let mut minus = vec![false; old.len()];
    let mut plus = vec![false; new.len()];
    for range in ranges {
        let edit = edits.get(range.edit as usize).ok_or(Stale)?;
        let (offset, count, marked) = match range.side {
            GitLineSide::Before => (edit.before, edit.removed, &mut minus),
            GitLineSide::After => (edit.after, edit.added, &mut plus),
        };
        if range.start >= range.end || range.end > count {
            return Err(Stale);
        }
        // Edits are internal, bounded by MAX_LINES. Reject overlap on the
        // first repeated line, so even malformed ranges cost one pass.
        for line in &mut marked[(offset + range.start) as usize..(offset + range.end) as usize] {
            if *line {
                return Err(Stale);
            }
            *line = true;
        }
    }

    let mut result = Vec::new();
    let mut append = |line: &str| {
        // A selected final line without LF must remain final.
        if !result.is_empty() && result.last() != Some(&b'\n') {
            return Err(IndexUnsupported);
        }
        result.extend_from_slice(line.as_bytes());
        Ok(())
    };
    let mut cursor = 0;
    for edit in edits {
        for line in &old[cursor..edit.before as usize] {
            append(line)?;
        }
        cursor = (edit.before + edit.removed) as usize;
        for i in edit.before as usize..cursor {
            if minus[i] != stage {
                append(old[i])?;
            }
        }
        for i in edit.after as usize..(edit.after + edit.added) as usize {
            if plus[i] == stage {
                append(new[i])?;
            }
        }
    }
    for line in &old[cursor..] {
        append(line)?;
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use GitLineSide::*;

    #[test]
    fn partial_replacements_do_not_pair_lines_or_forge_a_line_ending() {
        let edits = [GitLineEdit {
            before: 0,
            after: 0,
            removed: 2,
            added: 2,
        }];
        let range = |side, start, end| GitLineRange {
            edit: 0,
            side,
            start,
            end,
        };
        let build =
            |stage, ranges: &[GitLineRange]| assemble("A\r\nB", "X\r\nY", &edits, stage, ranges);
        let lines = [range(Before, 1, 2), range(After, 0, 1)];
        assert_eq!(build(true, &lines).unwrap(), b"A\r\nX\r\n");
        assert_eq!(build(false, &lines), Err(IndexUnsupported)); // B followed by Y
        assert_eq!(build(true, &[range(After, 0, 1)]), Err(IndexUnsupported));
        let lines = [range(Before, 0, 1), range(After, 1, 2)];
        assert_eq!(build(false, &lines).unwrap(), b"A\r\nX\r\n");
        for bad in [
            vec![],
            vec![range(Before, 0, 0)],
            vec![range(After, 1, u32::MAX)],
            vec![range(Before, 1, 2), range(Before, 0, 2)],
            vec![GitLineRange {
                edit: u32::MAX,
                ..lines[0]
            }],
        ] {
            assert_eq!(build(true, &bad), Err(Stale));
        }
    }
}
