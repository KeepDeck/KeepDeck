use std::cmp::Ordering;

use keepdeck_fsm::{Owed, Work};

const LINEAR_LIMIT: usize = 16;

pub(super) fn keep_owed_by_timer_key<F: PartialEq, E: PartialEq, L, K: Ord>(
    running: &mut Vec<(Work<F, E>, L)>,
    owed: Owed<F, E>,
    event_key: fn(&E) -> Option<K>,
    mut stop: impl FnMut(&L),
    mut start: impl FnMut(&Work<F, E>) -> L,
) {
    let owed: Vec<_> = owed.into_iter().collect();
    let prefix = running.iter().zip(&owed).take_while(|((work, _), wanted)| work == *wanted).count();
    let suffix = running[prefix..]
        .iter()
        .rev()
        .zip(owed[prefix..].iter().rev())
        .take_while(|((work, _), wanted)| work == *wanted)
        .count();
    // Owed lists each work once, and running only grows from those lists.
    // Equal edges are already settled, so only the two middles may differ.
    let running_end = running.len() - suffix;
    let owed_end = owed.len() - suffix;
    let before = &running[prefix..running_end];
    let after = &owed[prefix..owed_end];
    if before.is_empty() || after.is_empty() {
        for (_, live) in running.drain(prefix..running_end) {
            stop(&live);
        }
        for work in owed.into_iter().take(owed_end).skip(prefix) {
            let live = start(&work);
            running.push((work, live));
        }
        return;
    }

    let (mut short_before, mut short_after) = ([false; LINEAR_LIMIT], [false; LINEAR_LIMIT]);
    let (mut long_before, mut long_after);
    let (kept_before, kept_after) = if before.len().max(after.len()) <= LINEAR_LIMIT {
        let kept_before = &mut short_before[..before.len()];
        let kept_after = &mut short_after[..after.len()];
        for (old, (work, _)) in before.iter().enumerate() {
            for (new, wanted) in after.iter().enumerate() {
                if work == wanted {
                    kept_before[old] = true;
                    kept_after[new] = true;
                    break;
                }
            }
        }
        (kept_before, kept_after)
    } else {
        long_before = vec![false; before.len()];
        long_after = vec![false; after.len()];
        match_by_timer_key(before, after, event_key, &mut long_before, &mut long_after);
        (long_before.as_mut_slice(), long_after.as_mut_slice())
    };

    let mut index = 0;
    running.retain(|(_, live)| {
        let keep = index < prefix || index >= running_end || kept_before[index - prefix];
        index += 1;
        if !keep {
            stop(live);
        }
        keep
    });
    for (work, kept) in owed.into_iter().skip(prefix).zip(kept_after) {
        if !*kept {
            let live = start(&work);
            running.push((work, live));
        }
    }
}

fn match_by_timer_key<F: PartialEq, E: PartialEq, L, K: Ord>(
    before: &[(Work<F, E>, L)],
    after: &[Work<F, E>],
    event_key: fn(&E) -> Option<K>,
    kept_before: &mut [bool],
    kept_after: &mut [bool],
) {
    let mut old_index: Vec<_> = before.iter().enumerate().map(|(index, (work, _))| (work.timer_key(event_key), index)).collect();
    let mut new_index: Vec<_> = after.iter().enumerate().map(|(index, work)| (work.timer_key(event_key), index)).collect();
    old_index.sort_unstable();
    new_index.sort_unstable();

    let mut old_groups = old_index.chunk_by(|(left, _), (right, _)| left == right).peekable();
    let mut new_groups = new_index.chunk_by(|(left, _), (right, _)| left == right).peekable();
    while let (Some(old), Some(new)) = (old_groups.peek(), new_groups.peek()) {
        match old[0].0.cmp(&new[0].0) {
            Ordering::Less => {
                old_groups.next();
            }
            Ordering::Greater => {
                new_groups.next();
            }
            Ordering::Equal => {
                // Effects and timers without a key share the None group.
                for &(_, old_index) in *old {
                    for &(_, new_index) in *new {
                        if before[old_index].0 == after[new_index] {
                            kept_before[old_index] = true;
                            kept_after[new_index] = true;
                            break;
                        }
                    }
                }
                old_groups.next();
                new_groups.next();
            }
        }
    }
}
