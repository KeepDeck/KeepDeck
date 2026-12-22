//! The handlers of the readings' and the alarms' machines: what they ask of
//! the files, of the page and of one another, carried out.

use std::sync::Arc;
use std::time::Duration;

use keepdeck_fsm_runtime::{supervised, within, Effects, Events, Runtime};
use tokio::sync::mpsc::UnboundedSender;

use super::links::Handed;
use super::now;
use super::page::Told;
use super::wire::LimitsTold;
use crate::domain::alarms;
use crate::domain::port::{JournalStore, LastStore};
use crate::domain::readings::kept::{Ask, Save};
use crate::domain::readings::last::LastAsk;
use crate::domain::readings::{Effect, Event};

/// Where the log says what became of the readings' files.
const LOG: &str = "limits";

/// How long a file's read may take before it counts as failed: nothing is
/// said of any limit before.
const LOAD_LIMIT: Duration = Duration::from_secs(5);

pub struct ReadingsHandler {
    pub journal: Arc<dyn JournalStore>,
    pub last: Arc<dyn LastStore>,
    pub alarms: Runtime<alarms::State, alarms::Event>,
    pub peaks: UnboundedSender<Handed>,
    pub told: Arc<Told>,
}

impl ReadingsHandler {
    fn journal(&self, attempt: u64, ask: Ask, events: &Events<Event>) {
        let store = Arc::clone(&self.journal);
        match ask {
            Ask::Load => events.spawn(async move {
                let read = within(LOAD_LIMIT, supervised(move || store.load().map_err(|error| error.why))).await;
                let journal = read
                    .inspect_err(|why| log::warn!(target: LOG, "the readings' journal was not read, so it is only added to: {why}"))
                    .ok();
                Some(Event::JournalLoaded { attempt, journal, now: now() })
            }),
            Ask::Copy => events.spawn(async move {
                let kept = supervised(move || store.keep_copy().map_err(|error| error.why)).await;
                let good = kept
                    .inspect_err(|why| log::warn!(target: LOG, "no copy of the readings' journal was kept, so it is only added to: {why}"))
                    .is_ok();
                Some(Event::JournalCopied { attempt, good })
            }),
            // Without a limit: given up on, it could land after a later one
            // and take its lines away.
            Ask::Save(save) => events.spawn(async move {
                let written = supervised(move || {
                    match &save {
                        Save::Append(lines) => store.append(lines),
                        Save::Rewrite(lines) => store.rewrite(lines),
                    }
                    .map_err(|error| error.why)
                });
                let landed = written.await.inspect_err(|why| log::warn!(target: LOG, "the readings were not written: {why}")).is_ok();
                Some(Event::JournalWritten { attempt, landed })
            }),
        }
    }

    fn last(&self, attempt: u64, ask: LastAsk, events: &Events<Event>) {
        let store = Arc::clone(&self.last);
        match ask {
            LastAsk::Load => events.spawn(async move {
                let read = within(LOAD_LIMIT, supervised(move || store.load().map_err(|error| error.why))).await;
                let accounts = read.inspect_err(|why| log::warn!(target: LOG, "the last accounts were not read: {why}")).ok();
                Some(Event::LastLoaded { attempt, accounts, now: now() })
            }),
            LastAsk::Save(accounts) => events.spawn(async move {
                let saved = supervised(move || store.save(&accounts).map_err(|error| error.why)).await;
                let landed = saved.inspect_err(|why| log::warn!(target: LOG, "the last accounts were not written: {why}")).is_ok();
                Some(Event::LastSaved { attempt, landed })
            }),
        }
    }
}

impl Effects<Effect, Event> for ReadingsHandler {
    fn run(&mut self, effect: Effect, events: &Events<Event>) {
        match effect {
            Effect::Journal { attempt, ask } => self.journal(attempt, ask, events),
            Effect::Last { attempt, ask } => self.last(attempt, ask, events),
            // Only a page has sources, and the schedule bounds how long one
            // may take.
            Effect::Read { attempt, agent } => {
                self.told.ask(LimitsTold::Read { attempt, agent });
            }
            Effect::Hand { portion, now } => {
                let _ = self.peaks.send(Handed { portion, now });
            }
            Effect::Say(judgement) => {
                self.alarms.send(alarms::Event::Judged(judgement));
            }
            Effect::Look => {
                events.send(Event::Looked { now: now() });
            }
        }
    }
}

pub struct AlarmsHandler {
    pub told: Arc<Told>,
}

impl Effects<alarms::Effect, alarms::Event> for AlarmsHandler {
    fn run(&mut self, effect: alarms::Effect, events: &Events<alarms::Event>) {
        let alarms::Effect::Announce { attempt, notice } = effect;
        if !self.told.ask(LimitsTold::Announce { attempt, notice: notice.into() }) {
            events.send(alarms::Event::Announced { attempt, shown: false });
        }
    }
}
