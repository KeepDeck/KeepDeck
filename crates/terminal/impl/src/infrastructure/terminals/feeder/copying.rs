//! The feeder's side of a copy: what it reads is taken off the screen in one
//! step and sent to the packer's thread a portion at a time, each with the
//! text so far, so the terminal goes on meanwhile. The files of the records
//! it has still to read stay when the history lets go of them. When, and
//! which copy is still wanted, is the copies' ([`crate::domain::copies`]).

use std::collections::VecDeque;
use std::sync::Arc;

use keepdeck_fsm::Next;
use keepdeck_vt::Reserve;

use super::{Answer, Copying, Feeder, Flow, Inbound, Step};
use crate::domain::clipboard::{Clip, Copied, Refused, Turn};
use crate::domain::copies::gathering::{self, Gathering, Taken};
use crate::domain::copies::portion::{Portion, Records};
use crate::domain::copies::{self, Effect, Event};
use crate::domain::packing::{Kind, Priority};
use crate::domain::terminal;
use crate::domain::views;
use crate::infrastructure::packer::CopyOutcome;

/// A copy not over yet.
pub(super) struct Pending {
    reads: Copying,
    answer: Answer,
    /// Its lines not sent to be read yet: none until it is taken.
    portions: VecDeque<Arc<Portion>>,
    /// The records of those and of the portion out.
    records: Records,
    /// Its text so far, while no portion is out with it.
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
            portions: VecDeque::new(),
            records: Records::default(),
            gathering: None,
            made: Ok(None),
        };
        self.copying.insert(turn, copy);
        let reading = match reads {
            Copying::Buffer => None,
            Copying::Selection(view) => Some(view).filter(|&view| self.views.taking(view)),
        };
        self.steps(Step::Copies(Event::Asked { turn, reading }))
    }

    /// `event` told to the copies' machine, and what it asks carried out.
    pub(super) fn step_copies(&mut self, event: Event, queue: &mut VecDeque<Step>) {
        let Next { state, effects } = copies::update(&self.copies, event);
        if let Some(state) = state {
            self.copies = state;
        }
        for effect in effects {
            match effect {
                Effect::Show => queue.push_back(Step::Terminal(terminal::Event::Copy)),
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
            Some(Taken {
                gathering,
                portions,
            }) => {
                copy.gathering = Some(gathering);
                copy.records = Records::of(&portions);
                copy.portions = portions;
                Event::More(turn)
            }
            None => Event::Over(turn),
        }
    }

    /// The next portion of `turn`'s copy sent to be read with its text so far,
    /// once the budget has room for it; what it came to when none was sent.
    fn send_part(&mut self, turn: Turn) -> Option<Event> {
        let copy = self.copying.get_mut(&turn)?;
        let bytes = match copy.portions.front().map(|portion| portion.bytes()) {
            Some(Ok(bytes)) => bytes,
            Some(Err(refused)) => {
                copy.made = Err(refused);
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
        let (Some(portion), Some(gathering)) =
            (copy.portions.pop_front(), copy.gathering.take())
        else {
            unreachable!("the portion looked at, and the text no other one is out with");
        };
        copy.records.sent(&portion);
        let inbox = self.inbox.clone();
        let sent = self
            .packer
            .read_copy(portion, gathering, reservation, move |outcome| {
                let _ = inbox.send(Inbound::CopyRead(turn, outcome));
            });
        if sent {
            return None;
        }
        copy.made = Err(Refused::Unreadable);
        Some(Event::Over(turn))
    }

    /// A portion of `turn`'s copy was read, and let go of: the history may
    /// write or release its bodies now, whether the copy is still wanted or
    /// not, and the files kept for it go.
    pub(super) fn copy_read(&mut self, turn: Turn, outcome: CopyOutcome) -> Flow {
        self.window_delay_changed();
        let Some(copy) = self.copying.get_mut(&turn) else {
            return Flow::On;
        };
        let read = copy.records.read();
        let came = match outcome {
            CopyOutcome::Added(gathering) => {
                copy.gathering = Some(gathering);
                Event::More(turn)
            }
            CopyOutcome::Last(gathering) => {
                copy.made = gathering.done();
                Event::Over(turn)
            }
            CopyOutcome::Refused(refused) => {
                copy.made = Err(refused);
                Event::Over(turn)
            }
        };
        self.records_gone(read);
        self.steps(Step::Copies(came))
    }

    /// Whether a copy has still to read `record`, which the history let go of:
    /// its file stays until then.
    pub(super) fn copy_keeps(&mut self, record: Reserve) -> bool {
        self.copying
            .values_mut()
            .any(|copy| copy.records.keep(record))
    }

    /// Every copy that has still to read `record`, which a cleanup took out
    /// of the history, is given up: its file is kept until each is over, and
    /// none of them puts a text on the clipboard. What tells their machine.
    pub(super) fn give_up_copies_reading(&mut self, record: Reserve) -> Vec<Event> {
        self.copying
            .iter_mut()
            .filter_map(|(&turn, copy)| {
                if !copy.records.keep(record) {
                    return None;
                }
                copy.made = Err(Refused::Unreadable);
                Some(Event::Over(turn))
            })
            .collect()
    }

    /// The copy that keeps files the history let go of cannot be read to its
    /// end: their room is needed. What tells its machine so.
    pub(super) fn give_up_copy(&mut self) -> Option<Event> {
        let (&turn, copy) = self
            .copying
            .iter_mut()
            .find(|(_, copy)| copy.records.keeps())?;
        copy.made = Err(Refused::Unreadable);
        Some(Event::Over(turn))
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
            portions,
            records,
            made,
            ..
        } = copy;
        drop(portions);
        self.records_gone(records.over());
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
