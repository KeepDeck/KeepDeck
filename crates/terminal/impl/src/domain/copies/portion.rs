//! A copy's lines in portions, each read in one go, and the records on disk
//! they take.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::Arc;

use keepdeck_vt::{record, RecordedPart, Reserve, Snapshot, SnapshotPart};

use crate::domain::clipboard::Refused;

/// Consecutive parts of a copy's lines, read together: one alone, or all of
/// a record's with whatever lies between them. No other portion takes a
/// record of this one's, so each is kept in memory for one portion only. It
/// is shared, as a copy may read one twice.
/// A record's parts are within the numbers of its own lines, so a portion
/// takes no more lines than a block has.
pub struct Portion {
    parts: Vec<SnapshotPart>,
}

/// `lines` in portions, the oldest first.
pub fn portions(lines: Snapshot) -> VecDeque<Arc<Portion>> {
    let parts: Vec<_> = lines.collect();
    // Where each record's last part is.
    let last: HashMap<Reserve, usize> = parts
        .iter()
        .enumerate()
        .filter_map(|(at, part)| Some((recorded(part)?.reserve(), at)))
        .collect();
    let mut portions = VecDeque::new();
    let mut open = Vec::new();
    let mut end = 0;
    for (at, part) in parts.into_iter().enumerate() {
        let ends = recorded(&part).map_or(at, |part| last[&part.reserve()]);
        end = end.max(ends);
        open.push(part);
        if at == end {
            let parts = std::mem::take(&mut open);
            portions.push_back(Arc::new(Portion { parts }));
        }
    }
    portions
}

fn recorded(part: &SnapshotPart) -> Option<&RecordedPart> {
    match part {
        SnapshotPart::Recorded(part) => Some(part),
        SnapshotPart::Held(_) => None,
    }
}

impl Portion {
    /// Its parts, the oldest first.
    pub(super) fn parts(&self) -> &[SnapshotPart] {
        &self.parts
    }

    /// The bytes in memory while it is read, at most; a record that cannot be
    /// read refuses the copy.
    pub fn bytes(&self) -> Result<u64, Refused> {
        let held = self.parts.iter().map(|part| match part {
            SnapshotPart::Held(part) => part.visit_bytes(),
            SnapshotPart::Recorded(_) => 0,
        });
        let mut bytes = held.fold(0, u64::saturating_add);
        for descriptor in self.records().into_values() {
            let record =
                record::full_read_reservation(&descriptor).map_err(|_| Refused::Unreadable)?;
            bytes = bytes.saturating_add(record);
        }
        Ok(bytes)
    }

    /// The records it takes, each once.
    fn records(&self) -> BTreeMap<Reserve, record::Descriptor> {
        self.parts
            .iter()
            .filter_map(recorded)
            .map(|part| (part.reserve(), part.descriptor()))
            .collect()
    }
}

/// The records a copy has still to read. One the history lets go of meanwhile
/// stays on disk until the copy has read it for the last time, or is over.
#[derive(Debug, Default)]
pub struct Records {
    left: BTreeMap<Reserve, Left>,
    /// Those of the portion being read.
    reading: Vec<Reserve>,
}

/// What is left of a record.
#[derive(Debug, Default)]
struct Left {
    /// How many times it is still to be read.
    reads: usize,
    /// The history has let go of it.
    gone: bool,
}

impl Records {
    /// The records `portions` take, each read once for every portion that has
    /// it.
    pub fn of(portions: &VecDeque<Arc<Portion>>) -> Self {
        let mut left: BTreeMap<Reserve, Left> = BTreeMap::new();
        for record in portions.iter().flat_map(|portion| portion.records().into_keys()) {
            left.entry(record).or_default().reads += 1;
        }
        Self {
            left,
            reading: Vec::new(),
        }
    }

    /// The history lets go of `record`: whether its file is to stay for now.
    /// It is given back once it may go.
    pub fn keep(&mut self, record: Reserve) -> bool {
        let Some(left) = self.left.get_mut(&record) else {
            return false;
        };
        left.gone = true;
        true
    }

    /// Whether a file stays that the history let go of.
    pub fn keeps(&self) -> bool {
        self.left.values().any(|left| left.gone)
    }

    /// `portion` is being read.
    pub fn sent(&mut self, portion: &Portion) {
        self.reading = portion.records().into_keys().collect();
    }

    /// The portion sent is read: its records no portion after it takes, which
    /// the history let go of.
    pub fn read(&mut self) -> Vec<Reserve> {
        let mut read = std::mem::take(&mut self.reading);
        read.retain(|record| {
            let Some(left) = self.left.get_mut(record) else {
                return false;
            };
            left.reads -= 1;
            let (last, gone) = (left.reads == 0, left.gone);
            if last {
                self.left.remove(record);
            }
            last && gone
        });
        read
    }

    /// Nothing more is read: the records kept, which the history let go of.
    pub fn over(self) -> impl Iterator<Item = Reserve> {
        self.left
            .into_iter()
            .filter_map(|(record, left)| left.gone.then_some(record))
    }
}
