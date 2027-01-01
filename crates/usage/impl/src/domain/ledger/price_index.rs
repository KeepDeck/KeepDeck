//! First use by booked model, and the dates at which unlisted models began.

use std::cmp::Ordering;

use rpds::RedBlackTreeMapSync;

use crate::domain::bucket::{Bucket, Slot};
use crate::domain::pricing::Journal;

#[derive(Clone, Copy, Debug)]
struct Date {
    at: f64,
}

impl Ord for Date {
    fn cmp(&self, other: &Self) -> Ordering {
        // The original maximum ignored NaN when a numeric date was present.
        self.at
            .partial_cmp(&other.at)
            .unwrap_or_else(|| other.at.is_nan().cmp(&self.at.is_nan()))
    }
}

impl PartialOrd for Date {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Date {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Date {}

#[derive(Clone, Copy, Debug, PartialEq)]
struct FirstUse {
    date: Date,
    unlisted: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct PriceIndex {
    first_used: RedBlackTreeMapSync<String, FirstUse>,
    unlisted_dates: RedBlackTreeMapSync<Date, usize>,
}

impl PriceIndex {
    /// Booked buckets keep their first use or move it earlier. A new load
    /// records all its buckets in an empty index.
    pub(crate) fn record(&mut self, slot: &Slot, bucket: &Bucket, journal: &Journal) {
        let model = slot.model.as_str();
        let previous = self.first_used.get(model).copied();
        let at = previous.map_or(bucket.first_at, |first| first.date.at.min(bucket.first_at));
        let date = Date { at };
        if previous.is_some_and(|first| first.date == date) {
            return;
        }

        if let Some(first) = previous.filter(|first| first.unlisted) {
            self.remove_unlisted(first.date);
        }
        let unlisted = journal.resolve(model, at).is_none();
        if unlisted {
            self.add_unlisted(date);
        }
        self.first_used
            .insert_mut(slot.model.clone(), FirstUse { date, unlisted });
    }

    /// A new price journal may resolve a model differently at its first use.
    pub(crate) fn reprice(&mut self, journal: &Journal) {
        let first_used = self.first_used.clone();
        for (model, first) in first_used.iter() {
            let unlisted = journal.resolve(model, first.date.at).is_none();
            if unlisted == first.unlisted {
                continue;
            }
            if unlisted {
                self.add_unlisted(first.date);
            } else {
                self.remove_unlisted(first.date);
            }
            self.first_used
                .insert_mut(model.clone(), FirstUse { unlisted, ..*first });
        }
    }

    pub(crate) fn newest_unlisted(&self) -> Option<f64> {
        self.unlisted_dates.last().map(|(date, _)| date.at)
    }

    fn add_unlisted(&mut self, date: Date) {
        let count = self.unlisted_dates.get(&date).copied().unwrap_or_default();
        self.unlisted_dates.insert_mut(date, count + 1);
    }

    fn remove_unlisted(&mut self, date: Date) {
        let count = *self
            .unlisted_dates
            .get(&date)
            .expect("an unlisted model contributes its date");
        if count == 1 {
            self.unlisted_dates.remove_mut(&date);
        } else {
            self.unlisted_dates.insert_mut(date, count - 1);
        }
    }
}
