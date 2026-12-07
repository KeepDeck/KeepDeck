//! The match of a program's reprint to the lines ED3 or RIS set aside, by
//! their hashes, when the frame closes: the lines the program printed again
//! keep their numbers, a line that changed takes the number of the one it
//! replaces, reprinted lines older than the stored history are skipped, and
//! what did not come back is dropped.

use std::collections::BTreeMap;

/// What becomes of an incoming line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fate {
    /// It is pending line `p`: that line stays.
    Same(usize),
    /// It takes pending line `p`'s number, with its own content.
    Changed(usize),
    /// It is older than the stored history: it goes.
    Skipped,
    /// It is a line of its own, numbered after the pending ones.
    New,
}

/// One `Fate` per incoming line, for `pending`'s and `incoming`'s line
/// hashes in order. A pending line no fate names is dropped. `cut` says the
/// pending history was full and had lost older lines; `screen_rows` is the
/// screen's height.
///
/// 1. Anchors: a hash found once among the pending lines and once among the
///    incoming ones pairs the two; of those pairs, the longest chain that
///    goes forward on both sides is kept.
/// 2. With no anchor every incoming line is new.
/// 3. Between two anchors the incoming lines take the pending numbers there
///    in order — equal ones are the same, others changed — and pending lines
///    left over are dropped. More incoming lines than numbers (lines were
///    inserted) end the matching: the rest of that gap and every later
///    incoming line are new, every later pending line dropped. After the
///    last anchor the lines pair in order and the incoming left over are
///    new.
/// 4. Before the first anchor (decided last) the lines pair counting back
///    from it. Incoming lines left with no number are older than the stored
///    history and skipped — when the pending history was cut and no more
///    than a screen of pending lines follow the last match. Otherwise
///    nothing is matched, as in 2, and no line is lost.
pub(crate) fn reconcile(
    pending: &[u64],
    incoming: &[u64],
    cut: bool,
    screen_rows: usize,
) -> Vec<Fate> {
    let anchors = anchors(pending, incoming);
    let all_new = vec![Fate::New; incoming.len()];
    let Some(first) = anchors.first() else {
        return all_new;
    };
    let (first_p, first_i) = (first.pending, first.incoming);
    let pair = |p: usize, i: usize| {
        if pending[p] == incoming[i] {
            Fate::Same(p)
        } else {
            Fate::Changed(p)
        }
    };
    let mut fates = all_new.clone();
    let mut last_match = first_p;
    for (k, anchor) in anchors.iter().enumerate() {
        let (p, i) = (anchor.pending, anchor.incoming);
        fates[i] = Fate::Same(p);
        last_match = p;
        let next = anchors.get(k + 1);
        let (next_p, next_i) = next.map_or((pending.len(), incoming.len()), |next| {
            (next.pending, next.incoming)
        });
        let (numbers, lines) = (next_p - p - 1, next_i - i - 1);
        for j in 1..=lines.min(numbers) {
            fates[i + j] = pair(p + j, i + j);
            last_match = p + j;
        }
        if lines > numbers && next.is_some() {
            break;
        }
    }
    for j in 1..=first_i.min(first_p) {
        fates[first_i - j] = pair(first_p - j, first_i - j);
    }
    if first_i > first_p {
        let follow = pending.len() - 1 - last_match;
        if !cut || follow > screen_rows {
            return all_new;
        }
        for fate in &mut fates[..first_i - first_p] {
            *fate = Fate::Skipped;
        }
    }
    fates
}

/// A pending line and an incoming one with the same hash, found once on
/// each side.
#[derive(Clone, Copy)]
struct Anchor {
    pending: usize,
    incoming: usize,
}

/// Where a hash was seen: how many times and last at which index, among
/// the pending lines and among the incoming ones.
#[derive(Default)]
struct Seen {
    pending: usize,
    pending_at: usize,
    incoming: usize,
    incoming_at: usize,
}

/// The anchors, rising on both sides: the longest such chain of the hashes
/// found once on each side (patience sorting).
fn anchors(pending: &[u64], incoming: &[u64]) -> Vec<Anchor> {
    let mut seen: BTreeMap<u64, Seen> = BTreeMap::new();
    for (p, &hash) in pending.iter().enumerate() {
        let entry = seen.entry(hash).or_default();
        entry.pending += 1;
        entry.pending_at = p;
    }
    for (i, &hash) in incoming.iter().enumerate() {
        if let Some(entry) = seen.get_mut(&hash) {
            entry.incoming += 1;
            entry.incoming_at = i;
        }
    }
    let pairs: Vec<Anchor> = incoming
        .iter()
        .enumerate()
        .filter_map(|(i, hash)| {
            seen.get(hash)
                .filter(|seen| seen.pending == 1 && seen.incoming == 1 && seen.incoming_at == i)
                .map(|seen| Anchor {
                    pending: seen.pending_at,
                    incoming: i,
                })
        })
        .collect();
    // `tails[k]`: the pair ending the best chain of length k + 1 found so
    // far, the one with the lowest pending index.
    let mut tails: Vec<usize> = Vec::new();
    let mut before: Vec<Option<usize>> = vec![None; pairs.len()];
    for (at, pair) in pairs.iter().enumerate() {
        let p = pair.pending;
        let k = tails.partition_point(|&tail| pairs[tail].pending < p);
        before[at] = k.checked_sub(1).map(|k| tails[k]);
        if k == tails.len() {
            tails.push(at);
        } else {
            tails[k] = at;
        }
    }
    let mut chain = Vec::with_capacity(tails.len());
    let mut at = tails.last().copied();
    while let Some(index) = at {
        chain.push(pairs[index]);
        at = before[index];
    }
    chain.reverse();
    chain
}

#[cfg(test)]
mod tests {
    use super::{reconcile, Fate};
    use Fate::{Changed, New, Same, Skipped};

    #[test]
    fn the_same_reprint_keeps_every_line() {
        assert_eq!(
            reconcile(&[1, 2, 3], &[1, 2, 3], false, 2),
            [Same(0), Same(1), Same(2)]
        );
    }

    #[test]
    fn a_changed_line_takes_its_number_and_matching_goes_on() {
        assert_eq!(
            reconcile(&[1, 2, 3, 4], &[1, 9, 3, 4], false, 2),
            [Same(0), Changed(1), Same(2), Same(3)]
        );
        // Repeated lines are no anchors but pair in their gap.
        assert_eq!(
            reconcile(&[1, 7, 7, 3], &[1, 7, 8, 3], false, 2),
            [Same(0), Same(1), Changed(2), Same(3)]
        );
    }

    #[test]
    fn lines_after_the_last_anchor_pair_then_are_new() {
        assert_eq!(
            reconcile(&[1, 2, 3], &[1, 2, 5, 6], false, 2),
            [Same(0), Same(1), Changed(2), New]
        );
    }

    #[test]
    fn a_collapsed_card_drops_the_pending_lines_left_over() {
        assert_eq!(
            reconcile(&[1, 5, 6, 3], &[1, 7, 3], false, 2),
            [Same(0), Changed(1), Same(3)]
        );
    }

    #[test]
    fn inserted_lines_end_the_matching() {
        assert_eq!(
            reconcile(&[1, 2, 3, 4], &[1, 8, 9, 2, 3, 4], false, 2),
            [Same(0), New, New, New, New, New]
        );
        assert_eq!(
            reconcile(&[1, 5, 3, 4], &[1, 8, 9, 3, 4], false, 2),
            [Same(0), Changed(1), New, New, New]
        );
    }

    #[test]
    fn no_anchor_makes_every_line_new() {
        assert_eq!(reconcile(&[1, 2], &[3, 4], true, 2), [New, New]);
        assert_eq!(reconcile(&[1, 1], &[1, 1], true, 2), [New, New]);
    }

    #[test]
    fn lines_before_the_first_anchor_count_back() {
        assert_eq!(
            reconcile(&[1, 2, 3], &[9, 3], false, 2),
            [Changed(1), Same(2)]
        );
    }

    #[test]
    fn older_lines_are_skipped_only_from_a_cut_history_reprinted_to_its_end() {
        let pending = [1, 2, 3, 4];
        let incoming = [0, 1, 2, 3];
        assert_eq!(
            reconcile(&pending, &incoming, true, 1),
            [Skipped, Same(0), Same(1), Same(2)],
            "one pending line went back onto the screen"
        );
        assert_eq!(
            reconcile(&pending, &incoming, false, 1),
            [New; 4],
            "a history that was not full had no older line"
        );
        assert_eq!(
            reconcile(&pending, &[0, 1, 2], true, 1),
            [New; 3],
            "two pending lines follow the last match: more than a screen"
        );
    }
}
