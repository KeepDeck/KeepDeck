//! The feeder's side of a copy: what it reads is taken off the screen in one
//! step and sent to the packer's thread a part at a time, each with the text
//! so far, so the terminal goes on meanwhile. When, and which copy is still
//! wanted, is the copies' ([`crate::domain::copies`]).

use std::collections::VecDeque;
use std::iter::Peekable;

use keepdeck_fsm::Next;
use keepdeck_vt::{Snapshot, SnapshotPart};

use super::{Answer, Copying, Feeder, Flow, Inbound, Step};
use crate::domain::clipboard::{Clip, Copied, Refused, Turn};
use crate::domain::copies::gathering::{self, Gathering, Taken};
use crate::domain::copies::{self, Effect, Event};
use crate::domain::packing::{Kind, Priority};
use crate::domain::terminal;
use crate::domain::views;
use crate::infrastructure::packer::CopyOutcome;

/// A copy not over yet.
pub(super) struct Pending {
    reads: Copying,
    answer: Answer,
    /// The parts of its lines not read yet, once it is taken.
    parts: Option<Peekable<Snapshot>>,
    /// Its text so far, while no part is out with it.
    gathering: Option<Gathering>,
    /// What it came to: nothing, until told otherwise.
    made: Result<Option<Clip>, Refused>,
}

impl Feeder {
    /// A copy of what `reads` says is asked for, and `answer` waits for it.
    pub(super) fn ask_copy(&mut self, reads: Copying, answer: Answer) -> Flow {
        let turn = self.clipboard.turn();
        let copy = Pending {
            reads,
            answer,
            parts: None,
            gathering: None,
            made: Ok(None),
        };
        self.copying.insert(turn, copy);
        self.run_steps(VecDeque::from([
            Step::Copies(Event::Asked(turn)),
            Step::Terminal(terminal::Event::Copy),
        ]))
    }

    /// `event` told to the copies' machine, and what it asks carried out.
    pub(super) fn step_copies(&mut self, event: Event, queue: &mut VecDeque<Step>) {
        let Next { state, effects } = copies::update(&self.copies, event);
        if let Some(state) = state {
            self.copies = state;
        }
        for effect in effects {
            match effect {
                Effect::Take(turn) => {
                    let came = self.take_copy(turn);
                    queue.push_back(Step::Copies(came));
                }
                Effect::Part(turn) => {
                    let came = self.send_part(turn);
                    queue.extend(came.map(Step::Copies));
                }
                Effect::End(turn) => self.end_copy(turn),
            }
        }
    }

    /// What `turn`'s copy reads taken as it stands: the view's selection, the
    /// width it is read at and the lines, all in this step.
    fn take_copy(&mut self, turn: Turn) -> Event {
        let (Some(copy), Some(screen)) = (self.copying.get_mut(&turn), &mut self.screen) else {
            return Event::Over(turn);
        };
        let taken = match copy.reads {
            Copying::Buffer => Some(gathering::buffer(screen)),
            Copying::Selection(view) => views::selection(&self.views, view)
                .map(|(selection, width)| gathering::selected(screen, &selection, width)),
        };
        match taken {
            Some(Taken::Lines(gathering, lines)) => {
                copy.gathering = Some(gathering);
                copy.parts = Some(lines.peekable());
                Event::More(turn)
            }
            Some(Taken::Text(made)) => {
                copy.made = made;
                Event::Over(turn)
            }
            None => Event::Over(turn),
        }
    }

    /// The next part of `turn`'s copy sent to be read with its text so far,
    /// once the budget has room for it; what it came to when none was sent.
    /// A part on disk is not read yet: it refuses the copy.
    fn send_part(&mut self, turn: Turn) -> Option<Event> {
        let copy = self.copying.get_mut(&turn)?;
        let parts = copy.parts.as_mut()?;
        let bytes = match parts.peek() {
            Some(SnapshotPart::Held(part)) => part.visit_bytes(),
            Some(SnapshotPart::Recorded(_)) => {
                copy.made = Err(Refused::Unreadable);
                return Some(Event::Over(turn));
            }
            None => {
                copy.made = copy.gathering.take().map_or(Ok(None), Gathering::done);
                return Some(Event::Over(turn));
            }
        };
        let room = self
            .packer
            .reserve(self.sender, Kind::Copy, bytes, Priority::Background);
        let Some(reservation) = room else {
            return Some(Event::Full(turn));
        };
        let (Some(SnapshotPart::Held(part)), Some(gathering)) =
            (parts.next(), copy.gathering.take())
        else {
            unreachable!("the part looked at, and the text no other part is out with");
        };
        let inbox = self.inbox.clone();
        let sent = self
            .packer
            .read_copy(part, gathering, reservation, move |outcome| {
                let _ = inbox.send(Inbound::CopyRead(turn, outcome));
            });
        if sent {
            return None;
        }
        copy.made = Err(Refused::Unreadable);
        Some(Event::Over(turn))
    }

    /// A part of `turn`'s copy was read, and let go of: the history may
    /// write or release its body now, whether the copy is still wanted or not.
    pub(super) fn copy_read(&mut self, turn: Turn, outcome: CopyOutcome) -> Flow {
        self.window_delay_changed();
        let Some(copy) = self.copying.get_mut(&turn) else {
            return Flow::On;
        };
        let came = match outcome {
            CopyOutcome::Added(gathering) => {
                copy.gathering = Some(gathering);
                Event::More(turn)
            }
            CopyOutcome::Last(gathering) => {
                copy.made = gathering.done();
                Event::Over(turn)
            }
            CopyOutcome::Panicked => {
                copy.made = Err(Refused::Unreadable);
                Event::Over(turn)
            }
        };
        self.steps(Step::Copies(came))
    }

    /// `turn`'s copy over: what it holds let go of, its text put on the
    /// clipboard if it has one and no later text is there, and who waits for
    /// it told.
    fn end_copy(&mut self, turn: Turn) {
        let Some(copy) = self.copying.remove(&turn) else {
            return;
        };
        let Pending {
            answer,
            parts,
            made,
            ..
        } = copy;
        drop(parts);
        if self.packer.is_waiting(self.sender, Kind::Copy) {
            self.packer.withdraw(self.sender, Kind::Copy);
        }
        self.window_delay_changed();
        answer(match made {
            Ok(Some(clip)) => {
                let copied = clip.copied();
                if self.clipboard.write(turn, clip.text) {
                    copied
                } else {
                    Copied::Nothing
                }
            }
            Ok(None) => Copied::Nothing,
            Err(refused) => refused.into(),
        });
    }
}
