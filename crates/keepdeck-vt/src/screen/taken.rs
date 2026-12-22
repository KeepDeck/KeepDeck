//! What the whole lines a taller screen took off the history counted there,
//! so that one going back unchanged counts the same: a line that arrived in
//! fewer rows than it is laid out in would push older ones out.

use std::collections::VecDeque;

use crate::lines::Weight;

/// The weights of ring lines by their numbers, which rise: at most one for
/// each. The rows of the line are not kept, so a change of it, or of the
/// numbers above it, is not seen here: the store counts a line by its weight
/// only when it is the same line still (`LineStore::push_again`), and one
/// kept for another line is harmless.
#[derive(Default)]
pub(super) struct Taken(VecDeque<(u64, Weight)>);

impl Taken {
    pub(super) fn clear(&mut self) {
        self.0.clear();
    }

    /// The lines from `from` on are numbered from `to` on now; those before
    /// it are no longer lines of the ring.
    pub(super) fn renumber(&mut self, from: u64, to: u64) {
        while self.0.front().is_some_and(|&(line, _)| line < from) {
            self.0.pop_front();
        }
        for (line, _) in &mut self.0 {
            *line = to + (*line - from);
        }
    }

    /// `lines` came to the ring above every line it has, oldest first.
    pub(super) fn put_above(&mut self, lines: Vec<(u64, Weight)>) {
        for line in lines.into_iter().rev() {
            self.0.push_front(line);
        }
    }

    /// The weight of line `line`, the ring's first: it keeps it.
    pub(super) fn first(&self, line: u64) -> Option<Weight> {
        let &(first, weight) = self.0.front()?;
        (first == line).then_some(weight)
    }

    /// Line `line`, the ring's first, leaves it: its weight, if it has one,
    /// which is not kept any more.
    pub(super) fn leave(&mut self, line: u64) -> Option<Weight> {
        while let Some(&(first, weight)) = self.0.front() {
            if first > line {
                break;
            }
            self.0.pop_front();
            if first == line {
                return Some(weight);
            }
        }
        None
    }

    /// The ring's lines end before `end`: the weights past it go.
    pub(super) fn cut(&mut self, end: u64) {
        while self.0.back().is_some_and(|&(line, _)| line >= end) {
            self.0.pop_back();
        }
    }
}

#[cfg(test)]
mod tests;
