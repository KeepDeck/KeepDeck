//! The steps a person asked of a view's search while it could take none. They
//! are kept as what they come to, so however many are asked the queue stays
//! of one size, and it leaves the search where each of them in turn would.

use keepdeck_vt::Toward;

/// Steps in order. The first stands for itself: with no hit current it chooses
/// the newest, whichever way it goes. Past it there is a current hit, and two
/// steps that go opposite ways come to none.
#[derive(Clone, Debug, Default, PartialEq)]
struct Run {
    first: Option<Toward>,
    /// The hits to go on by after it: newer ones above zero, older below.
    rest: i64,
}

impl Run {
    fn is_empty(&self) -> bool {
        self.first.is_none() && self.rest == 0
    }

    fn push(&mut self, toward: Toward) {
        if self.is_empty() {
            self.first = Some(toward);
        } else {
            self.rest = self.rest.saturating_add(by(toward));
        }
    }

    fn next(&mut self) -> Option<Toward> {
        if let Some(first) = self.first.take() {
            return Some(first);
        }
        let toward = match self.rest {
            0 => return None,
            1.. => Toward::Newer,
            _ => Toward::Older,
        };
        self.rest -= by(toward);
        Some(toward)
    }

    /// `later` goes after it.
    fn join(&mut self, later: Run) {
        if self.is_empty() {
            *self = later;
            return;
        }
        self.rest = self
            .rest
            .saturating_add(later.first.map_or(0, by))
            .saturating_add(later.rest);
    }
}

fn by(toward: Toward) -> i64 {
    match toward {
        Toward::Older => -1,
        Toward::Newer => 1,
    }
}

/// The steps that wait: first those that show nothing, as the person typed or
/// moved the view since, then those that show the hit they come to. A shown
/// run keeps its first step whatever the others come to, so its hit is always
/// shown.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Steps {
    quiet: Run,
    shown: Run,
}

impl Steps {
    pub(super) fn is_empty(&self) -> bool {
        self.quiet.is_empty() && self.shown.is_empty()
    }

    pub(super) fn push(&mut self, toward: Toward) {
        self.shown.push(toward);
    }

    /// One of them shows the hit it comes to.
    pub(super) fn shows(&self) -> bool {
        !self.shown.is_empty()
    }

    /// The next step, and whether it shows its hit.
    pub(super) fn next(&mut self) -> Option<(Toward, bool)> {
        if let Some(toward) = self.quiet.next() {
            return Some((toward, false));
        }
        self.shown.next().map(|toward| (toward, true))
    }

    /// None of those asked so far shows its hit.
    pub(super) fn quiet(&mut self) {
        self.quiet.join(std::mem::take(&mut self.shown));
    }
}
