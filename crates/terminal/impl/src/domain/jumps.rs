//! One terminal's queue of thumb jumps that wait for the exact height.
//!
//! A thumb dragged between the ends of its track needs every row of the
//! history counted at its view's width. The count goes in portions, one
//! pass at a time for the terminal; the other views wait their turn, the
//! first come first, each once. Only who waits and at what width is kept
//! here: the share a thumb stands at and its view's attempt stay with the
//! views, the count itself with whoever counts, under the [`PassId`].
//!
//! - **One wish, one pass.** While a view goes on wanting at the same width
//!   and the screen keeps its revision, its thumb's moves neither start its
//!   pass anew nor move it in the queue: a pass ends, as it counts up to a
//!   fixed line, and the share is read only once it is done. A wish after
//!   that is a new one, behind those waiting, whose pass counts anew.
//! - **What ends a pass early.** Its view wants no more — its thumb went to
//!   an end of the track too — or wants at another width, or the screen took
//!   another revision. The pass goes with the read it waits for, and a view
//!   that still wants goes behind the others.
//! - **Its waits.** Between portions a pass lets the terminal's other work
//!   through ([`Effect::Yield`]); for a missing record it waits for that
//!   read, and for an open frame until it is closed. Each is ended by its
//!   own event alone, and nothing is asked again meanwhile. A record that
//!   leaves the history while it is waited for ends the wait too: the count
//!   goes on from where it stands, over the lines still held. No record comes
//!   back once it left, so each ends one wait at the most.
//! - **Refusal.** A count that cannot be made leaves its slot and is told
//!   once, with its [`Refusal`]. Nothing of the wish is kept, so it is not
//!   tried again until the view wants anew.
//!
//! Whatever names a pass or a read of a pass that is gone changes nothing.

use std::collections::VecDeque;

use keepdeck_fsm::{stay, to, Next};
use keepdeck_vt::{Need, Reserve};

use super::layout::ViewId;
use super::reads::RequestId;

#[cfg(test)]
mod tests;

/// One pass over the history; the machine never gives the same one twice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct PassId(u64);

/// A view that waits for the height at its width.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Wish {
    view: ViewId,
    cols: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Pass {
    id: PassId,
    wish: Wish,
    phase: Phase,
}

/// What a pass goes on by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// A portion is asked for: by what it comes to.
    Counting,
    /// By its next turn.
    Yielding,
    /// By the end of this read, of this record.
    Reading(RequestId, Reserve),
    /// By the frame's close; nothing of it is counted yet.
    Closing,
}

/// The one pass and the views behind it, none of them twice.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Jumps {
    /// The screen's revision the passes count at.
    revision: u64,
    pass: Option<Pass>,
    waiting: VecDeque<Wish>,
    next_pass: u64,
    next_request: u64,
}

/// Why a view gets no place by the exact height.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// A record the count takes could not be read.
    Unread,
    /// No reading failed: a read brought nothing, or the height, or the row
    /// chosen by it, cannot be told.
    Untold,
}

/// What reaches the queue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// The person put `view`'s thumb between the ends of its track, the view
    /// `cols` wide: on each move of the thumb, and when the width changes
    /// under it. Not a repeat of a wish already told of.
    Wanted { view: ViewId, cols: u16 },
    /// `view` needs no height any more: its thumb went to an end, the person
    /// moved it otherwise, or it is hidden or gone.
    Unwanted(ViewId),
    /// The screen is at this revision now, told before anything is counted
    /// at it.
    Revised(u64),
    /// A portion is counted and more is left.
    Paused(PassId),
    /// A pass that yielded has its turn.
    Resumed(PassId),
    /// The portion takes this record.
    Missing { pass: PassId, need: Need },
    /// The read `pass` asked for is in memory.
    Loaded { pass: PassId, request: RequestId },
    /// It cannot be read.
    Failed { pass: PassId, request: RequestId },
    /// It brings nothing, though no reading failed and the history still
    /// holds the record.
    Dropped { pass: PassId, request: RequestId },
    /// It brings nothing, as its record left the history: the count takes it
    /// no more.
    Gone { pass: PassId, request: RequestId },
    /// The count cannot begin before the frame is closed.
    Open(PassId),
    /// The frame is closed.
    Closed,
    /// All is counted, and the row is chosen by it.
    Done(PassId),
    /// The height cannot be told.
    Impossible(PassId),
}

/// What the queue asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Begin the count at `cols` for `view` and count its first portion.
    Begin {
        pass: PassId,
        view: ViewId,
        cols: u16,
    },
    /// Count the next portion.
    Count(PassId),
    /// Give the pass its next turn after the terminal's other work.
    Yield(PassId),
    /// Read this record for the pass.
    Read {
        pass: PassId,
        request: RequestId,
        need: Need,
    },
    /// Drop the pass's count, and the read it waits for.
    Cancel {
        pass: PassId,
        read: Option<RequestId>,
    },
    /// Drop the pass's count: `view` gets no height for this wish.
    Refused {
        pass: PassId,
        view: ViewId,
        refusal: Refusal,
    },
}

impl Jumps {
    /// The view `pass` counts for, while it is the current one: what is
    /// counted for another is no one's.
    pub fn view(&self, pass: PassId) -> Option<ViewId> {
        self.pass
            .filter(|current| current.id == pass)
            .map(|current| current.wish.view)
    }

    /// The record `pass` waits for by `request`, while it does.
    pub fn awaited(&self, pass: PassId, request: RequestId) -> Option<Reserve> {
        let current = self.pass.filter(|current| current.id == pass)?;
        match current.phase {
            Phase::Reading(read, record) if read == request => Some(record),
            _ => None,
        }
    }

    /// The current pass, if it is `pass` and a portion is asked of it.
    fn counting(&mut self, pass: PassId) -> Option<&mut Pass> {
        self.in_phase(Phase::Counting)
            .filter(|current| current.id == pass)
    }

    /// The current pass, if it is `pass` and waits for `request`.
    fn reading(&mut self, pass: PassId, request: RequestId) -> Option<&mut Pass> {
        self.awaited(pass, request)?;
        self.pass.as_mut()
    }

    fn in_phase(&mut self, phase: Phase) -> Option<&mut Pass> {
        self.pass.as_mut().filter(|current| current.phase == phase)
    }

    fn want(&mut self, wish: Wish, effects: &mut Vec<Effect>) {
        let current = self.pass.map(|pass| pass.wish);
        if current == Some(wish) || self.waiting.contains(&wish) {
            return;
        }
        self.unwant(wish.view, effects);
        self.waiting.push_back(wish);
    }

    fn unwant(&mut self, view: ViewId, effects: &mut Vec<Effect>) {
        self.waiting.retain(|wish| wish.view != view);
        if self.pass.is_some_and(|pass| pass.wish.view == view) {
            self.cancel(effects);
        }
    }

    /// The pass ends with its work; its wish is given back.
    fn cancel(&mut self, effects: &mut Vec<Effect>) -> Option<Wish> {
        let pass = self.pass.take()?;
        let read = match pass.phase {
            Phase::Reading(request, _) => Some(request),
            Phase::Counting | Phase::Yielding | Phase::Closing => None,
        };
        effects.push(Effect::Cancel {
            pass: pass.id,
            read,
        });
        Some(pass.wish)
    }

    fn revise(&mut self, revision: u64, effects: &mut Vec<Effect>) {
        if revision == self.revision {
            return;
        }
        self.revision = revision;
        // Those waiting have nothing counted yet, and keep their turn.
        let wish = self.cancel(effects);
        self.waiting.extend(wish);
    }

    fn miss(&mut self, pass: PassId, need: Need, effects: &mut Vec<Effect>) {
        let request = RequestId(self.next_request);
        let Some(current) = self.counting(pass) else {
            return;
        };
        current.phase = Phase::Reading(request, need.reserve);
        self.next_request += 1;
        effects.push(Effect::Read {
            pass,
            request,
            need,
        });
    }

    /// The pass ends with no height.
    fn refuse(&mut self, refusal: Refusal, effects: &mut Vec<Effect>) {
        if let Some(pass) = self.pass.take() {
            effects.push(Effect::Refused {
                pass: pass.id,
                view: pass.wish.view,
                refusal,
            });
        }
    }

    /// The first view waiting takes the slot once it is free.
    fn advance(&mut self, effects: &mut Vec<Effect>) {
        if self.pass.is_some() {
            return;
        }
        let Some(wish) = self.waiting.pop_front() else {
            return;
        };
        let id = PassId(self.next_pass);
        self.next_pass += 1;
        self.pass = Some(Pass {
            id,
            wish,
            phase: Phase::Counting,
        });
        effects.push(Effect::Begin {
            pass: id,
            view: wish.view,
            cols: wish.cols,
        });
    }
}

/// What `event` does to the queue, and the effects it asks for.
pub fn update(state: &Jumps, event: Event) -> Next<Jumps, Effect> {
    let mut next = state.clone();
    let mut effects = Vec::new();
    match event {
        Event::Wanted { view, cols } => next.want(Wish { view, cols }, &mut effects),
        Event::Unwanted(view) => next.unwant(view, &mut effects),
        Event::Revised(revision) => next.revise(revision, &mut effects),
        Event::Paused(pass) => {
            if let Some(current) = next.counting(pass) {
                current.phase = Phase::Yielding;
                effects.push(Effect::Yield(pass));
            }
        }
        Event::Resumed(pass) => {
            if let Some(current) = next
                .in_phase(Phase::Yielding)
                .filter(|current| current.id == pass)
            {
                current.phase = Phase::Counting;
                effects.push(Effect::Count(pass));
            }
        }
        Event::Missing { pass, need } => next.miss(pass, need, &mut effects),
        Event::Loaded { pass, request } | Event::Gone { pass, request } => {
            if let Some(current) = next.reading(pass, request) {
                current.phase = Phase::Counting;
                effects.push(Effect::Count(pass));
            }
        }
        Event::Failed { pass, request } => {
            if next.reading(pass, request).is_some() {
                next.refuse(Refusal::Unread, &mut effects);
            }
        }
        Event::Dropped { pass, request } => {
            if next.reading(pass, request).is_some() {
                next.refuse(Refusal::Untold, &mut effects);
            }
        }
        Event::Open(pass) => {
            if let Some(current) = next.counting(pass) {
                current.phase = Phase::Closing;
            }
        }
        Event::Closed => {
            if let Some(current) = next.in_phase(Phase::Closing) {
                current.phase = Phase::Counting;
                effects.push(Effect::Begin {
                    pass: current.id,
                    view: current.wish.view,
                    cols: current.wish.cols,
                });
            }
        }
        Event::Done(pass) => {
            if next.counting(pass).is_some() {
                next.pass = None;
            }
        }
        Event::Impossible(pass) => {
            if next.counting(pass).is_some() {
                next.refuse(Refusal::Untold, &mut effects);
            }
        }
    }
    next.advance(&mut effects);
    let moved = if next == *state { stay() } else { to(next) };
    effects.into_iter().fold(moved, Next::run)
}
