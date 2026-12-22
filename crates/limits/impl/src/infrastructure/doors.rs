//! The limits as the app holds them: the three machines running, linked, and
//! what may be told and asked of them.

use std::path::Path;
use std::sync::Arc;

use keepdeck_fsm_runtime::Runtime;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use super::calendar::ReadersCalendar;
use super::file::{PeaksFile, PEAKS_FILE};
use super::handler::Handler;
use super::journal::{JournalFile, JOURNAL_FILE};
use super::last_windows::{LastFile, LAST_FILE};
use super::page::{Page, Told};
use super::readings::{AlarmsHandler, ReadingsHandler};
use super::wire::{AccountForm, ClaimForm};
use super::{links, now, PeaksForm};
use crate::domain::alarms;
use crate::domain::peaks;
use crate::domain::port::{Calendar, JournalStore, LastStore, PeakStore};
use crate::domain::readings::{self, Event};

/// Where the limits outlive the process.
pub struct Stores {
    pub journal: Arc<dyn JournalStore>,
    pub last: Arc<dyn LastStore>,
    pub peaks: Arc<dyn PeakStore>,
}

/// The limits of this run.
pub struct Limits {
    readings: Runtime<readings::State, Event>,
    alarms: Runtime<alarms::State, alarms::Event>,
    peaks: Runtime<peaks::State, peaks::Event>,
    told: Arc<Told>,
    _links: Links,
}

/// The links between the machines. They hold the machines they tell, so
/// they end with their owner: nothing else would end either.
struct Links([JoinHandle<()>; 3]);

impl Drop for Links {
    fn drop(&mut self) {
        self.0.iter().for_each(JoinHandle::abort);
    }
}

impl Limits {
    /// Call where a tokio runtime is entered.
    pub fn start(stores: Stores, calendar: Arc<dyn Calendar>) -> Limits {
        let told = Arc::new(Told::default());
        let peaks = Runtime::start(peaks::State::default(), peaks::update, peaks::work, Handler::new(stores.peaks));
        let alarms = Runtime::start(
            alarms::State::default(),
            alarms::update,
            alarms::work,
            AlarmsHandler { told: Arc::clone(&told) },
        );
        let (to_peaks, portions) = mpsc::unbounded_channel();
        let hand = tokio::spawn(links::hand(portions, calendar, peaks.clone()));
        let handler = ReadingsHandler {
            journal: stores.journal,
            last: stores.last,
            alarms: alarms.clone(),
            peaks: to_peaks,
            told: Arc::clone(&told),
        };
        let readings = Runtime::start(readings::State::default(), readings::update, readings::work, handler);
        let settle = tokio::spawn(links::settle(peaks.state(), readings.clone()));
        let publish = tokio::spawn(links::publish(readings.state(), Arc::clone(&told)));
        Limits { readings, alarms, peaks, told, _links: Links([hand, settle, publish]) }
    }

    /// [`Limits::start`] with all of it kept in `home`, by the reader's
    /// calendar.
    pub fn start_at(home: &Path) -> Limits {
        let stores = Stores {
            journal: Arc::new(JournalFile::new(home.join(JOURNAL_FILE))),
            last: Arc::new(LastFile::new(home.join(LAST_FILE))),
            peaks: Arc::new(PeaksFile::new(home.join(PEAKS_FILE))),
        };
        Limits::start(stores, Arc::new(ReadersCalendar))
    }

    /// The page from now on. It tells of its sources, of who runs and
    /// whether it is hidden after this: what the last one told is forgotten.
    pub fn subscribe(&self, page: Arc<dyn Page>) {
        self.readings.send(Event::PageAnew);
        self.told.subscribe(page);
    }

    pub fn declared(&self, agent: String) {
        self.readings.send(Event::Declared { agent });
    }

    pub fn gone(&self, agent: String) {
        self.readings.send(Event::Gone { agent });
    }

    /// The agent's first process started, or its last one ended.
    pub fn runs(&self, agent: String, runs: bool) {
        self.readings.send(if runs { Event::Started { agent } } else { Event::Stopped { agent } });
    }

    pub fn hidden(&self, hidden: bool) {
        self.readings.send(Event::Hidden(hidden));
    }

    pub fn claimed(&self, claim: ClaimForm) {
        self.readings.send(Event::Claimed { claim: claim.into(), now: now() });
    }

    /// The pane has a new session, its process ended, or it was closed.
    pub fn anew(&self, pane: String) {
        self.readings.send(Event::Anew { pane });
    }

    /// The read of the attempt named ended: with an account, or without.
    pub fn read(&self, attempt: u64, answer: Option<AccountForm>) {
        self.readings.send(Event::Read { attempt, answer: answer.map(Into::into), now: now() });
    }

    pub fn announced(&self, attempt: u64, shown: bool) {
        self.alarms.send(alarms::Event::Announced { attempt, shown });
    }

    /// [`PeaksForm::between`].
    pub fn between(&self, from: &str, to: &str) -> Option<PeaksForm> {
        PeaksForm::between(&self.peaks.state().borrow().value, from, to)
    }
}
