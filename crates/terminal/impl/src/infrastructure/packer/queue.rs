//! The Packer worker's two-priority queue.
//!
//! Admitted data work waits in FIFO order per priority: visible foreground
//! work first, then background work. The worker chooses the next item in one
//! place and runs it outside every queue lock. Control is not data: closing
//! is a side state beside the queues, never a queued item, and wakes a
//! sleeping worker once. Later cancellation and session protocols can add
//! their own side control here without placing it behind data slots.
//!
//! A waiting read job carries the exact `WorkKey` — the full sender pair
//! (session, generation) and the read attempt id — while packing jobs stay
//! unkeyed. Keyed promotion moves a background item to the tail of the
//! visible queue without moving a visible one; keyed cancellation removes a
//! still-waiting item and returns its ownership to the caller for finishing
//! outside the lock. The worker's pop removes the key under the same lock,
//! so operations after execution starts see only a stale key.
//!
//! The ready history run path is a separate one-shot side publication in
//! the same locked state, not queued data and not part of any budget: it is
//! delivered to the worker once, waking a sleeping worker, and ignoring
//! closed or repeated publications. It does not reorder or alter work.
//!
//! A session close is likewise side state beside the queues: exact sender
//! pairs are coalesced and delivered ahead of data and history, so a full
//! budget or a waiting job cannot delay stopping a session's spill work.
//!
//! A session's opening is side state too, delivered ahead of its close and of
//! everything else: told before any work of the session is queued, it reaches
//! the worker before all of it.

use std::collections::{BTreeSet, VecDeque};
use std::path::PathBuf;
use std::sync::{Condvar, Mutex, PoisonError};

use crate::domain::packing::Sender;
use crate::domain::reads::AttemptId;
use crate::infrastructure::lock;

/// What kind of admitted work is being queued.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Priority {
    /// Visible foreground work; kept ahead of every background item.
    Visible,
    /// Background work, including packing.
    Background,
}

/// The exact address of one waiting read job: full session/generation
/// sender pair and read attempt id. Packing jobs have no key.
pub(super) type WorkKey = (Sender, AttemptId);

struct Entry<T> {
    key: Option<WorkKey>,
    item: T,
}

/// One-shot history-path side publication, outside the work queues.
enum HistorySlot {
    /// No path has been published yet.
    Unpublished,
    /// The path is waiting for the worker to take it.
    Published(PathBuf),
    /// The worker already took the path; repeated publications are stale.
    Taken,
}

/// What the worker receives from the queue: admitted work, the one-shot
/// ready history path, or an exact sender whose session opens or is closing.
pub(super) enum QueueEvent<T> {
    Work(T),
    History(PathBuf),
    Open(Sender),
    Close(Sender),
}

struct Gate<T> {
    visible: VecDeque<Entry<T>>,
    background: VecDeque<Entry<T>>,
    /// The worker is waiting on the condition variable now.
    sleeping: bool,
    /// No more items will be accepted; accepted items still drain first.
    closed: bool,
    history: HistorySlot,
    /// Exact sender pairs whose opening has not reached the worker yet.
    opening: BTreeSet<Sender>,
    /// Exact sender pairs whose closing has not reached the worker yet.
    closing: BTreeSet<Sender>,
}

impl<T> Gate<T> {
    fn new(history: Option<PathBuf>) -> Self {
        Self {
            visible: VecDeque::new(),
            background: VecDeque::new(),
            sleeping: false,
            closed: false,
            history: match history {
                Some(path) => HistorySlot::Published(path),
                None => HistorySlot::Unpublished,
            },
            opening: BTreeSet::new(),
            closing: BTreeSet::new(),
        }
    }

    /// The one place that chooses the next work: visible ahead of
    /// background, FIFO within either priority.
    fn next(&mut self) -> Option<Entry<T>> {
        match self.visible.pop_front() {
            Some(entry) => Some(entry),
            None => self.background.pop_front(),
        }
    }

    fn push(&mut self, priority: Priority, entry: Entry<T>) {
        match priority {
            Priority::Visible => self.visible.push_back(entry),
            Priority::Background => self.background.push_back(entry),
        }
    }

    fn contains_key(&self, key: WorkKey) -> bool {
        self.visible
            .iter()
            .chain(self.background.iter())
            .any(|entry| entry.key == Some(key))
    }

    /// Moves the keyed background entry to the visible tail; a visible
    /// entry stays where it is and an unknown key changes nothing.
    fn promote_key(&mut self, key: WorkKey) {
        if self
            .visible
            .iter()
            .any(|entry| entry.key == Some(key))
        {
            return;
        }
        let Some(at) = self
            .background
            .iter()
            .position(|entry| entry.key == Some(key))
        else {
            return;
        };
        if let Some(entry) = self.background.remove(at) {
            self.visible.push_back(entry);
        }
    }

    /// Removes and returns the keyed entry wherever it waits; an unknown
    /// key returns nothing.
    fn remove_key(&mut self, key: WorkKey) -> Option<Entry<T>> {
        if let Some(at) = self
            .visible
            .iter()
            .position(|entry| entry.key == Some(key))
        {
            return self.visible.remove(at);
        }
        let at = self
            .background
            .iter()
            .position(|entry| entry.key == Some(key))?;
        self.background.remove(at)
    }
}

/// The shared priority queue and the worker's wake state.
pub(super) struct Queue<T> {
    gate: Mutex<Gate<T>>,
    wake: Condvar,
}

impl<T> Default for Queue<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> Queue<T> {
    pub(super) fn new() -> Self {
        Self::with_history(None)
    }

    pub(super) fn with_history(history: Option<PathBuf>) -> Self {
        Self {
            gate: Mutex::new(Gate::new(history)),
            wake: Condvar::new(),
        }
    }

    fn wake_if_sleeping(&self, gate: &mut Gate<T>) {
        if gate.sleeping {
            gate.sleeping = false;
            self.wake.notify_one();
        }
    }

    /// Publishes the ready history run path once, waking a sleeping worker
    /// even when no work is queued. A closed queue, or one that already had
    /// a path published or taken, rejects the repeated path; the rejected
    /// path is dropped after the queue lock is released.
    pub(super) fn publish_history(&self, path: PathBuf) -> bool {
        let mut gate = lock(&self.gate);
        if gate.closed || !matches!(&gate.history, HistorySlot::Unpublished) {
            drop(gate);
            drop(path);
            return false;
        }
        gate.history = HistorySlot::Published(path);
        self.wake_if_sleeping(&mut *gate);
        true
    }

    /// Tells of one exact sender's opening, before any work of its is queued,
    /// and wakes a sleeping worker. After `close` it is told to nobody: no
    /// work is taken then either.
    pub(super) fn open_session(&self, sender: Sender) {
        let mut gate = lock(&self.gate);
        if !gate.closed && gate.opening.insert(sender) {
            self.wake_if_sleeping(&mut gate);
        }
    }

    /// Coalesces one exact sender for closing and wakes a sleeping worker.
    /// Returns false only after `close`; an already waiting sender stays one
    /// entry and keeps its place.
    pub(super) fn close_session(&self, sender: Sender) -> bool {
        let mut gate = lock(&self.gate);
        if gate.closed {
            return false;
        }
        if gate.closing.insert(sender) {
            self.wake_if_sleeping(&mut *gate);
        }
        true
    }

    /// Accepts unkeyed `item` (packing) at `priority` without waiting for
    /// the worker. Returns false only after `close`; the rejected item is
    /// dropped after the queue lock is released.
    pub(super) fn push(&self, priority: Priority, item: T) -> bool {
        let mut gate = lock(&self.gate);
        if gate.closed {
            drop(gate);
            drop(item);
            return false;
        }
        gate.push(
            priority,
            Entry {
                key: None,
                item,
            },
        );
        self.wake_if_sleeping(&mut *gate);
        true
    }

    /// Accepts already admitted keyed work (a read attempt) at `priority`.
    /// Returns `Err(item)` and leaves the queue unchanged when the queue is
    /// closed or a waiting item with this exact key already exists; the
    /// caller owns the rejected item again after the queue lock is released.
    pub(super) fn push_keyed(
        &self,
        priority: Priority,
        key: WorkKey,
        item: T,
    ) -> Result<(), T> {
        let mut gate = lock(&self.gate);
        if gate.closed || gate.contains_key(key) {
            drop(gate);
            return Err(item);
        }
        gate.push(
            priority,
            Entry {
                key: Some(key),
                item,
            },
        );
        self.wake_if_sleeping(&mut *gate);
        Ok(())
    }

    /// Raises the still-waiting keyed item from background to the visible
    /// queue's tail. Promoting an already visible item does not move it;
    /// a stale key changes nothing. Does no work for unkeyed packing items.
    pub(super) fn promote(&self, key: WorkKey) {
        let mut gate = lock(&self.gate);
        gate.promote_key(key);
    }

    /// Cancels and returns the still-waiting keyed item, transferring its
    /// ownership to the caller for completion outside the lock. A stale key
    /// (already popped, cancelled, or unknown) returns `None` and changes
    /// nothing.
    pub(super) fn cancel(&self, key: WorkKey) -> Option<T> {
        let entry = {
            let mut gate = lock(&self.gate);
            gate.remove_key(key)
        };
        entry.map(|entry| entry.item)
    }

    /// During a large close, let one visible read through between batches.
    /// Never pass a control event for the read's own sender.
    pub(super) fn take_visible(&self) -> Option<T> {
        let mut gate = lock(&self.gate);
        let at = gate.visible.iter().position(|entry| {
            entry.key.is_some_and(|(sender, _)| {
                !gate.opening.contains(&sender) && !gate.closing.contains(&sender)
            })
        })?;
        gate.visible.remove(at).map(|entry| entry.item)
    }

    /// The next opening sender, closing sender, one-shot ready history path, or admitted
    /// item, waiting without polling while none is present. A closed queue
    /// with no pending control or items returns `None`; accepted items are
    /// always drained first. The lock is released before the result is
    /// returned and the key leaves the waiting queue with work.
    pub(super) fn pop(&self) -> Option<QueueEvent<T>> {
        let mut gate = lock(&self.gate);
        loop {
            if let Some(sender) = gate.opening.pop_first() {
                gate.sleeping = false;
                return Some(QueueEvent::Open(sender));
            }
            if let Some(sender) = gate.closing.pop_first() {
                gate.sleeping = false;
                return Some(QueueEvent::Close(sender));
            }
            if matches!(&gate.history, HistorySlot::Published(_)) {
                let HistorySlot::Published(path) =
                    std::mem::replace(&mut gate.history, HistorySlot::Taken)
                else {
                    unreachable!("history was just checked as published")
                };
                gate.sleeping = false;
                return Some(QueueEvent::History(path));
            }
            if let Some(entry) = gate.next() {
                gate.sleeping = false;
                let Entry { item, .. } = entry;
                return Some(QueueEvent::Work(item));
            }
            if gate.closed {
                gate.sleeping = false;
                return None;
            }
            gate.sleeping = true;
            gate = self
                .wake
                .wait(gate)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Stops accepting work and wakes a sleeping worker; items already
    /// accepted remain queued for the worker to finish.
    pub(super) fn close(&self) {
        let mut gate = lock(&self.gate);
        gate.closed = true;
        if gate.sleeping {
            gate.sleeping = false;
            self.wake.notify_one();
        }
    }
}

#[cfg(test)]
mod tests;
