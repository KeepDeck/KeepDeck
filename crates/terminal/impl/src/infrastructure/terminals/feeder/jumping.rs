//! The feeder's side of the thumb jumps: the exact height of the current
//! pass, and what the queue of jumps ([`crate::domain::jumps`]) asks carried
//! out. Who counts next is that queue's to say, and where a view goes by the
//! height its views' ([`crate::domain::views::jump`]).
//!
//! A pass counts one portion at a time. The next one comes through the inbox,
//! behind the output and input already there, or with the record it waits
//! for, in the same run of steps that delivers it: no other record is
//! installed in between.

use std::collections::VecDeque;

use keepdeck_fsm::Next;
use keepdeck_vt::{ExactHeight, ExactStep, NoHeight};

#[cfg(feature = "bench-window")]
use super::jump_cost;
use super::{reading, seating, Feeder, Inbound, Step};
use crate::domain::jumps::{self, Effect, Event, PassId};
use crate::domain::layout::ViewId;
use crate::domain::reads::{self, Priority, Source};
use crate::domain::views::jump::{Answer, Place, Wanted};
use crate::domain::views::{self, Views};

/// The height the current pass counts, and what it counts it for.
pub(super) struct Counted {
    pass: PassId,
    view: ViewId,
    cols: u16,
    /// The screen's revision it counts at.
    revision: u64,
    /// None until a frame it must wait for is closed.
    height: Option<ExactHeight>,
    /// What it waits for between two portions, timed.
    #[cfg(feature = "bench-window")]
    wait: Option<jump_cost::Running>,
}

impl Counted {
    /// What its view waits for now, if this height answers it.
    fn wanted(&self, views: &Views) -> Option<Wanted> {
        views
            .wanted(self.view)
            .filter(|wanted| wanted.cols == self.cols && wanted.revision == self.revision)
    }
}

impl Feeder {
    /// `event` told to the queue of jumps, after the screen's revision as it
    /// is now: a pass of another one is gone before it could count on, and
    /// whatever `event` then says of it changes nothing.
    pub(super) fn step_jumps(&mut self, event: Event, queue: &mut VecDeque<Step>) {
        if let Some(screen) = &self.screen {
            self.views.observe(seating::facts(screen));
        }
        self.apply_jumps(Event::Revised(self.views.revision()), queue);
        self.apply_jumps(event, queue);
    }

    fn apply_jumps(&mut self, event: Event, queue: &mut VecDeque<Step>) {
        let Next { state, effects } = jumps::update(&self.jumps, event);
        if let Some(state) = state {
            self.jumps = state;
        }
        for effect in effects {
            self.carry_out_jumps(effect, queue);
        }
    }

    fn carry_out_jumps(&mut self, effect: Effect, queue: &mut VecDeque<Step>) {
        match effect {
            Effect::Begin { pass, view, cols } => {
                // One that waited for a frame's close is begun once more.
                #[cfg(feature = "bench-window")]
                if !self.counts(pass) {
                    jump_cost::begun();
                }
                self.counted = Some(Counted {
                    pass,
                    view,
                    cols,
                    revision: self.views.revision(),
                    height: None,
                    #[cfg(feature = "bench-window")]
                    wait: None,
                });
                self.count(pass, queue);
            }
            Effect::Count(pass) => self.count(pass, queue),
            Effect::Yield(pass) => {
                #[cfg(feature = "bench-window")]
                self.wait_begun(&jump_cost::QUEUE);
                let _ = self.inbox.send(Inbound::Jumps(Event::Resumed(pass)));
            }
            Effect::Read {
                pass,
                request,
                need,
            } => {
                #[cfg(feature = "bench-window")]
                self.wait_begun(&jump_cost::NEED);
                self.queue_read(
                    reading::needed(Source::Jump(pass), request, need, Priority::Background),
                    queue,
                );
            }
            Effect::Cancel { pass, read } => {
                // One done already may be cancelled before the queue hears so.
                #[cfg(feature = "bench-window")]
                let counted = self.counts(pass);
                self.release_count(pass);
                #[cfg(feature = "bench-window")]
                if counted {
                    jump_cost::ended(jump_cost::End::Cancelled);
                }
                if let Some(request) = read {
                    let source = Source::Jump(pass);
                    self.queue_read(reads::Event::Cancel { source, request }, queue);
                }
            }
            Effect::Refused { pass, refusal, .. } => {
                let wanted = self
                    .release_count(pass)
                    .and_then(|counted| counted.wanted(&self.views));
                if let Some(wanted) = wanted {
                    self.answer(wanted, Answer::Refused(refusal), queue);
                }
                #[cfg(feature = "bench-window")]
                jump_cost::ended(jump_cost::End::Refused);
            }
        }
    }

    /// The next portion of `pass` counted, its view answered if it was the
    /// last, and the queue told, as the next step, what it came to.
    fn count(&mut self, pass: PassId, queue: &mut VecDeque<Step>) {
        #[cfg(feature = "bench-window")]
        let turn = self.turn_begun();
        let (placed, told) = self.portion(pass);
        if told == Event::Done(pass) {
            self.release_count(pass);
        }
        if let Some((wanted, place)) = placed {
            #[cfg(feature = "bench-window")]
            jump_cost::placing();
            self.answer(wanted, Answer::Placed(place), queue);
        }
        #[cfg(feature = "bench-window")]
        {
            drop(turn);
            if told == Event::Done(pass) {
                jump_cost::ended(jump_cost::End::Done);
            }
        }
        queue.push_back(Step::Jumps(told));
    }

    /// What the next portion of `pass` comes to, and the place for its view
    /// once all is counted, chosen while the rows counted are still held. A
    /// view that waits for another height by then, or for none, is not
    /// answered by this one.
    fn portion(&mut self, pass: PassId) -> (Option<(Wanted, Place)>, Event) {
        let Self {
            screen,
            views,
            jumps,
            counted,
            ..
        } = self;
        let counted = counted.as_mut().filter(|counted| counted.pass == pass);
        let (Some(screen), Some(counted)) = (screen.as_mut(), counted) else {
            return (None, Event::Impossible(pass));
        };
        let view = screen.view_for_step(usize::from(counted.cols));
        let wanted = counted
            .wanted(views)
            .filter(|wanted| jumps.view(pass) == Some(wanted.view));
        if counted.height.is_none() {
            // One gesture moves its share alone: the row stays the same while
            // the pass lasts.
            match view.exact_height(wanted.and_then(|wanted| wanted.top())) {
                Ok(height) => counted.height = Some(height),
                Err(NoHeight::Pending) => return (None, Event::Open(pass)),
                Err(NoHeight::Alternate | NoHeight::Unknown) => {
                    return (None, Event::Impossible(pass));
                }
            }
        }
        let Some(height) = &mut counted.height else {
            return (None, Event::Impossible(pass));
        };
        #[cfg(feature = "bench-window")]
        let portion = jump_cost::PORTION.begin();
        let step = screen.count_exact(height);
        #[cfg(feature = "bench-window")]
        drop(portion);
        match step {
            ExactStep::Done(rows) => match wanted {
                Some(wanted) => match views.place(&wanted, &rows) {
                    Some(place) => (Some((wanted, place)), Event::Done(pass)),
                    None => (None, Event::Impossible(pass)),
                },
                None => (None, Event::Done(pass)),
            },
            // All it counted left, the row to choose with it.
            ExactStep::Lost => (
                wanted.map(|wanted| (wanted, Place::Oldest)),
                Event::Done(pass),
            ),
            ExactStep::Paused => (None, Event::Paused(pass)),
            ExactStep::Need(need) => (None, Event::Missing { pass, need }),
            ExactStep::Unknown => (None, Event::Impossible(pass)),
        }
    }

    /// Told at once: queued, it could come after its view's next attempt.
    fn answer(&mut self, wanted: Wanted, answer: Answer, queue: &mut VecDeque<Step>) {
        #[cfg(feature = "bench-window")]
        let _answer = jump_cost::ANSWER.begin();
        self.step_views(views::Event::Jumped { wanted, answer }, queue);
    }

    fn release_count(&mut self, pass: PassId) -> Option<Counted> {
        self.counted.take_if(|counted| counted.pass == pass)
    }

    /// Whether the height kept is `pass`'s.
    #[cfg(feature = "bench-window")]
    fn counts(&self, pass: PassId) -> bool {
        self.counted
            .as_ref()
            .is_some_and(|counted| counted.pass == pass)
    }

    /// The pass waits from now, for its next turn or its end.
    #[cfg(feature = "bench-window")]
    fn wait_begun(&mut self, kind: &'static jump_cost::Stretch) {
        if let Some(counted) = &mut self.counted {
            counted.wait = Some(kind.begin());
        }
    }

    /// The pass has its turn from now: what it waited for is over.
    #[cfg(feature = "bench-window")]
    fn turn_begun(&mut self) -> jump_cost::Running {
        if let Some(counted) = &mut self.counted {
            counted.wait = None;
        }
        jump_cost::TURN.begin()
    }
}
