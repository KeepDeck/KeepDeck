//! What each terminal's history last counted in memory, left where a bench's
//! allocator can read it, in a bench build only. A feeder tells it as its
//! window gathers its facts, from what it gathered; the allocator only loads
//! it: no lock is taken, nothing waited for, allocated or walked on either
//! side. Facts being told as they are read are told apart from whole ones,
//! never given half old, half new.

use std::sync::atomic::{fence, AtomicBool, AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::Instant;

use keepdeck_vt::{WindowBody, WindowBodyState};

use super::bench_clock::nanos;

/// How many terminals open at once tell their facts: any more tell none.
pub const TERMINALS: usize = 16;

/// What one terminal's history held, all of it counted at one moment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeapFacts {
    pub session: u64,
    /// When, in ns on the clock of [`now_ns`].
    pub at_ns: u64,
    /// The bytes of the bodies in memory outside the protected window, those
    /// of the next two included.
    pub beyond_window: u64,
    pub in_flight: u64,
    pub retained: u64,
    /// The bytes of the bodies in memory the protected window keeps.
    pub protected: u64,
    /// The closed blocks not written to the disk yet, packed or not, and the
    /// lines they hold.
    pub unwritten_blocks: u64,
    pub unwritten_lines: u64,
    /// Every line held, the written and the open block's included.
    pub held_lines: u64,
}

const WORDS: usize = 10;

impl HeapFacts {
    /// The facts as a slot keeps them, the first word telling whether any
    /// are told.
    fn words(facts: Option<Self>) -> [u64; WORDS] {
        facts.map_or([0; WORDS], |facts| {
            [
                1,
                facts.session,
                facts.at_ns,
                facts.beyond_window,
                facts.in_flight,
                facts.retained,
                facts.protected,
                facts.unwritten_blocks,
                facts.unwritten_lines,
                facts.held_lines,
            ]
        })
    }

    fn of(words: [u64; WORDS]) -> Option<Self> {
        let [
            told,
            session,
            at_ns,
            beyond_window,
            in_flight,
            retained,
            protected,
            unwritten_blocks,
            unwritten_lines,
            held_lines,
        ] = words;
        (told != 0).then_some(Self {
            session,
            at_ns,
            beyond_window,
            in_flight,
            retained,
            protected,
            unwritten_blocks,
            unwritten_lines,
            held_lines,
        })
    }
}

/// What reading a slot came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reading {
    /// No terminal has it, or its terminal told nothing yet.
    Nothing,
    /// Its terminal was telling new facts meanwhile.
    Changing,
    Told(HeapFacts),
}

struct Slot {
    taken: AtomicBool,
    /// Odd while the words change, and another number after each change.
    turn: AtomicU64,
    words: [AtomicU64; WORDS],
}

impl Slot {
    const fn new() -> Self {
        Self {
            taken: AtomicBool::new(false),
            turn: AtomicU64::new(0),
            words: [const { AtomicU64::new(0) }; WORDS],
        }
    }

    /// Called by the one that took the slot alone.
    fn tell(&self, facts: Option<HeapFacts>) {
        let turn = self.turn.load(Ordering::Relaxed);
        self.turn.store(turn.wrapping_add(1), Ordering::Relaxed);
        fence(Ordering::Release);
        for (word, told) in self.words.iter().zip(HeapFacts::words(facts)) {
            word.store(told, Ordering::Relaxed);
        }
        self.turn.store(turn.wrapping_add(2), Ordering::Release);
    }

    fn read(&self) -> Reading {
        let turn = self.turn.load(Ordering::Acquire);
        let mut words = [0; WORDS];
        for (word, told) in words.iter_mut().zip(&self.words) {
            *word = told.load(Ordering::Relaxed);
        }
        fence(Ordering::Acquire);
        if turn & 1 == 1 || self.turn.load(Ordering::Relaxed) != turn {
            return Reading::Changing;
        }
        HeapFacts::of(words).map_or(Reading::Nothing, Reading::Told)
    }
}

static SLOTS: [Slot; TERMINALS] = [const { Slot::new() }; TERMINALS];
/// Where the times are counted from, set before any facts are told.
static ORIGIN: OnceLock<Instant> = OnceLock::new();

/// What the terminal of slot `at` last told. Safe to call in an allocator:
/// it only loads.
pub fn read(at: usize) -> Reading {
    SLOTS.get(at).map_or(Reading::Nothing, Slot::read)
}

/// Now, in ns on the clock the facts are timed by, the one of the lines a
/// bench build traces; 0 before any terminal opened. Safe to call in an
/// allocator, as `read` is.
pub fn now_ns() -> u64 {
    ORIGIN
        .get()
        .map_or(0, |&origin| nanos(origin, Instant::now()))
}

/// The blocks not written yet, counted as the window's bodies pass by.
#[derive(Clone, Copy, Default)]
pub(crate) struct Unwritten {
    pub(crate) blocks: u64,
    pub(crate) lines: u64,
}

impl Unwritten {
    pub(crate) fn count(&mut self, body: &WindowBody) {
        if body.state == WindowBodyState::Written {
            return;
        }
        self.blocks += 1;
        for lines in &body.refs {
            self.lines += lines.last.0.saturating_sub(lines.first.0) + 1;
        }
    }
}

/// One terminal's slot, its own until dropped: nothing is told of the
/// terminal from then on.
pub(crate) struct Teller(Option<&'static Slot>);

impl Teller {
    /// A free slot taken, if there is one; the times count from `origin`,
    /// the same for every terminal.
    pub(crate) fn new(origin: Instant) -> Self {
        let _ = ORIGIN.set(origin);
        Self(
            SLOTS
                .iter()
                .find(|slot| !slot.taken.swap(true, Ordering::Acquire)),
        )
    }

    pub(crate) fn tell(&self, facts: HeapFacts) {
        if let Some(slot) = self.0 {
            slot.tell(Some(facts));
        }
    }
}

impl Drop for Teller {
    fn drop(&mut self) {
        if let Some(slot) = self.0 {
            slot.tell(None);
            slot.taken.store(false, Ordering::Release);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Facts whose every number is `n`: a mix of two is seen at once.
    fn facts(n: u64) -> HeapFacts {
        HeapFacts {
            session: n,
            at_ns: n,
            beyond_window: n,
            in_flight: n,
            retained: n,
            protected: n,
            unwritten_blocks: n,
            unwritten_lines: n,
            held_lines: n,
        }
    }

    #[test]
    fn heap_facts_read_back_whole_until_their_terminal_goes() {
        let slot = Slot::new();
        assert_eq!(slot.read(), Reading::Nothing);
        let told = HeapFacts {
            session: 1,
            at_ns: 2,
            beyond_window: 3,
            in_flight: 4,
            retained: 5,
            protected: 6,
            unwritten_blocks: 7,
            unwritten_lines: 8,
            held_lines: 9,
        };
        slot.tell(Some(told));
        assert_eq!(slot.read(), Reading::Told(told));
        slot.tell(None);
        assert_eq!(slot.read(), Reading::Nothing);
    }

    #[test]
    fn heap_facts_read_as_they_change_are_never_a_mix() {
        let slot = Slot::new();
        slot.tell(Some(facts(0)));
        std::thread::scope(|scope| {
            let telling = scope.spawn(|| {
                for n in 1..=20_000 {
                    slot.tell(Some(facts(n)));
                }
            });
            let mut newest = 0;
            while !telling.is_finished() {
                match slot.read() {
                    Reading::Told(told) => {
                        assert_eq!(told, facts(told.session));
                        assert!(told.session >= newest, "older facts after newer");
                        newest = told.session;
                    }
                    Reading::Changing => {}
                    Reading::Nothing => panic!("the facts are told"),
                }
            }
        });
        assert_eq!(slot.read(), Reading::Told(facts(20_000)));
    }
}
